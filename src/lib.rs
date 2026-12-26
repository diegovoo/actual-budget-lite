//! Actual Budget Lite (`actual-relay`): lightweight single-user Rust sync
//! relay for Actual Budget.
//!
//! Serves the Actual sync/account HTTP API alongside the optional official
//! web client (`web/`, pinned 26.12.0). Never modifies `web/` on disk;
//! transforms `index.html` and `sw.js` at serve time (cached in memory and
//! revalidated by file metadata) to inject `/relay-notice.js` and exclude
//! `/relay` + `/importer` (and configured prefixes) from Workbox's
//! `NavigationRoute` denylist.

pub mod account_db;
pub mod auth;
pub mod config;
pub mod crdt;
pub mod handlers;
pub mod proto;
pub mod state;
pub mod sync_store;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header::{HeaderMap, HeaderName, HeaderValue};
use axum::http::{header, Method, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;
use state::{compute_etag, AppState, CachedWebAsset, FileStamp};
use std::net::SocketAddr;
use std::sync::Arc;
use tower::ServiceExt;
use tower_http::normalize_path::NormalizePath;

const HEADER_COOP: HeaderName = HeaderName::from_static("cross-origin-opener-policy");
const HEADER_COEP: HeaderName = HeaderName::from_static("cross-origin-embedder-policy");

/// Peer TCP socket address attached per accepted connection by
/// [`NormalizedMakeService`] so rate limiting can distinguish direct peers
/// from a local reverse proxy (e.g. Tailscale Serve on 127.0.0.1).
#[derive(Clone, Copy, Debug)]
pub struct PeerAddr(pub SocketAddr);

#[derive(Serialize)]
struct SimpleError {
    status: &'static str,
    reason: &'static str,
}

/// Check if an `If-None-Match` header matches `etag` (handles exact, weak
/// `W/`, comma-separated lists, and `*`).
pub fn etag_matches(headers: &HeaderMap, etag: &HeaderValue) -> bool {
    let Ok(target) = etag.to_str() else {
        return false;
    };
    let target_bare = target.strip_prefix("W/").unwrap_or(target);
    let Some(inm) = headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    inm.split(',').any(|part| {
        let p = part.trim();
        p == "*" || p == target || p.strip_prefix("W/").unwrap_or(p) == target_bare
    })
}

/// Upstream `app.ts` sets COOP/COEP/CSP on every response. The web client
/// runs its SQLite worker on `SharedArrayBuffer`, which browsers only allow
/// under cross-origin isolation (COOP + COEP).
async fn security_headers(req: Request<Body>, next: Next) -> Response {
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    headers.insert(HEADER_COOP, HeaderValue::from_static("same-origin"));
    headers.insert(HEADER_COEP, HeaderValue::from_static("require-corp"));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self' blob:; img-src 'self' blob: data:; \
             script-src 'self' 'unsafe-eval' blob:; \
             style-src 'self' 'unsafe-inline'; font-src 'self' data:; \
             connect-src http: https:",
        ),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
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
        // Read-only bank-sync provider status stubs (`configured: false`,
        // authenticated) so Settings -> Bank Sync loads cleanly.
        .route("/gocardless/status", post(handlers::gocardless_status))
        .route("/simplefin/status", post(handlers::simplefin_status))
        .route("/pluggyai/status", post(handlers::pluggyai_status))
        .route("/akahu/status", post(handlers::akahu_status))
        .route(
            "/enablebanking/status",
            post(handlers::enablebanking_status),
        )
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
        .route("/sync/upload-user-file", post(handlers::upload_user_file))
        .route("/sync/get-user-file-info", get(handlers::get_user_file_info))
        .route("/sync/update-user-filename", post(handlers::update_user_filename))
        .route("/sync/delete-user-file", post(handlers::delete_user_file))
        .route("/sync/reset-user-file", post(handlers::reset_user_file))
        .route("/sync/user-get-key", post(handlers::user_get_key))
        .route("/sync/user-create-key", post(handlers::user_create_key))
        .route("/sync/sync", post(handlers::sync))
        .fallback(fallback_handler)
        .method_not_allowed_fallback(method_not_allowed_handler)
        .layer(middleware::from_fn(security_headers))
        .with_state(state)
}

