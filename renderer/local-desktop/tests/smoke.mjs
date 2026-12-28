// End-to-end exercise of the production asset bundle with the actual Rust
// dispatcher. Only Tauri's IPC transport is replaced. No HTTP server or
// credentials, and no access to an existing desktop database.
import { chromium, firefox, webkit } from "@playwright/test";
import { strict as assert } from "node:assert";
import { spawn } from "node:child_process";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

const binary = process.env.NUTRITERM_TEST_BRIDGE;
assert(binary, "Set NUTRITERM_TEST_BRIDGE to the local.rs example executable.");
const engine = { chromium, firefox, webkit }[process.env.BROWSER || (process.env.WEBKIT ? "webkit" : "chromium")];
const browser = await engine.launch({ executablePath: process.env.BROWSER_PATH || undefined });
const bridge = spawn(binary, [], { stdio: ["pipe", "pipe", "inherit"] });
const lines = createInterface({ input: bridge.stdout })[Symbol.asyncIterator]();
const operations = new Set();
async function invoke(method, ...args) {
  operations.add(method);
  bridge.stdin.write(JSON.stringify({ method, args }) + "\n");
  const { value } = await lines.next();
  assert(value, "Rust IPC stopped");
  const reply = JSON.parse(value);
  assert(reply.ok, method + " failed: " + reply.error);
  return reply.value;
}

const page = await browser.newPage({ viewport: { width: 1440, height: 1024 } });
page.setDefaultTimeout(30000);
const errors = [];
page.on("pageerror", error => errors.push(error.message));
page.on("console", message => { if (message.type() === "error") errors.push(message.text()); });
page.on("dialog", async dialog => { errors.push(dialog.message()); await dialog.dismiss(); });
await page.route("**/*", async route => {
  const url = new URL(route.request().url());
  const path = url.pathname;
  if (url.origin !== "https://local.test" ||
      !/^\/(index\.html|brand\.svg|app\.css|base\.css|sync\.js|app\.js|charts\.js|fonts\/[\w.-]+\.woff2|media\/Inter-(Regular|SemiBold)\.ttf)$/.test(path)) {
    errors.push("Unexpected network request: " + url.origin + path);
    return route.abort();
  }
  return route.fulfill({ path: fileURLToPath(new URL("../dist" + path, import.meta.url)) });
});
// A change shows before the page has read the day again. Whenever it shows a
// day it has read, it asks for the undo step.
let read = 0, shown = 0;
await page.exposeFunction("readLocal", async (method, ...args) => {
  if (method === "transferUndoStatus") shown = read;
  const value = await invoke(method, ...args);
  if (method === "day") read++;
  return value;
});
async function readAgain(before) {
  for (let i = 0; i < 1500 && shown <= before; i++) await new Promise(next => setTimeout(next, 20));
  assert(shown > before, "The page did not read the day again.");
}
await page.addInitScript(() => {
  window.__TAURI__ = { core: { invoke: (command, { method, args, pending }) => {
    if (command === "profile_pending") {
      window.profilePending = pending;
      return Promise.resolve();
    }
    if (command !== "local") throw Error("Unexpected IPC command " + command);
    if (method === "closeAfterProfile") {
      window.closedAfterSave = window.profilePending === false;
      return Promise.resolve();
    }
    if (method === "alert") {
      window.lastAlert = args[0];
      return Promise.resolve(true);
    }
    if (method === "confirm") {
      window.confirmed = (window.confirmed ?? 0) + 1;
      if (window.answer === "broken") return Promise.reject(Error("Dialog unavailable"));
      return Promise.resolve(window.answer);
    }
    if (method === "day" && window.failNext) {
      window.failNext = false;
      return Promise.reject(Error("Busy"));
    }
    if (method === "setSetting" && args[0] === "web_appearance") {
      if (window.failAppearance) {
        window.failAppearance = false;
        return Promise.reject(Error("Busy"));
      }
      if (window.pauseAppearance) {
        window.pauseAppearance = false;
        return new Promise(resolve => {
          window.resumeAppearance = () => resolve(window.readLocal(method, ...args));
        });
      }
    }
    if (method === "updateProfile") {
      (window.profileFields ??= []).push(args[0].editedFields);
      if (window.rejectProfile) return Promise.reject(Error("Profile write failed"));
      if (window.holdProfile) {
        window.holdProfile = false;
        return new Promise(resolve => {
          window.releaseProfile = () => resolve(window.readLocal(method, ...args));
        });
      }
    }
    if (method === "displayLayout") return Promise.resolve(window.testLayout ?? "panel");
    // This status belongs to the Tauri shell. The Rust example runs only
    // the diary dispatcher. Exercise the bundled panel in standalone mode.
    if (method === "syncStatus") return Promise.resolve({ server: null });
    if (method === "updateStatus") return Promise.resolve({ enabled: false, due: false });
    // Like syncStatus, these commands belong to the native shell. Exercise
    // real UI state changes without downloading anything on test workers.
    if (method.startsWith("barcode")) {
      const library = window.testLibrary ??= { state: "missing", calls: [] };
      library.calls.push([method, ...args]);
      if (method === "barcodeOnlineStatus") return Promise.resolve({ always: !!library.always });
      if (method === "barcodeOnlineAlways") return Promise.resolve(library.always = args[0]);
      if (method === "barcodeSearch") {
        return Promise.resolve({ preparing: false, limited: false, foods: library.names ?? [] });
      }
      if (method === "barcodeOnlineSearch") {
        return library.found ? Promise.resolve(library.found) : Promise.reject(Error("offline"));
      }
      if (method === "barcodeOnlineLookup") {
        return library.online === undefined ? Promise.reject(Error("offline")) : Promise.resolve(library.online);
      }
      if (method === "barcodeDownload") library.state = "downloading";
      if (method === "barcodeCancel") library.cancelling = true;
      if (method === "barcodeLookup") return Promise.resolve(args[0] === "00000001234558"
        ? { name: "Example oats", brand: "Sample", nutrients: {1008:340.12902,1003:12.5,1004:8,1005:50,1258:0,1093:1.005 * 1000} }
        : null);
      return Promise.resolve({state: library.state, cancelling: library.cancelling, bytes: 40000000});
    }
    if (method === "windowZoom") {
      window.testZoom = args[0];
      return Promise.resolve();
    }
    return window.readLocal(method, ...args);
  } } };
  window.addEventListener("open-sync", event => { window.syncEvent = event.detail ?? true; });
});

const button = name => page.getByRole("button", { name, exact: true });
const heading = (name, timeout) =>
  page.getByRole("heading", { level: 1, name, exact: true }).waitFor({ timeout });
