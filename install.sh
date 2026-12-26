#!/bin/sh
# Install or upgrade Actual Budget Lite (`actual-relay`) on systemd Linux.
#
# Run ON THE TARGET MACHINE as root (`sudo ./install.sh`) from a package
# directory containing `actual-relay`, unit files, `backup.sh`, and optional
# `web/`. Prebuilt GitHub Release tarballs omit `web/`; on upgrade, an
# existing `$INSTALL_DIR/web` is preserved automatically.
#
# Overrides (defaults):
#   ACTUAL_INSTALL_DIR=/opt/actual-relay
#   ACTUAL_DATA_DIR=/data
#   ACTUAL_SERVICE_USER=actual
#   ACTUAL_SYSTEMD_DIR=/etc/systemd/system
set -eu

INSTALL_DIR=${ACTUAL_INSTALL_DIR:-/opt/actual-relay}
DATA_DIR=${ACTUAL_DATA_DIR:-/data}
SYSTEMD_DIR=${ACTUAL_SYSTEMD_DIR:-/etc/systemd/system}
SERVICE_USER=${ACTUAL_SERVICE_USER:-actual}

# Guard override paths against whitespace or sed delimiter characters.
for p in "$INSTALL_DIR" "$DATA_DIR" "$SYSTEMD_DIR" "$SERVICE_USER"; do
  case "$p" in
    *[[:space:]]*|*"|"*|*"&"*|"")
      echo "ERROR: invalid override value '$p' (must be non-empty without whitespace, '|', or '&')" >&2
      exit 1
      ;;
  esac
done

EXPECTED_VERSION=""
if [ -f VERSION ]; then
  EXPECTED_VERSION=$(cat VERSION)
fi

PREVIOUS_VERSION=""
SNAPSHOT_READY=0
UNITS_ENABLED=0

health_version() {
  curl -fsS http://127.0.0.1:5006/health 2>/dev/null | python3 -c '
import json, sys
try:
    print(json.load(sys.stdin).get("version", ""))
except Exception:
    print("")
' 2>/dev/null || true
}

wait_for_health() {
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    if curl -fsS http://127.0.0.1:5006/health >/dev/null 2>&1; then
      return 0
    fi
    sleep 1
  done
  return 1
}

# Atomically save a file into a .prev path (hardlink when possible, else tmp+mv).
save_prev_file() {
  src=$1
  dst=$2
  tmp="$dst.tmp.$$"
  rm -f "$tmp"
  if ln "$src" "$tmp" 2>/dev/null || cp "$src" "$tmp"; then
    mv "$tmp" "$dst" && return 0
  fi
  rm -f "$tmp"
  return 1
}

# Atomically install a file via temp file + chmod + mv.
install_file() {
  src=$1
  dst=$2
  mode=$3
  tmp="$dst.tmp.$$"
  rm -f "$tmp"
  if cp "$src" "$tmp" && chmod "$mode" "$tmp" && mv "$tmp" "$dst"; then
    return 0
  fi
  rm -f "$tmp"
  return 1
}

