//! HTTP handlers (M0 + M1 + M2).
//!
//! Wire shapes were verified 2026-12-08 against upstream master
//! (`packages/sync-server/src/app-account.js` and
//! `packages/sync-server/src/app-sync.ts`, plus
//! `packages/sync-server/src/sync-simple.ts` and
//! `packages/sync-server/src/app-sync/validation.ts` for M1/M2):
//!
//! * `POST /account/login`, body `{"password": "..."}` (an optional
//!   `loginMethod` other than `"password"` is rejected: this relay is
//!   password-only, no OpenID). Success:
//!   `{"status":"ok","data":{"token":"<uuid>"}}`. Failure: HTTP 400
//!   `{"status":"error","reason":"invalid-password"}` (or
//!   `"password-not-set"` before bootstrap, `"too-many-requests"`).
//! * `GET /account/validate`, header `X-Actual-Token`. Success:
//!   `{"status":"ok","data":{"validated":true,"userName":"","permission":"ADMIN","userId":"admin","displayName":null,"loginMethod":"password","passwordNeedsUpgrade":false,"prefs":{}}}`.
//!   No/invalid token: HTTP 401 `{"status":"error","reason":"unauthorized"}`.
//! * `GET /account/get-user`, M2.1: NOT an upstream sync-server route
//!   (upstream `app-account.js` has no `/get-user` route; the user
//!   object comes from its internal `getUserInfo` used by `/validate`).
//!   The iPhone app (Actual Native) calls it, and before M2.1 it fell
//!   through to the SPA fallback and returned `index.html` (200
//!   text/html), which the app reports as "the server responded with
//!   a login page instead of data". It returns exactly the same user
//!   object as `/account/validate`, and requires a valid
//!   `X-Actual-Token` (401 JSON without one).
//! * `GET /account/login-methods`, upstream `app-account.js` L141-147,
//!   unauthenticated:
//!   `{"status":"ok","methods":[{"method":"password","displayName":"Password","active":1}]}`.
//!   M2.2: `active` is the JSON integer 1, NOT a boolean. Actuali
//!   (azimul-kabir/actuali) decodes it as `Int?` and computes
//!   `isActive` as `(active ?? 0) != 0`; with `active` missing (v0.1.1)
//!   it was false, so Actuali never attempted login. Upstream's
//!   `listLoginMethods` returns DB rows where `active` is an integer,
//!   and loot-core's password fallback is
//!   `{method:'password', active:true, displayName:'Password'}`,
//!   the integer form is what Actuali's Swift decoder accepts.
//! * `GET /info`, upstream `app.ts` L156-229 (verified 2026-12-09):
//!   `{"build":{"name":<pkg>,"description":<pkg>,"version":<pkg>}}`,
//!   read from the sync-server's package.json. M2.4 (v0.1.4): the
//!   relay reports the Actual version it speaks (`26.12.0`, the
//!   pinned web client) as `build.version`, NOT its own relay
//!   version, Actuali parses `build.version` with
//!   `ServerVersion.isAtLeast` and gates payee-location (≥26.4.0)
//!   and account-group (≥26.9.0) writes on it, so reporting
//!   `0.1.3` made it silently suppress those writes. The relay
//!   version stays visible in `/health` (`CARGO_PKG_VERSION`).
//!   Actuali's `fetchServerVersion` reads `build.version` and
//!   treats failure as nil (non-blocking).
//! * `GET /admin/owner-created/`, upstream `app-admin.js` L60-67
//!   (verified 2026-12-09): `res.json(ownerCount > 0)`, a bare JSON
//!   boolean, no `status`/`data` wrapper, no auth check. The relay
//!   is single-user and its admin is the owner, so it returns bare
//!   `true`. Actuali only calls it when OpenID is offered (which
//!   this relay never does) and defaults to true on failure, so
//!   this is a completeness/app-compat fix. Registered with and
//!   without the trailing slash.
//! * `GET /account/server-prefs` (M2.2, app-compat, upstream has
//!   only POST), authenticated: `{"status":"ok","data":{"prefs":{}}}`.
//! * `GET /api-keys` (M2.8, v0.1.8), stub, authenticated with
//!   `X-Actual-Token` like upstream (`loot-core/src/server/auth/
//!   api-keys.ts`, 26.12.0): the relay stores no API keys, so it
//!   returns upstream's empty-list shape
//!   `{"status":"ok","data":[]}` and the Settings → Security page
//!   shows its own "No API keys found for this budget." empty state
//!   instead of the red "Failed to load API keys" error. POST /
//!   DELETE stay unimplemented (405 / 404 JSON), never return a
//!   fake key the relay would not honour.
//! * `GET /relay` (M2.8, v0.1.8), plain static HTML, no script,
//!   unauthenticated like `/info`: what this relay is and what it
//!   does NOT do (no bank sync, no API keys, no OpenID, no
//!   multi-user), so there is one honest place to point at. Nothing
//!   in the React client links to it, it is reached by URL,
//!   README and install output.
//! * `GET /relay-notice.js` (M2.9, v0.1.9; coverage extended
//!   M2.10, v0.1.10), small click-interception script the relay
//!   injects into `index.html` at serve time (see `lib.rs`):
//!   clicks on the dead bank-sync buttons ("Set up", "Edit setup",
//!   "Link account", "Set up bank sync", "Link bank account",
//!   account-header "Bank Sync"), OpenID and API-keys "Add key"
//!   show a short notice instead of opening dead setup wizards.
//!   Fail-safe: if a future
//!   client renames those labels, nothing matches and the buttons
//!   behave exactly as before. The built client files on disk are
//!   never modified.
//! * `POST /account/server-prefs`, upstream `app-account.js` L355-396,
//!   authenticated + admin-only: body `{"prefs": {...}}` (missing or
//!   non-object prefs → HTTP 400 `invalid-prefs`), success
//!   `{"status":"ok","data":{}}`. The relay stores no server prefs,
//!   so this is a no-op that accepts and discards them.
//! * `POST /account/bootstrap`, body `{"password": "..."}`. Only
//!   works before a password exists; afterwards HTTP 400
//!   `{"status":"error","reason":"already-bootstrapped"}`.
//! * `GET /account/needs-bootstrap`,
//!   `{"status":"ok","data":{"bootstrapped":bool,"loginMethod":"password","availableLoginMethods":[{"method":"password","displayName":"Password","active":1}],"multiuser":false}}`.
//!   M2.2: the method object is the same full object as
//!   `/account/login-methods` (see above), Actuali reads it the
//!   same way.
//! * `POST /account/logout`, body `{"token": "..."}` → `{"status":"ok","data":{}}`.
//! * `POST /account/change-password`, authenticated, body
//!   `{"password": "<new>", "currentPassword": "<current>"}`. The
//!   current password is always required (this is the fix for the
//!   CVE-2026-33318 pattern: never let a session alone overwrite the
//!   password hash).
//! * `GET /sync/list-user-files`,
//!   `{"status":"ok","data":[{"deleted":0,"fileId":"…","groupId":"…","name":"…","encryptKeyId":null,"owner":"admin","usersWithAccess":[{"userId":"admin","owner":true}]}]}`.
//! * `GET /sync/download-user-file`, header `X-Actual-File-Id`,
//!   raw blob bytes, `Content-Disposition: attachment;filename=<id>`.
//!   Missing/invalid id or unknown file: HTTP 400, matching upstream
//!   (`'Single file ID is required'` / `'invalid fileId'` /
//!   `'User or file not found'`).
//! * `POST /sync/upload-user-file`, headers `X-Actual-Name`
//!   (URL-encoded budget name, required), `X-Actual-File-Id`
//!   (required, UUID), optional `X-Actual-Group-Id`,
//!   `X-Actual-Encrypt-Meta` (JSON, `{"keyId": "…"}`),
//!   `X-Actual-Format`. Body: raw blob bytes, 20 MB limit
//!   generally, 50 MB for `application/encrypted-file` uploads
//!   (upstream's `syncEncryptedFileSizeLimitMB`; the official
//!   client sends every upload with that content type). Over the
//!   limit → HTTP 413 JSON `file-too-large`.
//!   Success: `{"status":"ok","groupId":"<uuid>"}`. New files get a
//!   fresh group id; re-uploads keep theirs. The blob is written to a
//!   temp file and atomically renamed (upstream's `atomicWriteFile`).
//!   Re-uploads are validated like upstream
//!   (`validateUploadedFile`): a different group id → 400
//!   `'file-has-reset'`, a different key id → 400
//!   `'file-has-new-key'`. M2.4: a re-upload with NO group id at all
//!   is also rejected 400 `'file-has-reset'` when the stored file
//!   still has a group (upstream compares `null` against the stored
//!   group id); only after a reset, when the stored group is null,
//!   is a header-less re-upload accepted and a fresh group minted.
//! * `POST /sync/sync`, raw protobuf `SyncRequest` (Content-Type
//!   `application/actual-sync`, 20 MB limit for that type, 50 MB
//!   for encrypted payloads), raw protobuf `SyncResponse` back,
//!   `Content-Type: application/actual-sync`,
//!   `X-ACTUAL-SYNC-METHOD: simple`. `since` is required (else
//!   HTTP 422 `since-required`); a bad protobuf body is HTTP 500
//!   `internal-error`; a rejected message batch is HTTP 400 with
//!   the plain reason (`invalid-timestamp` / `clock-drift`);
//!   file/group/key validation failures are HTTP 400 with the
//!   plain upstream reason (`file-old-version`,
//!   `file-needs-upload`, `file-key-mismatch`, `file-has-reset`,
//!   `file-has-new-key`). See `sync_store.rs` for the storage.
//! * `GET /sync/get-user-file-info`, header `X-Actual-File-Id` →
//!   `{"status":"ok","data":{"deleted":0,"fileId":"…","groupId":"…","name":"…","encryptMeta":null|{…},"usersWithAccess":[…]}}`.
//! * `POST /sync/update-user-filename`, body
//!   `{"fileId": "…", "name": "…"}` → `{"status":"ok"}`.
//! * `POST /sync/delete-user-file`, body `{"fileId": "…"}`;
//!   missing fileId → HTTP 422 `fileId-required`; owner only;
//!   marks the file deleted (upstream soft-deletes) → `{"status":"ok"}`.
//!   M2.4: an unknown/invalid/already-deleted fileId returns HTTP
//!   400 with the plain-text body `file-not-found` (not JSON),
//!   Actuali maps to `fileNotFound` only on that exact plain-text
//!   body (ActualServerClient.swift), upstream sends exactly that
//!   (app-sync.ts via `verifyFileExists`).
//! * `POST /sync/reset-user-file`, body `{"fileId": "…"}`;
//!   owner only; clears the group id and deletes the group sync
//!   DB → `{"status":"ok"}`.
//! * `POST /sync/user-get-key`, body `{"fileId": "…"}` →
//!   `{"status":"ok","data":{"id":<keyId>,"salt":<salt>,"test":<test>}}`.
//! * `POST /sync/user-create-key`, body
//!   `{"fileId": "…", "keyId": "…", "keySalt": "…", "testContent": "…"}`;
//!   owner only; stores key id + salt + test ciphertext (the
//!   server never sees the key itself) → `{"status":"ok"}`.
//!
//! All `/sync/*` routes (and `/account/validate`,
//! `/account/change-password`) require a valid `X-Actual-Token`.
//! There is deliberately NO bank-sync route anywhere in this file.

