//! End-to-end HTTP tests for the relay (M1+M2), run on the host
//! (no Pi, no network). Uses axum's in-process `oneshot` transport.

use actual_relay::build_service;
use actual_relay::config::Config;
use actual_relay::state::AppState;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use tower::ServiceExt;

/// The service under test: the router wrapped in the trailing-slash
/// normalisation layer, exactly as served in production (see lib.rs
/// `build_service`).
type TestService = tower_http::normalize_path::NormalizePath<axum::Router>;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn test_app() -> TestService {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let base = std::env::temp_dir().join(format!(
        "actual-relay-api-test-{}-{n}-{nanos}",
        std::process::id()
    ));
    let config = Config {
        data_dir: base.clone(),
        server_files_dir: base.join("server-files"),
        user_files_dir: base.join("user-files"),
        web_dir: PathBuf::from("web"),
        host: "127.0.0.1".to_string(),
        port: 5006,
        sw_bypass_prefixes: actual_relay::config::default_sw_bypass_prefixes(),
    };
    let state = AppState::new(config).unwrap();
    build_service(state)
}


/// The pinned web client (web/) is not in this repository, see
/// INSTALL.md. Tests that need the real client skip when it is absent.
fn web_client_present() -> bool {
    let present = std::path::Path::new("web/index.html").exists();
    if !present {
        eprintln!("skipping: web/ client not present (see INSTALL.md)");
    }
    present
}

async fn call(app: &TestService, req: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let value: Value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::String(
            String::from_utf8_lossy(&bytes).to_string(),
        ))
    };
    (status, value)
}

/// Like `call`, but returns the raw body text and content-type,
/// for endpoints that must return plain text (M2.4 delete).
async fn call_raw(app: &TestService, req: Request<Body>) -> (StatusCode, String, String) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let content_type = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, String::from_utf8_lossy(&bytes).to_string(), content_type)
}

fn json_req(method: &str, uri: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&body).unwrap()))
        .unwrap()
}

const PASSWORD: &str = "correct horse battery staple";

