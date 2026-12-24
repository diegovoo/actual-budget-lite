//! Actual Budget Rust sync relay, M1+M2.
//!
//! Endpoints (see `handlers.rs` for the verified wire shapes):
//! * `GET /health`
//! * `GET /account/needs-bootstrap`, `POST /account/bootstrap`,
//!   `POST /account/login`, `GET /account/validate`,
//!   `POST /account/logout`, `POST /account/change-password`
//! * M2.1: `GET /account/get-user` (same user object as
//!   `/account/validate`; the iPhone app calls it, before M2.1 it
//!   fell through to the SPA fallback and returned `index.html`),
//!   `GET /account/login-methods`, `POST /account/server-prefs`
//! * M2.2: `GET /info` (upstream `app.ts` shape
//!   `{"build":{"name","description","version"}}`),
//!   `GET /admin/owner-created/` (bare JSON `true`, upstream
//!   `app-admin.js`); login-methods / needs-bootstrap now return
//!   the full password method object with integer `active: 1`
//!   (Actuali requires it, see `handlers.rs`); trailing-slash
//!   normalisation for API routes (see `build_service`); API
//!   requests that match no route return 404 JSON, never
//!   `index.html`, for every first segment upstream mounts in
//!   `app.ts` (26.12.0), not just the ones the relay implements
//!   (see `fallback_handler`); `GET /account/server-prefs`
//!   (app-compat, upstream has only POST) returns
//!   `{"status":"ok","data":{"prefs":{}}}`.
//! * `GET /api-keys` (stub: `{"status":"ok","data":[]}`, authenticated)
//!   and `GET /relay` (plain HTML info page), M2.8, v0.1.8.
//! * M2.9, v0.1.9: fail-safe notice for the client's dead Bank
//!   Sync / OpenID / Add-key buttons. `/openid/*` 404s carry the
//!   descriptive reason `openid-not-built-into-this-relay` (the
//!   client interpolates it into its error message), and
//!   `index.html` is served with `<script src="/relay-notice.js">`
//!   injected at serve time, the script intercepts clicks on
//!   those buttons and shows a short notice instead of opening a
//!   dead setup wizard. Built client files on disk are never
//!   modified; `sw.js` is served with its `index.html` precache
//!   revision rewritten so existing installs pick the injection
//!   up. If a future client renames the button labels, nothing
//!   matches and behaviour reverts to the plain honest errors,
//!   no rebuild needed at upgrade time. M2.10, v0.1.10 extends
//!   coverage to every other bank-sync entry point ("Link
//!   account", "Set up bank sync", "Link bank account", "Edit
//!   setup", account-header "Bank Sync") after a full UI sweep,
//!   and gives every unimplemented API segment a descriptive
//!   "not-built-into-this-relay" 404 reason. M2.11, v0.1.11:
//!   the five bank-sync provider status calls the Bank Sync
//!   settings page makes on load are stubbed truthfully
//!   (`configured: false`, authenticated), four of the client's
//!   status hooks have no error handling, so the v0.1.10 404s
//!   stacked red internal-error toasts on that page, and the
//!   served `sw.js` now also activates immediately
//!   (skipWaiting + clients.claim, revision suffix `-relay2`),
//!   because the client's prompt-gated service-worker update
//!   meant existing installs kept serving the uninjected
//!   precached index.html and never saw the notice.
//! * `GET /sync/list-user-files`, `GET /sync/download-user-file`,
//!   `POST /sync/upload-user-file` (20 MB limit generally, 50 MB
//!   for `application/encrypted-file` uploads, upstream's
//!   `syncEncryptedFileSizeLimitMB`; over the limit → HTTP 413
//!   JSON `file-too-large`),
//!   `GET /sync/get-user-file-info`,
//!   `POST /sync/update-user-filename`,
//!   `POST /sync/delete-user-file`, `POST /sync/reset-user-file`,
//!   `POST /sync/user-get-key`, `POST /sync/user-create-key`
//! * `POST /sync/sync`, protobuf sync round-trip (M1): decodes a
//!   `SyncRequest`, stores envelopes, returns a `SyncResponse`
//!   with the messages the client is missing + the Merkle trie.
//! * `/`, static files from the web directory (real pinned web
//!   client, v26.12.0, see README), with the upstream SPA fallback:
//!   any other GET path serves `index.html` so the React router can
//!   handle deep links (`/login`, `/budget/<id>`).
//!
//! Every response carries upstream's security headers (see
//! `security_headers`, matching `app.ts`): COOP/COEP for the
//! cross-origin isolation the web client needs (it uses
//! `SharedArrayBuffer` for its SQLite worker) plus the production
//! Content-Security-Policy. Without COOP/COEP the client cannot
//! start, this was verified against upstream's `app.ts` and the
//! built client's `_headers` file, not assumed.
//!
//! There is NO bank-sync code anywhere in this program, no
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
use axum::extract::State;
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
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        header::HeaderValue::from_static("no-referrer"),
    );
    res
}

