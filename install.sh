#!/bin/sh
# Install the Actual Budget Lite relay on any Linux machine with systemd
# (tested on a Raspberry Pi Zero W; x86_64 and aarch64 work the same).
#
# Run this ON THE TARGET MACHINE, as a user with sudo, from the
# directory that contains this script and the prebuilt
# `actual-relay` binary (web/ optional — mobile-only installs
# don't need the web client):
#
#   scp -r . <host>:~/actual-relay-pkg
#   ssh <host>
#   cd ~/actual-relay-pkg
#   sudo ./install.sh
#
# Overrides (defaults shown): ACTUAL_INSTALL_DIR=/opt/actual-relay
# ACTUAL_DATA_DIR=/data ACTUAL_SERVICE_USER=${ACTUAL_SERVICE_USER:-actual}
# ACTUAL_SYSTEMD_DIR=/etc/systemd/system
#
# What it does:
#   1. Stops the relay service itself (so the running binary can be
#      replaced — no more "Text file busy" from a live run), saves the
#      currently installed package as .prev copies — binary,
#      web client, service file, backup service + timer, and
#      backup.sh — then copies the new actual-relay to
#      /opt/actual-relay/actual-relay (mode 0755, owned by root) and
#      web/ to /opt/actual-relay/web. The .prev copies are the
#      rollback: if the new version fails at any step, install
#      restores them and restarts the old version automatically.
#      Every critical step is guarded (`|| fail_with_rollback`),
#      because POSIX sh (dash, which /bin/sh is on this machine) has no
#      ERR trap — an unguarded failure under `set -e` would exit
#      with the relay stopped and a partial install, and no
#      rollback. The guards cover: saving the .prev copies,
#      copying the binary/web/service files, daemon-reload,
#      enable, the health wait, and the version check.
#   2. Creates /data/server-files and /data/user-files (mode 0750,
#      owned by the `actual` user it creates if missing). Your budget
#      data lives in /data — never in the install directory.
#      Install NEVER deletes or overwrites anything under /data, and
#      never touches the server password (it lives as an Argon2id
#      hash in /data/server-files/account.sqlite).
#   3. Installs actual-relay.service (+ a daily 03:00 backup timer
#      that keeps 7 backups in /data/backups) and starts the relay.
#      It also enables systemd-time-wait-sync.service where it
#      exists, so the relay only starts once the clock is actually
#      synchronised (v0.1.7, round-4 audit R4-M1 — see README; the
#      Pi has no RTC and `time-sync.target` alone does not wait).
#   4. Waits for /health, then compares the reported version with
#      the VERSION file shipped in this package. On a mismatch — or
#      if the relay never comes up, or any guarded step fails — it
#      restores the .prev copies, restarts, verifies the restored
#      version is the one that was running before the install, and
#      exits non-zero, loudly. Rollback is always the whole
#      previous package (binary + web + service files together),
#      never just the binary.
#   5. Prompts you (interactively, password is not echoed and is not
#      written to any file) to set the server password via
#      POST /account/bootstrap. Skip with Ctrl-C and set it later:
#      curl -X POST http://localhost:5006/account/bootstrap \
#        -H 'Content-Type: application/json' \
#        -d '{"password": "a-long-password"}'
#      The password is stored only as an Argon2id hash in
#      /data/server-files/account.sqlite, on this machine. Nobody else
#      (including Muse) sees it. A failed bootstrap here does NOT
#      roll back — the install is already verified good by then.
#
# To uninstall: sudo systemctl stop actual-relay; sudo systemctl
# disable actual-relay; sudo rm /etc/systemd/system/actual-relay.service
# /opt/actual-relay -r. /data is left untouched — delete it yourself
# if you really want your budgets gone.
set -eu

# INSTALL_DIR / DATA_DIR honour env overrides only so the install +
# rollback logic can be exercised on the build machine by the host
# test (e2e/install-rollback-test.sh). On the Pi they are unset and
# the defaults below apply. Same for ACTUAL_SYSTEMD_DIR.
INSTALL_DIR=${ACTUAL_INSTALL_DIR:-/opt/actual-relay}
DATA_DIR=${ACTUAL_DATA_DIR:-/data}
SYSTEMD_DIR=${ACTUAL_SYSTEMD_DIR:-/etc/systemd/system}
SERVICE_USER=${ACTUAL_SERVICE_USER:-actual}

