// browser-check-settings.mjs, v0.1.15 (M2.15) full verification sweep.
//
// the maintainer's bar: 100% fixed or don't ship. This check asserts, in
// BOTH a fresh profile and the pre-v0.1.9-SW upgrade scenario:
//   * every Settings page loads with zero red toasts, zero
//     pageerrors, zero same-origin HTTP >=400;
//   * every dead entry point (5x Set up, Link bank account,
//     every Link account row, Add-account "Set up bank sync",
//     OpenID start, Add key) shows the relay notice, opens no
//     wizard/modal, produces no toast and no failed request;
//   * upgrade: max 2 normal reloads, no hard refresh, no
//     site-data clear -> notice loaded, page calm, clicks work;
//   * M2.15: dead buttons greyed (class, opacity<1,
//     not-allowed cursor, aria-disabled) but still clickable;
//     working controls (nav links, Add account, Edit/Unlink)
//     never greyed.
// Screenshots: Bank Sync page + notice, into /tmp/relay-shots/.
// Full per-page network log printed at the end.
//
// Run: node browser-check-settings.mjs   (host release binary)

import { spawn } from "node:child_process";
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
// Playwright: `npm i -D playwright-core` in this repo, or point
// PLAYWRIGHT_CORE_PATH at an existing playwright-core entry file.
const { chromium } = await import(process.env.PLAYWRIGHT_CORE_PATH || "playwright-core");

const CODE = process.env.ACTUAL_RELAY_CODE ||
  path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const EXPECTED_VERSION =
  fs.readFileSync(path.join(CODE, "Cargo.toml"), "utf8")
    .match(/^version\s*=\s*"([^"]+)"/m)?.[1] || "";
const BIN = path.join(CODE, "target/release/actual-relay");
const WEB = path.join(CODE, "web");
const BASE = "http://127.0.0.1:5006";
const PW = "correct horse battery staple";
// Optional: CHROME_PATH=/path/to/chrome; unset uses Playwright's Chromium.
const CHROME = process.env.CHROME_PATH || undefined;
const SHOTS = "/tmp/relay-shots";
fs.mkdirSync(SHOTS, { recursive: true });

const failures = [];
let passCount = 0;
function check(name, cond, extra = "") {
  console.log((cond ? "PASS " : "FAIL ") + name + (extra && !cond ? " :: " + extra : ""));
  if (cond) passCount++; else failures.push(name);
}

const netLog = [];
function capture(page, label, sink) {
  page.on("response", async (r) => {
    if (!r.url().startsWith(BASE)) return;
    const p = r.url().replace(BASE, "");
    if (r.status() >= 400 || /^\/(account|sync|info|health|api-keys|admin|relay|gocardless|simplefin|pluggyai|akahu|enablebanking|secret|openid)/.test(p)) {
      let body = "";
      try { body = (await r.text()).slice(0, 160); } catch {}
      const line = `${label} ${r.request().method()} ${p} -> ${r.status()} ${body.replace(/\s+/g, " ")}`;
      sink.push(line); netLog.push(line);
    }
  });
  page.on("requestfailed", (r) => {
    if (r.url().startsWith(BASE)) {
      const line = `${label} REQFAILED ${r.method()} ${r.url().replace(BASE, "")} ${r.failure()?.errorText}`;
      sink.push(line); netLog.push(line);
    }
  });
  page.on("console", (m) => {
    if (m.type() === "error" && !/ERR_TUNNEL|ERR_INTERNET|Failed to load resource/.test(m.text())) {
      const line = `${label} CONSOLE error: ${m.text().slice(0, 300)}`;
      sink.push(line); netLog.push(line);
    }
  });
  page.on("pageerror", (e) => {
    const line = `${label} PAGEERROR: ${String(e).slice(0, 400)}`;
    sink.push(line); netLog.push(line);
  });
}

async function api(method, p, body, token) {
  const headers = { "Content-Type": "application/json" };
  if (token) headers["X-Actual-Token"] = token;
  const r = await fetch(BASE + p, { method, headers, body: body ? JSON.stringify(body) : undefined });
  const text = await r.text();
  let json = null; try { json = JSON.parse(text); } catch {}
  return { status: r.status, json, text };
}

async function waitUp() {
  for (let i = 0; i < 75; i++) {
    try { const r = await fetch(BASE + "/health"); if (r.ok) return true; } catch {}
    await new Promise((r) => setTimeout(r, 200));
  }
  return false;
}