use crate::account_db::BudgetFile;
use crate::auth;
use crate::config::{Config, MAX_UPLOAD_BYTES, MAX_UPLOAD_ENCRYPTED_BYTES};
use crate::proto::sync::{SyncRequest, SyncResponse};
use crate::state::AppState;
use crate::sync_store::{self, SyncError};
use crate::{etag_matches, PeerAddr};
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, Request, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::Json;
use http_body_util::BodyExt;
use prost::Message as ProstMessage;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncWriteExt, BufWriter};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

/// RAII cleanup guard for staging upload temp files: if the request is
/// aborted/dropped mid-stream or returns early on error, the temp file is
/// deleted automatically so aborted uploads never leak SD space.
struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn content_length_exceeds(headers: &HeaderMap, limit: usize) -> bool {
    headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .is_some_and(|n| n > limit as u64)
}

const ADMIN_USER_ID: &str = "admin";

/// The Actual web-client version pinned in `web/`, the version
/// the relay speaks. M2.4: reported by `GET /info` (see `info()`).
/// Keep in sync with the pinned client in `web/` and README.
const ACTUAL_CLIENT_VERSION: &str = "26.12.0";

type App = Arc<AppState>;

#[derive(Serialize)]
pub struct ErrorBody {
    pub status: &'static str,
    pub reason: &'static str,
    /// M2.4: upstream `validate-user.ts` sends
    /// `details: "token-not-found"` on 401s; the official client's
    /// `post()` maps `unauthorized` + that details value to
    /// `token-expired`, and cloud-storage then deletes the stored
    /// token so the client re-logs-in instead of keeping a dead
    /// token. Omitted (not serialized) for every other error, so
    /// all other error bodies are byte-identical to before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<&'static str>,
}

fn err(status: StatusCode, reason: &'static str) -> (StatusCode, Json<ErrorBody>) {
    (
        status,
        Json(ErrorBody {
            status: "error",
            reason,
            details: None,
        }),
    )
}

fn err_with_details(
    status: StatusCode,
    reason: &'static str,
    details: &'static str,
) -> (StatusCode, Json<ErrorBody>) {
    (
        status,
        Json(ErrorBody {
            status: "error",
            reason,
            details: Some(details),
        }),
    )
}

/// Validate one session token against the sessions table.
/// Returns the user id. A token is never trusted unvalidated.
/// M2.4: a missing/unknown token 401s with upstream's
/// `details: "token-not-found"` so clients treat it as expired.
fn validate_token(state: &App, token: &str) -> Result<String, (StatusCode, Json<ErrorBody>)> {
    if token.is_empty() {
        return Err(err_with_details(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "token-not-found",
        ));
    }
    let db = state.db();
    match db.validate_token(token) {
        Ok(Some(user_id)) => Ok(user_id),
        Ok(None) => Err(err_with_details(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "token-not-found",
        )),
        Err(e) => {
            tracing::error!("validate_token failed: {e}");
            Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))
        }
    }
}

/// Validate a session token from `X-Actual-Token`. Returns the user id.
fn require_session(state: &App, headers: &HeaderMap) -> Result<String, (StatusCode, Json<ErrorBody>)> {
    let token = headers
        .get("x-actual-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    validate_token(state, token)
}

/// M2.3 (v0.1.3): validate a session token that the official client
/// sends in the JSON body instead of (or as well as) the
/// `X-Actual-Token` header. Upstream `packages/sync-server/src/util/
/// validate-user.ts` (`validateSession`, 26.12.0) does exactly this:
/// `let { token } = req.body || {}; if (!token) token =
/// req.headers['x-actual-token']`, the body token is the primary
/// source for every `post()` call in loot-core (`post.ts` sets no
/// `X-Actual-Token` header at all). The official client posts
/// `{ token, ... }` to `/sync/user-get-key`, `/sync/reset-user-file`,
/// `/sync/user-create-key`, `/sync/delete-user-file` (cloud-storage.ts),
/// `/sync/update-user-filename` (preferences/app.ts) and
/// `/account/change-password` + `/account/server-prefs` (auth/app.ts,
/// preferences/app.ts), so a header-only check 401s them all with
/// `{"status":"error","reason":"unauthorized"}`, which the client
/// surfaces as "You are not logged in.", that is what broke E2EE
/// enable (key-make -> resetSync -> `resetSyncState`) and delete.
///
/// This helper prefers a *valid* header token when one is present
/// and falls back to the body token otherwise; both are validated
/// against the sessions table either way, so authentication is not
/// weakened, an invalid token in either place still 401s with the
/// same JSON shape. Header-only callers (list/download/upload/sync)
/// are unaffected.
fn require_session_with_body_token(
    state: &App,
    headers: &HeaderMap,
    body_token: Option<&str>,
) -> Result<String, (StatusCode, Json<ErrorBody>)> {
    let header_token = headers
        .get("x-actual-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !header_token.is_empty() {
        if let Ok(user_id) = validate_token(state, header_token) {
            return Ok(user_id);
        }
        // Header present but invalid: fall through to the body token
        // (upstream accepts either source); a body token that is
        // also invalid/missing 401s below.
    }
    let body_token = body_token.unwrap_or("");
    validate_token(state, body_token)
}

fn valid_uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok()
}

fn client_ip(headers: &HeaderMap, peer: Option<PeerAddr>) -> String {
    // Only trust X-Forwarded-For when the connection came from a local
    // reverse proxy (loopback, e.g. Tailscale Serve) or in-process tests
    // without a peer socket, and take the RIGHTMOST non-empty entry (the one
    // appended by the local proxy, not client-spoofable prepended values).
    let trust_xff = match peer {
        Some(PeerAddr(addr)) => addr.ip().is_loopback(),
        None => true,
    };
    if trust_xff {
        if let Some(ip) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.rsplit(',').map(str::trim).find(|p| !p.is_empty()))
        {
            return ip.to_string();
        }
    }
    match peer {
        Some(PeerAddr(addr)) => addr.ip().to_string(),
        None => "unknown".to_string(),
    }
}

// -- health ------------------------------------------------------------

pub async fn health(State(state): State<App>) -> (StatusCode, Json<serde_json::Value>) {
    if let Err(e) = state.db().ping() {
        tracing::error!("health check database ping failed: {e}");
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "status": "error",
                "reason": "database-unavailable",
                "name": "actual-relay",
                "version": env!("CARGO_PKG_VERSION"),
            })),
        );
    }
    (
        StatusCode::OK,
        Json(json!({
            "status": "ok",
            "name": "actual-relay",
            "version": env!("CARGO_PKG_VERSION"),
            "milestone": "M1+M2",
            "sync": "implemented",
            "target": std::env::consts::ARCH,
        })),
    )
}

// -- info / admin ------------------------------------------------------

/// Upstream `app.ts` L156-229: `{"build":{"name","description","version"}}`
/// from the sync-server package.json. M2.4: `version` is the Actual
/// version the relay speaks (`ACTUAL_CLIENT_VERSION`, 26.12.0),
/// NOT the relay's own version. Actuali gates payee-location
/// (≥26.4.0) and account-group (≥26.9.0) writes on
/// `ServerVersion.isAtLeast(build.version)`; reporting the relay
/// version (`0.1.x`) made it silently suppress those writes with
/// no error. The relay version is still visible, in `/health`,
/// and here as the extra top-level `relayVersion` field (the maintainer's
/// preference, 2026-12-09: both versions visible, so it is clear
/// this is a different server, not the full Actual thing; clients
/// only read `build.version`, so the extra field is ignored).
pub async fn info() -> Json<serde_json::Value> {
    Json(json!({
        "build": {
            "name": env!("CARGO_PKG_NAME"),
            "description": env!("CARGO_PKG_DESCRIPTION"),
            "version": ACTUAL_CLIENT_VERSION,
        },
        "relayVersion": env!("CARGO_PKG_VERSION"),
    }))
}

/// Upstream `app-admin.js` L60-67: bare JSON boolean `ownerCount > 0`.
/// The relay is single-user and its admin is the owner, so `true`.
pub async fn owner_created() -> Json<serde_json::Value> {
    Json(json!(true))
}

// -- api-keys stub + relay info page (M2.8, v0.1.8) ------------------

/// M2.8: `GET /api-keys`, stub. Upstream
/// `packages/sync-server/src/app-api-keys.ts` (26.12.0) lists keys
/// as `{"status":"ok","data": ApiKey[]}` and loot-core's
/// `listApiKeys()` sends `X-ACTUAL-TOKEN` and reads `.data`. The
/// relay stores no API keys, so it returns the empty list: the
/// Settings → Security page then renders its own calm empty state
/// ("No API keys found for this budget.") instead of the red
/// "Failed to load API keys. Please try again." banner it showed
/// when this route 404'd. Authenticated, like upstream, an
/// unauthenticated call 401s with `token-not-found`, same as
/// `/account/validate`. POST (create) and DELETE (revoke) are
/// deliberately NOT stubbed: a fake key would be actively
/// misleading, so they stay 405 / 404 JSON.
pub async fn list_api_keys(
    State(state): State<App>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let user_id = require_session(&state, &headers)?;
    if user_id != ADMIN_USER_ID {
        return Err(err(StatusCode::FORBIDDEN, "forbidden"));
    }
    Ok(Json(json!({ "status": "ok", "data": [] })))
}