pub fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(handlers::health))
        .route("/info", get(handlers::info))
        .route("/relay", get(handlers::relay_info))
        .route("/relay-notice.js", get(handlers::relay_notice_js))
        .route("/api-keys", get(handlers::list_api_keys))
        // M2.11: bank-sync provider status stubs (read-only,
        // authenticated, `configured: false`) so the Bank Sync
        // settings page loads calmly instead of stacking red
        // internal-error toasts. Setup/link/mutation routes under
        // these segments stay descriptive 404s (fallback_handler).
        .route("/gocardless/status", post(handlers::gocardless_status))
        .route("/simplefin/status", post(handlers::simplefin_status))
        .route("/pluggyai/status", post(handlers::pluggyai_status))
        .route("/akahu/status", post(handlers::akahu_status))
        .route(
            "/enablebanking/status",
            post(handlers::enablebanking_status),
        )
        // M2.12: secret existence check (read-only). Upstream
        // GET /secret/:name answers 204 if set, 404 "key not
        // found" if not; the relay stores no secrets, so 404 is
        // the truth. loot-core checkSecret catches it. Setting a
        // secret (POST /secret) stays a descriptive 404.
        .route("/secret/{name}", get(handlers::secret_check))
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
        // application/encrypted-file, M2.7, round-4 audit R4-M2),
        // so an over-limit upload gets the JSON `file-too-large`
        // error instead of axum's plain-text 413.
        .route("/sync/upload-user-file", post(handlers::upload_user_file))
        .route("/sync/get-user-file-info", get(handlers::get_user_file_info))
        .route("/sync/update-user-filename", post(handlers::update_user_filename))
        .route("/sync/delete-user-file", post(handlers::delete_user_file))
        .route("/sync/reset-user-file", post(handlers::reset_user_file))
        .route("/sync/user-get-key", post(handlers::user_get_key))
        .route("/sync/user-create-key", post(handlers::user_create_key))
        // No DefaultBodyLimit layer on /sync/sync either: handlers::sync
        // enforces the 20 MB / 50 MB limit while reading the body so
        // over-limit requests get JSON `file-too-large` instead of plain text.
        .route("/sync/sync", post(handlers::sync))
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
///   upstream mounts in `app.ts` (26.12.0), `/sync`, `/account`,
///   `/api-keys`, `/gocardless`, `/simplefin`, `/pluggyai`,
///   `/akahu`, `/enablebanking`, `/secret`, `/cors-proxy`,
///   `/admin`, `/openid`, plus `GET /mode`, `/info`, `/health`,
///   `/metrics`, not just the routes the relay implements. The
///   relay deliberately has no bank-sync, OpenID or metrics code,
///   but a client calling one of those segments (e.g. the web
///   client's bank-sync status calls, which do `response.json()`
///   on the reply) must get JSON, not HTML. (`GET /api-keys`
///   itself is a real route since M2.8, the stub, so only its
///   sub-paths and other methods fall through here.)
/// * Everything else (GET/HEAD only) is served from `web/` with
///   the upstream SPA fallback: static files, and any other path
///   returns `index.html` so the React router can handle deep
///   links (`/login`, `/budget/<id>`).
/// * M2.9: two responses are transformed at serve time (the files
///   on disk are never modified). `index.html`, for `/`,
///   `/index.html` and SPA deep links, gets
///   `<script src="/relay-notice.js" defer></script>` inserted
///   before `</head>` (external same-origin file: the relay CSP
///   allows `script-src 'self'`, blocks inline), and `sw.js` gets
///   its `index.html` precache revision rewritten so existing
///   installs refetch the injected index instead of serving the
///   original from the service-worker precache forever. Both are
///   served `no-cache`. Both transforms are deterministic and
///   no-op when their pattern is absent (a future client with a
///   different `index.html`/`sw.js` shape simply gets served
///   as-is, fail-safe, no per-upgrade rework).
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
        // M2.9: OpenID gets a descriptive reason. Loot-core's
        // `post()` propagates the JSON `reason` verbatim and the
        // OpenID error mapper interpolates it, so the UI shows
        // "(ref: openid-not-built-into-this-relay)" instead of
        // "(ref: not-found)". Never HTTP 500 here, the client
        // forces that reason to "internal".
        // M2.10: every deliberately-unimplemented segment gets
        // the same treatment. The web client's bank-sync and
        // API-key error mappers swallow the reason (covered by
        // the notice script instead), but other clients and
        // devtools show it, and "not built on purpose" must be
        // distinguishable from "broken" everywhere. Still an
        // honest 404 either way, only the reason string is
        // more specific. Unknown routes under implemented
        // segments (account/sync/info/health) and mode/metrics
        // keep plain `not-found`.
        let reason = match first_segment {
            "openid" => "openid-not-built-into-this-relay",
            "gocardless" | "simplefin" | "pluggyai" | "akahu"
            | "enablebanking" | "secret" => {
                "bank-sync-not-built-into-this-relay"
            }
            "api-keys" => "api-keys-not-built-into-this-relay",
            "admin" => "multi-user-not-built-into-this-relay",
            "cors-proxy" => "cors-proxy-not-built-into-this-relay",
            _ => "not-found",
        };
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"status": "error", "reason": reason})),
        )
            .into_response();
    }
    let web_dir = state.config.web_dir.clone();
    // M2.9 serve-time transforms. Only the two fixed filenames
    // are ever read here; everything else delegates to ServeDir
    // (which handles path traversal safely) exactly as before.
    if path == "/sw.js" {
        if let Ok(sw) = tokio::fs::read_to_string(web_dir.join("sw.js")).await {
            return (
                [
                    (
                        header::CONTENT_TYPE,
                        "application/javascript; charset=utf-8",
                    ),
                    (header::CACHE_CONTROL, "no-cache"),
                ],
                rewrite_sw(&sw, &state.config.sw_bypass_prefixes),
            )
                .into_response();
        }
        // No sw.js on disk: fall through to ServeDir behaviour.
    } else {
        // Serve the injected index for `/`, `/index.html` and any
        // path that is not an existing static file (SPA deep
        // links). Existing files (hashed bundles, icons, …) are
        // served untouched by ServeDir below. Only safe relative
        // paths (no `..` or root components) are probed on disk.
        let safe_rel = {
            let trimmed = path.trim_start_matches('/');
            !trimmed.is_empty()
                && path != "/index.html"
                && std::path::Path::new(trimmed)
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
        };
        let is_existing_file = if safe_rel {
            tokio::fs::metadata(web_dir.join(path.trim_start_matches('/')))
                .await
                .map(|m| m.is_file())
                .unwrap_or(false)
        } else {
            false
        };
        if !is_existing_file {
            if let Ok(index) =
                tokio::fs::read_to_string(web_dir.join("index.html")).await
            {
                return (
                    [
                        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                        (header::CACHE_CONTROL, "no-cache"),
                    ],
                    inject_notice_script(&index),
                )
                    .into_response();
            }
            // No index.html on disk: fall through to ServeDir.
        }
    }
    let svc = ServeDir::new(web_dir.clone())
        .fallback(ServeFile::new(web_dir.join("index.html")));
    match svc.oneshot(req).await {
        Ok(res) => {
            let mut res = res.into_response();
            // Content-hashed bundles in Actual's Vite build live under
            // /static/ and /kcab/: cache them immutably to avoid repeated
            // re-validations against a low-power host on every reload.
            if res.status() == StatusCode::OK
                && (path.starts_with("/static/") || path.starts_with("/kcab/"))
                && !res.headers().contains_key(header::CACHE_CONTROL)
            {
                res.headers_mut().insert(
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("public, max-age=31536000, immutable"),
                );
            }
            res
        }
        Err(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({"status": "error", "reason": "not-found"})),
        )
            .into_response(),
    }
}

