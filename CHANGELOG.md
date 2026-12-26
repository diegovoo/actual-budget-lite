# Changelog: actual-relay

All releases are built on the x86_64 build machine with `./build.sh`
(cargo-zigbuild, ARMv6, glibc 2.31 pin) and installed on the Pi by
the maintainer. Reinstall never touches `/data` or the server password.

## 0.2.0: 2026-12-26, deep audit: durability, security & Pi performance

Follow-up release addressing every verified correctness, crash-safety,
security, client-compatibility, and Raspberry Pi Zero W performance finding
from a comprehensive 10-track audit of `0.1.0`:

- **Crash safety & data integrity (`src/sync_store.rs`, `src/handlers.rs`, `src/account_db.rs`, `src/state.rs`):**
  - Group DBs now run `PRAGMA synchronous=FULL` (matching `account.sqlite`) so
    power loss on SD cards cannot lose acknowledged sync messages.
  - Serialized file uploads, resets, and syncs under a single lock order
    (`GROUP_DB_LOCK -> state.db()`): uploads re-validate metadata inside the
    commit lock, enforce `UNIQUE(group_id)` across budgets, back up/restore
    previous blobs on DB failure, `fsync` parent directories after renames and
    deletes, and clean up temp blobs on aborted requests or startup.
  - `reset-user-file` deletes group DB + `-wal`/`-shm` sidecars durably *before*
    clearing `group_id` so retries can never orphan stale sync history.
  - Missing or corrupt `messages_merkles` rows on non-empty groups now rebuild
    the Merkle trie from `messages_binary` instead of silently resetting to `{}`.
- **Auth, rate-limiting & input hardening (`src/auth.rs`, `src/handlers.rs`, `src/crdt.rs`, `src/config.rs`, `src/main.rs`):**
  - Atomic rate-limit reservation (`try_acquire`) + bounded Argon2id concurrency
    semaphore (2 permits) prevent concurrent login/password-change bursts from
    bypassing the 5-attempt cap or exhausting Pi RAM.
  - `client_ip` keys on socket `PeerAddr`, trusting only the rightmost
    `X-Forwarded-For` entry from loopback proxies; `change-password` is now
    rate-limited; `login` commits sessions via `create_session_if_hash_matches`
    so a concurrent password rotation cannot be beaten by an old-password login.
  - Password validation now matches upstream Actual (`!password.is_empty()`),
    and `POST /account/bootstrap` returns an initial session token.
  - Strict ASCII-hex `percent_decode`, non-empty upload names, bounded checked
    HLC date parsing (rejects year overflows and `:60` leap seconds), sanitized
    `--sw-bypass-prefix` values, and IPv6/hostname-safe `TcpListener::bind`.
- **Client compatibility & static serving (`src/lib.rs`, `src/handlers.rs`):**
  - Fixed `sw.js` Workbox `NavigationRoute` denylist regex to
    `/^\/prefix(?:\/|\?|$)/` so companion apps with query strings
    (`/importer?foo=bar`, `/relay?x=1`) are never hijacked; fixed `sw.js`
    upgrade activation (`clients.claim()` before `matchAll`, suffix `-relay5`).
  - Exempted unhashed `/kcab/sqlite3.wasm` from 1-year `immutable` caching.
  - `/relay-notice.js` now intercepts keyboard activation (`Enter`/`Space` via
    capture-phase `keydown`) and mobile Bank Sync `Link account` rows.
- **Pi Zero W CPU, RAM & SD-wear optimizations (`src/lib.rs`, `src/sync_store.rs`, `src/handlers.rs`, `src/crdt.rs`, `Cargo.toml`, `build.rs`, `build.sh`):**
  - Prebuilt `NormalizePath<Router>` once at startup (zero per-connection router
    rebuilds); cached metadata-revalidated `index.html`/`sw.js` + `ETag`/`304`
    support for `/`, `/sw.js`, and `/relay-notice.js`; removed double `stat` in
    static fallback.
  - Zero-copy `bytes::Bytes` protobuf `MessageEnvelope.content`, early
    `Content-Length` fast-reject, buffered 256 KiB uploads and 128 KiB
    downloads, 2-slot LRU group DB connection cache (checkpointed on shutdown),
    write-free `DEFERRED` transactions for empty/duplicate syncs, direct-write
    Merkle JSON serialization + in-place pruning, and `prepare_cached` queries.
  - Trimmed Cargo features/dependencies (`rand`, `tracing-subscriber` regex
    engine, unused `axum`/`tower` features) and added `-C force-unwind-tables=no`
    for a smaller ARMv6 binary and lower RSS.
