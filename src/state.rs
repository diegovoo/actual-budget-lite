//! Shared application state for `actual-relay`.

use crate::account_db::AccountDb;
use crate::auth::RateLimiter;
use crate::config::Config;
use std::sync::{Arc, Mutex, MutexGuard};

pub struct AppState {
    pub config: Config,
    /// rusqlite `Connection` is not `Sync`, so it lives behind a mutex.
    pub db: Mutex<AccountDb>,
    pub rate_limiter: RateLimiter,
}

impl AppState {
    pub fn new(config: Config) -> Result<Arc<Self>, rusqlite::Error> {
        std::fs::create_dir_all(&config.server_files_dir).ok();
        std::fs::create_dir_all(&config.user_files_dir).ok();
        let db = AccountDb::open(&config.account_db_path())?;
        Ok(Arc::new(Self {
            config,
            db: Mutex::new(db),
            rate_limiter: RateLimiter::default(),
        }))
    }

    /// Acquire the account DB lock, recovering cleanly if a prior panic
    /// poisoned the mutex.
    pub fn db(&self) -> MutexGuard<'_, AccountDb> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }
}
