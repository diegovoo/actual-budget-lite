//! Per-group sync storage, ported from upstream
//! `packages/sync-server/src/sync-simple.ts` (+ `sql/messages.sql`).
//!
//! Each sync group lives in `<userFiles>/group-<groupId>.sqlite`:
//! * `messages_binary(timestamp TEXT PRIMARY KEY, is_encrypted INTEGER,
//!   content BLOB)`: raw envelope bytes stored verbatim so E2EE ciphertext
//!   is never re-encoded.
//! * `messages_merkles(id INTEGER PRIMARY KEY, merkle TEXT)`: pruned Merkle
//!   trie JSON (`id = 1`).
//!
//! Durability & performance:
//! * Uses WAL + `synchronous=FULL` so acknowledged sync commits survive
//!   power cuts on a Raspberry Pi SD card.
//! * Read-only / duplicate syncs perform zero SQLite writes and zero JSON
//!   re-serialisations (making `synchronous=FULL` free on polls).
//! * Up to 2 open group `Connection`s are cached under `GROUP_DB_LOCK`
//!   (evicted before `reset_group` and checkpointed on clean shutdown).
//! * Missing or corrupt `messages_merkles` rows are rebuilt from
//!   `messages_binary` instead of silently resetting to an empty trie.

use crate::crdt::{Timestamp, TrieNode};
use crate::proto::sync::MessageEnvelope;
use bytes::Bytes;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

const MAX_CACHED_CONNS: usize = 2;

struct GroupDbCache {
    entries: Vec<(PathBuf, Connection)>,
}

impl GroupDbCache {
    const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    fn get_or_open(&mut self, path: &Path) -> Result<&mut Connection, SyncError> {
        if let Some(pos) = self.entries.iter().position(|(p, _)| p == path) {
            // Move to back (most recently used).
            let last = self.entries.len() - 1;
            if pos != last {
                self.entries.swap(pos, last);
            }
            return Ok(&mut self.entries[last].1);
        }
        let conn = open_group_db(path)?;
        if self.entries.len() >= MAX_CACHED_CONNS {
            self.entries.remove(0);
        }
        self.entries.push((path.to_path_buf(), conn));
        Ok(&mut self.entries.last_mut().unwrap().1)
    }

    fn evict(&mut self, path: &Path) {
        self.entries.retain(|(p, _)| p != path);
    }

    fn checkpoint_all(&mut self) {
        for (path, conn) in self.entries.drain(..) {
            if let Err(e) = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);") {
                tracing::warn!("group db checkpoint failed for {}: {e}", path.display());
            }
        }
    }
}

/// Serializes in-process group DB operations (sync, reset, upload commits)
/// so concurrent requests never collide on SQLite WAL creation or reset/sync
/// races, while `busy_timeout` handles external readers such as `backup.sh`.
/// Lock ordering rule: ALWAYS acquire `GROUP_DB_LOCK` BEFORE `AppState::db()`.
static GROUP_DB_LOCK: Mutex<GroupDbCache> = Mutex::new(GroupDbCache::new());

/// Guard holding `GROUP_DB_LOCK` so callers can atomically coordinate
/// `account.sqlite` validation with group DB reads/writes/resets.
pub struct GroupDbGuard<'a>(MutexGuard<'a, GroupDbCache>);

pub fn lock_group_store() -> GroupDbGuard<'static> {
    GroupDbGuard(GROUP_DB_LOCK.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Flush & truncate WAL for all cached group DBs on clean shutdown.
pub fn checkpoint_cached_groups() {
    let mut cache = GROUP_DB_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    cache.checkpoint_all();
}

/// Fsync a directory after atomic file rename/unlink so directory entries
/// survive sudden power loss.
pub fn fsync_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let f = std::fs::File::open(dir)?;
        f.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
    Ok(())
}

#[derive(Debug)]
pub struct SyncResult {
    pub merkle_json: String,
    pub merkle_hash: Option<i32>,
    pub messages: Vec<MessageEnvelope>,
}

#[derive(Debug)]
pub enum SyncError {
    InvalidGroupId,
    InvalidTimestamp,
    ClockDrift,
    Db(rusqlite::Error),
    Io(std::io::Error),
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SyncError::InvalidGroupId => write!(f, "invalid-group-id"),
            SyncError::InvalidTimestamp => write!(f, "invalid-timestamp"),
            SyncError::ClockDrift => write!(f, "clock-drift"),
            SyncError::Db(e) => write!(f, "database error: {e}"),
            SyncError::Io(e) => write!(f, "io error: {e}"),
        }
    }
}