- **Ops, backups, installer & CI (`backup.sh`, `install.sh`, `actual-relay*.service`, `scripts/fetch-web-client.sh`, `.github/workflows/*`):**
  - `backup.sh`: verifies `.sha256` *before* touching live WAL in restore docs
    and `e2e/restore-drill.py`; hardlinks blobs into staging; uses throwaway
    non-journaled staging SQLite; configurable gzip level (default `3`);
    atomic temp-archive/checksum publication + `fsync` + quoted glob pruning.
  - `install.sh`: arms rollback only after saving current-run atomic `.prev`
    snapshots; restores preserved `web/` via `mv`; skips redundant recursive
    `chown`; core-first rollback; disables broken units on fresh-install
    failure; restores `stty echo` on Ctrl-C/EOF.
  - Tightened systemd sandboxing & `ReadWritePaths`; fixed `fetch-web-client.sh`
    relative-path bug; hardened CI & Release workflows (tag check before
    matrix builds, e2e & rollback tests in CI).

## 0.1.0: 2026-12-25, first production-ready release

Marks the first stable `0.1.0` milestone after the `0.0.x` / early prototype
iterations:

- **Same-origin companion app compatibility (`sw.js` denylist rewrite):**
  `sw.js` now excludes `/relay` (always) and `/importer` (plus any custom
  `--sw-bypass-prefix` / `ACTUAL_SW_BYPASS_PREFIXES`) from Workbox's
  `NavigationRoute` denylist (suffix `-relay4`), so Actual's service worker
  never hijacks `/relay` or companion subpath apps like `pi-bank-importer`.
- **Deep `/health` check & graceful shutdown (`src/main.rs`, `src/account_db.rs`):**
  `GET /health` now verifies `account.sqlite` readability (`503` if DB fails);
  `SIGTERM`/`SIGINT` triggers graceful shutdown followed by
  `PRAGMA wal_checkpoint(TRUNCATE)`.
- **Low-RAM streaming & SQLite concurrency hardening (`src/handlers.rs`, `src/sync_store.rs`):**
  - Streams budget uploads directly to UUID-suffixed temp files (cleaning up on
    overflow/error) and streams downloads via `ReaderStream` with `Content-Length`.
  - Runs `sync_group` pre-insert `SELECT` and writes inside a single SQLite
    `IMMEDIATE` transaction, sets `busy_timeout(5s)` *before* `journal_mode=WAL`,
    and serializes in-process group DB ops (`GROUP_DB_LOCK`).
  - Logs `merkle_hash` + `merkle_bytes` at `INFO` instead of full ~60 KB trie JSON.
  - Offloads Argon2id and `sync_group` to `spawn_blocking`; async `..`-safe path
    check in static fallback; JSON 413 on over-limit `/sync/sync` bodies.
- **Static caching, security & protocol fixes (`src/lib.rs`, `src/handlers.rs`, `src/auth.rs`, `src/config.rs`):**
  - Immutable `Cache-Control` for hashed `/static/` and `/kcab/` bundles;
    `X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`.
  - Preserves literal `+` in `percent_decode` (matching JS `decodeURIComponent`);
    parses first `X-Forwarded-For` IP and caps `RateLimiter` tracked keys;
    strict CLI `--port` and missing-flag validation; poison-safe mutex helpers;
    fixed `rgba()` typo in `/relay-notice.js`; runtime-accurate `/relay` page.
- **Seamless upgrades, verified backups & clean CI (`install.sh`, `backup.sh`, `.github/workflows/release.yml`):**
  - `install.sh` preserves an existing `/opt/actual-relay/web` when upgrading from
    web-less GitHub Release tarballs, sets `0644` on systemd units, and stores
    unit `.prev` backups in `$INSTALL_DIR`.
  - `backup.sh` writes to a temp archive and verifies `gzip -t` before publishing
    or pruning older backups (configurable via `ACTUAL_BACKUP_KEEP`).
  - Release CI enforces that `v*` tags match `Cargo.toml`; all E2E suites
    (`e2e/e2e.py`, `e2e/restore-drill.py`, `e2e/install-rollback-test.sh`) pass
    from a fresh clone; added concise `AGENTS.md`.

