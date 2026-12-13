# actual-relay — M1+M2, v0.1.15 (M2.15 greyed dead buttons)

A tiny Rust sync relay for Actual Budget, built to run 24/7 on a
**Raspberry Pi Zero W** (ARMv6, 512 MB RAM) instead of a big home
server. It replaces *only* the Node sync server; the official
web/iPhone clients are reused unchanged, and the budgeting logic
stays in the clients.

**Status: M1+M2 — sync + hardening done and tested. Installed and
running on the maintainer's real Pi Zero W since 2026-12-08 (health check
`ok`, milestone M1+M2, armv6; v0.1.1 installed 2026-12-09, v0.1.2
installed 2026-12-09 and confirmed working in Actuali, v0.1.3
built and packaged, not yet installed; v0.1.4 built and packaged
2026-12-09, not yet installed; v0.1.5 built and packaged
2026-12-09, not yet installed; v0.1.6 built and packaged
2026-12-09, installed 2026-12-10 and confirmed working; v0.1.7
built and packaged 2026-12-10, skipped; v0.1.8 built and
packaged 2026-12-10, installed 2026-12-12 and confirmed working
with end-to-end encryption on; v0.1.9 built and packaged
2026-12-12, superseded; v0.1.10 built and packaged 2026-12-12,
installed 2026-12-13 (health 0.1.10) — but its Bank Sync page
stacked red internal-error toasts and the notice script had not
reached the maintainer's browser; v0.1.11 built and packaged 2026-12-13
fixes both, installed 2026-12-13 (health 0.1.11) — one red
toast remained in the maintainer's screenshot; v0.1.12 built and packaged
2026-12-13 after a full headless settings sweep (170 checks) —
install v0.1.12; v0.1.12 installed 2026-12-13, toast still
seen; v0.1.13 built and packaged 2026-12-13 — status stubs
accept header or body token, auth failures journal-logged —
install v0.1.13; v0.1.13 installed 2026-12-13 — Bank Sync
page calm, no error toast; v0.1.14 built and packaged
2026-12-13 — banners explaining Bank Sync and API keys/OpenID
are not part of this relay — install v0.1.14; v0.1.15 built
and packaged 2026-12-13 — dead buttons also greyed out —
install v0.1.15).**

**M2.1 (2026-12-09, v0.1.1) — iPhone-app fix.** The iPhone app
calls `GET /account/get-user`, which the relay did not have, so
the request fell through to the SPA fallback and returned 200
`text/html` (`index.html`). The app reports that as "the server
responded with a login page instead of data — it looks like it's
behind an authentication proxy". `GET /account/get-user` now
returns exactly the same JSON user object as `GET
/account/validate` (requires a valid `X-Actual-Token`; 401 JSON
without one). Upstream `app-account.js` (master, read 2026-12-09)
has **no** `/get-user` route — it is an app-only endpoint, so it
is implemented to the `/validate` shape, not claimed as upstream.
M2.1 also adds the upstream-verified `GET /account/login-methods`
(`{"status":"ok","methods":[{"method":"password"}]}`, unauthenticated,
`app-account.js` L141-147) and `POST /account/server-prefs`
(admin-only, `{"prefs": {...}}` → `{"status":"ok","data":{}}`,
missing/non-object prefs → 400 `invalid-prefs`,
`app-account.js` L355-396; the relay stores no server prefs, so
it is a no-op that accepts and discards them).

**M2.2 (2026-12-09, v0.1.2) — Actuali login fix.** v0.1.1 was
installed on the Pi (health 0.1.1, web works) but Actuali
(azimul-kabir/actuali, native Swift iOS client) still failed:
tapping Connect did nothing and the password field disappeared.
Root cause, from Actuali's own source: its `LoginMethod` decodes
`active` as `Int?` and `passwordLoginActive` is
`method == "password" && (active ?? 0) != 0`. v0.1.1 returned
`[{"method":"password"}]` — no `active` — so `passwordLoginActive`
was false, `login()` was never called, and once the probe returned
a non-empty methods list the password field hid. Fix: `GET
/account/login-methods` and `GET /account/needs-bootstrap` now
return the full object `{"method":"password","displayName":"Password","active":1}`
— `active` is the JSON integer 1, NOT a boolean (Actuali's
`Int?` decoder would reject a boolean the same way). A DeepSeek
review the same day found four more real issues, all fixed in
this same v0.1.2 (no separate version): (1) API paths with a
trailing slash fell through to the SPA fallback and returned HTML
— the router is now wrapped in tower-http's
`NormalizePathLayer::trim_trailing_slash()` *outside* the router
(`build_service`/`NormalizedMakeService` in `lib.rs`), so the
path is normalised before route matching, query strings
preserved, `/` preserved; (2) any unmatched `/account/*`,
`/sync/*` or `/admin/*` path now returns 404 JSON
`{"status":"error","reason":"not-found"}` (known path, wrong
method → 405 JSON `method-not-allowed`) instead of `index.html`,
while non-API deep links (`/login`, `/budget/<id>`) still serve
the SPA; (3) `GET /account/server-prefs` added (app-compat —
upstream has only POST; returns
`{"status":"ok","data":{"prefs":{}}}`, authenticated, relay stores
no prefs); (4) `GET /info` added (upstream `app.ts` L156-229
shape `{"build":{"name","description","version"}}`) and `GET
/admin/owner-created/` added (upstream `app-admin.js` L60-67,
bare JSON `true`); (5) `backup.sh`'s restore command said
`tar -xzf … -C /`, which would extract to `/server-files/...` —
the archive holds relative `server-files/...` entries, so it is
now `-C /data` (verified by listing a real backup archive);
(6) the packaged systemd unit now binds `--host 127.0.0.1`
instead of `0.0.0.0` — see "Deployment" below.