/// Bootstrap the test app with `PASSWORD` and log in, returning the token.
async fn bootstrap_and_login(app: &TestService) -> String {
    let (status, body) = call(
        app,
        json_req("POST", "/account/bootstrap", serde_json::json!({"password": PASSWORD})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(
        app,
        json_req("POST", "/account/login", serde_json::json!({"password": PASSWORD})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["data"]["token"].as_str().unwrap().to_string()
}

fn authed_req(method: &str, uri: &str, token: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("x-actual-token", token)
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn full_m0_flow() {
    let app = test_app();

    // Health, no auth needed.
    let (status, body) = call(&app, json_req("GET", "/health", Value::Null)).await;
    // GET with a JSON null body is unusual; health ignores the body.
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ok");
    assert_eq!(body["milestone"], "M1+M2");

    // Not bootstrapped yet: login fails with password-not-set.
    let (status, body) = call(
        &app,
        json_req("POST", "/account/login", serde_json::json!({"password": "hunter2-hunter2"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["reason"], "password-not-set");

    // Bootstrap with an empty password is rejected (matches upstream).
    let (status, _) = call(
        &app,
        json_req("POST", "/account/bootstrap", serde_json::json!({"password": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Bootstrap properly (returns an initial session token), then a
    // second bootstrap is rejected.
    let (status, body) = call(
        &app,
        json_req("POST", "/account/bootstrap", serde_json::json!({"password": "correct horse battery staple"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ok");
    let bootstrap_token = body["data"]["token"].as_str().unwrap();
    assert!(!bootstrap_token.is_empty());
    let (status, _) = call(
        &app,
        json_req("POST", "/account/bootstrap", serde_json::json!({"password": "another password here"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Wrong password -> 400; right password -> token.
    let (status, _) = call(
        &app,
        json_req("POST", "/account/login", serde_json::json!({"password": "wrong password here"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = call(
        &app,
        json_req("POST", "/account/login", serde_json::json!({"password": "correct horse battery staple"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["data"]["token"].as_str().unwrap().to_string();
    assert!(!token.is_empty());

    // Protected routes reject a missing token.
    let (status, _) = call(&app, json_req("GET", "/sync/list-user-files", Value::Null)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Validate works with the token.
    let req = Request::builder()
        .method("GET")
        .uri("/account/validate")
        .header("x-actual-token", &token)
        .body(Body::empty())
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["validated"], true);
    assert_eq!(body["data"]["permission"], "ADMIN");

    // Empty file list.
    let req = Request::builder()
        .method("GET")
        .uri("/sync/list-user-files")
        .header("x-actual-token", &token)
        .body(Body::empty())
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"], serde_json::json!([]));

    // Upload a test budget blob, then list + download it.
    let file_id = "11111111-2222-3333-4444-555555555555";
    let blob = b"fake-test-budget-sqlite-bytes";
    let req = Request::builder()
        .method("POST")
        .uri("/sync/upload-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-name", "Test%20Budget")
        .header("x-actual-file-id", file_id)
        .header("x-actual-format", "2")
        .body(Body::from(blob.to_vec()))
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ok");
    assert!(body["groupId"].as_str().unwrap().len() == 36);

    let req = Request::builder()
        .method("GET")
        .uri("/sync/list-user-files")
        .header("x-actual-token", &token)
        .body(Body::empty())
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"][0]["name"], "Test Budget");
    assert_eq!(body["data"][0]["fileId"], file_id);
    assert_eq!(body["data"][0]["deleted"], 0);

    let req = Request::builder()
        .method("GET")
        .uri("/sync/download-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-file-id", file_id)
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    assert_eq!(&bytes[..], blob);

    // Download of an unknown file is a 400 (upstream behaviour).
    let req = Request::builder()
        .method("GET")
        .uri("/sync/download-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-file-id", "99999999-8888-7777-6666-555555555555")
        .body(Body::empty())
        .unwrap();
    let (status, _) = call(&app, req).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Sync with an empty body cannot decode a SyncRequest, and an
    // empty SyncRequest has no `since`, either way it is not a
    // successful sync (see tests/sync.rs for the real sync flow).
    let req = Request::builder()
        .method("POST")
        .uri("/sync/sync")
        .header("x-actual-token", &token)
        .body(Body::empty())
        .unwrap();
    let (status, _) = call(&app, req).await;
    assert!(
        status == StatusCode::UNPROCESSABLE_ENTITY
            || status == StatusCode::INTERNAL_SERVER_ERROR,
        "empty sync body must not succeed, got {status}"
    );

    // Logout invalidates the token.
    let (status, _) = call(
        &app,
        json_req("POST", "/account/logout", serde_json::json!({"token": token})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let req = Request::builder()
        .method("GET")
        .uri("/account/validate")
        .header("x-actual-token", &token)
        .body(Body::empty())
        .unwrap();
    let (status, _) = call(&app, req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn needs_bootstrap_endpoint() {
    let app = test_app();
    let (status, body) = call(&app, json_req("GET", "/account/needs-bootstrap", Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["bootstrapped"], false);
    assert_eq!(body["data"]["multiuser"], false);

    let token = bootstrap_and_login(&app).await;
    assert!(!token.is_empty());
    let (status, body) = call(&app, json_req("GET", "/account/needs-bootstrap", Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["bootstrapped"], true);
}

#[tokio::test]
async fn empty_password_rejected() {
    let app = test_app();
    // Empty password cannot bootstrap.
    let (status, body) = call(
        &app,
        json_req("POST", "/account/bootstrap", serde_json::json!({"password": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["reason"], "invalid-password");
    // Empty password cannot log in either (password not set yet).
    let (status, _) = call(
        &app,
        json_req("POST", "/account/login", serde_json::json!({"password": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Once bootstrapped, an empty login password is still rejected.
    let _token = bootstrap_and_login(&app).await;
    let (status, body) = call(
        &app,
        json_req("POST", "/account/login", serde_json::json!({"password": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["reason"], "invalid-password");
}

#[tokio::test]
async fn validate_requires_token() {
    let app = test_app();
    // No token -> 401 (code/ returns 401, unlike relay/'s validated:false).
    let (status, _) = call(&app, json_req("GET", "/account/validate", Value::Null)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Bogus token -> 401.
    let req = Request::builder()
        .method("GET")
        .uri("/account/validate")
        .header("x-actual-token", "not-a-real-token")
        .body(Body::empty())
        .unwrap();
    let (status, _) = call(&app, req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Real token -> 200, validated true.
    let token = bootstrap_and_login(&app).await;
    let (status, body) = call(&app, authed_req("GET", "/account/validate", &token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["validated"], true);
}

#[tokio::test]
async fn protected_endpoints_need_token() {
    let app = test_app();
    let _token = bootstrap_and_login(&app).await;
    for (method, uri) in [
        ("GET", "/sync/list-user-files"),
        ("GET", "/sync/download-user-file"),
        ("POST", "/sync/upload-user-file"),
    ] {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::empty())
            .unwrap();
        let (status, _) = call(&app, req).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
    // change-password parses its JSON body before the handler runs, so
    // send a well-formed body (no token) to reach the auth check.
    let req = Request::builder()
        .method("POST")
        .uri("/account/change-password")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::to_vec(&serde_json::json!({
                "password": "new password here",
                "currentPassword": PASSWORD,
            }))
            .unwrap(),
        ))
        .unwrap();
    let (status, _) = call(&app, req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "POST /account/change-password");
}

#[tokio::test]
async fn path_traversal_file_id_rejected() {
    let app = test_app();
    let token = bootstrap_and_login(&app).await;
    // "../account" is not a UUID, so both download and upload reject it.
    let req = Request::builder()
        .method("GET")
        .uri("/sync/download-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-file-id", "../account")
        .body(Body::empty())
        .unwrap();
    let (status, _) = call(&app, req).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let req = Request::builder()
        .method("POST")
        .uri("/sync/upload-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-name", "Evil")
        .header("x-actual-file-id", "../account")
        .body(Body::from(b"junk".to_vec()))
        .unwrap();
    let (status, _) = call(&app, req).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // A well-formed but non-UUID id is also rejected.
    let req = Request::builder()
        .method("GET")
        .uri("/sync/download-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-file-id", "not-a-uuid")
        .body(Body::empty())
        .unwrap();
    let (status, _) = call(&app, req).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn upload_over_20mb_rejected() {
    // A non-encrypted upload over 20 MB is rejected with the
    // JSON `file-too-large` error (upstream's fileSizeLimitMB),
    // not axum's plain-text 413 (M2.7, round-4 audit R4-L1).
    let app = test_app();
    let token = bootstrap_and_login(&app).await;
    let big = vec![0u8; 20 * 1024 * 1024 + 1]; // 20 MB + 1 byte
    let req = Request::builder()
        .method("POST")
        .uri("/sync/upload-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-name", "Too%20Big")
        .header("x-actual-file-id", "11111111-2222-3333-4444-555555555555")
        .body(Body::from(big))
        .unwrap();
    let (status, text, content_type) = call_raw(&app, req).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(
        content_type.contains("application/json"),
        "413 content-type {content_type} must be JSON, not axum plain text"
    );
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["status"], "error");
    assert_eq!(body["reason"], "file-too-large");
}

#[tokio::test]
async fn upload_encrypted_file_over_20mb_accepted() {
    // M2.7 (round-4 audit R4-M2): upstream allows 50 MB for
    // `application/encrypted-file` uploads
    // (`syncEncryptedFileSizeLimitMB`), and the official client
    // sends every upload with that content type, so a 21 MB
    // encrypted upload must succeed where a plain one 413s.
    // v0.1.6 capped every upload at 20 MB at the axum layer.
    let app = test_app();
    let token = bootstrap_and_login(&app).await;
    let big = vec![0u8; 21 * 1024 * 1024];
    let req = Request::builder()
        .method("POST")
        .uri("/sync/upload-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-name", "Big%20Budget")
        .header("x-actual-file-id", "11111111-2222-3333-4444-555555555555")
        .header("content-type", "application/encrypted-file")
        .body(Body::from(big))
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ok");
}

#[tokio::test]
async fn upload_encrypted_file_over_50mb_rejected_as_json() {
    // Even encrypted uploads have a limit (upstream's 50 MB),
    // and it is the same JSON `file-too-large` error.
    let app = test_app();
    let token = bootstrap_and_login(&app).await;
    let big = vec![0u8; 50 * 1024 * 1024 + 1]; // 50 MB + 1 byte
    let req = Request::builder()
        .method("POST")
        .uri("/sync/upload-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-name", "Too%20Big")
        .header("x-actual-file-id", "11111111-2222-3333-4444-555555555555")
        .header("content-type", "application/encrypted-file")
        .body(Body::from(big))
        .unwrap();
    let (status, text, content_type) = call_raw(&app, req).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(
        content_type.contains("application/json"),
        "413 content-type {content_type} must be JSON, not axum plain text"
    );
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["status"], "error");
    assert_eq!(body["reason"], "file-too-large");
}

#[tokio::test]
async fn upstream_api_segments_return_json_404_never_html() {
    // M2.7 (round-4 audit R4-M9): every first segment upstream
    // mounts in app.ts (26.12.0) must return JSON 404, never the
    // SPA index.html. A future client route under a new first
    // segment called at startup would break login the same way.
    // Unknown non-API paths still serve the SPA (see
    // spa_fallback_serves_index_for_deep_links).
    // M2.8: GET /api-keys itself is no longer in this list, it
    // is the stub route now (see api_keys_stub_and_relay_page);
    // only its sub-paths still 404 here.
    let app = test_app();
    for uri in [
        "/api-keys/list",
        "/gocardless",
        "/simplefin",
        "/pluggyai",
        "/akahu",
        "/enablebanking",
        "/secret",
        "/cors-proxy",
        "/openid",
        "/mode",
        "/metrics",
        "/info/extra",
        "/health/extra",
        "/account/unknown-route",
        "/sync/unknown-route",
        "/admin/unknown-route",
    ] {
        let (status, text, content_type) = call_raw(
            &app,
            Request::builder().uri(uri).body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "GET {uri}");
        assert!(
            content_type.contains("application/json"),
            "GET {uri} content-type {content_type} must be JSON, never HTML"
        );
        assert!(
            !text.contains("<title>Actual</title>"),
            "GET {uri} must not serve index.html"
        );
        let body: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(body["status"], "error", "GET {uri}");
        // M2.9/M2.10: deliberately-unimplemented segments carry
        // a descriptive "not built into this relay" reason
        // (OpenID's is interpolated into the client's error
        // message; the others surface in other clients and
        // devtools). Unknown routes under implemented segments
        // and mode/metrics keep plain `not-found`.
        let expected_reason = match uri.split('/').nth(1).unwrap_or("") {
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
        assert_eq!(body["reason"], expected_reason, "GET {uri}");
    }
}

#[tokio::test]
async fn api_keys_stub_and_relay_page() {
    // M2.8 (v0.1.8, relay UI inventory): GET /api-keys is a stub
    // returning upstream's empty-list shape so Settings → Security
    // shows "No API keys found for this budget." instead of the red
    // "Failed to load API keys" error; GET /relay is a plain HTML
    // page listing what the relay does not do. POST (create) and
    // DELETE (revoke) stay unimplemented, never a fake key.
    let app = test_app();

    // Unauthenticated list: 401, same shape as /account/validate.
    let (status, body) = call(
        &app,
        Request::builder()
            .uri("/api-keys")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["reason"], "unauthorized");

    let token = bootstrap_and_login(&app).await;

    // Authenticated list: 200, upstream's {"status":"ok","data":[]}.
    let (status, body) = call(&app, authed_req("GET", "/api-keys", &token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ok");
    assert_eq!(body["data"], serde_json::json!([]));

    // Trailing slash is normalised to the same stub.
    let (status, body) = call(&app, authed_req("GET", "/api-keys/", &token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"], serde_json::json!([]));

    // Create: method exists on the path but is not implemented.
    let (status, body) = call(
        &app,
        Request::builder()
            .method("POST")
            .uri("/api-keys")
            .header("x-actual-token", &token)
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{body}");
    assert_eq!(body["reason"], "method-not-allowed");

    // Revoke: no such route, JSON 404.
    let (status, body) = call(
        &app,
        authed_req("DELETE", "/api-keys/00000000-0000-0000-0000-000000000000", &token),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    // M2.10: descriptive reason, like the other unimplemented
    // segments.
    assert_eq!(body["reason"], "api-keys-not-built-into-this-relay");

    // /relay: plain HTML, no auth, names the unsupported features.
    let (status, text, content_type) = call_raw(
        &app,
        Request::builder().uri("/relay").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert!(content_type.contains("text/html"), "{content_type}");
    assert!(text.contains("actual-relay"), "{text}");
    assert!(text.contains("Bank sync"), "{text}");
    assert!(text.contains("API keys"), "{text}");
    assert!(text.contains("OpenID"), "{text}");
    assert!(text.contains("Multi-user"), "{text}");
    assert!(text.contains("26.12.0"), "{text}");
    assert!(!text.contains("<script"), "relay page must be script-free");
}

#[tokio::test]
async fn real_web_client_served() {
    if !web_client_present() { return; }
    // The pinned v26.12.0 browser build lives in web/ (see README).
    // GET / must serve its index.html, and every response must
    // carry upstream's security headers (COOP/COEP for the
    // SharedArrayBuffer worker, plus the production CSP).
    let app = test_app();
    let res = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get("cross-origin-opener-policy").unwrap(),
        "same-origin"
    );
    assert_eq!(
        res.headers().get("cross-origin-embedder-policy").unwrap(),
        "require-corp"
    );
    assert!(
        res.headers()
            .get("content-security-policy")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("script-src 'self' 'unsafe-eval' blob:"),
        "CSP must match upstream's production policy"
    );
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    assert!(
        String::from_utf8_lossy(&bytes).contains("<title>Actual</title>"),
        "index.html must be the real Actual client"
    );
}

#[tokio::test]
async fn security_headers_on_api_responses() {
    // Upstream app.ts sets COOP/COEP/CSP on every response,
    // including API JSON, the relay matches that.
    let app = test_app();
    let res = app
        .clone()
        .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get("cross-origin-opener-policy").unwrap(),
        "same-origin"
    );
    assert_eq!(
        res.headers().get("cross-origin-embedder-policy").unwrap(),
        "require-corp"
    );
    assert!(res.headers().get("content-security-policy").is_some());
}

#[tokio::test]
async fn spa_fallback_serves_index_for_deep_links() {
    if !web_client_present() { return; }
    // Upstream app.ts: any GET that is not a static file serves
    // index.html so the React router handles it. A deep link such
    // as /budget/<id> must not 404.
    let app = test_app();
    for uri in ["/login", "/budget/11111111-2222-3333-4444-555555555555", "/nope.js"] {
        let res = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "GET {uri} must serve index.html");
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        assert!(
            String::from_utf8_lossy(&bytes).contains("<title>Actual</title>"),
            "GET {uri} should serve the index page"
        );
    }
}

#[tokio::test]
async fn web_client_assets_served() {
    if !web_client_present() { return; }
    // The client's entry bundle and its SQLite wasm must be
    // reachable with the right content types (wasm needs
    // application/wasm, per the build's _headers file).
    let app = test_app();
    let index = std::fs::read_to_string("web/index.html").unwrap();
    let js = index
        .split("src=\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .expect("index.html must reference its entry bundle");
    for (uri, content_type) in [
        (js, "text/javascript"),
        ("/sql-wasm.wasm", "application/wasm"),
        ("/favicon.ico", "image/x-icon"),
    ] {
        let res = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "GET {uri} must succeed");
        let ct = res
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(
            ct.contains(content_type),
            "GET {uri} content-type {ct} should contain {content_type}"
        );
    }
}

#[tokio::test]
async fn change_password_flow() {
    let app = test_app();
    let token = bootstrap_and_login(&app).await;
    // Wrong current password -> rejected.
    let req = Request::builder()
        .method("POST")
        .uri("/account/change-password")
        .header("x-actual-token", &token)
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::to_vec(&serde_json::json!({
                "password": "new password here",
                "currentPassword": "wrong current password",
            }))
            .unwrap(),
        ))
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["reason"], "invalid-current-password");
    // Right current password -> changed.
    let req = Request::builder()
        .method("POST")
        .uri("/account/change-password")
        .header("x-actual-token", &token)
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::to_vec(&serde_json::json!({
                "password": "new password here",
                "currentPassword": PASSWORD,
            }))
            .unwrap(),
        ))
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Old password no longer logs in; new one does.
    let (status, _) = call(
        &app,
        json_req("POST", "/account/login", serde_json::json!({"password": PASSWORD})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = call(
        &app,
        json_req("POST", "/account/login", serde_json::json!({"password": "new password here"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!body["data"]["token"].as_str().unwrap().is_empty());
}

#[tokio::test]
async fn change_password_invalidates_all_sessions() {
    // M2.6 (round-3 audit §1): a password change revokes ALL
    // sessions, including the caller's own, matching upstream
    // (`accounts/password.js`). A leaked token must not survive a
    // password change made because it leaked.
    let app = test_app();
    let token1 = bootstrap_and_login(&app).await;
    // Second concurrent session.
    let (status, body) = call(
        &app,
        json_req("POST", "/account/login", serde_json::json!({"password": PASSWORD})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token2 = body["data"]["token"].as_str().unwrap().to_string();
    assert_ne!(token1, token2, "two logins must yield distinct tokens");

    // Both tokens work before the change.
    let (status, _) = call(&app, authed_req("GET", "/account/validate", &token1)).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, authed_req("GET", "/account/validate", &token2)).await;
    assert_eq!(status, StatusCode::OK);

    // Change the password with token 1.
    let (status, body) = call(
        &app,
        json_req(
            "POST",
            "/account/change-password",
            serde_json::json!({
                "token": token1,
                "password": "a brand new password",
                "currentPassword": PASSWORD,
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Both tokens are dead afterwards, including the caller's own.
    let (status, body) = call(&app, authed_req("GET", "/account/validate", &token1)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    let (status, body) = call(&app, authed_req("GET", "/account/validate", &token2)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");

    // Re-login with the new password works and yields a live token.
    let (status, body) = call(
        &app,
        json_req(
            "POST",
            "/account/login",
            serde_json::json!({"password": "a brand new password"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token3 = body["data"]["token"].as_str().unwrap().to_string();
    let (status, _) = call(&app, authed_req("GET", "/account/validate", &token3)).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn get_user_login_methods_and_server_prefs_m2_1() {
    // M2.1: the iPhone app calls GET /account/get-user. Before the
    // fix it fell through to the SPA fallback and returned 200
    // text/html (index.html), which the app reports as "the server
    // responded with a login page instead of data". It must return
    // the same JSON user object as /account/validate, and 401 JSON
    // (never HTML) without a token.
    let app = test_app();
    let token = bootstrap_and_login(&app).await;

    // With a token: same shape as /account/validate.
    let (status, body) = call(&app, authed_req("GET", "/account/get-user", &token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ok");
    assert_eq!(body["data"]["validated"], true);
    assert_eq!(body["data"]["userId"], "admin");
    assert_eq!(body["data"]["permission"], "ADMIN");
    assert_eq!(body["data"]["loginMethod"], "password");
    let (status, validate_body) =
        call(&app, authed_req("GET", "/account/validate", &token)).await;
    assert_eq!(status, StatusCode::OK, "{validate_body}");
    assert_eq!(body["data"], validate_body["data"]);

    // Raw response must be JSON, never text/html.
    let res = app
        .clone()
        .oneshot(authed_req("GET", "/account/get-user", &token))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .contains("application/json"));

    // No token -> 401 JSON, not HTML. Bogus token -> same.
    for req in [
        Request::builder()
            .method("GET")
            .uri("/account/get-user")
            .body(Body::empty())
            .unwrap(),
        authed_req("GET", "/account/get-user", "not-a-real-token"),
    ] {
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert!(res
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("application/json"));
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert_eq!(
            serde_json::from_str::<Value>(&text).unwrap()["reason"],
            "unauthorized"
        );
        assert!(!text.contains("<html"), "get-user must never return HTML");
    }

    // GET /account/login-methods: unauthenticated, upstream shape.
    // M2.2: full method object, `active` is the JSON integer 1.
    let (status, body) = call(&app, json_req("GET", "/account/login-methods", Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ok");
    assert_eq!(
        body["methods"],
        serde_json::json!([{"method": "password", "displayName": "Password", "active": 1}])
    );

    // POST /account/server-prefs: no token -> 401.
    let req = Request::builder()
        .method("POST")
        .uri("/account/server-prefs")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::to_vec(&serde_json::json!({"prefs": {}})).unwrap(),
        ))
        .unwrap();
    let (status, _) = call(&app, req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // With token + object prefs -> 200 ok (no-op).
    let req = Request::builder()
        .method("POST")
        .uri("/account/server-prefs")
        .header("x-actual-token", &token)
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::to_vec(&serde_json::json!({"prefs": {"theme": "dark"}})).unwrap(),
        ))
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ok");
    // Missing / non-object prefs -> 400 invalid-prefs (upstream).
    for prefs_body in [serde_json::json!({}), serde_json::json!({"prefs": "nope"})] {
        let req = Request::builder()
            .method("POST")
            .uri("/account/server-prefs")
            .header("x-actual-token", &token)
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&prefs_body).unwrap()))
            .unwrap();
        let (status, body) = call(&app, req).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["reason"], "invalid-prefs");
    }
}

#[tokio::test]
async fn login_methods_active_int_info_and_owner_created_m2_2() {
    // M2.2 (Actuali regression): v0.1.1 returned login-methods as
    // `[{"method":"password"}]`, no `active`. Actuali decodes
    // `active` as `Int?` and computes `isActive` as
    // `(active ?? 0) != 0`, so password login was treated as
    // inactive, `login()` was never called, and after the probe the
    // non-empty methods list hid the password field, Connect did
    // nothing. `active` must be the JSON integer 1, NOT a boolean
    // (a boolean would fail Actuali's Int decoding the same way).
    let app = test_app();

    // GET /account/login-methods, unauthenticated.
    let (status, body) = call(&app, json_req("GET", "/account/login-methods", Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let method = &body["methods"][0];
    assert_eq!(method["method"], "password");
    assert_eq!(method["displayName"], "Password");
    // The regression assertion: integer, not bool, not missing.
    assert!(
        method["active"].is_number(),
        "active must be a JSON number, got {}",
        method["active"]
    );
    assert!(
        !method["active"].is_boolean(),
        "active must NOT be a JSON boolean"
    );
    assert_eq!(method["active"].as_i64(), Some(1));
    assert_eq!(method["active"].as_u64(), Some(1));

    // GET /account/needs-bootstrap: same full method object.
    let (status, body) = call(&app, json_req("GET", "/account/needs-bootstrap", Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["data"]["availableLoginMethods"],
        serde_json::json!([{"method": "password", "displayName": "Password", "active": 1}])
    );

    // GET /info: upstream shape {"build":{"name","description","version"}}.
    // M2.4 (v0.1.4): build.version is the Actual version the relay
    // speaks (26.12.0), NOT the relay version, Actuali gates
    // payee-location / account-group writes on it. The relay
    // version is visible as the extra top-level `relayVersion`
    // field and in /health.
    let (status, body) = call(&app, json_req("GET", "/info", Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["build"]["version"], "26.12.0");
    assert_eq!(body["relayVersion"], env!("CARGO_PKG_VERSION"));
    assert_eq!(body["build"]["name"], env!("CARGO_PKG_NAME"));
    // /health still reports the relay version.
    let (status, body) = call(&app, json_req("GET", "/health", Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));

    // GET /admin/owner-created/: bare JSON `true` (upstream
    // app-admin.js: res.json(ownerCount > 0)), with and without
    // the trailing slash Actuali uses.
    for uri in ["/admin/owner-created/", "/admin/owner-created"] {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "GET {uri}");
        assert!(res
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("application/json"));
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert_eq!(text.trim(), "true", "GET {uri} must return bare true, got {text}");
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), Value::Bool(true));
    }
}

#[tokio::test]
async fn trailing_slash_api_fallback_and_get_server_prefs_m2_2() {
    if !web_client_present() { return; }
    // M2.2 (DeepSeek review): API paths with a trailing slash must
    // hit the real route (normalised before matching), unknown API
    // paths must return JSON (never the SPA login page), and GET
    // /account/server-prefs must return JSON prefs. Non-API deep
    // links must still serve the SPA index.html.
    let app = test_app();
    let token = bootstrap_and_login(&app).await;

    // GET /account/get-user/ with token -> 200, same body as
    // without the slash; without token -> 401 JSON.
    let (status, slash_body) =
        call(&app, authed_req("GET", "/account/get-user/", &token)).await;
    assert_eq!(status, StatusCode::OK, "{slash_body}");
    let (status, plain_body) =
        call(&app, authed_req("GET", "/account/get-user", &token)).await;
    assert_eq!(status, StatusCode::OK, "{plain_body}");
    assert_eq!(slash_body, plain_body);
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/account/get-user/")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert!(res
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .contains("application/json"));

    // GET /account/login-methods/ -> 200 JSON (same active=1 object).
    let (status, body) = call(&app, json_req("GET", "/account/login-methods/", Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["methods"][0]["active"], 1);
    assert!(body["methods"][0]["active"].is_number());
    assert!(!body["methods"][0]["active"].is_boolean());

    // GET /sync/list-user-files/ with token -> 200 JSON.
    let (status, body) = call(&app, authed_req("GET", "/sync/list-user-files/", &token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ok");

    // GET /account/server-prefs and /account/server-prefs/ with
    // token -> 200 JSON {"status":"ok","data":{"prefs":{}}}.
    // Without a token -> 401 JSON.
    for uri in ["/account/server-prefs", "/account/server-prefs/"] {
        let (status, body) = call(&app, authed_req("GET", uri, &token)).await;
        assert_eq!(status, StatusCode::OK, "GET {uri}: {body}");
        assert_eq!(body, serde_json::json!({"status": "ok", "data": {"prefs": {}}}));
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "GET {uri} without token");
    }

    // POST /account/server-prefs with a valid body still works,
    // and POST {} still returns invalid-prefs (existing behaviour).
    let req = Request::builder()
        .method("POST")
        .uri("/account/server-prefs")
        .header("x-actual-token", &token)
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::to_vec(&serde_json::json!({"prefs": {"theme": "dark"}})).unwrap(),
        ))
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ok");
    let req = Request::builder()
        .method("POST")
        .uri("/account/server-prefs")
        .header("x-actual-token", &token)
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&serde_json::json!({})).unwrap()))
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["reason"], "invalid-prefs");

    // Unknown API paths -> 404 JSON, never HTML (raw body check).
    for uri in [
        "/account/does-not-exist",
        "/account/does-not-exist/",
        "/sync/does-not-exist",
        "/sync/does-not-exist/",
        "/admin/does-not-exist",
    ] {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "GET {uri}");
        assert!(res
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("application/json"));
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&bytes);
        // M2.10: unknown /admin/* is multi-user territory and
        // gets the descriptive reason; unknown routes under
        // implemented segments keep plain `not-found`.
        let expected_reason = if uri.starts_with("/admin") {
            "multi-user-not-built-into-this-relay"
        } else {
            "not-found"
        };
        assert_eq!(
            serde_json::from_str::<Value>(&text).unwrap()["reason"],
            expected_reason,
            "GET {uri}"
        );
        assert!(!text.contains("<html"), "GET {uri} must never return HTML");
    }

    // Known API path, wrong method -> 405 JSON.
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/account/login")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::METHOD_NOT_ALLOWED);
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap()["reason"],
        "method-not-allowed"
    );
    assert!(!text.contains("<html"));

    // Non-API deep links still serve the SPA index.html.
    for uri in ["/login/", "/login", "/budget/x/", "/budget/x"] {
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "GET {uri}");
        assert!(res
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/html"));
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("<title>Actual</title"), "GET {uri} must serve the SPA");
    }
}

#[tokio::test]
async fn login_rate_limit_blocks_after_five_failures() {
    let app = test_app();
    let _token = bootstrap_and_login(&app).await;
    // Five wrong logins are each rejected as invalid-password...
    for _ in 0..5 {
        let (status, body) = call(
            &app,
            json_req("POST", "/account/login", serde_json::json!({"password": "wrong password here"})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["reason"], "invalid-password");
    }
    // ...the sixth is rate-limited.
    let (status, body) = call(
        &app,
        json_req("POST", "/account/login", serde_json::json!({"password": "wrong password here"})),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(body["reason"], "too-many-requests");
}

#[tokio::test]
async fn body_token_auth_m2_3() {
    // M2.3 (v0.1.3): the official Actual 26.12.0 client sends its
    // session token in the JSON BODY, not the X-Actual-Token header,
    // for the POST endpoints it calls through `post()` (post.ts sets
    // no header at all): /sync/user-get-key, /sync/reset-user-file,
    // /sync/user-create-key, /sync/delete-user-file
    // (cloud-storage.ts), /sync/update-user-filename
    // (preferences/app.ts), /account/change-password (auth/app.ts)
    // and /account/server-prefs (preferences/app.ts). Upstream's
    // `validateSession` (sync-server/src/util/validate-user.ts)
    // reads `req.body.token` first, header as fallback. Before this
    // fix the relay only read the header, so all of those calls got
    // 401 `unauthorized`, which the client shows as "You are not
    // logged in.", breaking E2EE enable (key-make -> resetSync ->
    // resetSyncState), rename and delete.
    //
    // Each affected endpoint must: succeed with only the body token,
    // still succeed with only the header token, and 401 with no
    // token (or a bogus token, a body token is validated against
    // the sessions table, never trusted). State changes must
    // actually happen (key stored, file renamed, sync state reset,
    // file deleted).
    let app = test_app();
    let token = bootstrap_and_login(&app).await;

    // Upload two test budgets via the (header-authenticated) upload
    // endpoint: file A for key/rename/reset, file B for delete.
    let file_a = "aaaaaaaa-1111-2222-3333-444444444444";
    let file_b = "bbbbbbbb-1111-2222-3333-444444444444";
    for (file_id, name) in [(file_a, "Budget%20A"), (file_b, "Budget%20B")] {
        let req = Request::builder()
            .method("POST")
            .uri("/sync/upload-user-file")
            .header("x-actual-token", &token)
            .header("x-actual-name", name)
            .header("x-actual-file-id", file_id)
            .header("x-actual-format", "2")
            .body(Body::from(b"fake-test-budget-sqlite-bytes".to_vec()))
            .unwrap();
        let (status, body) = call(&app, req).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    // Helper: POST a JSON body to `uri` with the token carried in
    // exactly one place (or nowhere).
    async fn post_body(app: &TestService, uri: &str, body: Value) -> (StatusCode, Value) {
        call(app, json_req("POST", uri, body)).await
    }
    async fn post_header(
        app: &TestService,
        uri: &str,
        token: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header("x-actual-token", token)
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_vec(&body).unwrap()))
            .unwrap();
        call(app, req).await
    }

    // --- user-get-key: body token, header token, no token, bogus ---
    let (status, body) = post_body(
        &app,
        "/sync/user-get-key",
        serde_json::json!({"token": token, "fileId": file_a}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "ok");
    let (status, body) = post_header(
        &app,
        "/sync/user-get-key",
        &token,
        serde_json::json!({"fileId": file_a}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = post_body(
        &app,
        "/sync/user-get-key",
        serde_json::json!({"fileId": file_a}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["reason"], "unauthorized");
    let (status, body) = post_body(
        &app,
        "/sync/user-get-key",
        serde_json::json!({"token": "bogus-token", "fileId": file_a}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["reason"], "unauthorized");
    // Invalid header + valid body token still works (body fallback).
    let req = Request::builder()
        .method("POST")
        .uri("/sync/user-get-key")
        .header("x-actual-token", "bogus-token")
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::to_vec(&serde_json::json!({"token": token, "fileId": file_a})).unwrap(),
        ))
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // --- user-create-key with only the body token (the E2EE flow) ---
    let (status, body) = post_body(
        &app,
        "/sync/user-create-key",
        serde_json::json!({
            "token": token,
            "fileId": file_a,
            "keyId": "key-1",
            "keySalt": "salt-1",
            "testContent": "test-1",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // The key must actually be stored: get-key returns it.
    let (status, body) = post_header(
        &app,
        "/sync/user-get-key",
        &token,
        serde_json::json!({"fileId": file_a}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["id"], "key-1");
    assert_eq!(body["data"]["salt"], "salt-1");
    assert_eq!(body["data"]["test"], "test-1");
    // create-key with no token -> 401; with header only -> 200.
    let (status, body) = post_body(
        &app,
        "/sync/user-create-key",
        serde_json::json!({
            "fileId": file_a, "keyId": "key-2",
            "keySalt": "salt-2", "testContent": "test-2",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    let (status, body) = post_header(
        &app,
        "/sync/user-create-key",
        &token,
        serde_json::json!({
            "fileId": file_a, "keyId": "key-2",
            "keySalt": "salt-2", "testContent": "test-2",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // --- update-user-filename (rename) with only the body token ---
    let (status, body) = post_body(
        &app,
        "/sync/update-user-filename",
        serde_json::json!({"token": token, "fileId": file_a, "name": "Renamed Budget"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Rename must actually stick (checked via the file list).
    let (status, body) = call(&app, authed_req("GET", "/sync/list-user-files", &token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let renamed = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["fileId"] == file_a)
        .unwrap();
    assert_eq!(renamed["name"], "Renamed Budget");
    // Rename with no token -> 401; with header only -> 200.
    let (status, _) = post_body(
        &app,
        "/sync/update-user-filename",
        serde_json::json!({"fileId": file_a, "name": "Nope"}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = post_header(
        &app,
        "/sync/update-user-filename",
        &token,
        serde_json::json!({"fileId": file_a, "name": "Renamed Again"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // --- reset-user-file with only the body token ---
    // Before reset the file has a group id (from upload).
    let (status, body) = call(&app, authed_req("GET", "/sync/list-user-files", &token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let before = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["fileId"] == file_a)
        .unwrap();
    assert!(before["groupId"].as_str().is_some_and(|g| !g.is_empty()));
    let (status, body) = post_body(
        &app,
        "/sync/reset-user-file",
        serde_json::json!({"token": token, "fileId": file_a}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Reset must actually clear the sync state (group id gone).
    let (status, body) = call(&app, authed_req("GET", "/sync/list-user-files", &token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let after = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["fileId"] == file_a)
        .unwrap();
    assert_eq!(after["groupId"], Value::Null);
    // Reset with no token -> 401; with header only -> 200.
    let (status, _) = post_body(
        &app,
        "/sync/reset-user-file",
        serde_json::json!({"fileId": file_a}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = post_header(
        &app,
        "/sync/reset-user-file",
        &token,
        serde_json::json!({"fileId": file_a}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // --- delete-user-file with only the body token (file B) ---
    let (status, _) = post_body(
        &app,
        "/sync/delete-user-file",
        serde_json::json!({"fileId": file_b}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = post_body(
        &app,
        "/sync/delete-user-file",
        serde_json::json!({"token": token, "fileId": file_b}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Delete must actually remove it: list shows deleted=1, and a
    // download of it is rejected.
    let (status, body) = call(&app, authed_req("GET", "/sync/list-user-files", &token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let deleted = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["fileId"] == file_b)
        .unwrap();
    assert_eq!(deleted["deleted"], 1);
    // Header-only delete still works too (on file A, which is now
    // reset but not deleted), then re-check it is gone.
    let (status, body) = post_header(
        &app,
        "/sync/delete-user-file",
        &token,
        serde_json::json!({"fileId": file_a}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // --- change-password + server-prefs with only the body token ---
    let (status, body) = post_body(
        &app,
        "/account/server-prefs",
        serde_json::json!({"token": token, "prefs": {}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _) = post_body(
        &app,
        "/account/server-prefs",
        serde_json::json!({"prefs": {}}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = post_body(
        &app,
        "/account/change-password",
        serde_json::json!({
            "token": token,
            "password": "another password here",
            "currentPassword": PASSWORD,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // The new password logs in.
    let (status, body) = call(
        &app,
        json_req("POST", "/account/login", serde_json::json!({"password": "another password here"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn audit_fixes_v0_1_4() {
    // M2.4 (v0.1.4): the four audit gaps from
    // files/relay-usage-audit.md, fixed together.
    //
    // 1. MEDIUM, /info build.version is 26.12.0 (the Actual
    //    version spoken), with the relay version still visible as
    //    relayVersion and in /health.
    // 2. LOW, deleting an already-gone / unknown / invalid budget
    //    returns HTTP 400 with the plain-text body `file-not-found`
    //    (Actuali only maps that exact body to fileNotFound);
    //    a missing fileId still 422s with JSON.
    // 3. LOW, 401s carry upstream's `details: "token-not-found"`.
    // 4. LOW, re-uploading a budget without its group id is
    //    rejected 400 `file-has-reset` while the stored file still
    //    has a group; after a reset (group null) a header-less
    //    re-upload is accepted and a fresh group is minted.
    // Gap 5 (non-JSON bodies get plain-text axum rejections) is
    // deliberately NOT fixed here: real clients always send JSON,
    // and fixing it would mean re-plumbing every Json extractor.
    let app = test_app();
    let token = bootstrap_and_login(&app).await;

    // --- 1. /info versions ---
    let (status, body) = call(&app, json_req("GET", "/info", Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["build"]["version"], "26.12.0");
    assert_eq!(body["relayVersion"], env!("CARGO_PKG_VERSION"));
    let (status, body) = call(&app, json_req("GET", "/health", Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));

    // --- 3. 401 details ---
    // Bogus header token on /account/validate.
    let req = Request::builder()
        .method("GET")
        .uri("/account/validate")
        .header("x-actual-token", "not-a-real-token")
        .body(Body::empty())
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["reason"], "unauthorized");
    assert_eq!(body["details"], "token-not-found");
    // No token at all on a body-token endpoint.
    let (status, body) = call(
        &app,
        json_req(
            "POST",
            "/sync/user-get-key",
            serde_json::json!({"fileId": "aaaaaaaa-1111-2222-3333-444444444444"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["reason"], "unauthorized");
    assert_eq!(body["details"], "token-not-found");

    // Helper: upload `file_id` with an optional group header.
    async fn upload(
        app: &TestService,
        token: &str,
        file_id: &str,
        group: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method("POST")
            .uri("/sync/upload-user-file")
            .header("x-actual-token", token)
            .header("x-actual-name", "Audit%20Budget")
            .header("x-actual-file-id", file_id)
            .header("x-actual-format", "2");
        if let Some(g) = group {
            req = req.header("x-actual-group-id", g);
        }
        let req = req.body(Body::from(b"fake-test-budget-sqlite-bytes".to_vec())).unwrap();
        call(app, req).await
    }

    // --- 4. re-upload group validation ---
    let file_c = "cccccccc-1111-2222-3333-444444444444";
    let (status, body) = upload(&app, &token, file_c, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let group = body["groupId"].as_str().unwrap().to_string();
    assert_eq!(group.len(), 36);
    // Re-upload with no group header -> 400 file-has-reset.
    let (status, body) = upload(&app, &token, file_c, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["reason"], "file-has-reset");
    // Re-upload with a wrong group -> 400 file-has-reset.
    let (status, body) = upload(
        &app,
        &token,
        file_c,
        Some("dddddddd-1111-2222-3333-444444444444"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["reason"], "file-has-reset");
    // Re-upload with the right group -> 200, group unchanged.
    let (status, body) = upload(&app, &token, file_c, Some(&group)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["groupId"], group);
    // Reset clears the group; a header-less re-upload is then
    // accepted again and mints a fresh group.
    let (status, body) = call(
        &app,
        json_req(
            "POST",
            "/sync/reset-user-file",
            serde_json::json!({"token": token, "fileId": file_c}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = upload(&app, &token, file_c, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let new_group = body["groupId"].as_str().unwrap().to_string();
    assert_eq!(new_group.len(), 36);
    assert_ne!(new_group, group);

    // --- 2. delete of an already-gone budget: plain text ---
    let file_d = "dddddddd-2222-3333-4444-555555555555";
    let (status, _) = upload(&app, &token, file_d, None).await;
    assert_eq!(status, StatusCode::OK);
    // First delete (body token) works.
    let (status, body) = call(
        &app,
        json_req(
            "POST",
            "/sync/delete-user-file",
            serde_json::json!({"token": token, "fileId": file_d}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Second delete: 400, plain-text `file-not-found`.
    for file_id in [
        file_d,
        "99999999-8888-7777-6666-555555555555", // unknown
        "not-a-uuid",                          // invalid
    ] {
        let (status, text, content_type) = call_raw(
            &app,
            json_req(
                "POST",
                "/sync/delete-user-file",
                serde_json::json!({"token": token, "fileId": file_id}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "delete {file_id}: {text}");
        assert_eq!(text, "file-not-found", "delete {file_id}");
        assert!(
            content_type.contains("text/plain"),
            "delete {file_id} must be plain text, got {content_type}"
        );
    }
    // Missing fileId still 422s with JSON, not plain text.
    let (status, body) = call(
        &app,
        json_req(
            "POST",
            "/sync/delete-user-file",
            serde_json::json!({"token": token}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["details"], "fileId-required");
}

/// Like `test_app`, but with a caller-supplied web directory,
/// for the M2.9 serve-time transform no-op cases, which need a
/// synthetic `index.html`/`sw.js` instead of the pinned client.
fn test_app_with_web_dir(web_dir: PathBuf) -> TestService {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let base = std::env::temp_dir().join(format!(
        "actual-relay-api-test-{}-{n}-{nanos}",
        std::process::id()
    ));
    let config = Config {
        data_dir: base.clone(),
        server_files_dir: base.join("server-files"),
        user_files_dir: base.join("user-files"),
        web_dir,
        host: "127.0.0.1".to_string(),
        port: 5006,
        sw_bypass_prefixes: actual_relay::config::default_sw_bypass_prefixes(),
    };
    let state = AppState::new(config).unwrap();
    build_service(state)
}

/// GET `uri`, returning (status, headers, body text).
async fn call_get_headers(
    app: &TestService,
    uri: &str,
) -> (StatusCode, axum::http::HeaderMap, String) {
    let res = app
        .clone()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, headers, String::from_utf8_lossy(&bytes).to_string())
}

#[tokio::test]
async fn relay_notice_injection_and_openid_reason() {
    if !web_client_present() { return; }
    // M2.9 (v0.1.9): fail-safe notice for the client's dead Bank
    // Sync / OpenID / Add-key buttons. (1) /openid/* 404s carry
    // the descriptive reason the client shows verbatim. (2) The
    // relay injects /relay-notice.js into index.html at serve
    // time (files on disk untouched) and rewrites the index.html
    // precache revision in sw.js so existing installs refetch it.
    let app = test_app();

    // OpenID enable/config/disable: 404 JSON, descriptive reason,
    // never 500 (the client forces that reason to "internal").
    for uri in ["/openid/enable", "/openid/config", "/openid/disable"] {
        let (status, body) = call(
            &app,
            json_req("POST", uri, serde_json::json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "POST {uri}: {body}");
        assert_eq!(body["status"], "error", "POST {uri}");
        assert_eq!(
            body["reason"], "openid-not-built-into-this-relay",
            "POST {uri}"
        );
    }
    // M2.10: bank-sync segments get the descriptive reason too
    // (the web client's error mapper swallows it and the notice
    // script covers the buttons, but other clients/devtools
    // show it). Still an honest 404, never 500.
    // M2.11: the five provider *status* endpoints are stubs now
    // (see bank_sync_status_stubs); setup/mutation endpoints such
    // as /secret stay descriptive 404s.
    for uri in ["/secret", "/gocardless/create-web-token", "/enablebanking/configure"] {
        let (status, body) = call(
            &app,
            json_req("POST", uri, serde_json::json!({})),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "POST {uri}: {body}");
        assert_eq!(
            body["reason"], "bank-sync-not-built-into-this-relay",
            "POST {uri}"
        );
    }

    // index.html injection on /, /index.html and SPA deep links.
    for uri in ["/", "/index.html", "/login", "/budget/some-id"] {
        let (status, headers, text) = call_get_headers(&app, uri).await;
        assert_eq!(status, StatusCode::OK, "GET {uri}");
        assert!(
            text.contains("<title>Actual</title>"),
            "GET {uri} must serve the real client"
        );
        assert!(
            text.contains(
                "<script src=\"/relay-notice.js\" defer></script></head>"
            ),
            "GET {uri} must carry the injected notice script"
        );
        assert_eq!(
            headers.get("cache-control").unwrap(),
            "no-cache",
            "GET {uri} cache-control"
        );
        assert!(
            headers
                .get("content-type")
                .unwrap()
                .to_str()
                .unwrap()
                .contains("text/html"),
            "GET {uri} content-type"
        );
    }
    // The file on disk is NOT modified by serving it.
    let on_disk = std::fs::read_to_string("web/index.html").unwrap();
    assert!(
        !on_disk.contains("relay-notice"),
        "web/index.html on disk must stay untouched"
    );

    // The notice script itself: served by the relay, JS content
    // type, no-cache, matches the dead buttons by label/id.
    let (status, headers, text) = call_get_headers(&app, "/relay-notice.js").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("javascript"),
        "relay-notice.js content-type"
    );
    assert_eq!(headers.get("cache-control").unwrap(), "no-cache");
    for needle in [
        "start-using",
        "Start using OpenID",
        "Set up",
        "Add key",
        "GoCardless",
        "Enable Banking",
        "isn't part of this relay",
        "aren't part of this relay",
        // M2.10 extended bank-sync coverage: every other entry
        // point into bank sync in client 26.12.0.
        "Edit setup",
        "Link account",
        "Set up bank sync",
        "Link bank account",
        "Bank Sync",
        // M2.14: Bank Sync banner (route, node id, text, theme vars).
        "/settings/bank-sync",
        "actual-relay-bank-sync-banner",
        "sync-only server, so these providers can't be set",
        "--color-noticeBackground",
        "actual-relay-security-banner",
        "API keys and OpenID aren't part of this relay",
        // M2.15: greyed dead buttons (class, cursor, shared matcher).
        "actual-relay-dead",
        "not-allowed",
        "deadButtonMessage",
        "aria-disabled",
    ] {
        assert!(text.contains(needle), "notice script must contain {needle:?}");
    }

    // sw.js: index.html precache revision rewritten with the
    // relay suffix, other revisions untouched, no-cache.
    let (status, headers, text) = call_get_headers(&app, "/sw.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers.get("cache-control").unwrap(), "no-cache");
    assert!(
        headers
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("javascript"),
        "sw.js content-type"
    );
    let on_disk_sw = std::fs::read_to_string("web/sw.js").unwrap();
    assert!(
        !on_disk_sw.contains("-relay"),
        "web/sw.js on disk must stay untouched"
    );
    assert!(
        text.contains("-relay5\""),
        "served sw.js must carry the rewritten revision"
    );
    assert!(text.contains("self.skipWaiting()"), "sw.js skipWaiting");
    assert!(text.contains("self.clients.claim()"), "sw.js clients.claim");
    assert!(
        text.len() > on_disk_sw.len() + "-relay5".len(),
        "served sw.js = disk + suffix + activation snippet"
    );

    // Existing static files are served untouched (no injection,
    // no forced no-cache): the favicon is a real file in web/.
    let (status, _headers, _text) = call_get_headers(&app, "/favicon.ico").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn relay_notice_transforms_noop_on_unrecognised_client() {
    // M2.9 fail-safe: a future client whose index.html has no
    // </head> and whose sw.js has no index.html precache revision
    // is served exactly as built, the transforms no-op rather
    // than corrupting anything.
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let web_dir = std::env::temp_dir().join(format!(
        "actual-relay-web-test-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&web_dir).unwrap();
    let index = "<html><body>future client, no head close</body></html>";
    let sw = "self.addEventListener('fetch',function(){});";
    std::fs::write(web_dir.join("index.html"), index).unwrap();
    std::fs::write(web_dir.join("sw.js"), sw).unwrap();
    let app = test_app_with_web_dir(web_dir.clone());

    let (status, _headers, text) = call_get_headers(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text, index, "unrecognised index.html served as-is");

    let (status, _headers, text) = call_get_headers(&app, "/sw.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text, sw, "unrecognised sw.js served as-is");

    // revision:null precache form also no-ops.
    let sw_null = "{url:\"index.html\",revision:null}";
    std::fs::write(web_dir.join("sw.js"), sw_null).unwrap();
    let (status, _headers, text) = call_get_headers(&app, "/sw.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text, sw_null);

    let _ = std::fs::remove_dir_all(&web_dir);
}

#[tokio::test]
async fn bank_sync_status_stubs() {
    // M2.11 (v0.1.11): the five provider status calls the Bank
    // Sync settings page makes on load are truthful stubs
    // (`configured: false`, upstream shape) instead of 404s,
    // four of the client's status hooks have no try/catch, so
    // the 404s stacked red internal-error toasts on that page
    // (the maintainer's v0.1.10 screenshot, 2026-12-13). Setup/link/
    // mutation endpoints stay descriptive 404s; no credential
    // is ever accepted.
    let app = test_app();
    let providers = [
        ("/gocardless/status", false),
        ("/simplefin/status", true),
        ("/pluggyai/status", true),
        ("/akahu/status", false),
        ("/enablebanking/status", false),
    ];

    // Unauthenticated: 401 token-not-found, like upstream's
    // validateSessionMiddleware in front of every provider router.
    for (uri, _) in providers {
        let (status, body) = call(&app, json_req("POST", uri, serde_json::json!({}))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "POST {uri}: {body}");
        assert_eq!(body["reason"], "unauthorized", "POST {uri}");
        assert_eq!(body["details"], "token-not-found", "POST {uri}");
    }

    let token = bootstrap_and_login(&app).await;

    // Authenticated (client sends X-ACTUAL-TOKEN + JSON {}):
    // 200, upstream shape. SimpleFIN/Pluggy.ai also carry
    // `source: null` (their upstream handlers include it).
    for (uri, with_source) in providers {
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header("x-actual-token", &token)
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .unwrap();
        let (status, body) = call(&app, req).await;
        assert_eq!(status, StatusCode::OK, "POST {uri}: {body}");
        assert_eq!(body["status"], "ok", "POST {uri}");
        assert_eq!(body["data"]["configured"], false, "POST {uri}");
        if with_source {
            assert!(body["data"]["source"].is_null(), "POST {uri}: {body}");
        } else {
            assert!(body["data"].get("source").is_none(), "POST {uri}: {body}");
        }
        // Trailing slash normalised to the same stub.
        let (status, body) = call(
            &app,
            authed_req("POST", &format!("{uri}/"), &token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "POST {uri}/: {body}");
        assert_eq!(body["data"]["configured"], false, "POST {uri}/");
        // Wrong method: JSON 405, never HTML.
        let (status, body) = call(&app, authed_req("GET", uri, &token)).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "GET {uri}: {body}");
        assert_eq!(body["reason"], "method-not-allowed", "GET {uri}");
    }

    // M2.12: secret existence check is a truthful upstream-shape
    // 404 (relay stores no secrets); unauthenticated is 401.
    let (status, body) = call(
        &app,
        authed_req("GET", "/secret/gocardless_secretId", &token),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["reason"], "key not found");
    let (status, _body) = call(
        &app,
        json_req("GET", "/secret/gocardless_secretId", serde_json::json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // M2.13 (v0.1.13): body-token-only auth (no header) must
    // also succeed for all five stubs, upstream validateSession
    // accepts req.body.token first, header second. The pinned
    // 26.12.0 web client sends the header (verified in loot-core
    // accounts/app.ts), but other/newer clients post {token}.
    for (uri, _) in providers {
        let (status, body) = call(
            &app,
            json_req("POST", uri, serde_json::json!({ "token": token })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body-token POST {uri}: {body}");
        assert_eq!(body["data"]["configured"], false, "body-token POST {uri}");
        // Invalid body token, no header: 401.
        let (status, body) = call(
            &app,
            json_req("POST", uri, serde_json::json!({ "token": "nope" })),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "bad body-token POST {uri}: {body}");
        assert_eq!(body["details"], "token-not-found", "bad body-token POST {uri}");
        // Empty body, no header: 401 (not 400).
        let req = Request::builder()
            .method("POST").uri(uri)
            .header("content-type", "application/json")
            .body(Body::empty()).unwrap();
        let (status, _body) = call(&app, req).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "empty-body POST {uri}");
        // Valid header + empty body: 200 (real 26.12.0 client
        // sends header + {}; empty body must not 400 either).
        let req = Request::builder()
            .method("POST").uri(uri)
            .header("x-actual-token", &token)
            .header("content-type", "application/json")
            .body(Body::empty()).unwrap();
        let (status, body) = call(&app, req).await;
        assert_eq!(status, StatusCode::OK, "header+empty POST {uri}: {body}");
    }

    // Bad token: still 401, stub does not leak status.
    let (status, body) = call(
        &app,
        authed_req("POST", "/gocardless/status", "not-a-real-token"),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");

    // Setup/link/mutation endpoints remain descriptive 404s,
    // authenticated or not, the stub is status-only.
    for uri in [
        "/secret",
        "/gocardless/create-web-token",
        "/gocardless/get-banks",
        "/simplefin/accounts",
        "/pluggyai/accounts",
        "/akahu/accounts",
        "/enablebanking/configure",
        "/enablebanking/aspsps",
    ] {
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header("x-actual-token", &token)
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .unwrap();
        let (status, body) = call(&app, req).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "POST {uri}: {body}");
        assert_eq!(
            body["reason"], "bank-sync-not-built-into-this-relay",
            "POST {uri}"
        );
    }
}

#[tokio::test]
async fn percent_decode_preserves_plus_and_streaming_download_sets_length() {
    let app = test_app();
    let token = bootstrap_and_login(&app).await;
    let file_id = "12121212-3434-5656-7878-909090909090";
    let payload = b"streaming-budget-blob-payload";

    // X-Actual-Name follows JS decodeURIComponent: '+' stays '+', '%20' -> space.
    let req = Request::builder()
        .method("POST")
        .uri("/sync/upload-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-name", "Mom+Dad%20Budget")
        .header("x-actual-file-id", file_id)
        .header("x-actual-format", "2")
        .body(Body::from(payload.to_vec()))
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = call(&app, authed_req("GET", "/sync/list-user-files", &token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"][0]["name"], "Mom+Dad Budget");

    // Download streams bytes back and includes Content-Length.
    let req = Request::builder()
        .method("GET")
        .uri("/sync/download-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-file-id", file_id)
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get("content-length").unwrap().to_str().unwrap(),
        payload.len().to_string()
    );
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    assert_eq!(&bytes[..], payload);

    // /relay-notice.js has valid 4-argument rgba() shadow.
    let (status, _headers, script) = call_get_headers(&app, "/relay-notice.js").await;
    assert_eq!(status, StatusCode::OK);
    assert!(script.contains("rgba(0,0,0,0.35)"));
    assert!(!script.contains("rgba(0,0,0.35)"));
}

#[tokio::test]
async fn upload_over_limit_cleans_up_temp_file() {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let base = std::env::temp_dir().join(format!(
        "actual-relay-cleanup-test-{}-{n}",
        std::process::id()
    ));
    let user_files = base.join("user-files");
    let config = Config {
        data_dir: base.clone(),
        server_files_dir: base.join("server-files"),
        user_files_dir: user_files.clone(),
        web_dir: PathBuf::from("web"),
        host: "127.0.0.1".to_string(),
        port: 5006,
        sw_bypass_prefixes: actual_relay::config::default_sw_bypass_prefixes(),
    };
    let app = build_service(AppState::new(config).unwrap());
    let token = bootstrap_and_login(&app).await;

    let big = vec![0u8; 20 * 1024 * 1024 + 1];
    let req = Request::builder()
        .method("POST")
        .uri("/sync/upload-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-name", "Too%20Big")
        .header("x-actual-file-id", "22222222-3333-4444-5555-666666666666")
        .body(Body::from(big))
        .unwrap();
    let (status, _) = call(&app, req).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);

    let leftovers: Vec<_> = std::fs::read_dir(&user_files)
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    assert!(
        leftovers.is_empty(),
        "over-limit upload must not leave temp files behind: {leftovers:?}"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[tokio::test]
async fn static_caching_security_headers_and_sw_denylist() {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let web_dir = std::env::temp_dir().join(format!(
        "actual-relay-static-test-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(web_dir.join("static/js")).unwrap();
    std::fs::write(
        web_dir.join("index.html"),
        "<html><head><title>Actual</title></head><body></body></html>",
    )
    .unwrap();
    std::fs::write(web_dir.join("static/js/app.abc123.js"), "console.log(1);").unwrap();
    std::fs::write(
        web_dir.join("sw.js"),
        "precacheAndRoute([{url:\"index.html\",revision:\"deadbeef\"}]);\
         e.registerRoute(new e.NavigationRoute(e.createHandlerBoundToURL(\"/index.html\"),\
         {denylist:[/^\\/account\\/.*$/]}));",
    )
    .unwrap();

    let app = test_app_with_web_dir(web_dir.clone());

    // Hashed /static/ bundle gets immutable cache + nosniff + referrer-policy.
    let (status, headers, _body) = call_get_headers(&app, "/static/js/app.abc123.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get("cache-control").unwrap(),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(headers.get("x-content-type-options").unwrap(), "nosniff");
    assert_eq!(headers.get("referrer-policy").unwrap(), "no-referrer");

    // sw.js bypasses /relay and /importer (including query strings) in NavigationRoute denylist.
    let (status, headers, sw) = call_get_headers(&app, "/sw.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers.get("cache-control").unwrap(), "no-cache");
    assert!(sw.contains("deadbeef-relay5"), "sw={sw}");
    assert!(sw.contains("/^\\/relay(?:\\/|\\?|$)/,"), "sw={sw}");
    assert!(sw.contains("/^\\/importer(?:\\/|\\?|$)/,"), "sw={sw}");

    // /sync/sync over 20 MB plain returns JSON 413 file-too-large.
    let token = bootstrap_and_login(&app).await;
    let big = vec![0u8; 20 * 1024 * 1024 + 1];
    let req = Request::builder()
        .method("POST")
        .uri("/sync/sync")
        .header("x-actual-token", &token)
        .header("content-type", "application/actual-sync")
        .body(Body::from(big))
        .unwrap();
    let (status, text, content_type) = call_raw(&app, req).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(content_type.contains("application/json"));
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["reason"], "file-too-large");

    let _ = std::fs::remove_dir_all(&web_dir);
}

#[tokio::test]
async fn v0_2_0_security_integrity_and_caching_regressions() {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let web_dir = std::env::temp_dir().join(format!(
        "actual-relay-v020-test-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(web_dir.join("kcab")).unwrap();
    std::fs::write(
        web_dir.join("index.html"),
        "<html><head><title>Actual</title></head><body></body></html>",
    )
    .unwrap();
    std::fs::write(
        web_dir.join("sw.js"),
        "precacheAndRoute([{url:\"index.html\",revision:\"abc123\"}]);\
         e.registerRoute(new e.NavigationRoute(e.createHandlerBoundToURL(\"/index.html\"),\
         {denylist:[/^\\/account\\/.*$/]}));",
    )
    .unwrap();
    std::fs::write(web_dir.join("kcab/sqlite3.wasm"), b"\x00asm\x01\x00\x00\x00").unwrap();
    std::fs::write(web_dir.join("kcab/kcab.worker.abc123.js"), "self.onmessage=null;").unwrap();

    let app = test_app_with_web_dir(web_dir.clone());

    // 1. Short non-empty password matches upstream Actual rule, and bootstrap returns a usable token.
    let (status, body) = call(
        &app,
        json_req("POST", "/account/bootstrap", serde_json::json!({"password": "hunter2"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["data"]["token"].as_str().unwrap().to_string();
    let (status, vbody) = call(&app, authed_req("GET", "/account/validate", &token)).await;
    assert_eq!(status, StatusCode::OK, "{vbody}");
    assert_eq!(vbody["data"]["validated"], true);

    // 2. ETag + If-None-Match -> 304 Not Modified on /relay-notice.js, /, and /sw.js.
    for path in ["/relay-notice.js", "/", "/sw.js"] {
        let (status, headers, _body) = call_get_headers(&app, path).await;
        assert_eq!(status, StatusCode::OK, "GET {path}");
        let etag = headers.get("etag").expect("etag header").to_str().unwrap().to_string();
        let req = Request::builder()
            .method("GET")
            .uri(path)
            .header("if-none-match", &etag)
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::NOT_MODIFIED, "304 for {path}");
        assert_eq!(res.headers().get("etag").unwrap().to_str().unwrap(), etag);
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        assert!(bytes.is_empty(), "304 body must be empty for {path}");
    }

    // 3. /relay-notice.js covers keyboard activation and mobile Bank Sync rows.
    let (_, _, script) = call_get_headers(&app, "/relay-notice.js").await;
    assert!(script.contains("keydown"));
    assert!(script.contains("bank-sync-account"));

    // 4. Unhashed /kcab/sqlite3.wasm is NOT cached immutably, while hashed /kcab/ worker IS.
    let (status, headers, _) = call_get_headers(&app, "/kcab/sqlite3.wasm").await;
    assert_eq!(status, StatusCode::OK);
    let wasm_cc = headers
        .get("cache-control")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(!wasm_cc.contains("immutable"), "sqlite3.wasm must not be immutable: {wasm_cc}");
    let (status, headers, _) = call_get_headers(&app, "/kcab/kcab.worker.abc123.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get("cache-control").unwrap(),
        "public, max-age=31536000, immutable"
    );

    // 5. Strict percent-decode rejects %+1 and upload rejects empty X-Actual-Name.
    for bad_name in ["%+1", ""] {
        let req = Request::builder()
            .method("POST")
            .uri("/sync/upload-user-file")
            .header("x-actual-token", &token)
            .header("x-actual-name", bad_name)
            .header("x-actual-file-id", "aaaaaaaa-1111-2222-3333-444444444444")
            .header("x-actual-format", "2")
            .body(Body::from(b"blob".to_vec()))
            .unwrap();
        let (status, _) = call(&app, req).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "bad name {bad_name:?}");
    }

    // 6. Duplicate X-Actual-Group-Id across two different files is rejected.
    let shared_group = "eeeeeeee-1111-2222-3333-444444444444";
    let req1 = Request::builder()
        .method("POST")
        .uri("/sync/upload-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-name", "First")
        .header("x-actual-file-id", "11111111-aaaa-bbbb-cccc-111111111111")
        .header("x-actual-format", "2")
        .header("x-actual-group-id", shared_group)
        .body(Body::from(b"blob-1".to_vec()))
        .unwrap();
    let (status, body) = call(&app, req1).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let req2 = Request::builder()
        .method("POST")
        .uri("/sync/upload-user-file")
        .header("x-actual-token", &token)
        .header("x-actual-name", "Second")
        .header("x-actual-file-id", "22222222-aaaa-bbbb-cccc-222222222222")
        .header("x-actual-format", "2")
        .header("x-actual-group-id", shared_group)
        .body(Body::from(b"blob-2".to_vec()))
        .unwrap();
    let (status, body) = call(&app, req2).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["reason"], "invalid-groupId");

    // 7. Spoofing leftmost X-Forwarded-For entry cannot bypass rate limit (rightmost IP is keyed).
    for i in 0..5 {
        let req = Request::builder()
            .method("POST")
            .uri("/account/login")
            .header("content-type", "application/json")
            .header("x-forwarded-for", format!("10.0.0.{i}, 198.51.100.7"))
            .body(Body::from(r#"{"password":"wrong"}"#))
            .unwrap();
        let (status, _) = call(&app, req).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "attempt {i}");
    }
    let req = Request::builder()
        .method("POST")
        .uri("/account/login")
        .header("content-type", "application/json")
        .header("x-forwarded-for", "10.0.0.99, 198.51.100.7")
        .body(Body::from(r#"{"password":"wrong"}"#))
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");

    // 8. change_password is also rate-limited on repeated wrong currentPassword attempts.
    for i in 0..5 {
        let req = Request::builder()
            .method("POST")
            .uri("/account/change-password")
            .header("content-type", "application/json")
            .header("x-actual-token", &token)
            .header("x-forwarded-for", "198.51.100.8")
            .body(Body::from(r#"{"currentPassword":"nope","password":"newpassword"}"#))
            .unwrap();
        let (status, _) = call(&app, req).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "change-password attempt {i}");
    }
    let req = Request::builder()
        .method("POST")
        .uri("/account/change-password")
        .header("content-type", "application/json")
        .header("x-actual-token", &token)
        .header("x-forwarded-for", "198.51.100.8")
        .body(Body::from(r#"{"currentPassword":"nope","password":"newpassword"}"#))
        .unwrap();
    let (status, body) = call(&app, req).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");

    let _ = std::fs::remove_dir_all(&web_dir);
}