## 0.1.15: 2026-12-13, greyed dead buttons (M2.15)

- the maintainer picked Option 2 on top of the v0.1.14 banners: dead
  buttons should also *look* unavailable before being clicked.
- Every intercepted entry point (5x "Set up", "Link bank
  account", "Edit setup", every "Link account" row,
  account-header "Bank Sync", Add-account "Set up bank sync",
  OpenID "Start using OpenID", "Add key") now gets a visual
  disabled treatment: opacity .45, grayscale(.6),
  not-allowed cursor, aria-disabled. Still clickable, no
  disabled attribute, no pointer-events:none, so the notice
  still explains why. Opacity/filter are theme-agnostic
  (light/dark/custom all work).
- Greying reuses the exact click matcher
  (deadButtonMessage, factored out of the click handler), so
  greyed iff intercepted; working controls (nav "Bank Sync"
  link, "Edit"/"Unlink account", "Add account") never match.
  One injected <style> + one class (actual-relay-dead),
  re-applied by the existing 400 ms poll after SPA
  navigation/React re-renders, removed if a button stops
  matching. MutationObserver rejected (own class writes would
  retrigger it). Fail-safe: any error = no greying.
- Caught in verification: first sweep run showed class
  applied but no visual effect, DEAD_CLASS was assigned
  after the first syncUi() call, so the stylesheet read
  ".undefined". Declaration moved to the top; computed
  opacity/cursor now asserted in the sweep so this cannot
  regress silently.
- Tests: headless settings sweep 298 PASS 0 FAIL (greyed +
  computed style asserted per dead button, working controls
  asserted not greyed incl. synthetic account-header Bank
  Sync / Edit / Unlink / unscoped Set up cases, clicks still
  notice-only, banners unchanged, fresh + upgrade), cargo
  56/56, clippy 0, host E2E 65 PASS + restore drill,
  install-rollback 45/45, QEMU E2E all checks. ARM binary
  2,676,440 bytes, max glibc GLIBC_2.30.
- Install v0.1.15 over v0.1.14 as usual, reload normally
  twice. Bank Sync / Security buttons now look disabled;
  clicking still shows the notice.

## 0.1.14: 2026-12-13, banners on unimplemented surfaces (M2.14)

- the maintainer installed v0.1.13: Bank Sync page finally calm, no
  error toast. He asked for a visible explanation instead of
  silent "Not configured" cards, then expanded it to every
  unimplemented surface, not just Bank Sync.
