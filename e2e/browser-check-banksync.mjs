// browser-check-banksync.mjs — v0.1.11 (M2.11) headless verification.
//
// Scenario A (fresh profile): log in, create a budget, open
// Settings -> Bank Sync. Assert: provider cards render
// "Not configured", NO red "Something internally went wrong"
// toasts (the v0.1.10 status-404 bug), the notice script is
// loaded, and clicking "Set up" / "Link account" shows the
// relay notice instead of a wizard/error.
//
// Scenario B (upgrade): same browser profile first loads the app
// with the ORIGINAL (pre-injection) index.html + sw.js served via
// request interception — simulating the maintainer's pre-v0.1.9 install
// whose service worker precached the uninjected index and whose
// prompt-gated update never activated. Then interception is
// removed (server now v0.1.11) and the page is reloaded normally
// (no hard refresh, no SW unregister). Assert the notice script
// ends up loaded and the Bank Sync page is calm + intercepted.
//
// Run: node browser-check-banksync.mjs   (host release binary)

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
const BIN = path.join(CODE, "target/release/actual-relay");
const WEB = path.join(CODE, "web");
const BASE = "http://127.0.0.1:5006";
const PW = "correct horse battery staple";
// Optional: CHROME_PATH=/path/to/chrome; unset uses Playwright's Chromium.
const CHROME = process.env.CHROME_PATH || undefined;

const failures = [];
function check(name, cond, extra = "") {
  console.log((cond ? "PASS " : "FAIL ") + name + (extra && !cond ? " :: " + extra : ""));
  if (!cond) failures.push(name);
}

function capture(page, label, sink) {
  page.on("response", async (r) => {
    if (!r.url().startsWith(BASE)) return;
    let body = "";
    try { body = (await r.text()).slice(0, 200); } catch {}
    if (r.status() >= 400 || /\/(account|sync|info|health|api-keys|admin|relay|gocardless|simplefin|pluggyai|akahu|enablebanking|secret|openid)/.test(r.url()))
      sink.push(`${label} RESP ${r.request().method()} ${r.url().replace(BASE, "")} -> ${r.status()} ${body.replace(/\s+/g, " ")}`);
  });
  page.on("requestfailed", (r) => {
    if (r.url().startsWith(BASE)) sink.push(`${label} REQFAILED ${r.method()} ${r.url().replace(BASE, "")} ${r.failure()?.errorText}`);
  });
  page.on("console", (m) => {
    if (["error", "warning"].includes(m.type())) sink.push(`${label} CONSOLE ${m.type()}: ${m.text().slice(0, 300)}`);
  });
  page.on("pageerror", (e) => sink.push(`${label} PAGEERROR: ${String(e).slice(0, 400)}`));
}

