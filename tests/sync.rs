//! End-to-end tests for M1 sync (`POST /sync/sync`) and the M2
//! file-management endpoints, run on the host (no Pi, no network).
//! Uses axum's in-process `oneshot` transport and prost-encoded
//! `SyncRequest`s, exactly like a real client would send.
//!
//! All budgets here are fresh test budgets (random blobs); no real
//! budget data, no home-server access. LWW conflict resolution is
//! the *client's* job (upstream `loot-core`): the relay stores
//! every envelope and returns them in timestamp order, and the
//! test asserts that, it does not implement LWW server-side.

use actual_relay::build_service;
use actual_relay::config::Config;
use actual_relay::crdt::{Timestamp, TrieNode};
use actual_relay::proto::sync::{Message, MessageEnvelope, SyncRequest, SyncResponse};
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use prost::Message as ProstMessage;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use tower::ServiceExt;

/// The service under test: the router wrapped in the trailing-slash
/// normalisation layer, exactly as served in production (see lib.rs
/// `build_service`).
type TestService = tower_http::normalize_path::NormalizePath<axum::Router>;

static COUNTER: AtomicU64 = AtomicU64::new(0);

const PASSWORD: &str = "correct horse battery staple";
const FILE_ID: &str = "11111111-2222-3333-4444-555555555555";
const ZERO: &str = "1970-01-01T00:00:00.000Z-0000-0000000000000000";
const T1: &str = "2026-12-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA";
const T2: &str = "2026-12-08T10:00:00.000Z-0001-AAAAAAAAAAAAAAAA";
const T3: &str = "2026-12-08T10:01:30.500Z-0002-BBBBBBBBBBBBBBBB";
const T4: &str = "2026-12-08T11:30:00.000Z-00FF-0123456789ABCDEF";

fn test_app() -> TestService {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let base = std::env::temp_dir().join(format!(
        "actual-relay-sync-test-{}-{n}-{nanos}",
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
    let state = actual_relay::state::AppState::new(config).unwrap();
    build_service(state)
}

async fn call_json(app: &TestService, req: Request<Body>) -> (StatusCode, Value) {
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

async fn call_raw(app: &TestService, req: Request<Body>) -> (StatusCode, HeaderMap, Bytes) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, headers, bytes)
}

fn json_req(method: &str, uri: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&body).unwrap()))
        .unwrap()
}

fn authed_json(method: &str, uri: &str, token: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header("x-actual-token", token)
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&body).unwrap()))
        .unwrap()
}