- The notice script now also shows banners: Settings -> Bank
  Sync ("Bank sync isn't part of this relay, it's a small
  sync-only server, so these providers can't be set up here.")
  and the Security section on Settings -> General while it is
  in view ("API keys and OpenID aren't part of this relay,
  it's a small sync-only server with password login only, so
  they can't be set up here."). General mostly works, so its
  banner is contextual (section in viewport), not page-wide.
- Placement: fixed strips appended to <body>, outside #root,
  matching padding-top reserved on <body> while shown, cover
  no content, block no clicks (pointer-events:none), never
  mutate React-owned DOM. Colours from the client's own theme
  variables (--color-notice*), so light/dark/custom themes
  follow automatically (verified light + dark screenshots).
  Route/visibility polled at 400 ms: SPA navigation and
  scrolling in/out handled, no duplicates, fail-safe (any
  error = no banner). Click notices unchanged.
- Multi-user / user management: correctly hidden by the
  client (multiuser:false, password login), left hidden,
  asserted in the sweep. Button/modal-only entry points keep
  click notices. No other rendered unimplemented surface in
  26.12.0 (Backups Electron-only hidden; theme catalog/news/
  update check are external-internet, left alone).
- Tests: cargo 56/56, clippy 0, host E2E 65 PASS + restore
  drill, install-rollback 45/45, QEMU E2E all checks,
  headless settings sweep 235 PASS 0 FAIL (banner present
  exactly once on its surface, absent elsewhere, SPA in/out,
  security scroll in/out, fresh + upgrade).
- Install v0.1.14 over v0.1.13 as usual, reload normally
  twice. Bank Sync and Security section now explain
  themselves at the top of the screen.

## 0.1.13: 2026-12-13, bank-sync status dual-auth (M2.13)

- the maintainer on v0.1.12 still saw the red toast. Hypothesis (via
  the maintainer/DeepSeek): client sends token in JSON body, stubs were
  header-only -> 401. **Verified against pinned 26.12.0 source:
  hypothesis is WRONG for the web client**, loot-core
  `server/accounts/app.ts` goCardlessStatus/simpleFinStatus/
  pluggyAiStatus/akahuStatus/enableBankingStatus all call
  `post(url, {}, {"X-ACTUAL-TOKEN": userToken})`, and
  `server/post.ts` adds no token itself. Header-only was correct
  for this client; that is why headless checks passed.
- Shipped anyway, as harmless upstream parity: the five status
  stubs now accept the token from header OR JSON body via
  `require_session_with_body_token`, exactly like upstream
  `validateSession` (body first, header fallback). Covers
  other/newer clients posting `{token, ...}`. Empty/missing/
  non-JSON body tolerated (no 400). Unauthenticated still 401
  `token-not-found`; wrong method 405; mutations still
  descriptive 404; no credential accepted.
- Auth failures on status stubs now log a journal warning
  (provider, header/body-token presence, never token values),
  so if a toast persists the Pi journal names it.
- Audit: api-keys + secret-check are GET with header token in
  client source (`auth/api-keys.ts`, accounts/app.ts
  checkSecret), header-only correct. Body-token routes
  (user-get-key, reset, delete, create-key, update-filename,
  change-password, server-prefs) already dual-auth since v0.1.3.
- Tests: body-token-only / invalid-body-token / empty-body /
  header+empty-body for all five stubs. Cargo 56/56, clippy 0,
  host E2E + restore drill, install-rollback 45/45, QEMU E2E,
  headless settings sweep 170 PASS 0 FAIL.
- Install v0.1.13 over v0.1.12 as usual, reload normally twice.
  If the toast STILL appears: `sudo journalctl -u actual-relay
  -n 50` right after loading Bank Sync, a "bank-sync status
  auth failed" line confirms/refutes auth; no such line means
  the toast is not a status call (check browser DevTools
  Network for the failing request).

## 0.1.12: 2026-12-13, full settings sweep verified (M2.12)

- the maintainer installed v0.1.11 (health 0.1.11): Bank Sync toast stack
  became ONE red toast. Reproduction with full network/console
  capture (fresh profile with 8 accounts; pre-v0.1.9-SW upgrade)
  found no failing relay request on that page in v0.1.11, all
  five status stubs 200, zero same-origin HTTP >=400, zero
  pageerrors. The single toast was not reproducible as a relay
  response; plausible causes: page reloaded only once (old SW
  still serving uninjected index) and/or a leftover toast from
  before install / a sync attempt during the install restart
  (any loot-core rejection shows that generic toast).
- Hardening: served `sw.js` revision suffix `-relay3`;
  activation snippet navigates open windows once
  (cache-guarded, only old-worker-controlled windows) after
  `skipWaiting()`/`clients.claim()`. `GET /secret/:name` now
  authenticated upstream-shape 404 `key not found` (no secrets
  stored; `POST /secret` still descriptive 404).
- Verification (the maintainer's bar): headless Chromium full sweep
  `e2e/browser-check-settings.mjs` **170 PASS, 0 FAIL**, every
  Settings page zero toasts/failed requests/pageerrors, every
  dead entry point notice-only, fresh + upgrade (<=2 normal
  reloads). Cargo 56/56, clippy 0, host E2E 65 PASS + restore
  drill, install-rollback 45/45, QEMU E2E all checks.
- Install v0.1.12 over v0.1.11 as usual, reload normally twice.

## 0.1.11: 2026-12-13, Bank Sync page calm + notice reaches existing installs (M2.11)

- the maintainer installed v0.1.10 (health 0.1.10) and reported with a
  screenshot: Settings → Bank Sync rendered the five provider
  cards "Not configured" correctly, but stacked red "Something
  internally went wrong…" toasts appeared and no relay notice
  showed. Two root causes, both fixed:
- **Red toasts:** the page calls
  `POST /{gocardless,simplefin,pluggyai,akahu,enablebanking}/status`
  on load (loot-core `accounts/app.ts` via the `use*Status`
  hooks). Four of the five hooks have no try/catch (only Enable
  Banking's does), so each v0.1.10 descriptive-404 rejection
  became an unhandled rejection and a red toast. Fix: truthful
  status stubs, authenticated like upstream
  (`X-ACTUAL-TOKEN`; unauthenticated → 401 `token-not-found`),
  upstream shape `{"status":"ok","data":{"configured":false}}`
  with `"source":null` added for SimpleFIN/Pluggy.ai (their
  upstream handlers include it). Same pattern as the M2.8
  `GET /api-keys` empty-list stub. Read/status only,
  setup/link/mutation endpoints (`/secret`,
  `/gocardless/create-web-token`, `/enablebanking/configure`,
  provider `/accounts`, …) stay descriptive 404s, wrong method
  on a status route is JSON 405, and the click-interception
  notice still covers the buttons. No bank-sync functionality,
  no credential is ever accepted.
- **Notice not loaded:** the client registers its service
  worker with `registerType:'prompt'`
  (`browser-preload.js`), so the M2.9 `sw.js` revision rewrite
  installed a *waiting* worker that activates only when the
  user accepts the in-app update prompt; the maintainer's browser kept
  serving the original uninjected precached `index.html`. Fix:
  served `sw.js` now uses revision suffix `-relay2` and gets
  an appended activation snippet (`skipWaiting()` on install,
  `clients.claim()` on activate), appended only when the
  Workbox precache pattern is recognised, an unrecognised
  future `sw.js` is still served exactly as built. The new
  worker activates immediately; the next normal reload serves
  the injected index. No hard refresh / site-data clear
  needed. Safe because every hashed bundle is byte-identical
  to upstream; only `index.html` differs.
- Tests: 56/56 (22 unit, 26 API incl. new
  `bank_sync_status_stubs`, 8 sync), clippy 0 warnings, host
  E2E 65 PASS + restore drill, install-rollback 45/45, QEMU
  E2E all checks, headless-Chromium Bank Sync check
  (`e2e/browser-check-banksync.mjs`) 28 PASS covering fresh
  profile and simulated pre-injection-SW upgrade (old SW
  active with no notice script → two normal reloads → script
  loaded, calm page, "Set up"/"Link account" intercepted).
- Install v0.1.11 over v0.1.10 as usual, then reload the web
  client normally once or twice.

## 0.1.10: 2026-12-12, full UI sweep, extended notice coverage (M2.10)

- the maintainer asked for every other button not backed by the relay to
  get the same "not built on purpose" notice, built first and
  listed after. Full sweep of the pinned 26.12.0 client
  (classification in `../files/relay-ui-unimplemented-features.md`,
  addendum 2026-12-12 (2)): everything else works on the relay
  (sync, E2EE, budget create/rename/duplicate/delete/import/
  export, password, local features incl. experimental reports),
  is correctly hidden (multi-user, OpenID login, Electron-only
  Backups), or is external-internet (theme catalog, news, update
  check, left alone).
- Newly covered dead entry points, all bank sync, same toast and
  fail-safe matching as 0.1.9: "Link account" (account ⋮ menu,
  Bank Sync page rows, mobile list), "Set up bank sync" (Add
  account modal), "Link bank account" and "Edit setup" (provider
  cards; unreachable while unconfigured, defence-in-depth;
  "Edit setup" provider-ancestor scoped like "Set up"), and the
  account-header "Bank Sync" button (only for accounts linked on
  a previous server; sidebar/settings nav entries with the same
  text are links, not buttons, never matched).
- Deliberately not intercepted: the Bank Sync page itself (lists
  accounts/link status; its dead buttons are covered),
  "Edit"/"Unlink account" for previously-linked accounts (work
  locally), automatic-syncing interval select (pref saves fine;
  background attempts fail silently), "Add account" (works).
- Descriptive 404 reasons for every unimplemented API segment:
  `bank-sync-not-built-into-this-relay` (gocardless, simplefin,
  pluggyai, akahu, enablebanking, secret),
  `api-keys-not-built-into-this-relay`,
  `multi-user-not-built-into-this-relay` (admin),
  `cors-proxy-not-built-into-this-relay`, alongside the existing
  OpenID one. Still honest 404s, never 500. POST /api-keys stays
  405.
- `/relay` page text updated (Link account / Set up bank sync
  notice).
- Tests: 55/55 (22 unit, 25 API, 8 sync), clippy 0 warnings,
  host E2E 58 PASS + restore drill, install-rollback 45/45,
  QEMU E2E all checks, live temp-instance check (health/info
  0.1.10, all descriptive reasons, script `node --check` OK).
  Not verified without the live UI: same as 0.1.9 (toast in real
  app/themes, service-worker update flow, Spanish labels).
- Includes everything in v0.1.9 (built and packaged 2026-12-12,
  install not yet confirmed, install v0.1.10 instead).

## 0.1.9: 2026-12-12, fail-safe UI notice for dead buttons (M2.9)

- the maintainer approved the injection approach with two conditions:
  nothing to redo at each Actual upgrade, nothing that can break
  the UI (design verified against pinned 26.12.0 source;
  addendum 2026-12-12 in
  `../files/relay-ui-unimplemented-features.md`). Two layers:
- Descriptive OpenID error: `/openid/*` 404s now carry reason
  `openid-not-built-into-this-relay` instead of `not-found`.
  Loot-core's `post()` propagates the JSON `reason` verbatim and
  the OpenID error mapper interpolates it, so the UI shows
  "(ref: openid-not-built-into-this-relay)". Never HTTP 500,
  the client forces that reason to "internal". Bank sync
  swallows the reason in its error mapper (always "(ref:
  failed)", Enable Banking hardcoded), so it keeps `not-found`
  and is covered by the notice script instead. The rejected
  alternative, a 200 `{status:"ok", data:{error:…}}` envelope
  trick to force text on the bank-sync screen, was not done:
  lying about HTTP success for an unimplemented endpoint.
- Click-interception notice: the relay inserts
  `<script src="/relay-notice.js" defer>` into `index.html` at
  serve time (`/`, `/index.html`, SPA deep links; external
  same-origin file, allowed by the relay CSP) and serves the
  script itself, the built client files on disk are never
  modified, and a client upgrade cannot clobber the script. One
  capture-phase delegated click listener matches the five Bank
  Sync "Set up" buttons (exact English label, scoped by a
  provider name in an ancestor), the OpenID button (stable
  `id="start-using"`, "Start using OpenID" label fallback) and
  "Add key"; on a match it stops the click before React sees it
  and shows a small toast outside `#root` ("Bank sync isn't
  part of this relay…") instead of opening the dead setup
  wizard. No credentials typed, no React DOM mutated.
- Service-worker pickup: `sw.js` is served with its `index.html`
  precache revision rewritten (`-relay1` suffix, deterministic,
  no-op if the pattern is absent, e.g. `revision:null`), so
  existing installs refetch the injected index instead of
  serving the original from the precache forever; applying the
  update may show the app's one-time "update ready" prompt.
  Transformed `index.html`/`sw.js` and the script are served
  `no-cache`.
- Fail-safe: if a future client renames those labels or
  restructures Settings, nothing matches and the buttons behave
  exactly as before v0.1.9 (generic errors + the descriptive
  OpenID reason); if the labels stay, it keeps working through
  upgrades untouched. English labels only. At most a label grep
  when the monthly release check reports a new Actual version.
- Tests: 55/55 (22 unit incl. 4 new transform tests, 25 API
  incl. 2 new M2.9 tests, 8 sync), clippy 0 warnings, host E2E
  all checks + restore drill, install-rollback 45/45, live
  temp-instance check. Not verified without the live UI: toast
  appearance in themes, service-worker update flow on an
  existing install (incl. iOS Safari).
- Includes everything in v0.1.8 (installed and confirmed
  working 2026-12-12, E2EE on).

## 0.1.8: 2026-12-10, relay UI: API-keys stub + /relay info page (M2.8)

- API-keys stub (relay UI inventory, 2026-12-10): `GET /api-keys`
  now returns upstream's empty-list shape
  `{"status":"ok","data":[]}` (authenticated with `X-Actual-Token`,
  like upstream `app-api-keys.ts`), so Settings → Security shows
  the client's own calm "No API keys found for this budget." empty
  state instead of the red "Failed to load API keys. Please try
  again." banner on every visit. POST (create) and DELETE (revoke)
  stay unimplemented (405 / 404 JSON), never return a fake key the
  relay would not honour. "Add key" becomes enabled and still fails
  at point of use with a truthful error; that is the honest
  behaviour for a feature the relay does not have.
- Relay info page: `GET /relay` returns a small script-free HTML
  page (unauthenticated, like `/info`) stating what the relay is
  and what it does NOT do, no bank sync, no API keys, no OpenID,
  no multi-user, with a link back to `/`. Nothing in the React
  client links to it; reach it by URL, README or install output.
- Deliberately NOT done in v0.1.8: the banner/button injection
  (approach 3 in `../files/relay-ui-unimplemented-features.md`),
  hiding the Bank Sync / OpenID buttons inside the UI needs a
  `MutationObserver` script plus service-worker cache handling and
  per-upgrade re-verification, so that stays the maintainer's call. Bank
  sync and OpenID keep their honest 404 JSON errors; patching the
  built web files directly was not done either.
- Includes everything in v0.1.7, install this instead of v0.1.7
  if v0.1.7 is not installed yet.

## 0.1.7: 2026-12-10, round-4 audit fixes, "do first" five (connection + upgrade reinforcement)

- Clock fix, for real (round-4 audit R4-M1, MEDIUM, re-opened):
  `time-sync.target` alone does NOT wait for a synced clock, it
  is reached as soon as timesyncd starts, so the v0.1.5 fix
  probably never bit. `install.sh` now enables
  `systemd-time-wait-sync.service` where it exists, and
  `actual-relay.service` also Wants/After it, so the relay only
  starts once the clock is synchronised. Graceful where the unit
  does not exist (older systemd): install continues, the
  service file's Wants/After are harmless no-ops, but the clock
  gap stays open. Documented the no-network behaviour: if the Pi
  boots with no network, time-wait-sync never completes and the
  relay does not start at all until NTP syncs the clock, the
  deliberate trade-off, since a wrong clock fails every sync
  with `clock-drift` anyway. Still Pi-only to prove (pull power,
  reboot, check syncs work immediately once the service is up).
- Change-password atomicity (round-4 audit R4-M13, MEDIUM):
  hash update + session revocation are now one rusqlite
  transaction under one lock acquisition
  (`AccountDb::change_password`); v0.1.6 did them as two
  separate steps, leaving a crash window where the password had
  changed but old sessions stayed valid. New unit test
  `change_password_revokes_sessions_atomically`; the existing
  API test (login twice, change password, both tokens 401,
  re-login works) still covers the behaviour.
- Encrypted-upload limit 50 MB (round-4 audit R4-M2, MEDIUM,
  plus R4-L1 JSON 413): upstream allows 50 MB for
  `application/encrypted-file` uploads
  (`syncEncryptedFileSizeLimitMB`) and the official client sends
  every upload with that content type, so a 21 MB budget failed
  on the relay's 20 MB cap. The upload handler now enforces the
  limit while buffering, 20 MB general, 50 MB encrypted, and
  an over-limit upload returns JSON `file-too-large` instead of
  axum's plain-text 413 (the old `DefaultBodyLimit` layer
  rejected before the handler could answer). New API tests: 21
  MB encrypted upload succeeds; 21 MB plain and 51 MB encrypted
  uploads 413 with JSON `file-too-large`.
- API fallback allowlist (round-4 audit R4-M9, MEDIUM): every
  first segment upstream mounts in `app.ts` (26.12.0),
  `api-keys`, `gocardless`, `simplefin`, `pluggyai`, `akahu`,
  `enablebanking`, `secret`, `cors-proxy`, `openid`, `mode`,
  `metrics` (plus `info`, `health`), now returns JSON 404,
  never the SPA `index.html`. The web client's Settings → API
  keys page does `response.json()` on the reply and showed
  "Failed to load API keys" on HTML. New API test covers all 18
  paths; unknown non-API paths (`/login`, `/budget/<id>`) still
  serve the SPA.
- Install rollback reinforcement (round-4 audit R4-M4 + R4-M5,
  MEDIUM): every critical install step is now guarded with an
  explicit `|| fail_with_rollback`, POSIX sh (dash) has no ERR
  trap, so a trap would not have worked, covering the .prev
  saves, binary/web/service copies, daemon-reload, enable,
  health wait and version check. Rollback now also saves and
  restores `.prev` copies of the service file, backup service +
  timer and `backup.sh`, and verifies what it restored: the
  running version after rollback must be the version that was
  running before the install. `e2e/install-rollback-test.sh`
  now covers 6 scenarios (fresh install, version mismatch,
  never comes up, enable failure, bad service file, copy
  failure): 45/45 checks pass. The curl stub's /health now
  follows the installed binary, so rollback's version
  verification is exercised for real.
- Deliberately NOT done in v0.1.7, per the audit: R4-M3
  (single-threaded runtime), R4-M6-M8 (atomic install, web/
  version tie, `.prev` integrity), R4-M14 (cache headers),
  R4-M11 (schema-version marker), see the round-4 report's
  "Next" list.

## 0.1.6: 2026-12-09, round-3 audit fixes (production-readiness)

- Change-password now invalidates ALL sessions (round-3 audit
  §1, security, upstream deviation): `change_password` only
  updated the password hash, so every existing session token
  stayed valid forever, a password changed because it leaked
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

## 0.1.5: 2026-12-09, round-2 audit fixes (procedures, no Rust changes)

- Restore procedure fixed (round-2 audit §7, MEDIUM): after an
  unclean shutdown a stale `account.sqlite-wal` replayed
  post-backup writes over the restored database, so a restore
  did not roll back. `backup.sh`'s restore steps now delete
  `*-wal`/`*-shm` sidecars in `server-files/` and `user-files/`
  before extracting (or restore into an empty `/data`). New
  regression drill `e2e/restore-drill.py` proves it: 19/19
  checks, backup, add a budget, SIGKILL leaving a WAL,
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
  file in the package, on a mismatch, or if the relay never
  comes up, it restores the `.prev` copies, restarts, and exits
  non-zero. Host-tested by `e2e/install-rollback-test.sh`
  (16/16 checks: fresh install, version mismatch, never comes
  up). `/data` and the password are still never touched.
- Tests: 43/43 pass (17 unit + 18 API + 8 sync), clippy 0
  warnings, host E2E all checks passed, live 5007 check passed.
- ARM binary 2,627,288 bytes, SHA-256
  `7fa31943cfa3acea26fa0866cead6a8f982e0fddc83a2215eb900f7a41dfc535`.

## 0.1.4: 2026-12-09, five-area usage-audit fixes

- `GET /info` reported the relay version (`0.1.3`), so Actuali
  thought the server was ancient and silently suppressed
  payee-location (≥26.4.0) and account-group (≥26.9.0) writes.
  `/info` now reports `build.version: "26.12.0"` (the Actual
  version spoken) plus a top-level `"relayVersion": "0.1.4"`;
  `/health` still reports the relay version and `build.name`
  stays `"actual-relay"`, both versions stay visible, per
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

## 0.1.3: 2026-12-09, body-token auth fix (E2EE enable, rename, delete)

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

## 0.1.2: 2026-12-09, Actuali login fix + DeepSeek review fixes

- `GET /account/login-methods` and `/account/needs-bootstrap` now
  return `{"method":"password","displayName":"Password","active":1}`
  (`active` is the JSON integer 1, not a boolean), Actuali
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

## 0.1.1: 2026-12-09, iPhone-app fix

- Added `GET /account/get-user` (same user object as
  `/account/validate`, token required), plus upstream-verified
  `GET /account/login-methods` and `POST /account/server-prefs`
  (no-op). The app had called `/account/get-user`, got the SPA
  login page as HTML, and reported an auth-proxy error.
- Tests: 39/39 pass, clippy 0 warnings. ARM binary 2,615,128
  bytes, SHA-256
  `374e943eb1ea68d1e8e73d6fb69c7186b8562eb814abc57405362cd95d6389ba`.
  Installed on the Pi.

## 0.1.0: 2026-12-08, M1 sync + M2 hardening (first release)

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
