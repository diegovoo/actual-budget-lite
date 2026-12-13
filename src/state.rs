//! Shared application state for the Actual Budget Rust relay (M0).

use crate::account_db::AccountDb;
use crate::auth::RateLimiter;
use crate::config::Config;
use std::sync::{Arc, Mutex};

pub struct AppState {
    pub config: Config,
    /// rusqlite `Connection` is not `Sync`, so it lives behind a
    /// mutex. The relay runs a single Tokio worker thread and does a
    /// few syncs a day, so a coarse lock is fine for M0.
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
}