**M2.3 (2026-12-09, v0.1.3) — body-token auth fix (E2EE enable,
rename, delete).** Enabling end-to-end encryption in Actual
26.12.0 failed with "You are not logged in." Root cause,
verified against the pinned upstream source
(`../upstream-build/actual-26.12.0`): the official client sends
its session token in the JSON **body**, not the `X-Actual-Token`
header, for every call it makes through its `post()` helper
(`packages/loot-core/src/server/post.ts` sets no token header):
`POST /sync/user-get-key {token, fileId}` (`checkKey`,
cloud-storage.ts L80-90, also encryption/app.ts L81),
`POST /sync/reset-user-file {token, fileId}` and
`POST /sync/user-create-key {token, fileId, keyId, keySalt,
testContent}` (`resetSyncState`, cloud-storage.ts L105-140),
`POST /sync/delete-user-file {token, fileId}` (`removeFile`,
cloud-storage.ts L414-420),
`POST /sync/update-user-filename {token, fileId, name}`
(preferences/app.ts L235), `POST /account/change-password
{token, password, currentPassword}` (auth/app.ts L232) and
`POST /account/server-prefs {token, prefs}`
(preferences/app.ts L261). Upstream's own session check
(`packages/sync-server/src/util/validate-user.ts`,
`validateSession`) reads `let { token } = req.body || {}; if
(!token) token = req.headers['x-actual-token']` — body first,
header as fallback — and upstream's `/logout` reads
`req.body?.token` directly (app-account.js L137). The relay
only read the header, so all of those calls got 401
`{"status":"error","reason":"unauthorized"}`, which the client
maps to "You are not logged in." and which broke the E2EE
key-make -> resetSync -> `resetSyncState` flow, rename and
delete. Fix: new helper `require_session_with_body_token(state,
headers, body_token)` in `src/handlers.rs` — prefers a *valid*
header token when present, otherwise validates the JSON body
token against the sessions table (never trusted unvalidated);
either way an invalid/missing token returns the same 401 JSON.
Used by `delete_user_file`, `reset_user_file`, `user_get_key`,
`user_create_key`, `update_user_filename`, `change_password`
and `server_prefs` (POST). The `token` field was added to
`FileIdBody`, `UpdateFilenameBody`, `CreateKeyBody` and
`ChangePasswordBody`. Audit of the remaining handlers: `GET
/account/validate`, `GET /account/get-user`,
`GET /sync/list-user-files`, `GET /sync/download-user-file`,
`GET /sync/get-user-file-info` and `POST /sync/sync` are
header-authenticated upstream too (list/download/upload use
`X-ACTUAL-TOKEN` in cloud-storage.ts; `/sync` in
sync/index.ts via sync.ts L117) and stay header-only;
`POST /account/logout` already read the body token. No
authentication is weakened anywhere: a body token is checked
against the same sessions table as a header token.