/// Router wrapped in `NormalizePath::trim_trailing_slash` OUTSIDE the router
/// so paths are normalised before route matching.
pub fn build_service(state: Arc<AppState>) -> NormalizePath<Router> {
    NormalizePath::trim_trailing_slash(build_router(state))
}

/// Connection-scoped wrapper that injects [`PeerAddr`] into each request's
/// extensions before delegating to the prebuilt `NormalizePath<Router>`.
#[derive(Clone)]
pub struct PeerInjectService {
    inner: NormalizePath<Router>,
    peer: SocketAddr,
}

impl tower::Service<Request<Body>> for PeerInjectService {
    type Response = <NormalizePath<Router> as tower::Service<Request<Body>>>::Response;
    type Error = <NormalizePath<Router> as tower::Service<Request<Body>>>::Error;
    type Future = <NormalizePath<Router> as tower::Service<Request<Body>>>::Future;

    fn poll_ready(
        &mut self,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        <NormalizePath<Router> as tower::Service<Request<Body>>>::poll_ready(&mut self.inner, cx)
    }

    fn call(&mut self, mut req: Request<Body>) -> Self::Future {
        req.extensions_mut().insert(PeerAddr(self.peer));
        self.inner.call(req)
    }
}

/// Make-service for `axum::serve`: builds `NormalizePath<Router>` **once**
/// at startup and hands each accepted TCP connection a cheap `Arc`-backed
/// clone wrapped with its peer address.
#[derive(Clone)]
pub struct NormalizedMakeService {
    service: NormalizePath<Router>,
}

impl NormalizedMakeService {
    pub fn new(state: Arc<AppState>) -> Self {
        Self {
            service: build_service(state),
        }
    }
}

impl tower::Service<axum::serve::IncomingStream<'_, tokio::net::TcpListener>>
    for NormalizedMakeService
{
    type Response = PeerInjectService;
    type Error = std::convert::Infallible;
    type Future = std::future::Ready<Result<PeerInjectService, std::convert::Infallible>>;

    fn poll_ready(
        &mut self,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), std::convert::Infallible>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn call(
        &mut self,
        stream: axum::serve::IncomingStream<'_, tokio::net::TcpListener>,
    ) -> std::future::Ready<Result<PeerInjectService, std::convert::Infallible>> {
        std::future::ready(Ok(PeerInjectService {
            inner: self.service.clone(),
            peer: *stream.remote_addr(),
        }))
    }
}

async fn method_not_allowed_handler() -> (StatusCode, Json<SimpleError>) {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        Json(SimpleError {
            status: "error",
            reason: "method-not-allowed",
        }),
    )
}

async fn load_cached_sw(state: &AppState) -> Option<CachedWebAsset> {
    let path = state.config.web_dir.join("sw.js");
    let meta = tokio::fs::metadata(&path).await.ok()?;
    if !meta.is_file() {
        return None;
    }
    let stamp = FileStamp::from_metadata(&meta);
    {
        let cache = state.web_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = &cache.sw_js {
            if hit.stamp == stamp {
                return Some(hit.clone());
            }
        }
    }
    let raw = tokio::fs::read_to_string(&path).await.ok()?;
    let transformed = rewrite_sw(&raw, &state.config.sw_bypass_prefixes);
    let body = Bytes::from(transformed.into_bytes());
    let etag = compute_etag(&body);
    let asset = CachedWebAsset { stamp, body, etag };
    let mut cache = state.web_cache.lock().unwrap_or_else(|e| e.into_inner());
    cache.sw_js = Some(asset.clone());
    Some(asset)
}

async fn load_cached_index(state: &AppState) -> Option<CachedWebAsset> {
    let path = state.config.web_dir.join("index.html");
    let meta = tokio::fs::metadata(&path).await.ok()?;
    if !meta.is_file() {
        return None;
    }
    let stamp = FileStamp::from_metadata(&meta);
    {
        let cache = state.web_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = &cache.index_html {
            if hit.stamp == stamp {
                return Some(hit.clone());
            }
        }
    }
    let raw = tokio::fs::read_to_string(&path).await.ok()?;
    let transformed = inject_notice_script(&raw);
    let body = Bytes::from(transformed.into_bytes());
    let etag = compute_etag(&body);
    let asset = CachedWebAsset { stamp, body, etag };
    let mut cache = state.web_cache.lock().unwrap_or_else(|e| e.into_inner());
    cache.index_html = Some(asset.clone());
    Some(asset)
}