async function login(page) {
  await page.goto(BASE + "/", { waitUntil: "load", timeout: 30000 }).catch(() => {});
  await page.waitForTimeout(3500);
  const urlInput = page.locator('input[type="url"], input[placeholder*="http" i], input[placeholder*="server" i]').first();
  if (await urlInput.count()) {
    await urlInput.fill(BASE);
    await page.locator('button:has-text("Connect"), button:has-text("Continue"), button[type="submit"]').first().click();
    await page.waitForTimeout(2500);
  }
  const pwInput = page.locator('input[type="password"]').first();
  try { await pwInput.waitFor({ timeout: 8000 }); } catch {}
  if (await pwInput.count()) {
    await pwInput.fill(PW);
    await page.locator('button:has-text("Login"), button:has-text("Log in"), button:has-text("Sign in"), button[type="submit"]').first().click();
    await page.waitForTimeout(3500);
  }
}

async function createBudgetAndAccounts(page, label, nAccounts) {
  const existing = page.locator('text="Relay Test Budget"').first();
  if (await existing.count()) { await existing.click(); await page.waitForTimeout(5000); }
  const createBtn = page.locator('button:has-text("Start budgeting"), button:has-text("Create new budget"), button:has-text("Add budget"), button:has-text("New budget"), button:has-text("Create a budget"), button:has-text("Create new file")').first();
  if (await createBtn.count()) {
    await createBtn.click();
    try { await page.waitForFunction(() => !document.body.innerText.includes("Creating budget"), { timeout: 20000 }); } catch {}
    await page.waitForTimeout(2000);
    const nameInput = page.locator('input[placeholder*="name" i], input[type="text"]').first();
    if (await nameInput.count()) {
      await nameInput.fill("Relay Test Budget");
      const ok = page.locator('button:has-text("Create"), button:has-text("Continue"), button[type="submit"]').first();
      if (await ok.count()) await ok.click();
      await page.waitForTimeout(4500);
    }
  }
  for (let i = 1; i <= nAccounts; i++) {
    const addAcct = page.locator('button:has-text("Add account")').first();
    if (!(await addAcct.count())) { console.log(`${label}: no Add account button at ${i}`); break; }
    await addAcct.click(); await page.waitForTimeout(1800);
    const localBtn = page.getByText("Create a local account", { exact: true }).first();
    if (await localBtn.count()) { await localBtn.click(); await page.waitForTimeout(1300); }
    const acctName = page.locator('input[placeholder*="e.g. Bank" i]').first();
    if (await acctName.count()) {
      await acctName.click();
      await acctName.pressSequentially(`Test Account ${i}`, { delay: 25 });
      await page.waitForTimeout(500);
      const ok = page.locator('button:text-is("Create")').first();
      if (await ok.count()) await ok.click();
      await page.waitForTimeout(2200);
    }
  }
  const text = await page.evaluate(() => document.body.innerText);
  check(`${label}: budget UI reached`, /budget/i.test(text), text.slice(0, 200));
}

const SETTINGS_PAGES = [
  ["general", "General"],
  ["schedules", "Schedules"],
  ["payees", "Payees"],
  ["tags", "Tags"],
  ["rules", "Rules"],
  ["bank-sync", "Bank Sync"],
  ["advanced", "Advanced"],
  ["experimental", "Experimental"],
];

async function sweepSettings(page, label, sink) {
  for (const [slug, title] of SETTINGS_PAGES) {
    const before = sink.length;
    await page.goto(`${BASE}/settings/${slug}`, { waitUntil: "load", timeout: 30000 }).catch(() => {});
    await page.waitForTimeout(3500);
    const text = await page.evaluate(() => document.body.innerText).catch(() => "");
    const newEntries = sink.slice(before);
    const bad = newEntries.filter((l) => /-> (4|5)\d\d|REQFAILED|PAGEERROR|CONSOLE/.test(l));
    check(`${label} settings/${slug}: renders`, text.length > 50, text.slice(0, 150));
    check(`${label} settings/${slug}: zero toasts`, !text.includes("Something internally went wrong"));
    check(`${label} settings/${slug}: zero failed requests/errors`, bad.length === 0, bad.join(" | "));
    const banners = await page.evaluate(() => document.querySelectorAll("#actual-relay-bank-sync-banner").length).catch(() => -1);
    const secBanners = await page.evaluate(() => document.querySelectorAll("#actual-relay-security-banner").length).catch(() => -1);
    check(`${label} settings/${slug}: security banner at most once`, secBanners >= 0 && secBanners <= 1, `count=${secBanners}`);
    if (slug !== "general") check(`${label} settings/${slug}: security banner absent`, secBanners === 0, `count=${secBanners}`);
    if (slug === "bank-sync") {
      check(`${label} settings/bank-sync: banner present exactly once`, banners === 1, `count=${banners}`);
      check(`${label} settings/bank-sync: banner text`, text.includes("sync-only server, so these providers can't be set"));
    } else {
      check(`${label} settings/${slug}: banner absent`, banners === 0, `count=${banners}`);
    }
    netLog.push(`-- ${label} settings/${slug} (${title}) entries: ${newEntries.length}`);
  }
}

