#!/bin/sh
# Fetch + build the pinned official Actual web client into ./web/.
#
#   ./scripts/fetch-web-client.sh [version]   # default 26.12.0
#
# Needs git, Node (current LTS) and Yarn 4 (via corepack) on the
# BUILD machine: not on the machine that runs the relay. The
# client is MIT-licensed by the Actual Budget contributors and is
# not part of this repository; this script just automates the
# upstream build so you don't have to piece it together by hand.
# Mobile-only users can skip this entirely.
set -eu
REPO_ROOT=$(cd "$(dirname "$0")/.." && pwd -P)
cd "$REPO_ROOT"
VERSION=${1:-26.12.0}
WORK=${WEB_CLIENT_WORKDIR:-"$REPO_ROOT/.web-client-build"}
case "$WORK" in
  /*) ;;
  *)  WORK="$REPO_ROOT/$WORK" ;;
esac

command -v git >/dev/null || { echo "git is required" >&2; exit 1; }
command -v node >/dev/null || { echo "Node.js is required" >&2; exit 1; }
if ! command -v yarn >/dev/null 2>&1; then
  command -v corepack >/dev/null && corepack enable || {
    echo "Yarn 4 is required (install Node with corepack, or yarn)" >&2; exit 1; }
fi

if [ -d "$WORK/actual/.git" ]; then
  git -C "$WORK/actual" fetch --depth 1 origin "tag" "v$VERSION"
  git -C "$WORK/actual" checkout -f "v$VERSION"
else
  mkdir -p "$WORK"
  git clone --depth 1 --branch "v$VERSION" \
    https://github.com/actualbudget/actual "$WORK/actual"
fi
cd "$WORK/actual"
yarn install
./bin/package-browser --skip-translations
OUT=packages/desktop-client/build
[ -f "$OUT/index.html" ] || { echo "ERROR: expected $OUT/index.html" >&2; exit 1; }
cd "$REPO_ROOT"
rm -rf web.new
mkdir -p web.new
cp -r "$WORK/actual/$OUT/." web.new/
rm -rf web.old
mv web web.old 2>/dev/null || true
mv web.new web
rm -rf web.old
echo "Web client v$VERSION installed into ./web ($(du -sh web | cut -f1))"
echo "Rebuild the package (./build.sh) or copy web/ next to the binary."
