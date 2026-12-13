# Changelog — actual-relay

All releases are built on the x86_64 build machine with `./build.sh`
(cargo-zigbuild, ARMv6, glibc 2.31 pin) and installed on the Pi by
the maintainer. Reinstall never touches `/data` or the server password.

## 0.1.6 — 2026-12-09 — round-3 audit fixes (production-readiness)

- Change-password now invalidates ALL sessions (round-3 audit
  §1, security, upstream deviation): `change_password` only
  updated the password hash, so every existing session token
  stayed valid forever — a password changed because it leaked
  did not lock out a stolen token. Upstream deletes every
  password session in the same transaction as the password
  update, including the caller's own, so the relay now does the
  same (`delete_all_sessions()` in `account_db.rs`, called
  after `set_password_hash` succeeds). The client must log in
  again after a password change. New API test: login twice,
  change password with token 1, both tokens 401 afterwards,
  re-login works.
- Backup integrity (round-3 audit §2): `backup.sh` writes a
  `.sha256` file next to every archive and prunes it with the
  archive; the restore procedure verifies with `sha256sum -c`
  before extracting and refuses to restore on a mismatch. The
  restore drill checks that the good checksum passes and a
  tampered copy fails.
- Restore drill wired into the release flow (round-3 audit §3):
  `e2e/e2e.py` now runs `restore-drill.py` as its final step
  (host only), so a future `backup.sh` change that breaks the
  restore fails the release instead of being found mid-restore.
- `build.sh` assembles `dist.new/` and swaps it in on success
  (round-3 audit §4) instead of `rm -rf dist` first, so a
  failed build leaves the last good package untouched.
- Docs (round-3 audit §5, §6): 20 MB export cap (re-import an
  over-20 MB export via a `backup.sh` restore, not via upload)
  and expected sync-log growth (~266 bytes/envelope, ~2 MB/year
  at 20 edits/day; messages are never pruned, matching
  upstream).
- Deliberately NOT done, per the audit: WatchdogSec /
  sd_notify, message-log pruning, non-JSON plain-text errors,
  `X-Forwarded-For` rate-limit changes (needs the real Pi).

## 0.1.5 — 2026-12-09 — round-2 audit fixes (procedures, no Rust changes)

- Restore procedure fixed (round-2 audit §7, MEDIUM): after an
  unclean shutdown a stale `account.sqlite-wal` replayed
  post-backup writes over the restored database, so a restore
  did not roll back. `backup.sh`'s restore steps now delete
  `*-wal`/`*-shm` sidecars in `server-files/` and `user-files/`
  before extracting (or restore into an empty `/data`). New
  regression drill `e2e/restore-drill.py` proves it: 19/19
  checks — backup, add a budget, SIGKILL leaving a WAL,
  restore, only the pre-backup budget listed.
- Pi clock fix (round-2 audit §8, MEDIUM): the Pi has no RTC,
  so after a power cut it boots with a wrong clock until NTP
  syncs and the relay's 5-minute drift gate rejects syncs as
  `clock-drift`. `actual-relay.service` now waits for
  `time-sync.target` as well as `network-online.target`
  (verified with `systemd-analyze verify`). Can only be proven
  on the real Pi.
- Upgrade/rollback fix (round-2 audit §10, MEDIUM):
  `install.sh` now stops the service itself before copying
  (no more "Text file busy"), keeps the previous binary as
  `actual-relay.prev` and web client as `web.prev`, and after
  starting compares `/health`'s version with the new `VERSION`
  file in the package — on a mismatch, or if the relay never
  comes up, it restores the `.prev` copies, restarts, and exits
  non-zero. Host-tested by `e2e/install-rollback-test.sh`
  (16/16 checks: fresh install, version mismatch, never comes
  up). `/data` and the password are still never touched.
- Tests: 43/43 pass (17 unit + 18 API + 8 sync), clippy 0
  warnings, host E2E all checks passed, live 5007 check passed.
- ARM binary 2,627,288 bytes, SHA-256
  `7fa31943cfa3acea26fa0866cead6a8f982e0fddc83a2215eb900f7a41dfc535`.

## 0.1.4 — 2026-12-09 — five-area usage-audit fixes

- `GET /info` reported the relay version (`0.1.3`), so Actuali
  thought the server was ancient and silently suppressed
  payee-location (≥26.4.0) and account-group (≥26.9.0) writes.
  `/info` now reports `build.version: "26.12.0"` (the Actual
  version spoken) plus a top-level `"relayVersion": "0.1.4"`;
  `/health` still reports the relay version and `build.name`
  stays `"actual-relay"` — both versions stay visible, per
  the maintainer's preference. Clients only read `build.version`
  (loot-core `main.ts:88`), so the extra field is ignored.
