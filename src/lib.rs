//! Actual Budget Rust sync relay — M1+M2.
//!
//! Endpoints (see `handlers.rs` for the verified wire shapes):
//! * `GET /health`
//! * `GET /account/needs-bootstrap`, `POST /account/bootstrap`,
//!   `POST /account/login`, `GET /account/validate`,
//!   `POST /account/logout`, `POST /account/change-password`
//! * M2.1: `GET /account/get-user` (same user object as
//!   `/account/validate`; the iPhone app calls it — before M2.1 it
//!   fell through to the SPA fallback and returned `index.html`),
//!   `GET /account/login-methods`, `POST /account/server-prefs`
//! * M2.2: `GET /info` (upstream `app.ts` shape
//!   `{"build":{"name","description","version"}}`),
//!   `GET /admin/owner-created/` (bare JSON `true`, upstream
//!   `app-admin.js`); login-methods / needs-bootstrap now return
//!   the full password method object with integer `active: 1`
//!   (Actuali requires it — see `handlers.rs`); trailing-slash
//!   normalisation for API routes (see `build_service`); API
//!   requests that match no route return 404 JSON, never
//!   `index.html` — for every first segment upstream mounts in
//!   `app.ts` (26.12.0), not just the ones the relay implements
//!   (see `fallback_handler`); `GET /account/server-prefs`
//!   (app-compat, upstream has only POST) returns
//!   `{"status":"ok","data":{"prefs":{}}}`.
//! * `GET /api-keys` (stub: `{"status":"ok","data":[]}`, authenticated)
//!   and `GET /relay` (plain HTML info page) — M2.8, v0.1.8.
//! * `GET /sync/list-user-files`, `GET /sync/download-user-file`,
//!   `POST /sync/upload-user-file` (20 MB limit generally, 50 MB
//!   for `application/encrypted-file` uploads — upstream's
//!   `syncEncryptedFileSizeLimitMB`; over the limit → HTTP 413
//!   JSON `file-too-large`),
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
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{header, Method, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::json;
use state::AppState;
use std::sync::Arc;
use tower::ServiceExt;
use tower_http::normalize_path::NormalizePath;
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
        .route("/info", get(handlers::info))
        .route("/relay", get(handlers::relay_info))
        .route("/api-keys", get(handlers::list_api_keys))
        .route("/admin/owner-created", get(handlers::owner_created))
        .route("/admin/owner-created/", get(handlers::owner_created))
        .route("/account/needs-bootstrap", get(handlers::needs_bootstrap))
        .route("/account/bootstrap", post(handlers::bootstrap))
        .route("/account/login", post(handlers::login))
        .route("/account/validate", get(handlers::validate))
        .route("/account/get-user", get(handlers::get_user))
        .route("/account/login-methods", get(handlers::login_methods))
        .route(
            "/account/server-prefs",
            get(handlers::get_server_prefs).post(handlers::server_prefs),
        )
        .route("/account/logout", post(handlers::logout))
        .route("/account/change-password", post(handlers::change_password))
        .route("/sync/list-user-files", get(handlers::list_user_files))
        .route("/sync/download-user-file", get(handlers::download_user_file))
        // No DefaultBodyLimit layer here: the upload handler
        // enforces its own content-type-aware limit while
        // buffering (20 MB general, 50 MB for
        // application/encrypted-file — M2.7, round-4 audit R4-M2),
        // so an over-limit upload gets the JSON `file-too-large`
        // error instead of axum's plain-text 413.
        .route("/sync/upload-user-file", post(handlers::upload_user_file))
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
        .fallback(fallback_handler)
        .method_not_allowed_fallback(method_not_allowed_handler)
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}

/// The service actually served (see `main.rs`) and exercised by
/// the tests: the router wrapped in tower-http's
/// `NormalizePathLayer::trim_trailing_slash()` OUTSIDE the router,
/// so the path is normalised BEFORE route matching. A
/// `Router::layer(...)` would run after matching and would not
/// fix trailing-slash API calls at all. Trimming removes a
/// trailing slash (`/account/get-user/` → `/account/get-user`),
/// preserves `/` itself and preserves query strings, so clients
/// that append `/` to API paths (Actuali, curl, …) hit the real
/// route instead of the SPA fallback.
pub fn build_service(state: Arc<AppState>) -> NormalizePath<Router> {
    NormalizePath::trim_trailing_slash(build_router(state))
}

