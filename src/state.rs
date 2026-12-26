//! Shared application state for `actual-relay`.

use crate::account_db::AccountDb;
use crate::auth::RateLimiter;
use crate::config::Config;
use crate::handlers::{render_relay_info_html, RELAY_NOTICE_JS};
use axum::body::Bytes;
use axum::http::HeaderValue;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;
use tokio::sync::Semaphore;
use tower_http::services::ServeDir;

/// Metadata fingerprint used to detect on-disk changes to `index.html` or
/// `sw.js` (including in-place rewrites within the same mtime tick).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub modified: Option<SystemTime>,
    pub ino: u64,
    pub ctime: i64,
    pub ctime_nsec: i64,
}

impl FileStamp {
    pub fn from_metadata(meta: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        let (ino, ctime, ctime_nsec) = {
            use std::os::unix::fs::MetadataExt;
            (meta.ino(), meta.ctime(), meta.ctime_nsec())
        };
        #[cfg(not(unix))]
        let (ino, ctime, ctime_nsec) = (0, 0, 0);

        Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            ino,
            ctime,
            ctime_nsec,
        }
    }
}

#[derive(Clone)]
pub struct CachedWebAsset {
    pub stamp: FileStamp,
    pub body: Bytes,
    pub etag: HeaderValue,
}

#[derive(Default)]
pub struct WebCache {
    pub index_html: Option<CachedWebAsset>,
    pub sw_js: Option<CachedWebAsset>,
}

/// Deterministic strong ETag computed from FNV-1a 64-bit hash + byte length
/// (zero extra crate dependencies).
pub fn compute_etag(bytes: &[u8]) -> HeaderValue {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    let tag = format!("\"{h:016x}-{}\"", bytes.len());
    HeaderValue::from_str(&tag).unwrap_or_else(|_| HeaderValue::from_static("\"0\""))
}

/// Remove any orphaned `.tmp-*` upload files left behind by a prior crash or
/// sudden power cut.
fn sweep_stale_upload_temps(user_files_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(user_files_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str.starts_with('.')
            && (name_str.contains(".blob.tmp-") || name_str.contains(".blob.bak-"))
        {
            if let Err(e) = std::fs::remove_file(entry.path()) {
                tracing::warn!("failed to remove stale temp file {name_str}: {e}");
            } else {
                tracing::info!("cleaned up stale upload temp file: {name_str}");
            }
        }
    }
}

pub struct AppState {
    pub config: Config,
    /// rusqlite `Connection` is not `Sync`, so it lives behind a mutex.
    pub db: Mutex<AccountDb>,
    pub rate_limiter: RateLimiter,
    /// Caps concurrent Argon2id hashes/verifications (~19 MiB each) so a
    /// burst of login/change-password requests cannot OOM a 128 MB cgroup.
    pub argon2_permits: Arc<Semaphore>,
    pub web_cache: Mutex<WebCache>,
    pub serve_dir: ServeDir,
    pub relay_info_html: String,
    pub relay_notice_etag: HeaderValue,
}

impl AppState {
    pub fn new(config: Config) -> Result<Arc<Self>, Box<dyn std::error::Error>> {
        std::fs::create_dir_all(&config.server_files_dir)?;
        std::fs::create_dir_all(&config.user_files_dir)?;
        sweep_stale_upload_temps(&config.user_files_dir);
        let db = AccountDb::open(&config.account_db_path())?;
        let relay_info_html = render_relay_info_html(&config);
        let relay_notice_etag = compute_etag(RELAY_NOTICE_JS.as_bytes());
        let serve_dir = ServeDir::new(&config.web_dir).append_index_html_on_directories(false);
        Ok(Arc::new(Self {
            config,
            db: Mutex::new(db),
            rate_limiter: RateLimiter::default(),
            argon2_permits: Arc::new(Semaphore::new(2)),
            web_cache: Mutex::new(WebCache::default()),
            serve_dir,
            relay_info_html,
            relay_notice_etag,
        }))
    }

    /// Acquire the account DB lock, recovering cleanly if a prior panic
    /// poisoned the mutex.
    pub fn db(&self) -> MutexGuard<'_, AccountDb> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }
}