async function clickAndAssertNotice(page, label, locator, name, sink, noticeRe) {
  const before = sink.length;
  await locator.evaluate((el) => el.click());
  await page.waitForTimeout(900);
  const text = await page.evaluate(() => document.body.innerText).catch(() => "");
  const bad = sink.slice(before).filter((l) => /-> (4|5)\d\d|REQFAILED|PAGEERROR/.test(l));
  check(`${label}: ${name} shows relay notice`, noticeRe.test(text), text.slice(-300));
  check(`${label}: ${name} no toast`, !text.includes("Something internally went wrong"));
  check(`${label}: ${name} no failed request`, bad.length === 0, bad.join(" | "));
  const modal = await page.evaluate(() => {
    const els = [...document.querySelectorAll('[role="dialog"], [data-testid*="modal" i]')];
    return els.filter((e) => e.offsetParent !== null).map((e) => e.innerText.slice(0, 80));
  }).catch(() => []);
  const newModals = modal.filter((m) => !m.startsWith("Add account"));
  check(`${label}: ${name} opens no wizard/modal`, newModals.length === 0, modal.join(" | "));
  await page.keyboard.press("Escape").catch(() => {});
  await page.waitForTimeout(5300); // notice auto-dismiss
}


async function greyState(locator) {
  return locator.evaluate((el) => {
    const cs = getComputedStyle(el);
    return {
      greyed: el.classList.contains("actual-relay-dead"),
      opacity: parseFloat(cs.opacity),
      cursor: cs.cursor,
      disabled: !!el.disabled,
      ariaDisabled: el.getAttribute("aria-disabled"),
    };
  }).catch(() => ({}));
}

async function checkGreyed(page, label, locator, name, { expectDisabled = false } = {}) {
  const st = await greyState(locator);
  check(`${label}: ${name} greyed`, st.greyed === true && st.opacity < 1 && st.cursor === "not-allowed" && st.ariaDisabled === "true", JSON.stringify(st));
  check(`${label}: ${name} disabled-attr ${expectDisabled ? "set by client" : "not set (still clickable)"}`, st.disabled === expectDisabled, JSON.stringify(st));
}

async function checkNotGreyed(page, label, locator, name) {
  const st = await greyState(locator);
  check(`${label}: ${name} NOT greyed`, st.greyed === false && st.ariaDisabled !== "true", JSON.stringify(st));
}

async function spaBanner(page, label) {
  await page.goto(BASE + "/settings/general", { waitUntil: "load", timeout: 30000 }).catch(() => {});
  await page.waitForTimeout(3000);
  await page.evaluate(() => { window.__relaySpaMarker = "alive"; });
  const nav = page.locator('a[href="/settings/bank-sync"]').first();
  check(`${label}: SPA nav link to Bank Sync present`, (await nav.count()) > 0);
  if (await nav.count()) {
    await nav.click();
    await page.waitForTimeout(2500);
    const st = await page.evaluate(() => ({
      marker: window.__relaySpaMarker,
      banners: document.querySelectorAll("#actual-relay-bank-sync-banner").length,
      path: location.pathname,
    })).catch(() => ({}));
    check(`${label}: SPA into Bank Sync shows banner, no reload`, st.marker === "alive" && st.banners === 1 && st.path === "/settings/bank-sync", JSON.stringify(st));
    const back = page.locator('a[href="/settings/general"]').first();
    if (await back.count()) {
      await back.click();
      await page.waitForTimeout(2500);
      const st2 = await page.evaluate(() => ({
        marker: window.__relaySpaMarker,
        banners: document.querySelectorAll("#actual-relay-bank-sync-banner").length,
        pad: document.body.style.paddingTop,
      })).catch(() => ({}));
      check(`${label}: SPA away removes banner + padding, no reload`, st2.marker === "alive" && st2.banners === 0 && !st2.pad, JSON.stringify(st2));
    } else {
      check(`${label}: SPA nav link back to General present`, false);
    }
  }
}


