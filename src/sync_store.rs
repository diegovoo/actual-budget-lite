//! Per-group sync storage, ported from upstream
//! `packages/sync-server/src/sync-simple.ts` (+ `sql/messages.sql`).
//!
//! Upstream keeps one SQLite file per sync group:
//! `<userFiles>/group-<groupId>.sqlite`, with
//! * `messages_binary(timestamp TEXT PRIMARY KEY, is_encrypted
//!   BOOLEAN, content bytea)`, raw envelope bytes, stored verbatim
//!   so E2EE ciphertext is never re-encoded (re-serialising would
//!   break AES-GCM auth tags on the client), and
//! * `messages_merkles(id INTEGER PRIMARY KEY, merkle TEXT)`, the
//!   pruned Merkle trie as JSON, one row (`id = 1`).
//!
//! `sync()` follows upstream's order exactly:
//! 1. `SELECT` the messages the client is missing (`timestamp >
//!    since`, ordered) **before** inserting the client's own
//!    messages, so an upload is not echoed back in the same reply.
//! 2. In **one transaction**: `INSERT OR IGNORE` each incoming
//!    envelope (duplicates are ignored, the timestamp is the
//!    primary key); a newly stored envelope's timestamp is parsed
//!    (invalid → the whole transaction rolls back with
//!    `invalid-timestamp`) and rejected if it is more than 5
//!    minutes in the future (`clock-drift`); the Merkle trie is
//!    updated, then **pruned** (`n = 2`) and stored.
//! 3. Return the trie and the pre-insert messages.
//!
//! The group DB uses WAL + `synchronous=NORMAL` (spec §7, risk 10:
//! a torn message-log write is recoverable by re-syncing, unlike
//! the account DB, which uses `synchronous=FULL`).

use crate::crdt::{Timestamp, TrieNode};
use crate::proto::sync::MessageEnvelope;
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// Serializes in-process group DB operations so concurrent sync/reset
/// requests never collide on SQLite WAL creation or write locks, while
/// `busy_timeout` still handles external readers such as `backup.sh`.
static GROUP_DB_LOCK: Mutex<()> = Mutex::new(());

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
    /// The plain-text reason upstream sends back with HTTP 400 for
    /// a rejected sync (`res.status(400).send(result.error)`).
    pub fn reason(&self) -> &'static str {
        match self {
            SyncError::InvalidTimestamp => "invalid-timestamp",
            SyncError::ClockDrift => "clock-drift",
            _ => "internal-error",
        }
    }
}

