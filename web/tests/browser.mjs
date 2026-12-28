// Start two disposable web clients and a private sync server. Test files and
// credentials stay on the worker. Optional screenshots contain only fixtures.
import { strict as assert } from "node:assert";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer as createSite } from "node:http";
import { createServer } from "node:net";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { chromium, firefox, webkit } from "@playwright/test";

const [web, sync, assets] = process.argv.slice(2).map(arg => resolve(arg));
assert(web && sync && assets, "Expected web and sync executables and a renderer directory.");
const fixture = mkdtempSync(resolve("web-fixture-"));
const file = name => join(fixture, name);
const day = "2031-04-20";
const processes = [];
const errors = [];
const replies = [];
const engine = { chromium, firefox, webkit }[process.env.BROWSER || (process.env.WEBKIT ? "webkit" : "chromium")];
const browser = await engine.launch({ executablePath: process.env.BROWSER_PATH || undefined });
// Open Food Facts, answered from this computer. Only test builds can be sent here.
const cola = "00012345678905";
const asked = [];
const foodFacts = createSite((request, response) => {
  asked.push(request);
  if (request.url.startsWith("/search?")) return response.end(JSON.stringify({ hits: [
    { code: "5901234123457", product_name: "Vanilla oat drink", brands: ["en:sample-oats"], nutrition_data_per: "100ml",
      serving_quantity: 250, serving_quantity_unit: "ml", nutriments: { "energy-kcal_100g": 46, proteins_100g: 1 } },
    { code: "96385074", product_name: "No label", brands: [], nutriments: {} },
  ] }));
  const code = request.url.match(/^\/api\/v2\/product\/(\d{14})\?fields=[\w,]+$/)?.[1];
  response.statusCode = code === cola ? 200 : 404;
  response.end(JSON.stringify(code === cola ? { code: "0012345678905", status: 1, product: {
    product_name: "Test cola", brands: "Sample", nutrition_data_per: "100ml",
    serving_quantity: 355, serving_quantity_unit: "ml",
    nutriments: { "energy-kcal_100g": 39.4366, proteins_100g: 0, carbohydrates_100g: 10.9859, sodium_100g: 0.007 },
  } } : { code, status: 0 }));
});
foodFacts.listen(0, "127.0.0.1");
await once(foodFacts, "listening");
function start(exe, args, env = {}) {
  const child = spawn(exe, args, {
    cwd: fixture,
    env: { ...process.env, ...env },
    stdio: ["ignore", "pipe", "inherit"],
  });
  processes.push(child);
  return child;
}
async function startWeb(name, endpoint) {
  const key = file(name + ".key");
  execFileSync(web, ["keygen", key], { stdio: "ignore" });
  const opts = ["--data-dir", file(name), "--port", "0", "--assets", assets, "--key-file", key];
  if (endpoint) opts.push("--sync-server", endpoint);
  const server = start(web, opts, {
    NUTRITERM_SOURCE_URL: "https://example.org/build/source.tar.gz",
    NUTRITERM_WEB_BARCODE_DOWNLOADS: name === "second" ? "1" : "0",
    NUTRITERM_TEST_FOOD_FACTS: "http://127.0.0.1:" + foodFacts.address().port,
  });
  const lines = createInterface({ input: server.stdout });
  const [line] = await Promise.race([
    once(lines, "line", { signal: AbortSignal.timeout(120000) }),
    once(server, "exit").then(() => { throw Error("Web host stopped before opening."); }),
  ]);
  const origin = line.match(/^Nutriterm ready at (http:\/\/127\.0\.0\.1:\d+)$/)?.[1];
  assert(origin, "Expected a loopback web host.");
  const response = await fetch(origin + "/api/request", {
    method: "POST", headers: { "Content-Type": "application/json", Origin: origin },
    body: JSON.stringify({ method: "day", args: [day] }),
  });
  assert.equal(response.status, 401);
  const page = await browser.newPage({ viewport: { width: 1440, height: 1024 } });
  page.setDefaultTimeout(20000);
  page.on("pageerror", error => errors.push(error.message));
  page.on("console", m => { if (m.type() === "error") errors.push(m.text().slice(0, 120)); });
  page.on("response", reply => { if (reply.url().includes("/api/")) replies.push(reply.headers()); });
  await page.goto(origin + "/?tab=diary&date=" + day);
  await page.getByRole("heading", { name: "Open your diary" }).waitFor();
  const picture = async title => {
    if (process.env.CAPTURE) {
      await page.screenshot({ path: join(process.env.CAPTURE, title + ".png"), animations: "disabled" });
    }
  };
  if (name === "first") {
    const gate = page.locator("#nt-unlock");
    assert.doesNotMatch(await gate.innerText(), /12 hours/);
    assert.doesNotMatch(await gate.evaluate(el => getComputedStyle(el).backgroundImage), /url\(/);
    assert(await gate.getByRole("link", { name: "Download this version’s source" }).isVisible());
    await picture("unlock");
    await page.setViewportSize({ width: 320, height: 640 });
    const keyHelp = gate.getByText("Where do I find my key?");
    const credits = gate.getByText("Licenses and notices", { exact: true });
    await keyHelp.press("Enter");
    assert(await gate.getByText("sh transfer.sh browser-key").isVisible());
    await credits.click();
    assert(await gate.getByRole("link", { name: "Interface libraries and notices" }).isVisible());
    assert(await gate.evaluate(el => el.scrollWidth <= el.clientWidth));
    await picture("key-help");
    await credits.click();
    await keyHelp.click();
    await page.setViewportSize({ width: 1440, height: 1024 });
    const chooser = page.waitForEvent("filechooser");
    await gate.getByRole("button", { name: "Choose browser key" }).click();
    await (await chooser).setFiles({ name: "wrong.txt", mimeType: "text/plain", buffer: Buffer.from("wrong file") });
    await gate.getByRole("status").filter({ hasText: /Choose the browser key/ }).waitFor();
    assert(await gate.getByRole("button", { name: "Choose browser key" }).isEnabled());
  }
  const unlock = async () => {
    await page.locator("#nt-file").setInputFiles(key);
    await page.locator("#nt-unlock").waitFor({ state: "detached", timeout: 30000 });
    await page.locator("main h1").first().waitFor();
  };
  await unlock();
  const method = (method, ...args) => page.evaluate(
    payload => window.__TAURI__.core.invoke("local", payload), { method, args });
  const pair = async token => {
    const server = page.locator(".nt-sync #server");
    await server.waitFor();
    assert.equal(await server.inputValue(), endpoint);
    assert(await server.evaluate(input => input.readOnly));
    assert(!(await page.locator(".nt-sync #backup").isVisible()));
    assert(!(await page.locator(".nt-sync .tabs").isVisible()));
    const expected = page.waitForEvent("filechooser");
    await page.locator(".nt-sync #choose").click();
    await (await expected).setFiles(token);
    await page.locator(".nt-sync #apply").waitFor();
    assert(!(await page.locator(".nt-sync #automatic").isVisible()));
    assert(!(await page.locator(".nt-sync #now").isVisible()));
  };
  const apply = async () => {
    await page.locator(".nt-sync #apply").click();
    await page.locator(".nt-sync #automatic").waitFor();
    assert(!(await page.locator(".nt-sync #automatic").isChecked()));
    await page.locator(".nt-sync #done").click();
  };
  return { page, picture, method, pair, unlock, apply };
}

try {
  const reservation = createServer();
  reservation.listen(0, "127.0.0.1");
  await once(reservation, "listening");
  const address = "127.0.0.1:" + reservation.address().port;
  await new Promise(resolve => reservation.close(resolve));
  const endpoint = "http://" + address;
  const env = { ...process.env, NUTRITERM_SYNC_DATA: file("server"), NUTRITERM_SYNC_LISTEN: address };
  start(sync, ["serve"], env);
  const a = await startWeb("first", endpoint);
  const { page, method } = a;
  await page.locator("#standalone").waitFor();
  await a.picture("modes");
  await page.locator("#standalone").click();
  await page.locator(".nt-sync").waitFor({ state: "hidden" });
  const status = await method("syncStatus");
  assert.equal(status.server, null);
  assert.equal(status.web, true);
  assert.equal(status.allowedServer, endpoint);
  assert.equal(status.offerSetup, true);
  assert.equal(status.pairingId, null);
  assert.equal((await fetch(endpoint + "/healthz")).status, 204);
  const button = name => page.getByRole("button", { name, exact: true });
  await page.keyboard.press("g");
  await page.keyboard.press("5");
  await page.getByRole("heading", { name: "Keyboard shortcuts" }).waitFor();
  assert.match(await page.locator(".local-keys").innerText(), /G then 1/);
  await page.keyboard.press("g");
  await page.keyboard.press("1");
  await page.locator("[data-diary-heading]").waitFor();
  await page.keyboard.press("/");
  await page.getByLabel("Search foods").pressSequentially("g3");
  assert.equal(await page.getByLabel("Search foods").inputValue(), "g3");
  await page.setViewportSize({ width: 390, height: 660 });
  const picker = page.getByRole("dialog");
  // An unavailable catalog must never be presented as a missing barcode.
  await page.evaluate(() => {
    const bridge = window.__TAURI__.core;
    const invoke = bridge.invoke;
    bridge.invoke = (command, request) => {
      if (request.method !== "search" || request.args[0] !== "4006381333931") return invoke(command, request);
      bridge.invoke = invoke;
      return Promise.reject(new Error("Catalog unavailable"));
    };
  });
  await page.getByLabel("Search foods").fill("4006381333931");
  await picker.getByRole("alert").filter({ hasText: "Search unavailable" }).waitFor();
  assert.doesNotMatch(await picker.innerText(), /Look up packages online|This one’s new|0 results/i);
  await a.picture("barcode-error");
  await page.getByLabel("Search foods").fill("036000291452");
  await picker.getByText("Look up packages online?").waitFor();
  assert(await picker.evaluate(el => el.scrollWidth <= el.clientWidth && el.getBoundingClientRect().width <= innerWidth));
  await a.picture("barcode-ask");
  await button("Add from the label instead").click();
  assert.equal(await page.getByLabel("Barcode (optional)").inputValue(), "036000291452");
  await page.keyboard.press("Escape");
  await picker.waitFor({ state: "hidden" });
  await page.keyboard.press("g");
  await page.keyboard.press("5");
  await button("Get more barcodes").click();
  await page.getByText("NUTRITERM_WEB_BARCODE_DOWNLOADS=1").waitFor();
  assert.equal(await button("Download · 112 MB").count(), 0);
  assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await a.picture("barcode-disabled");
  await page.locator("#local-barcodes").getByRole("button", { name: "Close", exact: true }).click();
  assert.equal(await button("Food library").count(), 0, "catalogs belong to the web host");
  await page.keyboard.press("g");
  await page.keyboard.press("1");
  await page.locator("[data-diary-heading]").waitFor();
  await page.setViewportSize({ width: 1440, height: 1024 });
  await page.keyboard.press("/");
  await page.getByLabel("Search foods").fill("banana");
  await page.getByRole("dialog").getByText(/banana/i).first().click();
  await page.getByLabel("Quantity").fill("2");
  await button("Add to diary").click();
  await page.getByText(/banana/i).first().waitFor();
  const logs = async client => (await client.method("day", day)).tables.diary_entries;
  // The page shows it before the host has written it.
  for (const end = Date.now() + 10000; !(await logs(a)).length && Date.now() < end;) await page.waitForTimeout(100);
  assert.equal((await logs(a)).length, 1);
  assert.equal((await logs(a))[0].serving_qty, 2);
  await a.picture("diary");
  // window.open copies sessionStorage just as duplicating a tab does.
  const duplicatePage = page.waitForEvent("popup");
  await page.evaluate(() => { window.open(location.href, "_blank"); });
  const duplicate = await duplicatePage;
  await duplicate.waitForFunction(() =>
    !sessionStorage.getItem("nutriterm.web-session.v1") &&
    document.querySelector("#nt-open")?.disabled === false
  );
  assert.equal(await duplicate.locator("#nt-unlock").isVisible(), true);
  await duplicate.close();
  assert.equal((await logs(a)).length, 1);
  // The page is fetched each time. Files named after their contents are not,
  // and travel compressed. Nothing from the diary is ever kept.
  const files = () => page.evaluate(() => performance.getEntriesByType("resource")
    .filter(entry => /\/[0-9a-f]{16}\//.test(entry.name))
    .map(entry => [entry.name.split("/").at(-1), entry.transferSize, entry.encodedBodySize, entry.decodedBodySize]));
  const [, sent, small, whole] = (await files()).find(([name]) => name === "app.js");
  assert(sent > 0 && small < whole / 2, "app.js took " + small + " of " + whole + " bytes");
  const html = await page.goto(page.url());
  assert.equal(html.headers()["cache-control"], "no-store");
  assert.equal(html.headers()["content-encoding"], "gzip");
  await page.getByText(/banana/i).first().waitFor();
  const kept = await files();
  assert(kept.length >= 7, "files named after their contents: " + kept.length);
  assert.deepEqual(kept.filter(([, size]) => size), [], "loaded again");
  assert(replies.length > 5);
  assert.deepEqual(replies.filter(headers => headers["cache-control"] !== "no-store"), []);
  assert(replies.some(headers => headers["content-encoding"] === "gzip"), "the day is compressed");
  for (const title of ["Nutrients", "Trends", "Profile", "Settings"]) {
    await page.getByRole("link", { name: title, exact: true }).click();
    await page.getByRole("heading", { name: title, exact: true }).waitFor();
    if (title === "Profile") {
      assert.equal(await button("Save profile").count(), 0);
      await page.locator("#profile-age").fill("31");
      await page.getByLabel("Centimetres").fill("173");
    }
  }
  const savedProfile = (await method("day", day)).tables.user_profiles[0];
  assert.equal(savedProfile.age, 31);
  assert.equal(savedProfile.height_cm, 173);
  assert.equal(await page.evaluate(() => document.body.scrollWidth > innerWidth), false);
  assert.equal(await page.getByRole("link", { name: /this version’s source/ }).getAttribute("href"), "https://example.org/build/source.tar.gz");
  assert.equal(await page.getByRole("link", { name: "AGPLv3" }).getAttribute("href"), "/LICENSE");
  assert.match(await page.evaluate(async () => (await fetch("/LICENSE")).text()), /GNU AFFERO GENERAL PUBLIC LICENSE/);
  await a.picture("settings");
  const launchChecks = page.getByRole("switch", { name: "Check on launch" });
  await launchChecks.waitFor();
  assert.equal(await launchChecks.isChecked(), false);
  await launchChecks.click();
  await page.waitForSelector("[aria-describedby=update-privacy]:enabled:checked");
  assert.deepEqual(await method("updateStatus"), { enabled: true, due: true, installs: false });
  await launchChecks.click();
  await page.waitForSelector("[aria-describedby=update-privacy]:enabled:not(:checked)");
  assert.deepEqual(await method("updateStatus"), { enabled: false, due: false, installs: false });
  await button("Copy details").click();
  await button("Copied").waitFor();
  const details = await page.locator(".copied-details").innerText();
  assert.match(details, /^Nutriterm \S+ · web\nBuild: .+\nServer: .+\nBrowser: .+\nScreen: .+\nTheme: .+\nSync: not set up$/);
  assert(!details.includes(fixture) && !details.includes(new URL(page.url()).host));
  await a.picture("details");
  for (const percent of [75, 150, 100]) {
    await method("windowZoom", percent);
    for (const scope of ["header", "main"]) {
      const trigger = page.locator(scope).getByRole("button", { name: "Customize appearance" });
      await trigger.click();
      const dialog = page.getByRole("dialog", { name: "Appearance" });
      await dialog.evaluate(el => Promise.all(el.getAnimations().map(a => a.finished)));
      const box = await dialog.boundingBox();
      const anchor = await trigger.boundingBox();
      const detail = JSON.stringify({ percent, scope, box, anchor });
      assert(box.x >= 0 && box.y >= 0 && box.x + box.width <= 1441 && box.y + box.height <= 1025, detail);
      if (scope === "header" && percent <= 100) {
        assert(Math.abs(box.x - anchor.x - anchor.width - percent / 10) < 3, detail);
      }
      await dialog.getByRole("button", { name: "Close appearance" }).click();
    }
  }
  // A valid href can still be cancelled by the desktop navigation guard.
  // Intercept all new tabs here so tests never request the external URLs.
  const links = [
    ["AGPLv3", "/LICENSE"], ["Notices", "/RENDERER-LICENSES.txt"],
    [/this version’s source/, "https://example.org/build/source.tar.gz"],
    [/View release/, "https://github.com/Nutriterm/nutriterm/releases/latest"],
    [/Set up/, "https://github.com/Nutriterm/nutriterm/blob/main/docs/assistants.md"],
  ];
  const stub = route => route.fulfill({ contentType: "text/html", body: "<title>Link test</title>" });
  await page.context().route("**/*", stub);
  try {
    for (const [name, href] of links) {
      const opened = page.context().waitForEvent("page", { timeout: 5000 });
      await page.getByRole("link", { name }).click();
      const tab = await opened;
      await tab.waitForURL(new URL(href, page.url()).href);
      assert.equal(await tab.evaluate(() => window.opener), null);
      await tab.close();
    }
  } finally {
    await page.context().unroute("**/*", stub);
  }
  const key = (key, code) => page.evaluate(({key, code}) =>
    window.dispatchEvent(new KeyboardEvent("keydown", { key, code, shiftKey: true, cancelable: true })), { key, code });
  await page.keyboard.press("g");
  await key("2", "Digit2");
  await page.getByRole("heading", { name: "Nutrients", exact: true }).waitFor();
  await key("/", "Digit7");
  await page.getByLabel("Search foods").waitFor();
  await page.keyboard.press("Escape");
  await page.getByRole("link", { name: "Settings", exact: true }).click();
  await button("Lock diary").waitFor();
  console.log("Browser key, search, logging, reload and all five views passed.");
  for (const name of ["first", "second"]) {
    execFileSync(sync, ["pair", name, file(name + ".token")], { cwd: fixture, env, stdio: "ignore" });
  }
  await button("Sync settings").last().click();
  await a.pair(file("first.token"));
  await a.picture("review");
  const pairing = (await method("syncStatus")).pairingId;
  assert(pairing);
  // Caught in the page, as Firefox reports it as a page error otherwise.
  assert.match(await page.evaluate(id => window.__TAURI__.core.invoke("local", { method: "syncAuto", args: [id] })
    .then(() => "", error => error.message), pairing), /preview/i);
  const preview = await method("syncPreview", pairing);
  assert(preview.uploaded > 0 && !preview.applied);
  await a.apply();
  const b = await startWeb("second", endpoint);
  await b.page.locator("#hosted").click();
  assert.equal((await logs(b)).length, 0);
  await b.pair(file("second.token"));
  const secondPairing = (await b.method("syncStatus")).pairingId;
  const plan = await b.method("syncPreview", secondPairing);
  assert(plan.downloaded > 0);
  assert.equal((await logs(b)).length, 0);
  await b.apply();
  assert.equal((await logs(b)).length, 1);
  await b.page.setViewportSize({ width: 390, height: 660 });
  const tab = await b.page.getByRole("link", { name: "Settings", exact: true }).boundingBox();
  assert(tab.y > 560 && tab.y + tab.height <= 660, "the tabs are at the bottom of a phone");
  await b.page.getByRole("button", { name: "Diary options" }).click();
  await b.page.getByRole("button", { name: "Sync Settings", exact: true }).click();
  const settings = b.page.locator("dialog.nt-sync[open]");
  await settings.getByRole("heading").first().waitFor();
  assert(await settings.evaluate(el => el.scrollWidth <= el.clientWidth));
  await settings.locator("#close, #done").first().click();
  await settings.waitFor({ state: "detached" });
  await b.page.keyboard.press("/");
  await b.page.getByLabel("Search foods").fill("036000291452");
  await b.page.getByText("Look up packages online?").waitFor();
  await b.picture("barcode-question");
  await b.page.keyboard.press("Escape");
  await b.page.getByRole("dialog").waitFor({ state: "hidden" });
  await b.page.keyboard.press("g");
  await b.page.keyboard.press("5");
  await b.page.getByRole("button", { name: "Get more barcodes" }).click();
  await b.page.getByRole("button", { name: "Download · 112 MB" }).waitFor();
  assert.match(await b.page.locator("#local-barcodes").innerText(), /Your web host.*GitHub/s);
  await b.picture("barcode-download");
  await b.page.getByRole("button", { name: "Not now" }).click();
  assert.equal((await b.method("barcodeStatus")).state, "missing");
  await b.page.keyboard.press("g");
  await b.page.keyboard.press("1");
  await b.page.setViewportSize({ width: 1440, height: 1024 });
  await b.method("setDailyMealTime", day, "Breakfast", "07:45");
  assert((await b.method("syncNow", secondPairing)).applied);
  const auto = await method("syncAuto", pairing);
  assert(auto.applied && auto.downloaded > 0);
  assert.equal((await method("day", day)).tables.daily_meals[0].meal_time, "07:45");
  const repeat = await method("syncNow", pairing);
  assert.equal(repeat.downloaded + repeat.uploaded, 0);
  // A later version shares the diary as well. Both web hosts pass on what it
  // adds, also when one of them changes the same meal.
  const diary = async body => {
    const token = readFileSync(file("second.token"), "utf8").trim();
    const response = await fetch(endpoint + "/v1/diary", {
      method: body ? "PUT" : "GET", body: body && JSON.stringify(body),
      headers: { Authorization: "Bearer " + token, "Content-Type": "application/json", "Nutriterm-History": "ids" },
    });
    assert.equal(response.status, 200);
    return response.json();
  };
  const { history, ...later } = await diary();
  const meal = Object.keys(later.records).find(key => key.startsWith("entry/"));
  const photo = { file: "<b>", size: 9007199254740991 };
  const journal = { journal: { mood: 4.5, notes: ["", null] } };
  later.records[meal].entry.item.photo = photo;
  later.records["journal/" + day] = journal;
  await diary({ ...later, parent: history.at(-1), next: "5a1e".repeat(4) });
  assert((await method("syncAuto", pairing)).applied);
  const [entry] = await logs(a);
  await method("updateDiaryEntryServing", { id: entry.id, serving_qty: 222, serving_unit: "g", gram_weight: 222 });
  for (const [client, id] of [[a, pairing], [b, secondPairing]]) assert((await client.method("syncAuto", id)).applied);
  assert.equal((await logs(b))[0].gram_weight, 222);
  const { records } = await diary();
  assert.deepEqual([records[meal].entry.item.grams, records[meal].entry.item.photo, records["journal/" + day]], [222, photo, journal]);
  await method("setDailyMealTime", day, "Breakfast", "08:30");
  await b.method("setDailyMealTime", day, "Breakfast", "09:30");
  assert((await b.method("syncNow", secondPairing)).applied);
  await page.bringToFront();
  await button("Sync settings").last().click();
  await page.locator(".nt-sync #preview").click();
  // One conflict, named after what it holds, with both times side by side.
  const conflict = page.locator(".nt-sync #choices .row");
  await conflict.waitFor();
  assert.equal(await conflict.count(), 1);
  assert.match(await conflict.innerText(), /^Meals\s[^/]*Web diary[^/]*Breakfast 08:30[^/]*Server[^/]*Breakfast 09:30[^/]*$/);
  await a.picture("conflict");
  await conflict.getByRole("button", { name: /^Server/ }).click();
  await page.locator(".nt-sync #apply", { hasText: "Review choices" }).click();
  await page.locator(".nt-sync #apply", { hasText: "Apply changes" }).click();
  await page.locator(".nt-sync output", { hasText: "Sync complete" }).waitFor();
  assert.equal((await method("day", day)).tables.daily_meals[0].meal_time, "09:30");
  await page.locator(".nt-sync #automatic").check();
  const scheduled = page.waitForResponse(response =>
    response.url().endsWith("/api/request") && response.request().postDataJSON().method === "syncAuto");
  await page.locator(".nt-sync #done").click();
  await page.locator(".nt-sync").waitFor({ state: "detached" });
  // Going back online schedules a transfer without waiting a full minute.
  await page.evaluate(() => window.dispatchEvent(new Event("online")));
  assert((await (await scheduled).json()).value.applied);
  console.log("Resolved a conflicting edit and verified opt-in automatic transfer.");
  // A host copies its diary five seconds after it starts, and this one may
  // still have been empty then. Another on the same diary finds the food.
  const beside = start(web, ["--data-dir", file("first"), "--port", "0", "--assets", assets, "--key-file", file("first.key")]);
  for (let i = 0; i < 300 && !(await method("automaticBackups")).days.length; i++) {
    await new Promise(done => setTimeout(done, 100));
  }
  assert.equal((await method("automaticBackups")).days.length, 1);
  beside.kill("SIGTERM");
  await button("Sync settings").last().click();
  // There is nothing to restore here.
  const daily = page.locator(".nt-sync #daily");
  await page.locator(".nt-sync #daily-help", { hasText: /^Latest copy · / }).waitFor();
  assert(await daily.isChecked());
  assert(!(await page.locator(".nt-sync #restore-day").isVisible()));
  await a.picture("backups");
  await daily.click();
  await page.waitForFunction(() => document.querySelector(".nt-sync #daily").checked === false);
  assert.equal((await method("automaticBackups")).enabled, false);
  await daily.click();
  await page.waitForFunction(() => document.querySelector(".nt-sync #daily").checked === true);
  await page.locator(".nt-sync #disconnect").click();
  await page.locator(".nt-sync #leave-server").click();
  await page.locator(".nt-sync #choose").waitFor();
  await page.locator(".nt-sync #done").click();
  assert.equal((await method("syncStatus")).server, null);
  assert.equal((await logs(a)).length, 1);
  console.log("Confirmed preview before upload, two-way sync, saved meal time, repeat and disconnect.");
  await button("Lock diary").click();
  await page.getByRole("heading", { name: "Open your diary" }).waitFor();
  await a.unlock();
  assert.equal((await logs(a)).length, 1);
  assert.deepEqual(errors, []);
  console.log("Locked tab, reopened diary and verified persistence.");

  // A release ignores the address of the local Open Food Facts, so it stays offline here.
  if (process.env.TEST_BUILD) {
    const open = title => page.getByRole("link", { name: title, exact: true }).click();
    const scan = async code => {
      await page.keyboard.press("Escape");
      await picker.waitFor({ state: "hidden" });
      await page.keyboard.press("/");
      await page.getByLabel("Search foods").fill(code);
    };
    await open("Diary");
    await page.locator("[data-diary-heading]").waitFor();
    await page.setViewportSize({ width: 390, height: 660 });
    await scan("012345678905");
    await picker.getByText("Look up packages online?").waitFor();
    await page.waitForTimeout(1500);
    assert.equal(asked.length, 0, "a miss is not sent");
    await button("Just this once").click();
    const label = page.getByRole("button", { name: /Test cola.*39.44 kcal \/ 100 ml/ });
    await label.waitFor();
    assert.equal(asked.length, 1);
    assert.match(asked[0].url, new RegExp("/" + cola + "\\?"));
    const { host, accept, "accept-encoding": encoding, "user-agent": agent, ...more } = asked[0].headers;
    assert.match(agent, /^Nutriterm\/[\w.-]+ \(contact@nutriterm\.com\)$/);
    assert.deepEqual(more, {}, "nothing else is sent");
    assert(await picker.evaluate(el => el.scrollWidth <= el.clientWidth));
    await a.picture("barcode-online");
    await label.click();
    assert.equal(await page.getByLabel("Volume (ml)").inputValue(), "355");
    await a.picture("barcode-online-label");
    await button("Save & add to diary").click();
    await picker.waitFor({ state: "hidden" });
    const drink = (await logs(a)).find(entry => entry.serving_unit === "355 ml");
    assert.equal(drink.gram_weight, 355);
    await scan("012345678905");
    await picker.getByText("Test cola").first().waitFor();
    assert.equal(asked.length, 1, "the saved label is found offline");
    await scan("Vanilla OAT drink!");
    await button("Search online").waitFor();
    await page.waitForTimeout(1500);
    assert.equal(asked.length, 1, "typed words are not sent");
    await button("Search online").scrollIntoViewIfNeeded();
    await a.picture("words-look-up");
    await button("Search online").click();
    const found = picker.getByRole("region", { name: "Open Food Facts" });
    await found.getByText("Vanilla oat drink").waitFor();
    assert.equal(asked.length, 2);
    assert.equal(new URL(asked[1].url, "http://localhost").searchParams.get("q"), "vanilla oat drink");
    assert.deepEqual(Object.keys(asked[1].headers).sort(), ["accept", "accept-encoding", "host", "user-agent"]);
    assert.equal(await found.getByRole("button").count(), 1);
    await a.picture("words-online");
    await found.getByRole("button").click();
    await button("Add to diary").click();
    await picker.waitFor({ state: "hidden" });
    const oats = (await logs(a)).find(entry => entry.serving_unit === "250 ml");
    assert.equal(oats.gram_weight, 250);
    await scan("vanilla oat drink");
    await picker.getByText("Vanilla oat drink", { exact: true }).waitFor();
    assert.equal(asked.length, 2, "a logged food is found offline");
    await page.keyboard.press("Escape");
    await picker.waitFor({ state: "hidden" });
    await page.setViewportSize({ width: 1440, height: 1024 });
    assert.deepEqual(await method("barcodeOnlineStatus"), { always: false });
    await scan("036000291452");
    await button("Always look up online").click();
    await picker.getByText("This one’s new").waitFor();
    await page.waitForTimeout(1500);
    assert.equal(asked.length, 3, "one request for one barcode");
    assert.deepEqual(await method("barcodeOnlineStatus"), { always: true });
    await a.picture("barcode-new");
    await page.keyboard.press("Escape");
    await picker.waitFor({ state: "hidden" });
    await open("Settings");
    await page.waitForFunction(() => document.querySelector("[aria-describedby=barcode-privacy]:enabled:checked"));
    await a.picture("barcode-setting");
    await open("Diary");
    await page.locator("[data-diary-heading]").waitFor();
    foodFacts.closeAllConnections();
    await new Promise(resolve => foodFacts.close(resolve));
    await scan("4006381333931");
    await picker.getByText("No connection").waitFor();
    await button("Try again").waitFor();
    await a.picture("barcode-online-failed");
    await scan("vanilla");
    await button("Search online").click();
    await picker.getByText("Couldn’t reach Open Food Facts. Check your connection.").waitFor();
    assert.deepEqual(errors.filter(text => !/barcode/.test(text)), []);
    console.log("Looked up a barcode online only after a tap or with the setting on, and words only after a tap.");
  }
} finally {
  await browser.close();
  foodFacts.close();
  await Promise.all(processes.map(async child => {
    if (child.exitCode === null && child.signalCode === null) {
      const done = once(child, "exit");
      child.kill("SIGTERM");
      await done;
    }
  }));
  rmSync(fixture, { recursive: true });
}