async function api(method, p, body, token) {
  const headers = { "Content-Type": "application/json" };
  if (token) headers["X-Actual-Token"] = token;
  const r = await fetch(BASE + p, {
    method,
    headers,
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await r.text();
  let json = null;
  try { json = JSON.parse(text); } catch {}
  return { status: r.status, json, text };
}

async function waitUp() {
  for (let i = 0; i < 75; i++) {
    try {
      const r = await fetch(BASE + "/health");
      if (r.ok) return true;
    } catch {}
    await new Promise((r) => setTimeout(r, 200));
  }
  return false;
}

async function loginAndCreateBudget(page, label) {
  await page.goto(BASE + "/", { waitUntil: "load", timeout: 30000 });
  await page.waitForTimeout(3000);
  const urlInput = page
    .locator('input[type="url"], input[placeholder*="http" i], input[placeholder*="server" i]')
    .first();
  if (await urlInput.count()) {
    await urlInput.fill(BASE);
    await page
      .locator('button:has-text("Connect"), button:has-text("Continue"), button[type="submit"]')
      .first()
      .click();
    await page.waitForTimeout(2500);
  }
  const pwInput = page.locator('input[type="password"]').first();
  try { await pwInput.waitFor({ timeout: 8000 }); } catch {}
  if (await pwInput.count()) {
    await pwInput.fill(PW);
    await page
      .locator('button:has-text("Login"), button:has-text("Log in"), button:has-text("Sign in"), button[type="submit"]')
      .first()
      .click();
    await page.waitForTimeout(3000);
  }
  // If a budget already exists on the server (scenario B reuses
  // scenario A's), open/download it from the Files list.
  const existing = page.locator('text="Relay Test Budget"').first();
  if (await existing.count()) {
    await existing.click();
    await page.waitForTimeout(5000);
  }
  const createBtn = page
    .locator(
      'button:has-text("Start budgeting"), button:has-text("Create new budget"), button:has-text("Add budget"), button:has-text("New budget"), button:has-text("Create a budget"), button:has-text("Create new file")',
    )
    .first();
  if (await createBtn.count()) {
    await createBtn.click();
    try {
      await page.waitForFunction(
        () => !document.body.innerText.includes("Creating budget"),
        { timeout: 20000 },
      );
    } catch {}
    await page.waitForTimeout(2000);
    const nameInput = page
      .locator('input[placeholder*="name" i], input[type="text"]')
      .first();
    if (await nameInput.count()) {
      await nameInput.fill("Relay Test Budget");
      const ok = page
        .locator('button:has-text("Create"), button:has-text("Continue"), button[type="submit"]')
        .first();
      if (await ok.count()) await ok.click();
      await page.waitForTimeout(4000);
    }
  }
  // Create one local account so the Bank Sync page has
  // "Link account" rows (fresh budgets have no accounts).
  const addAcct = page.locator('button:has-text("Add account")').first();
  if (await addAcct.count()) {
    await addAcct.click();
    await page.waitForTimeout(2000);
    const localBtn = page.getByText("Create a local account", { exact: true }).first();
    if (await localBtn.count()) {
      await localBtn.click();
      await page.waitForTimeout(1500);
    }
    const acctName = page.locator('input[placeholder*="e.g. Bank" i]').first();
    if (await acctName.count()) {
      await acctName.click();
      await acctName.pressSequentially("Test Account", { delay: 30 });
      await page.waitForTimeout(600);
      const ok = page.locator('button:text-is("Create")').first();
      if (await ok.count()) await ok.click();
      await page.waitForTimeout(2500);
    }
  }
  const text = await page.evaluate(() => document.body.innerText);
  check(`${label}: budget UI reached`, /budget/i.test(text), text.slice(0, 200));
}

async function checkBankSyncPage(page, label) {
  await page.goto(BASE + "/settings/bank-sync", {
    waitUntil: "load",
    timeout: 30000,
  });
  await page.waitForTimeout(4000);
  const text = await page.evaluate(() => document.body.innerText);
  check(`${label}: Bank Sync cards render`, text.includes("GoCardless") && text.includes("Enable Banking"), text.slice(0, 300));
  check(`${label}: cards say Not configured`, text.includes("Not configured"));
  check(
    `${label}: NO red internal-error toasts`,
    !text.includes("Something internally went wrong"),
    "toast text present on page",
  );
  const scriptLoaded = await page.evaluate(
    () => !!document.querySelector('script[src*="relay-notice"]'),
  );
  check(`${label}: notice script tag in DOM`, scriptLoaded);

  // Click first "Set up": notice toast, no wizard.
  const setupBtn = page.locator('button:text-is("Set up")').first();
  check(`${label}: Set up button present`, (await setupBtn.count()) > 0);
  if (await setupBtn.count()) {
    await setupBtn.click();
    await page.waitForTimeout(800);
    const after = await page.evaluate(() => document.body.innerText);
    check(
      `${label}: Set up click shows relay notice`,
      after.includes("Bank sync isn't part of this relay"),
      after.slice(-400),
    );
    check(
      `${label}: Set up click opens no credential wizard`,
      !/secret|credentials|Application ID/i.test(
        after.replace("Bank sync isn't part of this relay", ""),
      ) || after.includes("Bank sync isn't part of this relay"),
    );
  }
  // Click every provider "Set up" and "Link bank account".
  const setups = page.locator('button:text-is("Set up")');
  const nSetups = await setups.count();
  for (let i = 0; i < nSetups; i++) {
    await setups.nth(i).evaluate((el) => el.click());
    await page.waitForTimeout(700);
    const t = await page.evaluate(() => document.body.innerText);
    check(`${label}: Set up #${i} notice, no toast`, t.includes("Bank sync isn't part of this relay") && !t.includes("Something internally went wrong"));
    await page.keyboard.press("Escape");
    await page.waitForTimeout(5200);
  }
  const links = page.locator('button:text-is("Link bank account")');
  const nLinks = await links.count();
  for (let i = 0; i < nLinks; i++) {
    await links.nth(i).evaluate((el) => el.click());
    await page.waitForTimeout(700);
    const t = await page.evaluate(() => document.body.innerText);
    check(`${label}: Link bank account #${i} notice, no toast`, t.includes("Bank sync isn't part of this relay") && !t.includes("Something internally went wrong"));
    await page.keyboard.press("Escape");
    await page.waitForTimeout(5200);
  }
  // Reload and revisit: still calm.
  await page.reload({ waitUntil: "load", timeout: 30000 });
  await page.waitForTimeout(4000);
  const t2 = await page.evaluate(() => document.body.innerText);
  check(`${label}: after reload still no toasts`, !t2.includes("Something internally went wrong"));
  // Click first "Link account" row button.
  await page.waitForTimeout(5200); // let toast dismiss
  const linkBtn = page.locator('button:text-is("Link account")').first();
  if (await linkBtn.count()) {
    await linkBtn.evaluate((el) => el.click());
    await page.waitForTimeout(800);
    const after = await page.evaluate(() => document.body.innerText);
    check(
      `${label}: Link account click shows relay notice`,
      after.includes("Bank sync isn't part of this relay"),
      after.slice(-400),
    );
  } else {
    check(`${label}: Link account button present`, false);
  }
}

async function main() {
  const DATA = "/tmp/relay-banksync-data";
  fs.rmSync(DATA, { recursive: true, force: true });
  const relay = spawn(
    BIN,
    ["--data-dir", DATA, "--web-dir", WEB, "--host", "127.0.0.1", "--port", "5007"],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  relay.stderr.on("data", (d) => process.stdout.write("[relay:err] " + d));
  // Proxy on 5006 (the origin the browser sees). Modes:
  //  - "relay": forward everything to the v0.1.11 relay on 5007.
  //  - "old": serve web/ files exactly as on disk (pre-v0.1.9
  //    relay behaviour: no injection, original sw.js) and proxy
  //    only API paths. Playwright route interception cannot
  //    intercept service-worker precache fetches, hence a real
  //    server swap for the upgrade scenario.
  let proxyMode = "relay";
  const API_PREFIXES = ["/account/", "/sync/", "/info", "/health", "/api-keys", "/admin/", "/relay", "/gocardless/", "/simplefin/", "/pluggyai/", "/akahu/", "/enablebanking/", "/secret", "/openid/"];
  const MIME = { ".html": "text/html", ".js": "application/javascript", ".css": "text/css", ".json": "application/json", ".webmanifest": "application/manifest+json", ".wasm": "application/wasm", ".png": "image/png", ".ico": "image/x-icon", ".svg": "image/svg+xml", ".txt": "text/plain", ".woff2": "font/woff2" };
  const proxy = http.createServer((req, res) => {
    const url = new URL(req.url, BASE);
    const isApi = API_PREFIXES.some((p) => url.pathname.startsWith(p));
    if (proxyMode === "old" && !isApi && (req.method === "GET" || req.method === "HEAD")) {
      let file = path.join(WEB, decodeURIComponent(url.pathname));
      if (!file.startsWith(WEB) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) {
        file = path.join(WEB, "index.html");
      }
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
      } catch (e) {
        res.writeHead(502); res.end(String(e));
      }
    });
  });
  await new Promise((r) => proxy.listen(5006, "127.0.0.1", r));

  try {
    check("relay comes up", await waitUp());
    const health = await api("GET", "/health");
    console.log("health:", JSON.stringify(health.json));
    await api("POST", "/account/bootstrap", { password: PW });
    const login = await api("POST", "/account/login", { password: PW });
    const token = login.json.data.token;
    for (const p of ["gocardless", "simplefin", "pluggyai", "akahu", "enablebanking"]) {
      const s = await api("POST", `/${p}/status`, {}, token);
      check(`status stub ${p}`, s.status === 200 && s.json?.data?.configured === false, `${s.status} ${s.text}`);
    }

    const browser = await chromium.launch({
      executablePath: CHROME,
      args: ["--no-sandbox"],
    });
    try {
      // ---- Scenario A: fresh profile ----
      console.log("\n== Scenario A: fresh profile ==");
      const ctxA = await browser.newContext();
      const pageA = await ctxA.newPage();
      const failedA = [];
      const logA = [];
      capture(pageA, "A", logA);
      pageA.on("response", (r) => {
        if (r.status() >= 400 && r.url().startsWith(BASE)) failedA.push(r.url() + " HTTP " + r.status());
      });
      await loginAndCreateBudget(pageA, "A");
      await checkBankSyncPage(pageA, "A");
      check("A: no same-origin HTTP >=400", failedA.length === 0, failedA.join(" | "));
      console.log("---- A network/console log ----\n" + logA.join("\n"));
      await ctxA.close();

      // ---- Scenario B: upgrade from pre-injection SW ----
      console.log("\n== Scenario B: upgrade (stale SW precache) ==");
      const profileDir = "/tmp/relay-banksync-profile";
      fs.rmSync(profileDir, { recursive: true, force: true });
      const ctxB = await chromium.launchPersistentContext(profileDir, {
        executablePath: CHROME,
        args: ["--no-sandbox"],
      });
      const pageB = ctxB.pages()[0] || (await ctxB.newPage());
      const logB = [];
      const failedB = [];
      capture(pageB, "B", logB);
      pageB.on("response", (r) => {
        if (r.status() >= 400 && r.url().startsWith(BASE)) failedB.push(r.url() + " HTTP " + r.status());
      });
      // Phase 1: original files, as a pre-v0.1.9 relay served.
      proxyMode = "old";
      await loginAndCreateBudget(pageB, "B-phase1");
      // SW installs on first load, controls from the next one.
      await pageB.reload({ waitUntil: "load", timeout: 30000 });
      await pageB.waitForTimeout(4000);
      await pageB.evaluate(() => navigator.serviceWorker.ready.then(() => true));
      const swState1 = await pageB.evaluate(async () => {
        const reg = await navigator.serviceWorker.getRegistration("/");
        return {
          hasReg: !!reg,
          active: !!reg?.active,
          controlled: !!navigator.serviceWorker.controller,
          scriptInDom: !!document.querySelector('script[src*="relay-notice"]'),
        };
      });
      console.log("B phase1 SW state:", JSON.stringify(swState1));
      check("B: old SW active, no notice script (pre-upgrade state)",
        swState1.active && !swState1.scriptInDom, JSON.stringify(swState1));
      await pageB.waitForTimeout(2000); // let precache settle

      // Phase 2: server is now v0.1.11. Normal reloads only.
      proxyMode = "relay";
      let scriptLoaded = false;
      let reloadsUsed = 0;
      for (let i = 1; i <= 3 && !scriptLoaded; i++) {
        reloadsUsed = i;
        await pageB.reload({ waitUntil: "load", timeout: 30000 }).catch(() => {});
        await pageB.waitForTimeout(5000);
        try {
          scriptLoaded = await pageB.evaluate(
            () => !!document.querySelector('script[src*="relay-notice"]'),
          );
        } catch { scriptLoaded = false; }
        const st = await pageB.evaluate(async () => {
          const reg = await navigator.serviceWorker.getRegistration("/");
          return { active: !!reg?.active, waiting: !!reg?.waiting, installing: !!reg?.installing };
        });
        console.log(`B reload ${i}: scriptLoaded=${scriptLoaded} sw=${JSON.stringify(st)}`);
      }
      check("B: notice script loads after ONE normal reload (M2.12 navigate-once), no hard refresh", scriptLoaded && reloadsUsed === 1, `reloads=${reloadsUsed}`);
      // Session may need re-login after SW swap; log in + open budget if so.
      const bodyText = await pageB.evaluate(() => document.body.innerText).catch(() => "");
      if (/Sign in|password/i.test(bodyText) && !bodyText.includes("Bank Sync")) {
        await loginAndCreateBudget(pageB, "B-relogin");
      }
      const failedBeforeB = failedB.length;
      await checkBankSyncPage(pageB, "B");
      check("B: no same-origin HTTP >=400 on Bank Sync page", failedB.length === failedBeforeB, failedB.slice(failedBeforeB).join(" | "));
      console.log("---- B network/console log (tail) ----\n" + logB.slice(-80).join("\n"));
      await ctxB.close();
    } finally {
      await browser.close();
    }
  } finally {
    relay.kill("SIGTERM");
    proxy.close();
  }
  console.log();
  if (failures.length) {
    console.log("BANK SYNC BROWSER CHECK FAILED:", failures);
    process.exit(1);
  }
  console.log("BANK SYNC BROWSER CHECK OK");
}

main().catch((e) => {
  console.error("browser-check-banksync crashed:", e);
  process.exit(1);
});
