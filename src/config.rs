//! Configuration for `actual-relay`.
//!
//! Layout:
//! ```text
//! <data-dir>/
//!   server-files/account.sqlite
//!   user-files/<file-id>.blob
//!   user-files/group-<group-id>.sqlite
//! ```
//! * `ACTUAL_DATA_DIR` / `--data-dir`: data directory (default `/data` if
//!   it exists, otherwise `./data`).
//! * `ACTUAL_SERVER_FILES` / `ACTUAL_USER_FILES`: subdirectory overrides.
//! * `ACTUAL_PORT` / `--port`: listen port (default `5006`).
//! * `ACTUAL_HOST` / `--host`: listen address (default `0.0.0.0`).
//! * `ACTUAL_WEB_DIR` / `--web-dir`: static web client directory (default `web`).
//! * `ACTUAL_SW_BYPASS_PREFIXES` / `--sw-bypass-prefix`: extra URL path
//!   prefixes (comma-separated, e.g. `/importer`) to exclude from the web
//!   client's Workbox service-worker `NavigationRoute` so same-origin
//!   companion apps are never hijacked. `/relay` and `/importer` are
//!   bypassed by default.

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    pub data_dir: PathBuf,
    pub server_files_dir: PathBuf,
    pub user_files_dir: PathBuf,
    pub web_dir: PathBuf,
    pub host: String,
    pub port: u16,
    pub sw_bypass_prefixes: Vec<String>,
}

pub const DEFAULT_PORT: u16 = 5006;
/// Maximum budget-file upload, in bytes (upstream default: 20 MB,
/// `fileSizeLimitMB` in `load-config.js`).
pub const MAX_UPLOAD_BYTES: usize = 20 * 1024 * 1024;
/// Maximum budget-file upload for `application/encrypted-file`
/// bodies, in bytes (upstream default: 50 MB,
/// `syncEncryptedFileSizeLimitMB` in `load-config.js`).
pub const MAX_UPLOAD_ENCRYPTED_BYTES: usize = 50 * 1024 * 1024;

fn parse_port(raw: &str, source: &str) -> u16 {
    match raw.parse::<u16>() {
        Ok(p) if p > 0 => p,
        _ => {
            eprintln!("invalid port from {source}: {raw:?} (expected 1..=65535)");
            std::process::exit(2);
        }
    }
}

fn require_arg(args: &mut impl Iterator<Item = String>, flag: &str) -> String {
    match args.next() {
        Some(v) if !v.is_empty() => v,
        _ => {
            eprintln!("missing value for {flag} (use --help)");
            std::process::exit(2);
        }
    }
}

/// Normalise a comma-separated list of URL path prefixes (ensuring a
/// leading `/` and trimming trailing `/`), ignoring empty entries.
pub fn parse_bypass_prefixes(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let trimmed = s.trim_end_matches('/');
            if trimmed.starts_with('/') {
                trimmed.to_string()
            } else {
                format!("/{trimmed}")
            }
        })
        .filter(|s| s != "/")
        .collect()
}

pub fn default_sw_bypass_prefixes() -> Vec<String> {
    vec!["/importer".to_string()]
}

impl Config {
    pub fn from_env_and_args() -> Self {
        let mut data_dir: Option<PathBuf> = None;
        let mut host: Option<String> = None;
        let mut port: Option<u16> = None;
        let mut web_dir: Option<PathBuf> = None;
        let mut sw_bypass_prefixes: Vec<String> = default_sw_bypass_prefixes();

        if let Ok(env_prefixes) = std::env::var("ACTUAL_SW_BYPASS_PREFIXES") {
            for p in parse_bypass_prefixes(&env_prefixes) {
                if !sw_bypass_prefixes.contains(&p) {
                    sw_bypass_prefixes.push(p);
                }
            }
        }

        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--data-dir" => data_dir = Some(PathBuf::from(require_arg(&mut args, "--data-dir"))),
                "--host" => host = Some(require_arg(&mut args, "--host")),
                "--port" => {
                    let raw = require_arg(&mut args, "--port");
                    port = Some(parse_port(&raw, "--port"));
                }
                "--web-dir" => web_dir = Some(PathBuf::from(require_arg(&mut args, "--web-dir"))),
                "--sw-bypass-prefix" => {
                    let raw = require_arg(&mut args, "--sw-bypass-prefix");
                    for p in parse_bypass_prefixes(&raw) {
                        if !sw_bypass_prefixes.contains(&p) {
                            sw_bypass_prefixes.push(p);
                        }
                    }
                }
                "--help" | "-h" => {
                    eprintln!(
                        "actual-relay [OPTIONS]\n  --data-dir <dir>          data directory (default: $ACTUAL_DATA_DIR, /data if it exists, else ./data)\n  --host <addr>             listen address (default: $ACTUAL_HOST or 0.0.0.0)\n  --port <port>             listen port (default: $ACTUAL_PORT or 5006)\n  --web-dir <dir>           static web client directory (default: $ACTUAL_WEB_DIR or ./web)\n  --sw-bypass-prefix <path> extra URL prefix(es) excluded from sw.js NavigationRoute (also $ACTUAL_SW_BYPASS_PREFIXES)"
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
        let port = match port {
            Some(p) => p,
            None => match std::env::var("ACTUAL_PORT") {
                Ok(raw) => parse_port(&raw, "ACTUAL_PORT"),
                Err(_) => DEFAULT_PORT,
            },
        };

        Config {
            data_dir,
            server_files_dir,
            user_files_dir,
            web_dir,
            host,
            port,
            sw_bypass_prefixes,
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

#[cfg(test)]
mod tests {
    use super::parse_bypass_prefixes;

    #[test]
    fn bypass_prefix_parsing_normalises_and_filters() {
        assert_eq!(
            parse_bypass_prefixes("importer, /app/ , /, ,/foo/bar/"),
            vec!["/importer", "/app", "/foo/bar"]
        );
    }
}
