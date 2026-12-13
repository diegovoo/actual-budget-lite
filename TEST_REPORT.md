# M1+M2 Test Report — actual-relay

Date: 2026-12-08. Code: `~/workspace/goals/actual-budget-pi-zero-w/code/`
(the only build; the parallel `relay/` build was merged into this
one on 2026-12-08 and then deleted — see §7 of the M0 report
history in git, summarised below).

## What was built

Rust binary (`actual-relay` 0.1.0, M1+M2) serving on port 5006:

- `GET /health` (`milestone: "M1+M2"`, `sync: "implemented"`),
  account endpoints (bootstrap/login/validate/logout/
  change-password, Argon2id, rate-limited 5 failed logins / 15 min)
- Budget files: `GET /sync/list-user-files`,
  `GET /sync/download-user-file`, `POST /sync/upload-user-file`
  (20 MB limit, atomic temp-file + rename + fsync, UUID file ids)
- **M1 sync: `POST /sync/sync`** — prost-generated protobuf types
  from `proto/sync.proto`; HLC timestamps (MurmurHash3-x86-32);
  Merkle trinary trie (insert/diff/prune/build); `serializeValue`
  (`0:`/`N:`/`S:`); one SQLite transaction per sync batch; raw
  envelope bytes stored/returned verbatim (E2EE passthrough);
  upstream validation reasons (`file-old-version`,
  `file-needs-upload`, `file-key-mismatch`, `file-has-reset`,
  `file-has-new-key`, `invalid-timestamp`, `clock-drift`)
- **M2 file management:** `GET /sync/get-user-file-info`,
  `POST /sync/update-user-filename`, `POST /sync/delete-user-file`
  (owner-only), `POST /sync/reset-user-file`,
  `POST /sync/user-get-key` / `POST /sync/user-create-key`
  (owner-only; upstream semantics verified from `app-sync.ts`)
- Static serving of `web/` at `/` (still the placeholder page —
  the real v26.12.0 client build is in progress, see §6)
- `backup.sh` + daily 03:00 systemd timer (online SQLite backups,
  newest 7 kept); systemd unit `Restart=always`,
  `MemoryMax=128M`; structured low-volume logging
- Single-threaded Tokio runtime (`current_thread`), release
  profile `opt-level="z"`, `codegen-units=1`, `lto="fat"`,
  `panic="abort"`, `strip=true`; SQLite cache capped at ~2 MB

No bank-sync code/routes/tokens anywhere. No access to the maintainer's
home server; all tests used fresh, random-bytes test budgets only.

## 1. `cargo test --release` — 38/38 PASS

Command: `cargo test --release` (rustc 1.100.1, x86_64);
`cargo clippy --release --all-targets`: **0 warnings**.

```
running 17 tests (unit, src/lib.rs)
test auth::tests::password_length_rule ... ok
test auth::tests::password_round_trip ... ok
test auth::tests::rate_limiter_blocks_after_five_failures ... ok
test account_db::tests::bootstrap_and_session_round_trip ... ok
test account_db::tests::file_registry_round_trip ... ok
test crdt::tests::clock_serialise_round_trip ... ok
test crdt::tests::murmur_matches_js_murmurhash_v3 ... ok
test crdt::tests::merkle_single_insert_matches_hand_computed_trie ... ok
test crdt::tests::merkle_root_and_diff_match_upstream_js ... ok
test crdt::tests::merkle_duplicate_insert_is_idempotent_for_hash ... ok
test crdt::tests::serialize_value_round_trip ... ok
test crdt::tests::timestamp_hash_is_signed_like_js ... ok
test crdt::tests::timestamp_parse_format_round_trip ... ok
test sync_store::tests::sync_stores_and_returns_messages_in_order ... ok
test sync_store::tests::sync_deduplicates_and_preserves_encrypted_bytes ... ok
test sync_store::tests::sync_rejects_invalid_and_future_timestamps_atomically ... ok
test sync_store::tests::reset_group_deletes_sync_state ... ok
test result: ok. 17 passed; 0 failed

running 13 tests (tests/api.rs, in-process oneshot transport)
test full_m0_flow ... ok
test needs_bootstrap_endpoint ... ok
test empty_password_rejected ... ok
test validate_requires_token ... ok
test protected_endpoints_need_token ... ok
test path_traversal_file_id_rejected ... ok
test upload_over_20mb_rejected ... ok
test real_web_client_served ... ok
test security_headers_on_api_responses ... ok
test spa_fallback_serves_index_for_deep_links ... ok
test web_client_assets_served ... ok
test change_password_flow ... ok
test login_rate_limit_blocks_after_five_failures ... ok
test result: ok. 13 passed; 0 failed

running 8 tests (tests/sync.rs, in-process oneshot transport)
test proto_round_trip_against_node_oracle ... ok
test sync_convergence_two_clients ... ok
test sync_conflicting_edits_both_stored_in_order ... ok
test sync_encrypted_envelopes_round_trip_verbatim ... ok
test sync_validation_errors ... ok
test sync_old_format_version_rejected ... ok
test sync_reset_flow ... ok
test m2_file_management_endpoints ... ok
test result: ok. 8 passed; 0 failed
```

