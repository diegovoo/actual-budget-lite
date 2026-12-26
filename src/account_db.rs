//! `account.sqlite`, the relay's own registry (M0 + M2).
//!
//! This is a deliberately small, single-user schema. It is NOT a
//! byte-for-byte copy of upstream's `account.sqlite` (which has
//! users/roles, multi-user access rows, OpenID state, and a migration
//! history). M0 needs only: one password, session tokens, and the
//! budget-file registry the official clients read via
//! `/sync/list-user-files`. The wire shapes returned to clients match
//! upstream (see `handlers.rs`); the on-disk schema is ours, and the
//! clients never see it.
//!
//! Tables:
//! * `auth(id=1, password_hash)`, the single server password.
//! * `sessions(token, user_id, created_at)`, active login tokens.
//! * `files(id, group_id, name, owner, encrypt_key_id, encrypt_meta,
//!   sync_version, deleted, created_at, updated_at)`, budget files.
//!   `id` and `group_id` are UUIDs; `owner` is always `"admin"` in M0.
//!   M2 adds `encrypt_salt` / `encrypt_test` (see
//!   `user-get-key` / `user-create-key` in upstream `app-sync.ts`:
//!   the server stores the key id, the key salt and a test
//!   ciphertext per file, it never sees the key itself).
//!
//! The account DB uses WAL + `synchronous=FULL` (see spec §7, risk 10:
//! a torn write to this file is the worst corruption mode).

use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct BudgetFile {
    pub id: String,
    pub group_id: Option<String>,
    pub name: String,
    pub owner: String,
    pub encrypt_key_id: Option<String>,
    pub encrypt_meta: Option<String>,
    pub encrypt_salt: Option<String>,
    pub encrypt_test: Option<String>,
    pub sync_version: Option<String>,
    pub deleted: bool,
}

pub struct AccountDb {
    conn: Connection,
}

impl AccountDb {
    pub fn open(path: &Path) -> Result<Self, rusqlite::Error> {
        if let Some(parent) = path.parent() {
            // If this fails, Connection::open below will fail with a
            // clearer error; don't mask it.
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=FULL;
             PRAGMA cache_size=-256;
             PRAGMA foreign_keys=ON;
             CREATE TABLE IF NOT EXISTS auth (
               id INTEGER PRIMARY KEY CHECK (id = 1),
               password_hash TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sessions (
               token TEXT PRIMARY KEY,
               user_id TEXT NOT NULL,
               created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS files (
               id TEXT PRIMARY KEY,
               group_id TEXT,
               name TEXT NOT NULL,
               owner TEXT NOT NULL DEFAULT 'admin',
               encrypt_key_id TEXT,
               encrypt_meta TEXT,
               encrypt_salt TEXT,
               encrypt_test TEXT,
               sync_version TEXT,
               deleted INTEGER NOT NULL DEFAULT 0,
               created_at INTEGER NOT NULL,
               updated_at INTEGER NOT NULL
             );
             CREATE UNIQUE INDEX IF NOT EXISTS idx_files_group_id
               ON files(group_id) WHERE group_id IS NOT NULL;",
        )?;
        // M2 migration for databases created by M0, which lacked
        // the two key columns: add them if missing.
        Self::ensure_column(&conn, "files", "encrypt_salt")?;
        Self::ensure_column(&conn, "files", "encrypt_test")?;
        Ok(Self { conn })
    }

    fn ensure_column(conn: &Connection, table: &str, column: &str) -> Result<(), rusqlite::Error> {
        let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let columns: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<Result<Vec<_>, _>>()?;
        if !columns.iter().any(|c| c == column) {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} TEXT;"))?;
        }
        Ok(())
    }

    fn now_unix() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    // -- password -----------------------------------------------------

    pub fn is_bootstrapped(&self) -> Result<bool, rusqlite::Error> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT COUNT(*) FROM auth WHERE id = 1")?;
        let n: i64 = stmt.query_row([], |r| r.get(0))?;
        Ok(n > 0)
    }