/// M2.11 (v0.1.11): bank-sync provider status stubs.
/// `POST /{gocardless,simplefin,pluggyai,akahu,enablebanking}/status`
///, the five calls the Settings → Bank Sync page makes on load
/// (loot-core `accounts/app.ts` `goCardlessStatus` & friends, via
/// the `use*Status` hooks). Upstream sync-server answers each with
/// `{"status":"ok","data":{"configured":<bool>}}` (SimpleFIN and
/// Pluggy.ai add `"source": "global" | "per-budget-file" | null`);
/// loot-core's `post()` unwraps `.data` and the hooks read
/// `.configured`. Four of the five hooks have NO try/catch
/// (only Enable Banking's does), so when these routes 404'd,
/// v0.1.10 behaviour, each rejection became an unhandled promise
/// rejection and the client stacked red "Something internally
/// went wrong…" toasts on the Bank Sync page (the maintainer's screenshot,
/// 2026-12-13), even though the cards themselves rendered
/// "Not configured" correctly.
///
/// The relay has no bank sync and no provider credentials, so
/// `configured: false` (and `source: null`) is simply the truth,
/// in upstream's exact shape, same pattern as the M2.8
/// `GET /api-keys` empty-list stub. This is a read/status stub
/// only: setup/link/mutation endpoints (`POST /secret`,
/// `/gocardless/create-web-token`, `/enablebanking/configure`, …)
/// stay descriptive 404s and the click-interception notice still
/// covers the buttons, so no credential is ever accepted and
/// nothing pretends a provider could be configured.
/// Authenticated like upstream (`validateSessionMiddleware` runs
/// before every provider router): unauthenticated calls 401 with
/// `token-not-found`, same as `/account/validate`. M2.13:
/// token accepted from header or JSON body (see below).
async fn bank_sync_status(
    state: &App,
    headers: &HeaderMap,
    body: &Bytes,
    provider: &'static str,
    with_source: bool,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    // M2.13 (v0.1.13): accept the session token from the JSON body
    // as well as the header, exactly like upstream
    // `validateSession` (`let { token } = req.body || {}; if
    // (!token) token = req.headers['x-actual-token']`). Verified
    // 2026-12-13 against pinned client source
    // (loot-core `server/accounts/app.ts` goCardlessStatus &
    // friends + `server/post.ts`): the 26.12.0 web client sends
    // `X-ACTUAL-TOKEN` header with body `{}` for all five status
    // calls. Accepting a body token too is harmless (same session
    // validation either way) and covers other/newer clients that
    // post `{ token, ... }` like loot-core's cloud-storage calls.
    // Empty/missing/non-JSON bodies are tolerated: token = None.
    #[derive(Deserialize)]
    struct StatusBody {
        token: Option<String>,
    }
    let body_token = serde_json::from_slice::<StatusBody>(body)
        .ok()
        .and_then(|b| b.token);
    if let Err(e) =
        require_session_with_body_token(state, headers, body_token.as_deref())
    {
        // Diagnostic only (never log token values): if the maintainer's
        // remaining toast is a 401 here, the journal now says so
        // and shows which auth source the client actually used.
        tracing::warn!(
            provider,
            header_present = headers.contains_key("x-actual-token"),
            body_token_present = body_token.is_some(),
            "bank-sync status auth failed"
        );
        return Err(e);
    }
    let data = if with_source {
        json!({ "configured": false, "source": null })
    } else {
        json!({ "configured": false })
    };
    Ok(Json(json!({ "status": "ok", "data": data })))
}

pub async fn gocardless_status(
    State(state): State<App>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    bank_sync_status(&state, &headers, &body, "gocardless", false).await
}

pub async fn simplefin_status(
    State(state): State<App>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    bank_sync_status(&state, &headers, &body, "simplefin", true).await
}

pub async fn pluggyai_status(
    State(state): State<App>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    bank_sync_status(&state, &headers, &body, "pluggyai", true).await
}

pub async fn akahu_status(
    State(state): State<App>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    bank_sync_status(&state, &headers, &body, "akahu", false).await
}

pub async fn enablebanking_status(
    State(state): State<App>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    bank_sync_status(&state, &headers, &body, "enablebanking", false).await
}

/// M2.12 (v0.1.12): `GET /secret/:name`, secret existence
/// check. Upstream sync-server (`app-secrets.js`) answers 204
/// when the named secret is set and 404 plain-text
/// `key not found` when it is not (authenticated via
/// `validateSessionMiddleware`). The relay stores no bank-sync
/// secrets and never accepts one (`POST /secret` stays a
/// descriptive 404 in the fallback), so "not found" is simply
/// the truth, in upstream's exact shape. loot-core's
/// `checkSecret` catches the 404 and returns `{error:'failed'}`
///, no toast, no credential involved.
pub async fn secret_check(
    State(state): State<App>,
    headers: HeaderMap,
    _name: axum::extract::Path<String>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    require_session(&state, &headers)?;
    Err((
        StatusCode::NOT_FOUND,
        Json(ErrorBody {
            status: "error",
            reason: "key not found",
            details: None,
        }),
    ))
}

/// M2.8: `GET /relay`, a plain, script-free HTML page saying
/// what this relay is and what it does not do. Unauthenticated,
/// like `/health` and `/info`: it contains no secrets, only the
/// relay + pinned-client versions and the unsupported-feature list.
/// Since M2.9 the web client's dead Bank Sync / OpenID / Add-key
/// buttons show a notice pointing here (see `relay_notice_js`);
/// the client files on disk are still the untouched official
/// build, the notice script is injected at serve time.
/// Pre-render the `/relay` info HTML page once per `AppState`.
pub fn render_relay_info_html(config: &Config) -> String {
    let data_dir = config
        .data_dir
        .display()
        .to_string()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>actual-relay</title></head><body>\
         <h1>actual-relay {} ({})</h1>\
         <p>A tiny single-user sync relay for Actual Budget. It replaces \
         only the sync server; the official web client (pinned at Actual {}) \
         and mobile clients (such as Actuali) are used unchanged.</p>\
         <h2>What it does</h2><ul><li>Syncs budgets across web and mobile \
         clients</li><li>End-to-end encryption (keys are created and held \
         by the clients, never by the relay)</li><li>Daily checksummed \
         backups via systemd timer</li></ul>\
         <h2>What it does NOT do</h2><ul><li>Bank sync: no GoCardless, \
         SimpleFIN, Pluggy.ai, Enable Banking or Akahu. The Bank Sync page \
         in Settings shows a banner and greyed-out buttons explaining that \
         bank sync is not part of this relay.</li><li>API keys: listing \
         returns an empty list; creating a key is not supported.</li>\
         <li>OpenID: password login only.</li><li>Multi-user: one user, \
         one password.</li></ul>\
         <p>Data directory: <code>{}</code>. \
         <a href=\"/\">Open Actual Budget</a></p></body></html>",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH,
        ACTUAL_CLIENT_VERSION,
        data_dir,
    )
}

pub async fn relay_info(State(state): State<App>) -> Html<String> {
    Html(state.relay_info_html.clone())
}