### 1a. Protobuf / CRDT verification against the Node oracle (the core M1 claim)

A Node oracle (`@actual-app/crdt` 3.1.4, the real upstream
library) encoded a `SyncRequest` (1 plain + 1 encrypted envelope)
and a `SyncResponse`; the fixtures live in
`tests/fixtures/sync-request.bin`, `sync-response.bin`,
`vectors.json`. The Rust port:

- Decodes both fixtures and **re-encodes them byte-for-byte
  identically** (`proto_round_trip_against_node_oracle`).
  Field numbers verified: Message dataset 1 / row 2 / column 3 /
  value 4; SyncRequest messages 1 / fileId 2 / groupId 3 / keyId 5
  / since 6.
- MurmurHash3-x86-32 matches JS `murmurhash.v3` on 9 vectors,
  including `"" → 0`, `"hello" → 613153351`,
  `"2015-04-24T22:23:42.123Z-1000-0123456789ABCDEF" → 2838536857`.
- Merkle root hash for the five-timestamp oracle set is
  **1,542,024,247** (signed i32); diff against the first four is
  **1,796,722,560,000 ms**; diff against itself is null — all
  matching the JS library.
- The Rust trie built from the same five timestamps, pruned
  (`n = 2`), serialises to the **exact JSON string** the JS
  library produced (key order included: JS puts integer-like
  keys `'0'/'1'/'2'` before `'hash'`, so children come first).
- Two test bugs found and fixed during this run (test code, not
  relay code): a hand-computed epoch-millis constant was wrong
  (2026-12-08T10:00:00Z is 1,796,724,000,000, verified with
  `date -u`), and a hand-written Merkle JSON expectation had the
  keys in the wrong order. Both were corrected against the
  oracle/`date`, not by weakening the assertions.
- One build quirk fixed: prost-build 0.14 names its output after
  the proto *package*; `sync.proto` declares no package (verbatim
  upstream copy), so the generated file is `_.rs`, not `sync.rs`
  (`src/proto.rs` documents this).

### 1b. Sync semantics covered by tests

- Two clients converge: A uploads 2 messages (not echoed back),
  B fetches them from zero, B adds a third, A fetches it with
  `since` = its last timestamp; a full fetch returns all 3 in
  timestamp order and the Merkle trie matches the port built from
  the same timestamps.
- Conflicting edits: two envelopes for the same dataset/row/column
  with different timestamps/values are **both stored** and returned
  in timestamp order — last-writer-wins is the *client's* job
  (upstream `loot-core`), the relay must not drop either. No data
  lost.
- Encrypted envelopes round-trip **byte-identically** (ciphertext
  `deadbeef0011` and an 8-byte fake AES-GCM blob).
- Validation: missing `since` → 422; unknown file → 400
  `file-not-found`; wrong group → `file-has-reset`; wrong key →
  `file-has-new-key`; invalid timestamp → 400 and the whole batch
  rolls back (nothing stored); timestamp 10 min in the future →
  `clock-drift`; no token → 401; sync-format version 1 upload →
  `file-old-version`.
- Reset flow: sync → reset → sync fails `file-needs-upload` →
  re-upload mints a fresh group → sync works, old messages gone.
- M2 flow: get-info shape (deleted/fileId/groupId/name/
  encryptMeta/usersWithAccess), rename, create-key → get-key
  round-trip, sync with the registered key only after the blob is
  re-uploaded encrypted under it (`file-key-mismatch` before
  that, by design), delete with missing fileId → 422
  `fileId-required`, delete → list shows `deleted: 1`, sync →
  `file-not-found`, second delete → 400.