rollback() {
  # Only roll back to a snapshot captured during THIS run so an early failure
  # can never downgrade a healthy install to a stale older .prev.
  if [ "$SNAPSHOT_READY" -ne 1 ] || [ ! -f "$INSTALL_DIR/actual-relay.prev" ]; then
    echo "ROLLBACK: no snapshot from this run; stopping newly enabled units if any." >&2
    if [ "$UNITS_ENABLED" -eq 1 ]; then
      systemctl disable --now actual-relay.service 2>/dev/null || true
      systemctl disable --now actual-relay-backup.timer 2>/dev/null || true
    fi
    return 1
  fi
  echo "ROLLBACK: restoring the previous version (actual-relay.prev / web.prev / service + timer + backup.sh .prev) ..." >&2
  systemctl stop actual-relay || true

  # 1. Core binary (critical)
  if ! install_file "$INSTALL_DIR/actual-relay.prev" "$INSTALL_DIR/actual-relay" 0755; then
    echo "ROLLBACK FAILED: could not restore actual-relay.prev" >&2
    return 1
  fi

  # 2. Core web client (if a previous web dir exists in web.prev)
  if [ -d "$INSTALL_DIR/web.prev" ]; then
    if [ -e "$INSTALL_DIR/web" ]; then
      if ! rm -rf "$INSTALL_DIR/web"; then
        echo "ROLLBACK FAILED: could not clear $INSTALL_DIR/web before restoring web.prev" >&2
        return 1
      fi
    fi
    if ! mv "$INSTALL_DIR/web.prev" "$INSTALL_DIR/web"; then
      echo "ROLLBACK FAILED: could not restore web.prev" >&2
      return 1
    fi
  fi

  # 3. Core relay systemd service (critical)
  core_prev=""
  if [ -f "$INSTALL_DIR/actual-relay.service.prev" ]; then
    core_prev="$INSTALL_DIR/actual-relay.service.prev"
  elif [ -f "$SYSTEMD_DIR/actual-relay.service.prev" ]; then
    core_prev="$SYSTEMD_DIR/actual-relay.service.prev"
  fi
  if [ -n "$core_prev" ]; then
    if ! install_file "$core_prev" "$SYSTEMD_DIR/actual-relay.service" 0644; then
      echo "ROLLBACK FAILED: could not restore actual-relay.service.prev" >&2
      return 1
    fi
  fi

  # 4. Ancillary backup units & script (best-effort: warn on failure, never
  #    prevent restarting the core relay).
  for unit in actual-relay-backup.service actual-relay-backup.timer; do
    prev=""
    if [ -f "$INSTALL_DIR/$unit.prev" ]; then
      prev="$INSTALL_DIR/$unit.prev"
    elif [ -f "$SYSTEMD_DIR/$unit.prev" ]; then
      prev="$SYSTEMD_DIR/$unit.prev"
    fi
    if [ -n "$prev" ]; then
      if ! install_file "$prev" "$SYSTEMD_DIR/$unit" 0644; then
        echo "ROLLBACK WARNING: could not restore $unit.prev" >&2
      fi
    fi
  done
  if [ -f "$INSTALL_DIR/backup.sh.prev" ]; then
    if ! install_file "$INSTALL_DIR/backup.sh.prev" "$INSTALL_DIR/backup.sh" 0755; then
      echo "ROLLBACK WARNING: could not restore backup.sh.prev" >&2
    fi
  fi

  systemctl daemon-reload || true
  systemctl start actual-relay || systemctl restart actual-relay || true
  if ! wait_for_health; then
    echo "ROLLBACK FAILED: even the previous version does not answer /health. Check: sudo journalctl -u actual-relay -n 100" >&2
    return 1
  fi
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

fail_with_rollback() {
  echo "ERROR: $1" >&2
  rollback || true
  exit 1
}

if [ "$(id -u)" -ne 0 ]; then
  echo "Run as root (sudo ./install.sh)" >&2
  exit 1
fi

if [ ! -e actual-relay ]; then
  echo "ERROR: ./actual-relay not found in $(pwd)" >&2
  exit 1
fi

# Refuse a binary built for the wrong CPU early (when `file` is available).
if [ -f actual-relay ] && command -v file >/dev/null 2>&1; then
  MACHINE=$(uname -m)
  BIN_DESC=$(file actual-relay 2>/dev/null || echo "")
  case "$MACHINE" in
    x86_64)        WANT='x86-64' ;;
    aarch64|arm64) WANT='ARM aarch64' ;;
    armv6l|armv7l) WANT='ARM,' ;;
    *)             WANT='' ;;
  esac
  if [ -n "$WANT" ] && [ -n "$BIN_DESC" ] && ! printf '%s' "$BIN_DESC" | grep -qi "$WANT"; then
    echo "ERROR: ./actual-relay does not match this machine ($MACHINE):" >&2
    echo "  $BIN_DESC" >&2
    echo "Download/build the package for $MACHINE (see INSTALL.md)." >&2
    exit 1
  fi
fi

if ! command -v systemctl >/dev/null 2>&1; then
  echo "ERROR: systemd (systemctl) not found. Run the binary directly:" >&2
  echo "  ./actual-relay --data-dir ./data --web-dir ./web --host 127.0.0.1" >&2
  exit 1
fi

if ! command -v python3 >/dev/null 2>&1 || ! python3 -c 'import sqlite3' >/dev/null 2>&1; then
  echo "ERROR: python3 with sqlite3 support is required (for backups and health checks)." >&2
  exit 1
fi

# Capture currently running version BEFORE any mutation.
PREVIOUS_VERSION=$(health_version)