**M2.4 (2026-12-09, v0.1.4) — five-area audit fixes.** The audit
(`../files/relay-usage-audit.md`, all five areas the maintainer uses) found
all five areas passing in v0.1.3, plus one medium and three low
gaps, all fixed here: (1) `GET /info` reported the relay version
(`0.1.3`), so Actuali's `ServerVersion.isAtLeast` thought the
server was ancient and silently suppressed payee-location
(≥26.4.0) and account-group (≥26.9.0) writes — no error, those
edits just never synced. `/info` now reports `build.version:
26.12.0` (the Actual version it speaks). Both versions stay
visible, per the maintainer's preference: `/health` still reports the
relay version, and `/info` now also carries a top-level
`relayVersion` field (clients only read `build.version`, so the
extra field is ignored). (2) Deleting an already-gone budget now
returns HTTP 400 with the plain-text body `file-not-found`
(upstream's exact body; Actuali only maps that to `fileNotFound`),
instead of a JSON error; a missing `fileId` still 422s with
JSON. (3) 401s now carry upstream's `details:
"token-not-found"`, so clients treat a dead token as expired and
drop it instead of keeping it. (4) Re-uploading a budget with no
`X-Actual-Group-Id` header is now rejected 400 `file-has-reset`
while the stored file still has a group (upstream compares
`null` against the stored group); after a reset, when the stored
group is null, a header-less re-upload is accepted and a fresh
group is minted. Not fixed (audit gap 5, cosmetic, optional):
non-JSON / empty POST bodies still get axum's plain-text
415/400 rejections instead of the JSON error shape — real
clients always send JSON, and fixing it would mean re-plumbing
every `Json` extractor.

**M2.5 (2026-12-09, v0.1.5) — round-2 audit fixes.** The round-2
audit (`../files/relay-usage-audit-round2.md`: two-device editing,
backup restore, long-run Pi life, security, upgrade/rollback)
passed all five areas in v0.1.4 and found three medium gaps, all
fixed here: (1) the documented restore procedure did not actually
roll back after an unclean shutdown — a stale
`account.sqlite-wal` replayed post-backup writes over the
restored database and resurrected budgets created after the
backup (proven live in the audit). The procedure in `backup.sh`
now deletes `*-wal`/`*-shm` sidecars in `server-files/` and
`user-files/` before extracting, and the regression drill
(`../e2e/restore-drill.py`) proves it: backup, add a budget,
SIGKILL leaving a WAL, restore, only the pre-backup budget is
listed. (2) The Pi has no real-time clock, so after a power cut
it boots with a wrong clock until NTP syncs, and the relay's
5-minute drift gate rejected legitimate syncs as `clock-drift`.
`actual-relay.service` now waits for `time-sync.target` as well
as `network-online.target`. This one can only be proven on the
real Pi. (3) `install.sh` overwrote the binary in place with no
backup and never checked the installed version. It now stops
the service itself before copying (no more "Text file busy"),
keeps the previous binary as `actual-relay.prev` and the web
client as `web.prev`, and after starting compares `/health`'s
version with the `VERSION` file shipped in the package — on a
mismatch, or if the relay never comes up, it restores the
`.prev` copies, restarts, and exits non-zero. The rollback
logic is host-tested by `../e2e/install-rollback-test.sh`
(fresh install, version mismatch, relay never comes up).
`/data` and the password are still never touched by install.

**M2.6 (2026-12-09, v0.1.6) — round-3 audit fixes.** The round-3
audit (`../files/relay-usage-audit-round3.md`, production-readiness:
recover from backups, survive power cuts and bad upgrades, stay
secure, keep encryption working) found one gap that changes the
production-readiness call, plus backup-process and hygiene items:
(1) **Change-password now invalidates ALL sessions.** The relay
only updated the password hash, so every existing session token
stayed valid forever — if the maintainer changed his password because he
suspected it leaked, a stolen token would keep working
indefinitely, and there was no "revoke all" anywhere else.
Upstream deletes every password session in the same transaction
as the password update (`accounts/password.js`), including the
caller's own, so the relay now does the same
(`delete_all_sessions()` in `account_db.rs`, called after
`set_password_hash` succeeds). The client must log in again
after a password change — the official clients already expect
this. Tested: login twice, change password with token 1, both
tokens 401 afterwards, re-login works. (2) **Backup integrity:**
every archive now has a matching `.sha256` file, written by
`backup.sh` and pruned with the archive; the restore procedure
verifies it (`sha256sum -c` before extracting) and refuses to
restore on a mismatch. The restore drill now checks that the
good checksum passes and a tampered copy fails. (3) **Restore
drill wired into the release flow:** `e2e/e2e.py` now runs
`restore-drill.py` as its final step (host only), so a future
`backup.sh` change that breaks the restore fails the release
instead of being found mid-restore on the Pi. (4) `build.sh`
assembles `dist.new/` and swaps it in on success instead of
`rm -rf dist` first, so a failed build leaves the last good
package untouched. (5) Docs: 20 MB export cap (re-import an
over-20 MB export via a `backup.sh` restore, not via upload)
and expected sync-log growth (~266 bytes/envelope, ~2 MB/year
at 20 edits/day; messages are never pruned, matching upstream).
Deliberately NOT done in v0.1.6, per the audit: WatchdogSec /
sd_notify (harmful without sd_notify integration), message-log
pruning (breaks clients with an old `since`), non-JSON
plain-text errors (round-1, deliberately unfixed),
`X-Forwarded-For` rate-limit changes (needs the real Pi).

**M2.7 (2026-12-10, v0.1.7) — round-4 audit fixes (connection +
upgrade reinforcement).** The round-4 audit
(`../files/relay-usage-audit-round4.md`) found no blocker and
re-opened two earlier fixes as partial; this release does only
its five "do first" items: (1) **Clock fix, for real (R4-M1).**
Correction to M2.5: `time-sync.target` alone does NOT wait for a
synced clock — it is reached as soon as timesyncd starts — so
the v0.1.5 fix probably never bit. `install.sh` now enables
`systemd-time-wait-sync.service` where it exists (the oneshot
unit that actually waits until the kernel clock is synchronised
and holds `time-sync.target` until then), and
`actual-relay.service` also Wants/After it, so the relay only
starts once the clock is synced. This assumes systemd-timesyncd
is the NTP service (Raspberry Pi OS default). **No-network
behaviour:** if the Pi boots with no network, time-wait-sync
never completes and the relay does not start at all until NTP
syncs the clock. That is the deliberate trade-off — with a wrong
clock every sync would fail `clock-drift` anyway, so starting
broken buys nothing, and a relay that is down is diagnosable
(check the network, not the relay). Once started, later NTP loss
does not stop the relay. Where the wait unit does not exist
(older systemd) install continues and the service file's
Wants/After on it are harmless no-ops, but the clock gap stays
open. Still Pi-only to prove: pull power, reboot, check syncs
work immediately once the service is up. (2) **Change-password
atomicity (R4-M13).** The hash update and the session revocation
are now one rusqlite transaction under one lock acquisition
(`AccountDb::change_password`); v0.1.6 did them as two separate
steps, leaving a crash window where the password had changed but
old sessions stayed valid. Tested: login twice, change password,
both tokens 401, re-login works. (3) **Encrypted-upload limit
50 MB (R4-M2 + R4-L1).** Upstream allows 50 MB for
`application/encrypted-file` uploads
(`syncEncryptedFileSizeLimitMB`) and the official client sends
every upload with that content type, so a 21 MB budget failed
on the relay's 20 MB cap even though upstream accepts it. The
upload handler now enforces the limit while buffering —
20 MB general, 50 MB for encrypted-file — so an over-limit
upload returns the JSON `file-too-large` error instead of
axum's plain-text 413. Tested: 21 MB encrypted upload succeeds,
21 MB plain and 51 MB encrypted uploads 413 with JSON
`file-too-large`. (4) **API fallback allowlist (R4-M9).** Every
first segment upstream mounts in `app.ts` (26.12.0) —
`/api-keys`, `/gocardless`, `/simplefin`, `/pluggyai`, `/akahu`,
`/enablebanking`, `/secret`, `/cors-proxy`, `/openid`, `/mode`,
`/metrics` (plus `/info`, `/health`) — now returns JSON 404,
never the SPA `index.html`. The web client's Settings → API
keys page does `response.json()` on the reply and showed
"Failed to load API keys" on HTML; a future client route under a
new first segment called at startup would have broken login the
same way. Unknown non-API paths (`/login`, `/budget/<id>`) still
serve the SPA. (5) **Install rollback reinforcement (R4-M4 +
R4-M5).** Every critical install step is now guarded, so a
failure at any point (copying the binary/web/service files,
daemon-reload, enable, health wait, version check) rolls back
instead of exiting with the relay stopped and a partial install
— POSIX sh (dash) has no ERR trap, so the guards are explicit
`|| fail_with_rollback` checks. Rollback now also saves and
restores `.prev` copies of the service file, backup service +
timer and `backup.sh` (a bad new `.service` file used to persist
and break rollback's own start), and verifies what it restored:
the running version after rollback must be the version that was
running before the install, not just "answers /health".
`e2e/install-rollback-test.sh` now covers 6 scenarios (fresh
install, version mismatch, never comes up, enable failure, bad
service file, copy failure) — 45 checks, all passing.
Deliberately NOT done in v0.1.7, per the audit: R4-M3
(single-threaded runtime), R4-M6–M8 (atomic install, web/
version tie, `.prev` integrity), R4-M14 (cache headers),
R4-M11 (schema-version marker) — all still open, see the
round-4 report's "Next" list.

**M2.8 (2026-12-10, v0.1.8) — relay UI: API-keys stub + /relay
info page.** From the relay UI inventory
(`../files/relay-ui-unimplemented-features.md`): (1) `GET
/api-keys` now returns upstream's empty-list shape
`{"status":"ok","data":[]}` (authenticated, `X-Actual-Token`),
so Settings → Security shows the client's own "No API keys
found for this budget." empty state instead of the red "Failed
to load API keys" error on every visit. POST/DELETE stay
unimplemented (405 / 404 JSON) — a fake key would be worse
than an honest error. (2) `GET /relay` is a plain script-free
HTML page saying what the relay is and what it does not do
(no bank sync, no API keys, no OpenID, no multi-user), with a
link back to `/`. Deliberately NOT done: the banner/button
injection inside the React UI — that needs a MutationObserver
script plus service-worker cache handling and re-verification
on every Actual upgrade, so it stays the maintainer's call. Bank sync
and OpenID keep their honest 404 JSON errors.

**M2.9 (2026-12-12, v0.1.9) — fail-safe notice for the dead
buttons.** the maintainer approved a version of the injection with two
conditions: nothing to redo at each Actual upgrade, and nothing
that can break the UI. Design (verified against pinned 26.12.0
source, addendum in
`../files/relay-ui-unimplemented-features.md`): (1) `/openid/*`
404s now carry the descriptive reason
`openid-not-built-into-this-relay`, which the client
interpolates into its error message — "(ref:
openid-not-built-into-this-relay)" instead of "(ref:
not-found)" (never HTTP 500; the client forces that reason to
"internal"). Bank sync swallows the reason in its error mapper,
so it is covered by (2): the relay injects
`<script src="/relay-notice.js" defer>` into `index.html` **at
serve time** — the built client files on disk are never
modified — and serves the script itself. One capture-phase
delegated click listener matches the five Bank Sync "Set up"
buttons (exact label, scoped by a provider name in an ancestor),
the OpenID button (stable `id="start-using"`, label fallback)
and "Add key"; on a match it stops the click before React sees
it and shows a small toast ("Bank sync isn't part of this
relay…") instead of opening the dead setup wizard — no
credentials typed, no React DOM mutated. `sw.js` is served with
its `index.html` precache revision rewritten (`-relay1`
suffix, deterministic, no-op if the pattern is absent) so
existing installs refetch the injected index instead of serving
the original from the service-worker precache forever; the
transformed `index.html`/`sw.js` and the script are served
`no-cache`. Fail-safe: if a future client renames those labels
(English matching only) or restructures Settings, nothing
matches and the buttons behave exactly as before v0.1.9; if the
labels stay, it keeps working through upgrades untouched. At
most a label grep when the monthly release check reports a new
Actual version. Not verified without the live UI: toast
appearance in themes and the service-worker update flow
(incl. the one-time "update ready" prompt) on an existing
install.

**M2.10 (2026-12-12, v0.1.10) — full UI sweep, extended notice
coverage.** the maintainer asked for every other button that is not backed
by the relay to get the same "not built on purpose" notice, built
without a prior approval list. Full sweep of the pinned 26.12.0
client (classification in
`../files/relay-ui-unimplemented-features.md`, addendum
2026-12-12 (2)): everything else either works on the relay
(sync, E2EE, budget create/rename/duplicate/delete/import/export,
password, local features incl. experimental reports), is correctly
hidden (multi-user, OpenID login, Electron-only Backups), or is an
external-internet feature (theme catalog, news, update check —
left alone). The remaining dead entry points were all bank sync:
"Link account" (account ⋮ menu, Bank Sync page rows, mobile list),
"Set up bank sync" (Add account modal), "Link bank account" and
"Edit setup" (provider cards; unreachable while unconfigured,
covered as defence-in-depth) and the account-header "Bank Sync"
button (only for accounts linked on a previous server; the
sidebar/settings nav entries with the same text are links, not
buttons, and are never matched). The notice script now intercepts
all of them with the same toast and the same fail-safe properties
as M2.9. Deliberately not intercepted: the Bank Sync page itself
(it lists accounts/link status; its dead buttons are covered),
"Edit"/"Unlink account" for previously-linked accounts (they work
locally), and the automatic-syncing interval select (the pref
saves fine; background attempts fail silently). Also, every
deliberately-unimplemented API segment now returns a descriptive
404 reason — `bank-sync-not-built-into-this-relay`,
`api-keys-not-built-into-this-relay`,
`multi-user-not-built-into-this-relay`,
`cors-proxy-not-built-into-this-relay`, alongside the existing
OpenID one — so other clients and devtools also show "not built
on purpose" instead of `not-found` (the web client's bank-sync /
API-key error mappers swallow reasons; the notice script covers
those buttons). POST /api-keys stays 405. Includes all of v0.1.9;
install v0.1.10 instead of v0.1.9.

**M2.11 (2026-12-13, v0.1.11) — Bank Sync page calm + notice
actually reaches existing installs.** the maintainer installed v0.1.10
and sent a screenshot: provider cards rendered "Not configured"
correctly, but stacked red "Something internally went wrong…"
toasts appeared and no relay notice. Two root causes. (1) The
page calls `POST /{gocardless,simplefin,pluggyai,akahu,
enablebanking}/status` on load; four of the client's five
status hooks have no try/catch (only Enable Banking's does), so
each descriptive-404 rejection became an unhandled rejection →
red toast. Fix: truthful status stubs — authenticated,
upstream shape `{"status":"ok","data":{"configured":false}}`
(SimpleFIN/Pluggy.ai also `"source":null`), same pattern as the
M2.8 `/api-keys` empty-list stub. Read/status only: setup/link/
mutation endpoints (`/secret`, `create-web-token`, `configure`,
…) stay descriptive 404s and the click notice still covers the
buttons; no credential is ever accepted. (2) The notice script
had not loaded: the client registers its service worker with
`registerType:'prompt'`, so the M2.9 revision rewrite installed
a *waiting* worker that only activates if the user accepts the
in-app update prompt — until then the old worker serves the
original uninjected precached `index.html`. Fix: served `sw.js`
now carries revision suffix `-relay2` plus an appended
`skipWaiting()` + `clients.claim()` activation snippet (only
when the Workbox precache pattern is recognised, otherwise
served exactly as built), so the new worker activates
immediately and the next normal reload serves the injected
index — no hard refresh or cache clear needed. Safe because
every hashed bundle is byte-identical to upstream; only
`index.html` differs (the script tag). Verified in headless
Chromium, fresh profile and simulated pre-injection-SW upgrade
(`e2e/browser-check-banksync.mjs`, 28 PASS): calm Bank Sync
page, no toasts, "Set up"/"Link account" show the notice.
Install v0.1.11, then reload the web client normally once or
twice; the notice appears without clearing site data.

**M2.12 (2026-12-13, v0.1.12) — one toast remained; full sweep.**
the maintainer installed v0.1.11: the stack of red toasts became one.
Reproduction with full network/console capture (fresh profile,
8 accounts; and pre-v0.1.9-SW upgrade) found NO failing request
on the Bank Sync page in v0.1.11 — all five status stubs answer
200, zero same-origin HTTP >=400, zero pageerrors, every dead
button intercepted. The remaining toast could not be reproduced
as a relay response; the plausible causes are a page that had
only reloaded once (old SW still serving the uninjected index,
so no notice) and/or a toast left from before the install /
the relay restart during install (any loot-core handler
rejection, e.g. a sync attempt while the relay restarted,
shows that same generic toast). Hardening shipped anyway:
(1) served `sw.js` revision suffix `-relay3` and the activation
snippet now also navigates open windows once (cache-guarded,
only windows controlled by the old worker), so the upgrade
lands on the injected index without a second manual reload
being load-bearing; (2) `GET /secret/:name` is now a truthful
authenticated upstream-shape 404 `key not found` (relay stores
no secrets; `POST /secret` still descriptive 404, no credential
ever accepted). Verified to the maintainer's bar in headless Chromium
(`e2e/browser-check-settings.mjs`, **170 PASS, 0 FAIL**): every
Settings page (General incl. Security/OpenID/API keys,
Schedules, Payees, Tags, Rules, Bank Sync, Advanced,
Experimental) zero toasts / zero failed requests / zero
pageerrors in fresh AND upgrade scenarios; every dead entry
point (5x Set up, every Link account row, Add-account
"Set up bank sync", OpenID start, Add key) shows the notice,
opens no wizard, no toast, no failed request; upgrade reaches
notice-loaded calm state within 2 normal reloads. Install
v0.1.12, reload normally twice, open Settings -> Bank Sync:
five "Not configured" cards, no red toast, Set up / Link
account show the dark relay notice.

**M2.14 (2026-12-13, v0.1.14) — banners on unimplemented
surfaces.** With the Bank Sync page calm on v0.1.13, the maintainer
wanted the explanation visible rather than silent "Not
configured" cards, on every unimplemented surface. The notice
script now shows a banner on Settings -> Bank Sync ("Bank
sync isn't part of this relay — it's a small sync-only
server, so these providers can't be set up here.") and on the
Security section of Settings -> General while it is in view
("API keys and OpenID aren't part of this relay — it's a
small sync-only server with password login only, so they
can't be set up here."). Banners are fixed strips appended to
`<body>` outside `#root` with matching `padding-top` reserved
on `<body>`: they cover no content, block no clicks, and
never mutate React-owned DOM. Colours come from the client's
theme variables (`--color-notice*`), following light/dark/
custom themes. Multi-user stays correctly hidden; button/
modal-only entry points keep their click notices. Verified:
headless settings sweep **235 PASS, 0 FAIL** (fresh + upgrade,
SPA/scroll in/out, no duplicates), cargo 56/56, clippy 0,
host/QEMU E2E, install-rollback 45/45.

## What M1+M2 does

- `GET /health` — `{"status":"ok", "milestone":"M1+M2", ...}`.
- Account (single user, password only, no OpenID/multi-user):
  `GET /account/needs-bootstrap`, `POST /account/bootstrap` (first-run
  password setup), `POST /account/login` →
  `{"status":"ok","data":{"token":"<uuid>"}}`,
  `GET /account/validate`, `POST /account/logout`,
  `POST /account/change-password` (current password always required;
  since M2.6 a password change revokes ALL sessions, including the
  caller's own — matching upstream — so the client must log in again),
  plus (M2.1) `GET /account/get-user` (same object as validate),
  `GET /account/login-methods`, `GET`/`POST /account/server-prefs`,
  plus (M2.2) `GET /info`, `GET /admin/owner-created/`. Since
  M2.4, `GET /info` reports `build.version` `26.12.0` (the Actual
  version spoken) with an extra top-level `relayVersion` field
  carrying the relay version; `/health` still reports the relay
  version.
  Trailing slashes on API paths are normalised before matching,
  and unmatched API paths return 404 JSON, never `index.html`.
  Passwords are stored only as Argon2id hashes in
  `/data/server-files/account.sqlite`. Logins are rate-limited
  (5 failed attempts per 15 minutes, matching upstream).
- Budget files (test budgets only):
  `GET /sync/list-user-files`, `GET /sync/download-user-file`,
  `POST /sync/upload-user-file` (20 MB limit generally, 50 MB
  for `application/encrypted-file` uploads, atomic write).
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
  links (`/login`, `/budget/<id>`). Since M2.9 the served
  `index.html` carries an injected `<script
  src="/relay-notice.js" defer>` (serve-time only; files on disk
  untouched) and `sw.js` is served with its `index.html`
  precache revision rewritten, so the client's dead Bank Sync /
  OpenID / Add-key buttons show a notice instead of opening
  dead setup wizards — fail-safe if a future client renames
  those labels (see M2.9 above). Every response carries
  upstream's security headers (COOP `same-origin`, COEP
  `require-corp`, production CSP), which the client needs for its
  `SharedArrayBuffer` SQLite worker — verified in a real browser
  (`crossOriginIsolated === true`).
- **Backup:** `backup.sh` (online SQLite backups via python3, then
  a tarball in `/data/backups`, newest 7 kept) runs daily at 03:00
  via `actual-relay-backup.timer`. Restore instructions are in the
  script's header — restore with `tar -xzf … -C /data` (the
  archive holds relative `server-files/...` entries; `-C /`
  would wrongly extract to the filesystem root). Backups live on
  the same SD card — copy them off the Pi for real safety.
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

- `cargo test --release`: **49 passed, 0 failed** — 18 unit tests
  (MurmurHash3 vectors, timestamp parse/hash, Merkle trie vs the
  JS oracle, serializeValue, sync-store dedup/atomic-reject/
  encrypted-verbatim, account-DB round-trips incl. the new
  atomic change-password test, password hash/
  verify, rate limiter) + 23 API tests (M0 flow incl. sync
  validation, needs-bootstrap, empty password, protected
  endpoints, path traversal, 20 MB / 50 MB encrypted upload
  limits with JSON 413s, real web client served
  with COOP/COEP/CSP, security headers on API responses, SPA
  fallback for deep links, web-client assets incl. wasm content
  type, change-password, rate limiting, M2.1 get-user /
  login-methods / server-prefs incl. 401-JSON-never-HTML,
  M2.2 active=1 integer / `/info` / `/admin/owner-created/`,
  trailing-slash + API-fallback + GET server-prefs incl.
  405-JSON and SPA-still-served checks, M2.3 body-token auth:
  each affected endpoint succeeds with only the body token and
  with only the header token, 401s with no/bogus token, and
  actually changes state — create-key then get-key returns the
  new key, rename sticks, reset clears the group id, delete
  marks the file deleted, M2.4 audit fixes: `/info`
  build.version 26.12.0 with top-level relayVersion, delete of an
  unknown/already-deleted file returns plain-text 400
  `file-not-found`, 401s carry details `token-not-found`,
  re-upload without a group header is rejected 400
  `file-has-reset` while a group exists and accepted after a reset,
  M2.7 audit fixes: 21 MB encrypted upload succeeds, 21 MB plain
  and 51 MB encrypted uploads 413 JSON `file-too-large`, every
  upstream first segment returns JSON 404 never HTML, M2.8
  API-keys stub + `/relay` page: unauthenticated list 401,
  authenticated list 200 `{"status":"ok","data":[]}`, POST 405,
  DELETE 404, `/relay` 200 HTML naming the unsupported features
  and script-free)
  + 8 sync tests (Node-oracle protobuf round-trip incl. exact
  Merkle JSON string, two-client convergence, conflicting edits
  both stored in timestamp order, encrypted-envelope verbatim
  round-trip, validation errors, old-format rejection, reset
  flow, full M2 file-management flow).
  `cargo clippy --release --all-targets`: **0 warnings**.
  M2.3 live check against the host binary on port 5007 (temp
  data dir, test budget only): bootstrap/login, upload, then
  get-key / create-key / rename / reset / change-password /
  server-prefs / delete each 200 with only the body token, 200
  with only the header token, and 401 JSON with no token;
  get-key after create-key returns the stored key; `/health`
  version `0.1.3`. QEMU E2E was **not** re-run for M2.3 (the
  ARM binary was rebuilt the same way as M1+M2/M2.1/M2.2; the
  new auth path is covered by the API tests, host E2E and the
  live host check).
  M2.4 live check against the host binary on port 5007 (temp
  data dir, test budget only): `/info` build.version `26.12.0`
  with relayVersion `0.1.4`, `/health` version `0.1.4`; 401s
  carry details `token-not-found`; re-upload without a group
  header is rejected 400 `file-has-reset` while a group exists,
  accepted with the right group, and accepted again after a
  reset with a fresh group; delete of an unknown file and of an
  already-deleted file returns plain-text 400 `file-not-found`.
  QEMU E2E was **not** re-run for M2.4 either (same rebuild path;
  the new behaviour is covered by the API tests, host E2E and
  the live host check).
  M2.7 live check against the host binary on port 5007 (temp
  data dir, test budget only): `/health` version `0.1.7`,
  `/info` build.version `26.12.0` with relayVersion `0.1.7`;
  login twice, change password, both old tokens 401, re-login
  with the new password works; 21 MB encrypted upload succeeds
  (groupId returned), 21 MB plain and 51 MB encrypted uploads
  413 with JSON `file-too-large`; every upstream first segment
  (`/api-keys`, `/gocardless`, `/simplefin`, `/pluggyai`,
  `/akahu`, `/enablebanking`, `/secret`, `/cors-proxy`,
  `/openid`, `/mode`, `/metrics`, `/api-keys/`) returns 404
  JSON `not-found`, never HTML; `/login` and `/` still serve the
  SPA. All 38 checks passed. The install-rollback reinforcement
  is covered by `e2e/install-rollback-test.sh` (6 scenarios, 45
  checks, all passing) — it runs the real install.sh with stub
  systemctl/curl. QEMU E2E was **not** re-run for M2.7 (same
  rebuild path; the new behaviour is covered by the API tests,
  host E2E and the live host check). The post-power-cut clock
  behaviour is still Pi-only to prove.
  M2.8 live check against the ARM binary under QEMU on port 5007
  (temp data dir, test budget only): `/health` version `0.1.8`,
  `/info` build.version `26.12.0` with relayVersion `0.1.8`;
  authenticated `GET /api-keys` returns exactly
  `{"status":"ok","data":[]}`, no token 401, bad token 401, POST
  405, DELETE 404; `GET /relay` returns 200 `text/html`,
  script-free, naming Bank sync / API keys / OpenID / Multi-user
  and the pinned client 26.12.0; `/` still serves the real
  client. QEMU E2E re-run for M2.8: all checks passed. (Note:
  the M2.7 sentence above saying `/api-keys/` returns 404 is
  superseded — since M2.8 the bare `GET /api-keys` is the stub;
  only its sub-paths still 404.)
  M2.1 live check against the host binary: `GET /account/get-user`
  with a token returns 200 JSON identical to `/account/validate`;
  without a token 401 JSON `unauthorized`; `GET
  /account/login-methods` returns `[{"method":"password"}]`; `POST
  /account/server-prefs` returns 200 with object prefs, 400
  `invalid-prefs` without them, 401 without a token.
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
  (also in `dist/`), v0.1.4, **2,627,288 bytes**, stripped, SHA-256
  `417e400ecc24a4bbadccfa71e8ddb8b77d033ca92525367218e37df9c97f8aa6`
  (v0.1.3 was 2,624,728 bytes, SHA-256
  `f6e0199cc0e2f9f4f2836484f891ff909d2a32601d866729c63061e5cd5746ea`).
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

**Reinstalling / updating an already-running relay (M2.1 and later):
stop the service first, or the copy fails with `Text file busy`
because the running binary cannot be overwritten:**

```sh
sudo systemctl stop actual-relay
sudo ./install.sh
```

Re-running `install.sh` does not touch `/data` or the server
password — an already-bootstrapped relay keeps its password and
its budgets.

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

## Deployment (the maintainer's Pi)

The packaged systemd unit binds **only `127.0.0.1:5006`**
(localhost). The relay is reached exclusively through **Tailscale
Serve on the Pi: `https://<your-host>.ts.net`** (HTTPS,
tailnet only), which proxies to `http://127.0.0.1:5006`. Direct
`http://<pi-ip>:5006` or `http://<your-host>.ts.net:5006`
does **not** connect, by design — that is why the maintainer's earlier
direct-`:5006` curl failed, and it is not a fault. Point the
Actuali / Actual Budget iPhone app at the Serve URL
`https://<your-host>.ts.net` and log in. Check the service
with:

```sh
sudo systemctl status actual-relay
sudo journalctl -u actual-relay -f
curl http://127.0.0.1:5006/health
```

**What you still have to tweak on the Pi (small things only):**
- **Server password** — set at install time (see above); change
  later from the app (Settings → change password) or via
  `POST /account/change-password`.
- **Pi address / Tailscale Serve** — the relay is only on
  localhost; the address that matters is the Tailscale Serve URL
  `https://<your-host>.ts.net` (see "Deployment" above).
  If Serve is ever reconfigured, point the app at the new Serve
  URL, never at `:5006` directly.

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
stop the relay, **delete stale WAL sidecars first**
(`rm -f /data/server-files/*.sqlite-wal /data/server-files/*.sqlite-shm
/data/user-files/*.sqlite-wal /data/user-files/*.sqlite-shm`), unpack a
backup over `/data`, fix ownership, start it — exact commands are in
the script's header. The WAL deletion is what makes the restore a
true rollback: after a crash or power cut a stale WAL would otherwise
replay post-backup writes over the restored database and resurrect
budgets created after the backup (round-2 audit §7, fixed in v0.1.5,
regression-tested by `e2e/restore-drill.py`). Also export
from the app (Settings → Export Data) on a schedule — that export
is the only artifact that survives losing both server and
encryption password.

**Backup integrity (v0.1.6, round-3 audit §2).** Every backup
archive now has a matching `.sha256` file, written by `backup.sh`
right after the tarball and pruned with it. Before restoring,
verify it — `cd /data/backups && sha256sum -c
actual-relay-<stamp>.tar.gz.sha256` — and refuse to restore on a
mismatch; use the next-newest backup instead. A truncated archive
fails loudly at extract time, but a silently bit-rotted one passes
`tar -tzf` and would otherwise only be found mid-restore.

**Export / import and the upload caps (round-3 audit §5,
updated v0.1.7, round-4 audit R4-M2).** The relay's upload cap
is 20 MB generally and 50 MB for `application/encrypted-file`
uploads, matching upstream's defaults exactly (`fileSizeLimitMB`
20, `syncEncryptedFileSizeLimitMB` 50) — and the official client
sends every upload as `application/encrypted-file`, so a
re-imported export zip up to 50 MB now works through the relay.
An exported budget zip over 50 MB still cannot be re-imported
through the relay's upload — that is upstream behaviour, not a
relay bug. If your exported zip is over 50 MB, re-import it via
a `backup.sh` restore instead, which has no size limit.

**Sync log growth (round-3 audit §6, measured).** Sync messages
are never pruned — upstream does not prune them either, and
pruning would break any client whose `since` predates the prune
point. Measured: ~266 bytes stored per envelope, so at 20 edits
a day the log grows ~2 MB/year (at 100 edits a day, ~10
MB/year). A non-issue for a decade on any SD card; a reset
(`reset-user-file`) vacuums the log for a file.

## Next step (M3 — needs the maintainer's explicit go-ahead)

M3 is the real-budget cutover and is **explicitly out of scope**
until the maintainer says so. When he does: export the real budget from
the home server, import it into a fresh budget on the relay via
the web client, verify balances/transactions match, then switch
the iPhone app to the relay and keep the old server untouched
until the relay has proven itself for a few weeks. Do not delete
or migrate the home server as part of M3.