fn asset_response(
    req_headers: &HeaderMap,
    content_type: &'static str,
    asset: CachedWebAsset,
) -> Response {
    if etag_matches(req_headers, &asset.etag) {
        return (
            StatusCode::NOT_MODIFIED,
            [
                (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
                (header::ETAG, asset.etag),
            ],
        )
            .into_response();
    }
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
            (header::ETAG, asset.etag),
        ],
        asset.body,
    )
        .into_response()
}

fn is_immutable_asset_path(path: &str) -> bool {
    if path.starts_with("/static/") {
        return true;
    }
    // Actual's Vite build places content-hashed worker chunks under /kcab/,
    // EXCEPT `/kcab/sqlite3.wasm` which has an unhashed fixed filename.
    path.starts_with("/kcab/") && !path.ends_with("/sqlite3.wasm")
}

async fn fallback_handler(State(state): State<Arc<AppState>>, req: Request<Body>) -> Response {
    let path = req.uri().path();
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
        let reason = match first_segment {
            "openid" => "openid-not-built-into-this-relay",
            "gocardless" | "simplefin" | "pluggyai" | "akahu" | "enablebanking" | "secret" => {
                "bank-sync-not-built-into-this-relay"
            }
            "api-keys" => "api-keys-not-built-into-this-relay",
            "admin" => "multi-user-not-built-into-this-relay",
            "cors-proxy" => "cors-proxy-not-built-into-this-relay",
            _ => "not-found",
        };
        return (
            StatusCode::NOT_FOUND,
            Json(SimpleError {
                status: "error",
                reason,
            }),
        )
            .into_response();
    }

    // Serve transformed /sw.js from metadata-revalidated memory cache.
    if path == "/sw.js" {
        if let Some(asset) = load_cached_sw(&state).await {
            return asset_response(req.headers(), "application/javascript; charset=utf-8", asset);
        }
        return (
            StatusCode::NOT_FOUND,
            Json(SimpleError {
                status: "error",
                reason: "not-found",
            }),
        )
            .into_response();
    }

    let safe_rel = {
        let trimmed = path.trim_start_matches('/');
        !trimmed.is_empty()
            && path != "/index.html"
            && std::path::Path::new(trimmed)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
    };

    if safe_rel {
        let is_immutable = is_immutable_asset_path(path);
        let req_headers = req.headers().clone();
        match state.serve_dir.clone().oneshot(req).await {
            Ok(res) if res.status() != StatusCode::NOT_FOUND => {
                let mut res = res.into_response();
                if res.status() == StatusCode::OK
                    && is_immutable
                    && !res.headers().contains_key(header::CACHE_CONTROL)
                {
                    res.headers_mut().insert(
                        header::CACHE_CONTROL,
                        HeaderValue::from_static("public, max-age=31536000, immutable"),
                    );
                }
                return res;
            }
            _ => {
                if let Some(asset) = load_cached_index(&state).await {
                    return asset_response(&req_headers, "text/html; charset=utf-8", asset);
                }
                return (
                    StatusCode::NOT_FOUND,
                    Json(SimpleError {
                        status: "error",
                        reason: "not-found",
                    }),
                )
                    .into_response();
            }
        }
    }

    if let Some(asset) = load_cached_index(&state).await {
        return asset_response(req.headers(), "text/html; charset=utf-8", asset);
    }
    (
        StatusCode::NOT_FOUND,
        Json(SimpleError {
            status: "error",
            reason: "not-found",
        }),
    )
        .into_response()
}

