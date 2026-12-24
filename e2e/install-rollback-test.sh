#!/bin/sh
# Host test for install.sh's stop / .prev backup / version-check /
# rollback logic (round-2 audit §10, fixed in v0.1.5; reinforced
# in v0.1.7, round-4 audit R4-M4/R4-M5).
#
# install.sh is Pi-specific (systemd, /opt, root), so it cannot run
# as-is on the build machine. This test runs the REAL install.sh
# with:
#   * ACTUAL_INSTALL_DIR / ACTUAL_DATA_DIR / ACTUAL_SYSTEMD_DIR
#     pointed at temp dirs (env overrides install.sh honours),
#   * stub systemctl / curl / file / id / chown on PATH that fake
#     the Pi: systemctl logs calls and always succeeds, except
#     when a test marker (or a bad service file) makes
#     daemon-reload / enable fail; curl answers /health from the
#     installed binary: the good binary reports the package
#     version, anything else reports the test's HEALTH_VERSION
#     file (or nothing when HEALTH_STATE is down): so rollback's
#     version verification is exercised for real; file always
#     reports ARM; id reports root + the `actual` user existing;
#     chown is a no-op.
# The real cp / rm / mkdir / python3 / tar logic of install.sh runs.
#
# Scenarios:
#   1. Fresh install, healthy relay reporting the right version
#      -> exit 0, version check passed, no .prev (nothing to keep),
#      systemd-time-wait-sync enable attempted.
#   2. Upgrade with a bad new binary: /health still reports the
#      OLD version -> exit non-zero, rollback restores the previous
#      binary AND web client AND service/timer/backup.sh, and the
#      rollback verifies the restored version (0.1.5).
#   3. Upgrade where the relay never comes up -> exit non-zero,
#      rollback restores the previous binary, version verified.
#   4. Upgrade where `systemctl enable --now actual-relay.service`
#      fails -> exit non-zero, rollback restores everything
#      (v0.1.7 R4-M4: enable failures used to exit with the relay
#      stopped and no rollback).
#   5. Upgrade with a bad new service file (systemd rejects it at
#      daemon-reload) -> exit non-zero, rollback restores the
#      previous service file too (v0.1.7 R4-M5: the bad file used
#      to persist and break rollback's own start).
#   6. Upgrade where copying the new binary fails (source is a
#      directory) -> exit non-zero, rollback restores the previous
#      binary and web client (v0.1.7 R4-M4: cp failures used to
#      exit with a partial install and no rollback).
# Also asserts the service is stopped inside the script before the
# binary is replaced (the old "Text file busy" failure).
#
# Usage: sh e2e/install-rollback-test.sh
# Exits non-zero on any failed assertion.
set -u

CODE=$(cd "$(dirname "$0")/.." && pwd)
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT INT TERM
PKG="$TMP/pkg"
INSTALL="$TMP/install"
DATA="$TMP/data"
SYSD="$TMP/systemd"
STUBS="$TMP/stubs"
mkdir -p "$PKG/web" "$STUBS" "$SYSD"
export HEALTH_STATE="$TMP/health-state"   # "up" or "down"
export HEALTH_VERSION="$TMP/health-version"
export SYSTEMCTL_LOG="$TMP/systemctl.log"
echo up > "$HEALTH_STATE"
echo 0.1.5 > "$HEALTH_VERSION"
: > "$SYSTEMCTL_LOG"

# --- stubs -------------------------------------------------------------
cat > "$STUBS/systemctl" <<EOF
#!/bin/sh
echo "systemctl \$*" >> "$SYSTEMCTL_LOG"
# Fail daemon-reload when the installed service file is bad
# (simulates systemd rejecting a broken unit) or when the
# test's fail-daemon-reload marker exists.
if [ "\$1" = "daemon-reload" ]; then
  if [ -f "$TMP/fail-daemon-reload" ]; then exit 1; fi
  if grep -q "bad-service" "$SYSD/actual-relay.service" 2>/dev/null; then exit 1; fi
fi
# Fail enable --now when the test's marker exists.
if [ "\$1" = "enable" ] && [ "\$2" = "--now" ]; then
  if [ "\$3" = "actual-relay.service" ] && [ -f "$TMP/fail-enable-relay" ]; then exit 1; fi
  if [ "\$3" = "actual-relay-backup.timer" ] && [ -f "$TMP/fail-enable-timer" ]; then exit 1; fi