/// M2.9: the click-interception notice script, served by the relay
/// itself at `GET /relay-notice.js` and injected into `index.html`
/// at serve time (see `lib.rs` `fallback_handler`). It lives in
/// the binary, not in `web/`, so a web-client upgrade can never
/// clobber it, and the official client files on disk stay
/// untouched. Matching is by exact English button label (plus the
/// OpenID button's stable `id="start-using"`): if a future client
/// renames a label, nothing matches and the buttons behave exactly
/// as they did before this script existed, fail-safe, no rebuild
/// needed at upgrade time. It never mutates React-owned DOM; the
/// toast is its own node appended to `<body>`, outside `#root`.
///
/// M2.14 (v0.1.14): the script also shows banners on every
/// unimplemented surface that renders a page/section, Settings
/// -> Bank Sync, and the Security section (API keys / OpenID)
/// on Settings -> General while it is in view (the maintainer: a calm
/// page with silent "Not configured" cards looks set-up-able;
/// he wants the explanation visible everywhere). Multi-user is
/// correctly hidden by the client and left hidden.
/// Placement: a `position:fixed` strip appended to `<body>`,
/// outside `#root`, with matching `padding-top` reserved on
/// `<body>` while it is shown, so it covers no content, blocks
/// no clicks (`pointer-events:none`), and never fights React
/// reconciliation (inserting a foreign node inside the settings
/// content would risk React removing it or erroring on
/// re-render). Colours come from the client's own theme
/// variables (`--color-noticeBackground` etc. on `:root`), so
/// light/dark/custom themes are followed automatically, with
/// literal fallbacks if a future client drops the variables.
///
/// M2.15 (v0.1.15): dead entry points are also greyed out
/// (reduced opacity, desaturation, `not-allowed` cursor) so
/// they look unavailable before being clicked, the maintainer's
/// Option 2, on top of the M2.14 banners. They stay clickable
/// (no `disabled`, no `pointer-events:none`) so the notice
/// still explains why. Greying reuses the exact click matcher
/// (`deadButtonMessage`), so a button is greyed iff its click
/// is intercepted, the two can never drift apart, and working
/// controls (nav links, "Edit"/"Unlink account", "Add
/// account") are never touched. It adds one CSS class +
/// `aria-disabled` to matched buttons (the one deliberate,
/// minimal React-DOM touch: React only rewrites `className`
/// when its own value changes, and the 400 ms poll re-applies
/// after any re-render) plus one `<style>` in `<head>`.
pub const RELAY_NOTICE_JS: &str = r##"// actual-relay notice script (M2.9, v0.1.9; coverage extended
// M2.10, v0.1.10; M2.11, v0.1.11 status stubs + SW activation;
// M2.14, v0.1.14 banners; M2.15, v0.1.15 greyed dead buttons)
//, served by the relay and injected into index.html at serve
// time. The official web client files on disk are never
// modified.
//
// The relay deliberately has no bank sync, OpenID or API keys,
// but the stock client still shows working-looking buttons for
// them, opening setup wizards that fail with generic (or
// misleading) errors after real credentials are typed in. This
// script intercepts clicks on those buttons before React sees
// them and shows a short notice instead.
//
// Fail-safe by design: matching is by exact English button label
// (plus the OpenID button's stable id). If a future client
// renames a label or restructures Settings, nothing matches,
// nothing is intercepted or greyed, and the buttons behave
// exactly as they did before this script existed. The toast and
// banners are its own nodes appended to <body>, outside #root;
// the only React-DOM touch is one CSS class + aria-disabled on
// matched dead buttons (M2.15), re-applied by the poll after
// any re-render. Everything is wrapped so an error here cannot
// touch the app.
(function () {
  'use strict';
  try {
    var PROVIDERS = [
      'GoCardless',
      'SimpleFIN',
      'Pluggy.ai',
      'Akahu',
      'Enable Banking'
    ];
    var toast = null;
    var timer = null;
    // M2.15: declared up here because syncUi() runs before the
    // greying section below is evaluated (var assignment does
    // not hoist, only the declaration does).
    var DEAD_CLASS = 'actual-relay-dead';

    function showNotice(message) {
      try {
        if (toast && toast.parentNode) {
          toast.parentNode.removeChild(toast);
        }
        if (timer) clearTimeout(timer);
        toast = document.createElement('div');
        toast.setAttribute('role', 'status');
        toast.textContent = message;
        toast.style.cssText =
          'position:fixed;left:50%;bottom:24px;' +
          'transform:translateX(-50%);z-index:2147483647;' +
          'max-width:min(90vw,480px);padding:12px 16px;' +
          'border-radius:8px;background:#1f2430;color:#fff;' +
          'font:14px/1.45 -apple-system,BlinkMacSystemFont,' +
          '"Segoe UI",Roboto,sans-serif;' +
          'box-shadow:0 4px 24px rgba(0,0,0,0.35);' +
          'text-align:center;';
        document.body.appendChild(toast);
        timer = setTimeout(function () {
          if (toast && toast.parentNode) {
            toast.parentNode.removeChild(toast);
          }
          toast = null;
        }, 5000);
      } catch (e) {
        // The notice is best-effort; never break the app for it.
      }
    }

    // M2.14: banners on every unimplemented surface that
    // renders a page/section. The status stubs (M2.11) made
    // Bank Sync calm, but silent "Not configured" cards still
    // look set-up-able, so explain up front; same for the
    // Security section (API keys / OpenID) on Settings ->
    // General. Multi-user is correctly hidden by the client
    // (relay reports multiuser:false, password login) and is
    // left hidden. Button/modal-only entry points keep the
    // click notices below.
    //
    // Placement: fixed strips appended to <body>, outside
    // #root, with matching padding-top reserved on <body>
    // while shown: they cover no content, block no clicks
    // (pointer-events:none), and never mutate React-owned
    // DOM. Colours use the client's own theme variables
    // (--color-notice* on :root) so light/dark/custom themes
    // are followed automatically; literal fallbacks keep
    // them readable if a future client drops the variables.
    // Visibility is polled (cheap, immune to router
    // internals) so SPA navigation and scrolling in/out are
    // handled without a reload; any error simply means no
    // banner.
    var savedBodyPaddingTop = null;

    function routeIs(path) {
      var current = (window.location.pathname || '').replace(/\/+$/, '');
      if (current === path) return true;
      // Hash-router fallback, in case a future client switches.
      return (window.location.hash || '').indexOf(path) !== -1;
    }

    // Security section (Authentication method / API keys) is
    // part-way down Settings -> General, a page that mostly
    // works, so its banner shows only while that section is
    // actually in view, not for the whole page. Anchors: the
    // OpenID button's stable id, else the "Add key" button.
    function securitySectionInView() {
      if (!routeIs('/settings/general') && !routeIs('/settings')) {
        return false;
      }
      var anchor = document.getElementById('start-using');
      if (!anchor) {
        var buttons = document.querySelectorAll('button');
        for (var i = 0; i < buttons.length; i++) {
          if ((buttons[i].textContent || '').trim() === 'Add key') {
            anchor = buttons[i];
            break;
          }
        }
      }
      if (!anchor) return false;
      var rect = anchor.getBoundingClientRect();
      return rect.bottom > 0 && rect.top < window.innerHeight;
    }

    var BANNERS = [
      {
        id: 'actual-relay-bank-sync-banner',
        text:
          "Bank sync isn't part of this relay, it's a small " +
          "sync-only server, so these providers can't be set " +
          'up here.',
        when: function () { return routeIs('/settings/bank-sync'); }
      },
      {
        id: 'actual-relay-security-banner',
        text:
          "API keys and OpenID aren't part of this relay, " +
          "it's a small sync-only server with password login " +
          "only, so they can't be set up here.",
        when: securitySectionInView
      }
    ];

    function syncBanners() {
      try {
        if (!document.body) return;
        var top = 0;
        for (var i = 0; i < BANNERS.length; i++) {
          var spec = BANNERS[i];
          var banner = document.getElementById(spec.id);
          if (!spec.when()) {
            if (banner && banner.parentNode) {
              banner.parentNode.removeChild(banner);
            }
            continue;
          }
          if (!banner) {
            banner = document.createElement('div');
            banner.id = spec.id;
            banner.setAttribute('role', 'note');
            banner.textContent = spec.text;
            banner.style.cssText =
              'position:fixed;left:0;right:0;' +
              'z-index:2147483646;pointer-events:none;' +
              'padding:10px 16px;text-align:center;' +
              'background:var(--color-noticeBackground,#fff4d6);' +
              'color:var(--color-noticeText,#5c4a00);' +
              'border-bottom:1px solid ' +
              'var(--color-noticeBorder,#e3c878);' +
              'font:14px/1.45 -apple-system,BlinkMacSystemFont,' +
              '"Segoe UI",Roboto,sans-serif;';
            document.body.appendChild(banner);
          }
          banner.style.top = top + 'px';
          top += banner.offsetHeight;
        }
        // Reserve exactly the visible banners' height so the
        // app shifts down instead of being covered; restored
        // when none are shown.
        if (top > 0) {
          if (savedBodyPaddingTop === null) {
            savedBodyPaddingTop = document.body.style.paddingTop || '';
          }
          document.body.style.paddingTop = top + 'px';
        } else if (savedBodyPaddingTop !== null) {
          document.body.style.paddingTop = savedBodyPaddingTop;
          savedBodyPaddingTop = null;
        }
      } catch (e) {
        // Fail safe: no banners, app unaffected.
        try {
          for (var j = 0; j < BANNERS.length; j++) {
            var el = document.getElementById(BANNERS[j].id);
            if (el && el.parentNode) el.parentNode.removeChild(el);
          }
          if (savedBodyPaddingTop !== null) {
            document.body.style.paddingTop = savedBodyPaddingTop;
            savedBodyPaddingTop = null;
          }
        } catch (ignored) {}
      }
    }

    function syncUi() {
      syncBanners();
      greyDeadButtons();
    }

    syncUi();
    setInterval(syncUi, 400);
    window.addEventListener('popstate', syncUi);
    window.addEventListener('hashchange', syncUi);

    function buttonText(el) {
      return (el.textContent || '').replace(/\s+/g, ' ').trim();
    }

    // "Set up" / "Edit setup" are scoped to the bank-sync
    // provider cards: a provider name must appear in a nearby
    // ancestor. In client 26.12.0 those exact labels exist only
    // on those five cards; the ancestor check keeps a future
    // same-labelled button elsewhere from being intercepted.
    function hasProviderAncestor(el) {
      var node = el;
      for (var i = 0; i < 10 && node; i++) {
        node = node.parentElement;
        if (!node) break;
        var text = node.textContent || '';
        for (var j = 0; j < PROVIDERS.length; j++) {
          if (text.indexOf(PROVIDERS[j]) !== -1) return true;
        }
      }
      return false;
    }

    // The single matcher for dead entry points, shared by the
    // click interception below and the M2.15 greying: a button
    // is greyed iff its click is intercepted, so the visual
    // state can never drift from the behaviour. Returns the
    // notice message for a dead button, null for anything that
    // works (nav "Bank Sync" links are <a>, not <button>, and
    // "Edit"/"Unlink account"/"Add account" labels never
    // match).
    function deadButtonMessage(button) {
      var label = buttonText(button);
      if (
        button.id === 'start-using' ||
        label === 'Start using OpenID'
      ) {
        return (
          "OpenID isn't part of this relay. Password login " +
          'only, see /relay for what this server does.'
        );
      }
      if (
        (label === 'Set up' || label === 'Edit setup') &&
        hasProviderAncestor(button)
      ) {
        return (
          "Bank sync isn't part of this relay. This server " +
          "only syncs your budget, see /relay for what's " +
          'included.'
        );
      }
      if (
        // M2.10: every other entry point into bank sync.
        // In client 26.12.0 each of these labels exists
        // only on bank-sync controls: "Link account"
        // (account menu, Bank Sync page rows, mobile list,
        // all open the provider chooser), "Set up bank
        // sync" (Add account modal), "Link bank account"
        // (provider cards; disabled until configured, which
        // never happens here) and the account-header
        // "Bank Sync" button (shown only for accounts linked
        // on a previous server; the sidebar/settings nav
        // entries with the same text are links, not
        // buttons, so they are never matched).
        label === 'Link account' ||
        label === 'Set up bank sync' ||
        label === 'Link bank account' ||
        label === 'Bank Sync'
      ) {
        return (
          "Bank sync isn't part of this relay. This server " +
          "only syncs your budget, see /relay for what's " +
          'included.'
        );
      }
      if (label === 'Add key') {
        return (
          "API keys aren't part of this relay. See /relay " +
          'for what this server does.'
        );
      }
      return null;
    }

    // M2.15 (v0.1.15): grey out dead buttons so they look
    // unavailable before being clicked (the maintainer's Option 2, on
    // top of the M2.14 banners). Visual only: reduced opacity,
    // slight desaturation, not-allowed cursor, but the button
    // stays clickable (no disabled attribute, no
    // pointer-events:none) so the notice still explains why.
    // Opacity/filter are theme-agnostic, so light/dark/custom
    // themes all work. Applied via one injected stylesheet +
    // a class on matched buttons; the existing 400 ms poll
    // re-applies after SPA navigation or React re-renders
    // (which may rewrite className), and removes the class
    // from anything that no longer matches. A MutationObserver
    // was rejected: our own class writes would retrigger it,
    // and the poll already exists for the banners.
    function ensureDeadStyle() {
      if (document.getElementById('actual-relay-dead-style')) return;
      var style = document.createElement('style');
      style.id = 'actual-relay-dead-style';
      style.textContent =
        '.' + DEAD_CLASS + '{opacity:.45!important;' +
        'filter:grayscale(.6);cursor:not-allowed!important}' +
        '.' + DEAD_CLASS + ':hover{opacity:.45!important}' +
        '.' + DEAD_CLASS + ' *{cursor:not-allowed!important}';
      (document.head || document.documentElement).appendChild(style);
    }

    // Mobile Bank Sync rows render as clickable <View onClick> divs
    // (`[data-testid="bank-sync-account"]` or `[role="button"]`) containing
    // a "Link account" span rather than a <button>. Match those too while
    // ignoring already-linked rows ("Edit").
    function deadControlMessage(el) {
      if (!el) return null;
      if (el.tagName === 'BUTTON') return deadButtonMessage(el);
      var text = buttonText(el);
      if (
        text.indexOf('Link account') !== -1 &&
        text.indexOf('Edit') === -1
      ) {
        return (
          "Bank sync isn't part of this relay. This server " +
          "only syncs your budget, see /relay for what's " +
          'included.'
        );
      }
      return null;
    }

    function findDeadControl(target) {
      if (!target || typeof target.closest !== 'function') return null;
      var btn = target.closest('button');
      if (btn) return btn;
      return target.closest('[data-testid="bank-sync-account"], [role="button"]');
    }

    function greyDeadButtons() {
      try {
        if (!document.body) return;
        ensureDeadStyle();
        var controls = document.querySelectorAll(
          'button, [data-testid="bank-sync-account"], [role="button"]'
        );
        for (var i = 0; i < controls.length; i++) {
          var control = controls[i];
          var dead = deadControlMessage(control) !== null;
          var greyed = control.classList.contains(DEAD_CLASS);
          if (dead && !greyed) {
            control.classList.add(DEAD_CLASS);
            control.setAttribute('aria-disabled', 'true');
          } else if (!dead && greyed) {
            control.classList.remove(DEAD_CLASS);
            control.removeAttribute('aria-disabled');
          }
        }
      } catch (e) {
        // Fail safe: no greying, app unaffected.
      }
    }

    document.addEventListener(
      'click',
      function (event) {
        try {
          var control = findDeadControl(event.target);
          var message = deadControlMessage(control);
          if (!message) return;
          event.preventDefault();
          event.stopPropagation();
          showNotice(message);
        } catch (e) {
          // Fail safe: let the click through untouched.
        }
      },
      true // capture phase: run before React's root listener
    );

    // Intercept keyboard Enter/Space before React Aria's usePress keyup
    // handler triggers onPress on focused dead buttons.
    document.addEventListener(
      'keydown',
      function (event) {
        try {
          if (event.key !== 'Enter' && event.key !== ' ' && event.key !== 'Spacebar') {
            return;
          }
          var control = findDeadControl(event.target);
          var message = deadControlMessage(control);
          if (!message) return;
          event.preventDefault();
          event.stopPropagation();
          showNotice(message);
        } catch (e) {
          // Fail safe: let the key event through untouched.
        }
      },
      true
    );
  } catch (e) {
    // Fail safe: no interception at all.
  }
})();
"##;