    pub fn set_password_hash(&self, hash: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "INSERT INTO auth (id, password_hash) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET password_hash = excluded.password_hash",
            params![hash],
        )?;
        Ok(())
    }

    /// Change the password AND revoke all sessions in ONE
    /// transaction, under one lock acquisition (round-4 audit
    /// R4-M13, v0.1.7). Upstream
    /// (`packages/sync-server/src/accounts/password.js`
    /// `changePassword`) does the hash `UPDATE` and the
    /// `DELETE FROM sessions WHERE auth_method = 'password'`
    /// inside a single `accountDb.transaction()`; doing them as
    /// two separate lock acquisitions (v0.1.6) left a crash
    /// window, killed between the two statements, the password
    /// had changed but every old session stayed valid, which is
    /// exactly the leak round 3 closed. Needs `&mut self`:
    /// rusqlite transactions borrow the connection mutably, and
    /// the `Mutex<AccountDb>` in `AppState` is what makes that
    /// safe here.
    pub fn change_password(&mut self, hash: &str) -> Result<(), rusqlite::Error> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO auth (id, password_hash) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET password_hash = excluded.password_hash",
            params![hash],
        )?;
        tx.execute("DELETE FROM sessions", [])?;
        tx.commit()
    }

    pub fn password_hash(&self) -> Result<Option<String>, rusqlite::Error> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT password_hash FROM auth WHERE id = 1")?;
        stmt.query_row([], |r| r.get(0)).optional()
    }

    // -- sessions -----------------------------------------------------

    pub fn create_session(&self, token: &str, user_id: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "INSERT INTO sessions (token, user_id, created_at) VALUES (?1, ?2, ?3)",
            params![token, user_id, Self::now_unix()],
        )?;
        Ok(())
    }

    /// Issue a session only if the stored password hash has not changed
    /// since Argon2 verification started (prevents a concurrent password
    /// rotation from being bypassed by an in-flight login with the old
    /// password).
    pub fn create_session_if_hash_matches(
        &mut self,
        expected_hash: &str,
        token: &str,
        user_id: &str,
    ) -> Result<bool, rusqlite::Error> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current: Option<String> = tx
            .query_row("SELECT password_hash FROM auth WHERE id = 1", [], |r| {
                r.get(0)
            })
            .optional()?;
        if current.as_deref() != Some(expected_hash) {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO sessions (token, user_id, created_at) VALUES (?1, ?2, ?3)",
            params![token, user_id, Self::now_unix()],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Returns the user id for a valid token, or `None`.
    pub fn validate_token(&self, token: &str) -> Result<Option<String>, rusqlite::Error> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT user_id FROM sessions WHERE token = ?1")?;
        stmt.query_row(params![token], |r| r.get(0)).optional()
    }

    pub fn delete_session(&self, token: &str) -> Result<(), rusqlite::Error> {
        self.conn
            .execute("DELETE FROM sessions WHERE token = ?1", params![token])?;
        Ok(())
    }

    /// Delete ALL sessions. Called on a password change, matching
    /// upstream (`accounts/password.js`: `changePassword` runs
    /// `DELETE FROM sessions WHERE auth_method = 'password'` in the
    /// same transaction as the password update). The relay has no
    /// OpenID and no API keys, so every session is a password
    /// session and plain `DELETE FROM sessions` is exactly
    /// equivalent. The caller's own token dies too, the client
    /// must log in again after a password change.
    pub fn delete_all_sessions(&self) -> Result<(), rusqlite::Error> {
        self.conn.execute("DELETE FROM sessions", [])?;
        Ok(())
    }

    // -- files --------------------------------------------------------

    pub fn get_file(&self, id: &str) -> Result<Option<BudgetFile>, rusqlite::Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, group_id, name, owner, encrypt_key_id, encrypt_meta, encrypt_salt, encrypt_test, sync_version, deleted
             FROM files WHERE id = ?1",
        )?;
        stmt.query_row(params![id], |r| {
            Ok(BudgetFile {
                id: r.get(0)?,
                group_id: r.get(1)?,
                name: r.get(2)?,
                owner: r.get(3)?,
                encrypt_key_id: r.get(4)?,
                encrypt_meta: r.get(5)?,
                encrypt_salt: r.get(6)?,
                encrypt_test: r.get(7)?,
                sync_version: r.get(8)?,
                deleted: r.get::<_, i64>(9)? != 0,
            })
        })
        .optional()
    }

    pub fn get_file_by_group(&self, group_id: &str) -> Result<Option<BudgetFile>, rusqlite::Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, group_id, name, owner, encrypt_key_id, encrypt_meta, encrypt_salt, encrypt_test, sync_version, deleted
             FROM files WHERE group_id = ?1",
        )?;
        stmt.query_row(params![group_id], |r| {
            Ok(BudgetFile {
                id: r.get(0)?,
                group_id: r.get(1)?,
                name: r.get(2)?,
                owner: r.get(3)?,
                encrypt_key_id: r.get(4)?,
                encrypt_meta: r.get(5)?,
                encrypt_salt: r.get(6)?,
                encrypt_test: r.get(7)?,
                sync_version: r.get(8)?,
                deleted: r.get::<_, i64>(9)? != 0,
            })
        })
        .optional()
    }

    pub fn list_files(&self) -> Result<Vec<BudgetFile>, rusqlite::Error> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, group_id, name, owner, encrypt_key_id, encrypt_meta, encrypt_salt, encrypt_test, sync_version, deleted
             FROM files ORDER BY name ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(BudgetFile {
                id: r.get(0)?,
                group_id: r.get(1)?,
                name: r.get(2)?,
                owner: r.get(3)?,
                encrypt_key_id: r.get(4)?,
                encrypt_meta: r.get(5)?,
                encrypt_salt: r.get(6)?,
                encrypt_test: r.get(7)?,
                sync_version: r.get(8)?,
                deleted: r.get::<_, i64>(9)? != 0,
            })
        })?;
        rows.collect()
    }

    pub fn upsert_file(&self, file: &BudgetFile) -> Result<(), rusqlite::Error> {
        let now = Self::now_unix();
        self.conn.execute(
            "INSERT INTO files (id, group_id, name, owner, encrypt_key_id, encrypt_meta, sync_version, deleted, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
             ON CONFLICT(id) DO UPDATE SET
               group_id = COALESCE(excluded.group_id, files.group_id),
               name = excluded.name,
               encrypt_key_id = excluded.encrypt_key_id,
               encrypt_meta = excluded.encrypt_meta,
               sync_version = excluded.sync_version,
               updated_at = excluded.updated_at",
            params![
                file.id,
                file.group_id,
                file.name,
                file.owner,
                file.encrypt_key_id,
                file.encrypt_meta,
                file.sync_version,
                file.deleted as i64,
                now,
            ],
        )?;
        Ok(())
    }

    // -- M2 file operations (upstream `app-sync.ts`) -----------------

    /// Rename a file (`POST /sync/update-user-filename`).
    pub fn rename_file(&self, id: &str, name: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "UPDATE files SET name = ?1, updated_at = ?2 WHERE id = ?3",
            params![name, Self::now_unix(), id],
        )?;
        Ok(())
    }

    /// Soft-delete a file (`POST /sync/delete-user-file`): upstream
    /// marks `deleted = 1` rather than removing the row or the blob.
    pub fn mark_file_deleted(&self, id: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "UPDATE files SET deleted = 1, updated_at = ?1 WHERE id = ?2",
            params![Self::now_unix(), id],
        )?;
        Ok(())
    }

    /// Clear a file's group id (`POST /sync/reset-user-file`):
    /// the file is awaiting a fresh upload; its old group DB is
    /// deleted separately by the handler.
    pub fn clear_file_group(&self, id: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "UPDATE files SET group_id = NULL, updated_at = ?1 WHERE id = ?2",
            params![Self::now_unix(), id],
        )?;
        Ok(())
    }

    /// Set a file's group id (used when a re-upload after a reset
    /// mints a fresh group).
    pub fn set_file_group(&self, id: &str, group_id: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "UPDATE files SET group_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![group_id, Self::now_unix(), id],
        )?;
        Ok(())
    }

    /// Quick liveness check used by `GET /health` to verify `account.sqlite`
    /// is still readable.
    pub fn ping(&self) -> Result<(), rusqlite::Error> {
        let _: i64 = self.conn.query_row("SELECT 1", [], |r| r.get(0))?;
        Ok(())
    }

    /// Flush and truncate the WAL file on clean shutdown so stops and
    /// upgrades leave a clean database on disk.
    pub fn checkpoint(&self) -> Result<(), rusqlite::Error> {
        self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
    }

    /// Store an encryption key for a file
    /// (`POST /sync/user-create-key`): key id, salt and test
    /// ciphertext. The server never sees the key itself.
    pub fn set_file_key(
        &self,
        id: &str,
        key_id: Option<&str>,
        salt: Option<&str>,
        test: Option<&str>,
    ) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "UPDATE files SET encrypt_key_id = ?1, encrypt_salt = ?2, encrypt_test = ?3, updated_at = ?4 WHERE id = ?5",
            params![key_id, salt, test, Self::now_unix(), id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_db() -> AccountDb {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "actual-relay-test-{}-{n}-{nanos}-account.sqlite",
            std::process::id()
        ));
        AccountDb::open(&path).unwrap()
    }

    #[test]
    fn bootstrap_and_session_round_trip() {
        let db = temp_db();
        assert!(!db.is_bootstrapped().unwrap());
        assert_eq!(db.password_hash().unwrap(), None);
        db.set_password_hash("argon2id-hash-placeholder").unwrap();
        assert!(db.is_bootstrapped().unwrap());
        assert_eq!(
            db.password_hash().unwrap().as_deref(),
            Some("argon2id-hash-placeholder")
        );

        assert_eq!(db.validate_token("nope").unwrap(), None);
        db.create_session("tok-1", "admin").unwrap();
        assert_eq!(db.validate_token("tok-1").unwrap().as_deref(), Some("admin"));
        db.delete_session("tok-1").unwrap();
        assert_eq!(db.validate_token("tok-1").unwrap(), None);
    }

    #[test]
    fn change_password_revokes_sessions_atomically() {
        // M2.7 (round-4 audit R4-M13): the hash update and the
        // session revocation are one transaction, after the call
        // the new hash is stored AND every pre-existing session
        // is gone, with no window in between.
        let mut db = temp_db();
        db.set_password_hash("old-hash").unwrap();
        db.create_session("tok-1", "admin").unwrap();
        db.create_session("tok-2", "admin").unwrap();
        db.change_password("new-hash").unwrap();
        assert_eq!(db.password_hash().unwrap().as_deref(), Some("new-hash"));
        assert_eq!(db.validate_token("tok-1").unwrap(), None);
        assert_eq!(db.validate_token("tok-2").unwrap(), None);
    }

    #[test]
    fn file_registry_round_trip() {
        let db = temp_db();
        assert!(db.list_files().unwrap().is_empty());
        let file = BudgetFile {
            id: "11111111-1111-1111-1111-111111111111".to_string(),
            group_id: Some("22222222-2222-2222-2222-222222222222".to_string()),
            name: "Test Budget".to_string(),
            owner: "admin".to_string(),
            encrypt_key_id: None,
            encrypt_meta: None,
            encrypt_salt: None,
            encrypt_test: None,
            sync_version: Some("2".to_string()),
            deleted: false,
        };
        db.upsert_file(&file).unwrap();
        let got = db.get_file(&file.id).unwrap().unwrap();
        assert_eq!(got.name, "Test Budget");
        assert_eq!(got.group_id, file.group_id);
        assert_eq!(db.list_files().unwrap().len(), 1);

        // Re-upload updates name in place, keeps the group id.
        let mut updated = file.clone();
        updated.name = "Renamed Budget".to_string();
        updated.group_id = None;
        db.upsert_file(&updated).unwrap();
        let got = db.get_file(&file.id).unwrap().unwrap();
        assert_eq!(got.name, "Renamed Budget");
        assert_eq!(got.group_id, file.group_id);
        db.checkpoint().unwrap();
    }
}
