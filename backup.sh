#!/bin/sh
# backup.sh: back up the relay's data on the Pi.
#
# What it backs up (all under /data):
#   * server-files/account.sqlite : password hash, sessions, file registry
#   * user-files/<file-id>.blob  : the budget files themselves
#   * user-files/group-*.sqlite   : per-group sync message logs + Merkle tries
#
# How: SQLite databases are copied with the online backup API
# (python3's sqlite3 module), which is safe while the relay is
# running: a plain `cp` of a live WAL database can produce a torn
# copy. Budget blobs are then copied as-is. Everything is packed
# into one timestamped tar.gz in /data/backups, and only the newest
# 7 backups are kept (about one week of daily backups).
#
# Run by the systemd timer (actual-relay-backup.timer, daily 03:00),
# or by hand:  sudo /opt/actual-relay/backup.sh
# Restore: stop the relay, delete stale WAL sidecars, VERIFY the
# archive's checksum, unpack a backup over /data, fix ownership,
# start it.
#   sudo systemctl stop actual-relay
#   sudo rm -f /data/server-files/*.sqlite-wal /data/server-files/*.sqlite-shm \
#              /data/user-files/*.sqlite-wal /data/user-files/*.sqlite-shm
#   cd /data/backups && sudo sha256sum -c actual-relay-<stamp>.tar.gz.sha256
#   sudo tar -xzf /data/backups/actual-relay-<stamp>.tar.gz -C /data
#   sudo chown -R actual:actual /data
#   sudo systemctl start actual-relay
# The checksum check is NOT optional: it is the only thing that
# catches a silently bit-rotted archive BEFORE you extract it.
# A truncated archive fails loudly at extract time (gzip CRC), but
# a bit-rotted one passes `tar -tzf` and is only discovered
# mid-restore: exactly when the good backups may already have
# aged out. If `sha256sum -c` reports a mismatch, DO NOT restore
# from that archive; use the next-newest backup instead. (Each
# backup is independent, so one bad archive does not poison the
# others.) Every archive has a matching .sha256 file, written by
# this script right after the tarball (v0.1.6, round-3 audit §2).
# The WAL deletion is ESSENTIAL, not optional: if the relay was not
# shut down cleanly (crash, power cut: exactly when you most need a
# restore), a stale account.sqlite-wal survives and SQLite replays it
# over the restored database, resurrecting budgets created after the
# backup. Deleting the sidecars makes the restore a true rollback to
# the backup's point in time (proven by the restore drill in
# e2e/restore-drill.py, which covers exactly this case: backup, add a
# budget, SIGKILL leaving a WAL, restore, verify the second budget
# is gone). Files created after the backup (blobs, group DBs) stay on
# disk: harmless, the restored registry does not list them. If you
# want a guaranteed-clean restore instead, move /data aside first
# (sudo mv /data /data.old) and extract into a fresh empty /data.
# (The archive is created with `tar -czf ... -C "$WORK" .`, so its
# entries are relative `server-files/...` and `user-files/...`,
# extract with `-C /data`, NOT `-C /`, which would wrongly create
# `/server-files/...` and `/user-files/...` at the filesystem root.
# Verify the archive with `sha256sum -c
# /data/backups/actual-relay-<stamp>.tar.gz.sha256`: see above.)
# Backups live on the same SD card, so they protect against
# accidental deletion/corruption: not against the card itself
# dying. Copy /data/backups off the Pi (laptop, NAS) for real safety.
set -eu

DATA_DIR=${ACTUAL_DATA_DIR:-/data}
BACKUP_DIR="$DATA_DIR/backups"
KEEP=${ACTUAL_BACKUP_KEEP:-7}
STAMP=$(date +%Y%m%d-%H%M%S)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT INT TERM

mkdir -p "$BACKUP_DIR"

# Online backup of every SQLite DB (account + per-group sync logs).
# The relay keeps running; sqlite3's backup API gives a consistent
# snapshot even while sync writes are happening.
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
        with sqlite3.connect(dst) as out:
            con.backup(out)
    finally:
        con.close()
    print(f"backed up {rel}")
PYEOF

# Budget blobs (immutable once uploaded, so a plain copy is fine).
# Blob names are `<file-id>.blob`; in-progress uploads land in
# `.<file-id>.blob.tmp-<uuid>` and are deliberately not matched.
mkdir -p "$WORK/user-files"
for blob in "$DATA_DIR"/user-files/*.blob; do
    [ -e "$blob" ] || continue
    cp "$blob" "$WORK/user-files/"
done

ARCHIVE="$BACKUP_DIR/actual-relay-$STAMP.tar.gz"
TMP_ARCHIVE="$BACKUP_DIR/.actual-relay-$STAMP.tar.gz.tmp"
tar -czf "$TMP_ARCHIVE" -C "$WORK" .
# Verify archive integrity before publishing it or pruning older backups.
gzip -t "$TMP_ARCHIVE"
chmod 0600 "$TMP_ARCHIVE"
mv "$TMP_ARCHIVE" "$ARCHIVE"

# Integrity: one checksum file per archive. Written in the same
# directory so the restore procedure can verify the archive before
# extracting it.
(cd "$BACKUP_DIR" && sha256sum "$(basename "$ARCHIVE")" > "$ARCHIVE.sha256")
chmod 0600 "$ARCHIVE.sha256"
echo "backup written: $ARCHIVE ($(du -h "$ARCHIVE" | cut -f1))"
echo "checksum written: $ARCHIVE.sha256"

# Keep only the newest $KEEP backups, pruning each archive together
# with its .sha256 file.
count=0
for f in $(ls -1t "$BACKUP_DIR"/actual-relay-*.tar.gz 2>/dev/null); do
    count=$((count + 1))
    if [ "$count" -gt "$KEEP" ]; then
        rm -f "$f" "$f.sha256"
    fi
done
echo "backups kept: $(ls -1 "$BACKUP_DIR"/actual-relay-*.tar.gz 2>/dev/null | wc -l)"
