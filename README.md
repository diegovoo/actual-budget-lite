# actual-relay — M1+M2

A tiny Rust sync relay for Actual Budget, built to run 24/7 on a
**Raspberry Pi Zero W** (ARMv6, 512 MB RAM) instead of a big home
server. It replaces *only* the Node sync server; the official
web/iPhone clients are reused unchanged, and the budgeting logic
stays in the clients.

**Status: M1+M2 — sync + hardening done and tested. Not yet run on a
real Pi, and no real budget has been pointed at it (M3 cutover is a
separate, explicit step for the maintainer).**

## What M1+M2 does

- `GET /health` — `{"status":"ok", "milestone":"M1+M2", ...}`.
- Account (single user, password only, no OpenID/multi-user):
  `GET /account/needs-bootstrap`, `POST /account/bootstrap` (first-run
  password setup), `POST /account/login` →
  `{"status":"ok","data":{"token":"<uuid>"}}`,
  `GET /account/validate`, `POST /account/logout`,
  `POST /account/change-password` (current password always required).
  Passwords are stored only as Argon2id hashes in
  `/data/server-files/account.sqlite`. Logins are rate-limited
  (5 failed attempts per 15 minutes, matching upstream).
- Budget files (test budgets only):
  `GET /sync/list-user-files`, `GET /sync/download-user-file`,
  `POST /sync/upload-user-file` (20 MB limit, atomic write).
  Storage: `<data>/server-files/account.sqlite` and
  `<data>/user-files/<file-id>.blob`, plus one SQLite file per sync
  group, `<data>/user-files/group-<group-id>.sqlite`.
- **Sync (M1): `POST /sync/sync`.** Decodes a protobuf
  `SyncRequest`, stores envelopes in one SQLite transaction,
  updates the Merkle trie, and returns a protobuf `SyncResponse`
  with the messages the client is missing (`timestamp > since`)
  plus the pruned Merkle trie as JSON. Envelope bytes are stored
  and returned **verbatim** — the relay never decodes `content`,
  so E2EE ciphertext round-trips byte-identically. Validation
  matches upstream: missing `since` → 422, unknown file → 400
  `file-not-found`, old sync version → `file-old-version`,
  no group → `file-needs-upload`, key mismatch →
  `file-key-mismatch`, wrong group → `file-has-reset`, wrong key →
  `file-has-new-key`, bad timestamp → `invalid-timestamp`, clock
  more than 5 minutes ahead → `clock-drift`. The Merkle trie,
  HLC timestamps (MurmurHash3-x86-32, matching JS
  `murmurhash.v3`), and `serializeValue` (`0:`/`N:`/`S:`) are
  ported from upstream `@actual-app/crdt` and verified against a
  Node oracle (see below).
- **File management (M2):** `GET /sync/get-user-file-info`,
  `POST /sync/update-user-filename`, `POST /sync/delete-user-file`
  (owner-only; 422 `fileId-required` when `fileId` is missing),
  `POST /sync/reset-user-file` (clears the group and deletes the
  group's sync state; the client then re-uploads), plus
  `POST /sync/user-get-key` / `POST /sync/user-create-key`
  (owner-only; key id/salt/test content, upstream semantics
  verified from `app-sync.ts` — after creating a key the client
  re-uploads the file encrypted under it, exactly as upstream's
  client does).
- Static files: serves `web/` at `/` — the **real pinned web
  client, v26.12.0**, built on the build machine from the
  verified source tarball (see "Web client" below) — with the
  upstream SPA fallback (`app.ts`): any GET that is not a static
  file returns `index.html` so the React router handles deep
  links (`/login`, `/budget/<id>`). Every response carries
  upstream's security headers (COOP `same-origin`, COEP
  `require-corp`, production CSP), which the client needs for its
  `SharedArrayBuffer` SQLite worker — verified in a real browser
  (`crossOriginIsolated === true`).
- **Backup:** `backup.sh` (online SQLite backups via python3, then
  a tarball in `/data/backups`, newest 7 kept) runs daily at 03:00
  via `actual-relay-backup.timer`. Restore instructions are in the
  script's header. Backups live on the same SD card — copy them
  off the Pi for real safety.
- Structured low-volume logging (`tracing`, `RUST_LOG`
  env, default `actual_relay=info`): one line per sync with
  file/group/message counts, warnings for decode failures.
- systemd unit with `Restart=always`, `MemoryMax=128M`,
  `ProtectSystem=strict`, `ReadWritePaths=/data`.

## What this relay deliberately does NOT do

- **No bank sync, ever.** No GoCardless / SimpleFIN / Enable Banking
  routes, tokens, or credentials anywhere in this codebase.