fn is_valid_group_id(id: &str) -> bool {
    // Upstream `isValidGroupId`: /^[a-zA-Z0-9_-]+$/
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn group_db_path(user_files_dir: &Path, group_id: &str) -> PathBuf {
    user_files_dir.join(format!("group-{group_id}.sqlite"))
}

fn open_group_db(path: &Path) -> Result<Connection, SyncError> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let conn = Connection::open(path)?;
    // Set busy_timeout BEFORE journal_mode=WAL so concurrent opens on a
    // brand-new group DB wait instead of immediately returning SQLITE_BUSY.
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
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

/// Run one upstream-style sync against the group DB:
/// returns `(merkle_trie, messages_with_timestamp > since)`.
/// `messages` are stored verbatim (raw envelope bytes).
pub fn sync_group(
    user_files_dir: &Path,
    group_id: &str,
    messages: &[MessageEnvelope],
    since: &str,
) -> Result<(TrieNode, Vec<MessageEnvelope>), SyncError> {
    if !is_valid_group_id(group_id) {
        return Err(SyncError::InvalidGroupId);
    }
    let _guard = GROUP_DB_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut conn = open_group_db(&group_db_path(user_files_dir, group_id))?;

    // Run both the pre-insert SELECT and the incoming writes inside a
    // single IMMEDIATE transaction: prevents concurrent syncs on the
    // same group from racing on `new_messages` or hitting SQLite's
    // WAL deferred-transaction SQLITE_BUSY upgrade error.
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

    // 1. Messages the client is missing, fetched BEFORE inserting
    //    the client's own messages (upstream order).
    let new_messages: Vec<MessageEnvelope> = {
        let mut stmt = tx.prepare(
            "SELECT timestamp, is_encrypted, content FROM messages_binary
             WHERE timestamp > ?1 ORDER BY timestamp",
        )?;
        let rows = stmt.query_map(params![since], |r| {
            Ok(MessageEnvelope {
                timestamp: r.get(0)?,
                is_encrypted: r.get::<_, i64>(1)? != 0,
                content: r.get(2)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    // 2. Store the incoming envelopes + update the Merkle trie in
    //    the same transaction.
    let stored_merkle: Option<String> = tx
        .query_row(
            "SELECT merkle FROM messages_merkles WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .ok();
    let mut trie = stored_merkle
        .as_deref()
        .map(TrieNode::from_json_str)
        .unwrap_or_else(TrieNode::blank);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    for msg in messages {
        let changes = tx.execute(
            "INSERT OR IGNORE INTO messages_binary (timestamp, is_encrypted, content)
             VALUES (?1, ?2, ?3)",
            params![msg.timestamp, msg.is_encrypted as i64, msg.content],
        )?;
        if changes > 0 {
            let Some(ts) = Timestamp::parse(&msg.timestamp) else {
                return Err(SyncError::InvalidTimestamp);
            };
            if ts.millis - now_ms > Timestamp::MAX_FUTURE_DRIFT_MS {
                return Err(SyncError::ClockDrift);
            }
            trie.insert(&ts);
        }
    }
    let pruned = trie.prune(2);
    let merkle_json = pruned.to_json_string();
    tx.execute(
        "INSERT INTO messages_merkles (id, merkle) VALUES (1, ?1)
         ON CONFLICT(id) DO UPDATE SET merkle = excluded.merkle",
        params![merkle_json],
    )?;
    tx.commit()?;

    Ok((pruned, new_messages))
}

/// Delete a group's sync state (used by `reset-user-file`):
/// removes the group SQLite file. Missing file is fine.
pub fn reset_group(user_files_dir: &Path, group_id: &str) -> Result<(), SyncError> {
    if !is_valid_group_id(group_id) {
        return Err(SyncError::InvalidGroupId);
    }
    let _guard = GROUP_DB_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = group_db_path(user_files_dir, group_id);
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(SyncError::Io(e)),
    }
    // Also remove WAL sidecars if present.
    let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
    Ok(())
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
        let dir = std::env::temp_dir().join(format!("actual-relay-sync-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn envelope(ts: &str, content: &[u8], encrypted: bool) -> MessageEnvelope {
        MessageEnvelope {
            timestamp: ts.to_string(),
            is_encrypted: encrypted,
            content: content.to_vec(),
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
        // First sync uploads two messages; nothing is echoed back.
        let (trie, back) = sync_group(
            &dir,
            group,
            &[envelope(T1, &c1, false), envelope(T2, &c2, false)],
            T0,
        )
        .unwrap();
        assert!(back.is_empty());
        assert_ne!(trie.hash, Some(0));
        // Second sync, no new messages, fetches both in order.
        let (_, back) = sync_group(&dir, group, &[], T0).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].timestamp, T1);
        assert_eq!(back[1].timestamp, T2);
        assert_eq!(back[0].content, c1);
        assert_eq!(back[1].content, c2);
        // `since` filters: only T2 is after T1.
        let (_, back) = sync_group(&dir, group, &[], T1).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].timestamp, T2);
    }

    #[test]
    fn sync_rejects_invalid_and_future_timestamps_atomically() {
        let dir = tmp_dir();
        let group = "33333333-3333-3333-3333-333333333333";
        let good = envelope(T1, &msg_content("transactions", "r", "amount", "N:1"), false);
        // Invalid timestamp rolls back the whole batch (good msg
        // in the same batch must not be stored either).
        let err = sync_group(&dir, group, &[good.clone(), envelope("bogus", b"x", false)], T0)
            .unwrap_err();
        assert!(matches!(err, SyncError::InvalidTimestamp));
        let (_, back) = sync_group(&dir, group, &[], T0).unwrap();
        assert!(back.is_empty(), "rolled-back batch must store nothing");
        // A timestamp 10 minutes in the future is clock drift.
        let future = "2036-12-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA";
        let err = sync_group(&dir, group, &[envelope(future, b"x", false)], T0).unwrap_err();
        assert!(matches!(err, SyncError::ClockDrift));
        let (_, back) = sync_group(&dir, group, &[], T0).unwrap();
        assert!(back.is_empty());
    }

    #[test]
    fn sync_deduplicates_and_preserves_encrypted_bytes() {
        let dir = tmp_dir();
        let group = "44444444-4444-4444-4444-444444444444";
        let cipher = vec![0xde, 0xad, 0xbe, 0xef, 0x00, 0x11, 0x22];
        let env = envelope(T3, &cipher, true);
        let (trie1, _) = sync_group(&dir, group, std::slice::from_ref(&env), T0).unwrap();
        // Re-sending the same envelope stores nothing new: the
        // Merkle trie is unchanged.
        let (trie2, back) = sync_group(&dir, group, std::slice::from_ref(&env), T0).unwrap();
        assert_eq!(trie1, trie2);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].content, cipher);
        assert!(back[0].is_encrypted);
        // A fresh sync with since=T0 returns the ciphertext verbatim.
        let (_, back) = sync_group(&dir, group, &[], T0).unwrap();
        assert_eq!(back[0].content, cipher);
    }

    #[test]
    fn reset_group_deletes_sync_state() {
        let dir = tmp_dir();
        let group = "55555555-5555-5555-5555-555555555555";
        sync_group(
            &dir,
            group,
            &[envelope(T1, &msg_content("transactions", "r", "amount", "N:1"), false)],
            T0,
        )
        .unwrap();
        assert!(group_db_path(&dir, group).exists());
        reset_group(&dir, group).unwrap();
        assert!(!group_db_path(&dir, group).exists());
        let (_, back) = sync_group(&dir, group, &[], T0).unwrap();
        assert!(back.is_empty());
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
        let (_, back) = sync_group(&dir, group, &[], T0).unwrap();
        assert_eq!(back.len(), 8);
    }
}
