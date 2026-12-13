// browser-check.mjs — headless check of the real v26.12.0 web client
// against the Rust relay (host binary).
//
// Flow: start relay -> bootstrap via API -> open the app in headless
// Chromium -> check crossOriginIsolated -> set the server URL ->
// log in with the password -> verify the budget list renders ->
// create a budget in the UI -> verify it reached the relay (API
// list-user-files) and the UI shows it.
//
// Run: node browser-check.mjs
// Exits non-zero on any failed check; prints page text at each step
// so the flow can be debugged if upstream's UI changes.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
// Playwright: `npm i -D playwright-core` in this repo, or point
// PLAYWRIGHT_CORE_PATH at an existing playwright-core entry file.
const { chromium } = await import(process.env.PLAYWRIGHT_CORE_PATH || "playwright-core");

const CODE = process.env.ACTUAL_RELAY_CODE ||
  path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const BIN = path.join(CODE, "target/release/actual-relay");
const DATA = "/tmp/relay-browser-data";
const BASE = "http://127.0.0.1:5006";
const PW = "correct horse battery staple";

const failures = [];
function check(name, cond, extra = "") {
  console.log((cond ? "PASS " : "FAIL ") + name + (extra && !cond ? " :: " + extra : ""));
  if (!cond) failures.push(name);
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

async function waitUp(timeoutMs = 15000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    try {
      const r = await fetch(BASE + "/health");
      if (r.ok) return true;
    } catch {}
    await new Promise((r) => setTimeout(r, 200));
  }
  return false;
}