/// `GET /relay-notice.js`: served with `ETag` + `no-cache` so browsers
/// revalidate cheaply (`304 Not Modified`) while picking up upgrades immediately.
pub async fn relay_notice_js(State(state): State<App>, headers: HeaderMap) -> Response {
    if etag_matches(&headers, &state.relay_notice_etag) {
        return (
            StatusCode::NOT_MODIFIED,
            [
                (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
                (header::ETAG, state.relay_notice_etag.clone()),
            ],
        )
            .into_response();
    }
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/javascript; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
            (header::ETAG, state.relay_notice_etag.clone()),
        ],
        RELAY_NOTICE_JS,
    )
        .into_response()
}

// -- account -----------------------------------------------------------

/// The password login method, shared by `/account/login-methods` and
/// `/account/needs-bootstrap`. M2.2: `active` MUST be the JSON integer
/// 1, not a boolean, Actuali decodes it as `Int?` and `isActive` is
/// `(active ?? 0) != 0`; a missing/boolean `active` makes Actuali
/// treat password login as inactive and never attempt login.
fn password_login_method() -> serde_json::Value {
    json!({
        "method": "password",
        "displayName": "Password",
        "active": 1,
    })
}

#[derive(Deserialize)]
pub struct PasswordBody {
    password: Option<String>,
    #[serde(rename = "loginMethod")]
    login_method: Option<String>,
}

pub async fn needs_bootstrap(State(state): State<App>) -> Json<serde_json::Value> {
    let bootstrapped = state.db().is_bootstrapped().unwrap_or(false);
    Json(json!({
        "status": "ok",
        "data": {
            "bootstrapped": bootstrapped,
            "loginMethod": "password",
            "availableLoginMethods": [password_login_method()],
            "multiuser": false,
        },
    }))
}

pub async fn bootstrap(
    State(state): State<App>,
    Json(body): Json<PasswordBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let password = body.password.unwrap_or_default();
    if !auth::is_valid_password(&password) {
        return Err(err(StatusCode::BAD_REQUEST, "invalid-password"));
    }
    {
        let db = state.db();
        if db
            .is_bootstrapped()
            .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?
        {
            return Err(err(StatusCode::BAD_REQUEST, "already-bootstrapped"));
        }
    }
    let _permit = state
        .argon2_permits
        .acquire()
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;
    let hash = tokio::task::spawn_blocking(move || auth::hash_password(&password))
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;
    let token = auth::new_token();
    let db = state.db();
    if db
        .is_bootstrapped()
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?
    {
        return Err(err(StatusCode::BAD_REQUEST, "already-bootstrapped"));
    }
    db.set_password_hash(&hash)
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;
    db.create_session(&token, ADMIN_USER_ID)
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;
    Ok(Json(json!({ "status": "ok", "data": { "token": token } })))
}

pub async fn login(
    State(state): State<App>,
    headers: HeaderMap,
    peer: Option<axum::Extension<PeerAddr>>,
    Json(body): Json<PasswordBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    if let Some(method) = &body.login_method {
        if method != "password" {
            return Err(err(StatusCode::BAD_REQUEST, "invalid-login-method"));
        }
    }
    let key = client_ip(&headers, peer.map(|axum::Extension(p)| p));
    if !state.rate_limiter.try_acquire(&key) {
        return Err(err(StatusCode::TOO_MANY_REQUESTS, "too-many-requests"));
    }
    let password = body.password.unwrap_or_default();
    let hash = {
        let db = state.db();
        match db.password_hash() {
            Ok(h) => h,
            Err(_) => {
                state.rate_limiter.release_attempt(&key);
                return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"));
            }
        }
    };
    let Some(hash) = hash else {
        state.rate_limiter.release_attempt(&key);
        return Err(err(StatusCode::BAD_REQUEST, "password-not-set"));
    };
    let _permit = match state.argon2_permits.acquire().await {
        Ok(p) => p,
        Err(_) => {
            state.rate_limiter.release_attempt(&key);
            return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"));
        }
    };
    let hash_for_verify = hash.clone();
    let valid =
        match tokio::task::spawn_blocking(move || auth::verify_password(&hash_for_verify, &password))
            .await
        {
            Ok(v) => v,
            Err(_) => {
                state.rate_limiter.release_attempt(&key);
                return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"));
            }
        };
    if !valid {
        return Err(err(StatusCode::BAD_REQUEST, "invalid-password"));
    }
    let token = auth::new_token();
    let issued = {
        let mut db = state.db();
        match db.create_session_if_hash_matches(&hash, &token, ADMIN_USER_ID) {
            Ok(ok) => ok,
            Err(_) => {
                state.rate_limiter.release_attempt(&key);
                return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"));
            }
        }
    };
    if !issued {
        // Password changed concurrently while Argon2 was running.
        return Err(err(StatusCode::BAD_REQUEST, "invalid-password"));
    }
    state.rate_limiter.record_success(&key);
    Ok(Json(json!({ "status": "ok", "data": { "token": token } })))
}

/// The single-user object, shared by `/account/validate` (upstream)
/// and `/account/get-user` (M2.1, app-only). Matches upstream's
/// `getUserInfo` shape as returned by `/validate` in
/// `app-account.js` L417-460.
fn user_data(user_id: &str) -> serde_json::Value {
    json!({
        "validated": true,
        "userName": "",
        "permission": "ADMIN",
        "userId": user_id,
        "displayName": null,
        "loginMethod": "password",
        "passwordNeedsUpgrade": false,
        "prefs": {},
    })
}

pub async fn validate(
    State(state): State<App>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let user_id = require_session(&state, &headers)?;
    Ok(Json(json!({
        "status": "ok",
        "data": user_data(&user_id),
    })))
}

/// M2.1: `GET /account/get-user`. Same user object as `/validate`.
pub async fn get_user(
    State(state): State<App>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let user_id = require_session(&state, &headers)?;
    Ok(Json(json!({
        "status": "ok",
        "data": user_data(&user_id),
    })))
}

/// Upstream `app-account.js` L141-147. Unauthenticated.
pub async fn login_methods() -> Json<serde_json::Value> {
    Json(json!({
        "status": "ok",
        "methods": [password_login_method()],
    }))
}

/// M2.2: `GET /account/server-prefs`, app-compat only. Upstream
/// `app-account.js` has ONLY `POST /server-prefs` (L355-396); there
/// is no upstream GET. This GET exists so clients that probe for
/// server prefs get JSON instead of the SPA fallback's `index.html`.
/// Authenticated (same as POST); the relay stores no server prefs,
/// so it returns the empty/default prefs:
/// `{"status":"ok","data":{"prefs":{}}}`.
pub async fn get_server_prefs(
    State(state): State<App>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let user_id = require_session(&state, &headers)?;
    if user_id != ADMIN_USER_ID {
        return Err(err(StatusCode::FORBIDDEN, "forbidden"));
    }
    Ok(Json(json!({ "status": "ok", "data": { "prefs": {} } })))
}

