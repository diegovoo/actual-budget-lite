# AGENTS.md — Actual Budget Lite (`actual-relay`)

Single-user, sync-only Rust replacement for Actual Budget's Node sync server, built to run 24/7 on a Raspberry Pi Zero W (ARMv6, 512 MB RAM, ~4 MB RSS idle). Official web client (pinned `26.12.0`) and mobile apps (e.g. Actuali) work unchanged; all budgeting and E2EE logic stays in the clients.

## Scope & Deliberate Non-Goals

- **In scope:** Protobuf CRDT/Merkle sync, opaque E2EE envelope pass-through, budget file CRUD/reset/key metadata, single-user Argon2id password auth + sessions, static serving of the official web client with serve-time notices for unsupported UI surfaces, daily backups.
- **Out of scope (never add):** Bank sync (GoCardless, SimpleFIN, Pluggy.ai, Akahu, Enable Banking), API keys (only read-only empty-list stub `GET /api-keys`), OpenID, multi-user accounts, server-side budgeting logic.

## Architecture

Single-threaded Tokio runtime (`current_thread`) + Axum 0.8 + bundled SQLite (`rusqlite`) + `prost` protobuf. CPU/disk-heavy operations (Argon2id, group sync) run via `spawn_blocking`; budget blob uploads/downloads stream directly to/from disk to stay under `MemoryMax=128M`. `SIGTERM`/`SIGINT` triggers graceful shutdown followed by `PRAGMA wal_checkpoint(TRUNCATE)` on `account.sqlite`.

```
src/
├── main.rs         Entry point, Tokio current_thread runtime, TcpListener bind
├── lib.rs          Router, NormalizePath (trailing-slash trim BEFORE matching),
│                   COOP/COEP/CSP headers, API 404 fallback, serve-time index.html/sw.js transforms
├── config.rs       CLI flags / ACTUAL_* env vars, upload limits (20 MB plain / 50 MB encrypted)
├── state.rs        AppState: Config, Mutex<AccountDb>, RateLimiter
├── account_db.rs   account.sqlite (WAL + synchronous=FULL): auth, sessions, files registry
├── auth.rs         Argon2id hashing/verify, UUIDv4 tokens, bounded per-IP login RateLimiter
├── crdt.rs         MurmurHash3 x86-32, HLC Timestamp, trinary Merkle TrieNode (diff/prune)
├── proto.rs        prost-build include from proto/sync.proto (no proto package -> _.rs)
├── sync_store.rs   Per-group group-<groupId>.sqlite (WAL + synchronous=NORMAL, IMMEDIATE tx)
└── handlers.rs     HTTP handlers, dual body/header session auth, /relay info page, /relay-notice.js
```

### On-Disk Data Layout (`ACTUAL_DATA_DIR`, default `/data`)

```
/data/
├── server-files/account.sqlite     Password hash, sessions, budget file metadata
├── user-files/<file-id>.blob       Opaque budget snapshots (atomic temp+fsync+rename)
├── user-files/group-<id>.sqlite    Per-group messages_binary (raw envelopes) + messages_merkles
└── backups/                        Daily .tar.gz + .sha256 archives (7 kept)
```

## Critical Protocol Invariants (Do Not Break)