fi
exit 0
EOF
cat > "$STUBS/curl" <<'EOF'
#!/bin/sh
# Last argument is the URL.
for last; do :; done
case "$last" in
  *"/health"*)
    # The "running" version follows the installed binary: the
    # good binary reports the package version (0.1.5), anything
    # else reports the test's HEALTH_VERSION file, or nothing
    # when HEALTH_STATE is down. This is what lets rollback's
    # version verification be exercised: a rollback that
    # restores the good binary makes /health report 0.1.5 again.
    if [ -f "$INSTALL_DIR/actual-relay" ] && [ "$(sha256sum "$INSTALL_DIR/actual-relay" 2>/dev/null | cut -d' ' -f1)" = "$GOOD_SUM" ]; then
      printf '{"status":"ok","name":"actual-relay","version":"0.1.5","milestone":"M1+M2","target":"armv6","sync":"implemented"}\n'
      exit 0
    fi
    if [ "$(cat "$HEALTH_STATE" 2>/dev/null)" = "down" ]; then exit 22; fi
    v=$(cat "$HEALTH_VERSION" 2>/dev/null)
    printf '{"status":"ok","name":"actual-relay","version":"%s","milestone":"M1+M2","target":"armv6","sync":"implemented"}\n' "$v"
    ;;
  *"/account/needs-bootstrap"*)
    printf '{"status":"ok","data":{"bootstrapped":true}}\n'
    ;;
  *) printf '{}\n' ;;
esac
exit 0
EOF
cat > "$STUBS/file" <<'EOF'
#!/bin/sh
case "$(uname -m)" in
  x86_64)        echo "$1: ELF 64-bit LSB pie executable, x86-64, version 1 (SYSV)" ;;
  aarch64|arm64) echo "$1: ELF 64-bit LSB pie executable, ARM aarch64, version 1 (SYSV)" ;;
  *)             echo "$1: ELF 32-bit LSB executable, ARM, EABI5 version 1 (SYSV)" ;;