async function securityBanner(page, label) {
  await page.goto(BASE + "/settings/general", { waitUntil: "load", timeout: 30000 }).catch(() => {});
  await page.waitForTimeout(3500);
  const text0 = await page.evaluate(() => document.body.innerText).catch(() => "");
  check(`${label}: multi-user UI correctly hidden`, !/User Directory|User Access Management/.test(text0));
  const anchor = page.locator('#start-using').first();
  check(`${label}: OpenID anchor present on General`, (await anchor.count()) > 0);
  if (await anchor.count()) {
    await anchor.evaluate((el) => el.scrollIntoView({ block: "center" }));
    await page.waitForTimeout(1500);
    const st = await page.evaluate(() => ({
      sec: document.querySelectorAll("#actual-relay-security-banner").length,
      bank: document.querySelectorAll("#actual-relay-bank-sync-banner").length,
      text: document.getElementById("actual-relay-security-banner")?.textContent || "",
    })).catch(() => ({}));
    check(`${label}: security banner present once when section in view`, st.sec === 1 && st.bank === 0, JSON.stringify(st));
    check(`${label}: security banner text`, /API keys and OpenID aren't part of this relay/.test(st.text || ""));
    if (label === "A") await page.screenshot({ path: `${SHOTS}/A-security-banner.png` }).catch(() => {});
    await page.evaluate(() => {
      const scrollers = [...document.querySelectorAll("*")].filter((e) => e.scrollTop > 0);
      scrollers.forEach((e) => { e.scrollTop = 0; });
      window.scrollTo(0, 0);
    });
    await page.waitForTimeout(1500);
    const gone = await page.evaluate(() => document.querySelectorAll("#actual-relay-security-banner").length).catch(() => -1);
    check(`${label}: security banner gone after scrolling away`, gone === 0, `count=${gone}`);
  }
}

async function deadButtons(page, label, sink) {
  await page.goto(BASE + "/settings/bank-sync", { waitUntil: "load", timeout: 30000 }).catch(() => {});
  await page.waitForTimeout(3500);
  await page.screenshot({ path: `${SHOTS}/${label}-bank-sync.png` }).catch(() => {});
  if (label === "A") {
    await page.emulateMedia({ colorScheme: "dark" }).catch(() => {});
    await page.reload({ waitUntil: "load", timeout: 30000 }).catch(() => {});
    await page.waitForTimeout(3500);
    const darkBanners = await page.evaluate(() => document.querySelectorAll("#actual-relay-bank-sync-banner").length).catch(() => -1);
    check("A: banner present after dark-scheme reload", darkBanners === 1, `count=${darkBanners}`);
    await page.screenshot({ path: `${SHOTS}/A-bank-sync-dark.png` }).catch(() => {});
    await page.emulateMedia({ colorScheme: "light" }).catch(() => {});
    await page.reload({ waitUntil: "load", timeout: 30000 }).catch(() => {});
    await page.waitForTimeout(3500);
  }
  const scriptLoaded = await page.evaluate(() => !!document.querySelector('script[src*="relay-notice"]')).catch(() => false);
  check(`${label}: notice script loaded`, scriptLoaded);

  await page.waitForTimeout(700); // greying poll
  const navLink = page.locator('a[href="/settings/bank-sync"]').first();
  if (await navLink.count()) await checkNotGreyed(page, label, navLink, "nav Bank Sync link");
  const setups = page.locator('button:text-is("Set up")');
  check(`${label}: 5 Set up buttons`, (await setups.count()) === 5, `count=${await setups.count()}`);
  for (let i = 0; i < (await setups.count()); i++) {
    await checkGreyed(page, label, setups.nth(i), `Set up #${i}`);
    await clickAndAssertNotice(page, label, setups.nth(i), `Set up #${i}`, sink, /Bank sync isn't part of this relay/);
    if (i === 0) {
      // screenshot with notice visible: click again and shoot fast
      await setups.nth(i).evaluate((el) => el.click());
      await page.waitForTimeout(600);
      await page.screenshot({ path: `${SHOTS}/${label}-notice.png` }).catch(() => {});
      await page.waitForTimeout(5000);
    }
  }
  const linkBank = page.locator('button:text-is("Link bank account")');
  for (let i = 0; i < (await linkBank.count()); i++) {
    const disabled = await linkBank.nth(i).evaluate((el) => el.disabled).catch(() => false);
    await checkGreyed(page, label, linkBank.nth(i), `Link bank account #${i}`, { expectDisabled: disabled });
    if (disabled) { console.log(`${label}: Link bank account #${i} disabled (not configured), cannot click, by design`); continue; }
    await clickAndAssertNotice(page, label, linkBank.nth(i), `Link bank account #${i}`, sink, /Bank sync isn't part of this relay/);
  }
  const editSetup = page.locator('button:text-is("Edit setup")');
  console.log(`${label}: Edit setup buttons present: ${await editSetup.count()} (expected 0 while unconfigured)`);
  for (let i = 0; i < (await editSetup.count()); i++) {
    await clickAndAssertNotice(page, label, editSetup.nth(i), `Edit setup #${i}`, sink, /Bank sync isn't part of this relay/);
  }
  const linkRows = page.locator('button:text-is("Link account")');
  const nRows = await linkRows.count();
  check(`${label}: Link account rows present`, nRows > 0, `count=${nRows}`);
  for (let i = 0; i < nRows; i++) {
    await checkGreyed(page, label, linkRows.nth(i), `Link account row #${i}`);
    await clickAndAssertNotice(page, label, linkRows.nth(i), `Link account row #${i}`, sink, /Bank sync isn't part of this relay/);
  }

  // Add-account modal -> "Set up bank sync"
  await page.goto(BASE + "/budget", { waitUntil: "load", timeout: 30000 }).catch(() => {});
  await page.waitForTimeout(3000);
  const addAcct = page.locator('button:has-text("Add account")').first();
  if (await addAcct.count()) {
    await checkNotGreyed(page, label, addAcct, "Add account");
    await addAcct.click(); await page.waitForTimeout(2000);
    const setupSync = page.locator('button:has-text("Set up bank sync")').first();
    if (await setupSync.count()) {
      await page.waitForTimeout(700);
      await checkGreyed(page, label, setupSync, "Add-account Set up bank sync");
      await clickAndAssertNotice(page, label, setupSync, "Add-account Set up bank sync", sink, /Bank sync isn't part of this relay/);
    } else {
      check(`${label}: Add-account Set up bank sync present`, false, await page.evaluate(() => document.body.innerText.slice(-400)));
    }
    await page.keyboard.press("Escape").catch(() => {});
    await page.waitForTimeout(800);
  } else {
    check(`${label}: Add account button present`, false);
  }

  // General -> Security: OpenID start + Add key
  await page.goto(BASE + "/settings/general", { waitUntil: "load", timeout: 30000 }).catch(() => {});
  await page.waitForTimeout(3500);
  const openid = page.locator('#start-using, button:has-text("Start using OpenID")').first();
  if (await openid.count()) {
    await page.waitForTimeout(700);
    await checkGreyed(page, label, openid, "OpenID start");
    await clickAndAssertNotice(page, label, openid, "OpenID start", sink, /OpenID isn't part of this relay|not part of this relay/);
  } else {
    check(`${label}: OpenID start button present`, false, await page.evaluate(() => document.body.innerText.slice(0, 400)));
  }
  const addKey = page.locator('button:has-text("Add key"), button:text-is("Create key")').first();
  if (await addKey.count()) {
    await checkGreyed(page, label, addKey, "Add key");
    await clickAndAssertNotice(page, label, addKey, "Add key", sink, /API keys aren't part of this relay|not part of this relay/);
  } else {
    console.log(`${label}: Add key button not found on General/Security (checking text)`);
    const t = await page.evaluate(() => document.body.innerText);
    console.log(t.slice(0, 600));
    check(`${label}: Add key button present`, false);
  }

  // Synthetic matcher check (A only): labels that cannot all be
  // reached in a fresh budget (account-header "Bank Sync",
  // Edit/Unlink for previously-linked accounts) plus the
  // provider-ancestor scoping of "Set up".
  if (label === "A") {
    await page.evaluate(() => {
      const wrap = document.createElement("div");
      wrap.id = "relay-synthetic";
      for (const t of ["Bank Sync", "Edit", "Unlink account", "Add account", "Set up", "Link account"]) {
        const b = document.createElement("button");
        b.textContent = t;
        b.dataset.synthetic = t;
        wrap.appendChild(b);
      }
      const a = document.createElement("a");
      a.href = "/settings/bank-sync";
      a.textContent = "Bank Sync";
      a.dataset.synthetic = "nav-link";
      wrap.appendChild(a);
      document.body.appendChild(wrap);
    });
    await page.waitForTimeout(900);
    const syn = await page.evaluate(() => {
      const out = {};
      document.querySelectorAll("[data-synthetic]").forEach((el) => {
        out[el.dataset.synthetic] = el.classList.contains("actual-relay-dead");
      });
      return out;
    }).catch(() => ({}));
    check("A: synthetic account-header Bank Sync button greyed", syn["Bank Sync"] === true, JSON.stringify(syn));
    check("A: synthetic Link account greyed", syn["Link account"] === true, JSON.stringify(syn));
    check("A: synthetic Edit NOT greyed", syn["Edit"] === false, JSON.stringify(syn));
    check("A: synthetic Unlink account NOT greyed", syn["Unlink account"] === false, JSON.stringify(syn));
    check("A: synthetic Add account NOT greyed", syn["Add account"] === false, JSON.stringify(syn));
    check("A: synthetic Set up without provider ancestor NOT greyed", syn["Set up"] === false, JSON.stringify(syn));
    check("A: synthetic nav Bank Sync link NOT greyed", syn["nav-link"] === false, JSON.stringify(syn));
    await page.evaluate(() => document.getElementById("relay-synthetic")?.remove());
  }
}

async function main() {
  const DATA = "/tmp/relay-settings-data";
  fs.rmSync(DATA, { recursive: true, force: true });
  const relay = spawn(BIN, ["--data-dir", DATA, "--web-dir", WEB, "--host", "127.0.0.1", "--port", "5007"],
    { stdio: ["ignore", "pipe", "pipe"] });
  relay.stderr.on("data", (d) => process.stdout.write("[relay:err] " + d));
  let proxyMode = "relay";
  const API_PREFIXES = ["/account/", "/sync/", "/info", "/health", "/api-keys", "/admin/", "/relay", "/gocardless/", "/simplefin/", "/pluggyai/", "/akahu/", "/enablebanking/", "/secret", "/openid/"];
  const MIME = { ".html": "text/html", ".js": "application/javascript", ".css": "text/css", ".json": "application/json", ".webmanifest": "application/manifest+json", ".wasm": "application/wasm", ".png": "image/png", ".ico": "image/x-icon", ".svg": "image/svg+xml", ".txt": "text/plain", ".woff2": "font/woff2" };
  const proxy = http.createServer((req, res) => {
    const url = new URL(req.url, BASE);
    const isApi = API_PREFIXES.some((p) => url.pathname.startsWith(p));
    if (proxyMode === "old" && !isApi && (req.method === "GET" || req.method === "HEAD")) {
      let file = path.join(WEB, decodeURIComponent(url.pathname));
      if (!file.startsWith(WEB) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) file = path.join(WEB, "index.html");
      const body = fs.readFileSync(file);
      res.writeHead(200, {
        "Content-Type": MIME[path.extname(file)] || "application/octet-stream",
        "Cross-Origin-Opener-Policy": "same-origin",
        "Cross-Origin-Embedder-Policy": "require-corp",
        "Content-Security-Policy": "default-src 'self' blob:; img-src 'self' blob: data:; script-src 'self' 'unsafe-eval' blob:; style-src 'self' 'unsafe-inline'; font-src 'self' data:; connect-src http: https:",
      });
      res.end(req.method === "HEAD" ? undefined : body);
      return;
    }
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", async () => {
      try {
        const r = await fetch("http://127.0.0.1:5007" + req.url, {
          method: req.method,
          headers: { ...req.headers, host: "127.0.0.1:5007" },
          body: ["GET", "HEAD"].includes(req.method) ? undefined : Buffer.concat(chunks),
        });
        const buf = Buffer.from(await r.arrayBuffer());
        const headers = {};
        r.headers.forEach((v, k) => { if (k !== "content-encoding" && k !== "transfer-encoding") headers[k] = v; });
        res.writeHead(r.status, headers);
        res.end(buf);
      } catch (e) { res.writeHead(502); res.end(String(e)); }
    });
  });
  await new Promise((r) => proxy.listen(5006, "127.0.0.1", r));

  try {
    check("relay comes up", await waitUp());
    const health = await api("GET", "/health");
    console.log("health:", JSON.stringify(health.json));
    check(`health version ${EXPECTED_VERSION}`, health.json?.version === EXPECTED_VERSION);
    await api("POST", "/account/bootstrap", { password: PW });
    const loginRes = await api("POST", "/account/login", { password: PW });
    const token = loginRes.json.data.token;
    for (const p of ["gocardless", "simplefin", "pluggyai", "akahu", "enablebanking"]) {
      const s = await api("POST", `/${p}/status`, {}, token);
      check(`status stub ${p}`, s.status === 200 && s.json?.data?.configured === false, `${s.status} ${s.text}`);
    }
    const sec = await fetch(BASE + "/secret/gocardless_secretId", { headers: { "X-Actual-Token": token } });
    check("secret check 404 key not found", sec.status === 404, `status=${sec.status}`);

    const browser = await chromium.launch({ executablePath: CHROME, args: ["--no-sandbox"] });
    try {
      console.log("\n== Scenario A: fresh profile, 8 accounts ==");
      const ctxA = await browser.newContext();
      const pageA = await ctxA.newPage();
      const sinkA = []; capture(pageA, "A", sinkA);
      await login(pageA);
      await createBudgetAndAccounts(pageA, "A", 8);
      await sweepSettings(pageA, "A", sinkA);
      await spaBanner(pageA, "A");
      await securityBanner(pageA, "A");
      await deadButtons(pageA, "A", sinkA);
      await ctxA.close();

      console.log("\n== Scenario B: upgrade from pre-v0.1.9 SW ==");
      const profileDir = "/tmp/relay-settings-profile";
      fs.rmSync(profileDir, { recursive: true, force: true });
      const ctxB = await chromium.launchPersistentContext(profileDir, { executablePath: CHROME, args: ["--no-sandbox"] });
      const pageB = ctxB.pages()[0] || (await ctxB.newPage());
      const sinkB = []; capture(pageB, "B", sinkB);
      proxyMode = "old";
      await login(pageB);
      await createBudgetAndAccounts(pageB, "B-phase1", 2);
      await pageB.reload({ waitUntil: "load", timeout: 30000 }).catch(() => {});
      await pageB.waitForTimeout(4000);
      const sw1 = await pageB.evaluate(async () => {
        const reg = await navigator.serviceWorker.getRegistration("/");
        return { active: !!reg?.active, controlled: !!navigator.serviceWorker.controller,
                 script: !!document.querySelector('script[src*="relay-notice"]') };
      }).catch(() => ({}));
      console.log("B phase1 SW:", JSON.stringify(sw1));
      check("B: old SW controlling, no notice script", sw1.active && !sw1.script, JSON.stringify(sw1));
      await pageB.waitForTimeout(2000);
      proxyMode = "relay";
      let scriptLoaded = false, reloads = 0;
      for (let i = 1; i <= 2 && !scriptLoaded; i++) {
        reloads = i;
        await pageB.reload({ waitUntil: "load", timeout: 30000 }).catch(() => {});
        await pageB.waitForTimeout(5000);
        scriptLoaded = await pageB.evaluate(() => !!document.querySelector('script[src*="relay-notice"]')).catch(() => false);
        console.log(`B reload ${i}: scriptLoaded=${scriptLoaded}`);
      }
      check("B: notice loaded within 2 normal reloads", scriptLoaded, `reloads=${reloads}`);
      const bodyText = await pageB.evaluate(() => document.body.innerText).catch(() => "");
      if (/Sign in/i.test(bodyText)) { await login(pageB); await createBudgetAndAccounts(pageB, "B-relogin", 0); }
      await sweepSettings(pageB, "B", sinkB);
      await spaBanner(pageB, "B");
      await securityBanner(pageB, "B");
      await deadButtons(pageB, "B", sinkB);
      await ctxB.close();
    } finally { await browser.close(); }
  } finally {
    relay.kill("SIGTERM");
    proxy.close();
  }
  console.log("\n---- full network/console log (API + errors) ----");
  console.log(netLog.join("\n"));
  console.log(`\nPASS count: ${passCount}, FAIL count: ${failures.length}`);
  if (failures.length) { console.log("SETTINGS SWEEP FAILED:", failures); process.exit(1); }
  console.log("SETTINGS SWEEP OK");
}

main().catch((e) => { console.error("browser-check-settings crashed:", e); process.exit(1); });
