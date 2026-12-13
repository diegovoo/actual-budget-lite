#!/bin/sh
# Rebuild the ARMv6 release binary for the Pi Zero W, from this directory.
# Run on the BUILD machine (not the Pi). Requires:
#   * Rust 1.100+ with the arm-unknown-linux-gnueabihf stdlib
#     (rustup: rustup target add arm-unknown-linux-gnueabihf)
#   * cargo-zigbuild 0.24.x and zig 0.18.0-dev on PATH
#     (cargo install cargo-zigbuild; zig in ~/workspace/.tools/)
#   * The `.2.31` suffix pins glibc 2.31 (Raspberry Pi OS Bullseye),
#     which also runs on Bookworm (2.36+). A binary linked against a
#     newer glibc than the Pi has will refuse to start — pinning is
#     essential (spec §7, risk 9).
#   * protoc for the build script (build.rs falls back to
#     ~/workspace/.tools/protoc/bin/protoc if PROTOC is unset).
#
# After building, the installable package is assembled in dist/:
#   dist/actual-relay  dist/install.sh  dist/actual-relay.service
#   dist/actual-relay-backup.service  dist/actual-relay-backup.timer
#   dist/backup.sh  dist/VERSION  dist/web/  (+ dist/SHA256SUMS)
# Copy dist/ to the Pi and run sudo ./install.sh there (see README).
set -eu
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$HOME/workspace/.tools/zig-x86_64-linux-0.18.0-dev.1452+1261d08ff:$PATH"
cargo zigbuild --release --target arm-unknown-linux-gnueabihf.2.31 "$@"
BIN=target/arm-unknown-linux-gnueabihf/release/actual-relay
ls -l "$BIN"
file "$BIN"
readelf -h "$BIN" | grep -E 'Machine|Entry'
# Sanity: no symbol may need glibc newer than the 2.31 pin.
MAX_GLIBC=$(readelf -V "$BIN" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -n 1)
if [ "$(printf 'GLIBC_2.31\n%s\n' "$MAX_GLIBC" | sort -V | tail -n 1)" != "GLIBC_2.31" ]; then
  echo "ERROR: binary needs $MAX_GLIBC (newer than the 2.31 pin)" >&2
  exit 1
fi
echo "max glibc needed: $MAX_GLIBC (pin 2.31 OK)"
# M2.6 (round-3 audit §4): assemble into dist.new/ and swap it in
# on success, instead of `rm -rf dist` first. If the build fails
# after the old `rm`, the previous package was gone from the build
# machine; now a failed build leaves the last good dist/ untouched.
rm -rf dist.new dist.old
mkdir -p dist.new/web
cp "$BIN" dist.new/actual-relay
# VERSION file: install.sh compares it with /health after install
# and rolls back on a mismatch (v0.1.5, round-2 audit §10).
grep '^version' Cargo.toml | head -1 | sed 's/version = "\(.*\)"/\1/' > dist.new/VERSION
cp install.sh actual-relay.service actual-relay-backup.service actual-relay-backup.timer backup.sh dist.new/
cp -r web/. dist.new/web/
chmod +x dist.new/actual-relay dist.new/install.sh dist.new/backup.sh
(cd dist.new && sha256sum actual-relay > SHA256SUMS)
mv dist dist.old 2>/dev/null || true
mv dist.new dist
rm -rf dist.old
echo "dist/ package:"
ls -l dist dist/web | head -30
cat dist/SHA256SUMS
