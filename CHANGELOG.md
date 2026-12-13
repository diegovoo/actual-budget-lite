# Changelog — actual-relay

All releases are built on the x86_64 build machine with `./build.sh`
(cargo-zigbuild, ARMv6, glibc 2.31 pin) and installed on the Pi by
the maintainer. Reinstall never touches `/data` or the server password.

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