/// Upstream `app-account.js` L355-396. Authenticated, admin-only
/// (the relay's only user is the admin). No-op: the relay stores
/// no server prefs, it only validates and accepts them.
/// M2.3: the official client posts `{ token, prefs }`
/// (preferences/app.ts) with no header, so the body token is
/// accepted here too (validated, same as the header).
pub async fn server_prefs(
    State(state): State<App>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let body_token = body.get("token").and_then(|t| t.as_str());
    let user_id = require_session_with_body_token(&state, &headers, body_token)?;
    if user_id != ADMIN_USER_ID {
        return Err(err(StatusCode::FORBIDDEN, "forbidden"));
    }
    if !body.get("prefs").map(|p| p.is_object()).unwrap_or(false) {
        return Err(err(StatusCode::BAD_REQUEST, "invalid-prefs"));
    }
    Ok(Json(json!({ "status": "ok", "data": {} })))
}

#[derive(Deserialize)]
pub struct LogoutBody {
    token: Option<String>,
}

pub async fn logout(
    State(state): State<App>,
    Json(body): Json<LogoutBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let Some(token) = body.token.filter(|t| !t.is_empty()) else {
        return Err(err(StatusCode::BAD_REQUEST, "invalid-token"));
    };
    state
        .db()
        .delete_session(&token)
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;
    Ok(Json(json!({ "status": "ok", "data": {} })))
}

#[derive(Deserialize)]
pub struct ChangePasswordBody {
    /// M2.3: the official client posts `{ token, password,
    /// currentPassword }` (auth/app.ts `changePassword`) with no
    /// `X-Actual-Token` header, so the body token is accepted
    /// (validated) as well as the header.
    token: Option<String>,
    password: Option<String>,
    #[serde(rename = "currentPassword")]
    current_password: Option<String>,
}

pub async fn change_password(
    State(state): State<App>,
    headers: HeaderMap,
    peer: Option<axum::Extension<PeerAddr>>,
    Json(body): Json<ChangePasswordBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let _user_id =
        require_session_with_body_token(&state, &headers, body.token.as_deref())?;
    let current = body.current_password.unwrap_or_default();
    let new = body.password.unwrap_or_default();
    if !auth::is_valid_password(&new) {
        return Err(err(StatusCode::BAD_REQUEST, "invalid-password"));
    }
    let key = format!("chpw:{}", client_ip(&headers, peer.map(|axum::Extension(p)| p)));
    if !state.rate_limiter.try_acquire(&key) {
        return Err(err(StatusCode::TOO_MANY_REQUESTS, "too-many-requests"));
    }
    let hash = {
        let db = state.db();
        match db.password_hash() {
            Ok(h) => h,
            Err(_) => {
                state.rate_limiter.release_attempt(&key);
                return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"));
            }
        }
    };
    let Some(hash) = hash else {
        state.rate_limiter.release_attempt(&key);
        return Err(err(StatusCode::BAD_REQUEST, "password-not-set"));
    };
    let _permit = match state.argon2_permits.acquire().await {
        Ok(p) => p,
        Err(_) => {
            state.rate_limiter.release_attempt(&key);
            return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"));
        }
    };
    let valid = match tokio::task::spawn_blocking(move || auth::verify_password(&hash, &current)).await {
        Ok(v) => v,
        Err(_) => {
            state.rate_limiter.release_attempt(&key);
            return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"));
        }
    };
    if !valid {
        return Err(err(StatusCode::BAD_REQUEST, "invalid-current-password"));
    }
    let new_hash = match tokio::task::spawn_blocking(move || auth::hash_password(&new)).await {
        Ok(Ok(h)) => h,
        _ => {
            state.rate_limiter.release_attempt(&key);
            return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"));
        }
    };
    state
        .db()
        .change_password(&new_hash)
        .map_err(|_| {
            state.rate_limiter.release_attempt(&key);
            err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error")
        })?;
    state.rate_limiter.record_success(&key);
    Ok(Json(json!({ "status": "ok", "data": {} })))
}

// -- sync: files -------------------------------------------------------

fn file_to_json(file: &BudgetFile) -> serde_json::Value {
    json!({
        "deleted": if file.deleted { 1 } else { 0 },
        "fileId": file.id,
        "groupId": file.group_id,
        "name": file.name,
        "encryptKeyId": file.encrypt_key_id,
        "owner": file.owner,
        "usersWithAccess": [{ "userId": file.owner, "owner": true }],
    })
}

pub async fn list_user_files(
    State(state): State<App>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let _user_id = require_session(&state, &headers)?;
    let files = state
        .db()
        .list_files()
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;
    Ok(Json(json!({
        "status": "ok",
        "data": files.iter().map(file_to_json).collect::<Vec<_>>(),
    })))
}

fn file_id_header(headers: &HeaderMap) -> Result<String, Response> {
    match headers.get("x-actual-file-id").and_then(|v| v.to_str().ok()) {
        None => Err((StatusCode::BAD_REQUEST, "Single file ID is required").into_response()),
        Some(id) if !valid_uuid(id) => {
            Err((StatusCode::BAD_REQUEST, "invalid fileId").into_response())
        }
        Some(id) => Ok(id.to_string()),
    }
}

pub async fn download_user_file(
    State(state): State<App>,
    headers: HeaderMap,
) -> Result<Response, Response> {
    let _user_id = require_session(&state, &headers).map_err(|e| e.into_response())?;
    let file_id = file_id_header(&headers)?;
    let file = {
        let db = state.db();
        db.get_file(&file_id)
            .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error").into_response())?
    };
    let Some(file) = file.filter(|f| !f.deleted) else {
        return Err((StatusCode::BAD_REQUEST, "User or file not found").into_response());
    };
    let path = state.config.user_file_path(&file.id);
    let f = tokio::fs::File::open(&path)
        .await
        .map_err(|_| (StatusCode::BAD_REQUEST, "User or file not found").into_response())?;
    let content_len = f.metadata().await.ok().map(|m| m.len());
    // 128 KiB buffer cuts read(2) syscalls & blocking-pool hops 32x vs the 4 KiB default.
    let stream = ReaderStream::with_capacity(f, 128 * 1024);
    let mut response = Response::new(axum::body::Body::from_stream(stream));
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        format!("attachment;filename={}", file.id)
            .parse()
            .unwrap_or_else(|_| header::HeaderValue::from_static("attachment")),
    );
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/octet-stream"),
    );
    if let Some(len) = content_len {
        if let Ok(v) = header::HeaderValue::from_str(&len.to_string()) {
            response.headers_mut().insert(header::CONTENT_LENGTH, v);
        }
    }
    Ok(response)
}

pub async fn upload_user_file(
    State(state): State<App>,
    headers: HeaderMap,
    req: Request<Body>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let _user_id = require_session(&state, &headers)?;
    let is_encrypted = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| ct.starts_with("application/encrypted-file"))
        .unwrap_or(false);
    let limit = if is_encrypted {
        MAX_UPLOAD_ENCRYPTED_BYTES
    } else {
        MAX_UPLOAD_BYTES
    };
    // Fast-reject oversized uploads before touching disk.
    if content_length_exceeds(&headers, limit) {
        return Err(err(StatusCode::PAYLOAD_TOO_LARGE, "file-too-large"));
    }
    let name_header = match headers.get("x-actual-name").and_then(|v| v.to_str().ok()) {
        None => return Err(err(StatusCode::BAD_REQUEST, "single-x-actual-name-required")),
        Some(v) => v.to_string(),
    };
    // Upstream URL-decodes the name; malformed escapes or empty names are rejected.
    let name = percent_decode(&name_header)
        .filter(|n| !n.trim().is_empty())
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "invalid-name"))?;
    let file_id = match headers.get("x-actual-file-id").and_then(|v| v.to_str().ok()) {
        None => return Err(err(StatusCode::BAD_REQUEST, "fileId-required")),
        Some(id) if !valid_uuid(id) => return Err(err(StatusCode::BAD_REQUEST, "invalid-fileId")),
        Some(id) => id.to_string(),
    };
    let group_id_header = headers
        .get("x-actual-group-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    if let Some(g) = &group_id_header {
        if !valid_uuid(g) {
            return Err(err(StatusCode::BAD_REQUEST, "invalid-groupId"));
        }
    }
    let encrypt_meta = headers
        .get("x-actual-encrypt-meta")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let encrypt_key_id = encrypt_meta
        .as_deref()
        .and_then(extract_encrypt_key_id)
        .map(str::to_string);
    let sync_version = headers
        .get("x-actual-format")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    // Pre-stream validation (fast fail before writing up to 50 MB to disk).
    // Re-validated atomically under GROUP_DB_LOCK + state.db() at commit time
    // below so concurrent reset/delete/create-key cannot cause TOCTOU desync.
    {
        let db = state.db();
        validate_upload_target(
            &db,
            &file_id,
            group_id_header.as_deref(),
            encrypt_key_id.as_deref(),
        )?;
    }

    // Stream upload directly to a unique temp file with 256 KiB buffering and
    // RAII Drop cleanup so aborted/oversized requests never leak temp blobs.
    let tmp = state
        .config
        .user_files_dir
        .join(format!(".{file_id}.blob.tmp-{}", Uuid::new_v4()));
    let mut tmp_file = match tokio::fs::File::create(&tmp).await {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            tokio::fs::create_dir_all(&state.config.user_files_dir)
                .await
                .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;
            tokio::fs::File::create(&tmp)
                .await
                .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?
        }
        Err(_) => return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error")),
    };
    tmp_file.set_max_buf_size(256 * 1024);
    let mut tmp_guard = TempFileGuard::new(tmp.clone());
    let mut writer = BufWriter::with_capacity(256 * 1024, tmp_file);

    let mut body = req.into_body();
    let mut written: usize = 0;
    while let Some(frame_res) = body.frame().await {
        let frame = match frame_res {
            Ok(f) => f,
            Err(_) => return Err(err(StatusCode::BAD_REQUEST, "upload-failed")),
        };
        if let Some(chunk) = frame.data_ref() {
            written = written.saturating_add(chunk.len());
            if written > limit {
                return Err(err(StatusCode::PAYLOAD_TOO_LARGE, "file-too-large"));
            }
            if writer.write_all(chunk).await.is_err() {
                return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"));
            }
        }
    }
    if writer.flush().await.is_err() || writer.get_ref().sync_all().await.is_err() {
        return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"));
    }
    drop(writer);

    // Atomic commit under GROUP_DB_LOCK -> state.db(): re-validate metadata,
    // swap blob with backup-and-restore on DB failure, and fsync user_files_dir.
    let state_for_commit = state.clone();
    let tmp_for_commit = tmp.clone();
    let commit_res = tokio::task::spawn_blocking(move || {
        let _group_guard = sync_store::lock_group_store();
        let db = state_for_commit.db();
        let existing = validate_upload_target(
            &db,
            &file_id,
            group_id_header.as_deref(),
            encrypt_key_id.as_deref(),
        )?;

        let dest = state_for_commit.config.user_file_path(&file_id);
        let bak = state_for_commit
            .config
            .user_files_dir
            .join(format!(".{file_id}.blob.bak-{}", Uuid::new_v4()));
        let mut backed_up = false;
        if dest.exists() {
            std::fs::rename(&dest, &bak)
                .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;
            backed_up = true;
        }
        if std::fs::rename(&tmp_for_commit, &dest).is_err() {
            if backed_up {
                let _ = std::fs::rename(&bak, &dest);
            }
            return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"));
        }
        if sync_store::fsync_dir(&state_for_commit.config.user_files_dir).is_err() {
            if backed_up {
                let _ = std::fs::rename(&bak, &dest);
            } else {
                let _ = std::fs::remove_file(&dest);
            }
            let _ = sync_store::fsync_dir(&state_for_commit.config.user_files_dir);
            return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"));
        }

        let group_id = group_id_header
            .clone()
            .or_else(|| existing.as_ref().and_then(|f| f.group_id.clone()))
            .or_else(|| Some(Uuid::new_v4().to_string()));
        let record = BudgetFile {
            id: file_id,
            group_id: group_id.clone(),
            name,
            owner: ADMIN_USER_ID.to_string(),
            encrypt_key_id,
            encrypt_meta,
            encrypt_salt: None,
            encrypt_test: None,
            sync_version,
            deleted: false,
        };
        if db.upsert_file(&record).is_err() {
            if backed_up {
                let _ = std::fs::rename(&bak, &dest);
            } else {
                let _ = std::fs::remove_file(&dest);
            }
            let _ = sync_store::fsync_dir(&state_for_commit.config.user_files_dir);
            return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"));
        }
        if backed_up {
            let _ = std::fs::remove_file(&bak);
            let _ = sync_store::fsync_dir(&state_for_commit.config.user_files_dir);
        }
        Ok(group_id)
    })
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;

    match commit_res {
        Ok(group_id) => {
            tmp_guard.disarm();
            Ok(Json(json!({ "status": "ok", "groupId": group_id })))
        }
        Err(e) => Err(e),
    }
}

