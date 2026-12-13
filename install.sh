#!/bin/sh
# Install the Actual Budget Rust relay (M1+M2) on a Raspberry Pi Zero W.
#
# Run this ON THE PI, as a user with sudo, from the directory that
# contains this script, the prebuilt `actual-relay` binary and `web/`:
#
#   scp -r . pi@<pi-host>:~/actual-relay-pkg
#   ssh pi@<pi-host>
#   cd ~/actual-relay-pkg
#   sudo ./install.sh
#
# What it does:
#   1. Copies actual-relay to /opt/actual-relay/actual-relay
#      (mode 0755, owned by root) and web/ to /opt/actual-relay/web.
#   2. Creates /data/server-files and /data/user-files (mode 0750,
#      owned by the `actual` user it creates if missing). Your budget
#      data lives in /data — never in the install directory.
#   3. Installs actual-relay.service (+ a daily 03:00 backup timer
#      that keeps 7 backups in /data/backups) and starts the relay.
#   4. Prompts you (interactively, password is not echoed and is not
#      written to any file) to set the server password via
#      POST /account/bootstrap. Skip with Ctrl-C and set it later:
#      curl -X POST http://localhost:5006/account/bootstrap \
#        -H 'Content-Type: application/json' \
#        -d '{"password": "a-long-password"}'
#      The password is stored only as an Argon2id hash in
#      /data/server-files/account.sqlite, on the Pi. Nobody else
#      (including Muse) sees it.
#
# To uninstall: sudo systemctl stop actual-relay; sudo systemctl
# disable actual-relay; sudo rm /etc/systemd/system/actual-relay.service
# /opt/actual-relay -r. /data is left untouched — delete it yourself
# if you really want your budgets gone.
set -eu

INSTALL_DIR=/opt/actual-relay
DATA_DIR=/data
SERVICE_USER=actual

if [ "$(id -u)" -ne 0 ]; then
  echo "Run as root (sudo ./install.sh)" >&2
  exit 1
fi

# The binary must be the ARMv6 build: refuse an x86_64 binary early.
if ! file actual-relay | grep -qi 'ARM'; then
  echo "ERROR: ./actual-relay does not look like an ARM binary:" >&2
  file actual-relay >&2
  echo "Rebuild with: cargo zigbuild --release --target arm-unknown-linux-gnueabihf.2.31" >&2
  exit 1
fi

if ! id "$SERVICE_USER" >/dev/null 2>&1; then
  useradd --system --no-create-home --shell /usr/sbin/nologin "$SERVICE_USER"
fi

mkdir -p "$INSTALL_DIR" "$DATA_DIR/server-files" "$DATA_DIR/user-files" "$DATA_DIR/backups"
cp actual-relay "$INSTALL_DIR/actual-relay"
chmod 0755 "$INSTALL_DIR/actual-relay"
cp backup.sh "$INSTALL_DIR/backup.sh"
chmod 0755 "$INSTALL_DIR/backup.sh"
rm -rf "$INSTALL_DIR/web"
cp -r web "$INSTALL_DIR/web"
chmod -R a+rX "$INSTALL_DIR/web"
chown -R "$SERVICE_USER:$SERVICE_USER" "$DATA_DIR"
chmod 0750 "$DATA_DIR" "$DATA_DIR/server-files" "$DATA_DIR/user-files" "$DATA_DIR/backups"
# Tailscale (if installed) also needs to read nothing here; the relay
# only listens on 0.0.0.0:5006 for LAN/Tailscale clients.

cp actual-relay.service /etc/systemd/system/actual-relay.service
cp actual-relay-backup.service actual-relay-backup.timer /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now actual-relay.service
systemctl enable --now actual-relay-backup.timer

echo "Waiting for the relay to answer /health ..."
for _ in 1 2 3 4 5 6 7 8 9 10; do
  if curl -fsS http://127.0.0.1:5006/health >/dev/null 2>&1; then
    break
  fi
  sleep 1
done
curl -fsS http://127.0.0.1:5006/health || {
  echo "ERROR: relay did not come up. Check: sudo journalctl -u actual-relay -n 100" >&2
  exit 1
}
echo "Relay is up: $(curl -fsS http://127.0.0.1:5006/health)"

# First-run password setup (interactive; skipped if already bootstrapped).
if curl -fsS http://127.0.0.1:5006/account/needs-bootstrap | grep -q '"bootstrapped":false'; then
  echo
  echo "No server password is set yet. Choose one now (min. 8 characters)."
  echo "It will be stored only as an Argon2id hash on this Pi."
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
  echo "Password set. Log in from your iPhone at http://<pi-address>:5006"
else
  echo "A server password is already set — leaving it unchanged."
fi

echo
echo "Done. Your relay is at:"
for ip in $(hostname -I); do
  echo "  http://$ip:5006"
done
echo
echo "Open that address on your iPhone (same Wi-Fi) and log in with"
echo "the password you just set. Your budgets sync from the official"
echo "Actual Budget iPhone app pointed at this address."
echo
echo "Useful commands:"
echo "  sudo systemctl status actual-relay"
echo "  sudo journalctl -u actual-relay -f"
echo "  curl http://127.0.0.1:5006/health"
echo "  sudo /opt/actual-relay/backup.sh   (manual backup; automatic daily 03:00)"
echo
echo "Optional later step — Tailscale (reach the relay away from home):"
echo "  install Tailscale on the Pi, then open http://<tailscale-ip>:5006."
echo "  Do NOT port-forward 5006 on your router."