- Delete of an unknown/invalid/already-deleted budget now
  returns HTTP 400 with the plain-text body `file-not-found`
  (upstream's exact body); a missing fileId still 422s JSON.
- 401s now carry `details: "token-not-found"` (upstream
  `validate-user.ts`), so dead tokens are treated as expired.
- Re-upload without `X-Actual-Group-Id` is now rejected 400
  `file-has-reset` while the stored file has a group; after a
  reset (group null) a header-less re-upload is accepted and
  mints a fresh group.
- Not fixed (audit gap 5, cosmetic): non-JSON POST bodies still
  get plain-text axum rejections; real clients always send JSON.
- Tests: 43/43 pass (17 unit + 18 API + 8 sync), clippy 0
  warnings, host E2E all checks passed, live 5007 check passed.
- ARM binary 2,627,288 bytes, SHA-256
  `417e400ecc24a4bbadccfa71e8ddb8b77d033ca92525367218e37df9c97f8aa6`.

## 0.1.3 — 2026-12-09 — body-token auth fix (E2EE enable, rename, delete)

- The official Actual 26.12.0 client sends its session token in the
  JSON body, not the `X-Actual-Token` header, for
  `POST /sync/user-get-key`, `/sync/reset-user-file`,
  `/sync/user-create-key`, `/sync/delete-user-file`,
  `/sync/update-user-filename`, `/account/change-password` and
  `POST /account/server-prefs` (verified against upstream
  `validate-user.ts`, which reads `req.body.token` first, header
  as fallback). The relay only read the header, so those calls
  401'd and E2EE enable failed with "You are not logged in."
- New helper `require_session_with_body_token`: prefers a valid
  header token, otherwise validates the JSON body token against
  the sessions table (never trusted unvalidated); same 401 JSON
  on failure. `token` field added to `FileIdBody`,
  `UpdateFilenameBody`, `CreateKeyBody`, `ChangePasswordBody`.
- Audit: list/download/get-user-file-info/validate/get-user and
  `/sync` stay header-only (upstream sends the header there too);
  logout already read the body token. No auth weakened.
- Tests: 42/42 pass (17 unit + 17 API + 8 sync), clippy 0
  warnings, host E2E all checks passed, live 5007 check passed.
- ARM binary 2,624,728 bytes, SHA-256
  `f6e0199cc0e2f9f4f2836484f891ff909d2a32601d866729c63061e5cd5746ea`.

## 0.1.2 — 2026-12-09 — Actuali login fix + DeepSeek review fixes

- `GET /account/login-methods` and `/account/needs-bootstrap` now
  return `{"method":"password","displayName":"Password","active":1}`
  (`active` is the JSON integer 1, not a boolean) — Actuali
  treated password login as inactive without it and never
  attempted login.
- Trailing-slash normalisation for `/account/*` and `/sync/*`;
  unmatched API paths return 404/405 JSON, never `index.html`.
- Added `GET /account/server-prefs`, `GET /info`,
  `GET /admin/owner-created/`.
- `backup.sh` restore fixed to `tar -xzf … -C /data`;
  packaged service now binds `--host 127.0.0.1` (Tailscale Serve
  only).
- Tests: 41/41 pass, clippy 0 warnings. ARM binary 2,622,296
  bytes, SHA-256
  `971c8934e192fc14fccfc982a0d55a1b4728f484f227c5140d7b3e77d85f3ca9`.
  Installed on the Pi; Actuali confirmed working.

## 0.1.1 — 2026-12-09 — iPhone-app fix

- Added `GET /account/get-user` (same user object as
  `/account/validate`, token required), plus upstream-verified
  `GET /account/login-methods` and `POST /account/server-prefs`
  (no-op). The app had called `/account/get-user`, got the SPA
  login page as HTML, and reported an auth-proxy error.
- Tests: 39/39 pass, clippy 0 warnings. ARM binary 2,615,128
  bytes, SHA-256
  `374e943eb1ea68d1e8e73d6fb69c7186b8562eb814abc57405362cd95d6389ba`.
  Installed on the Pi.

## 0.1.0 — 2026-12-08 — M1 sync + M2 hardening (first release)

- Rust sync relay for the Pi Zero W: `POST /sync/sync` with
  protobuf CRDT messages, Merkle/HLC matching upstream
  `@actual-app/crdt`, encrypted envelopes round-tripped verbatim,
  file management (rename/delete/reset/keys), Argon2id password
  auth, rate limiting, daily 03:00 backups, systemd service,
  real Actual web client v26.12.0 built in.
- Tests: 36/36 pass (plus host/QEMU E2E), clippy 0 warnings.
  ARM binary 2,604,376 bytes, SHA-256
  `5d0cef1f712b3e69a337395287d81c55eee8fe00a16a2cba8298b0fac6487930`.
  Installed on the Pi; health `ok`.
