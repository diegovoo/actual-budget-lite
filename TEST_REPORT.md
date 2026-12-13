# M1+M2 Test Report — actual-relay

Date: 2026-12-08 (M2.1 addendum: 2026-12-09; M2.2 addendum: 2026-12-09; M2.3 addendum: 2026-12-09; M2.4 addendum: 2026-12-09; M2.5 addendum: 2026-12-09; M2.6 addendum: 2026-12-09; M2.7 addendum: 2026-12-10; M2.8 addendum: 2026-12-10; M2.9 addendum: 2026-12-12; M2.10 addendum: 2026-12-12; M2.11 addendum: 2026-12-13; M2.12 addendum: 2026-12-13; M2.13 addendum: 2026-12-13; M2.14 addendum: 2026-12-13; M2.15 addendum: 2026-12-13). Code: `~/workspace/goals/actual-budget-pi-zero-w/code/`

## M2.15 addendum (2026-12-13, v0.1.15) — greyed dead buttons

the maintainer picked Option 2 (grey out dead buttons) on top of the
M2.14 banners. **Change:** notice script factors the click
matcher into `deadButtonMessage()` and greys every button it
matches (class `actual-relay-dead`: opacity .45,
grayscale(.6), not-allowed cursor, aria-disabled; still
clickable, no disabled/pointer-events). Existing 400 ms poll
re-applies after SPA navigation/React re-renders. Working
controls never match the matcher, so are never greyed.

**Caught by the sweep:** first run applied the class with no
visual effect (computed opacity 1) — `DEAD_CLASS` var was
assigned after the first `syncUi()` call, stylesheet read
`.undefined`. Fixed by declaring it at the top; sweep now
asserts computed opacity/cursor per button.

**Tests:** cargo **56/56**, clippy 0 warnings. Host E2E
**65 PASS** + restore drill OK. Install-rollback **45/45**.
QEMU E2E all checks (ARM binary 2,676,440 bytes, max glibc
GLIBC_2.30, SHA-256 in dist/SHA256SUMS). Headless settings
sweep **298 PASS, 0 FAIL** — every dead button greyed with
computed opacity<1/not-allowed/aria-disabled and no disabled
attribute (Link bank account keeps the client's own disabled
state), nav Bank Sync link + Add account asserted not
greyed, synthetic matcher cases (account-header "Bank Sync"
greyed; Edit/Unlink/Add account/unscoped "Set up"/nav link
not greyed), clicks still notice-only with no wizard/toast/
failed request, banners unchanged, fresh + upgrade (<=2
normal reloads). Screenshots (Bank Sync + Security with
greyed buttons) saved with the package in
`your_files/actual-budget-pi/`. `dist/VERSION` = 0.1.15.

## M2.14 addendum (2026-12-13, v0.1.14) — banners on unimplemented surfaces

the maintainer on v0.1.13: Bank Sync calm, no toast. Request: visible
explanation instead of silent "Not configured" cards, expanded
to every unimplemented surface. Inventory re-verified against
26.12.0 classification: rendered surfaces are Bank Sync page
and Security section (API keys + OpenID) on Settings ->
General; multi-user correctly hidden (left hidden, asserted);
Backups Electron-only hidden; theme catalog/news/update are
external-internet; remaining dead entry points are
button/modal-only and keep click notices.

**Change:** notice script gains a banner system. Bank Sync
banner on route `/settings/bank-sync`; Security banner on
`/settings/general` only while the section (anchored on
`#start-using`, fallback "Add key" button) is in the viewport.
Fixed strips on `<body>` outside `#root`, `padding-top`
reserved on `<body>` while shown, `pointer-events:none`,
colours via `--color-noticeBackground/Text/Border` theme
variables with literal fallbacks. 400 ms visibility poll:
SPA navigation and scrolling in/out, exactly-once, fail-safe.

**Tests:** cargo **56/56**, clippy 0 warnings. Host E2E
**65 PASS** + restore drill OK. Install-rollback **45/45**.
QEMU E2E all checks (ARM binary, max glibc GLIBC_2.30).
Headless settings sweep **235 PASS, 0 FAIL** — every Settings
page zero toasts/failed requests/pageerrors, each banner
present exactly once on its surface and absent elsewhere,
SPA into/out of Bank Sync without reload, Security banner
scroll in/out, dark-scheme reload, fresh + upgrade scenarios.
Screenshots (light Bank Sync, dark Bank Sync, Security)
saved with the package in `your_files/actual-budget-pi/`.
ARM binary 2,673,368 bytes, SHA-256 in dist/SHA256SUMS.
`dist/VERSION` = 0.1.14.

## M2.13 addendum (2026-12-13, v0.1.13) — status dual-auth

**Hypothesis checked first:** client sends token in JSON body
for bank-sync status, stubs header-only -> 401 -> toast.
**Disproved for pinned 26.12.0 web client** from upstream
source in `upstream-build/actual-26.12.0`: loot-core
`packages/loot-core/src/server/accounts/app.ts`
goCardlessStatus (L877), simpleFinStatus (L898),
pluggyAiStatus (L921), akahuStatus (L944),
enableBankingStatus (L1047) each
`post(serverConfig.X_SERVER + '/status', {}, {"X-ACTUAL-TOKEN": userToken})`
(SimpleFIN/Pluggy.ai add `X-Actual-File-Id`);
`server/post.ts` post() sends body as given, adds only
Content-Type. Built asset `web/kcab/kcab.worker.*.js` matches.
So header-only stubs were correct for this client and headless
checks were not masking an auth mismatch.

**Change shipped:** five status stubs accept header OR body
token (`require_session_with_body_token`, upstream
validateSession parity); empty/missing/non-JSON body tolerated;
401/405/mutation-404 behaviour unchanged; auth failure logs
journal warning with provider + auth-source presence (no token
values). Audit of other stubs: `GET /api-keys`
(auth/api-keys.ts) and `GET /secret/:name` (checkSecret) are
header-token in client source — unchanged. Body-token routes
already dual-auth since v0.1.3.

**Tests:** new body-token-only/invalid/empty-body/header+empty
cases for all five stubs in `bank_sync_status_stubs`. Cargo
**56/56**, clippy 0. Host E2E all checks + restore drill OK.
Install-rollback all checks. QEMU E2E all checks. Headless
settings sweep **170 PASS, 0 FAIL** (health 0.1.13).
ARM binary SHA-256 in dist/SHA256SUMS. `dist/VERSION` = 0.1.13.

**Not verified / honest caveat:** the maintainer's toast root cause is
still not observed. If it persists on v0.1.13, journal warning
presence/absence + DevTools Network will name the failing
request; do not ship another blind fix.

## M2.12 addendum (2026-12-13, v0.1.12) — full settings sweep

**Report:** the maintainer installed v0.1.11 (health 0.1.11); Bank Sync
screenshot showed ONE red toast (down from a stack). He demanded
100% fixed or not at all.