if ! id "$SERVICE_USER" >/dev/null 2>&1; then
  useradd --system --no-create-home --shell /usr/sbin/nologin "$SERVICE_USER" || {
    echo "ERROR: failed to create the $SERVICE_USER user" >&2
    exit 1
  }
fi

mkdir -p "$INSTALL_DIR" "$DATA_DIR/server-files" "$DATA_DIR/user-files" "$DATA_DIR/backups" || {
  echo "ERROR: failed to create install/data directories" >&2
  exit 1
}

# Stop the relay BEFORE replacing its binary ("Text file busy").
systemctl stop actual-relay || true

# Snapshot the currently installed package into .prev atomically.
if [ -f "$INSTALL_DIR/actual-relay" ]; then
  save_prev_file "$INSTALL_DIR/actual-relay" "$INSTALL_DIR/actual-relay.prev" \
    || fail_with_rollback "failed to save the previous binary as actual-relay.prev"
  echo "Previous binary kept as $INSTALL_DIR/actual-relay.prev"
  SNAPSHOT_READY=1
fi
if [ -d "$INSTALL_DIR/web" ]; then
  rm -rf "$INSTALL_DIR/web.prev" \
    || fail_with_rollback "failed to clear the old web.prev"
  mv "$INSTALL_DIR/web" "$INSTALL_DIR/web.prev" \
    || fail_with_rollback "failed to save the previous web client as web.prev"
  echo "Previous web client kept as $INSTALL_DIR/web.prev"
fi
for unit in actual-relay.service actual-relay-backup.service actual-relay-backup.timer; do
  if [ -f "$SYSTEMD_DIR/$unit" ]; then
    save_prev_file "$SYSTEMD_DIR/$unit" "$INSTALL_DIR/$unit.prev" \
      || fail_with_rollback "failed to save the previous $unit"
  fi
done
if [ -f "$INSTALL_DIR/backup.sh" ]; then
  save_prev_file "$INSTALL_DIR/backup.sh" "$INSTALL_DIR/backup.sh.prev" \
    || fail_with_rollback "failed to save the previous backup.sh"
fi

# Install new binary, backup script, and web client.
install_file actual-relay "$INSTALL_DIR/actual-relay" 0755 \
  || fail_with_rollback "failed to copy the new binary"
install_file backup.sh "$INSTALL_DIR/backup.sh" 0755 \
  || fail_with_rollback "failed to copy backup.sh"

if [ -f web/index.html ]; then
  cp -r web "$INSTALL_DIR/web" \
    || fail_with_rollback "failed to copy the new web client"
  chmod -R a+rX "$INSTALL_DIR/web" \
    || fail_with_rollback "failed to chmod the new web client"
elif [ -f "$INSTALL_DIR/web.prev/index.html" ]; then
  # Prebuilt GitHub Release tarballs omit web/. Move the existing web tree
  # back in place (instant rename, zero SD copy wear).
  mv "$INSTALL_DIR/web.prev" "$INSTALL_DIR/web" \
    || fail_with_rollback "failed to preserve the existing web client"
  echo "Preserved existing web client from $INSTALL_DIR/web.prev"
else
  mkdir -p "$INSTALL_DIR/web" \
    || fail_with_rollback "failed to create the web directory"
  echo "NOTE: no web/ in this package, relay will sync mobile" >&2
  echo "clients only. Add the web client later (INSTALL.md)." >&2
fi

# Avoid walking all blobs/backups with recursive chown on every upgrade if
# $DATA_DIR is already owned by $SERVICE_USER.
CUR_OWNER=$(stat -c '%U:%G' "$DATA_DIR" 2>/dev/null || echo "")
if [ "$CUR_OWNER" != "$SERVICE_USER:$SERVICE_USER" ]; then
  chown -R "$SERVICE_USER:$SERVICE_USER" "$DATA_DIR" \
    || fail_with_rollback "failed to chown $DATA_DIR"
else
  chown "$SERVICE_USER:$SERVICE_USER" "$DATA_DIR" "$DATA_DIR/server-files" "$DATA_DIR/user-files" "$DATA_DIR/backups" \
    || fail_with_rollback "failed to chown top-level data directories"
fi
chmod 0750 "$DATA_DIR" "$DATA_DIR/server-files" "$DATA_DIR/user-files" "$DATA_DIR/backups" \
  || fail_with_rollback "failed to chmod $DATA_DIR"