# The version this package is supposed to install, from the VERSION
# file build.sh writes next to this script (taken from Cargo.toml).
# Empty if the file is missing (older hand-assembled packages): the
# version check is then skipped with a warning, not failed.
EXPECTED_VERSION=""
if [ -f VERSION ]; then
  EXPECTED_VERSION=$(cat VERSION)
fi

# The version that was running before this install started, for
# rollback verification (v0.1.7, round-4 audit R4-M4/M5). Empty if
# the relay is not up (fresh install) — rollback then checks
# liveness only. Captured before the service is stopped, below.
PREVIOUS_VERSION=""

# Print the version /health reports, or nothing if the relay does
# not answer / the reply is not JSON with a version field.
health_version() {
  curl -fsS http://127.0.0.1:5006/health 2>/dev/null | python3 -c '
import json, sys
try:
    print(json.load(sys.stdin).get("version", ""))
except Exception:
    print("")
' 2>/dev/null || true
}

# Wait up to ~10s for /health to answer. Returns 0 if up, 1 if not.
wait_for_health() {
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    if curl -fsS http://127.0.0.1:5006/health >/dev/null 2>&1; then
      return 0
    fi
    sleep 1
  done
  return 1
}

# Restore the previous package (binary + web + service file +
# backup service/timer + backup.sh) and restart the service.
# Returns 0 if the previous version was restored and answers
# /health with the version that was running before the install,
# 1 if there was nothing to roll back to (fresh install) or the
# restored relay does not check out.
rollback() {
  if [ ! -f "$INSTALL_DIR/actual-relay.prev" ]; then
    echo "ROLLBACK: no actual-relay.prev kept — nothing to roll back to." >&2
    return 1
  fi
  echo "ROLLBACK: restoring the previous version (actual-relay.prev / web.prev / service + timer + backup.sh .prev) ..." >&2
  systemctl stop actual-relay || true
  cp "$INSTALL_DIR/actual-relay.prev" "$INSTALL_DIR/actual-relay" || {
    echo "ROLLBACK FAILED: could not restore actual-relay.prev" >&2
    return 1
  }
  chmod 0755 "$INSTALL_DIR/actual-relay"
  if [ -d "$INSTALL_DIR/web.prev" ]; then
    rm -rf "$INSTALL_DIR/web"
    mv "$INSTALL_DIR/web.prev" "$INSTALL_DIR/web" || {
      echo "ROLLBACK FAILED: could not restore web.prev" >&2
      return 1
    }
  fi
  # v0.1.7 (round-4 audit R4-M5): restore the previous service
  # file, backup service + timer and backup.sh too. A bad new
  # .service file persists after a failed install otherwise, and
  # rollback's `systemctl start` would then use the bad file and
  # fail — exactly the scenario rollback exists for.
  if [ -f "$SYSTEMD_DIR/actual-relay.service.prev" ]; then
    cp "$SYSTEMD_DIR/actual-relay.service.prev" "$SYSTEMD_DIR/actual-relay.service" || {
      echo "ROLLBACK FAILED: could not restore actual-relay.service.prev" >&2
      return 1
    }
  fi
  if [ -f "$SYSTEMD_DIR/actual-relay-backup.service.prev" ]; then
    cp "$SYSTEMD_DIR/actual-relay-backup.service.prev" "$SYSTEMD_DIR/actual-relay-backup.service" || {
      echo "ROLLBACK FAILED: could not restore actual-relay-backup.service.prev" >&2
      return 1
    }
  fi
  if [ -f "$SYSTEMD_DIR/actual-relay-backup.timer.prev" ]; then
    cp "$SYSTEMD_DIR/actual-relay-backup.timer.prev" "$SYSTEMD_DIR/actual-relay-backup.timer" || {
      echo "ROLLBACK FAILED: could not restore actual-relay-backup.timer.prev" >&2
      return 1
    }
  fi
  if [ -f "$INSTALL_DIR/backup.sh.prev" ]; then
    cp "$INSTALL_DIR/backup.sh.prev" "$INSTALL_DIR/backup.sh" || {
      echo "ROLLBACK FAILED: could not restore backup.sh.prev" >&2
      return 1
    }
    chmod 0755 "$INSTALL_DIR/backup.sh"
  fi
  systemctl daemon-reload || true
  systemctl start actual-relay || systemctl restart actual-relay || true
  if ! wait_for_health; then
    echo "ROLLBACK FAILED: even the previous version does not answer /health. Check: sudo journalctl -u actual-relay -n 100" >&2
    return 1
  fi
  # Verify what was restored, where feasible (v0.1.7, round-4
  # audit R4-M4/M5): the running version after rollback must be
  # the version that was running before this install started.
  # Liveness alone cannot see a corrupt-but-startable .prev.
  if [ -n "$PREVIOUS_VERSION" ]; then
    RESTORED_VERSION=$(health_version)
    if [ "$RESTORED_VERSION" != "$PREVIOUS_VERSION" ]; then
      echo "ROLLBACK FAILED: restored relay reports version '${RESTORED_VERSION:-<no answer>}', expected previous version $PREVIOUS_VERSION." >&2
      return 1
    fi
    echo "ROLLBACK: previous version $RESTORED_VERSION is back up: $(curl -fsS http://127.0.0.1:5006/health)" >&2
  else
    echo "ROLLBACK: previous version is back up: $(curl -fsS http://127.0.0.1:5006/health)" >&2
  fi
  return 0
}