async fn bootstrap_and_login(app: &TestService) -> String {
    let (status, body) = call_json(
        app,
        json_req("POST", "/account/bootstrap", serde_json::json!({"password": PASSWORD})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call_json(
        app,
        json_req("POST", "/account/login", serde_json::json!({"password": PASSWORD})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["data"]["token"].as_str().unwrap().to_string()
}

/// Upload a test budget blob; returns the minted group id.
async fn upload_file(
    app: &TestService,
    token: &str,
    file_id: &str,
    name: &str,
    format: &str,
    encrypt_meta: Option<&str>,
    group_id: Option<&str>,
) -> String {
    let mut req = Request::builder()
        .method("POST")
        .uri("/sync/upload-user-file")
        .header("x-actual-token", token)
        .header("x-actual-name", name)
        .header("x-actual-file-id", file_id)
        .header("x-actual-format", format);
    if let Some(meta) = encrypt_meta {
        req = req.header("x-actual-encrypt-meta", meta);
    }
    if let Some(g) = group_id {
        req = req.header("x-actual-group-id", g);
    }
    let req = req.body(Body::from(b"fake-test-budget-sqlite-bytes".to_vec())).unwrap();
    let (status, body) = call_json(app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["groupId"].as_str().unwrap().to_string()
}

fn message_bytes(dataset: &str, row: &str, column: &str, value: &str) -> Vec<u8> {
    Message {
        dataset: dataset.to_string(),
        row: row.to_string(),
        column: column.to_string(),
        value: value.to_string(),
    }
    .encode_to_vec()
}

fn envelope(ts: &str, content: Vec<u8>, encrypted: bool) -> MessageEnvelope {
    MessageEnvelope {
        timestamp: ts.to_string(),
        is_encrypted: encrypted,
        content: Bytes::from(content),
    }
}

async fn do_sync(
    app: &TestService,
    token: &str,
    req: &SyncRequest,
) -> (StatusCode, HeaderMap, Bytes) {
    let body = req.encode_to_vec();
    let request = Request::builder()
        .method("POST")
        .uri("/sync/sync")
        .header("x-actual-token", token)
        .header("content-type", "application/actual-sync")
        .body(Body::from(body))
        .unwrap();
    call_raw(app, request).await
}

fn sync_request(
    file_id: &str,
    group_id: &str,
    key_id: &str,
    since: &str,
    messages: Vec<MessageEnvelope>,
) -> SyncRequest {
    SyncRequest {
        messages,
        file_id: file_id.to_string(),
        group_id: group_id.to_string(),
        key_id: key_id.to_string(),
        since: since.to_string(),
    }
}

fn decode_response(bytes: &[u8]) -> SyncResponse {
    SyncResponse::decode(bytes).expect("SyncResponse must decode")
}

// ---------------------------------------------------------------------

// Node-oracle fixtures, base64-embedded so the tests run from a
// fresh clone with no binary files in the repo. Decoded bytes are
// exactly what @actual-app/crdt 3.1.4 (Node) produced for the
// request/response asserted in `proto_round_trip_against_node_oracle`.
const SYNC_REQUEST_B64: &str = concat!(
    "CncKLjIwMjYtMTItMDhUMTA6MDA6MDAuMDAwWi0wMDAwLUFBQUFBQUFBQUFBQUFBQUEaRQoMdHJh",
    "bnNhY3Rpb25zEiQxMTExMTExMS0xMTExLTExMTEtMTExMS0xMTExMTExMTExMTEaBmFtb3VudCIH",
    "TjoxMjM0NQo6Ci4yMDI2LTEyLTA4VDEwOjAwOjAwLjAwMFotMDAwMS1BQUFBQUFBQUFBQUFBQUFB",
    "EAEaBt6tvu8AERIkMTExMTExMTEtMTExMS0xMTExLTExMTEtMTExMTExMTExMTExGiQyMjIyMjIy",
    "Mi0yMjIyLTIyMjItMjIyMi0yMjIyMjIyMjIyMjIyLjE5NzAtMDEtMDFUMDA6MDA6MDAuMDAwWi0w",
    "MDAwLTAwMDAwMDAwMDAwMDAwMDA=",
);
const SYNC_RESPONSE_B64: &str = concat!(
    "CncKLjIwMjYtMTItMDhUMTA6MDA6MDAuMDAwWi0wMDAwLUFBQUFBQUFBQUFBQUFBQUEaRQoMdHJh",
    "bnNhY3Rpb25zEiQxMTExMTExMS0xMTExLTExMTEtMTExMS0xMTExMTExMTExMTEaBmFtb3VudCIH",
    "TjoxMjM0NRK3B3siMSI6eyIxIjp7IjIiOnsiMiI6eyIyIjp7IjEiOnsiMSI6eyIyIjp7IjEiOnsi",
    "MCI6eyIwIjp7IjIiOnsiMCI6eyIwIjp7IjAiOnsiMiI6eyJoYXNoIjotMTQ1NjQzMDQzOX0sImhh",
    "c2giOi0xNDU2NDMwNDM5fSwiaGFzaCI6LTE0NTY0MzA0Mzl9LCJoYXNoIjotMTQ1NjQzMDQzOX0s",
    "Imhhc2giOi0xNDU2NDMwNDM5fSwiaGFzaCI6LTE0NTY0MzA0Mzl9LCJoYXNoIjotMTQ1NjQzMDQz",
    "OX0sImhhc2giOi0xNDU2NDMwNDM5fSwiaGFzaCI6LTE0NTY0MzA0Mzl9LCJoYXNoIjotMTQ1NjQz",
    "MDQzOX0sImhhc2giOi0xNDU2NDMwNDM5fSwiaGFzaCI6LTE0NTY0MzA0Mzl9LCJoYXNoIjotMTQ1",
    "NjQzMDQzOX0sImhhc2giOi0xNDU2NDMwNDM5fSwiaGFzaCI6LTE0NTY0MzA0Mzl9LCJoYXNoIjot",
    "MTQ1NjQzMDQzOX0sIjIiOnsiMCI6eyIwIjp7IjIiOnsiMSI6eyIwIjp7IjAiOnsiMSI6eyIwIjp7",
    "IjEiOnsiMSI6eyIwIjp7IjAiOnsiMiI6eyIyIjp7IjAiOnsiaGFzaCI6NTkwMDA3NzM5fSwiMSI6",
    "eyJoYXNoIjotMTg3MjM2NTI4Nn0sImhhc2giOi0xMjg2NjU0ODE1fSwiaGFzaCI6LTEyODY2NTQ4",
    "MTV9LCJoYXNoIjotMTI4NjY1NDgxNX0sImhhc2giOi0xMjg2NjU0ODE1fSwiMSI6eyIxIjp7IjAi",
    "OnsiMiI6eyIwIjp7Imhhc2giOjExMDA0MTM0NTV9LCJoYXNoIjoxMTAwNDEzNDU1fSwiaGFzaCI6",
    "MTEwMDQxMzQ1NX0sImhhc2giOjExMDA0MTM0NTV9LCJoYXNoIjoxMTAwNDEzNDU1fSwiaGFzaCI6",
    "LTIyMDYwNjgwMn0sImhhc2giOi0yMjA2MDY4MDJ9LCJoYXNoIjotMjIwNjA2ODAyfSwiaGFzaCI6",
    "LTIyMDYwNjgwMn0sImhhc2giOi0yMjA2MDY4MDJ9LCJoYXNoIjotMjIwNjA2ODAyfSwiaGFzaCI6",
    "LTIyMDYwNjgwMn0sImhhc2giOi0yMjA2MDY4MDJ9LCJoYXNoIjotMjIwNjA2ODAyfSwiaGFzaCI6",
    "LTIyMDYwNjgwMn0sImhhc2giOi0yMjA2MDY4MDJ9LCJoYXNoIjoxNTQyMDI0MjQ3fQ==",
);

fn b64_decode(s: &str) -> Vec<u8> {
    fn val(c: u8) -> u32 {
        match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a' + 26) as u32,
            b'0'..=b'9' => (c - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            _ => panic!("invalid base64 byte {c}"),
        }
    }
    let bytes: Vec<u8> = s.bytes().filter(|b| *b != b'=').collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut acc: u32 = 0;
        for (i, &c) in chunk.iter().enumerate() {
            acc |= val(c) << (18 - 6 * i);
        }
        out.push((acc >> 16) as u8);
        if chunk.len() > 2 {
            out.push((acc >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(acc as u8);
        }
    }
    out
}


#[test]
fn proto_round_trip_against_node_oracle() {
    // Fixtures encoded by the real @actual-app/crdt 3.1.4 (Node)
    //, see /tmp/oracle/oracle.mjs and tests/fixtures/vectors.json.
    // The Rust prost types must decode them and re-encode them
    // byte-for-byte: that is the field-number verification.
    let fixture = b64_decode(SYNC_REQUEST_B64);
    let req = SyncRequest::decode(&fixture[..]).expect("fixture must decode");
    assert_eq!(req.file_id, "11111111-1111-1111-1111-111111111111");
    assert_eq!(req.group_id, "22222222-2222-2222-2222-222222222222");
    assert_eq!(req.key_id, "");
    assert_eq!(req.since, ZERO);
    assert_eq!(req.messages.len(), 2);
    assert_eq!(req.messages[0].timestamp, T1);
    assert!(!req.messages[0].is_encrypted);
    let msg = Message::decode(&req.messages[0].content[..]).unwrap();
    assert_eq!(msg.dataset, "transactions");
    assert_eq!(msg.row, "11111111-1111-1111-1111-111111111111");
    assert_eq!(msg.column, "amount");
    assert_eq!(msg.value, "N:12345");
    assert_eq!(req.messages[1].timestamp, T2);
    assert!(req.messages[1].is_encrypted);
    assert_eq!(req.messages[1].content.as_ref(), &[0xde, 0xad, 0xbe, 0xef, 0x00, 0x11]);
    assert_eq!(
        req.encode_to_vec(),
        fixture,
        "re-encoding the Node-encoded request must be byte-identical"
    );

    let resp_fixture = b64_decode(SYNC_RESPONSE_B64);
    let resp = SyncResponse::decode(&resp_fixture[..]).unwrap();
    assert_eq!(resp.messages.len(), 1);
    let merkle: TrieNode = TrieNode::from_json_str(&resp.merkle);
    assert_eq!(merkle.hash, Some(1_542_024_247), "oracle root hash");
    assert_eq!(resp.encode_to_vec(), resp_fixture);
    // Exact string check: the Rust port's pruned trie for the same
    // five timestamps must serialise byte-identically to the JSON
    // string the JS library produced (key order included).
    let five = [
        "2015-04-24T22:23:42.123Z-1000-0123456789ABCDEF",
        "2026-12-08T10:00:00.000Z-0000-AAAAAAAAAAAAAAAA",
        "2026-12-08T10:00:00.000Z-0001-AAAAAAAAAAAAAAAA",
        "2026-12-08T10:01:30.500Z-0002-BBBBBBBBBBBBBBBB",
        "2026-12-08T11:30:00.000Z-00FF-0123456789ABCDEF",
    ];
    let tss: Vec<Timestamp> = five
        .iter()
        .map(|s| Timestamp::parse(s).expect("fixture timestamp"))
        .collect();
    let built = TrieNode::build(&tss).prune(2);
    assert_eq!(built.to_json_string(), resp.merkle);
}

#[tokio::test]
async fn sync_convergence_two_clients() {
    let app = test_app();
    let token = bootstrap_and_login(&app).await;
    let group = upload_file(&app, &token, FILE_ID, "Test%20Budget", "2", None, None).await;

    // Client A uploads two messages; nothing is echoed back.
    let a1 = envelope(T1, message_bytes("transactions", "row-1", "amount", "N:100"), false);
    let a2 = envelope(T2, message_bytes("transactions", "row-2", "amount", "N:200"), false);
    let (status, headers, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "", ZERO, vec![a1.clone(), a2.clone()]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&bytes));
    assert_eq!(headers.get("x-actual-sync-method").unwrap(), "simple");
    assert_eq!(
        headers.get("content-type").unwrap(),
        "application/actual-sync"
    );
    let resp = decode_response(&bytes);
    assert!(resp.messages.is_empty(), "own upload is not echoed back");
    assert!(!resp.merkle.is_empty());

    // Client B syncs with no messages and receives A's two.
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "", ZERO, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let resp = decode_response(&bytes);
    assert_eq!(resp.messages.len(), 2);
    assert_eq!(resp.messages[0].timestamp, T1);
    assert_eq!(resp.messages[1].timestamp, T2);
    assert_eq!(resp.messages[0].content, a1.content);

    // Client B adds a third message; client A fetches it with
    // `since` = its last timestamp.
    let b1 = envelope(T3, message_bytes("transactions", "row-3", "amount", "N:300"), false);
    let (status, _, _) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "", ZERO, vec![b1.clone()]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "", T2, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let resp = decode_response(&bytes);
    assert_eq!(resp.messages.len(), 1);
    assert_eq!(resp.messages[0].timestamp, T3);
    assert_eq!(resp.messages[0].content, b1.content);

    // Both clients now converge: a full sync from zero returns all
    // three messages, in timestamp order, and the Merkle trie
    // matches the Rust port built from the same timestamps.
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "", ZERO, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let resp = decode_response(&bytes);
    assert_eq!(resp.messages.len(), 3);
    let expected = TrieNode::build(&[
        Timestamp::parse(T1).unwrap(),
        Timestamp::parse(T2).unwrap(),
        Timestamp::parse(T3).unwrap(),
    ])
    .prune(2);
    assert_eq!(TrieNode::from_json_str(&resp.merkle), expected);
}

#[tokio::test]
async fn sync_conflicting_edits_both_stored_in_order() {
    let app = test_app();
    let token = bootstrap_and_login(&app).await;
    let group = upload_file(&app, &token, FILE_ID, "Test%20Budget", "2", None, None).await;
    // Two clients edit the same field offline, different values.
    let older = envelope(T1, message_bytes("transactions", "row-1", "amount", "N:100"), false);
    let newer = envelope(T4, message_bytes("transactions", "row-1", "amount", "N:999"), false);
    let (status, _, _) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "", ZERO, vec![newer.clone(), older.clone()]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // The relay stores BOTH (LWW is the client's job) and returns
    // them in timestamp order, so the client can pick the later one.
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "", ZERO, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let resp = decode_response(&bytes);
    assert_eq!(resp.messages.len(), 2);
    assert_eq!(resp.messages[0].timestamp, T1);
    assert_eq!(resp.messages[1].timestamp, T4);
    let msg0 = Message::decode(&resp.messages[0].content[..]).unwrap();
    let msg1 = Message::decode(&resp.messages[1].content[..]).unwrap();
    assert_eq!(msg0.value, "N:100");
    assert_eq!(msg1.value, "N:999");
}

#[tokio::test]
async fn sync_encrypted_envelopes_round_trip_verbatim() {
    let app = test_app();
    let token = bootstrap_and_login(&app).await;
    let group = upload_file(
        &app,
        &token,
        FILE_ID,
        "Test%20Budget",
        "2",
        Some(r#"{"keyId":"key-1"}"#),
        None,
    )
    .await;
    // Fake AES-GCM ciphertext bytes: the relay must never touch them.
    let cipher = vec![0x8f, 0x3a, 0x91, 0x00, 0xff, 0x10, 0x42, 0x77];
    let env = envelope(T1, cipher.clone(), true);
    let (status, _, _) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "key-1", ZERO, vec![env]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "key-1", ZERO, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let resp = decode_response(&bytes);
    assert_eq!(resp.messages.len(), 1);
    assert!(resp.messages[0].is_encrypted);
    assert_eq!(resp.messages[0].content.as_ref(), cipher.as_slice(), "ciphertext must be byte-identical");
}

#[tokio::test]
async fn sync_validation_errors() {
    let app = test_app();
    let token = bootstrap_and_login(&app).await;
    let group = upload_file(&app, &token, FILE_ID, "Test%20Budget", "2", None, None).await;

    // Missing `since` -> 422.
    let req = SyncRequest {
        messages: vec![],
        file_id: FILE_ID.to_string(),
        group_id: group.clone(),
        key_id: String::new(),
        since: String::new(),
    };
    let (status, _, bytes) = do_sync(&app, &token, &req).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{}", String::from_utf8_lossy(&bytes));

    // Unknown file -> 400 file-not-found.
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(
            "99999999-8888-7777-6666-555555555555",
            &group,
            "",
            ZERO,
            vec![],
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(String::from_utf8_lossy(&bytes), "file-not-found");

    // Wrong group -> file-has-reset.
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, "00000000-0000-0000-0000-000000000000", "", ZERO, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(String::from_utf8_lossy(&bytes), "file-has-reset");

    // Wrong key -> file-has-new-key.
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "some-other-key", ZERO, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(String::from_utf8_lossy(&bytes), "file-has-new-key");

    // Invalid timestamp in a message -> 400, and the batch is
    // rolled back (nothing stored).
    let bad = envelope("not-a-timestamp", b"junk".to_vec(), false);
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "", ZERO, vec![bad]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(String::from_utf8_lossy(&bytes), "invalid-timestamp");

    // A timestamp 10 minutes in the future -> clock-drift.
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let future = Timestamp {
        millis: now_ms + 10 * 60 * 1000,
        counter: 0,
        node: "AAAAAAAAAAAAAAAA".to_string(),
    }
    .to_string_canonical();
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "", ZERO, vec![envelope(&future, b"x".to_vec(), false)]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(String::from_utf8_lossy(&bytes), "clock-drift");

    // No auth -> 401.
    let req = sync_request(FILE_ID, &group, "", ZERO, vec![]);
    let request = Request::builder()
        .method("POST")
        .uri("/sync/sync")
        .header("content-type", "application/actual-sync")
        .body(Body::from(req.encode_to_vec()))
        .unwrap();
    let (status, _, _) = call_raw(&app, request).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn sync_old_format_version_rejected() {
    let app = test_app();
    let token = bootstrap_and_login(&app).await;
    // Upload with sync format version 1 (upstream requires >= 2).
    let group = upload_file(&app, &token, FILE_ID, "Test%20Budget", "1", None, None).await;
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "", ZERO, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(String::from_utf8_lossy(&bytes), "file-old-version");
}

#[tokio::test]
async fn sync_reset_flow() {
    let app = test_app();
    let token = bootstrap_and_login(&app).await;
    let group = upload_file(&app, &token, FILE_ID, "Test%20Budget", "2", None, None).await;
    let env = envelope(T1, message_bytes("transactions", "row-1", "amount", "N:100"), false);
    let (status, _, _) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "", ZERO, vec![env]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Reset the file: sync now fails with file-needs-upload.
    let (status, body) = call_json(
        &app,
        authed_json("POST", "/sync/reset-user-file", &token, serde_json::json!({"fileId": FILE_ID})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "", ZERO, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(String::from_utf8_lossy(&bytes), "file-needs-upload");

    // Re-upload the blob without a group header: a fresh group is
    // minted, and sync works again under the new group, while the
    // old group's messages are gone.
    let new_group = upload_file(&app, &token, FILE_ID, "Test%20Budget", "2", None, None).await;
    assert_ne!(new_group, group);
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &new_group, "", ZERO, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(decode_response(&bytes).messages.is_empty());
}

#[tokio::test]
async fn m2_file_management_endpoints() {
    let app = test_app();
    let token = bootstrap_and_login(&app).await;
    let group = upload_file(&app, &token, FILE_ID, "Test%20Budget", "2", None, None).await;

    // get-user-file-info returns the upstream shape.
    let req = Request::builder()
        .method("GET")
        .uri("/sync/get-user-file-info")
        .header("x-actual-token", &token)
        .header("x-actual-file-id", FILE_ID)
        .body(Body::empty())
        .unwrap();
    let (status, body) = call_json(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["fileId"], FILE_ID);
    assert_eq!(body["data"]["groupId"], group);
    assert_eq!(body["data"]["name"], "Test Budget");
    assert_eq!(body["data"]["encryptMeta"], Value::Null);
    assert_eq!(body["data"]["deleted"], 0);

    // Rename.
    let (status, body) = call_json(
        &app,
        authed_json(
            "POST",
            "/sync/update-user-filename",
            &token,
            serde_json::json!({"fileId": FILE_ID, "name": "Renamed Budget"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let req = Request::builder()
        .method("GET")
        .uri("/sync/get-user-file-info")
        .header("x-actual-token", &token)
        .header("x-actual-file-id", FILE_ID)
        .body(Body::empty())
        .unwrap();
    let (_, body) = call_json(&app, req).await;
    assert_eq!(body["data"]["name"], "Renamed Budget");

    // Key endpoints: no key yet -> all null.
    let (status, body) = call_json(
        &app,
        authed_json("POST", "/sync/user-get-key", &token, serde_json::json!({"fileId": FILE_ID})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["id"], Value::Null);
    // Create a key, then read it back.
    let (status, body) = call_json(
        &app,
        authed_json(
            "POST",
            "/sync/user-create-key",
            &token,
            serde_json::json!({"fileId": FILE_ID, "keyId": "key-1", "keySalt": "salt-abc", "testContent": "test-xyz"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call_json(
        &app,
        authed_json("POST", "/sync/user-get-key", &token, serde_json::json!({"fileId": FILE_ID})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["id"], "key-1");
    assert_eq!(body["data"]["salt"], "salt-abc");
    assert_eq!(body["data"]["test"], "test-xyz");

    // Sync now requires the registered key id. First the client
    // must re-upload the file encrypted under the new key, exactly
    // as upstream's client does after `user-create-key`, otherwise
    // the stored blob's key and the registered key disagree and
    // sync is rejected with `file-key-mismatch` (by design: the
    // blob on disk has to actually be encrypted under the new key).
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "key-1", ZERO, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(String::from_utf8_lossy(&bytes), "file-key-mismatch");
    let _ = upload_file(
        &app,
        &token,
        FILE_ID,
        "Renamed%20Budget",
        "2",
        Some(r#"{"keyId":"key-1"}"#),
        Some(&group),
    )
    .await;
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "key-1", ZERO, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&bytes));
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "", ZERO, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(String::from_utf8_lossy(&bytes), "file-has-new-key");

    // Delete: missing fileId -> 422; then delete works, the file
    // shows as deleted in the list, and download/sync fail.
    let (status, body) = call_json(
        &app,
        authed_json("POST", "/sync/delete-user-file", &token, serde_json::json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["details"], "fileId-required");
    let (status, body) = call_json(
        &app,
        authed_json("POST", "/sync/delete-user-file", &token, serde_json::json!({"fileId": FILE_ID})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let req = Request::builder()
        .method("GET")
        .uri("/sync/list-user-files")
        .header("x-actual-token", &token)
        .body(Body::empty())
        .unwrap();
    let (status, body) = call_json(&app, req).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"][0]["deleted"], 1);
    let (status, _, bytes) = do_sync(
        &app,
        &token,
        &sync_request(FILE_ID, &group, "key-1", ZERO, vec![]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(String::from_utf8_lossy(&bytes), "file-not-found");
    // Deleting again fails: the file is already gone.
    let (status, _) = call_json(
        &app,
        authed_json("POST", "/sync/delete-user-file", &token, serde_json::json!({"fileId": FILE_ID})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