const today = "2031-04-20";
try {
  // The debug bridge imports the bundled catalog before reading *any* IPC.
  // Measure that setup separately from the first interactive render.
  const setupStarted = Date.now();
  let deadline;
  try {
    await Promise.race([
      invoke("dataVersion"),
      new Promise((_, reject) => {
        deadline = setTimeout(() => reject(Error("Catalog initialization exceeded 120s")), 120000);
      }),
    ]);
    console.log("Debug bridge ready in", Date.now() - setupStarted, "ms");
  } finally {
    clearTimeout(deadline);
  }
  // Give visual comparisons stable dates and a reproducible suggested meal time.
  // Always put the synthetic diary within the 30-day repeat menu.
  await page.clock.setFixedTime(new Date("2031-04-22T15:05:00-04:00"));
  await page.goto("https://local.test/index.html?tab=diary&date=" + today);
  await heading("Diary");
  assert.equal(await page.locator("[data-nutriterm]").getAttribute("data-theme"), "sakura-glass");
  assert.doesNotMatch(await page.locator("[data-nutriterm]").evaluate(el =>
    getComputedStyle(el, "::before").backgroundImage), /url\(/);
  await page.evaluate(() => document.fonts.ready);
  assert(await page.evaluate(() => document.fonts.check('14px "Inter"')));
  await page.setViewportSize({ width: 1920, height: 1080 });
  const shortcut = page.locator('kbd[role="tooltip"]');
  await page.evaluate(() => {
    const observe = new MutationObserver(() => {
      if (document.querySelector('kbd[role="tooltip"]')) {
        window.tipDelay = performance.now() - window.lastMove;
        observe.disconnect();
      }
    });
    observe.observe(document.body, { childList: true, subtree: true });
    document.querySelector("nav a").addEventListener("pointermove", () => { window.lastMove = performance.now(); });
  });
  const link = page.locator("nav a").first();
  await link.hover({ position: { x: 30, y: 14 } });
  const hovered = await link.boundingBox();
  await shortcut.waitFor({ state: "visible" });
  assert(await page.evaluate(() => window.tipDelay >= 980), "Tooltip requires a one-second hover");
  assert.equal(await page.locator("nav kbd").count(), 0);
  assert.match(await shortcut.innerText(), /1$/);
  const tooltip = await shortcut.boundingBox();
  assert(Math.abs(tooltip.x - (hovered.x + 30 + 8)) < 2 && Math.abs(tooltip.y - (hovered.y + 14 + 16)) < 2,
    "The tooltip must appear next to the resting pointer");
  await page.mouse.move(600, 500);
  await shortcut.waitFor({ state: "hidden" });
  const columns = await page.locator("[data-nutrient-tile]").evaluate(panel => {
    const summary = panel.querySelector('[data-section="summary"]');
    const vitamins = panel.querySelector('[data-section="vitamins"]');
    return !!summary && !!vitamins && summary.getBoundingClientRect().right < vitamins.getBoundingClientRect().left;
  });
  assert(columns, "A full HD window must show two nutrient columns");
  // The diary's pencils wait for the pointer or the keyboard.
  const protein = page.locator('[data-nutrient-tile] [data-nutrient-row="1003"]');
  const pencil = protein.getByRole("button", { name: "Edit RDA/UL for Protein" });
  const pencilShows = async (shows, when) => assert.equal(
    await pencil.evaluate(el => getComputedStyle(el).opacity), shows ? "1" : "0", when);
  await pencilShows(false, "a resting row keeps its pencil out of sight");
  await protein.hover();
  await pencilShows(true, "pointing at a row shows its pencil");
  await page.mouse.move(0, 0);
  await pencilShows(false, "it goes with the pointer");
  await protein.getByRole("button").first().focus();
  await pencilShows(true, "so does the keyboard");
  await page.keyboard.press("Tab");
  assert(await pencil.evaluate(el => el === document.activeElement), "Tab goes on to the pencil");
  await page.keyboard.press("Enter");
  await page.getByRole("dialog").waitFor();
  await page.keyboard.press("Escape");
  await page.getByRole("dialog").waitFor({ state: "hidden" });
  await page.evaluate(() => document.activeElement.blur());
  for (const width of [1440, 1920, 2288]) {
    await page.setViewportSize({ width, height: 1080 });
    assert.deepEqual(await page.locator("[data-nutrient-tile] [data-nutrient-row]").evaluateAll(rows => rows
      .filter(row => [...row.querySelectorAll("[data-nutrient-amount], [data-nutrient-target], [data-nutrient-percent]")]
        .some(el => el.scrollWidth > el.clientWidth + 1 || el.getBoundingClientRect().height > 30))
      .map(row => row.dataset.nutrientRow)), [], "numbers cut or wrapped at " + width);
  }
  await page.setViewportSize({ width: 1320, height: 880 });
  const energy = page.locator("[data-nutrient-unit]").filter({ hasText: /^kcal$/ }).first();
  assert(await energy.evaluate(el => {
    const range = document.createRange();
    range.selectNodeContents(el);
    return range.getClientRects().length === 1 && el.scrollWidth <= el.clientWidth + 1;
  }), "The energy unit should fit on one line in a default-sized desktop window");
  await page.setViewportSize({ width: 1920, height: 1080 });
  assert(await page.evaluate(() => {
    const left = document.querySelector("[data-meal]");
    const right = document.querySelector("[data-nutrient-tile]");
    const y = el => el.getBoundingClientRect().y;
    const a = y(left), b = y(right);
    window.scrollTo(0, 160);
    const together = Math.abs((a - y(left)) - (b - y(right))) < 1 && scrollY > 0 &&
      right.scrollHeight <= right.clientHeight + 1;
    window.scrollTo(0, 0);
    return together;
  }), "Meals and nutrients must share one scroll area");
  const checkPickerWidth = async () => {
    const size = await page.getByRole("dialog").evaluate(el => {
      const bounds = el.getBoundingClientRect();
      return {left: bounds.left, right: bounds.right, viewport: innerWidth, scroll: el.scrollWidth, client: el.clientWidth};
    });
    assert(size.left >= 0 && size.right <= size.viewport && size.scroll <= size.client,
      "Food picker must fit a narrow window " + JSON.stringify(size));
  };
  const shot = async name => {
    if (process.env.CAPTURE) {
      await page.evaluate(() => document.fonts.ready);
      await page.screenshot({ path: join(dirname(process.env.CAPTURE), name + ".png"), animations: "disabled" });
    }
  };
  await page.setViewportSize({ width: 450, height: 800 });
  await page.keyboard.press("/");
  await page.getByLabel("Search foods").fill("036000291452");
  await page.getByText("Look up packages online?").waitFor();
  await checkPickerWidth();
  await shot("barcode-ask");
  const calls = () => page.evaluate(() => window.testLibrary.calls);
  assert.deepEqual((await calls()).sort(), [["barcodeOnlineStatus"], ["barcodeStatus"]]);
  await button("Just this once").click();
  await page.getByText("No connection").waitFor();
  assert.deepEqual((await calls()).at(-1), ["barcodeOnlineLookup", "00036000291452", "tap"]);
  assert(await page.evaluate(() => document.activeElement?.getAttribute("tabindex") === "-1"));
  await checkPickerWidth();
  await shot("barcode-offline");
  await page.evaluate(() => { window.testLibrary.online = null; });
  await button("Try again").click();
  await page.getByText("This one’s new").waitFor();
  await checkPickerWidth();
  await shot("barcode-new");
  await page.keyboard.press("Escape");
  await page.getByRole("dialog").waitFor({ state: "hidden" });
  await page.evaluate(() => { window.testLibrary.online =
    { name: "Coca-Cola", brand: "Coca-Cola", nutrients: {1008: 39.4366, 1003: 0, 1005: 10.9859}, per: "ml", serving: 355 }; });
  await page.keyboard.press("/");
  await page.getByLabel("Search foods").fill("036000291452");
  await button("Just this once").click();
  await page.getByRole("button", { name: /39.44 kcal \/ 100 ml/ }).waitFor();
  await checkPickerWidth();
  await shot("barcode-online");
  await page.getByRole("button", { name: /39.44 kcal \/ 100 ml/ }).click();
  await page.getByLabel("Volume (ml)").waitFor();
  assert.equal(await page.getByLabel("Volume (ml)").inputValue(), "355");
  await checkPickerWidth();
  await shot("barcode-online-label");
  await page.keyboard.press("Escape");
  await page.getByRole("dialog").waitFor({ state: "hidden" });
  await page.keyboard.press("/");
  await page.getByLabel("Search foods").fill("036000291452");
  await button("Add from the label instead").click();
  assert.equal(await page.getByLabel("Barcode (optional)").inputValue(), "036000291452");
  await page.keyboard.press("Escape");
  await page.getByRole("dialog").waitFor({ state: "hidden" });

  // More barcodes come from Settings.
  await page.keyboard.press("Control+5");
  await heading("Settings");
  const barcodes = page.locator("#local-barcodes");
  const fits = async () => assert(await page.evaluate(() =>
    document.documentElement.scrollWidth <= innerWidth), "Settings must fit a narrow window");
  await button("Get more barcodes").click();
  await button("Download · 112 MB").waitFor();
  assert.match(await barcodes.innerText(), /This computer.*GitHub/s);
  await barcodes.scrollIntoViewIfNeeded();
  await fits();
  await shot("barcode-download");
  await button("Not now").click();
  assert.equal((await calls()).filter(([kind]) => kind === "barcodeDownload").length, 0);
  await button("Get more barcodes").click();
  await button("Download · 112 MB").click();
  await button("Cancel download").waitFor();
  assert(await page.evaluate(() => document.activeElement?.getAttribute("tabindex") === "-1"));
  await shot("barcode-downloading");
  await button("Cancel download").click();
  await page.getByText("Cancelling…").waitFor();
  assert(await button("Cancel download").isDisabled());
  await page.evaluate(() => Object.assign(window.testLibrary, {state: "missing", cancelling: false}));
  await button("Get more barcodes").click();
  await button("Download · 112 MB").click();
  await button("Cancel download").waitFor();
  await page.evaluate(() => { window.testLibrary.state = "error"; });
  await page.getByText(/Couldn’t download or verify/).waitFor();
  await button("Download · 112 MB").click();
  await button("Cancel download").waitFor();
  await page.evaluate(() => { window.testLibrary.state = "ready"; });
  await page.getByText(/ready to use offline/).waitFor();
  assert.equal(await button("Get more barcodes").count(), 0);
  await shot("barcode-library");
  await page.keyboard.press("Control+1");
  await heading("Diary");
  await page.keyboard.press("/");
  await page.getByLabel("Search foods").fill("01234558");
  await page.getByText("Found in Open Food Facts").waitFor();
  await checkPickerWidth();
  await shot("barcode-result");
  await page.getByRole("button", {name:/Example oats/}).click();
  await page.getByRole("heading", {name:"Review food label"}).waitFor();
  await checkPickerWidth();
  assert.equal(await page.getByLabel("Barcode (optional)").inputValue(), "00000001234558");
  assert.equal(await page.locator("#cf-name").inputValue(), "Example oats");
  assert.equal(await page.locator("#cf-n-1258").inputValue(), "0");
  assert.equal(await page.locator("#cf-n-1093").inputValue(), "1005");
  assert.equal(await page.locator("#cf-n-1008").inputValue(), "340.13");
  assert.equal(await page.locator("#cf-n-2000").inputValue(), "");
  const asked = await calls();
  assert.deepEqual(asked.filter(([kind]) => kind === "barcodeLookup"),
    [["barcodeLookup","00012345000058"],["barcodeLookup","00000001234558"]]);
  assert(asked.every(([kind, ...args]) => /Lookup$/.test(kind) || !args.length));
  assert.equal(asked.filter(([kind]) => kind === "barcodeOnlineLookup").length, 3, "only the three taps go online");
  await page.keyboard.press("Escape");
  await page.getByRole("dialog").waitFor({ state: "hidden" });
  await page.keyboard.press("/");
  const product = (gtin, description, brand, kcal, portion) => ({ gtin, description, brand, per: "g", kcal,
    protein: 4, carbs: 21.4, fat: null, nutrients: {1008: kcal, 1003: 4, 1005: 21.4},
    default_portion: portion ?? { description: "100 g", gram_weight: 100 } });
  await page.evaluate(foods => { window.testLibrary.names = foods; }, [
    product("00067000104022", "Banana yogurt", "Sample Dairy", 98, { description: "serving", gram_weight: 125 }),
    ...Array.from({ length: 11 }, (_, i) => product("0000000000" + (1000 + i), "Banana bread with a long name " + i,
      "Another brand with a long name", 320)),
  ]);
  await page.getByLabel("Search foods").fill("banana");
  const packaged = page.getByRole("region", { name: "Packaged foods" });
  await packaged.getByText("Banana yogurt").waitFor();
  // The two lists are searched apart, and either can answer first.
  await page.locator('[data-food-choice]:not([aria-label="Packaged foods"] *)').filter({ hasText: /banana/i }).first().waitFor();
  const choices = await page.locator("[data-food-choice]").allInnerTexts();
  assert(/banana/i.test(choices[0]) && !/yogurt/i.test(choices[0]), "a built-in banana comes first");
  await packaged.getByText("Banana yogurt").scrollIntoViewIfNeeded();
  await checkPickerWidth();
  await shot("packaged-foods");
  await button("Show more packaged foods").click();
  await packaged.getByText("Banana bread with a long name 10").waitFor();
  await button("Search online").scrollIntoViewIfNeeded();
  await page.getByText("Sends only these words to Open Food Facts.").waitFor();
  await checkPickerWidth();
  await shot("search-online");
  const online = async () => (await calls()).filter(([kind]) => kind === "barcodeOnlineSearch");
  assert.deepEqual(await online(), [], "typing sends nothing");
  await button("Search online").click();
  await page.getByText("Couldn’t reach Open Food Facts. Check your connection.").waitFor();
  assert.deepEqual(await online(), [["barcodeOnlineSearch", "banana"]]);
  await page.evaluate(() => { window.testLibrary.found = "limited"; });
  await button("Try again").click();
  await page.getByText("Open Food Facts limits requests. Try again in a minute.").waitFor();
  await button("Try again").scrollIntoViewIfNeeded();
  await shot("search-online-limited");
  await page.evaluate(foods => { window.testLibrary.found = foods; },
    [product("04006381333931", "Banana crisps", "Sample", 520, { description: "serving", gram_weight: 30 })]);
  await button("Try again").click();
  const found = page.getByRole("region", { name: "Open Food Facts" });
  await found.getByText("Banana crisps").waitFor();
  await found.getByText("Banana crisps").scrollIntoViewIfNeeded();
  await checkPickerWidth();
  await shot("search-online-found");
  await found.getByText("Banana crisps").click();
  await page.getByText("Open Food Facts · ODbL").waitFor();
  await checkPickerWidth();
  await shot("search-online-portion");
  await button("Back").click();
  await page.evaluate(() => { window.testLibrary.names = []; });
  await page.getByLabel("Search foods").fill("banana");
  await checkPickerWidth();
  await page.getByRole("dialog").getByText(/banana/i).first().click();
  assert.equal(await button("Report").count(), 0);
  await page.getByLabel("Quantity").fill("2");
  await checkPickerWidth();
  await button("Add to diary").click();
  await page.getByRole("dialog").waitFor({ state: "hidden" });
  await page.setViewportSize({ width: 1440, height: 1024 });
  await page.getByText(/banana/i).first().waitFor();
  const { tables } = await invoke("day", today);
  assert.equal(tables.diary_entries.length, 1);
  assert.equal(tables.diary_entries[0].serving_qty, 2);
  console.log("Offline initialization and real bundled food search + log passed.");

  await page.keyboard.press("/");
  await page.getByLabel("Add to meal").selectOption("Dinner");
  const repeat = page.getByRole("button", { name: /^Repeat .*banana.*, 2 g in Dinner$/i });
  await repeat.waitFor();
  await shot("repeat");
  await page.locator("[data-food-results]").getByRole("button").first().click();
  assert.equal(await page.getByLabel("Quantity").inputValue(), "2");
  await button("Back").click();
  assert(await page.getByLabel("Search foods").evaluate(input => input === document.activeElement));
  const beforeRepeat = read;
  await repeat.click();
  await page.getByRole("dialog").waitFor({ state: "hidden" }); // Saved. The row shows before that.
  await page.locator("[data-entry]").nth(1).waitFor();
  await readAgain(beforeRepeat); // The search offers the last meal of the day it has read.
  const repeatEntry = (await invoke("day", today)).tables.diary_entries.find(row => row.meal === "Dinner");
  assert(repeatEntry);
  assert.equal(repeatEntry.food_id, tables.diary_entries[0].food_id);
  assert.equal(repeatEntry.gram_weight, 2);
  assert.equal(repeatEntry.serving_qty, 2);
  await page.keyboard.press("/");
  assert.equal(await page.getByLabel("Add to meal").inputValue(), "Dinner");
  await page.keyboard.press("Escape");
  await page.getByRole("dialog").waitFor({ state: "hidden" });
  await button("Undo").click();
  await page.locator("[data-entry]").nth(1).waitFor({ state: "hidden" });
  await page.keyboard.press("/");
  await button("Quick entry").click();
  await page.getByLabel("Calories (kcal)").fill("150");
  await page.getByLabel("Portion weight (g)").fill("0");
  await button("Add to diary").click();
  await page.getByRole("alert").filter({ hasText: "above zero" }).waitFor();
  await page.getByLabel("Portion weight (g)").fill("60");
  assert.equal(await page.getByRole("alert").filter({ hasText: "above zero" }).count(), 0);
  await page.getByText("Add macros (optional)").click();
  await page.getByLabel("Protein (g)", { exact: true }).fill("4.5");
  await page.getByLabel("Fat (g)", { exact: true }).fill("0");
  await shot("quick");
  await page.getByLabel("Fat (g)", { exact: true }).press("Enter");
  await page.locator("[data-entry]").nth(1).waitFor();
  const savedQuick = await invoke("day", today);
  const quickEntry = savedQuick.tables.diary_entries.find(entry => entry.food_id < 0);
  assert(quickEntry);
  assert.equal(quickEntry.gram_weight, 60);
  const totals = savedQuick.catalog[quickEntry.food_id].nutrients;
  assert.equal(totals["1008"], 250);
  assert.equal(totals["1003"], 7.5);
  assert.equal(totals["1004"], 0);
  assert.equal(totals["1005"], undefined);
  await button("Undo").click();
  await page.locator("[data-entry]").nth(1).waitFor({ state: "hidden" });
  await page.locator('[data-diary-row="meal:Lunch"]').focus();
  await page.keyboard.press("/");
  assert.equal(await page.getByLabel("Add to meal").inputValue(), "Lunch");
  await button("Quick entry").click();
  await button("Back to search").click();
  assert(await page.getByLabel("Search foods").evaluate(input => input === document.activeElement));
  await button("Quick entry").click();
  const calories = page.getByLabel("Calories (kcal)");
  await calories.fill("275");
  await calories.press("Enter");
  await page.locator("[data-entry]").nth(1).waitFor();
  const caloriesOnly = (await invoke("day", today)).tables.diary_entries.find(e => e.serving_unit === "kcal");
  assert.equal(caloriesOnly.meal, "Lunch");
  assert.equal(caloriesOnly.serving_qty, 275);
  await page.keyboard.press("/");
  await button("Repeat Quick calories, 275 kcal in Lunch").waitFor();
  await page.keyboard.press("Escape");
  await button("Undo").click();
  await page.locator("[data-entry]").nth(1).waitFor({ state: "hidden" });
  console.log("Repeat into another meal, calorie-only and weighed quick entries and Undo passed.");

  // A second client writes the terminal's raw weight representation.
  await invoke("external:updateDiaryEntryServing", {
    id: tables.diary_entries[0].id, serving_qty: 1.5, serving_unit: "150g", gram_weight: 150,
  });
  await page.reload();
  await page.getByRole("button", { name: /^Amount of .*banana.*: 150 g$/i }).click();
  const amountBox = page.getByRole("textbox", { name: /^Amount of .*banana/i });
  assert.equal(await amountBox.inputValue(), "150");
  await amountBox.fill("200");
  const beforeAmount = read;
  await amountBox.press("Enter");
  await page.getByRole("button", { name: /^Amount of .*banana.*: 200 g$/i }).waitFor();
  const edited = (await invoke("day", today)).tables.diary_entries[0];
  assert.equal(edited.gram_weight, 200);
  assert.equal(edited.serving_unit, "g");
  assert.equal(edited.serving_qty, 200);
  console.log("Terminal weight edit persisted the typed grams.");

  await readAgain(beforeAmount); // What is copied before that can't be pasted.
  // Selecting a meal after copying must take precedence over the source
  // meal, even when the click lands on the name or an empty card.
  const meals = page.locator("section[data-meal]");
  const source = meals.filter({ has: page.locator("[data-entry]") });
  const target = meals.filter({ hasNot: page.locator("[data-entry]") }).first();
  const sourceName = await source.getAttribute("aria-label");
  const targetName = await target.getAttribute("aria-label");
  const targetCard = page.getByRole("region", { name: targetName, exact: true });
  await source.locator("[data-entry]").focus();
  await page.keyboard.press("Control+c");
  const pasteInto = page.getByLabel("Paste into", { exact: true });
  await pasteInto.waitFor();
  await targetCard.locator("h2").click();
  assert.equal(await pasteInto.inputValue(), targetName, "Clicking a meal must change the paste destination");
  await page.keyboard.press("Control+v");
  await targetCard.locator("[data-entry]").waitFor();
  assert.equal(await page.getByRole("region", {name: sourceName, exact: true}).locator("[data-entry]").count(), 1);
  await button("Undo").click();
  await targetCard.locator("[data-entry]").waitFor({ state: "hidden" });
  await source.locator("[data-entry]").focus();
  await page.keyboard.press("Control+x");
  await pasteInto.waitFor();
  await page.keyboard.press("ArrowDown");
  assert.equal(await pasteInto.inputValue(), targetName, "Arrow navigation must select the next meal");
  await page.keyboard.press("Control+v");
  await targetCard.locator("[data-entry]").waitFor();
  assert.equal(await page.getByRole("region", {name: sourceName, exact: true}).locator("[data-entry]").count(), 0);
  await button("Undo").click();
  await targetCard.locator("[data-entry]").waitFor({ state: "hidden" });
  console.log("Copy to clicked meal, keyboard cut to next meal and Undo passed.");

  const clock = page.getByLabel("Meal time", { exact: true });
  const before = await page.evaluate(() => new Date().toTimeString().slice(0, 5));
  await button("Set time for Breakfast").click();
  const proposed = await clock.inputValue();
  const after = await page.evaluate(() => new Date().toTimeString().slice(0, 5));
  assert(proposed === before || proposed === after);
  await page.keyboard.press("Enter");
  await button("Change time for Breakfast, " + proposed).click();
  assert.equal(await clock.inputValue(), proposed);
  await page.getByLabel("Meal time", { exact: true }).fill("07:30");
  await button("Save time").click();
  await button("Change time for Breakfast, 07:30").waitFor();
  const mealOrder = () => page.locator("section[data-meal]").evaluateAll(
    meals => meals.map(meal => meal.getAttribute("aria-label")));
  const order = await mealOrder();
  assert.equal(order[0], "Breakfast");
  await button("Move meal Breakfast").press("Alt+ArrowDown");
  await page.locator('section[data-meal]:nth-child(2)[aria-label="Breakfast"]').waitFor();
  assert.equal((await invoke("day", today)).tables.daily_meals[1].meal_time, "07:30");
  await page.reload();
  await button("Move meal Breakfast").waitFor();
  assert.equal((await mealOrder())[1], "Breakfast");
  // Cross the pointer sensor's activation threshold before reaching Lunch.
  const handle = await button("Move meal Breakfast").boundingBox();
  const drop = await button("Move meal " + order[1]).boundingBox();
  await page.mouse.move(handle.x + 8, handle.y + 12);
  await page.mouse.down();
  await page.mouse.move(drop.x + 8, drop.y + 12, { steps: 16 });
  await page.mouse.up();
  await page.locator('[aria-busy="false"] > section[data-meal]:first-child[aria-label="Breakfast"]').waitFor();
  // Confirm that the drop persisted and leave the drag sensor's click suppression behind.
  await page.reload();
  await button("Move meal Breakfast").waitFor();
  assert.deepEqual(await mealOrder(), order);
  await button("Change time for Breakfast, 07:30").click();
  await page.getByLabel("Meal time", { exact: true }).fill("08:45");
  await button("Save time").click();
  await button("Change time for Breakfast, 08:45").click();
  await button("Clear time").click();
  await button("Set time for Breakfast").waitFor();
  assert.equal((await invoke("day", today)).tables.daily_meals[0].meal_time, null);

  await button("Previous day").click();
  await page.waitForFunction(() => new URLSearchParams(location.search).get("date") === "2031-04-19");
  await button("Day actions").click();
  await button("Clear day").click();
  const confirmation = page.getByRole("dialog");
  await confirmation.getByText(/2031-04-19/).waitFor();
  await button("Cancel").click();
  await page.keyboard.press("Control+2");
  await heading("Nutrients");
  assert.equal(new URL(page.url()).searchParams.get("date"), "2031-04-19");
  await button("Next day").click();
  await page.getByText("1 entry · 1 food matched").waitFor();
  await page.keyboard.press("Control+3");
  await heading("Trends");
  await button("90 days").click();
  await page.getByRole("status").waitFor({ state: "hidden" });
  assert.equal(await page.getByRole("alert").count(), 0);
  const chart = page.getByRole("slider", { name: "Energy day" });
  const expectDays = async days => {
    await page.waitForFunction(n => [...document.querySelectorAll('[role="slider"]')].every(
      el => el.getAttribute("aria-valuemax") === String(n)), days);
    assert.equal(await chart.getAttribute("aria-valuemax"), String(days));
  };
  await expectDays(90);
  await button("Chart style").click();
  const style = page.getByRole("dialog");
  await style.getByRole("button", { name: "Bars" }).click();
  await button("Include zero").click();
  await button("Soft").click();
  await button("Done").click();
  await page.reload();
  await heading("Trends");
  await chart.locator('[data-guide="Soft"]').waitFor({ state: "attached" });
  await button("Chart style").click();
  assert.equal(await button("Bars").getAttribute("aria-pressed"), "true");
  assert.equal(await button("Include zero").getAttribute("aria-pressed"), "true");
  await button("Reset style").click();
  await button("Done").click();
  await button("90 days").click();
  await expectDays(90);
  await button("Custom date range").click();
  const latest = await page.getByLabel("End date").inputValue();
  const earlier = n => new Date(Date.parse(latest) - n * 86400000).toISOString().slice(0, 10);
  await page.getByLabel("Start date").fill(earlier(420));
  await page.getByLabel("End date").fill(earlier(390));
  await button("Apply range").click();
  await expectDays(31);
  await page.reload();
  await heading("Trends");
  await expectDays(31);
  assert.equal(new URL(page.url()).searchParams.get("to"), earlier(390));
  const select = async (cancel = false) => {
    const rect = await chart.boundingBox();
    const y = rect.y + rect.height / 2;
    await page.mouse.move(rect.x + rect.width * .8, y);
    await page.mouse.down();
    await page.mouse.move(rect.x + rect.width * .2, y, { steps: 5 });
    if (cancel) await page.keyboard.press("Escape");
    await page.mouse.up();
  };
  await select(true);
  await expectDays(31);
  await select();
  await expectDays(19);
  await button("Focus on Energy").click();
  await select();
  await expectDays(11);
  await button("Undo date selection").click();
  await expectDays(19);
  await button("Custom date range").click();
  await page.getByLabel("Start date").fill(latest);
  await page.getByLabel("End date").fill(latest);
  await button("Apply range").click();
  await expectDays(1);
  await button("All charts").click();
  await button("30 days").click();
  await expectDays(30);
  assert.equal(new URL(page.url()).searchParams.has("from"), false);
  console.log("Custom dates, reload, reverse drag, Escape, Focus, Undo and single days passed.");
  await page.keyboard.press("Control+4");
  await heading("Profile");
  assert.equal(await button("Save profile").count(), 0);
  assert.equal(await page.getByText("Estimates update when you save.").count(), 0);
  await button("Guided setup").click();
  await button("Continue").click();
  await page.getByRole("dialog").locator("p").filter({ hasText: "Enter your age" }).waitFor();
  assert.match(await page.getByRole("alert").textContent(), /Enter your age/);
  await button("Skip").click();
  await page.locator("#profile-age").fill("31");
  await page.locator("#profile-age").blur();
  await page.getByRole("alert").filter({ hasText: "height" }).waitFor();
  assert.equal(await page.evaluate(() => window.profileFields?.length ?? 0), 0);
  await page.getByLabel("Centimetres").fill("173");
  await button("Guided setup").click();
  const profileSettled = () => page.locator("main [data-unsaved]").waitFor({ state: "hidden" });
  await profileSettled();
  assert.deepEqual(await page.evaluate(() => window.profileFields), [["age", "height_cm"]]);
  assert.equal((await invoke("day", today)).tables.user_profiles[0].age, 31);
  assert.equal(await page.locator("#profile-age").inputValue(), "31");
  await shot("guided");
  await button("Continue").click();
  await button("Back").click();
  assert.equal(await page.getByLabel("Centimetres").inputValue(), "173");
  await button("Continue").click();
  await button("Continue").click();
  await button("Macros").click();
  await page.getByLabel("Protein %").fill("31");
  await button("Continue").click();
  await page.getByRole("alert").filter({ hasText: "100%" }).waitFor();
  assert.notEqual((await invoke("day", today)).tables.user_profiles[0].protein_pct, 31);
  await page.getByLabel("Protein %").fill("30");
  await button("Targets").click();
  await page.getByText(/edit individual targets on the Nutrients tab/).waitFor();
  await button("Recommended").click();
  await page.getByText(/Other custom targets still apply/).waitFor();
  await button("Continue").click();
  await page.getByLabel("Weekly change (kg)").fill("0.15");
  await button("Review").click();
  await page.getByText("Review Profile", { exact: true }).waitFor();
  await profileSettled();
  assert.equal((await invoke("day", today)).tables.user_profiles[0].weight_goal_kg_per_week, 0.15);
  await shot("review");
  await button("Save profile").click();
  await page.getByRole("dialog").waitFor({ state: "detached" });
  await button("0").click();
  await page.getByText("Maintain", { exact: true }).waitFor();
  await profileSettled();
  assert.equal((await invoke("day", today)).tables.user_profiles[0].weight_goal_kg_per_week, 0);
  console.log("Historical dates, nutrient switching, trends and guided profile autosave passed.");

  await page.keyboard.press("Control+,");
  await heading("Settings");
  const railAppearance = page.locator("header").getByRole("button", { name: "Customize appearance" });
  await railAppearance.focus();
  await page.keyboard.press("Enter");
  const appearanceDialog = page.getByRole("dialog", { name: "Appearance" });
  await appearanceDialog.waitFor();
  await appearanceDialog.evaluate(el => Promise.all(el.getAnimations().map(a => a.finished)));
  const anchored = await appearanceDialog.boundingBox();
  const anchor = await railAppearance.boundingBox();
  assert(Math.abs(anchored.x - anchor.x - anchor.width - 10) < 2 && anchored.x < 320);
  assert(Math.abs(anchored.y + anchored.height - anchor.y - anchor.height) < 2);
  assert.equal(await page.getByText("Midnight", { exact: true }).count(), 0);
  const appearanceReady = () => page.getByText("Saving theme…", { exact: true }).waitFor({ state: "detached" });
  const savedAppearance = async () => {
    await appearanceReady();
    return JSON.parse(await invoke("getSetting", "web_appearance"));
  };
  const chooseTheme = name => appearanceDialog.getByText(name, { exact: true }).click();
  assert.deepEqual(await appearanceDialog.locator('input[name="theme"]').evaluateAll(inputs =>
      inputs.map(input => input.closest("label").lastElementChild.textContent)),
    ["Sakura Glass", "Sakura CRT", "Classic Dark", "Classic Light", "Field Notes", "Citrus", "Ember", "Iris"]);
  assert.equal(await page.locator("[data-nutriterm]").getAttribute("data-texture"), "off");
  await shot("appearance");
  await chooseTheme("Ember");
  await page.locator('[data-theme="ember"]').waitFor();
  assert.equal((await savedAppearance()).theme, "ember");
  await shot("ember");
  await page.setViewportSize({ width: 390, height: 680 });
  await checkPickerWidth();
  await shot("appearance-small");
  await page.setViewportSize({ width: 1440, height: 1024 });
  await page.keyboard.press("Escape");
  await appearanceDialog.waitFor({ state: "hidden" });
  assert(await railAppearance.evaluate(el => document.activeElement === el));
  assert.equal((await savedAppearance()).theme, "ember");
  await railAppearance.click();
  await page.evaluate(() => { window.pauseAppearance = true; });
  await chooseTheme("Classic Light");
  await page.waitForFunction(() => !!window.resumeAppearance);
  await chooseTheme("Field Notes");
  await appearanceDialog.getByRole("button", { name: "Grid", exact: true }).click();
  await button("Cancel").click();
  await page.evaluate(() => window.resumeAppearance());
  const reverted = await savedAppearance();
  assert.equal(reverted.theme, "ember");
  assert.equal(reverted.texture, "off");
  await railAppearance.click();
  await button("Reset").click();
  await page.mouse.click(3, 3);
  await appearanceDialog.waitFor({ state: "hidden" });
  assert.equal((await savedAppearance()).theme, "sakura-glass");
  await shot("preferences");
  const zoom = async percent => {
    await page.waitForFunction(p => window.testZoom === p, percent);
    assert.equal(await button("Reset zoom").textContent(), percent + "%");
  };
  await button("Zoom out").click();
  await zoom(95);
  await page.keyboard.press("Control+-");
  await zoom(90);
  await page.reload();
  await heading("Settings");
  await zoom(90);
  const switchDisplays = name => page.evaluate(n => {
    window.testLayout = n;
    dispatchEvent(new Event("resize"));
  }, name);
  await switchDisplays("dock");
  await page.waitForFunction(() => localStorage.getItem("nutriterm.window-zoom.dock") === "90");
  await page.keyboard.press("Control+=");
  await zoom(95);
  await switchDisplays("panel");
  await zoom(90);
  await page.evaluate(() => dispatchEvent(new WheelEvent("wheel", { ctrlKey: true, deltaY: -100, cancelable: true })));
  await zoom(95);
  await page.keyboard.press("Control+0");
  await zoom(100);
  await page.locator("main").getByRole("button", { name: "Customize appearance" }).click();
  await page.evaluate(() => { window.failAppearance = true; });
  await chooseTheme("Iris");
  await appearanceDialog.getByRole("button", { name: "Retry" }).click();
  await button("Close appearance").click();
  assert.equal((await savedAppearance()).theme, "iris");
  await page.reload();
  await heading("Settings");
  await page.locator('[data-theme="iris"]').waitFor();
  await page.locator("main").getByRole("button", { name: "Customize appearance" }).click();
  await button("Reset").click();
  await button("Done").click();
  assert.equal((await savedAppearance()).theme, "sakura-glass");
  await page.locator('[data-theme="sakura-glass"]').waitFor();
  await page.locator("main").getByRole("button", { name: "Food library" }).click();
  assert.equal(await page.evaluate(() => window.syncEvent), "catalogs");
  const library = page.getByRole("dialog", { name: "Food Library" });
  if (await library.count()) {
    await library.locator("#catalogs").waitFor();
    await library.getByRole("button", { name: "Done", exact: true }).click();
    await library.waitFor({ state: "detached" });
  }
  await page.locator("header").getByRole("button", { name: "Sync & backups" }).click();
  assert.equal(await page.evaluate(() => window.syncEvent), true);
  const syncPanel = page.locator("dialog[open]");
  if (await syncPanel.count()) {
    await syncPanel.getByText("Standalone", { exact: true }).waitFor();
    await syncPanel.getByRole("button", { name: "Done", exact: true }).click();
    await syncPanel.waitFor({ state: "detached" });
  }
  await page.keyboard.press("Control+1");
  await heading("Diary");
  await page.getByText(/banana/i).first().waitFor();
  await page.keyboard.press("/");
  await button("Create custom food").click();
  await page.locator("#cf-name").fill("Test cereal");
  await page.locator("#cf-srv-name").fill("scoop");
  await page.getByLabel("Barcode (optional)").fill("036000291452");
  await page.locator("#cf-srv-weight").fill("40");
  await page.locator("#cf-srv-qty").fill("1.5");
  await page.locator("#cf-n-1008").fill("400");
  await page.locator("#cf-n-1003").fill("0");
  await button("Save & add to diary").click();
  await page.getByRole("dialog").waitFor({ state: "hidden" });
  await page.getByText(/Test cereal/).first().waitFor();
  const updated = await invoke("day", today);
  const custom = updated.tables.diary_entries.find(entry => entry.food_id < 0);
  assert.equal(custom.gram_weight, 60);
  assert.equal(updated.catalog[custom.food_id].nutrients["1003"], 0);
  assert.equal(updated.catalog[custom.food_id].nutrients["1005"], undefined);
  // A keyboard scanner terminates the code with Enter. Show the portion
  // dialog once, even if the search has not completed. Don't log it yet.
  await page.keyboard.press("/");
  const codeField = page.getByLabel("Search foods");
  await codeField.fill("036000291452");
  await codeField.dispatchEvent("keydown", {key:"Enter", repeat:true});
  await page.locator("[data-food-choice]").first().waitFor();
  await codeField.press("Enter");
  await page.keyboard.press("Enter");
  await button("Add to diary").waitFor();
  await page.getByRole("dialog").getByText("Test cereal", {exact:true}).first().waitFor();
  assert.equal(await page.locator("#qty").inputValue(), "1.5");
  await page.getByRole("dialog").getByRole("button", {name:/scoop/}).waitFor();
  await button("Back").click();
  await codeField.fill("Test cereal");
  await codeField.press("ArrowDown");
  await page.waitForFunction(() => document.activeElement?.hasAttribute("data-food-choice"));
  await page.keyboard.press("ArrowUp");
  await codeField.press("Enter");
  assert.equal(await page.locator("#qty").inputValue(), "1.5");
  await page.locator("#qty").dispatchEvent("keydown", {key:"Enter", repeat:true});
  await page.keyboard.press("Escape");
  await page.getByRole("dialog").waitFor({ state: "hidden" });
  assert.equal((await invoke("day", today)).tables.diary_entries.length, updated.tables.diary_entries.length);
  assert.equal(await invoke("fixture:importExercise"), 1);
  await page.evaluate(() => window.dispatchEvent(new Event("diary-refresh")));
  await page.getByText("Synthetic ride").waitFor();
  await button("Edit activity Synthetic ride").click();
  assert.equal(await page.getByLabel("Duration (minutes)").inputValue(), "0");
  await page.getByLabel("Activity name").fill("Evening ride");
  await page.getByLabel("Energy (kcal)", { exact: true }).fill("88");
  await page.getByLabel("Count toward calorie budget").uncheck();
  await button("Save activity").click();
  await button("Edit activity Evening ride").waitFor();
  const activity = (await invoke("day", today)).tables.activity_entries[0];
  assert.equal(activity.included, false);
  assert.equal(activity.kcal, 88);
  assert.equal(activity.duration_minutes, 0);
  await button("Edit activity Evening ride").click();
  const duration = page.getByLabel("Duration (minutes)");
  await duration.fill("1441");
  assert.equal(await duration.evaluate(el => el.validity.valid), false);
  await duration.fill("40");
  await button("Save activity").click();
  await duration.waitFor({ state: "hidden" });
  await page.getByText("(40 min)", { exact: true }).waitFor();
  const editedActivity = (await invoke("day", today)).tables.activity_entries[0];
  assert.equal(editedActivity.kcal, 88);
  assert.equal(editedActivity.duration_minutes, 40);
  await page.keyboard.press("Control+z");
  await page.getByText("(0 min)", { exact: true }).waitFor();
  await page.locator('button[title^="Undo · edit activity"]').waitFor();
  await page.keyboard.press("Control+z");
  await button("Edit activity Synthetic ride").waitFor();

  const popup = page.getByRole("dialog");
  await button("Library").click();
  await popup.getByRole("button", { name: /New recipe/ }).click();
  await page.getByLabel("Recipe name").fill("Test smoothie");
  const calculate = page.getByLabel("Calculate from ingredients");
  assert(await calculate.isChecked());
  await page.getByLabel("Ingredients", { exact: true }).fill("banana");
  await popup.getByRole("button", { name: /banana/i }).first().click();
  await page.getByLabel("Servings", { exact: true }).fill("2");
  await calculate.uncheck();
  assert.equal(await page.getByLabel("Grams per serving").isDisabled(), false);
  await page.getByLabel("Grams per serving").fill("123");
  await popup.getByText(/123 g per serving/).waitFor();
  await calculate.check();
  await page.getByLabel("Servings", { exact: true }).fill("1");
  assert(await page.getByLabel("Grams per serving").isDisabled());
  await button("Save recipe").click();
  await button("Add to diary").click();
  await popup.waitFor({ state: "hidden" });
  await page.getByText("Test smoothie", { exact: true }).first().waitFor();
  await button("Library").click();
  await button("Templates").click();
  await popup.getByRole("button", { name: /Save meal or day/ }).click();
  await page.getByLabel("Template name").fill("Test day");
  await button("Save template").click();
  await popup.getByText("Template saved.").waitFor();
  await popup.getByRole("button", { name: /Test day/ }).click();
  await button("Replace day").waitFor();
  assert.equal(await popup.getByLabel("Destination meal").count(), 0);
  await page.keyboard.press("Escape");

  await button("Library").click();
  await button("Templates").click();
  await popup.getByRole("button", { name: /Save meal or day/ }).click();
  await popup.locator('select[name="meal"]').selectOption({ index: 1 });
  await page.getByLabel("Template name").fill("Test single meal");
  await button("Save template").click();
  await popup.getByRole("button", { name: /Test single meal/ }).click();
  await popup.getByLabel("Destination meal").waitFor();
  assert.equal(await button("Replace day").count(), 0);
  await page.keyboard.press("Escape");

  await button("Transfer").click();
  await button("Open source calendar").click();
  await button("Choose " + today).click();
  await button("Open destination calendar").click();
  await button("Choose 2031-04-17").click();
  assert.equal(await popup.getByLabel("To", { exact: true }).inputValue(), "2031-04-17");
  await popup.getByLabel("All meals").check();
  await popup.getByLabel("Activities", { exact: true }).check();
  await button("Copy").click();
  await popup.getByLabel("To", { exact: true }).fill("2031-05-17");
  await button("Paste").click();
  await popup.waitFor({ state: "hidden" });
  const copied = (await invoke("day", "2031-05-17")).tables;
  assert.equal(copied.diary_entries.length, 3);
  assert.equal(copied.activity_entries.length, 1);
  await button("Undo").click();
  await page.locator('button[title^="Redo"][title*="transfer"]').waitFor();
  assert.equal((await invoke("day", "2031-05-17")).tables.diary_entries.length, 0);
  await page.keyboard.press("Control+Shift+z");
  await page.locator('button[title^="Undo"][title*="transfer"]').waitFor();
  assert.equal((await invoke("day", "2031-05-17")).tables.diary_entries.length, 3);
  const rows = page.locator('[data-diary-row^="entry:"]');
  await rows.nth(0).locator("button[data-entry]").click({ modifiers: ["ControlOrMeta"], position: { x: 24, y: 12 } });
  await rows.nth(1).click({ modifiers: ["Shift"] });
  const bar = page.getByRole("group", { name: "Diary selection" });
  await bar.getByText("2 foods", { exact: true }).waitFor();
  await page.keyboard.press("Control+c");
  await bar.getByText(/Copied/).waitFor();
  await page.keyboard.press("ArrowRight");
  await page.waitForFunction(() => location.search.includes("2031-04-21") && !document.querySelector("[inert]"));
  await page.keyboard.press("Control+v");
  await rows.nth(1).waitFor();
  assert.equal(await rows.count(), 2);
  await page.keyboard.press("Escape");
  await button("Select").click();
  await rows.first().getByRole("checkbox").click();
  await page.keyboard.press("Control+x");
  await bar.getByText(/Cut/).waitFor();
  await bar.getByLabel("Paste into").selectOption("Dinner");
  await bar.getByRole("button", { name: "Paste" }).click();
  const dinner = page.locator('section[aria-label="Dinner"] [data-entry]');
  await dinner.first().waitFor();
  assert.equal(await rows.count(), 2);
  await button("Undo").click();
  await dinner.first().waitFor({ state: "hidden" });
  // The refreshed day arrives before its history status. Use the shortcut
  // as soon as the native dispatcher confirms this action can be redone.
  await page.locator('button[title^="Redo"]:enabled').waitFor();
  await page.keyboard.press("Control+y");
  await dinner.first().waitFor();
  await button("Select").click();
  await rows.first().getByRole("checkbox").click();
  await bar.getByRole("button", { name: "Duplicate" }).click();
  await rows.nth(2).waitFor();
  console.log("Calendar selection, row transfers, duplicate, undo and both redo shortcuts passed.");
  console.log("Meal clock, chart styles, activity edits, Library, transfers and Undo passed.");
  assert.equal(await page.evaluate(() => document.body.scrollWidth > innerWidth), false);
  if (process.env.CAPTURE) {
    await page.mouse.move(0, 0);
    for (const tab of ["Diary", "Nutrients", "Trends", "Profile", "Settings"]) {
      const slug = tab.toLowerCase();
      await page.goto("https://local.test/index.html?tab=" + slug + "&date=" + today);
      await heading(tab);
      if (tab === "Diary") await rows.nth(2).waitFor();
      if (tab === "Trends") {
        await page.getByRole("status").waitFor({ state: "hidden" });
        await chart.waitFor();
      }
      if (tab === "Profile") await page.locator("#profile-age").waitFor();
      await page.evaluate(() => document.fonts.ready);
      assert.equal(await page.evaluate(() => document.body.scrollWidth > innerWidth), false, tab + " overflows");
      const path = tab === "Diary" ? process.env.CAPTURE : join(dirname(process.env.CAPTURE), slug + ".png");
      await page.screenshot({ path, animations: "disabled", caret: "hide" });
    }
  }
  // Keep this sequence after the capture loop. It simulates a second client,
  // native dialog answers and a transient read failure on a synthetic diary.
  const visit = async tab => {
    await page.goto("https://local.test/index.html?tab=" + tab.toLowerCase() + "&date=" + today);
    await heading(tab);
  };
  await visit("Profile");
  const age = page.locator("#profile-age");
  await page.evaluate(() => { window.holdProfile = true; });
  await age.fill("44");
  await age.blur();
  await page.waitForFunction(() => !!window.releaseProfile);
  const profile = (await invoke("day", today)).tables.user_profiles[0];
  const beforeVersion = await invoke("dataVersion");
  await invoke("external:updateProfile", { ...profile, activity_level: "custom", calorie_target: 2300 });
  assert.notEqual(await invoke("dataVersion"), beforeVersion);
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await page.waitForFunction(() => document.querySelector("#profile-calorie-target")?.value === "2300");
  assert.equal(await age.inputValue(), "44");
  await page.evaluate(() => {
    window.failNext = true;
    window.dispatchEvent(new Event("nutriterm-refresh"));
  });
  await page.waitForFunction(() => !window.failNext);
  await page.evaluate(() => window.releaseProfile());
  await profileSettled();
  const saved = (await invoke("day", today)).tables.user_profiles[0];
  assert.equal(saved.age, 44);
  assert.equal(saved.calorie_target, 2300);

  // Keep a failed draft visible and retryable. A keyboard route change
  // doesn't blur first and must not drop a pending edit.
  await page.evaluate(() => { window.rejectProfile = true; });
  await age.fill("45");
  await page.keyboard.press("Control+1");
  await page.getByRole("alert").filter({ hasText: "Profile write failed" }).waitFor();
  assert.equal(await age.inputValue(), "45");
  assert.equal((await invoke("day", today)).tables.user_profiles[0].age, 44);
  await page.evaluate(() => { window.rejectProfile = false; });
  await button("Retry").click();
  await profileSettled();
  assert.equal((await invoke("day", today)).tables.user_profiles[0].age, 45);

  await age.fill("45.5");
  const requestClose = () => page.evaluate(() => window.dispatchEvent(new Event("nutriterm-close-profile")));
  assert.equal(await page.evaluate(() => window.profilePending), true);
  await requestClose();
  await page.getByRole("alert").filter({ hasText: "whole years" }).waitFor();
  assert.equal(await page.evaluate(() => window.closedAfterSave), undefined);
  assert.equal((await invoke("day", today)).tables.user_profiles[0].age, 45);
  await button("Discard changes").click();
  assert.equal(await age.inputValue(), "45");
  assert.equal(await page.evaluate(() => window.profilePending), false);
  await page.locator("#profile-extra-kcal").fill("19");
  await requestClose();
  await page.waitForFunction(() => window.closedAfterSave);
  assert.equal((await invoke("day", today)).tables.user_profiles[0].additional_activity_kcal, 19);
  const unloadBlocked = () => page.evaluate(() =>
    !window.dispatchEvent(new Event("beforeunload", { cancelable: true })));
  await page.locator("#profile-extra-kcal").fill("20");
  assert.equal(await unloadBlocked(), true);
  await profileSettled();
  assert.equal(await unloadBlocked(), false);
  assert.equal((await invoke("day", today)).tables.user_profiles[0].additional_activity_kcal, 20);

  // Reverting to the old value during a slow write needs a second save.
  await page.evaluate(() => { window.holdProfile = true; delete window.releaseProfile; });
  await age.fill("46");
  await age.press("Enter");
  await page.waitForFunction(() => !!window.releaseProfile);
  await age.fill("45");
  await page.keyboard.press("Control+1");
  await page.evaluate(() => window.releaseProfile());
  await heading("Diary");
  assert.equal((await invoke("day", today)).tables.user_profiles[0].age, 45);
  console.log("Profile external edits, failed writes, retry, in-flight revert and immediate navigation passed.");

  await visit("Diary");
  assert.doesNotMatch(await page.locator("main").innerText(), /Set a daily budget/);
  await page.getByRole("button", {name: /(?:Log first food in|Add food to) Dinner/}).first().click();
  await button("Create custom food").click();
  assert.equal(await popup.getByRole("button", { name:"Dinner", exact:true }).getAttribute("aria-pressed"), "true");
  await page.keyboard.press("Escape");
  await popup.waitFor({state:"hidden"});
  const prior = "2031-04-19";
  await invoke("external:logWeight", { date:prior, weight:70.25 });
  await invoke("external:logBodyFat", { date:prior, bodyFatPct:20 });
  await page.evaluate(() => window.dispatchEvent(new Event("nutriterm-refresh")));
  const weight = page.getByLabel("Weight in kilograms");
  const fat = page.getByLabel("Body fat percentage");
  await page.locator('[data-previous="' + prior + '"]').filter({ hasText: /70.3 kg/ }).waitFor();
  assert.equal(await weight.inputValue(), "");
  assert.equal(await weight.getAttribute("placeholder"), "—");
  await weight.focus();
  await weight.blur();
  assert.equal((await invoke("day", today)).tables.weight_log[0].date, prior);
  assert.equal(await fat.inputValue(), "");
  await fat.fill("20");
  await fat.press("Enter");
  await page.locator('button[title^="Undo"][title*="measurement"]').waitFor();
  assert.equal((await invoke("day", today)).tables.body_fat_log[0].date, today);
  await page.evaluate(() => {
    Object.defineProperty(navigator, "platform", {value:"MacIntel"});
    window.alert = () => { throw Error("Unexpected browser alert"); };
    window.confirm = () => { throw Error("Unexpected browser confirm"); };
  });
  await weight.fill("12000");
  await weight.press("Enter");
  await page.waitForFunction(() => window.lastAlert?.includes("Choose 1 to 500 kg."));
  await button("Unsaved · Retry").waitFor();
  assert.equal(await weight.inputValue(), "12000");
  await weight.fill("73.4");
  await button("Unsaved · Retry").click();
  await button("Unsaved · Retry").waitFor({ state: "hidden" });
  assert.equal((await invoke("day", today)).tables.weight_log[0].weight, 73.4);

  // Meals and the calorie estimate at a phone's width and up, with a long name and large numbers.
  await invoke("external:createCustomFood", { date: today, meal: "Dinner", serving_qty: 12, serving_name: "extra large bowl",
    serving_weight_g: 850, description: "Garden salad with chicken, bacon and cheese, no dressing", nutrients: { 1008: 155, 1003: 11, 1005: 24, 1004: 18 } });
  await page.evaluate(() => window.dispatchEvent(new Event("nutriterm-refresh")));
  const split = page.getByRole("group", { name: "Macro split for Dinner" });
  await split.waitFor();
  await page.locator("details").filter({ hasText: "Estimate breakdown" }).evaluate(el => { el.open = true; });
  const shownAt = page.viewportSize();
  for (const width of [390, 450, 1440, 1920, 2288]) {
    await page.setViewportSize({ width, height: 1080 });
    for (const selector of ["[data-meal] [role=group] *, [data-entry] *",
      '[aria-label="Daily balance in kcal"] *, [aria-label="Calorie estimate in kcal"] :is(th, td)']) {
      const [count, cut] = await page.locator(selector).evaluateAll(all => {
        const shown = all.filter(el => el.clientWidth);
        // A long name may end in an ellipsis. Nothing else may.
        return [shown.length, shown.filter(el => el.scrollWidth > el.clientWidth + 1 &&
          getComputedStyle(el).textOverflow !== "ellipsis").map(el => el.textContent)];
      });
      assert(count > 5 && !cut.length, selector + " at " + width + ": " + count + " shown, cut " + cut);
    }
    // One bar across the meal, and three columns of the same width.
    const { bar, columns } = await split.evaluate(group => {
      const size = el => Math.round(el.getBoundingClientRect().width), [bar, legend] = group.children;
      return { bar: size(group) - size(bar), columns: [...legend.children].map(size) };
    });
    assert(Math.abs(bar) <= 1 && Math.max(...columns) - Math.min(...columns) <= 1, "macros at " + width + ": " + bar + ", " + columns);
  }
  await page.setViewportSize(shownAt);
  assert.match(await split.textContent(), /^Protein \d+ g \(\d+%\)Carbs \d+ g \(\d+%\)Fat \d+ g \(\d+%\)$/);

  await page.evaluate(() => window.dispatchEvent(new CustomEvent("nutriterm:open-nutrient-target-editor", {detail:{}})));
  const rda = page.getByLabel(/^Daily target for Vitamin C /);
  const initialRda = await rda.inputValue();
  await rda.fill("200");
  await rda.press("Enter");
  await page.locator('input[aria-label^="Daily target for Vitamin C "][value="200"]').waitFor();
  await page.waitForFunction(() => document.querySelector('input[aria-label^="Daily target for Vitamin C "]')?.hasAttribute("data-custom"));
  await page.evaluate(() => window.answer = false);
  await button("Reset all").click();
  await page.waitForFunction(() => window.confirmed === 1);
  assert.equal(await rda.inputValue(), "200");
  await page.evaluate(() => window.answer = "broken");
  await button("Reset all").click();
  await page.waitForFunction(() => window.lastAlert?.includes("Unable to confirm"));
  assert.equal(await rda.inputValue(), "200");
  await page.evaluate(() => window.answer = true);
  await button("Reset all").click();
  await page.waitForFunction(expected => document.querySelector('input[aria-label^="Daily target for Vitamin C "]')?.value === expected, initialRda);
  await rda.fill("-5");
  await rda.press("Enter");
  await page.waitForFunction(() => window.lastAlert?.includes("Choose 0 to 100,000."));
  await button("Retry").waitFor();
  assert.equal(await rda.inputValue(), "-5");
  assert.equal((await invoke("day", today)).tables.nutrient_targets.length, 0);
  await rda.fill("170");
  await button("Retry").click();
  await button("Retry").waitFor({ state: "hidden" });
  assert.equal((await invoke("day", today)).tables.nutrient_targets[0].rda, 170);
  console.log("Cross-client refresh, profile edits, meal selection, readings and native target dialogs passed.");
  for (const op of ["day", "search", "addDiaryEntry", "history", "measurements", "updateProfile", "setSetting"]) {
    assert(operations.has(op), "Missing operation " + op);
  }
  assert.deepEqual(errors, []);
  console.log("Theme persistence, keyboard, sync and refresh events passed. No unexpected requests.");
} catch (error) {
  console.error(errors, "Operations:", [...operations], "Address:", await page.evaluate(() => location.href));
  console.error("Messages:", await page.getByRole("alert").allInnerTexts());
  console.error((await page.locator("body").innerText()).slice(0, 1200)); // Synthetic data only
  throw error;
} finally {
  bridge.stdin.end();
  await browser.close();
}
