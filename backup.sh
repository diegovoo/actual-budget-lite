#!/bin/sh
# backup.sh: back up the relay's data under $ACTUAL_DATA_DIR (default /data).
#
# What it backs up:
#   * server-files/account.sqlite : password hash, sessions, file registry
#   * user-files/<file-id>.blob   : immutable budget snapshots
#   * user-files/group-*.sqlite   : per-group sync message logs + Merkle tries
#
# Note: online backup copies SQLite DBs sequentially via sqlite3's online
# backup API while the relay stays running (safe against torn SQLite pages,
# though not a single atomic point-in-time snapshot across separate DB files).
#
# Restore (VERIFY checksum FIRST before touching live data or WAL sidecars):
#   cd /data/backups && sudo sha256sum -c actual-relay-<stamp>.tar.gz.sha256
#   sudo systemctl stop actual-relay
#   sudo rm -f /data/server-files/*.sqlite-wal /data/server-files/*.sqlite-shm \
#              /data/user-files/*.sqlite-wal /data/user-files/*.sqlite-shm
#   sudo tar -xzf /data/backups/actual-relay-<stamp>.tar.gz -C /data
#   sudo chown -R actual:actual /data
#   sudo systemctl start actual-relay
#
# Env overrides:
#   ACTUAL_DATA_DIR           (default /data)
#   ACTUAL_BACKUP_KEEP        (default 7, positive integer)
#   ACTUAL_BACKUP_GZIP_LEVEL  (default 3, 1..9)
set -eu

DATA_DIR=${ACTUAL_DATA_DIR:-/data}
BACKUP_DIR="$DATA_DIR/backups"
KEEP=${ACTUAL_BACKUP_KEEP:-7}
GZIP_LEVEL=${ACTUAL_BACKUP_GZIP_LEVEL:-3}

case "$KEEP" in
  ""|*[!0-9]*|0)
    echo "ERROR: ACTUAL_BACKUP_KEEP must be a positive integer (got '$KEEP')" >&2
    exit 1
    ;;
esac
case "$GZIP_LEVEL" in
  [1-9]) ;;
  *)
    echo "ERROR: ACTUAL_BACKUP_GZIP_LEVEL must be 1..9 (got '$GZIP_LEVEL')" >&2
    exit 1
    ;;
esac

STAMP=$(date +%Y%m%d-%H%M%S)
mkdir -p "$BACKUP_DIR"
# Stage inside $BACKUP_DIR (same filesystem as user-files/) so blob hardlinks
# work even under systemd PrivateTmp=true without copying blobs or filling /tmp.
WORK=$(mktemp -d "$BACKUP_DIR/.work-XXXXXX")
ARCHIVE="$BACKUP_DIR/actual-relay-$STAMP.tar.gz"
TMP_ARCHIVE="$BACKUP_DIR/.actual-relay-$STAMP.tar.gz.tmp.$$"
TMP_SHA="$BACKUP_DIR/.actual-relay-$STAMP.tar.gz.sha256.tmp.$$"

cleanup() {
  rm -rf "$WORK" "$TMP_ARCHIVE" "$TMP_SHA"
}
trap cleanup EXIT
trap 'cleanup; exit 130' INT
trap 'cleanup; exit 143' TERM

mkdir -p "$WORK/server-files" "$WORK/user-files"

# Online backup of every SQLite DB (account + per-group sync logs).
# Throwaway staging copies use journal_mode=OFF + synchronous=OFF to reduce
# SD wear; live source DBs are opened read-only and never modified.
python3 - "$DATA_DIR" "$WORK" <<'PYEOF'
import glob
import os
import sqlite3
import sys

data_dir, work = sys.argv[1], sys.argv[2]
dbs = [os.path.join(data_dir, "server-files", "account.sqlite")]
dbs += sorted(glob.glob(os.path.join(data_dir, "user-files", "group-*.sqlite")))
for src in dbs:
    if not os.path.exists(src):
        continue
    rel = os.path.relpath(src, data_dir)
    dst = os.path.join(work, rel)
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    con = sqlite3.connect(f"file:{src}?mode=ro", uri=True)
    try:
        out = sqlite3.connect(dst)
        try:
            out.execute("PRAGMA journal_mode=OFF")
            out.execute("PRAGMA synchronous=OFF")
            con.backup(out)
        finally:
            out.close()
    finally:
        con.close()
    print(f"backed up {rel}")
PYEOF

# Budget blobs are immutable once renamed into place; hardlink when on the
# same filesystem to avoid a full SD read+write copy, falling back to cp.
for blob in "$DATA_DIR"/user-files/*.blob; do
    [ -e "$blob" ] || continue
    ln "$blob" "$WORK/user-files/" 2>/dev/null || cp "$blob" "$WORK/user-files/"
done

# Archive explicit subdirectories (not `.`, so `$WORK`'s 0700 mode is never
# archived onto `/data`).
tar -I "gzip -$GZIP_LEVEL" -cf "$TMP_ARCHIVE" -C "$WORK" server-files user-files
# Verify gzip stream integrity before publishing or pruning older backups.
gzip -t "$TMP_ARCHIVE"
chmod 0600 "$TMP_ARCHIVE"

# Compute SHA-256 against the temp archive with the final basename, publish
# checksum then archive atomically, and fsync files + directory before pruning.
ARCHIVE_BASE=$(basename "$ARCHIVE")
HASH=$(sha256sum "$TMP_ARCHIVE" | cut -d' ' -f1)
printf '%s  %s\n' "$HASH" "$ARCHIVE_BASE" > "$TMP_SHA"
chmod 0600 "$TMP_SHA"
mv "$TMP_SHA" "$ARCHIVE.sha256"
mv "$TMP_ARCHIVE" "$ARCHIVE"

python3 - "$ARCHIVE" "$ARCHIVE.sha256" "$BACKUP_DIR" <<'PYEOF'
import os, sys
for p in sys.argv[1:]:
    fd = os.open(p, os.O_RDONLY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)
PYEOF

echo "backup written: $ARCHIVE ($(du -h "$ARCHIVE" | cut -f1))"
echo "checksum written: $ARCHIVE.sha256"

# Keep only the newest $KEEP backups using quoted globs (timestamps sort
# chronologically; immune to spaces in $DATA_DIR).
total=0
for f in "$BACKUP_DIR"/actual-relay-*.tar.gz; do
    [ -e "$f" ] || continue
    total=$((total + 1))
done
drop=$((total - KEEP))
if [ "$drop" -gt 0 ]; then
    removed=0
    for f in "$BACKUP_DIR"/actual-relay-*.tar.gz; do
        [ -e "$f" ] || continue
        if [ "$removed" -lt "$drop" ]; then
            rm -f "$f" "$f.sha256"
            removed=$((removed + 1))
        fi
    done
fi
kept=0
for f in "$BACKUP_DIR"/actual-relay-*.tar.gz; do
    [ -e "$f" ] || continue
    kept=$((kept + 1))
done
echo "backups kept: $kept"