impl From<rusqlite::Error> for SyncError {
    fn from(e: rusqlite::Error) -> Self {
        SyncError::Db(e)
    }
}

impl From<std::io::Error> for SyncError {
    fn from(e: std::io::Error) -> Self {
        SyncError::Io(e)
    }
}

impl SyncError {
    /// Plain-text reason upstream sends with HTTP 400 for a rejected sync.
    pub fn reason(&self) -> &'static str {
        match self {
            SyncError::InvalidTimestamp => "invalid-timestamp",
            SyncError::ClockDrift => "clock-drift",
            _ => "internal-error",
        }
    }
}

fn is_valid_group_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn group_db_path(user_files_dir: &Path, group_id: &str) -> PathBuf {
    user_files_dir.join(format!("group-{group_id}.sqlite"))
}

fn open_group_db(path: &Path) -> Result<Connection, SyncError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(path)?;
    // Set busy_timeout BEFORE journal_mode=WAL so concurrent opens wait
    // instead of immediately returning SQLITE_BUSY.
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=FULL;
         PRAGMA cache_size = -2000;
         CREATE TABLE IF NOT EXISTS messages_binary (
           timestamp TEXT PRIMARY KEY,
           is_encrypted INTEGER,
           content BLOB
         );
         CREATE TABLE IF NOT EXISTS messages_merkles (
           id INTEGER PRIMARY KEY,
           merkle TEXT
         );",
    )?;
    Ok(conn)
}

/// Rebuild the pruned Merkle trie from every row in `messages_binary`.
/// Used only when `messages_merkles` is missing or corrupt while messages
/// already exist, so a damaged merkle row never permanently desyncs a group.
fn rebuild_merkle_from_messages(tx: &rusqlite::Transaction<'_>) -> Result<TrieNode, SyncError> {
    let mut stmt = tx.prepare_cached("SELECT timestamp FROM messages_binary ORDER BY timestamp")?;
    let mut rows = stmt.query([])?;
    let mut trie = TrieNode::blank();
    let mut any = false;
    while let Some(row) = rows.next()? {
        let ts_str: String = row.get(0)?;
        if let Some(ts) = Timestamp::parse(&ts_str) {
            trie.insert(&ts);
            any = true;
        }
    }
    if any {
        trie.prune_in_place(2);
    }
    Ok(trie)
}