/// M2.9: insert the notice-script tag before `</head>`. No-op if
/// the tag is already present or there is no `</head>` (a future
/// client shape we don't recognise is served exactly as built).
fn inject_notice_script(index_html: &str) -> String {
    const TAG: &str = "<script src=\"/relay-notice.js\" defer></script>";
    if index_html.contains("/relay-notice.js") {
        return index_html.to_string();
    }
    match index_html.find("</head>") {
        Some(pos) => {
            let mut out = String::with_capacity(index_html.len() + TAG.len());
            out.push_str(&index_html[..pos]);
            out.push_str(TAG);
            out.push_str(&index_html[pos..]);
            out
        }
        None => index_html.to_string(),
    }
}

/// M2.9: append a relay suffix to the `index.html` precache
/// revision inside Workbox's `sw.js`
/// (`{url:"index.html",revision:"4f4d…"}` →
/// `revision:"4f4d…-relay2"`), so existing installs treat the
/// precached index as changed and refetch it, through the relay,
/// so injected. Deterministic; no-op if the pattern is absent
/// (e.g. `revision:null`, a different precache format). In the
/// no-op case existing installs simply pick the injection up at
/// the next client upgrade, when `sw.js` changes naturally.
///
/// M2.11: the suffix moved `-relay1` → `-relay2` AND a small
/// activation snippet is appended, because the revision rewrite
/// alone did not reach the maintainer's browser: the client registers the
/// service worker with `registerType: 'prompt'`
/// (`browser-preload.js` `registerSW({immediate:true,
/// onNeedRefresh})`), so a changed `sw.js` installs a *waiting*
/// worker that only activates when the user accepts the in-app
/// update prompt (Workbox's generated worker calls
/// `skipWaiting()` only on a `SKIP_WAITING` message). Until then
/// the old worker keeps serving the original, uninjected
/// precached `index.html`, exactly what the maintainer saw on v0.1.10
/// (Bank Sync page, no notice). The appended listeners make the
/// new worker activate and claim clients immediately on install;
/// the next navigation/reload then serves the injected index
/// from the refreshed precache. This is safe here because the
/// only precache entry whose content differs from upstream is
/// `index.html` (the script tag), every hashed bundle is
/// byte-identical, so no mixed-version asset set can result.
/// The snippet is appended only when the precache pattern was
/// recognised (same condition as the revision rewrite), so an
/// unrecognised future `sw.js` is still served exactly as built.
/// Escape a URL path prefix for inclusion inside a JS `/.../` regex literal.
fn js_regex_escape_path(prefix: &str) -> String {
    let mut out = String::with_capacity(prefix.len() + 8);
    for ch in prefix.chars() {
        match ch {
            '/' | '.' | '^' | '$' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|'
            | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Add `/relay` (always) plus any configured `bypass_prefixes` (e.g.
/// `/importer` for same-origin companion apps) to Workbox's
/// `NavigationRoute` `denylist:[...]` so the service worker does not
/// hijack navigations to those paths with Actual's precached `index.html`.
/// Idempotent; no-op if `NavigationRoute` / `denylist:[` is absent.
fn rewrite_sw_denylist(sw_js: &str, bypass_prefixes: &[String]) -> String {
    let Some(nav_pos) = sw_js.find("NavigationRoute(") else {
        return sw_js.to_string();
    };
    const NEEDLE: &str = "denylist:[";
    let Some(rel_deny) = sw_js[nav_pos..].find(NEEDLE) else {
        return sw_js.to_string();
    };
    let insert_at = nav_pos + rel_deny + NEEDLE.len();

    let mut prefixes: Vec<&str> = vec!["/relay"];
    for p in bypass_prefixes {
        let trimmed = p.trim_end_matches('/');
        if !trimmed.is_empty() && trimmed != "/" && !prefixes.contains(&trimmed) {
            prefixes.push(trimmed);
        }
    }

    let mut additions = String::new();
    for p in prefixes {
        let entry = format!("/^{}(?:\\/.*)?$/,", js_regex_escape_path(p));
        if !sw_js[insert_at..].contains(&entry) {
            additions.push_str(&entry);
        }
    }
    if additions.is_empty() {
        return sw_js.to_string();
    }

    let mut out = String::with_capacity(sw_js.len() + additions.len());
    out.push_str(&sw_js[..insert_at]);
    out.push_str(&additions);
    out.push_str(&sw_js[insert_at..]);
    out
}

fn rewrite_sw(sw_js: &str, bypass_prefixes: &[String]) -> String {
    let with_rev = rewrite_sw_index_revision(sw_js);
    rewrite_sw_denylist(&with_rev, bypass_prefixes)
}

fn rewrite_sw_index_revision(sw_js: &str) -> String {
    const NEEDLE: &str = "index.html\",revision:\"";
    const SUFFIX: &str = "-relay4";
    const ACTIVATION: &str = "\n// actual-relay: activate immediately so the \
        injected index.html and denylist are picked up without waiting for the \
        client's update prompt. Also navigate open windows once (cache-guarded) \
        so the first reload after an upgrade lands on the updated index.\n\
        self.addEventListener('install',function(){self.skipWaiting();});\n\
        self.addEventListener('activate',function(e){e.waitUntil((async function(){\
        var ws=await self.clients.matchAll({type:'window'});\
        await self.clients.claim();\
        if(!ws.length)return;\
        try{var c=await caches.open('actual-relay-sw-relay4');\
        if(await c.match('/__relay_sw_relay4'))return;\
        await c.put('/__relay_sw_relay4',new Response('1'));\
        for(var i=0;i<ws.length;i++){try{await ws[i].navigate(ws[i].url);}catch(_){}}\
        }catch(_){}})());});\n";
    let Some(start) = sw_js.find(NEEDLE) else {
        return sw_js.to_string();
    };
    let rev_start = start + NEEDLE.len();
    let Some(rev_len) = sw_js[rev_start..].find('"') else {
        return sw_js.to_string();
    };
    let rev_end = rev_start + rev_len;
    let mut out = String::with_capacity(sw_js.len() + SUFFIX.len() + ACTIVATION.len());
    if sw_js[rev_start..rev_end].ends_with(SUFFIX) {
        out.push_str(sw_js);
    } else {
        out.push_str(&sw_js[..rev_end]);
        out.push_str(SUFFIX);
        out.push_str(&sw_js[rev_end..]);
    }
    if let Some(pos) = out.find("\n// actual-relay: activate immediately") {
        out.truncate(pos);
    }
    out.push_str(ACTIVATION);
    out
}

#[cfg(test)]
mod tests {
    use super::{inject_notice_script, rewrite_sw, rewrite_sw_denylist, rewrite_sw_index_revision};

    #[test]
    fn injects_notice_script_before_head_close() {
        let html = "<html><head><title>Actual</title></head><body></body></html>";
        let out = inject_notice_script(html);
        assert!(out.contains(
            "<script src=\"/relay-notice.js\" defer></script></head>"
        ));
        // Idempotent: a second pass changes nothing.
        assert_eq!(inject_notice_script(&out), out);
    }

    #[test]
    fn injection_noops_without_head_close() {
        let html = "<html><body>no head here</body></html>";
        assert_eq!(inject_notice_script(html), html);
    }

    #[test]
    fn rewrites_sw_index_revision() {
        let sw = "precacheAndRoute([{url:\"manifest.webmanifest\",revision:\"48f0\"},\
                  {url:\"index.html\",revision:\"4f4d77de\"},\
                  {url:\"favicon.ico\",revision:\"105b\"}])";
        let out = rewrite_sw_index_revision(sw);
        assert!(out.contains("index.html\",revision:\"4f4d77de-relay4\""));
        // Other revisions untouched, and idempotent.
        assert!(out.contains("manifest.webmanifest\",revision:\"48f0\""));
        assert!(out.contains("favicon.ico\",revision:\"105b\""));
        assert!(out.contains("self.skipWaiting()"));
        assert!(out.contains("self.clients.claim()"));
        assert!(out.contains("actual-relay-sw-relay4"));
        assert!(out.contains(".navigate("));
        assert_eq!(rewrite_sw_index_revision(&out), out);
        // Earlier -relay1 / -relay3 inputs upgrade cleanly.
        let old = sw.replace("4f4d77de", "4f4d77de-relay1");
        let upgraded = rewrite_sw_index_revision(&old);
        assert!(upgraded.contains("4f4d77de-relay1-relay4"));
        assert!(upgraded.contains("self.skipWaiting()"));
    }

    #[test]
    fn rewrites_sw_navigation_denylist() {
        let sw = "e.registerRoute(new e.NavigationRoute(e.createHandlerBoundToURL(\"/index.html\"),\
                  {denylist:[/^\\/account\\/.*$/]}))";
        let prefixes = vec!["/importer".to_string(), "/custom.app".to_string()];
        let out = rewrite_sw_denylist(sw, &prefixes);
        assert!(out.contains("denylist:[/^\\/relay(?:\\/.*)?$/,/^\\/importer(?:\\/.*)?$/,/^\\/custom\\.app(?:\\/.*)?$/,/^\\/account\\/.*$/]"));
        // Idempotent.
        assert_eq!(rewrite_sw_denylist(&out, &prefixes), out);
        // Combined rewrite works on full sw.js shape and no-ops when absent.
        let combined = rewrite_sw(sw, &prefixes);
        assert_eq!(combined, out);
    }

    #[test]
    fn sw_rewrite_noops_when_pattern_absent() {
        // revision:null form and no precache entry at all.
        let sw_null = "{url:\"index.html\",revision:null}";
        assert_eq!(rewrite_sw_index_revision(sw_null), sw_null);
        let sw_none = "self.addEventListener('fetch', () => {})";
        assert_eq!(rewrite_sw_index_revision(sw_none), sw_none);
        assert_eq!(rewrite_sw_denylist(sw_none, &["/importer".to_string()]), sw_none);
        // Unterminated revision string: leave it alone.
        let sw_broken = "{url:\"index.html\",revision:\"abc}";
        assert_eq!(rewrite_sw_index_revision(sw_broken), sw_broken);
    }
}