- No OpenID, no multi-user, no API keys.
- No access to the maintainer's home Actual server and no real budget data.
  Testing uses a fresh test budget only.

## Verified from upstream (2026-12-08, master)

Wire shapes were checked against upstream master
(`packages/sync-server/src/app-account.js`,
`packages/sync-server/src/app-sync.ts`,
`packages/sync-server/src/sync-simple.ts`,
`packages/crdt/src/crdt/merkle.ts`,
`packages/crdt/src/crdt/timestamp.ts`,
`packages/sync-server/src/app-sync/validation.ts`), not from memory.
See the header comments in `src/handlers.rs`, `src/sync_store.rs`,
and `src/crdt.rs`.

- **Protobuf field numbers are VERIFIED.** `proto/sync.proto` was
  fetched from upstream master (`packages/crdt/src/proto/sync.proto`)
  and cross-checked against Actuali's copy — both agree on every
  field number. Rust types are generated from it with `prost-build`
  (protoc 25.3). Verification: a `SyncRequest` and a `SyncResponse`
  encoded by the real `@actual-app/crdt` 3.1.4 (Node oracle,
  `tests/fixtures/sync-request.bin` / `sync-response.bin`) decode
  in Rust and **re-encode byte-for-byte identically**; the Rust
  Merkle trie built from the same five timestamps serialises to
  the exact JSON string the JS library produced (key order
  included — JS puts integer-like keys first, so children come
  before `hash`). MurmurHash3 vectors, timestamp hashes, Merkle
  root hash (1,542,024,247) and diff (1,796,722,560,000 ms) all
  match the Node oracle.
- Upload uses headers `X-Actual-Name` (URL-encoded, required),
  `X-Actual-File-Id` (UUID, required), optional `X-Actual-Group-Id`,
  `X-Actual-Encrypt-Meta` (JSON `{"keyId": …}`), `X-Actual-Format`;
  a new file gets a fresh group id; success is
  `{status:"ok", groupId}`. Download requires `X-Actual-File-Id`
  and returns the raw blob; unknown files are HTTP 400 upstream
  (not 404) — this relay matches that.
- One deviation to know: upstream names budget blobs
  `file-<fileId>.blob`; this relay names them `<fileId>.blob`
  (see `src/config.rs`). The client never sees the on-disk name
  (download uses `Content-Disposition: attachment;filename=<id>`),
  so it is behaviourally identical — but do not assume the
  filenames match if you ever copy `/data` into an upstream
  server directory by hand.

Known gaps / unverified items (honest list):

- Upstream's exact password-complexity rules were not verified; this
  relay enforces only a minimum of 8 characters.
- Upstream's `account.sqlite` schema is richer (users/roles, access
  rows, OpenID state, migrations). This relay's schema is a smaller
  single-user one; the wire shapes match, the on-disk schema is
  ours — clients never see it, so this is safe, but a future
  migration to upstream's schema would be needed for multi-user.
- **The real web client is in the package** (v26.12.0, built and
  browser-tested — see "Web client" below). What it has not had
  is a real iPhone on a real LAN hitting it; that is the first
  thing to try when the maintainer is home.
- The binary has **not** been run on a real Pi Zero W yet. It is
  verified below as an ARMv6 ELF binary and it **has** been run
  under QEMU (full sync flow, kill/restart). On-Pi smoke testing
  is still to do (the maintainer, when home). the maintainer also asked whether a
  Ubuntu laptop could emulate the exact Pi Zero W specs to test
  the relay before the real Pi: yes, in principle —
  `qemu-arm-static` (from the `qemu-user-static` package) can run
  the ARMv6 binary with an ARM rootfs/sysroot, or `qemu-system-arm`
  can boot a Pi Zero W image. That is the path used here for the
  QEMU run below.
- RAM use on the Pi is unmeasured; the host/QEMU measurements
  below are the best proxy so far. Still comfortable (see below),
  but the Pi number is the one that counts.
- Long-run stability (days/weeks uptime, SD-card wear over time)
  is unverified — that is what the first weeks on the Pi are for.

## Web client