# Fail the install after attempting a rollback. Always exits 1.
fail_with_rollback() {
  echo "ERROR: $1" >&2
  rollback || true
  exit 1
}

if [ "$(id -u)" -ne 0 ]; then
  echo "Run as root (sudo ./install.sh)" >&2
  exit 1
fi

# Refuse a binary built for the wrong CPU early, with a clear
# message, instead of a cryptic exec failure from systemd.
MACHINE=$(uname -m)
BIN_DESC=$(file actual-relay 2>/dev/null || echo unknown)
case "$MACHINE" in
  x86_64)          WANT='x86-64' ;;
  aarch64|arm64)   WANT='ARM aarch64' ;;
  armv6l|armv7l)   WANT='ARM,' ;;
  *)               WANT='' ;;
esac
if [ -n "$WANT" ] && ! printf '%s' "$BIN_DESC" | grep -qi "$WANT"; then
  echo "ERROR: ./actual-relay does not match this machine ($MACHINE):" >&2
  echo "  $BIN_DESC" >&2
  echo "Download/build the package for $MACHINE (see INSTALL.md)." >&2
  exit 1
fi
if ! command -v systemctl >/dev/null 2>&1; then
  echo "ERROR: systemd (systemctl) not found. This installer sets up" >&2
  echo "a systemd service; without systemd, run the binary directly:" >&2
  echo "  ./actual-relay --data-dir ./data --web-dir ./web --host 127.0.0.1" >&2
  exit 1
fi

if ! id "$SERVICE_USER" >/dev/null 2>&1; then
  useradd --system --no-create-home --shell /usr/sbin/nologin "$SERVICE_USER" \
    || fail_with_rollback "failed to create the $SERVICE_USER user"
fi

mkdir -p "$INSTALL_DIR" "$DATA_DIR/server-files" "$DATA_DIR/user-files" "$DATA_DIR/backups" \
  || fail_with_rollback "failed to create install/data directories"

# The version running before this install, for rollback
# verification (see rollback()). Must be read while the old
# relay is still up.
PREVIOUS_VERSION=$(health_version)

# Stop the relay BEFORE replacing its binary: copying over a
# running binary fails with "Text file busy". A fresh install has
# no service yet — the failure is harmless.
systemctl stop actual-relay || true

# Keep the running version for rollback before overwriting it.
# Every step here is guarded: a failure mid-save must roll back,
# not exit with a half-saved previous version (v0.1.7, R4-M4).
if [ -f "$INSTALL_DIR/actual-relay" ]; then
  cp "$INSTALL_DIR/actual-relay" "$INSTALL_DIR/actual-relay.prev" \
    || fail_with_rollback "failed to save the previous binary as actual-relay.prev"
  echo "Previous binary kept as $INSTALL_DIR/actual-relay.prev"
fi
if [ -d "$INSTALL_DIR/web" ]; then
  rm -rf "$INSTALL_DIR/web.prev" \
    || fail_with_rollback "failed to clear the old web.prev"
  mv "$INSTALL_DIR/web" "$INSTALL_DIR/web.prev" \
    || fail_with_rollback "failed to save the previous web client as web.prev"
  echo "Previous web client kept as $INSTALL_DIR/web.prev"