fn fetch_messages_since(
    tx: &rusqlite::Transaction<'_>,
    since: &str,
) -> Result<Vec<MessageEnvelope>, SyncError> {
    let mut stmt = tx.prepare_cached(
        "SELECT timestamp, is_encrypted, content FROM messages_binary
         WHERE timestamp > ?1 ORDER BY timestamp",
    )?;
    let rows = stmt.query_map(params![since], |r| {
        let content_vec: Vec<u8> = r.get(2)?;
        Ok(MessageEnvelope {
            timestamp: r.get(0)?,
            is_encrypted: r.get::<_, i64>(1)? != 0,
            content: Bytes::from(content_vec),
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn load_stored_merkle(tx: &rusqlite::Transaction<'_>) -> Result<Option<String>, SyncError> {
    let mut stmt = tx.prepare_cached("SELECT merkle FROM messages_merkles WHERE id = 1")?;
    let raw: Option<Option<String>> = stmt.query_row([], |r| r.get(0)).optional()?;
    Ok(raw.flatten())
}

fn has_any_messages(tx: &rusqlite::Transaction<'_>) -> Result<bool, SyncError> {
    let mut stmt = tx.prepare_cached("SELECT 1 FROM messages_binary LIMIT 1")?;
    Ok(stmt.query_row([], |_| Ok(())).optional()?.is_some())
}

impl GroupDbGuard<'_> {
    /// Run one upstream-style sync against the group DB while holding
    /// `GROUP_DB_LOCK`.
    pub fn sync_group(
        &mut self,
        user_files_dir: &Path,
        group_id: &str,
        messages: &[MessageEnvelope],
        since: &str,
    ) -> Result<SyncResult, SyncError> {
        if !is_valid_group_id(group_id) {
            return Err(SyncError::InvalidGroupId);
        }
        let path = group_db_path(user_files_dir, group_id);
        let conn = self.0.get_or_open(&path)?;

        // Fast path: read-only poll (`messages.is_empty()`). Uses a DEFERRED
        // transaction and performs zero writes unless `messages_merkles` is
        // missing/corrupt while `messages_binary` is non-empty.
        if messages.is_empty() {
            let needs_rebuild = {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Deferred)?;
                let new_messages = fetch_messages_since(&tx, since)?;
                let stored = load_stored_merkle(&tx)?;
                match stored {
                    Some(raw) => match TrieNode::try_from_json_str(&raw) {
                        Ok(parsed) => {
                            return Ok(SyncResult {
                                merkle_json: raw,
                                merkle_hash: parsed.hash,
                                messages: new_messages,
                            });
                        }
                        Err(e) => {
                            tracing::warn!(
                                "corrupt merkle row in group {}, rebuilding: {e}",
                                group_id
                            );
                            true
                        }
                    },
                    None => {
                        if !has_any_messages(&tx)? {
                            return Ok(SyncResult {
                                merkle_json: "{}".to_string(),
                                merkle_hash: None,
                                messages: new_messages,
                            });
                        }
                        tracing::warn!(
                            "missing merkle row in non-empty group {}, rebuilding",
                            group_id
                        );
                        true
                    }
                }
            };
            if needs_rebuild {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let new_messages = fetch_messages_since(&tx, since)?;
                let trie = rebuild_merkle_from_messages(&tx)?;
                let merkle_json = trie.to_json_string();
                let mut upsert = tx.prepare_cached(
                    "INSERT INTO messages_merkles (id, merkle) VALUES (1, ?1)
                     ON CONFLICT(id) DO UPDATE SET merkle = excluded.merkle",
                )?;
                upsert.execute(params![merkle_json])?;
                drop(upsert);
                tx.commit()?;
                return Ok(SyncResult {
                    merkle_json,
                    merkle_hash: trie.hash,
                    messages: new_messages,
                });
            }
        }

        // Write path: single IMMEDIATE transaction for pre-insert SELECT +
        // incoming inserts + Merkle update.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let new_messages = fetch_messages_since(&tx, since)?;

        let stored = load_stored_merkle(&tx)?;
        let (mut trie, stored_valid_json, mut merkle_dirty) = match stored {
            Some(raw) => match TrieNode::try_from_json_str(&raw) {
                Ok(t) => (t, Some(raw), false),
                Err(e) => {
                    tracing::warn!(
                        "corrupt merkle row in group {}, rebuilding: {e}",
                        group_id
                    );
                    (rebuild_merkle_from_messages(&tx)?, None, true)
                }
            },
            None => {
                if has_any_messages(&tx)? {
                    tracing::warn!(
                        "missing merkle row in non-empty group {}, rebuilding",
                        group_id
                    );
                    (rebuild_merkle_from_messages(&tx)?, None, true)
                } else {
                    (TrieNode::blank(), None, false)
                }
            }
        };

        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);

        let mut insert_stmt = tx.prepare_cached(
            "INSERT OR IGNORE INTO messages_binary (timestamp, is_encrypted, content)
             VALUES (?1, ?2, ?3)",
        )?;
        let mut inserted = false;
        for msg in messages {
            let changes = insert_stmt.execute(params![
                msg.timestamp,
                msg.is_encrypted as i64,
                &msg.content[..]
            ])?;
            if changes > 0 {
                let Some(ts) = Timestamp::parse(&msg.timestamp) else {
                    return Err(SyncError::InvalidTimestamp);
                };
                if ts.millis - now_ms > Timestamp::MAX_FUTURE_DRIFT_MS {
                    return Err(SyncError::ClockDrift);
                }
                trie.insert(&ts);
                inserted = true;
            }
        }
        drop(insert_stmt);

        if !inserted && !merkle_dirty {
            // Every incoming envelope was a duplicate and stored merkle is
            // valid: skip pruning, serialisation, and WAL write.
            let merkle_json = stored_valid_json.unwrap_or_else(|| "{}".to_string());
            let merkle_hash = trie.hash;
            drop(tx);
            return Ok(SyncResult {
                merkle_json,
                merkle_hash,
                messages: new_messages,
            });
        }

        if inserted {
            trie.prune_in_place(2);
            merkle_dirty = true;
        }
        let merkle_json = trie.to_json_string();
        if merkle_dirty {
            let mut upsert = tx.prepare_cached(
                "INSERT INTO messages_merkles (id, merkle) VALUES (1, ?1)
                 ON CONFLICT(id) DO UPDATE SET merkle = excluded.merkle",
            )?;
            upsert.execute(params![merkle_json])?;
        }
        tx.commit()?;

        Ok(SyncResult {
            merkle_json,
            merkle_hash: trie.hash,
            messages: new_messages,
        })
    }

    /// Evict cached connection and durably delete a group's sync DB + WAL/SHM
    /// sidecars while holding `GROUP_DB_LOCK`.
    pub fn reset_group(&mut self, user_files_dir: &Path, group_id: &str) -> Result<(), SyncError> {
        if !is_valid_group_id(group_id) {
            return Err(SyncError::InvalidGroupId);
        }
        let path = group_db_path(user_files_dir, group_id);
        self.0.evict(&path);

        // Remove sidecars and main DB, propagating any real I/O error
        // (ignoring only NotFound) so stale WAL/SHM files can never survive
        // silently.
        for target in [
            path.with_extension("sqlite-wal"),
            path.with_extension("sqlite-shm"),
            path,
        ] {
            match std::fs::remove_file(&target) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(SyncError::Io(e)),
            }
        }
        if user_files_dir.is_dir() {
            fsync_dir(user_files_dir)?;
        }
        Ok(())
    }
}

/// Convenience wrapper acquiring `GROUP_DB_LOCK` for one sync.
pub fn sync_group(
    user_files_dir: &Path,
    group_id: &str,
    messages: &[MessageEnvelope],
    since: &str,
) -> Result<SyncResult, SyncError> {
    lock_group_store().sync_group(user_files_dir, group_id, messages, since)
}

/// Convenience wrapper acquiring `GROUP_DB_LOCK` for one group reset.
pub fn reset_group(user_files_dir: &Path, group_id: &str) -> Result<(), SyncError> {
    lock_group_store().reset_group(user_files_dir, group_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::sync::{Message, MessageEnvelope};
    use prost::Message as _;

    fn tmp_dir() -> PathBuf {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("actual-relay-sync-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn envelope(ts: &str, content: &[u8], encrypted: bool) -> MessageEnvelope {
        MessageEnvelope {
            timestamp: ts.to_string(),
            is_encrypted: encrypted,
            content: Bytes::copy_from_slice(content),
        }
    }

    fn msg_content(dataset: &str, row: &str, column: &str, value: &str) -> Vec<u8> {
        let m = Message {
            dataset: dataset.to_string(),
            row: row.to_string(),
            column: column.to_string(),
            value: value.to_string(),
        };
        m.encode_to_vec()
    }

    const T0: &str = "1970-01-01T00:00:00.000Z-0000-0000000000000000";
    const T1: &str = "2026-12-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA";
    const T2: &str = "2026-12-08T10:00:00.000Z-0001-AAAAAAAAAAAAAAAA";
    const T3: &str = "2026-12-08T10:01:30.500Z-0002-BBBBBBBBBBBBBBBB";

    #[test]
    fn sync_stores_and_returns_messages_in_order() {
        let dir = tmp_dir();
        let group = "22222222-2222-2222-2222-222222222222";
        let c1 = msg_content("transactions", "row-1", "amount", "N:100");
        let c2 = msg_content("transactions", "row-2", "amount", "N:200");
        let res = sync_group(
            &dir,
            group,
            &[envelope(T1, &c1, false), envelope(T2, &c2, false)],
            T0,
        )
        .unwrap();
        assert!(res.messages.is_empty());
        assert_ne!(res.merkle_hash, Some(0));
        let res = sync_group(&dir, group, &[], T0).unwrap();
        assert_eq!(res.messages.len(), 2);
        assert_eq!(res.messages[0].timestamp, T1);
        assert_eq!(res.messages[1].timestamp, T2);
        assert_eq!(&res.messages[0].content[..], &c1[..]);
        assert_eq!(&res.messages[1].content[..], &c2[..]);
        let res = sync_group(&dir, group, &[], T1).unwrap();
        assert_eq!(res.messages.len(), 1);
        assert_eq!(res.messages[0].timestamp, T2);
    }

    #[test]
    fn sync_rejects_invalid_and_future_timestamps_atomically() {
        let dir = tmp_dir();
        let group = "33333333-3333-3333-3333-333333333333";
        let good = envelope(
            T1,
            &msg_content("transactions", "r", "amount", "N:1"),
            false,
        );
        let err = sync_group(
            &dir,
            group,
            &[good.clone(), envelope("bogus", b"x", false)],
            T0,
        )
        .unwrap_err();
        assert!(matches!(err, SyncError::InvalidTimestamp));
        let res = sync_group(&dir, group, &[], T0).unwrap();
        assert!(res.messages.is_empty(), "rolled-back batch must store nothing");
        let future = "2036-12-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA";
        let err = sync_group(&dir, group, &[envelope(future, b"x", false)], T0).unwrap_err();
        assert!(matches!(err, SyncError::ClockDrift));
        let res = sync_group(&dir, group, &[], T0).unwrap();
        assert!(res.messages.is_empty());
    }

    #[test]
    fn sync_deduplicates_and_preserves_encrypted_bytes() {
        let dir = tmp_dir();
        let group = "44444444-4444-4444-4444-444444444444";
        let cipher = vec![0xde, 0xad, 0xbe, 0xef, 0x00, 0x11, 0x22];
        let env = envelope(T3, &cipher, true);
        let r1 = sync_group(&dir, group, std::slice::from_ref(&env), T0).unwrap();
        let r2 = sync_group(&dir, group, std::slice::from_ref(&env), T0).unwrap();
        assert_eq!(r1.merkle_json, r2.merkle_json);
        assert_eq!(r2.messages.len(), 1);
        assert_eq!(&r2.messages[0].content[..], &cipher[..]);
        assert!(r2.messages[0].is_encrypted);
    }

    #[test]
    fn corrupt_or_missing_merkle_row_is_rebuilt_not_reset() {
        let dir = tmp_dir();
        let group = "77777777-7777-7777-7777-777777777777";
        let c1 = msg_content("transactions", "r1", "amount", "N:10");
        let c2 = msg_content("transactions", "r2", "amount", "N:20");
        let good = sync_group(
            &dir,
            group,
            &[envelope(T1, &c1, false), envelope(T2, &c2, false)],
            T0,
        )
        .unwrap();

        // Corrupt the stored merkle JSON directly in SQLite.
        let path = group_db_path(&dir, group);
        {
            let mut guard = lock_group_store();
            guard.0.evict(&path);
            let conn = Connection::open(&path).unwrap();
            conn.execute("UPDATE messages_merkles SET merkle = '{corrupt'", [])
                .unwrap();
        }
        let healed = sync_group(&dir, group, &[], T0).unwrap();
        assert_eq!(healed.merkle_hash, good.merkle_hash);
        assert_eq!(healed.merkle_json, good.merkle_json);

        // Delete the merkle row completely while messages remain.
        {
            let mut guard = lock_group_store();
            guard.0.evict(&path);
            let conn = Connection::open(&path).unwrap();
            conn.execute("DELETE FROM messages_merkles", []).unwrap();
        }
        let healed2 = sync_group(&dir, group, &[], T0).unwrap();
        assert_eq!(healed2.merkle_hash, good.merkle_hash);
    }

    #[test]
    fn reset_group_deletes_sync_state() {
        let dir = tmp_dir();
        let group = "55555555-5555-5555-5555-555555555555";
        sync_group(
            &dir,
            group,
            &[envelope(
                T1,
                &msg_content("transactions", "r", "amount", "N:1"),
                false,
            )],
            T0,
        )
        .unwrap();
        assert!(group_db_path(&dir, group).exists());
        reset_group(&dir, group).unwrap();
        assert!(!group_db_path(&dir, group).exists());
        let res = sync_group(&dir, group, &[], T0).unwrap();
        assert!(res.messages.is_empty());
        assert!(reset_group(&dir, group).is_ok(), "reset twice is fine");
    }

    #[test]
    fn concurrent_syncs_same_group_do_not_fail() {
        let dir = tmp_dir();
        let group = "66666666-6666-6666-6666-666666666666";
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let dir = dir.clone();
                std::thread::spawn(move || {
                    let ts = format!("2026-12-08T10:00:00.000Z-{i:04X}-AAAAAAAAAAAAAAAA");
                    let content = msg_content("transactions", &format!("r-{i}"), "amount", "N:1");
                    sync_group(&dir, group, &[envelope(&ts, &content, false)], T0).unwrap();
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let res = sync_group(&dir, group, &[], T0).unwrap();
        assert_eq!(res.messages.len(), 8);
    }
}