/// Make-service for `axum::serve`: `axum::serve` takes a service
/// over the listener's incoming stream, not a plain request
/// service, so each accepted connection gets a fresh
/// `build_service` (normalised router) from here.
#[derive(Clone)]
pub struct NormalizedMakeService {
    state: Arc<AppState>,
}

impl NormalizedMakeService {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }
}

impl tower::Service<axum::serve::IncomingStream<'_, tokio::net::TcpListener>>
    for NormalizedMakeService
{
    type Response = NormalizePath<Router>;
    type Error = std::convert::Infallible;
    type Future = std::future::Ready<
        Result<NormalizePath<Router>, std::convert::Infallible>,
    >;

    fn poll_ready(
        &mut self,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), std::convert::Infallible>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn call(
        &mut self,
        _stream: axum::serve::IncomingStream<'_, tokio::net::TcpListener>,
    ) -> std::future::Ready<Result<NormalizePath<Router>, std::convert::Infallible>> {
        std::future::ready(Ok(build_service(self.state.clone())))
    }
}

/// A known API path with the wrong method: JSON 405, never an
/// empty body and never HTML.
async fn method_not_allowed_handler() -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        Json(json!({"status": "error", "reason": "method-not-allowed"})),
    )
}

/// Fallback for requests that match no route (M2.2, extended M2.7).
///
/// * API paths return 404 JSON, never `index.html`. Before M2.2 an
///   unknown API path fell through to the SPA fallback and returned
///   200 `text/html`, which clients (correctly) read as "the server
///   responded with a login page instead of data". M2.7 (round-4
///   audit R4-M9): the allowlist covers every first segment
///   upstream mounts in `app.ts` (26.12.0) — `/sync`, `/account`,
///   `/api-keys`, `/gocardless`, `/simplefin`, `/pluggyai`,
///   `/akahu`, `/enablebanking`, `/secret`, `/cors-proxy`,
///   `/admin`, `/openid`, plus `GET /mode`, `/info`, `/health`,
///   `/metrics` — not just the routes the relay implements. The
///   relay deliberately has no bank-sync, OpenID or metrics code,
///   but a client calling one of those segments (e.g. the web
///   client's bank-sync status calls, which do `response.json()`
///   on the reply) must get JSON, not HTML. (`GET /api-keys`
///   itself is a real route since M2.8 — the stub — so only its
///   sub-paths and other methods fall through here.)
/// * Everything else (GET/HEAD only) is served from `web/` with
///   the upstream SPA fallback: static files, and any other path
///   returns `index.html` so the React router can handle deep
///   links (`/login`, `/budget/<id>`).
async fn fallback_handler(
    State(state): State<Arc<AppState>>,
    req: Request<Body>,
) -> Response {
    let path = req.uri().path().to_string();
    let first_segment = path.split('/').nth(1).unwrap_or("");
    let is_api = matches!(
        first_segment,
        "account"
            | "sync"
            | "admin"
            | "api-keys"
            | "gocardless"
            | "simplefin"
            | "pluggyai"
            | "akahu"
            | "enablebanking"
            | "secret"
            | "cors-proxy"
            | "openid"
            | "mode"
            | "metrics"
            | "info"
            | "health"
    );
    if is_api || (req.method() != Method::GET && req.method() != Method::HEAD) {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"status": "error", "reason": "not-found"})),
        )
            .into_response();
    }
    let web_dir = state.config.web_dir.clone();
    let svc = ServeDir::new(web_dir.clone())
        .fallback(ServeFile::new(web_dir.join("index.html")));
    match svc.oneshot(req).await {
        Ok(res) => res.into_response(),
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"status": "error", "reason": "not-found"})),
        )
            .into_response(),
    }
}
