//! Configuration for the Actual Budget Rust relay (M0).
//!
//! Layout (matches the spec and upstream defaults):
//! ```text
//! <data-dir>/
//!   server-files/account.sqlite
//!   user-files/<file-id>.blob
//! ```
//! * `ACTUAL_DATA_DIR` — data directory. Default: `/data` if that
//!   directory exists, otherwise `./data` in the working directory.
//! * `ACTUAL_SERVER_FILES` / `ACTUAL_USER_FILES` — overrides for the
//!   two subdirectories.
//! * `ACTUAL_PORT` (or `--port`) — listen port, default 5006.
//! * `ACTUAL_HOST` (or `--host`) — listen address, default 0.0.0.0.
//! * `ACTUAL_WEB_DIR` (or `--web-dir`) — directory of the static web
//!   client served at `/`. Default `web` (next to the binary / cwd).
//!   M0 ships only a placeholder page there; the pinned prebuilt
//!   React client is a later step — see README.md.
//!
//! No bank-sync configuration exists, on purpose: this relay has no
//! bank-sync code, tokens, or credentials at all.

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    pub data_dir: PathBuf,
    pub server_files_dir: PathBuf,
    pub user_files_dir: PathBuf,
    pub web_dir: PathBuf,
    pub host: String,
    pub port: u16,
}

pub const DEFAULT_PORT: u16 = 5006;
/// Maximum budget-file upload, in bytes (upstream default: 20 MB,
/// `fileSizeLimitMB` in `load-config.js`).
pub const MAX_UPLOAD_BYTES: usize = 20 * 1024 * 1024;
/// Maximum budget-file upload for `application/encrypted-file`
/// bodies, in bytes (upstream default: 50 MB,
/// `syncEncryptedFileSizeLimitMB` in `load-config.js`). The
/// official client sends every upload with that content type
/// (`loot-core/src/server/cloud-storage.ts` `upload()`), so this
/// is the limit real uploads hit. M2.7 (round-4 audit R4-M2):
/// the relay used to cap every upload at 20 MB at the axum
/// layer, so a 21 MB budget failed even though upstream accepts
/// it.
pub const MAX_UPLOAD_ENCRYPTED_BYTES: usize = 50 * 1024 * 1024;

impl Config {
    pub fn from_env_and_args() -> Self {
        let mut data_dir: Option<PathBuf> = None;
        let mut host: Option<String> = None;
        let mut port: Option<u16> = None;
        let mut web_dir: Option<PathBuf> = None;

        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--data-dir" => data_dir = args.next().map(PathBuf::from),
                "--host" => host = args.next(),
                "--port" => port = args.next().and_then(|v| v.parse().ok()),
                "--web-dir" => web_dir = args.next().map(PathBuf::from),
                "--help" | "-h" => {
                    eprintln!(
                        "actual-relay [OPTIONS]\n  --data-dir <dir>   data directory (default: $ACTUAL_DATA_DIR, /data if it exists, else ./data)\n  --host <addr>      listen address (default: $ACTUAL_HOST or 0.0.0.0)\n  --port <port>      listen port (default: $ACTUAL_PORT or 5006)\n  --web-dir <dir>    static web client directory (default: $ACTUAL_WEB_DIR or ./web)"
                    );
                    std::process::exit(0);
                }
                other => {
                    eprintln!("unknown argument: {other} (use --help)");
                    std::process::exit(2);
                }
            }
        }

        let data_dir = data_dir
            .or_else(|| std::env::var("ACTUAL_DATA_DIR").ok().map(PathBuf::from))
            .unwrap_or_else(|| {
                if PathBuf::from("/data").is_dir() {
                    PathBuf::from("/data")
                } else {
                    PathBuf::from("data")
                }
            });

        let server_files_dir = std::env::var("ACTUAL_SERVER_FILES")
            .ok()
            .map(PathBuf::from)
            .unwrap_or_else(|| data_dir.join("server-files"));
        let user_files_dir = std::env::var("ACTUAL_USER_FILES")
            .ok()
            .map(PathBuf::from)
            .unwrap_or_else(|| data_dir.join("user-files"));

        let web_dir = web_dir
            .or_else(|| std::env::var("ACTUAL_WEB_DIR").ok().map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("web"));

        let host = host
            .or_else(|| std::env::var("ACTUAL_HOST").ok())
            .unwrap_or_else(|| "0.0.0.0".to_string());
        let port = port
            .or_else(|| std::env::var("ACTUAL_PORT").ok().and_then(|v| v.parse().ok()))
            .unwrap_or(DEFAULT_PORT);

        Config {
            data_dir,
            server_files_dir,
            user_files_dir,
            web_dir,
            host,
            port,
        }
    }

    pub fn account_db_path(&self) -> PathBuf {
        self.server_files_dir.join("account.sqlite")
    }

    /// Path of the opaque budget blob for a file id. The id is
    /// validated as a UUID by the handlers before this is called,
    /// so no path traversal is possible through it.
    pub fn user_file_path(&self, file_id: &str) -> PathBuf {
        self.user_files_dir.join(format!("{file_id}.blob"))
    }
}