**Reproduction:** `e2e/browser-check-banksync.mjs` extended with
full network/console/pageerror capture; fresh profile (8
accounts) and pre-v0.1.9-SW upgrade: all five status stubs 200,
zero same-origin HTTP >=400, zero pageerrors, zero toasts,
every Set up / Link account click intercepted. The single
remaining toast was NOT reproducible as a relay response in
either scenario. Code audit: that toast is loot-core's generic
`server-error` notification (any handler rejection without
catchErrors); Bank Sync load fires only the five status hooks.
Plausible causes: one-reload page (old SW, uninjected index),
leftover pre-install toast, or a sync attempt during the
install restart. Stated honestly rather than inventing a cause.

**Hardening shipped:** `sw.js` suffix `-relay3`, activation
snippet navigates old-worker-controlled windows once
(cache-guarded) after skipWaiting/claim; `GET /secret/:name`
authenticated upstream-shape 404 `key not found`.

**Tests:** cargo **56/56**, clippy 0 warnings. Host E2E
**65 PASS** + restore drill OK. Install-rollback **45/45**.
QEMU E2E **all checks passed**. Headless Chromium full sweep
(`e2e/browser-check-settings.mjs`, new): **170 PASS, 0 FAIL** —
all Settings pages (General/Security, Schedules, Payees, Tags,
Rules, Bank Sync, Advanced, Experimental) zero toasts, zero
failed requests, zero pageerrors; every dead entry point
(5x Set up, Link account rows, Add-account Set up bank sync,
OpenID start, Add key) notice-only, no wizard/toast/failed
request; fresh + upgrade (notice within 2 normal reloads, no
hard refresh). Screenshots in /tmp/relay-shots/. ARM binary
2,663,384 bytes, max glibc GLIBC_2.30, SHA-256
`694adf09456319db5500b081f2cb2e6846eabd1dc82c5d33e6b9b71e4c228094`.
`dist/VERSION` = 0.1.12.

**Not verified:** the maintainer's actual browser profile/budget (E2EE
on, real data) — simulations used fresh test budgets; Spanish
labels; Actuali. If a toast still appears after two reloads on
v0.1.12, it is not a Bank Sync status call; browser console /
relay journal at that moment would identify it.

## M2.11 addendum (2026-12-13, v0.1.11) — Bank Sync page calm + SW activation

**Diagnosis:** the maintainer installed v0.1.10 (health 0.1.10) and sent
a screenshot of Settings → Bank Sync: five provider cards
"Not configured" with Set up / Link account buttons, stacked
red "Something internally went wrong…" toasts, no relay notice.
(1) Toasts: the page calls
`POST /{gocardless,simplefin,pluggyai,akahu,enablebanking}/status`
on load (loot-core `accounts/app.ts` `goCardlessStatus` &c. via
`useGoCardlessStatus`/`useSimpleFinStatus`/`usePluggyAiStatus`/
`useAkahuStatus`/`useEnableBankingStatus`). Verified in pinned
26.12.0 source: four hooks have no try/catch (only Enable
Banking's does), so each descriptive-404 rejection was an
unhandled rejection → red toast. The inventory note's earlier
"cards just stay Not configured" missed the global toast.
Upstream status handlers all answer
`{"status":"ok","data":{"configured":<bool>}}` (SimpleFIN and
Pluggy.ai add `"source"`); loot-core `post()` unwraps `.data`.
(2) Notice missing: client registers SW with
`registerType:'prompt'` (`vite.config.mts`,
`browser-preload.js` `registerSW({immediate:true,
onNeedRefresh})`); Workbox's worker calls `skipWaiting()` only
on a `SKIP_WAITING` message, so the M2.9 revision rewrite
installed a waiting worker and the old worker kept serving the
uninjected precached `index.html`.

**Fix:** (1) Authenticated status stubs for the five providers:
`configured:false` (+`source:null` for SimpleFIN/Pluggy.ai),
401 `token-not-found` unauthenticated, JSON 405 on wrong
method, trailing slash normalised; setup/link/mutation
endpoints unchanged descriptive 404s. (2) Served `sw.js`:
revision suffix `-relay1` → `-relay2` plus appended
`skipWaiting()`/`clients.claim()` activation snippet, only
when the precache pattern is recognised (unrecognised `sw.js`
served as built — existing no-op test still passes).

**Tests:** `cargo test --release`: **56 passed, 0 failed** —
22 unit (SW rewrite: relay2 suffix, snippet appended once,
v0.1.10 `-relay1` input upgrades, no-op forms unchanged) +
26 API (new `bank_sync_status_stubs`: per-provider shape,
source presence/absence, unauthenticated 401, bad token 401,
GET 405, trailing slash, mutation endpoints still descriptive
404; status endpoints removed from the 404 list in
`relay_notice_injection_and_openid_reason`, SW assertions
updated; version assertions 0.1.11) + 8 sync. Clippy
`--release --all-targets`: 0 warnings. Host E2E
(`e2e/e2e.py`): **65 PASS** (7 new: notice injection, sw.js
relay2+skipWaiting, five status stubs) ending "Restore drill
OK". Install-rollback: **45/45**. QEMU E2E (ARM binary):
**all checks passed**. Headless Chromium
(`e2e/browser-check-banksync.mjs`, new): **28 PASS** —
scenario A fresh profile (login, create budget + account,
Bank Sync page calm, no toasts, no same-origin HTTP ≥400,
"Set up"/"Link account" show notice, no wizard); scenario B
upgrade (phase 1 original index/sw served by a static proxy:
old SW active+controlling, no notice script; phase 2 relay
serving: two normal reloads → notice script loaded, calm
page, clicks intercepted; no hard refresh, no SW unregister).
ARM binary 2,656,344 bytes, max glibc GLIBC_2.30 (2.31 pin
OK), SHA-256
`d7cf5daebb8c1408d5e257924fbb884a612d86024bc4cadd6ff75df7d68574c4`.
`dist/VERSION` = 0.1.11.

**Not verified:** the maintainer's actual browser profile (the upgrade
scenario is a faithful simulation: original files, real SW
precache, prompt-gated registration); Spanish labels (English
matching only, fail-safe); Actuali behaviour on the new status
stubs (shape is upstream's, authenticated; Actuali does not
show this page). the maintainer installs v0.1.11 himself and reloads
the web client normally once or twice.

## M2.10 addendum (2026-12-12, v0.1.10) — full UI sweep, extended notice coverage

**Diagnosis:** the maintainer asked for every other UI button/feature not
backed by the relay to get the same "not built on purpose"
notice as M2.9, built first and listed after. Full sweep of the
pinned 26.12.0 client against the relay's implemented surface
(classification in `../files/relay-ui-unimplemented-features.md`,
addendum 2026-12-12 (2)). Everything else works on the relay, is
correctly hidden (multi-user, OpenID login, Electron-only
Backups), or is external-internet (theme catalog, news, update
check). The remaining dead entry points were all bank sync:
"Link account" (account ⋮ menu, Bank Sync page rows, mobile
list — all open the provider chooser), "Set up bank sync" (Add
account modal), "Link bank account" / "Edit setup" (provider
cards, unreachable while unconfigured), and the account-header
"Bank Sync" button (only for accounts linked on a previous
server; nav entries with the same text are links, not buttons).

