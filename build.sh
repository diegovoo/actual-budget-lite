#!/bin/sh
# Build actual-relay and assemble an installable package in dist/.
#
#   ./build.sh                 # native build for this machine
#   TARGET=arm-unknown-linux-gnueabihf ./build.sh   # Pi Zero W (ARMv6)
#   TARGET=aarch64-unknown-linux-gnu ./build.sh     # 64-bit ARM
#   TARGET=x86_64-unknown-linux-gnu ./build.sh      # 64-bit x86
#
# Cross builds use cargo-zigbuild (cargo install cargo-zigbuild,
# plus zig on PATH) and pin glibc 2.31 so binaries run on older
# distros (Raspberry Pi OS Bullseye and newer). Native builds use
# plain cargo. Requires protoc (apt install protobuf-compiler).
#
# Package layout: dist/actual-relay, dist/install.sh, dist/backup.sh,
# dist/*.service, dist/*.timer, dist/VERSION, dist/SHA256SUMS and
# dist/web/ if a web/ directory exists here (see
# scripts/fetch-web-client.sh; mobile-only installs don't need it).
# Copy dist/ to the target machine and run sudo ./install.sh there.
set -eu
cd "$(dirname "$0")"
TARGET=${TARGET:-}
GLIBC=${GLIBC:-2.31}

export RUSTFLAGS="${RUSTFLAGS:-} -C force-unwind-tables=no"
if [ -n "$TARGET" ]; then
  cargo zigbuild --release --locked --target "$TARGET.$GLIBC" "$@"
  BIN="target/$TARGET/release/actual-relay"
else
  cargo build --release --locked "$@"
  BIN="target/release/actual-relay"
fi
ls -l "$BIN"
file "$BIN" || true
if command -v readelf >/dev/null 2>&1; then
  MAX_GLIBC=$(readelf -V "$BIN" 2>/dev/null | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -n 1 || true)
  [ -n "$MAX_GLIBC" ] && echo "max glibc needed: $MAX_GLIBC"
  if [ -n "$TARGET" ] && [ -n "$MAX_GLIBC" ] && \
     [ "$(printf 'GLIBC_%s\n%s\n' "$GLIBC" "$MAX_GLIBC" | sort -V | tail -n 1)" != "GLIBC_$GLIBC" ]; then
    echo "ERROR: binary needs $MAX_GLIBC (newer than the $GLIBC pin)" >&2
    exit 1
  fi
fi

# Assemble into dist.new/ and swap, so a failed build leaves the
# last good dist/ untouched.
rm -rf dist.new dist.old
mkdir -p dist.new
cp "$BIN" dist.new/actual-relay
grep '^version' Cargo.toml | head -1 | sed 's/version = "\(.*\)"/\1/' > dist.new/VERSION
cp install.sh actual-relay.service actual-relay-backup.service \
   actual-relay-backup.timer backup.sh dist.new/
if [ -d web ]; then
  mkdir -p dist.new/web
  cp -r web/. dist.new/web/
else
  echo "NOTE: no web/ directory, packaging without the web client" >&2
  echo "      (mobile clients still work; see scripts/fetch-web-client.sh)" >&2
fi
chmod +x dist.new/actual-relay dist.new/install.sh dist.new/backup.sh
(cd dist.new && sha256sum actual-relay > SHA256SUMS)
mv dist dist.old 2>/dev/null || true
mv dist.new dist
rm -rf dist.old
echo "dist/ package:"
ls -l dist
cat dist/SHA256SUMS