fi
# v0.1.7 (round-4 audit R4-M5): also keep the previous service
# file, backup service + timer and backup.sh — rollback restores
# them too, so a bad new unit file cannot strand the relay.
if [ -f "$SYSTEMD_DIR/actual-relay.service" ]; then
  cp "$SYSTEMD_DIR/actual-relay.service" "$SYSTEMD_DIR/actual-relay.service.prev" \
    || fail_with_rollback "failed to save the previous service file"
fi
if [ -f "$SYSTEMD_DIR/actual-relay-backup.service" ]; then
  cp "$SYSTEMD_DIR/actual-relay-backup.service" "$SYSTEMD_DIR/actual-relay-backup.service.prev" \
    || fail_with_rollback "failed to save the previous backup service file"
fi
if [ -f "$SYSTEMD_DIR/actual-relay-backup.timer" ]; then
  cp "$SYSTEMD_DIR/actual-relay-backup.timer" "$SYSTEMD_DIR/actual-relay-backup.timer.prev" \
    || fail_with_rollback "failed to save the previous backup timer file"
fi
if [ -f "$INSTALL_DIR/backup.sh" ]; then
  cp "$INSTALL_DIR/backup.sh" "$INSTALL_DIR/backup.sh.prev" \
    || fail_with_rollback "failed to save the previous backup.sh"
fi

cp actual-relay "$INSTALL_DIR/actual-relay" \
  || fail_with_rollback "failed to copy the new binary"
chmod 0755 "$INSTALL_DIR/actual-relay" \
  || fail_with_rollback "failed to chmod the new binary"
cp backup.sh "$INSTALL_DIR/backup.sh" \
  || fail_with_rollback "failed to copy backup.sh"
chmod 0755 "$INSTALL_DIR/backup.sh" \
  || fail_with_rollback "failed to chmod backup.sh"
if [ -d web ]; then
  cp -r web "$INSTALL_DIR/web" \
    || fail_with_rollback "failed to copy the new web client"
  chmod -R a+rX "$INSTALL_DIR/web" \
    || fail_with_rollback "failed to chmod the new web client"
else
  mkdir -p "$INSTALL_DIR/web" \
    || fail_with_rollback "failed to create the web directory"
  echo "NOTE: no web/ in this package — relay will sync mobile" >&2
  echo "clients only. Add the web client later (INSTALL.md)." >&2
fi
chown -R "$SERVICE_USER:$SERVICE_USER" "$DATA_DIR" \
  || fail_with_rollback "failed to chown $DATA_DIR"
chmod 0750 "$DATA_DIR" "$DATA_DIR/server-files" "$DATA_DIR/user-files" "$DATA_DIR/backups" \
  || fail_with_rollback "failed to chmod $DATA_DIR"
# The relay listens ONLY on 127.0.0.1:5006 (localhost) — see
# actual-relay.service. It is reached through Tailscale Serve on
# this Pi (HTTPS, tailnet only), not directly on :5006.

# Template the units for the chosen install/data dirs and user
# (defaults reproduce the shipped files exactly).
for unit in actual-relay.service actual-relay-backup.service actual-relay-backup.timer; do
  sed -e "s|/opt/actual-relay|$INSTALL_DIR|g" \
      -e "s|/data|$DATA_DIR|g" \
      -e "s|^User=actual|User=$SERVICE_USER|" \
      -e "s|^Group=actual|Group=$SERVICE_USER|" \
      "$unit" > "$SYSTEMD_DIR/$unit" \
    || fail_with_rollback "failed to install $unit"
done

# v0.1.7 (round-4 audit R4-M1): the Pi has no RTC, and
# `time-sync.target` alone does NOT wait for a synced clock — it
# is reached as soon as timesyncd starts. The unit that actually
# waits until the kernel clock is synchronised (and holds
# `time-sync.target` until then) is
# systemd-time-wait-sync.service, so enable it where it exists.
# This assumes systemd-timesyncd is the NTP service (Raspberry
# Pi OS default). Where the unit does not exist (older systemd),
# install continues — the service file's Wants/After on it are
# harmless no-ops there — but the clock gap stays open; see
# README ("no network at boot" behaviour). Enabling it is
# deliberately non-fatal: a failed enable must not roll back an
# otherwise good install.
if systemctl cat systemd-time-wait-sync.service >/dev/null 2>&1; then
  systemctl enable systemd-time-wait-sync.service || echo "WARNING: could not enable systemd-time-wait-sync.service; the relay may start with a wrong clock after a power cut until NTP syncs." >&2