**Fix:** notice script extended to those five labels (exact
English label, button-only, provider-ancestor scoping for
"Set up"/"Edit setup", same toast, same fail-safe properties).
Deliberately not intercepted: Bank Sync page itself,
"Edit"/"Unlink account" (work locally), automatic-syncing
interval select (pref saves; background failures silent),
"Add account" (works). Every unimplemented API segment now
returns a descriptive 404 reason
(`bank-sync-`/`api-keys-`/`multi-user-`/`cors-proxy-`/
`openid-not-built-into-this-relay`); unknown routes under
implemented segments and mode/metrics keep `not-found`;
POST /api-keys stays 405. `/relay` page text updated.

**Tests:** `cargo test --release`: **55 passed, 0 failed** —
22 unit + 25 API (updated: per-segment descriptive reasons in
`upstream_api_segments_return_json_404_never_html`, bank-sync
status/secret reasons and new script labels in
`relay_notice_injection_and_openid_reason`, API-key revoke and
unknown-admin reasons, version assertions 0.1.10) + 8 sync.
Clippy `--release --all-targets`: 0 warnings. Host E2E
(`e2e/e2e.py`): **all checks passed** (58 PASS) ending
"Restore drill OK". Install-rollback test: **45/45**. QEMU E2E
against the ARM binary: **all checks passed**. Live temp
instance on 127.0.0.1:5007 (host): `/health` version `0.1.10`,
`/info` build.version `26.12.0` with relayVersion `0.1.10`,
`POST /openid/enable` → `openid-not-built-into-this-relay`,
`/secret` + `/gocardless/status` →
`bank-sync-not-built-into-this-relay`, `/api-keys/abc` →
`api-keys-not-built-into-this-relay`, `/admin/users` →
`multi-user-not-built-into-this-relay`, `/cors-proxy/x` →
`cors-proxy-not-built-into-this-relay`, `/mode` → `not-found`,
`/` carries the injected script, `/relay-notice.js` contains
the five new labels (`node --check` OK). ARM binary 2,648,280
bytes, ELF 32-bit ARM EABI5, interpreter
`/lib/ld-linux-armhf.so.3`, max glibc GLIBC_2.30 (2.31 pin OK),
SHA-256
`8e70640f6401558498f682bb41305fb8bc4c203adf7408db7dc46884e864c3d7`.
`dist/` 57 MB, `dist/VERSION` = 0.1.10.