esac
EOF
cat > "$STUBS/id" <<'EOF'
#!/bin/sh
if [ "$1" = "-u" ]; then echo 0; exit 0; fi
exit 0
EOF
cat > "$STUBS/chown" <<'EOF'
#!/bin/sh
exit 0
EOF
chmod +x "$STUBS"/*

export PATH="$STUBS:/usr/bin:/bin"
export ACTUAL_INSTALL_DIR="$INSTALL"
export ACTUAL_DATA_DIR="$DATA"
export ACTUAL_SYSTEMD_DIR="$SYSD"
export INSTALL_DIR="$INSTALL"

FAILURES=0
check() {
  # check <name> <condition-command...>
  name=$1; shift
  if "$@" >/dev/null 2>&1; then
    echo "PASS $name"
  else
    echo "FAIL $name"
    FAILURES=$((FAILURES + 1))
  fi
}

# Package contents for scenario 1 (the "good" 0.1.5 build).
BIN="$CODE/target/release/actual-relay"
[ -x "$BIN" ] || BIN="$CODE/target/debug/actual-relay"
cp "$BIN" "$PKG/actual-relay"
cp "$CODE/backup.sh" "$CODE/install.sh" "$CODE/actual-relay.service" \
   "$CODE/actual-relay-backup.service" "$CODE/actual-relay-backup.timer" "$PKG/"
echo "web-v1" > "$PKG/web/index.html"
echo "0.1.5" > "$PKG/VERSION"
GOOD_SUM=$(sha256sum "$PKG/actual-relay" | cut -d' ' -f1)
export GOOD_SUM
GOOD_BACKUP_SUM=$(sha256sum "$PKG/backup.sh" | cut -d' ' -f1)

run_install() {
  (cd "$PKG" && sh install.sh >"$TMP/install-out.log" 2>&1; echo $? >"$TMP/install-rc")
  cat "$TMP/install-rc"
}

reset_markers() {
  rm -f "$TMP/fail-daemon-reload" "$TMP/fail-enable-relay" "$TMP/fail-enable-timer"
  echo up > "$HEALTH_STATE"
  echo 0.1.5 > "$HEALTH_VERSION"
  : > "$SYSTEMCTL_LOG"
}

echo "== Scenario 1: fresh install, healthy relay =="
RC=$(run_install)
check "scenario 1 exits 0" test "$RC" = "0"
check "scenario 1 version check passed" grep -q "Version check passed" "$TMP/install-out.log"
check "scenario 1 binary installed" test -x "$INSTALL/actual-relay"
check "scenario 1 no .prev on fresh install" test ! -e "$INSTALL/actual-relay.prev"
check "scenario 1 service stopped in-script" grep -q "stop actual-relay" "$SYSTEMCTL_LOG"
check "scenario 1 time-wait-sync enable attempted" grep -q "enable systemd-time-wait-sync.service" "$SYSTEMCTL_LOG"
check "scenario 1 service file waits for time-wait-sync" grep -q "systemd-time-wait-sync.service" "$SYSD/actual-relay.service"
check "scenario 1 unit files are mode 0644" sh -c '[ "$(stat -c %a "$1/actual-relay.service")" = "644" ] && [ "$(stat -c %a "$1/actual-relay-backup.timer")" = "644" ]' -- "$SYSD"
# Capture checksum of the installed (templated) service file for rollback checks.
GOOD_SERVICE_SUM=$(sha256sum "$SYSD/actual-relay.service" | cut -d' ' -f1)

echo "== Scenario 2: bad upgrade, /health still reports old version =="
echo "bad-binary-v2" > "$PKG/actual-relay"
echo "web-v2" > "$PKG/web/index.html"
reset_markers
echo "0.1.4" > "$HEALTH_VERSION"   # new binary never took over
RC=$(run_install)
check "scenario 2 exits non-zero" test "$RC" != "0"
check "scenario 2 reports version mismatch" grep -q "version mismatch" "$TMP/install-out.log"
check "scenario 2 rolls back" grep -q "ROLLBACK: restoring the previous version" "$TMP/install-out.log"
check "scenario 2 binary restored to previous" test "$(sha256sum "$INSTALL/actual-relay" | cut -d' ' -f1)" = "$GOOD_SUM"
check "scenario 2 web restored to previous" grep -q "web-v1" "$INSTALL/web/index.html"
check "scenario 2 service stopped in-script" grep -q "stop actual-relay" "$SYSTEMCTL_LOG"
check "scenario 2 rollback verifies restored version" grep -q "ROLLBACK: previous version 0.1.5 is back up" "$TMP/install-out.log"
check "scenario 2 service .prev kept in install dir" test -f "$INSTALL/actual-relay.service.prev"
check "scenario 2 backup timer .prev kept in install dir" test -f "$INSTALL/actual-relay-backup.timer.prev"
check "scenario 2 no .prev left in systemd dir" test ! -e "$SYSD/actual-relay.service.prev"
check "scenario 2 backup.sh .prev kept" test -f "$INSTALL/backup.sh.prev"
check "scenario 2 service file restored" test "$(sha256sum "$SYSD/actual-relay.service" | cut -d' ' -f1)" = "$GOOD_SERVICE_SUM"
check "scenario 2 restored unit file is mode 0644" test "$(stat -c %a "$SYSD/actual-relay.service")" = "644"
check "scenario 2 backup.sh restored" test "$(sha256sum "$INSTALL/backup.sh" | cut -d' ' -f1)" = "$GOOD_BACKUP_SUM"

echo "== Scenario 3: bad upgrade, relay never comes up =="
echo "bad-binary-v3" > "$PKG/actual-relay"
echo "web-v3" > "$PKG/web/index.html"
reset_markers
echo "down" > "$HEALTH_STATE"
RC=$(run_install)
check "scenario 3 exits non-zero" test "$RC" != "0"
check "scenario 3 reports relay did not come up" grep -q "did not come up" "$TMP/install-out.log"
check "scenario 3 rolls back" grep -q "ROLLBACK: restoring the previous version" "$TMP/install-out.log"
check "scenario 3 binary restored to previous" test "$(sha256sum "$INSTALL/actual-relay" | cut -d' ' -f1)" = "$GOOD_SUM"
check "scenario 3 web restored to previous" grep -q "web-v1" "$INSTALL/web/index.html"
check "scenario 3 rollback verifies restored version" grep -q "ROLLBACK: previous version 0.1.5 is back up" "$TMP/install-out.log"

echo "== Scenario 4: enable --now actual-relay.service fails =="
cp "$BIN" "$PKG/actual-relay"
echo "web-v4" > "$PKG/web/index.html"
reset_markers
touch "$TMP/fail-enable-relay"
RC=$(run_install)
check "scenario 4 exits non-zero" test "$RC" != "0"
check "scenario 4 reports enable failure" grep -q "failed to enable/start actual-relay.service" "$TMP/install-out.log"
check "scenario 4 rolls back" grep -q "ROLLBACK: restoring the previous version" "$TMP/install-out.log"
check "scenario 4 binary restored to previous" test "$(sha256sum "$INSTALL/actual-relay" | cut -d' ' -f1)" = "$GOOD_SUM"
check "scenario 4 web restored to previous" grep -q "web-v1" "$INSTALL/web/index.html"
check "scenario 4 rollback verifies restored version" grep -q "ROLLBACK: previous version 0.1.5 is back up" "$TMP/install-out.log"

echo "== Scenario 5: bad new service file (daemon-reload rejects it) =="
cp "$BIN" "$PKG/actual-relay"
echo "web-v5" > "$PKG/web/index.html"
printf '# bad-service: this unit file is broken\n[Unit]\nDescription=bad-service\n' > "$PKG/actual-relay.service"
reset_markers
RC=$(run_install)
check "scenario 5 exits non-zero" test "$RC" != "0"
check "scenario 5 reports daemon-reload failure" grep -q "daemon-reload failed" "$TMP/install-out.log"
check "scenario 5 rolls back" grep -q "ROLLBACK: restoring the previous version" "$TMP/install-out.log"
check "scenario 5 binary restored to previous" test "$(sha256sum "$INSTALL/actual-relay" | cut -d' ' -f1)" = "$GOOD_SUM"
check "scenario 5 web restored to previous" grep -q "web-v1" "$INSTALL/web/index.html"
check "scenario 5 bad service file NOT left in place" sh -c "! grep -q bad-service $SYSD/actual-relay.service"
check "scenario 5 service file restored to previous" test "$(sha256sum "$SYSD/actual-relay.service" | cut -d' ' -f1)" = "$GOOD_SERVICE_SUM"
check "scenario 5 rollback verifies restored version" grep -q "ROLLBACK: previous version 0.1.5 is back up" "$TMP/install-out.log"
# Restore the good service file in the package for the next scenario.
cp "$CODE/actual-relay.service" "$PKG/actual-relay.service"

echo "== Scenario 6: copying the new binary fails =="
rm "$PKG/actual-relay"
mkdir "$PKG/actual-relay"   # cp of a directory (without -r) fails
echo "web-v6" > "$PKG/web/index.html"
reset_markers
RC=$(run_install)
check "scenario 6 exits non-zero" test "$RC" != "0"
check "scenario 6 reports copy failure" grep -q "failed to copy the new binary" "$TMP/install-out.log"
check "scenario 6 rolls back" grep -q "ROLLBACK: restoring the previous version" "$TMP/install-out.log"
check "scenario 6 binary restored to previous" test "$(sha256sum "$INSTALL/actual-relay" | cut -d' ' -f1)" = "$GOOD_SUM"
check "scenario 6 web restored to previous" grep -q "web-v1" "$INSTALL/web/index.html"
check "scenario 6 rollback verifies restored version" grep -q "ROLLBACK: previous version 0.1.5 is back up" "$TMP/install-out.log"

echo "== Scenario 7: web-less release tarball upgrade preserves existing web/ =="
rm -rf "$PKG/actual-relay" "$PKG/web"
cp "$BIN" "$PKG/actual-relay"
reset_markers
RC=$(run_install)
check "scenario 7 exits 0" test "$RC" = "0"
check "scenario 7 preserves existing web client" grep -q "web-v1" "$INSTALL/web/index.html"
check "scenario 7 logs web preservation" grep -q "Preserved existing web client" "$TMP/install-out.log"

echo
if [ "$FAILURES" -ne 0 ]; then
  echo "INSTALL ROLLBACK TEST FAILED: $FAILURES checks failed"
  echo "--- last install output ---"
  cat "$TMP/install-out.log"
  exit 1
fi
echo "INSTALL ROLLBACK TEST OK: all checks passed"