The pinned client is **v26.12.0**, built on this machine and
shipped in `web/` (54 MB). Tag verified: the source tarball from
codeload is 76,802,427 bytes; `packageManager` is `yarn@4.17.1`;
browser build is `./bin/package-browser --skip-translations`
(lage `build:browser --to=@actual-app/web`, 1m 40s). The build
succeeded on 2026-12-08 and the client was verified end to end
in a real headless browser against the relay (see "Build
results"). The upstream source + build scratch live in
`../upstream-build/` (outside `code/`).

Getting the build to work here took real effort — the blockers
and fixes, for reproducibility (full detail in `TEST_REPORT.md`):
- Yarn 4's HTTP client has ~70% of requests to the npm registry
  aborted mid-stream by the egress proxy, while curl and Node's
  fetch succeed 10/10 through the same proxy. Fix: a local
  plain-HTTP registry shim (`../upstream-build/registry-shim.mjs`,
  undici fetch + disk cache) that yarn talks to on localhost.
- Sharp 0.32.6's build downloads libvips and Node headers without
  a proxy: pre-seeded `~/.npm/_libvips/libvips-8.14.5-linux-x64.tar.br`
  (sha512 verified), `~/.cache/node-gyp/24.22.1/` headers +
  `installVersion` file, extracted the skipped `include/` +
  `glibconfig.h` into sharp's vendor dir, and symlinked
  `node_modules/vendor -> sharp/vendor` (sharp's Linux link path
  is off by one `../`).
- Lage needs a git repo: `git init` + commit in the extracted
  source tree. Lage also invokes `yarn` by name: a shim
  (`../upstream-build/bin/yarn`) forwards to the bundled yarn.
- The relay sends upstream's COOP/COEP/CSP on every response
  (`src/lib.rs`, matching `app.ts`); without them the client
  cannot start its SQLite worker.

## Build results (this machine, 2026-12-08)

Toolchain: Rust 1.100.1, `cargo-zigbuild` 0.24.1, zig
0.18.0-dev.1452, glibc pinned to 2.31
(`arm-unknown-linux-gnueabihf.2.31`). Full evidence:
`TEST_REPORT.md` (and `../e2e/e2e.py` for the HTTP-level flow).

- `cargo test --release`: **38 passed, 0 failed** — 17 unit tests
  (MurmurHash3 vectors, timestamp parse/hash, Merkle trie vs the
  JS oracle, serializeValue, sync-store dedup/atomic-reject/
  encrypted-verbatim, account-DB round-trips, password hash/
  verify, rate limiter) + 13 API tests (M0 flow incl. sync
  validation, needs-bootstrap, empty password, protected
  endpoints, path traversal, 20 MB limit, real web client served
  with COOP/COEP/CSP, security headers on API responses, SPA
  fallback for deep links, web-client assets incl. wasm content
  type, change-password, rate limiting)
  + 8 sync tests (Node-oracle protobuf round-trip incl. exact
  Merkle JSON string, two-client convergence, conflicting edits
  both stored in timestamp order, encrypted-envelope verbatim
  round-trip, validation errors, old-format rejection, reset
  flow, full M2 file-management flow).
  `cargo clippy --release --all-targets`: **0 warnings**.
- Host E2E (`e2e/e2e.py`, real binary + HTTP): bootstrap, login,
  real web client served (index.html, entry bundle, wasm,
  COOP/COEP/CSP, SPA fallback), upload, sync with the Node-encoded
  fixture request (own upload not echoed, Merkle returned),
  second-client fetch (both envelopes verbatim, encrypted bytes
  `deadbeef0011` intact), M2 endpoints, **SIGKILL → restart →
  re-sync converges** (messages survive; key-mismatch correctly
  enforced until the blob is re-uploaded encrypted), delete →
  sync `file-not-found`. All 36 checks passed (host and QEMU).
- **Real browser check (`e2e/browser-check.mjs`, headless
  Chromium): the v26.12.0 client loads from the relay,
  `crossOriginIsolated === true`, sign-in screen shows the
  relay's address, login with the server password works, the
  budget list renders, creating a budget ("My Finances") in the
  UI uploads it to the relay (verified via the API), and the
  budget view renders with categories. No same-origin console
  errors, no failed same-origin requests. All 11 checks passed.**
  (The app also tries to reach api.github.com / raw.githubusercontent.com
  for update/news checks; those fail in this sandbox without
  internet and are ignored — they are not relay traffic.)
- Cross build: `cargo zigbuild --release --target
  arm-unknown-linux-gnueabihf.2.31` — **exit 0**.
  Binary: `target/arm-unknown-linux-gnueabihf/release/actual-relay`
  (also in `dist/`), **2,604,376 bytes**, stripped, SHA-256
  `5d0cef1f712b3e69a337395287d81c55eee8fe00a16a2cba8298b0fac6487930`.
  Verified with `file`/`readelf`: ELF 32-bit LSB, ARM EABI5,
  interpreter `/lib/ld-linux-armhf.so.3`. Highest glibc symbol
  referenced is **GLIBC_2.30**, below the 2.31 pin — so it should
  start on both Bullseye (2.31) and Bookworm (2.36) Pi OS.
  `build.sh` now fails the build if any symbol needs glibc > 2.31,
  and assembles `dist/` (binary + `install.sh` + services +
  `backup.sh` + `web/` (54 MB) + `SHA256SUMS`; `dist/` is 57 MB
  total).
- **QEMU run: pass.** The ARM binary under `qemu-arm-static`
  with a Debian Bullseye armhf sysroot passed the **same 36-check
  E2E** as the host binary, including SIGKILL/restart convergence
  and the real web client checks.
- **RAM (host binary, via `/proc`): ~4.9 MB idle, ~24.4 MB after
  login + 250 syncs, flat (no growth between 50 and 250 syncs),
  1 thread.** Under QEMU the whole emulator process is 13.8 MB
  idle / 19.0 MB after login + 50 syncs (includes qemu's own
  overhead; the guest relay is a fraction of that). Still leaves
  400+ MB headroom on the 512 MB Pi; the systemd unit also caps
  the service at `MemoryMax=128M`.
- **Backup tested:** `backup.sh` against a live E2E data dir
  produced a 4.0K tarball containing `account.sqlite`,
  `group-*.sqlite` and the budget blob; the backed-up DBs open
  cleanly with the right tables.
- **Not verified:** real Pi execution, real-budget cutover (M3),
  long-run stability.

## Install on the Pi (the maintainer, when home)

You need: the Pi Zero W on your network, SSH access to it, and
this package (`dist/`: `actual-relay` binary + `install.sh` +
`actual-relay.service` + `actual-relay-backup.service/.timer` +
`backup.sh` + `web/`).

```sh
# 1. Copy the package to the Pi (from your laptop):
scp -r dist pi@<pi-host>:~/actual-relay-pkg

# 2. On the Pi:
ssh pi@<pi-host>
cd ~/actual-relay-pkg
sudo ./install.sh
```

`install.sh` checks the binary is ARM, creates an `actual` system
user, copies the binary to `/opt/actual-relay/`, creates
`/data/server-files`, `/data/user-files` and `/data/backups`,
installs and starts the systemd service **and** the daily 03:00
backup timer, then prompts you for the server password (not
echoed, not written to any file). If you skip the prompt, set it
later with:

```sh
curl -X POST http://localhost:5006/account/bootstrap \
  -H 'Content-Type: application/json' \
  -d '{"password": "a-long-password-you-choose"}'
```

Then, from your iPhone (on the same LAN, or via Tailscale if the
Pi is on your tailnet), open `http://<pi-address>:5006` — the
installer prints the Pi's addresses at the end. Point the official
Actual Budget iPhone app at that address and log in. Check the
service with:

```sh
sudo systemctl status actual-relay
sudo journalctl -u actual-relay -f
curl http://127.0.0.1:5006/health
```

**What you still have to tweak on the Pi (small things only):**
- **Server password** — set at install time (see above); change
  later from the app (Settings → change password) or via
  `POST /account/change-password`.
- **Pi address** — use the address `install.sh` prints
  (`http://<pi-ip>:5006`); if your router gives the Pi a new IP,
  use the new one (or set a static IP / hostname in your router).
- **Tailscale (optional)** — only if you want to reach the relay
  away from home: install Tailscale on the Pi, then open
  `http://<tailscale-ip>:5006`. LAN-only works out of the box.

**Do not port-forward port 5006 to the internet.** The relay is
single-password auth with no rate limiting beyond login attempts;
it is meant for LAN/Tailscale only.

## Rebuild (build machine, not the Pi)

```sh
./build.sh
# equivalent: cargo zigbuild --release --target arm-unknown-linux-gnueabihf.2.31
# + assembles dist/ and checks the glibc pin
```

Rust 1.100.1, `cargo-zigbuild` 0.24.1, zig 0.18.0-dev, glibc pinned
to 2.31. Never build on the Pi — rustc would take hours and may
OOM on 512 MB. Host checks: `cargo test --release` (unit + API +
sync tests), `cargo clippy --release --all-targets`.

## Backup

`backup.sh` runs daily at 03:00 (systemd timer) and on demand
(`sudo /opt/actual-relay/backup.sh`). It uses SQLite's online
backup API, so it is safe while the relay is running — never copy
`account.sqlite` or a group DB with plain `cp` while the relay
writes. Backups land in `/data/backups` (newest 7 kept). Restore:
stop the relay, unpack a backup over `/data`, fix ownership,
start it — exact commands are in the script's header. Also export
from the app (Settings → Export Data) on a schedule — that export
is the only artifact that survives losing both server and
encryption password.

## Next step (M3 — needs the maintainer's explicit go-ahead)

M3 is the real-budget cutover and is **explicitly out of scope**
until the maintainer says so. When he does: export the real budget from
the home server, import it into a fresh budget on the relay via
the web client, verify balances/transactions match, then switch
the iPhone app to the relay and keep the old server untouched
until the relay has proven itself for a few weeks. Do not delete
or migrate the home server as part of M3.