**Not verified (needs the live UI on the maintainer's install):** same
as M2.9 — interception + toast in the real app/themes/mobile
layout, service-worker update flow, Spanish labels (English
matching only, fail-safe). Nothing was deployed to the Pi;
the maintainer installs v0.1.10 himself (instead of v0.1.9).

## M2.9 addendum (2026-12-12, v0.1.9) — fail-safe UI notice for dead buttons

**Diagnosis:** v0.1.8 (installed 2026-12-12, E2EE on) left the
Bank Sync provider cards and the OpenID button looking
functional: clicking "Set up" opened a credential wizard that
failed generically ("(ref: failed)"; Enable Banking misleadingly
"Could not validate the credentials…"), and OpenID failed with
"(ref: not-found)". the maintainer approved fixing this only if it needs
no rework at each Actual upgrade and cannot break the UI
(design verified against pinned 26.12.0 source; addendum
2026-12-12 in `../files/relay-ui-unimplemented-features.md`).
Error-message-only cannot cover bank sync: its error mapper
swallows the relay's `reason`; only OpenID interpolates it.

**Fix:** two complementary, fail-safe layers. (1) `/openid/*`
404s carry reason `openid-not-built-into-this-relay` (never
HTTP 500 — the client forces that reason to "internal"), so the
UI shows "(ref: openid-not-built-into-this-relay)". (2)
Click-interception injection: `index.html` is served with
`<script src="/relay-notice.js" defer>` inserted before
`</head>` at serve time (`/`, `/index.html`, SPA deep links;
built files on disk never modified), the relay serves the
script itself, and `sw.js` is served with its `index.html`
precache revision rewritten (`-relay1` suffix, deterministic,
no-op if the pattern is absent) so existing installs refetch
the injected index; transformed responses and the script are
`no-cache`. The script is one capture-phase delegated click
listener matching the five Bank Sync "Set up" buttons (exact
English label, provider name in an ancestor), OpenID
(`#start-using`, label fallback) and "Add key"; on a match it
stops the click before React sees it and shows a toast outside
`#root`. No React DOM mutated. If a future client renames the
labels, nothing matches and behaviour reverts to pre-v0.1.9 —
no rebuild needed at upgrade time.

**Tests:** `cargo test --release`: **55 passed, 0 failed** —
22 unit (incl. 4 new transform tests: injection before
`</head>` + idempotent, no-`</head>` no-op, sw revision
rewrite + idempotent, `revision:null`/absent/unterminated
no-ops) + 25 API (incl. 2 new: `relay_notice_injection_and_
openid_reason` — OpenID enable/config/disable 404 with the
descriptive reason, `/secret` keeps `not-found`, injection +
`no-cache` on `/`, `/index.html`, `/login`, deep link, on-disk
`web/index.html`/`web/sw.js` untouched, script served as
JavaScript with the label/id matchers, served `sw.js` exactly
7 bytes longer than on disk, favicon still served;
`relay_notice_transforms_noop_on_unrecognised_client` —
synthetic no-`</head>` index and pattern-less/`revision:null`
sw.js served byte-identical) + 8 sync. Clippy
`--release --all-targets`: 0 warnings. Host E2E
(`e2e/e2e.py`): **all checks passed** (58 PASS) ending
"Restore drill OK". Install-rollback test: **45/45**. QEMU E2E
against the ARM binary: **all checks passed**. Live temp
instance on 127.0.0.1:5007 (host and ARM-under-QEMU): `/health`
version `0.1.9`, `/info` build.version `26.12.0` with
relayVersion `0.1.9`, `POST /openid/enable` →
`{"reason":"openid-not-built-into-this-relay","status":"error"}`,
`/` and `/login` carry the injected script with `no-cache`,
`/relay-notice.js` 200 `application/javascript` (syntax
checked with `node --check`), `/sw.js` revision
`4f4d77de…-relay1`, favicon 200. ARM binary 2,646,488 bytes,
ELF 32-bit ARM EABI5, interpreter `/lib/ld-linux-armhf.so.3`,
max glibc GLIBC_2.30 (2.31 pin OK), SHA-256
`44c4218a130c633f5e901960ccdee3ae95c7dd8ec5e6a8a20976a3758c0aa9c4`.
`dist/` 57 MB, `dist/VERSION` = 0.1.9.

**Not verified (needs the live UI on the maintainer's install):**
capture-phase interception + toast behaviour in the real app
(React root listener ordering, themes, mobile layout);
service-worker update flow end-to-end on the existing install,
incl. the one-time "update ready" prompt and iOS Safari SW
quirks; exact Spanish labels (English matching only — switching
UI language disables interception, fail-safe). Nothing was
deployed to the Pi; the maintainer installs v0.1.9 himself.

## M2.8 addendum (2026-12-10, v0.1.8) — relay UI: API-keys stub + /relay info page

**Diagnosis:** the relay UI inventory
(`../files/relay-ui-unimplemented-features.md`, 2026-12-10) found
Settings → Security shows a red "Failed to load API keys. Please
try again." banner on every visit (GET /api-keys 404'd), and
there is no honest place in the app that says what the relay
does not do (no bank sync, no API keys, no OpenID, no
multi-user). No server setting can hide those rows — only page
injection can, and that was deliberately not built (see below).

**Fix:** (1) `GET /api-keys` is now a stub returning upstream's
empty-list shape `{"status":"ok","data":[]}`, authenticated with
`X-Actual-Token` exactly as loot-core's `listApiKeys()` sends it
(verified against upstream 26.12.0 `api-keys.ts`); the client
then renders its own "No API keys found for this budget." empty
state. POST stays 405 JSON (`method-not-allowed`), DELETE stays
404 JSON — never a fake key. (2) `GET /relay` returns a small
script-free HTML page (unauthenticated, like `/info`) naming the
unsupported features, with a link back to `/`.

**Tests:** `cargo test --release`: **49 passed, 0 failed** — 18
unit + 23 API (incl. the new `api_keys_stub_and_relay_page`: 401
without a token, 200 + `{"status":"ok","data":[]}` with one,
trailing-slash stub, POST 405, DELETE 404, `/relay` 200 HTML
naming Bank sync / API keys / OpenID / Multi-user, script-free,
pinned client 26.12.0) + 8 sync. QEMU E2E against the ARM binary:
**all checks passed**. Live check against the ARM binary under
QEMU on port 5007 (temp data dir): `/health` version `0.1.8`,
`/info` build.version `26.12.0` with relayVersion `0.1.8`,
authenticated `/api-keys` returns exactly
`{"status":"ok","data":[]}`, bad token 401, POST 405, DELETE 404,
`/relay` 200 `text/html` script-free, `/` still serves the real
client. ARM binary 2,634,072 bytes, SHA-256
`021d58babccfb951058c82b58fff0cf8a4e303d75a098b497f36d16cd066bd5d`.

**Deliberately NOT done:** the banner/button injection
(inventory approach 3) — hiding Bank Sync / OpenID buttons
inside the React UI needs a `MutationObserver` script plus
service-worker cache handling and re-verification on every
Actual upgrade, so it stays the maintainer's call. Patching the built web
files directly was not done either. Includes all of v0.1.7 —
install v0.1.8 instead of v0.1.7 if that is not installed yet.

## M2.7 addendum (2026-12-10, v0.1.7) — round-4 audit fixes, "do first" five

**Diagnosis:** the round-4 usage audit
(`../files/relay-usage-audit-round4.md`, connection + upgrade
reinforcement) found no blocker, but re-opened two earlier fixes
as partial and raised two items to MEDIUM: (1) R4-M1 — the v0.1.5
clock fix (`time-sync.target` in the unit) probably never bit,
because that target is reached as soon as timesyncd *starts*,
not when the clock is synced; only `systemd-time-wait-sync`
actually waits. (2) R4-M13 — change-password did the hash update
and the session revocation as two separate lock acquisitions,
leaving a crash window where the password had changed but old
sessions stayed valid. (3) R4-M2 — the upload route capped every
upload at 20 MB at the axum layer, so a 21 MB budget failed even
though upstream allows 50 MB for `application/encrypted-file`
uploads (and the official client sends every upload with that
content type); the 413 was axum plain text, not JSON (R4-L1).
(4) R4-M9 — `/api-keys` (and every other upstream first segment
the relay does not implement) returned 200 `text/html`
(`index.html`), and the web client's Settings → API keys page
does `response.json()` on the reply. (5) R4-M4 + R4-M5 — rollback
covered only 2 of ~10 install failure points (health wait +
version check), never saved the service file, backup timer or
backup.sh, and never verified what it restored.

**Fix:** (1) `install.sh` enables
`systemd-time-wait-sync.service` where it exists (checked with
`systemctl cat`, non-fatal if enabling fails), and
`actual-relay.service` adds it to `After=`/`Wants=` — a
Wants/After on a unit that does not exist is a harmless no-op,
so installs on systems without it keep working. The no-network
behaviour is documented in README and in the service file:
with no network at boot the relay does not start at all until
NTP syncs the clock (deliberate — a wrong clock fails every
sync with `clock-drift` anyway). Verified the unit's semantics
on the build host (systemd 255: oneshot,
`TimeoutStartSec=infinity`, `Before=time-sync.target`,
`WantedBy=sysinit.target`) and that `systemctl cat` on a
missing unit exits 1; `systemd-analyze verify` on the updated
unit shows no new errors (only the pre-existing "not
executable" note, because `/opt/actual-relay` does not exist on
the build machine). (2) New `AccountDb::change_password(&mut
self, hash)` runs the hash upsert and `DELETE FROM sessions`
in one rusqlite transaction; `change_password` calls it under a
single lock acquisition. New unit test
`change_password_revokes_sessions_atomically` plus the existing
API test (login twice, change password, both tokens 401,
re-login works). (3) The upload route lost its
`DefaultBodyLimit` layer; `upload_user_file` now takes the raw
request and enforces the content-type-aware limit while
buffering with `axum::body::to_bytes` (20 MB general, 50 MB
`application/encrypted-file`), returning JSON `file-too-large`
on overflow. New API tests: 21 MB encrypted upload succeeds;
21 MB plain and 51 MB encrypted uploads 413 with JSON
`file-too-large`. (4) `fallback_handler`'s allowlist now covers
every first segment upstream mounts in `app.ts` (26.12.0):
`account`, `sync`, `admin`, `api-keys`, `gocardless`,
`simplefin`, `pluggyai`, `akahu`, `enablebanking`, `secret`,
`cors-proxy`, `openid`, `mode`, `metrics`, `info`, `health`
— verified against the pinned 26.12.0 source. New API test
`upstream_api_segments_return_json_404_never_html` covers all
18 paths (incl. `/api-keys/` with trailing slash); the SPA
fallback test still proves `/login` and `/budget/<id>` serve
`index.html`. (5) `install.sh` now guards every critical step
with explicit `|| fail_with_rollback` — POSIX sh (dash) has no
ERR trap (`trap: ERR: bad trap`, verified on the build host),
so a trap was not an option — and rollback saves/restores
`.prev` copies of the service file, backup service + timer and
`backup.sh`, then verifies the restored `/health` version
against the version captured before the install started
(`PREVIOUS_VERSION`). `e2e/install-rollback-test.sh` now
covers 6 scenarios (fresh install, version mismatch, never
comes up, enable failure, bad service file, copy failure):
**45/45 checks pass**; its curl stub's `/health` now follows
the installed binary so rollback's version verification is
exercised for real. The bootstrap password prompt is
deliberately NOT guarded by rollback: the install is verified
good by then, and a failed bootstrap must not roll back a
working relay (pre-existing R4-L12 behaviour).

**Tests:** `cargo test --release` **48/48 PASS** (18 unit + 22
API + 8 sync; new: `change_password_revokes_sessions_atomically`,
`upload_encrypted_file_over_20mb_accepted`,
`upload_encrypted_file_over_50mb_rejected_as_json`,
`upstream_api_segments_return_json_404_never_html`;
`upload_over_20mb_rejected` now also asserts the JSON 413
shape; the four hardcoded `0.1.6` version assertions in
`tests/api.rs` were updated to `0.1.7`).
`cargo clippy --release --all-targets`: **0 warnings**. Host
E2E (`e2e/e2e.py`): **all checks passed + restore drill OK**.
Install-rollback test: **45/45 checks pass**. Live temp-instance
check on 127.0.0.1:5007 (fresh temp data dir, test budgets
only): `/health` version `0.1.7`, `/info` build.version
`26.12.0` + relayVersion `0.1.7`; login twice, change password,
both old tokens 401, re-login works; 21 MB encrypted upload
succeeds, 21 MB plain and 51 MB encrypted uploads 413 JSON
`file-too-large`; all 11 upstream first segments (+
`/api-keys/`) return 404 JSON `not-found`, never HTML; `/login`
and `/` still serve the SPA — **38/38 checks passed**. No relay
process left running. QEMU E2E was not re-run for M2.7 (same
rebuild path as before; new behaviour covered by the API tests,
host E2E and the live host check). Still Pi-only to prove: the
post-power-cut clock behaviour (R4-M1/R4-M15), Tailscale Serve
behaviour, and real Pi timings.

## M2.6 addendum (2026-12-09, v0.1.6) — round-3 audit fixes

**Diagnosis:** the round-3 usage audit
(`../files/relay-usage-audit-round3.md`, production-readiness:
recover from backups, survive power cuts and bad upgrades, stay
secure, keep encryption working) ranked one finding as needed
before production-ready: (1) §1 — `change_password` only
updated the password hash; every existing session token stayed
valid forever, so a password changed because it leaked did not
lock out a stolen token, and there was no "revoke all" anywhere
else. Upstream deletes every password session in the same
transaction as the password update
(`accounts/password.js:156-193`), including the caller's own.
(2) §2 — backups had no integrity check: a silently bit-rotted
archive passes `tar -tzf` and is only discovered mid-restore.
(3) §3 — the restore drill existed but nothing ran it, so a
`backup.sh` change could silently break the restore again.
(4) §4 — `build.sh` did `rm -rf dist` before re-assembly, so a
failed build left no package on the build machine. (5)/(6) —
the 20 MB export cap consequence and the expected sync-log
growth were undocumented.

**Fix:** (1) new `delete_all_sessions()` in `src/account_db.rs`
(`DELETE FROM sessions` — the relay has no OpenID and no API
keys, so every session is a password session, exactly
equivalent to upstream's `DELETE … WHERE auth_method =
'password'`), called in `change_password` after
`set_password_hash` succeeds; the caller's own token dies too,
and the client must log in again (the official clients already
expect this). (2) `backup.sh` writes `sha256sum "$ARCHIVE" >
"$ARCHIVE.sha256"` right after the tarball, prunes `.sha256`
files alongside their archives in the newest-7 retention step,
and the restore procedure now verifies with `sha256sum -c`
before extracting and refuses to restore on a mismatch; the
restore drill checks that the good checksum passes and a
tampered copy fails. (3) `e2e/e2e.py` now runs
`restore-drill.py` as its final step (host only — the drill
runs the x86_64 binary, so it is skipped under QEMU). (4)
`build.sh` assembles `dist.new/` and swaps it in on success
(`mv dist dist.old; mv dist.new dist; rm -rf dist.old`), so a
failed build leaves the last good `dist/` untouched. (5)/(6)
README paragraphs on the 20 MB export cap (re-import an
over-20 MB export via a `backup.sh` restore, not via upload)
and sync-log growth (~266 bytes/envelope, ~2 MB/year at 20
edits/day; messages are never pruned, matching upstream).
Deliberately NOT done, per the audit: WatchdogSec / sd_notify
(harmful without sd_notify integration), message-log pruning
(breaks clients with an old `since`), non-JSON plain-text
errors (round-1, deliberately unfixed), `X-Forwarded-For`
rate-limit changes (needs the real Pi).

**Tests:** `cargo test --release` **44/44 PASS** (17 unit + 19
API + 8 sync; new test `change_password_invalidates_all_sessions`
— login twice, change password with token 1, both tokens 401
afterwards, re-login works; the four hardcoded `0.1.5` version
assertions in `tests/api.rs` were updated to `0.1.6` with the
bump — no behaviour change). `cargo clippy --release
--all-targets`: **0 warnings**. Host E2E (`e2e/e2e.py`, now
including the restore drill as its final step): **all checks
passed**. Restore drill (`e2e/restore-drill.py`): **23/23 checks
passed** (was 19/19 — four new checks: `.sha256` written,
`sha256sum -c` passes for the untouched archive and fails for a
tampered copy, checksum verified before extract). Live check
against the host binary on port 5007 (temp data dir, test
budget only): `/health` version `0.1.6`, change-password
session-invalidation verified live (two tokens, both 401 after
the change, re-login works), backup `.sha256` written and
verified. QEMU E2E was **not** re-run for M2.6 (ARM binary
rebuilt the same way as before). Nothing was touched on the
live Pi or any real budget; the final budget was never used in
any test.

## M2.5 addendum (2026-12-09, v0.1.5) — round-2 audit fixes

**Diagnosis:** the round-2 usage audit
(`../files/relay-usage-audit-round2.md`) passed all five areas
(two-device editing, backup restore, long-run Pi life, security,
upgrade/rollback) in v0.1.4 and found three MEDIUM gaps in the
procedures around the relay. (1) §7 — the documented restore
procedure did not roll back after an unclean shutdown: a stale
`account.sqlite-wal` replayed post-backup writes over the
restored database, resurrecting budgets created after the
backup (proven live in the audit). (2) §8 — the Pi has no
real-time clock; after a power cut it boots with a wrong clock
until NTP syncs, and the relay's 5-minute drift gate rejects
legitimate syncs as `clock-drift`; the unit only waited for
`network-online.target`, which does not guarantee time sync.
(3) §10 — `install.sh` overwrote the binary in place with no
backup of the old one and never compared `/health`'s version
with the package being installed, so a bad upgrade left the
relay restart-looping until the old tarball was reinstalled by
hand; it also did not stop the service itself, so a live run
failed with "Text file busy".

**Fix:** (1) `backup.sh`'s header (and README) restore
procedure now deletes `server-files/*.sqlite-wal`,
`server-files/*.sqlite-shm`, `user-files/*.sqlite-wal`,
`user-files/*.sqlite-shm` before extracting the backup, and
documents the alternative of moving `/data` aside and
extracting into an empty `/data`. (2)
`actual-relay.service` now has `After=`/`Wants=`
`network-online.target time-sync.target`, so the relay does not
start until the clock is synced. (3) `install.sh` now stops
the service itself before copying, keeps the running binary as
`actual-relay.prev` and the web client as `web.prev`, and
after starting compares `/health`'s version with the `VERSION`
file `build.sh` now writes into `dist/` (taken from
`Cargo.toml`); on a mismatch — or if the relay never comes up
— it restores the `.prev` copies, restarts, and exits non-zero.
`install.sh` still only `mkdir -p`s and `chown`s `/data` and
never touches the password. The LOW items from round 2 were
deliberately NOT done in v0.1.5 (backup checksums, log growth,
watchdog, rate-limit header, session expiry, `build.sh`
`dist/` handling) — they are recorded in the round-2 report
for a later release.

**Tests:** `cargo test --release` **43/43 PASS** (17 unit + 18
API + 8 sync; the two hardcoded `0.1.4` version assertions in
`tests/api.rs` were updated to `0.1.5` with the bump — no
behaviour change). `cargo clippy --release --all-targets`: **0
warnings**. Host E2E (`e2e/e2e.py`): **all checks passed**.
New restore drill (`e2e/restore-drill.py`): **19/19 checks
passed** — backup, add a budget, SIGKILL leaving a WAL,
restore per the fixed procedure, only the pre-backup budget
listed (no WAL resurrection), login with the original
password, info/download/sync for the restored budget correct,
post-backup budget's download fails. New install rollback
test (`e2e/install-rollback-test.sh`, real `install.sh`
against temp dirs with stubbed systemctl/curl/file/id/chown):
**16/16 checks passed** — fresh install (version check
passes), version-mismatch upgrade (non-zero exit, binary +
web restored from `.prev`), relay-never-comes-up upgrade
(non-zero exit, rollback restores previous). Unit file
verified with `systemd-analyze verify`: the only complaint is
the missing `/opt/actual-relay/actual-relay` binary on the
build machine (expected — it is installed on the Pi, not
here); no syntax errors. Live check against the host binary
on port 5007 (temp data dir, test budget only): `/health`
version `0.1.5`, `/info` `build.version` `26.12.0` +
`relayVersion` `0.1.5`, bootstrap/login/upload/list all OK.
QEMU E2E was **not** re-run for M2.5 (ARM binary rebuilt the
same way as before; no Rust code changed in this release —
only scripts, the unit file, tests and docs). **Still needs
the real Pi to prove:** the `time-sync.target` wait after a
real power cut (does the service start only once the clock is
synced, and do syncs work immediately?); the fixed restore
procedure on the Pi's real `/data` layout; an actual upgrade
+ rollback on the Pi. Nothing was touched on the live Pi or
in `/data`; no live budget was deleted or reset in testing
(temp data dirs and test budgets only). the maintainer's final budget
id `<budget-id>` was not used in any
test.

**Binary:** v0.1.5, **2,627,288 bytes**, stripped, SHA-256
`7fa31943cfa3acea26fa0866cead6a8f982e0fddc83a2215eb900f7a41dfc535`,
ELF 32-bit ARM EABI5, max glibc **GLIBC_2.30** (≤ 2.31 pin).
`dist/` reassembled (57 MB total, same layout as v0.1.4 plus
the new `VERSION` file; packaged service still `--host
127.0.0.1`).

## M2.4 addendum (2026-12-09, v0.1.4) — five-area audit fixes

**Diagnosis:** the usage audit (`../files/relay-usage-audit.md`,
all five areas the maintainer uses) found all five areas passing in
v0.1.3, plus one medium and four low gaps. (1) MEDIUM — `GET
/info` reported the relay version (`0.1.3`), so Actuali's
`ServerVersion.isAtLeast` thought the server was ancient and
silently suppressed payee-location (≥26.4.0) and account-group
(≥26.9.0) writes — no error, those edits just never synced.
Verified against the pinned upstream source: loot-core
`main.ts:88` reads only `info.build.version`, and upstream
`/info` (`app.ts`) returns exactly
`{"build":{"name","description","version"}}`, so an extra
top-level field is ignored by the clients. (2) LOW — deleting
an already-gone budget returned 400 JSON, but Actuali maps to
`fileNotFound` only on the exact plain-text body
`file-not-found` (upstream `app-sync.ts` via
`verifyFileExists` sends exactly that). (3) LOW — 401s omitted
upstream's `details: "token-not-found"`
(`validate-user.ts:23-24`), so a dead token was not treated as
expired. (4) LOW — re-upload without `X-Actual-Group-Id` was
accepted while a group existed; upstream
(`validation.ts validateUploadedFile`) rejects it 400
`file-has-reset`. Gap 5 (non-JSON bodies get plain-text axum
rejections) was deliberately NOT fixed: real clients always
send JSON, and fixing it would mean re-plumbing every `Json`
extractor. Gap 6 (`/api-keys`) is out of scope — the maintainer does
not use API keys.

**Fix:** `GET /info` now returns `build.version: "26.12.0"`
(via the `ACTUAL_CLIENT_VERSION` const, the pinned web-client
version) plus a top-level `"relayVersion": "0.1.4"` field;
`build.name` stays `"actual-relay"` and `/health` still
reports the relay version — both versions stay visible, per
the maintainer's preference. `delete_user_file` returns HTTP 400 with
the plain-text body `file-not-found` for unknown, invalid or
already-deleted fileIds; a missing fileId still 422s with JSON
(`details: "fileId-required"`). The 401 error shape gained a
`details` field; `validate_token` returns `details:
"token-not-found"`. Upload now rejects a re-upload with no
group header (or a mismatched one) 400 `file-has-reset` while
the stored file has a group; after a reset, when the stored
group is null, a header-less re-upload is accepted and mints a
fresh group.

**Tests:** `cargo test --release` **43/43 PASS** (17 unit + 18
API + 8 sync; was 42/42 — new test is `audit_fixes_v0_1_4`:
`/info` build.version `26.12.0` and relayVersion `0.1.4`,
`/health` version `0.1.4`; 401s carry details
`token-not-found`; re-upload without a group header is
rejected 400 `file-has-reset` while a group exists, accepted
with the right group, and accepted after a reset with a fresh
group; delete of an unknown/invalid/already-deleted file
returns plain-text 400 `file-not-found`, missing fileId still
422 JSON). `cargo clippy --release --all-targets`: **0
warnings**. Host E2E (`e2e/e2e.py`): **all checks passed**.
Live check against the host binary on port 5007 (temp data
dir, test budget only): `/info` and `/health` versions as
above; 401 details; re-upload group behaviour; delete
plain-text behaviour — all verified live. QEMU E2E was **not**
re-run for M2.4 (ARM binary rebuilt the same way as
M1+M2/M2.1/M2.2/M2.3; the new behaviour is covered by the API
tests, host E2E and the live host check). Nothing was touched
on the live Pi or in `/data`; no live budget was deleted or
reset in testing (temp data dirs and test budgets only).
the maintainer's final budget id
`<budget-id>` was not used in any test.

**Binary:** v0.1.4, **2,627,288 bytes**, stripped, SHA-256
`417e400ecc24a4bbadccfa71e8ddb8b77d033ca92525367218e37df9c97f8aa6`,
ELF 32-bit ARM EABI5, max glibc **GLIBC_2.30** (≤ 2.31 pin).
`dist/` reassembled (57 MB total, same layout as v0.1.3).

## M2.3 addendum (2026-12-09, v0.1.3) — body-token auth fix (E2EE enable, rename, delete)

**Diagnosis:** enabling E2EE in Actual 26.12.0 failed with "You are
not logged in." Verified against the pinned upstream source
(`../upstream-build/actual-26.12.0`, v26.12.0): the official
client's `post()` helper (`packages/loot-core/src/server/post.ts`)
sends JSON bodies with **no** `X-Actual-Token` header, and the
session token travels in the body for `POST /sync/user-get-key
{token, fileId}` (`checkKey`, cloud-storage.ts L80-90; also
encryption/app.ts L81), `POST /sync/reset-user-file {token,
fileId}` and `POST /sync/user-create-key {token, fileId, keyId,
keySalt, testContent}` (`resetSyncState`, cloud-storage.ts
L105-140), `POST /sync/delete-user-file {token, fileId}`
(`removeFile`, cloud-storage.ts L414-420), `POST
/sync/update-user-filename {token, fileId, name}`
(preferences/app.ts L235), `POST /account/change-password
{token, password, currentPassword}` (auth/app.ts L232) and `POST
/account/server-prefs {token, prefs}` (preferences/app.ts L261).
Upstream's `validateSession` (sync-server/src/util/
validate-user.ts) reads `let { token } = req.body || {}; if
(!token) token = req.headers['x-actual-token']`, and `/logout`
reads `req.body?.token` directly (app-account.js L137). The relay
only read the header, so those calls 401'd `unauthorized` and
broke the E2EE key-make -> resetSync -> `resetSyncState` flow,
rename and delete. (DeepSeek's task text described the same root
cause; every endpoint and body shape above was re-verified from
the upstream source, not taken on trust.)

**Fix:** `require_session_with_body_token(state, headers,
body_token)` in `src/handlers.rs` — prefers a valid header token,
otherwise validates the JSON body token against the sessions
table (never trusted unvalidated); invalid/missing token in
either place returns the same 401 JSON. Added a `token` field to
`FileIdBody`, `UpdateFilenameBody`, `CreateKeyBody` and
`ChangePasswordBody`; `server_prefs` (POST) reads the token from
its JSON value body. Used by delete/reset/get-key/create-key/
rename/change-password/server-prefs. Audit: list, download,
get-user-file-info, validate, get-user and `/sync` are
header-authenticated upstream too and stay header-only; logout
already read the body token. No auth weakened.

**Tests:** `cargo test --release` **42/42 PASS** (17 unit + 17
API + 8 sync; was 41/41 — new test is
`body_token_auth_m2_3`: each affected endpoint 200 with only the
body token, 200 with only the header token, 401 JSON with no
token and with a bogus body token, invalid header + valid body
token still 200; state verified — create-key then get-key
returns the new key id/salt/test, rename sticks in the file
list, reset clears the group id, delete marks the file deleted
and change-password/server-prefs work with only the body token).
`cargo clippy --release --all-targets`: **0 warnings**. Host E2E
(`e2e/e2e.py`): **all checks passed**. Live check against the
host binary on port 5007 (temp data dir, test budget only):
bootstrap/login, upload, then get-key / create-key / rename /
reset / change-password / server-prefs / delete each 200
body-only, 200 header-only, 401 JSON no-token; get-key after
create-key returns the stored key; `/health` version `0.1.3`.
QEMU E2E was **not** re-run for M2.3 (ARM binary rebuilt the
same way as M1+M2/M2.1/M2.2; the new auth path is covered by the
API tests, host E2E and the live host check). Nothing was
touched on the live Pi or in `/data`; no live budget was
deleted or reset in testing (temp data dirs and test budgets
only). the maintainer's final budget id
`<budget-id>` was not used in any test.

**Binary:** v0.1.3, **2,624,728 bytes**, stripped, SHA-256
`f6e0199cc0e2f9f4f2836484f891ff909d2a32601d866729c63061e5cd5746ea`,
ELF 32-bit ARM EABI5, max glibc **GLIBC_2.30** (≤ 2.31 pin).
`dist/` reassembled (57 MB total, same layout as v0.1.2).

## M2.2 addendum (2026-12-09, v0.1.2) — Actuali login fix + DeepSeek review fixes

**Diagnosis (Actuali):** v0.1.1 was installed on the Pi (health
0.1.1, web works on laptop + iPhone) but Actuali
(azimul-kabir/actuali) still failed: tapping Connect did nothing
and the password field disappeared, with no error. From Actuali's
own source (main branch, read 2026-12-09):
`LoginMethod { method: String, displayName: String?,
active: Int? }`, `isActive = (active ?? 0) != 0`,
`passwordLoginActive = availableLoginMethods.contains {
$0.method == "password" && $0.isActive }`; Connect runs
`connect()` then `checkLoginMethods()`, and only calls
`login(password:)` `if passwordLoginActive`, and the password
field is shown only when `availableLoginMethods.isEmpty ||
passwordLoginActive || requiresServerPassword`. v0.1.1 returned
`[{"method":"password"}]` — no `active` — so `isActive` was
false, login was never attempted, and after the probe the
non-empty list hid the password field. That matches the maintainer's
symptom exactly. Actuali's own password-only fallback is
`LoginMethod(method: "password", displayName: "Password",
active: 1)`, and loot-core's needs-bootstrap fallback is
`{method:'password', active:true, displayName:'Password'}`.

**Fix (active flag):** `GET /account/login-methods` and `GET
/account/needs-bootstrap` now return the full object
`{"method":"password","displayName":"Password","active":1}` —
`active` is the JSON integer 1, NOT a boolean (Actuali decodes
it as `Int?`; a boolean would fail decoding the same way).

**Fixes folded in from a DeepSeek review (same v0.1.2, no
separate version):**
1. Trailing-slash normalisation: the router is wrapped in
tower-http's `NormalizePathLayer::trim_trailing_slash()` OUTSIDE
the router (`build_service` returns `NormalizePath<Router>`;
`NormalizedMakeService` in `lib.rs` hands one to each accepted
connection for `axum::serve`, since `axum::serve` takes a
make-service, not a plain request service; a `Router::layer`
would run after matching and would not fix this). Trims a
trailing slash, preserves `/` and query strings.
2. API fallback protection: unmatched `/account/*`, `/sync/*`,
`/admin/*` paths now return 404 JSON
`{"status":"error","reason":"not-found"}` (known path, wrong
method → 405 JSON `method-not-allowed` via
`method_not_allowed_fallback`), never `index.html`. Non-API
deep links (`/login`, `/budget/<id>`) still serve the SPA.
3. `GET /account/server-prefs` added (app-compat — upstream
`app-account.js` has only POST; returns
`{"status":"ok","data":{"prefs":{}}}`, authenticated; relay
stores no prefs). POST with a valid prefs object still works;
POST `{}` still returns 400 `invalid-prefs` (existing behaviour).
4. `GET /info` added — upstream `app.ts` L156-229 verified
2026-12-09: `{"build":{"name","description","version"}}` from
the sync-server package.json; the relay returns the same shape
with its own Cargo name/description/version. `GET
/admin/owner-created/` added — upstream `app-admin.js` L60-67
verified: `res.json(ownerCount > 0)`, bare JSON boolean; the
relay returns bare `true` (single-user, admin is the owner),
registered with and without the trailing slash.
5. `backup.sh` restore fix: the archive is created with
`tar -czf "$ARCHIVE" -C "$WORK" .`, so entries are relative
`server-files/...` / `user-files/...`; the restore comment said
`-C /` (would extract to `/server-files/...`). Now `-C /data`
(same fix noted in README). Verified by listing a real backup
archive produced by `backup.sh` (`./server-files/account.sqlite`,
`./user-files/`) and extracting it to a scratch dir — no restore
was run.
6. Service bind host: the packaged `actual-relay.service` now
says `--host 127.0.0.1` instead of `0.0.0.0`, matching the maintainer's
live Pi unit. Deployment is Tailscale Serve only:
`https://<your-host>.ts.net` → `http://127.0.0.1:5006`;
direct `:5006` does not connect, by design. `install.sh`
messages updated to match. Nothing was changed on the live Pi
or in `/data` by this build; the maintainer deploys.

**Tests:** `cargo test --release` **41/41 PASS** (17 unit + 16
API + 8 sync; was 39/39 — new API tests are
`login_methods_active_int_info_and_owner_created_m2_2`:
login-methods `active` is a JSON number equal to 1 and NOT a
boolean, needs-bootstrap returns the same full method object,
`/info` `build.version` is `0.1.2`, `/admin/owner-created/`
returns bare `true`; and
`trailing_slash_api_fallback_and_get_server_prefs_m2_2`:
`GET /account/get-user/` with token returns the same body as
without the slash, without token 401 JSON;
`/account/login-methods/` 200; `/sync/list-user-files/` 200;
GET `/account/server-prefs` and `/account/server-prefs/` 200
`{"status":"ok","data":{"prefs":{}}}`, without token 401;
POST server-prefs valid 200, `{}` 400 `invalid-prefs`;
`/account/does-not-exist`, `/sync/does-not-exist` (with and
without slash) and `/admin/does-not-exist` return 404 JSON, never
HTML; `GET /account/login` returns 405 JSON
`method-not-allowed`; `/login/` and `/budget/x/` (with and
without slash) still serve the SPA `index.html`).
`cargo clippy --release --all-targets`: **0 warnings**. Host E2E
(`e2e/e2e.py`): **all checks passed** (unchanged flow). Live
check against the host binary on port 5007 confirmed:
login-methods and login-methods/ return `active:1`,
needs-bootstrap the same full object, `/info`
`build.version:"0.1.2"`, owner-created/ bare `true`, unknown API
paths 404 JSON, `/login/` serves the SPA, get-user/ with token
200, GET server-prefs and server-prefs/ 200, wrong method 405
JSON, `/health` version `0.1.2`. QEMU E2E was **not** re-run for
M2.2 (the ARM binary was rebuilt the same way as M1+M2/M2.1; the
new routes are covered by the unit/API tests, host E2E and the
live host check).

**Binary:** v0.1.2, **2,622,296 bytes**, stripped, SHA-256
`971c8934e192fc14fccfc982a0d55a1b4728f484f227c5140d7b3e77d85f3ca9`,
ELF 32-bit ARM EABI5, max glibc **GLIBC_2.30** (≤ 2.31 pin).
`dist/` reassembled (57 MB total, same layout as v0.1.1).

## M2.1 addendum (2026-12-09, v0.1.1) — iPhone-app fix

**Diagnosis (verified by the maintainer with curl, 2026-12-09):** the iPhone
app calls `GET /account/get-user`. The relay had no such route, so
the request fell through to the SPA fallback and returned 200
`text/html` (`index.html`); the app reports that as "the server
responded with a login page instead of data — it looks like it's
behind an authentication proxy". `GET /account/validate` and `GET
/sync/list-user-files` without a token correctly returned 401 JSON.

**Fix:** added `GET /account/get-user` returning exactly the same
JSON user object as `GET /account/validate`
(`{"status":"ok","data":{"validated":true,"userName":"","permission":"ADMIN","userId":"admin","displayName":null,"loginMethod":"password","passwordNeedsUpgrade":false,"prefs":{}}}`),
requiring a valid `X-Actual-Token` (401 JSON `unauthorized`
without one). Upstream `app-account.js` (master, read 2026-12-09)
has **no** `/get-user` route — the user object there comes from
internal `getUserInfo` used by `/validate` — so this is an
app-only endpoint implemented to the `/validate` shape, not
claimed as upstream. Also added upstream-verified `GET
/account/login-methods` (`{"status":"ok","methods":[{"method":"password"}]}`,
unauthenticated, `app-account.js` L141-147) and `POST
/account/server-prefs` (admin-only, `{"prefs": {...}}` →
`{"status":"ok","data":{}}`, missing/non-object prefs → 400
`invalid-prefs`, `app-account.js` L355-396; the relay stores no
server prefs, so it is a no-op). SPA fallback for unknown paths
is unchanged.

**Tests:** `cargo test --release` **39/39 PASS** (17 unit + 14 API +
8 sync; was 38/38 — the new API test is
`get_user_login_methods_and_server_prefs_m2_1`: get-user with token
returns the validate-identical object, without/bogus token returns
401 JSON and never HTML, login-methods returns
`[{"method":"password"}]`, server-prefs returns 200 with object
prefs, 400 `invalid-prefs` without them, 401 without a token).
`cargo clippy --release --all-targets`: **0 warnings**. Host E2E
(`e2e/e2e.py`): **all 36 checks passed** (unchanged flow). Live
check against the host binary on port 5007 confirmed get-user ==
validate byte-for-byte in JSON, login-methods, and all three
server-prefs cases. QEMU E2E was **not** re-run for M2.1 (the ARM
binary was rebuilt the same way as M1+M2; the new routes are
covered by the unit/API tests and the host E2E).

**Binary:** v0.1.1, **2,615,128 bytes**, stripped, SHA-256
`374e943eb1ea68d1e8e73d6fb69c7186b8562eb814abc57405362cd95d6389ba`,
ELF 32-bit ARM EABI5, max glibc **GLIBC_2.30** (≤ 2.31 pin).
`dist/` reassembled (57 MB total, same layout as v0.1.0).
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

## 1. `cargo test --release` — 39/39 PASS (38/38 at M1+M2; +1 M2.1 test, 2026-12-09)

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
  was verified to contain the right files and open cleanly, and a
  full restore-then-sync drill has now been run on the host
  (`e2e/restore-drill.py`, wired into `e2e/e2e.py` since v0.1.6),
  but a restore on a fresh Pi itself has not been run.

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