async function main() {
  fs.rmSync(DATA, { recursive: true, force: true });
  const relay = spawn(BIN, ["--data-dir", DATA, "--web-dir", path.join(CODE, "web"), "--host", "127.0.0.1", "--port", "5006"], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  relay.stdout.on("data", (d) => process.stdout.write("[relay] " + d));
  relay.stderr.on("data", (d) => process.stdout.write("[relay:err] " + d));
  try {
    check("relay comes up", await waitUp());
    const b = await api("POST", "/account/bootstrap", { password: PW });
    check("bootstrap via API", b.status === 200, JSON.stringify(b.json));
    const login = await api("POST", "/account/login", { password: PW });
    check("login via API", login.status === 200, JSON.stringify(login.json));
    const token = login.json.data.token;

    const browser = await chromium.launch({
      executablePath: process.env.CHROME_PATH || undefined,
      args: ["--no-sandbox"],
    });
    try {
      const page = await browser.newPage();
      const consoleErrors = [];
      const failedRequests = [];
      page.on("console", (m) => {
        if (m.type() === "error") consoleErrors.push(m.text());
      });
      page.on("pageerror", (e) => consoleErrors.push("pageerror: " + e.message));
      page.on("requestfailed", (r) => failedRequests.push(r.url() + " :: " + (r.failure()?.errorText || "")));
      page.on("response", (r) => {
        if (r.status() >= 400) failedRequests.push(r.url() + " :: HTTP " + r.status());
      });

      await page.goto(BASE + "/", { waitUntil: "load", timeout: 30000 });
      check("page loads", true);
      const isolated = await page.evaluate(() => window.crossOriginIsolated);
      check("crossOriginIsolated === true (COOP+COEP working)", isolated === true, String(isolated));
      await page.waitForTimeout(3000);
      let text = (await page.evaluate(() => document.body.innerText)).slice(0, 1200);
      console.log("--- first screen text ---\n" + text + "\n---");
      check("app renders (mentions Actual or a server prompt)",
        /Actual|server|budget/i.test(text), text.slice(0, 200));

      // The first-run screen asks for the server URL. Find the
      // input + submit; be tolerant of upstream wording changes.
      const urlInput = page.locator('input[type="url"], input[placeholder*="http" i], input[placeholder*="server" i]').first();
      if (await urlInput.count()) {
        await urlInput.fill(BASE);
        const go = page.locator('button:has-text("Connect"), button:has-text("Continue"), button[type="submit"]').first();
        await go.click();
        await page.waitForTimeout(2500);
        text = (await page.evaluate(() => document.body.innerText)).slice(0, 1200);
        console.log("--- after server URL ---\n" + text + "\n---");
      } else {
        console.log("(no server-URL input found; app may already be pointed at the server)");
      }

      // Password login form.
      const pwInput = page.locator('input[type="password"]').first();
      check("password field present", (await pwInput.count()) > 0);
      if (await pwInput.count()) {
        await pwInput.fill(PW);
        const submit = page.locator('button:has-text("Login"), button:has-text("Log in"), button:has-text("Sign in"), button[type="submit"]').first();
        await submit.click();
        await page.waitForTimeout(3000);
        text = (await page.evaluate(() => document.body.innerText)).slice(0, 1500);
        console.log("--- after login ---\n" + text + "\n---");
      }
      check("budget list renders after login",
        /budget|create|demo|welcome/i.test(text), text.slice(0, 300));

      // Create a budget in the UI (exercises the full sync path
      // through the real client: upload + sync).
      const createBtn = page.locator('button:has-text("Start budgeting"), button:has-text("Create new budget"), button:has-text("Add budget"), button:has-text("New budget"), button:has-text("Create a budget")').first();
      if (await createBtn.count()) {
        await createBtn.click();
        // Budget creation uploads the new budget to the relay; it
        // takes a few seconds (local DB init + upload + sync).
        try {
          await page.waitForFunction(
            () => !document.body.innerText.includes("Creating budget"),
            { timeout: 20000 },
          );
        } catch {
          console.log("(still showing 'Creating budget...' after 20s)");
        }
        await page.waitForTimeout(2000);
        text = (await page.evaluate(() => document.body.innerText)).slice(0, 1500);
        console.log("--- after create-budget click ---\n" + text + "\n---");
        // A fresh budget asks for a name (or offers demo data).
        const nameInput = page.locator('input[placeholder*="name" i], input[type="text"]').first();
        if (await nameInput.count()) {
          await nameInput.fill("Relay Test Budget");
          const ok = page.locator('button:has-text("Create"), button:has-text("Continue"), button[type="submit"]').first();
          if (await ok.count()) await ok.click();
          await page.waitForTimeout(4000);
          text = (await page.evaluate(() => document.body.innerText)).slice(0, 1500);
          console.log("--- after naming budget ---\n" + text + "\n---");
        }
      } else {
        console.log("(no create-budget button found on this screen)");
      }

      // Did a budget reach the relay?
      const list = await api("GET", "/sync/list-user-files", null, token);
      const files = list.json?.data || [];
      console.log("budgets on relay:", JSON.stringify(files.map((f) => ({ name: f.name, groupId: f.groupId }))));
      check("a budget file exists on the relay after UI creation", files.length >= 1,
        JSON.stringify(list.json));

      console.log("console errors:", JSON.stringify(consoleErrors.slice(0, 10)));
      console.log("failed requests:", JSON.stringify(failedRequests.slice(0, 10)));
      // The app checks api.github.com (update check) and
      // raw.githubusercontent.com (news feed) on load. In this
      // sandbox the browser has no direct internet, so those fail
      // with ERR_TUNNEL_CONNECTION_FAILED — environmental, not a
      // relay defect (on a real network they load or fail soft).
      // Only same-origin (relay) failures count here.
      const isExternal = (s) =>
        s.includes("api.github.com") || s.includes("raw.githubusercontent.com");
      // Console "Failed to load resource" lines carry no URL; they
      // are the same update/news fetches as the failed requests
      // above (ERR_TUNNEL_CONNECTION_FAILED), so filter those too.
      const relevantErrors = consoleErrors.filter(
        (e) => !isExternal(e) && !e.includes("ERR_TUNNEL_CONNECTION_FAILED"),
      );
      const relevantFailed = failedRequests.filter((u) => !isExternal(u));
      check("no page/console errors (same-origin)", relevantErrors.length === 0, relevantErrors.slice(0, 3).join(" | "));
      check("no failed requests (same-origin)", relevantFailed.length === 0, relevantFailed.slice(0, 3).join(" | "));
    } finally {
      await browser.close();
    }
  } finally {
    relay.kill("SIGTERM");
  }
  console.log();
  if (failures.length) {
    console.log("BROWSER CHECK FAILED:", failures);
    process.exit(1);
  }
  console.log("BROWSER CHECK OK");
}

main().catch((e) => {
  console.error("browser-check crashed:", e);
  process.exit(1);
});