fn validate_upload_target(
    db: &crate::account_db::AccountDb,
    file_id: &str,
    group_id_header: Option<&str>,
    encrypt_key_id: Option<&str>,
) -> Result<Option<BudgetFile>, (StatusCode, Json<ErrorBody>)> {
    let existing = db
        .get_file(file_id)
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;
    if let Some(existing) = &existing {
        if existing.deleted {
            return Err(err(StatusCode::BAD_REQUEST, "file-not-found"));
        }
        if existing.group_id.is_some() && group_id_header != existing.group_id.as_deref() {
            return Err(err(StatusCode::BAD_REQUEST, "file-has-reset"));
        }
        if encrypt_key_id != existing.encrypt_key_id.as_deref() {
            return Err(err(StatusCode::BAD_REQUEST, "file-has-new-key"));
        }
    }
    // Reject client-supplied group_id already owned by a different budget file.
    if let Some(g) = group_id_header {
        if let Some(owner_file) = db
            .get_file_by_group(g)
            .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?
        {
            if owner_file.id != file_id {
                return Err(err(StatusCode::BAD_REQUEST, "invalid-groupId"));
            }
        }
    }
    Ok(existing)
}

/// Minimal `%XX` URL decoding matching JS `decodeURIComponent` (`+` stays
/// literal `+`, and both escape chars must be ASCII hex digits so `%+1` is
/// rejected). Returns `None` on malformed escapes or invalid UTF-8.
fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                if i + 2 >= bytes.len()
                    || !bytes[i + 1].is_ascii_hexdigit()
                    || !bytes[i + 2].is_ascii_hexdigit()
                {
                    return None;
                }
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
                let byte = u8::from_str_radix(hex, 16).ok()?;
                out.push(byte);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

// -- sync: M1 --------------------------------------------------------
const MAX_SYNC_BYTES: usize = 20 * 1024 * 1024;
const MAX_SYNC_ENCRYPTED_BYTES: usize = 50 * 1024 * 1024;

fn plain_text(status: StatusCode, text: &'static str) -> Response {
    (status, text).into_response()
}

#[derive(Deserialize)]
struct EncryptMeta<'a> {
    #[serde(rename = "keyId")]
    key_id: Option<&'a str>,
}

fn extract_encrypt_key_id(meta: &str) -> Option<&str> {
    serde_json::from_str::<EncryptMeta<'_>>(meta)
        .ok()
        .and_then(|m| m.key_id)
}

/// Upstream `validateSyncedFile` (validation.ts).
fn validate_synced_file(
    file: &BudgetFile,
    group_id: Option<&str>,
    key_id: Option<&str>,
) -> Option<&'static str> {
    let version_ok = file
        .sync_version
        .as_deref()
        .and_then(|v| v.parse::<i64>().ok())
        .map(|v| v >= 2)
        .unwrap_or(false);
    if !version_ok {
        return Some("file-old-version");
    }
    if file.group_id.is_none() {
        return Some("file-needs-upload");
    }
    let uploaded_key_id = file.encrypt_meta.as_deref().and_then(extract_encrypt_key_id);
    if uploaded_key_id != file.encrypt_key_id.as_deref() {
        return Some("file-key-mismatch");
    }
    if group_id != file.group_id.as_deref() {
        return Some("file-has-reset");
    }
    if key_id != file.encrypt_key_id.as_deref() {
        return Some("file-has-new-key");
    }
    None
}

pub async fn sync(State(state): State<App>, headers: HeaderMap, req: Request<Body>) -> Response {
    let user_id = match require_session(&state, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let limit = if content_type.starts_with("application/actual-sync") {
        MAX_SYNC_BYTES
    } else {
        MAX_SYNC_ENCRYPTED_BYTES
    };
    if content_length_exceeds(&headers, limit) {
        return err(StatusCode::PAYLOAD_TOO_LARGE, "file-too-large").into_response();
    }
    let body = match axum::body::to_bytes(req.into_body(), limit).await {
        Ok(b) => b,
        Err(_) => return err(StatusCode::PAYLOAD_TOO_LARGE, "file-too-large").into_response(),
    };
    // Zero-copy decode: `MessageEnvelope.content` slices directly from `body`
    // (`bytes::Bytes`) and frees the wire buffer as soon as `messages` drops.
    let request = match SyncRequest::decode(body) {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("failed to decode SyncRequest: {e}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "status": "error", "reason": "internal-error" })),
            )
                .into_response();
        }
    };
    if request.since.is_empty() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "details": "since-required",
                "reason": "unprocessable-entity",
                "status": "error",
            })),
        )
            .into_response();
    }
    let file_id = request.file_id;
    if file_id.is_empty() || !valid_uuid(&file_id) {
        return plain_text(StatusCode::BAD_REQUEST, "invalid fileId");
    }
    let req_group_id = if request.group_id.is_empty() {
        None
    } else {
        Some(request.group_id)
    };
    let req_key_id = if request.key_id.is_empty() {
        None
    } else {
        Some(request.key_id)
    };
    let messages = request.messages;
    let uploaded_count = messages.len();
    let since = request.since;
    let state_for_sync = state.clone();
    let file_id_for_sync = file_id.clone();

    enum SyncOutcome {
        Ok {
            group_id: String,
            result: sync_store::SyncResult,
        },
        PlainErr(StatusCode, &'static str),
        Internal,
    }

    // Re-validate file + group under GROUP_DB_LOCK -> state.db() so a
    // concurrent `reset-user-file` can never race with an in-flight sync.
    let outcome = match tokio::task::spawn_blocking(move || {
        let mut group_guard = sync_store::lock_group_store();
        let file = {
            let db = state_for_sync.db();
            match db.get_file(&file_id_for_sync) {
                Ok(Some(f)) if !f.deleted => f,
                Ok(_) => return SyncOutcome::PlainErr(StatusCode::BAD_REQUEST, "file-not-found"),
                Err(e) => {
                    tracing::error!("get_file failed: {e}");
                    return SyncOutcome::Internal;
                }
            }
        };
        if file.owner != user_id && user_id != ADMIN_USER_ID {
            return SyncOutcome::PlainErr(StatusCode::FORBIDDEN, "file-access-not-allowed");
        }
        if let Some(reason) =
            validate_synced_file(&file, req_group_id.as_deref(), req_key_id.as_deref())
        {
            return SyncOutcome::PlainErr(StatusCode::BAD_REQUEST, reason);
        }
        let group_id = file.group_id.unwrap_or_default();
        let sync_res = group_guard.sync_group(
            &state_for_sync.config.user_files_dir,
            &group_id,
            &messages,
            &since,
        );
        // Drop incoming zero-copy envelope slices immediately before encoding reply.
        drop(messages);
        match sync_res {
            Ok(result) => SyncOutcome::Ok { group_id, result },
            Err(SyncError::InvalidTimestamp) => {
                SyncOutcome::PlainErr(StatusCode::BAD_REQUEST, "invalid-timestamp")
            }
            Err(SyncError::ClockDrift) => {
                SyncOutcome::PlainErr(StatusCode::BAD_REQUEST, "clock-drift")
            }
            Err(SyncError::InvalidGroupId) => {
                SyncOutcome::PlainErr(StatusCode::BAD_REQUEST, "invalid groupId")
            }
            Err(e) => {
                tracing::error!("sync failed: {e}");
                SyncOutcome::Internal
            }
        }
    })
    .await
    {
        Ok(o) => o,
        Err(e) => {
            tracing::error!("sync task join failed: {e}");
            return err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error").into_response();
        }
    };

    match outcome {
        SyncOutcome::Ok { group_id, result } => {
            let merkle_bytes = result.merkle_json.len();
            let merkle_hash = result.merkle_hash;
            let returned_count = result.messages.len();
            tracing::debug!(
                "sync merkle file={} group={} merkle={}",
                file_id,
                group_id,
                result.merkle_json
            );
            let response = SyncResponse {
                messages: result.messages,
                merkle: result.merkle_json,
            };
            let bytes = response.encode_to_vec();
            let mut res = Response::new(axum::body::Body::from(bytes));
            res.headers_mut().insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static("application/actual-sync"),
            );
            res.headers_mut().insert(
                "X-ACTUAL-SYNC-METHOD",
                header::HeaderValue::from_static("simple"),
            );
            tracing::info!(
                "sync file={} group={} uploaded={} returned={} merkle_hash={:?} merkle_bytes={}",
                file_id,
                group_id,
                uploaded_count,
                returned_count,
                merkle_hash,
                merkle_bytes
            );
            res
        }
        SyncOutcome::PlainErr(status, msg) => plain_text(status, msg),
        SyncOutcome::Internal => err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error").into_response(),
    }
}