for unit in actual-relay.service actual-relay-backup.service actual-relay-backup.timer; do
  tmp_unit="$SYSTEMD_DIR/$unit.tmp.$$"
  sed -e "s|/opt/actual-relay|$INSTALL_DIR|g" \
      -e "s|/data|$DATA_DIR|g" \
      -e "s|^User=actual|User=$SERVICE_USER|" \
      -e "s|^Group=actual|Group=$SERVICE_USER|" \
      "$unit" > "$tmp_unit" \
    || { rm -f "$tmp_unit"; fail_with_rollback "failed to render $unit"; }
  chmod 0644 "$tmp_unit" \
    || { rm -f "$tmp_unit"; fail_with_rollback "failed to chmod $unit"; }
  mv "$tmp_unit" "$SYSTEMD_DIR/$unit" \
    || { rm -f "$tmp_unit"; fail_with_rollback "failed to install $unit"; }
done

if systemctl cat systemd-time-wait-sync.service >/dev/null 2>&1; then
  systemctl enable systemd-time-wait-sync.service || echo "WARNING: could not enable systemd-time-wait-sync.service; the relay may start with a wrong clock after a power cut until NTP syncs." >&2
else
  echo "NOTE: systemd-time-wait-sync.service is not available on this system; the relay will start without waiting for a synced clock (see README)." >&2
fi

systemctl daemon-reload \
  || fail_with_rollback "systemctl daemon-reload failed (bad service file?)"
systemctl enable --now actual-relay.service \
  || fail_with_rollback "failed to enable/start actual-relay.service"
UNITS_ENABLED=1
systemctl enable --now actual-relay-backup.timer \
  || fail_with_rollback "failed to enable/start actual-relay-backup.timer"

echo "Waiting for the relay to answer /health ..."
if ! wait_for_health; then
  fail_with_rollback "relay did not come up after install. Check: sudo journalctl -u actual-relay -n 100"
fi
echo "Relay is up: $(curl -fsS http://127.0.0.1:5006/health)"

if [ -n "$EXPECTED_VERSION" ]; then
  RUNNING_VERSION=$(health_version)
  if [ "$RUNNING_VERSION" != "$EXPECTED_VERSION" ]; then
    fail_with_rollback "version mismatch after install: expected $EXPECTED_VERSION, running relay reports '${RUNNING_VERSION:-<no answer>}'"
  fi
  echo "Version check passed: running $RUNNING_VERSION (expected $EXPECTED_VERSION)."
else
  echo "WARNING: no VERSION file in this package, skipping the post-install version check." >&2
fi

# Optional interactive first-run password setup (non-fatal; restores stty echo
# even on Ctrl-C or EOF).
if curl -fsS http://127.0.0.1:5006/account/needs-bootstrap | grep -q '"bootstrapped":false'; then
  echo
  echo "No server password is set yet. Choose one now (or press Ctrl-C to set it later)."
  echo "It will be stored only as an Argon2id hash on this machine."
  trap 'stty echo 2>/dev/null || true; echo' EXIT INT TERM
  stty -echo 2>/dev/null || true
  printf 'Server password: '
  if read -r PASSWORD; then
    stty echo 2>/dev/null || true
    trap - EXIT INT TERM
    echo
    if [ -n "$PASSWORD" ]; then
      if printf '%s' "$PASSWORD" | python3 -c '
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
'; then
        echo "Password set. Log in via your HTTPS reverse proxy / Tailscale Serve."
      else
        echo "WARNING: password bootstrap failed; the relay is installed and running. Set it via the web UI or /account/bootstrap." >&2
      fi
    else
      echo "Skipped empty password; set it via the web UI or /account/bootstrap."
    fi
    unset PASSWORD
  else
    stty echo 2>/dev/null || true
    trap - EXIT INT TERM
    echo
    echo "Skipped password prompt; set it via the web UI or /account/bootstrap."
  fi
else
  echo "A server password is already set, leaving it unchanged."
fi

echo
echo "Done. The relay listens ONLY on http://127.0.0.1:5006 (localhost)."
echo "Previous version kept under $INSTALL_DIR/*.prev for automatic rollback."
echo "Useful commands:"
echo "  sudo systemctl status actual-relay"
echo "  sudo journalctl -u actual-relay -f"
echo "  curl http://127.0.0.1:5006/health"
echo "  sudo $INSTALL_DIR/backup.sh   (manual backup; automatic daily 03:00)"
echo
echo "Do NOT port-forward 5006 on your router."
