//! Actual Budget Rust sync relay — M1+M2.
//!
//! Endpoints (see `handlers.rs` for the verified wire shapes):
//! * `GET /health`
//! * `GET /account/needs-bootstrap`, `POST /account/bootstrap`,
//!   `POST /account/login`, `GET /account/validate`,
//!   `POST /account/logout`, `POST /account/change-password`
//! * `GET /sync/list-user-files`, `GET /sync/download-user-file`,
//!   `POST /sync/upload-user-file` (20 MB limit),
//!   `GET /sync/get-user-file-info`,
//!   `POST /sync/update-user-filename`,
//!   `POST /sync/delete-user-file`, `POST /sync/reset-user-file`,
//!   `POST /sync/user-get-key`, `POST /sync/user-create-key`
//! * `POST /sync/sync` — protobuf sync round-trip (M1): decodes a
//!   `SyncRequest`, stores envelopes, returns a `SyncResponse`
//!   with the messages the client is missing + the Merkle trie.
//! * `/` — static files from the web directory (real pinned web
//!   client, v26.12.0 — see README), with the upstream SPA fallback:
//!   any other GET path serves `index.html` so the React router can
//!   handle deep links (`/login`, `/budget/<id>`).
//!
//! Every response carries upstream's security headers (see
//! `security_headers`, matching `app.ts`): COOP/COEP for the
//! cross-origin isolation the web client needs (it uses
//! `SharedArrayBuffer` for its SQLite worker) plus the production
//! Content-Security-Policy. Without COOP/COEP the client cannot
//! start — this was verified against upstream's `app.ts` and the
//! built client's `_headers` file, not assumed.
//!
//! There is NO bank-sync code anywhere in this program — no
//! GoCardless, SimpleFIN, or Enable Banking routes, tokens, or
//! credentials. The relay is single-user, LAN/Tailscale only: never
//! port-forward port 5006 to the internet.

pub mod account_db;
pub mod auth;
pub mod config;
pub mod crdt;
pub mod handlers;
pub mod proto;
pub mod state;
pub mod sync_store;

use axum::body::Body;
use axum::extract::DefaultBodyLimit;
use axum::http::{header, Request};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use state::AppState;
use std::sync::Arc;
use tower_http::services::{ServeDir, ServeFile};

/// Upstream `app.ts` sets these on every response (an `app.use`
/// middleware, so API responses get them too). The web client
/// needs cross-origin isolation: it runs its SQLite worker on a
/// `SharedArrayBuffer`, which browsers only allow when the page is
/// cross-origin isolated (COOP + COEP). The CSP is upstream's
/// production policy verbatim.
async fn security_headers(req: Request<Body>, next: Next) -> Response {
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    headers.insert(
        "Cross-Origin-Opener-Policy",
        header::HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        "Cross-Origin-Embedder-Policy",
        header::HeaderValue::from_static("require-corp"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        header::HeaderValue::from_static(
            "default-src 'self' blob:; img-src 'self' blob: data:; \
             script-src 'self' 'unsafe-eval' blob:; \
             style-src 'self' 'unsafe-inline'; font-src 'self' data:; \
             connect-src http: https:",
        ),
    );
    res
}

pub fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(handlers::health))
        .route("/account/needs-bootstrap", get(handlers::needs_bootstrap))
        .route("/account/bootstrap", post(handlers::bootstrap))
        .route("/account/login", post(handlers::login))
        .route("/account/validate", get(handlers::validate))
        .route("/account/logout", post(handlers::logout))
        .route("/account/change-password", post(handlers::change_password))
        .route("/sync/list-user-files", get(handlers::list_user_files))
        .route("/sync/download-user-file", get(handlers::download_user_file))
        .route(
            "/sync/upload-user-file",
            post(handlers::upload_user_file)
                .layer(DefaultBodyLimit::max(config::MAX_UPLOAD_BYTES)),
        )
        .route("/sync/get-user-file-info", get(handlers::get_user_file_info))
        .route("/sync/update-user-filename", post(handlers::update_user_filename))
        .route("/sync/delete-user-file", post(handlers::delete_user_file))
        .route("/sync/reset-user-file", post(handlers::reset_user_file))
        .route("/sync/user-get-key", post(handlers::user_get_key))
        .route("/sync/user-create-key", post(handlers::user_create_key))
        .route(
            "/sync/sync",
            post(handlers::sync).layer(DefaultBodyLimit::max(50 * 1024 * 1024)),
        )
        .fallback_service(axum::routing::get_service(
            // SPA fallback, matching upstream `app.ts`: static files
            // are served from web/, and any other GET path returns
            // index.html so the React router can handle it (e.g.
            // /login, /budget/<id> on refresh or deep link).
            ServeDir::new(state.config.web_dir.clone()).fallback(ServeFile::new(
                state.config.web_dir.join("index.html"),
            )),
        ))
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}