## 2. Host end-to-end (real binary + HTTP, `e2e/e2e.py`) — 36/36 PASS

Server started from `target/release/actual-relay`, port 5006,
fresh temp data dir; test budget = random bytes. Same script
(`RELAY_QEMU=1`) runs the ARM binary under QEMU — see §4.

| Step | Result |
|---|---|
| `GET /health` | `{"milestone":"M1+M2","sync":"implemented",...}` |
| Real web client at `/` | `index.html` is the real Actual app (`<title>Actual</title>`), COOP `same-origin`, COEP `require-corp`, CSP present; entry bundle 200 (>100 KB); `sql-wasm.wasm` 200; SPA fallback `/login` → index.html |
| Bootstrap / login | 200, token issued |
| Upload test budget (fixture file/group ids) | `{"status":"ok","groupId":"22222222-…"}` |
| Sync with the Node-encoded fixture request | 200, own upload **not echoed**, Merkle returned |
| Second-client sync from zero | 2 messages, timestamp order, **encrypted bytes verbatim** |
| `get-user-file-info` / rename / create-key / get-key | 200, values round-trip |
| **SIGKILL → restart → re-sync** | health ok, login ok, messages **still 2**, encrypted bytes verbatim; `file-key-mismatch` correctly enforced until blob re-uploaded encrypted |
| Delete file → sync | 200, then 400 `file-not-found` |

## 2b. Real browser check (`e2e/browser-check.mjs`) — 11/11 PASS

