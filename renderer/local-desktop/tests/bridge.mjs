// The production bundle over the real Rust dispatcher and a temporary SQLite
// diary. Commands named "external:" run on a second connection, just as the
// terminal app or another window would. Only Tauri's transport is replaced.
import { chromium, firefox, webkit } from "@playwright/test";
import { strict as assert } from "node:assert";
import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";

export const today = "2031-04-22";
// A write can take half a minute on a busy disk.
const patience = 45000;

// Timings keep the browser's own timers and only pin the date.
export async function openDiary({ now = today + "T15:05:00-04:00", timers = false } = {}) {
  const binary = process.env.NUTRITERM_TEST_BRIDGE;
  assert(binary, "Set NUTRITERM_TEST_BRIDGE to the local.rs example executable.");
  const engine = { chromium, firefox, webkit }[process.env.BROWSER || (process.env.WEBKIT ? "webkit" : "chromium")];
  const browser = await engine.launch({ executablePath: process.env.BROWSER_PATH || undefined });
  const bridge = spawn(binary, [], { stdio: ["pipe", "pipe", "inherit"] });
  // The IDs let commands run side by side, as they do in the shell.
  const operations = [], waiting = new Map();
  let count = 0;
  createInterface({ input: bridge.stdout }).on("line", line => {
    const { id, ok, value, error } = JSON.parse(line);
    const [resolve, reject] = waiting.get(id);
    waiting.delete(id);
    if (ok) resolve(value);
    else reject(Error(error));
  });
  bridge.on("exit", () => { for (const [, reject] of waiting.values()) reject(Error("Rust IPC stopped")); });
  const send = (method, args) => new Promise((resolve, reject) => {
    waiting.set(++count, [resolve, reject]);
    bridge.stdin.write(JSON.stringify({ id: count, method, args }) + "\n");
  });
  const page = await browser.newPage({ viewport: { width: 1440, height: 1024 } });
  page.setDefaultTimeout(patience);
  page.setDefaultNavigationTimeout(60000); // The first one can be slow on a busy host.
  const errors = [], alerts = [];
  page.on("pageerror", error => errors.push(error.message));
  page.on("console", message => { if (message.type() === "error") errors.push(message.text()); });
  page.on("dialog", async dialog => {
    alerts.push(dialog.message());
    await dialog.accept().catch(() => {}); // The page it belonged to is gone.
  });
  await page.route("**/*", route => {
    const { pathname } = new URL(route.request().url());
    return route.fulfill({ path: fileURLToPath(new URL("../dist" + pathname, import.meta.url)) });
  });
  await page.exposeFunction("readLocal", (method, args) => {
    operations.push(method);
    return send(method, args);
  });
  await page.addInitScript(() => {
    // hold.saveNote keeps the next saveNote command waiting. fail.saveNote
    // rejects it before it reaches the diary.
    const held = window.held = {};
    window.hold = {};
    window.fail = {};
    const shell = {
      // `window.closed` is the browser's own and can't be set.
      closeAfterProfile: () => { window.closedAfterSave = window.profilePending === false; },
      displayLayout: () => "panel",
      windowZoom: () => null,
      syncStatus: () => ({ server: null }),
      updateStatus: () => ({ enabled: false, due: false }),
      barcodeOnlineStatus: () => ({ always: false }),
      barcodeSearch: () => ({ preparing: false, limited: false, foods: [] }),
    };
    window.__TAURI__ = { core: { async invoke(command, { method, args, pending }) {
      if (command === "profile_pending") { window.profilePending = pending; return; }
      if (command !== "local") throw Error("Unexpected IPC command " + command);
      if (shell[method]) return shell[method]();
      if (window.fail[method]) {
        window.fail[method]--;
        throw "Diary busy";
      }
      if (window.hold[method]) {
        window.hold[method]--;
        const refusal = await new Promise(resolve => { (held[method] ??= []).push(resolve); });
        if (refusal) throw refusal;
      }
      return window.readLocal(method, args);
    } } };
  });
  if (timers) await page.addInitScript(fixed => {
    const Real = Date;
    window.Date = class extends Real {
      constructor(...args) { super(...(args.length ? args : [fixed])); }
      static now() { return fixed; }
    };
  }, Date.parse(now));
  else await page.clock.setFixedTime(new Date(now));
  await send("dataVersion", []); // The first command imports the catalog.

  const visit = async (date = today, tab = "diary") => {
    await page.goto("https://local.test/index.html?tab=" + tab + "&date=" + date);
    // "Opening your diary" has a heading too.
    await page.locator("main:not(:has(.local-loading)) h1").first().waitFor();
  };
  return {
    page, errors, alerts, operations, visit,
    invoke: (method, ...args) => send(method, args),
    // Another program on the same diary.
    other: (method, ...args) => send("external:" + method, args),
    tables: async (date = today) => (await send("day", [date])).tables,
    hold: method => page.evaluate(m => { window.hold[m] = 1; }, method),
    fail: (method, times = 1) => page.evaluate(([m, n]) => { window.fail[m] = n; }, [method, times]),
    held: method => page.waitForFunction(m => window.held[m]?.length, method),
    release: (method, refusal) => page.evaluate(([m, text]) => {
      for (const go of window.held[m].splice(0)) go(text);
    }, [method, refusal]),
    button: name => page.getByRole("button", { name, exact: true }),
    async close() {
      await browser.close(); // First, as the page may still be sending.
      bridge.stdin.end();
    },
  };
}

export async function until(read, expected, message) {
  const end = performance.now() + patience;
  let value;
  do {
    value = await read();
    if (isDeepStrictEqual(value, expected)) return;
    await new Promise(resolve => setTimeout(resolve, 50));
  } while (performance.now() < end);
  assert.deepEqual(value, expected, message);
}

// Run every case even after a failure, then report all of them.
export async function run(cases) {
  let failed = 0;
  const only = process.env.ONLY;
  for (const [name, test] of Object.entries(cases)) {
    if (only && !name.includes(only)) continue;
    try {
      await test();
      console.log("ok   " + name);
    } catch (error) {
      failed++;
      console.log("FAIL " + name + "\n     " + String(error.message).split("\n").slice(0, 6).join("\n     "));
    }
  }
  return failed;
}