1. **Signed 32-bit Merkle hashes (`src/crdt.rs`):** `murmur3_x86_32` is cast to `i32` for XORing to match JS bitwise int32 semantics. Breaking this causes infinite `fullSync` loops. Verified against `@actual-app/crdt 3.1.4` oracle vectors in `tests/fixtures/vectors.json` and base64 fixtures in `tests/sync.rs`.
2. **Opaque E2EE envelopes (`src/sync_store.rs`):** Store and return `MessageEnvelope.content` verbatim—never decode/re-encode ciphertext.
3. **Sync order & atomicity (`src/sync_store.rs`):** Inside one `IMMEDIATE` transaction, `SELECT` messages with `timestamp > since` *before* `INSERT OR IGNORE` of incoming messages (never echo uploads back), reject invalid timestamps or >5 min future drift (`clock-drift`) atomically, then `prune(2)` and persist the Merkle trie.
4. **Client wire quirks (`src/handlers.rs`, `src/lib.rs`):**
   - `GET /info` must report `build.version` = pinned Actual client version (`26.12.0`), not crate version (Actuali gates features on it); crate version goes in `relayVersion` and `/health`.
   - `active` in login methods must be JSON integer `1`, not boolean `true` (Actuali Swift `Int?` decoder).
   - Several `POST` routes (`user-get-key`, `user-create-key`, `reset-user-file`, `delete-user-file`, `update-user-filename`, `change-password`, `server-prefs`, bank-sync status stubs) accept the session token from JSON body *or* `X-Actual-Token` header.
   - `401` responses include `"details": "token-not-found"` so clients clear expired tokens.
   - `POST /sync/delete-user-file` returns plain-text `400 file-not-found` for unknown/deleted files (Actuali requirement).
   - `X-Actual-Name` uses JS `decodeURIComponent` semantics (`+` stays literal `+`).
   - All responses carry COOP (`same-origin`), COEP (`require-corp`), and CSP so the web client's `SharedArrayBuffer` SQLite worker starts.
   - Unknown routes under any upstream API segment return JSON 404 (never SPA `index.html`). Trailing-slash normalization wraps the router externally (`build_service`).
5. **Serve-time UI notices & SW bypass (`src/lib.rs`, `src/handlers.rs`):** `web/` on disk is never modified. `index.html` gets `<script src="/relay-notice.js" defer>` injected, and `sw.js` gets its precache revision suffixed (`-relay4`), immediate activation, and Workbox `NavigationRoute` denylist entries for `/relay` + `/importer` (plus `--sw-bypass-prefix` / `ACTUAL_SW_BYPASS_PREFIXES`) so same-origin companion apps are never hijacked. Hashed `/static/` and `/kcab/` bundles get immutable `Cache-Control`. Bank-sync `POST /*/status` stubs return `configured: false`. All transforms fail safe if upstream markup changes.

## Build, Test & Packaging

Requires `protoc` (`protobuf-compiler` or `PROTOC=/path/to/protoc`).

```sh
cargo test                                    # unit + API + sync tests (skips web/ checks if absent)
cargo clippy --all-targets -- -D warnings     # must pass with zero warnings
./build.sh                                    # native build -> dist/
TARGET=arm-unknown-linux-gnueabihf ./build.sh # Pi Zero W cross-build (cargo-zigbuild, glibc 2.31 pin)
./scripts/fetch-web-client.sh                 # optional: build pinned 26.12.0 web client -> ./web
sh e2e/install-rollback-test.sh               # tests install.sh + rollback in temp dirs
```

GitHub Actions: `.github/workflows/ci.yml` runs tests + clippy; `.github/workflows/release.yml` builds `x86_64`, `aarch64`, and `armv6` tarballs on `v*` tags.

## Typical Deployment (e.g. Raspberry Pi Zero W)

- **Install dir:** `/opt/actual-relay` (`actual-relay`, `backup.sh`, `web/`, and `.prev` rollback copies).
- **Units:** `actual-relay.service` (binds `127.0.0.1:5006`, waits on `systemd-time-wait-sync.service` because small boards lack an RTC), `actual-relay-backup.timer` (daily 03:00).
- **Access:** Tailscale Serve (`https://<your-host>.ts.net` -> `http://127.0.0.1:5006`) or another HTTPS reverse proxy you control; never expose port 5006 publicly.
- **Restore rule:** Always stop `actual-relay` and delete `*.sqlite-wal` / `*.sqlite-shm` sidecars before extracting a verified `.tar.gz` into `/data`, or SQLite will replay stale WAL writes over the restored DB.