/// Insert `<script src="/relay-notice.js" defer></script>` before `</head>`.
/// Idempotent; no-op when `</head>` is absent.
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
/// `/importer`) to Workbox's `NavigationRoute` `denylist:[...]` so the
/// service worker never hijacks navigations—including URLs with query
/// strings (`?foo=bar`)—to those paths. Idempotent; no-op if absent.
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
        // Workbox tests denylist regexes against `url.pathname + url.search`.
        // Matching `\/`, `\?`, or `$` after the prefix matches `/p`, `/p/`,
        // `/p/sub?x=1`, and `/p?x=1` without matching `/p-other`.
        let entry = format!("/^{}(?:\\/|\\?|$)/,", js_regex_escape_path(p));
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
    const SUFFIX: &str = "-relay5";
    const ACTIVATION: &str = "\n// actual-relay: activate immediately so the \
        injected index.html and denylist are picked up without waiting for the \
        client's update prompt. Claim first, then navigate open windows once \
        (cache-guarded) on upgrade.\n\
        self.addEventListener('install',function(){self.skipWaiting();});\n\
        self.addEventListener('activate',function(e){e.waitUntil((async function(){\
        await self.clients.claim();\
        var ws=await self.clients.matchAll({type:'window',includeUncontrolled:true});\
        if(!ws.length)return;\
        try{var c=await caches.open('actual-relay-sw-relay5');\
        if(await c.match('/__relay_sw_relay5'))return;\
        await c.put('/__relay_sw_relay5',new Response('1'));\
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
    use super::{
        inject_notice_script, is_immutable_asset_path, rewrite_sw, rewrite_sw_denylist,
        rewrite_sw_index_revision,
    };

    #[test]
    fn injects_notice_script_before_head_close() {
        let html = "<html><head><title>Actual</title></head><body></body></html>";
        let out = inject_notice_script(html);
        assert!(out.contains("<script src=\"/relay-notice.js\" defer></script></head>"));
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
        assert!(out.contains("index.html\",revision:\"4f4d77de-relay5\""));
        assert!(out.contains("manifest.webmanifest\",revision:\"48f0\""));
        assert!(out.contains("favicon.ico\",revision:\"105b\""));
        assert!(out.contains("self.skipWaiting()"));
        assert!(out.contains("self.clients.claim()"));
        assert!(out.contains("includeUncontrolled:true"));
        // claim() must precede matchAll() so open windows are actually found.
        assert!(out.find("clients.claim()").unwrap() < out.find("clients.matchAll(").unwrap());
        assert!(out.contains("actual-relay-sw-relay5"));
        assert_eq!(rewrite_sw_index_revision(&out), out);
        let old = sw.replace("4f4d77de", "4f4d77de-relay1");
        let upgraded = rewrite_sw_index_revision(&old);
        assert!(upgraded.contains("4f4d77de-relay1-relay5"));
    }

    #[test]
    fn rewrites_sw_navigation_denylist_with_query_support() {
        let sw = "e.registerRoute(new e.NavigationRoute(e.createHandlerBoundToURL(\"/index.html\"),\
                  {denylist:[/^\\/account\\/.*$/]}))";
        let prefixes = vec!["/importer".to_string(), "/custom.app".to_string()];
        let out = rewrite_sw_denylist(sw, &prefixes);
        assert!(out.contains(
            "denylist:[/^\\/relay(?:\\/|\\?|$)/,/^\\/importer(?:\\/|\\?|$)/,/^\\/custom\\.app(?:\\/|\\?|$)/,/^\\/account\\/.*$/]"
        ));
        assert_eq!(rewrite_sw_denylist(&out, &prefixes), out);
        assert_eq!(rewrite_sw(sw, &prefixes), out);
    }

    #[test]
    fn immutable_asset_check_exempts_unhashed_sqlite_wasm() {
        assert!(is_immutable_asset_path("/static/js/index.ABC123.js"));
        assert!(is_immutable_asset_path("/kcab/kcab.worker.ABC123.js"));
        assert!(!is_immutable_asset_path("/kcab/sqlite3.wasm"));
        assert!(!is_immutable_asset_path("/sql-wasm.wasm"));
    }

    #[test]
    fn sw_rewrite_noops_when_pattern_absent() {
        let sw_null = "{url:\"index.html\",revision:null}";
        assert_eq!(rewrite_sw_index_revision(sw_null), sw_null);
        let sw_none = "self.addEventListener('fetch', () => {})";
        assert_eq!(rewrite_sw_index_revision(sw_none), sw_none);
        assert_eq!(
            rewrite_sw_denylist(sw_none, &["/importer".to_string()]),
            sw_none
        );
        let sw_broken = "{url:\"index.html\",revision:\"abc}";
        assert_eq!(rewrite_sw_index_revision(sw_broken), sw_broken);
    }
}