// -- sync: M2 file management ----------------------------------------

#[derive(Deserialize)]
pub struct FileIdBody {
    /// M2.3: the official client posts `{ token, fileId }` with no
    /// header (cloud-storage.ts), so the body token is accepted
    /// (validated) as well as the header.
    token: Option<String>,
    #[serde(rename = "fileId")]
    file_id: Option<String>,
}

/// Look a file up by id from a JSON body, upstream-style:
/// missing/invalid id → 400 `file-not-found`; unknown or deleted
/// file → 400 `file-not-found`. Returns the file on success.
fn file_from_body(
    state: &App,
    body: &FileIdBody,
) -> Result<BudgetFile, (StatusCode, Json<ErrorBody>)> {
    let Some(id) = body.file_id.as_deref().filter(|s| valid_uuid(s)) else {
        return Err(err(StatusCode::BAD_REQUEST, "file-not-found"));
    };
    match state.db().get_file(id) {
        Ok(Some(f)) if !f.deleted => Ok(f),
        Ok(_) => Err(err(StatusCode::BAD_REQUEST, "file-not-found")),
        Err(_) => Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error")),
    }
}

fn require_file_owner(
    file: &BudgetFile,
    user_id: &str,
) -> Result<(), (StatusCode, Json<ErrorBody>)> {
    if file.owner == user_id || user_id == ADMIN_USER_ID {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "file-access-not-allowed"))
    }
}

fn require_file_access(
    file: &BudgetFile,
    user_id: &str,
) -> Result<(), (StatusCode, Json<ErrorBody>)> {
    // Single-user relay: access == ownership (no shared users).
    require_file_owner(file, user_id)
}

fn ok_response() -> Json<serde_json::Value> {
    Json(json!({ "status": "ok" }))
}

pub async fn get_user_file_info(
    State(state): State<App>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let user_id = require_session(&state, &headers)?;
    let file_id = file_id_header(&headers).map_err(|r| {
        let _ = r;
        err(StatusCode::BAD_REQUEST, "file-not-found")
    })?;
    let file = match state.db().get_file(&file_id) {
        Ok(Some(f)) if !f.deleted => f,
        Ok(_) => return Err(err(StatusCode::BAD_REQUEST, "file-not-found")),
        Err(_) => return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error")),
    };
    require_file_access(&file, &user_id)?;
    let encrypt_meta = file
        .encrypt_meta
        .as_deref()
        .and_then(|m| serde_json::from_str::<serde_json::Value>(m).ok());
    Ok(Json(json!({
        "status": "ok",
        "data": {
            "deleted": if file.deleted { 1 } else { 0 },
            "fileId": file.id,
            "groupId": file.group_id,
            "name": file.name,
            "encryptMeta": encrypt_meta,
            "usersWithAccess": [{ "userId": file.owner, "owner": true }],
        },
    })))
}

#[derive(Deserialize)]
pub struct UpdateFilenameBody {
    /// M2.3: the official client posts `{ token, fileId, name }`
    /// (preferences/app.ts) with no header.
    token: Option<String>,
    #[serde(rename = "fileId")]
    file_id: Option<String>,
    name: Option<String>,
}

pub async fn update_user_filename(
    State(state): State<App>,
    headers: HeaderMap,
    Json(body): Json<UpdateFilenameBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let user_id =
        require_session_with_body_token(&state, &headers, body.token.as_deref())?;
    let file = file_from_body(&state, &FileIdBody { token: None, file_id: body.file_id })?;
    require_file_access(&file, &user_id)?;
    let Some(name) = body.name.filter(|n| !n.trim().is_empty()) else {
        return Err(err(StatusCode::BAD_REQUEST, "invalid-name"));
    };
    state
        .db()
        .rename_file(&file.id, &name)
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;
    Ok(ok_response())
}

pub async fn delete_user_file(
    State(state): State<App>,
    headers: HeaderMap,
    Json(body): Json<FileIdBody>,
) -> Response {
    // Returns `Response` (not the usual tuple) so the 422 case can
    // carry upstream's exact body, including `details`.
    // M2.3: the official client posts `{ token, fileId }` with no
    // header (cloud-storage.ts `removeFile`), so the body token is
    // accepted (validated) as well as the header.
    let user_id = match require_session_with_body_token(&state, &headers, body.token.as_deref()) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    if body.file_id.is_none() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "details": "fileId-required",
                "reason": "unprocessable-entity",
                "status": "error",
            })),
        )
            .into_response();
    }
    // M2.4: an unknown, invalid or already-deleted fileId returns
    // HTTP 400 with the plain-text body `file-not-found` (not
    // JSON), Actuali maps to `fileNotFound` only on that exact
    // plain-text body, and upstream sends exactly that
    // (app-sync.ts via `verifyFileExists`). A missing fileId
    // (above) keeps the 422 JSON. `file_from_body` cannot be used
    // here because it returns the JSON error shape.
    let Some(id) = body.file_id.as_deref().filter(|s| valid_uuid(s)) else {
        return plain_text(StatusCode::BAD_REQUEST, "file-not-found");
    };
    let file = match state.db().get_file(id) {
        Ok(Some(f)) if !f.deleted => f,
        Ok(_) => return plain_text(StatusCode::BAD_REQUEST, "file-not-found"),
        Err(_) => {
            return err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error").into_response();
        }
    };
    if let Err(e) = require_file_owner(&file, &user_id) {
        return e.into_response();
    }
    if let Err(e) = state.db().mark_file_deleted(&file.id) {
        let _ = e;
        return err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error").into_response();
    }
    ok_response().into_response()
}

pub async fn reset_user_file(
    State(state): State<App>,
    headers: HeaderMap,
    Json(body): Json<FileIdBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let user_id =
        require_session_with_body_token(&state, &headers, body.token.as_deref())?;
    let Some(file_id) = body.file_id.filter(|s| valid_uuid(s)) else {
        return Err(err(StatusCode::BAD_REQUEST, "file-not-found"));
    };
    // Coordinate group DB deletion + clearing `group_id` under GROUP_DB_LOCK ->
    // state.db(): deletes group DB FIRST so a failure keeps `group_id` intact
    // for retry, and prevents an in-flight `sync` from resurrecting the DB.
    let state_for_reset = state.clone();
    tokio::task::spawn_blocking(move || {
        let mut group_guard = sync_store::lock_group_store();
        let file = {
            let db = state_for_reset.db();
            match db.get_file(&file_id) {
                Ok(Some(f)) if !f.deleted => f,
                Ok(_) => return Err(err(StatusCode::BAD_REQUEST, "file-not-found")),
                Err(_) => return Err(err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error")),
            }
        };
        require_file_owner(&file, &user_id)?;
        if let Some(group) = file.group_id.as_deref() {
            group_guard
                .reset_group(&state_for_reset.config.user_files_dir, group)
                .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;
        }
        state_for_reset
            .db()
            .clear_file_group(&file.id)
            .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;
        Ok(())
    })
    .await
    .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))??;
    Ok(ok_response())
}

pub async fn user_get_key(
    State(state): State<App>,
    headers: HeaderMap,
    Json(body): Json<FileIdBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    // M2.3: the official client posts `{ token, fileId }` with no
    // header (cloud-storage.ts `checkKey`, encryption/app.ts), so
    // the body token is accepted (validated) as well as the header.
    let user_id =
        require_session_with_body_token(&state, &headers, body.token.as_deref())?;
    let file = file_from_body(&state, &body)?;
    require_file_access(&file, &user_id)?;
    Ok(Json(json!({
        "status": "ok",
        "data": {
            "id": file.encrypt_key_id,
            "salt": file.encrypt_salt,
            "test": file.encrypt_test,
        },
    })))
}

#[derive(Deserialize)]
pub struct CreateKeyBody {
    /// M2.3: the official client posts `{ token, fileId, keyId,
    /// keySalt, testContent }` with no header (cloud-storage.ts
    /// `resetSyncState`), so the body token is accepted (validated)
    /// as well as the header.
    token: Option<String>,
    #[serde(rename = "fileId")]
    file_id: Option<String>,
    #[serde(rename = "keyId")]
    key_id: Option<String>,
    #[serde(rename = "keySalt")]
    key_salt: Option<String>,
    #[serde(rename = "testContent")]
    test_content: Option<String>,
}

pub async fn user_create_key(
    State(state): State<App>,
    headers: HeaderMap,
    Json(body): Json<CreateKeyBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    let user_id =
        require_session_with_body_token(&state, &headers, body.token.as_deref())?;
    let file = file_from_body(
        &state,
        &FileIdBody {
            token: None,
            file_id: body.file_id,
        },
    )?;
    require_file_owner(&file, &user_id)?;
    let Some(key_id) = body.key_id.filter(|k| !k.is_empty()) else {
        return Err(err(StatusCode::BAD_REQUEST, "invalid-key"));
    };
    state
        .db()
        .set_file_key(&file.id, Some(&key_id), body.key_salt.as_deref(), body.test_content.as_deref())
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "internal-error"))?;
    Ok(ok_response())
}