else
  echo "NOTE: systemd-time-wait-sync.service is not available on this system; the relay will start without waiting for a synced clock (see README)." >&2
fi

systemctl daemon-reload \
  || fail_with_rollback "systemctl daemon-reload failed (bad service file?)"
systemctl enable --now actual-relay.service \
  || fail_with_rollback "failed to enable/start actual-relay.service"
systemctl enable --now actual-relay-backup.timer \
  || fail_with_rollback "failed to enable/start actual-relay-backup.timer"

echo "Waiting for the relay to answer /health ..."
if ! wait_for_health; then
  fail_with_rollback "relay did not come up after install. Check: sudo journalctl -u actual-relay -n 100"
fi
echo "Relay is up: $(curl -fsS http://127.0.0.1:5006/health)"

# Post-install version check: the running relay must report the
# version this package ships. A mismatch means the old binary is
# still running (or the wrong package was installed) — roll back.
if [ -n "$EXPECTED_VERSION" ]; then
  RUNNING_VERSION=$(health_version)
  if [ "$RUNNING_VERSION" != "$EXPECTED_VERSION" ]; then
    fail_with_rollback "version mismatch after install: expected $EXPECTED_VERSION, running relay reports '${RUNNING_VERSION:-<no answer>}'"
  fi
  echo "Version check passed: running $RUNNING_VERSION (expected $EXPECTED_VERSION)."
else
  echo "WARNING: no VERSION file in this package — skipping the post-install version check." >&2
fi

# First-run password setup (interactive; skipped if already bootstrapped).
# Deliberately NOT guarded by fail_with_rollback: the install is
# verified good by now, and a failed bootstrap (e.g. a too-short
# password) is post-install setup, not an install failure — it
# must not roll back a working relay.
if curl -fsS http://127.0.0.1:5006/account/needs-bootstrap | grep -q '"bootstrapped":false'; then
  echo
  echo "No server password is set yet. Choose one now (min. 8 characters)."
  echo "It will be stored only as an Argon2id hash on this machine."
  stty -echo 2>/dev/null || true
  printf 'Server password: '
  read -r PASSWORD
  stty echo 2>/dev/null || true
  echo
  # Build the JSON body without letting the password touch the shell history:
  # it is passed via stdin to python3, which posts it.
  printf '%s' "$PASSWORD" | python3 -c '
import json, sys, urllib.request
pw = sys.stdin.read()
req = urllib.request.Request(
    "http://127.0.0.1:5006/account/bootstrap",
    data=json.dumps({"password": pw}).encode(),
    headers={"Content-Type": "application/json"},
    method="POST",
)
try:
    print(urllib.request.urlopen(req, timeout=10).read().decode())
except urllib.error.HTTPError as e:
    print("bootstrap failed:", e.code, e.read().decode())
    raise SystemExit(1)
'
  unset PASSWORD
  echo "Password set. Log in via Tailscale Serve (see below)."
else
  echo "A server password is already set — leaving it unchanged."
fi

echo
echo "Done. The relay listens ONLY on http://127.0.0.1:5006"
echo "(localhost) — direct http://<this-host>:5006 will NOT connect."
echo "Previous version kept as $INSTALL_DIR/actual-relay.prev"
echo "(+ web.prev, service/timer/backup.sh .prev) — a future bad"
echo "upgrade rolls back to it automatically; reinstalling an old"
echo "package also works."
echo "Reach it through Tailscale Serve on this machine (HTTPS, tailnet"
echo "only, e.g. https://<tailscale-hostname>), which proxies to"
echo "http://127.0.0.1:5006. Point the Actual Budget iPhone app at"
echo "that Serve URL and log in with your server password."
echo
echo "Useful commands:"
echo "  sudo systemctl status actual-relay"
echo "  sudo journalctl -u actual-relay -f"
echo "  curl http://127.0.0.1:5006/health"
echo "  sudo $INSTALL_DIR/backup.sh   (manual backup; automatic daily 03:00)"
echo
echo "Do NOT port-forward 5006 on your router."