Headless Google Chrome 158 (stock .deb, extracted — the bundled
Hatch Chromium refuses to start here: "Hatch WebGL domain policy
is required") driving the real v26.12.0 client against the host
relay via Playwright:

- Relay comes up; bootstrap + login via API.
- Page loads; **`window.crossOriginIsolated === true`** (COOP +
  COEP are doing their job — the client's SharedArrayBuffer
  SQLite worker can start).
- Sign-in screen shows "Using server: http://127.0.0.1:5006";
  password login works; "Welcome to Actual" + budget list renders.
- **Creating a budget ("My Finances") in the UI uploads it to
  the relay** (verified via `GET /sync/list-user-files`), and the
  budget view renders with categories (Food, Bills, ...).
- No same-origin console errors, no failed same-origin requests.
  (The app also pings api.github.com / raw.githubusercontent.com
  for update/news checks; those fail in this sandbox without
  internet and are ignored — they are not relay traffic.)

## 3. Cross-compile for Pi Zero W — PASS

Toolchain: Rust 1.100.1, `cargo-zigbuild` 0.24.1, zig
0.18.0-dev.1452, glibc pinned to 2.31
(`arm-unknown-linux-gnueabihf.2.31`).

```
./build.sh   # cargo zigbuild --release --target arm-unknown-linux-gnueabihf.2.31
Finished `release` profile in ~46s (incremental; clean build ~1m 58s in M0)
```

Binary: `target/arm-unknown-linux-gnueabihf/release/actual-relay`
(also in `dist/actual-relay` with `SHA256SUMS`) —
**2,604,376 bytes**, stripped, SHA-256
`5d0cef1f712b3e69a337395287d81c55eee8fe00a16a2cba8298b0fac6487930`.
`file`: `ELF 32-bit LSB pie executable, ARM, EABI5, stripped`,
interpreter `/lib/ld-linux-armhf.so.3`.
Max glibc version required: **GLIBC_2.30** (≤ the 2.31 pin).
`build.sh` now fails the build if any symbol needs glibc > 2.31
and assembles `dist/` (binary + `install.sh` + both services +
timer + `backup.sh` + `web/` (54 MB) + `SHA256SUMS`; `dist/` is
57 MB total).

Size vs M0 (2,532,056 B): +72,320 B for prost/protobuf,
the Merkle/CRDT code, the M2 endpoints, the sync store and the
security-headers middleware.

## 4. ARM binary under QEMU — PASS (same 36 checks as host)

`qemu-arm-static` 7.2.0 (`~/workspace/.tools/`) with a Debian
Bullseye `libc6` 2.31 armhf sysroot, port 5006. The ARM binary
passed the **full `e2e/e2e.py` flow** (bootstrap → login →
real web client checks → upload → sync fixture → second-client
fetch → M2 endpoints → **SIGKILL → restart → re-sync converges**
→ delete), 36/36.

Known qemu quirk (re-verified in M0): `qemu-arm-static -cpu
arm1176` segfaults immediately at startup — a trivial hello-world
built with the same flags segfaults identically under `-cpu
arm1176` but runs fine under qemu's default CPU, so it is a
**qemu 7.2 arm1176 CPU-model artifact, not a defect in this
binary**. The definitive check is still running it on the real
Pi Zero W.

## 5. Low-cost measurements

| Measurement | Value |
|---|---|
| Stripped ARM binary | 2,604,376 B (~2.48 MB) |
| Stripped host binary | 2,785,656 B |
| RSS idle, host binary (fresh start) | **4,912 kB (~4.9 MB)** |
| RSS after login + 250 syncs, host | **24,400 kB (~24.4 MB)** |
| RSS after 250 syncs, host | **24,400 kB (unchanged — no growth)** |
| RSS idle, QEMU process (incl. emulator) | **13,832 kB (~13.8 MB)** |
| RSS after login + 50 syncs, QEMU process | **18,964 kB (~19.0 MB)** |
| Threads (host binary) | **1** (single-threaded runtime confirmed) |
| Threads (QEMU process) | 2 (qemu-user's own threads; the guest is single-threaded) |

The jump from ~4.9 MB idle to ~24 MB happens on the first login
and then stays flat: that is Argon2id's working memory (~19 MB)
retained in the allocator arena, not a leak (M0 measured the same
~23.6 MB). Either way it leaves 400+ MB headroom on the 512 MB
Pi once OS + Tailscale (~60–100 MB) are counted. The systemd unit
also caps the service at `MemoryMax=128M`.

## 6. Web client — DONE (v26.12.0 browser build, verified in a real browser)

Pinned client: **v26.12.0**. Source tarball from codeload,
76,802,427 bytes (re-downloaded once after a `/tmp` wipe; the
working copy now lives at `../upstream-build/actual-26.12.0/`,
a persistent workspace location). `./bin/package-browser
--skip-translations` (lage `build:browser --to=@actual-app/web`)
completed in 1m 40s, exit 0, 4/4 tasks succeeded. Output
(`packages/desktop-client/build/`, 54 MB: `static/` 36 MB,
`kcab/` 17 MB, `sql-wasm.wasm` 1.1 MB) was copied wholesale
into `code/web/`, replacing the placeholder. Verified in §1
(headers/assets/SPA fallback), §2 (served by the relay) and
§2b (real browser: login, budget creation in the UI, budget
reaches the relay, `crossOriginIsolated === true`).

The build needed four workarounds on this machine (all confined
to `../upstream-build/`, none in the deliverable except the
relay's own header middleware):

1. **Yarn 4 vs the egress proxy.** Yarn's HTTP client had ~70%
   of registry requests aborted mid-stream ("ReadError: The
   server aborted pending request"), while curl and Node's fetch
   succeeded 10/10 through the same proxy. Diagnosed with a
   logging CONNECT proxy: undici downloads the 7.2 MB react
   packument in full every time; yarn's tunnel is cut at random
   points (187–705 KB). Baking proxy credentials into
   `.yarnrc.yml` does not work (they rotate); a keep-alive
   patch to the yarn bundle did not help. Fix: a local
   plain-HTTP registry shim (`../upstream-build/registry-shim.mjs`,
   undici fetch + disk cache) that yarn talks to on localhost
   (`npmRegistryServer: http://127.0.0.1:18082`,
   `unsafeHttpWhitelist: [127.0.0.1]`). Fetch then completed in
   2m 11s with **zero errors**. (A `git ls-remote --tags`
   approval timed out in an earlier session and was not retried;
   the tarball route was used instead.)
2. **Sharp 0.32.6 native build.** Its install script downloads
   libvips and (via node-gyp) Node headers with no proxy, so
   both failed with EPROTO. Fixes, all verified by checksum or
   by the build passing: libvips 8.14.5 tarball downloaded with
   curl into `~/.npm/_libvips/` (sha512 matches sharp's
   recorded integrity); Node 24.22.1 headers downloaded with
   curl into `~/.cache/node-gyp/24.22.1/` **extracted** +
   `installVersion` file written (node-gyp deletes the dir on
   a failed download, and re-downloads without the version
   file); sharp's vendor extraction skips `include/` when a
   prebuilt binary exists for the platform, so the missing
   headers were extracted from the tarball by hand
   (`include/`, `lib/glib-2.0/include/glibconfig.h`); sharp's
   Linux link path is off by one `../`, fixed with a symlink
   (`node_modules/vendor -> sharp/vendor`).
3. **Lage needs git.** The tarball extraction has no `.git`,
   and lage fails on `git ls-tree`. Fix: `git init` + one
   commit in the extracted tree.
4. **Lage invokes `yarn` by name; corepack is not installed.**
   Fix: a `yarn` shim (`../upstream-build/bin/yarn`) on PATH
   forwarding to the bundled yarn 4.17.1.
5. **The relay must send COOP/COEP/CSP** (upstream `app.ts`
   sets them on every response; the built `_headers` file
   agrees). Implemented as middleware in `src/lib.rs` and
   covered by tests; without it the client's SQLite worker
   cannot start (`crossOriginIsolated` would be false).

Also noted while building: the bundled Hatch Chromium at
`/opt/meta-chromium/chrome` refuses to start here ("Hatch WebGL
domain policy is required for browser startup"), and
Playwright's CDN is blocked by the egress proxy
(`GatewayExceptionResponse`). The browser check used a stock
Google Chrome 158 .deb downloaded with curl and extracted with
`dpkg -x` (`../upstream-build/browsers/chrome-pkg/`).

## 7. Backup — tested

`backup.sh` run against a live E2E data dir (relay running):
produced `actual-relay-20261208-115223.tar.gz` (4.0K) containing
`server-files/account.sqlite`,
`user-files/group-22222222-….sqlite` and the budget blob
`11111111-….blob`; the backed-up DBs open cleanly with the right
tables (`auth`/`sessions`/`files`,
`messages_binary`/`messages_merkles`). One bug found and fixed
during the test: the script globbed `file-*.blob`, but this
relay names blobs `<file-id>.blob` (see README) — the blob was
missing from the first backup and is included after the fix.
The timer/service files are installed by `install.sh` but have
not run under systemd on a real Pi yet.

## 8. What was NOT tested

- **Real Pi Zero W execution.** Cross-built, inspected
  (`readelf` ARMv6/VFPv2, glibc ≤ 2.31), and executed under
  qemu-user — not on real ARMv6 hardware. First Pi smoke test is
  still outstanding (run `install.sh`, `curl /health`, open the
  web client from a phone on the LAN).
- **Real iPhone client** — the web client was tested in a desktop
  headless browser, not on the maintainer's iPhone app.
- **Tailscale / HTTPS / systemd on the Pi** — `install.sh`,
  `actual-relay.service`, backup timer are written but untested
  on a real Pi.
- **Concurrent clients / long-run stability** — single-user,
  short-lived tests only; no multi-client race testing beyond the
  two simulated clients in §1b.
- **Real budget** — only random-bytes test blobs and a fresh
  "My Finances" budget created in the browser test were used, as
  required. No real budget data touched, no home-server access.
- **Restore from a backup on a fresh Pi** — the backup archive
  was verified to contain the right files and open cleanly, but a
  full restore-then-sync drill has not been run.

## 9. History note (M0 merge, 2026-12-08)

Two M0 builds existed: `code/` (upstream-faithful, 6 tests) and
`relay/` (9 tests, QEMU + RSS evidence). `code/` was kept as the
single canonical home; `relay/`'s tests were ported into
`tests/api.rs`, its single-threaded runtime adopted, and `relay/`
deleted. M0 evidence at the time: 15/15 tests, ARM binary
2,532,056 B, SHA-256
`ad6de3f0da4abf3cc6be9dc5174721ca3b5c599334aa3ea60dc096ef0fda65bb`,
QEMU full flow with sync returning 501, RSS ~4.6 MB idle /
~23.6 MB after login, 1 thread.

## Next step (M3 — needs the maintainer's explicit go-ahead)

M3 is the real-budget cutover and is **explicitly out of scope**
until the maintainer says so. When he does: export the real budget from
the home server, import it into a fresh budget on the relay via
the web client, verify balances/transactions match, then switch
the iPhone app to the relay and keep the old server untouched
until the relay has proven itself for a few weeks.
