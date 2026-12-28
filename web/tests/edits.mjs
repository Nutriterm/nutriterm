// What an unreliable web host does to edits: lost replies, restarts, kills,
// expired sessions, updates and several clients at once. Every case checks the
// diary the host wrote. Run: node edits.mjs WEB_EXECUTABLE ASSETS
import { strict as assert } from "node:assert";
import { execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { appendFileSync, cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { connect, createServer } from "node:net";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { DatabaseSync } from "node:sqlite";
import { isDeepStrictEqual } from "node:util";
import { chromium, firefox, webkit } from "@playwright/test";

const [web, assets] = process.argv.slice(2).map(arg => resolve(arg));
assert(web && assets, "Expected a web executable and a renderer directory.");
const fixture = mkdtempSync(resolve("web-edits-"));
const key = join(fixture, "browser.key");
const pause = ms => new Promise(done => setTimeout(done, ms));
const day = number => new Date(Date.UTC(2031, 3, number)).toISOString().slice(0, 10);
execFileSync(web, ["keygen", key], { stdio: "ignore" });
const secret = readFileSync(key, "utf8").trim();

const reservation = createServer().listen(0, "127.0.0.1");
await once(reservation, "listening");
const { port } = reservation.address();
await new Promise(done => reservation.close(done));
const origin = "http://127.0.0.1:" + port;

let host;
async function startHost(folder = assets, diary = "diary", file = key) {
  host = spawn(web, ["--data-dir", join(fixture, diary), "--port", String(port),
    "--assets", folder, "--key-file", file], { stdio: ["ignore", "pipe", "inherit"] });
  await once(createInterface({ input: host.stdout }), "line", { signal: AbortSignal.timeout(120000) });
}
async function stopHost(signal) {
  const gone = once(host, "exit");
  host.kill(signal);
  await gone;
}

// A client without a page, for a second program or many at once.
const headers = { "Content-Type": "application/json", Origin: origin };
const post = (path, body, extra) => fetch(origin + "/api/" + path, {
  method: "POST", headers: { ...headers, ...extra }, body,
});
async function client(browserKey = secret) {
  const { session } = await (await post("unlock", browserKey)).json();
  const send = async request => {
    const response = await post("request", JSON.stringify(request), { Authorization: "Bearer " + session });
    if (!response.ok) throw Error("HTTP " + response.status);
    const { error, value } = await response.json();
    if (error) throw Error(error);
    return value;
  };
  const call = (method, ...args) => send({ method, args });
  call.once = (request_id, method, ...args) => send({ method, args, request_id });
  return call;
}
// Reads share one sign-in. The host keeps sixteen, and one for every look would
// lock the page while it waits for a slow save.
let reader;
async function tables(date) {
  reader ??= await client();
  const read = await reader("day", date).catch(async error => {
    if (error.message !== "HTTP 401") throw error;
    reader = await client(); // The host has restarted, or needed the room.
    return reader("day", date);
  });
  return read.tables;
}

const engine = { chromium, firefox, webkit }[process.env.BROWSER || (process.env.WEBKIT ? "webkit" : "chromium")];
const launch = () => engine.launch({ executablePath: process.env.BROWSER_PATH || undefined });
let browser;
// A page stuck behind a message box would otherwise hold up every later case.
const within = (work, ms, message) => {
  let timer;
  return Promise.race([work, new Promise((_, reject) => {
    timer = setTimeout(() => reject(Error(message)), ms);
  })]).finally(() => clearTimeout(timer));
};
async function newPage(clock, options) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 1024 }, ...options });
  // Setup has its own tests. It would open over the diary in every new profile.
  await context.addInitScript(() => localStorage.setItem("nutriterm.welcome.v1", "done"));
  const page = await context.newPage();
  page.setDefaultTimeout(45000); // A write can take half a minute on a busy disk.
  if (clock) await page.clock.install({ time: new Date(clock + "T12:00:00-04:00") });
  return page;
}
async function open(date, clock, options, before) {
  const page = await newPage(clock && date, options);
  if (before) await page.addInitScript(before);
  const alerts = [];
  const tab = { page, alerts, stay: false }; // Whether to stay when the page asks.
  page.on("dialog", async dialog => {
    alerts.push(dialog.message());
    if (tab.stay) return dialog.dismiss();
    // The page may already be reloading, which closes the box itself.
    await dialog.accept().catch(error => console.log("     (box \"" + dialog.message() + "\": " + error.message.split("\n")[0] + ")"));
  });
  // A message box open during a reload blocks the browser driver, so note the
  // message without opening one.
  await page.exposeFunction("noteAlert", message => { alerts.push(message); });
  await page.addInitScript(() => { window.alert = message => { void window.noteAlert(String(message)); }; });
  const gate = page.locator("#nt-unlock");
  // As a person does it: the button has to be in reach, above any dialog.
  const choose = async file => {
    const chooser = page.waitForEvent("filechooser");
    await page.locator("#nt-open").click();
    await (await chooser).setFiles(file);
  };
  const unlock = async (file = key) => {
    await choose(file);
    await gate.waitFor({ state: "detached", timeout: 30000 });
    // "Opening your diary" has a heading too, and the diary may not be read yet.
    await page.locator("main:not(:has(.local-loading)) h1").first().waitFor();
  };
  // A new browser on a busy machine takes seconds for its first page.
  await page.goto(origin + "/?tab=diary&date=" + date, { timeout: 30000 });
  await gate.waitFor({ timeout: 30000 });
  await unlock();
  await page.evaluate(() => { window.samePage = true; });
  const button = name => page.getByRole("button", { name, exact: true });
  // Break the next call of this method only. The route stays, because removing
  // it would settle the request it is still handling.
  const breakNext = async (method, act) => {
    const broken = { count: 0 };
    await page.route("**/api/request", route => {
      if (broken.count || route.request().postDataJSON().method !== method) return route.continue();
      broken.count++;
      return act(route);
    });
    return broken;
  };
  // The host applies the call, then the reply is lost.
  const loseReply = method => breakNext(method, async route => {
    await route.fetch();
    await route.abort("connectionreset");
  });
  const expire = async () => {
    await page.clock.fastForward("12:00:01");
    await gate.waitFor();
  };
  const same = () => page.evaluate(() => window.samePage === true);
  return Object.assign(tab, { gate, button, choose, unlock, expire, same, breakNext, loseReply });
}
const noteField = page => page.getByRole("textbox", { name: "Daily note" });
async function draft(tab, text) {
  await tab.button("Add note").click();
  await noteField(tab.page).fill(text);
}
const savedNote = async date => (await tables(date)).daily_notes[0]?.note;
// A busy machine takes seconds for a save, and one that was never sent doesn't
// come however long this waits.
async function becomes(read, expected) {
  const end = Date.now() + 45000;
  while (Date.now() < end && !isDeepStrictEqual(await read(), expected)) await pause(100);
  assert.deepEqual(await read(), expected);
}
// The page also notices a new host by itself, and a click then comes too late.
// So Retry is pressed before, and its save arrives once the host is back.
async function retryDuring(tab, start) {
  let started;
  const back = new Promise(done => { started = done; });
  await tab.breakNext("saveNote", async route => {
    await back;
    await route.continue();
  });
  await tab.button("Retry").click();
  await start();
  started();
}
// Another app or window in front for a moment, on a phone or a computer.
async function lookAway(page, phone = true) {
  for (const hidden of [true, false]) {
    await page.evaluate(([hidden, phone]) => {
      window.realMedia ??= window.matchMedia.bind(window);
      window.matchMedia = query => query === "(pointer: coarse)" ? { matches: phone } : window.realMedia(query);
      Object.defineProperty(document, "hidden", { configurable: true, get: () => hidden });
      document.dispatchEvent(new Event("visibilitychange"));
    }, [hidden, phone]);
    await pause(500);
  }
}
// Browsers can keep a page someone left for "Back". Playwright turns that off,
// but the page can hear the same.
async function goBack(tab, meanwhile) {
  await tab.page.evaluate(() => {
    window.dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true }));
    // Safari empties these when it brings the page back.
    const { set } = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
    for (const field of document.querySelectorAll("input[autocomplete=off]")) if (!field.defaultValue) set.call(field, "");
  });
  await meanwhile?.();
  // It may load again, so don't wait for it.
  await tab.page.evaluate(() => {
    setTimeout(() => window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true })));
  });
}
// Without locks a page can't tell itself from its copy, and asks for the key.
const canClaim = tab => tab.page.evaluate(() => Boolean(navigator.locks));
async function reopened(tab) {
  if (!await canClaim(tab)) await tab.unlock();
  await tab.gate.waitFor({ state: "detached" });
}
// A note, a weight and a meal time, all unsaved. The weight is, as there was
// no connection when it was typed.
async function threeEdits(tab, note, field = tab.button("Add note")) {
  const { page } = tab;
  await field.click();
  await noteField(page).fill(note);
  await page.context().setOffline(true);
  const weight = page.getByLabel("Weight in kilograms");
  await weight.fill("68.4");
  await weight.press("Enter");
  await pause(1500);
  await page.context().setOffline(false);
  await tab.button("Set time for Lunch").click();
  await page.getByLabel("Meal time").fill("12:34");
}
async function threeSaved(date) {
  const { daily_notes, weight_log, daily_meals } = await tables(date);
  return [daily_notes[0]?.note, weight_log.find(row => row.date === date)?.weight,
    daily_meals.find(row => row.meal_name === "Lunch")?.meal_time ?? undefined];
}
// Phones leave a page without asking, or telling it before the last moment.
const silent = () => window.addEventListener("beforeunload", event => event.stopImmediatePropagation(), true);
const quickEntry = async (tab, kcal) => {
  await tab.page.keyboard.press("/");
  await tab.button("Quick entry").click();
  await tab.page.getByLabel("Calories (kcal)").fill(kcal);
};

const cases = {
  async "lost reply: retrying a quick entry adds it once"() {
    const tab = await open(day(1));
    await quickEntry(tab, "150");
    const lost = await tab.loseReply("addQuickCalories");
    await tab.button("Add to diary").click();
    await pause(1500);
    // Where the form is still open with an error, a person tries again.
    if (await tab.button("Add to diary").count()) await tab.button("Add to diary").click();
    await tab.page.getByRole("dialog").waitFor({ state: "detached" });
    assert.equal(lost.count, 1);
    assert.equal((await tables(day(1))).diary_entries.length, 1, "entries after one retry");
  },
  async "lost reply: retrying a food adds it once"() {
    const tab = await open(day(2));
    await tab.page.keyboard.press("/");
    await tab.page.getByLabel("Search foods").fill("banana");
    await tab.page.getByRole("dialog").getByText(/banana/i).first().click();
    await tab.page.getByLabel("Quantity").fill("2");
    const lost = await tab.loseReply("addDiaryEntry");
    await tab.button("Add to diary").click();
    await pause(1500);
    if (await tab.button("Add to diary").count()) await tab.button("Add to diary").click();
    await tab.page.getByRole("dialog").waitFor({ state: "detached" });
    assert.equal(lost.count, 1);
    assert.equal((await tables(day(2))).diary_entries.length, 1, "entries after one retry");
  },
  async "lost reply: retrying a custom activity adds it once"() {
    const tab = await open(day(3));
    await tab.button("+ Custom").click();
    await tab.page.getByLabel("Activity name").fill("Synthetic walk");
    await tab.page.getByLabel("Energy (kcal)").fill("90");
    const lost = await tab.loseReply("addActivity");
    await tab.button("Add to diary").click();
    await pause(1500);
    if (await tab.button("Add to diary").count()) await tab.button("Add to diary").click();
    await pause(500);
    assert.equal(lost.count, 1);
    await becomes(async () => (await tables(day(3))).activity_entries.length, 1); // After one retry.
  },
  async "lost reply: the page shows what the host saved"() {
    const tab = await open(day(4));
    await quickEntry(tab, "150");
    const lost = await tab.loseReply("addQuickCalories");
    await tab.button("Add to diary").click();
    await pause(1500);
    await tab.page.keyboard.press("Escape");
    await tab.page.locator("[data-entry]").waitFor();
    assert.equal(lost.count, 1);
    assert.equal((await tables(day(4))).diary_entries.length, 1);
    assert.equal(await tab.page.locator("[data-entry]").count(), 1, "rows on screen");
  },
  async "lost reply: a failed re-read after a save is noticed"() {
    const tab = await open(day(15));
    await tab.button("+250 ml").waitFor();
    // The write is confirmed. Reading the day again fails once.
    const lost = await tab.breakNext("day", route => route.abort("connectionreset"));
    await tab.button("+250 ml").click();
    await becomes(() => lost.count, 1);
    await pause(1000);
    assert.equal(lost.count, 1);
    assert.equal((await tables(day(15))).water_log[0]?.amount_ml, 250);
    const shown = await tab.page.getByRole("slider", { name: "Water consumed" }).getAttribute("aria-valuenow");
    assert(shown === "250" || await tab.page.getByRole("alert").count(),
      "the page still shows " + shown + " ml and no message, though 250 ml is saved");
  },
  async "lost reply: the page can stop waiting and learns the save is unsure"() {
    const tab = await open(day(11));
    const asked = await tab.breakNext("addWater", () => undefined); // No answer, ever.
    const answer = await tab.page.evaluate(async date => {
      const signal = AbortSignal.timeout(400);
      const call = { method: "addWater", args: [date, 250], request_id: crypto.randomUUID(), signal };
      try { await window.__TAURI__.core.invoke("local", call); } catch (error) {
        return { message: error.message, unanswered: error.unanswered };
      }
    }, day(11));
    assert.deepEqual(answer, { message: "Couldn’t reach this diary. Check the web host.", unanswered: true });
    assert.equal(asked.count, 1);
    const refused = await tab.page.evaluate(() => window.__TAURI__.core.invoke("local",
      { method: "deleteDiaryEntry", args: ["999999"], request_id: crypto.randomUUID() })
      .catch(error => ({ message: error.message, unanswered: error.unanswered ?? false })));
    assert.equal(refused.unanswered, false, "the host said no: " + refused.message);
  },
  async "repeat: two tabs sending one save at the same time add it once"() {
    const tabs = await Promise.all([client(), client()]);
    for (let i = 0; i < 20; i++) {
      const save = [randomUUID(), "addWater", day(23), 10];
      const answers = await Promise.all([...tabs, ...tabs].map(call => call.once(...save)));
      assert.deepEqual(answers, Array(4).fill({ ok: true }));
    }
    assert.equal((await tables(day(23))).water_log[0].amount_ml, 200);
  },
  async "restart: a draft saves itself once the key is chosen again"() {
    const tab = await open(day(5));
    await draft(tab, "Written before the restart");
    await stopHost("SIGTERM");
    await tab.button("Save").click();
    await tab.button("Retry").waitFor();
    assert.equal(await noteField(tab.page).inputValue(), "Written before the restart");
    await retryDuring(tab, startHost);
    await tab.gate.waitFor();
    assert.equal(await savedNote(day(5)), undefined);
    await tab.unlock();
    await noteField(tab.page).waitFor({ state: "detached" });
    assert.equal(await savedNote(day(5)), "Written before the restart");
    assert(await tab.same(), "the page was loaded again");
  },
  async "restart: switching day with the host down says so and recovers"() {
    const tab = await open(day(6));
    await stopHost("SIGTERM");
    await tab.button("Next day").click();
    await tab.page.getByRole("alert").filter({ hasText: /Couldn’t load/ }).waitFor();
    await startHost();
  },
  async "expiry: a draft survives the twelve-hour lock"() {
    const tab = await open(day(7), true);
    await draft(tab, "Typed all day");
    await tab.expire();
    await tab.unlock();
    assert.equal(await noteField(tab.page).inputValue(), "Typed all day");
    assert(await noteField(tab.page).evaluate(field => field === document.activeElement), "typing can go on");
    await tab.page.keyboard.type(" long");
    await tab.button("Save").click();
    await noteField(tab.page).waitFor({ state: "detached" });
    assert.equal(await savedNote(day(7)), "Typed all day long");
    assert(await tab.same(), "the page was loaded again");
  },
  async "expiry: a locked page shows nothing, hears nothing and sends nothing"() {
    const tab = await open(day(16), true);
    const { page } = tab;
    await draft(tab, "Private words");
    let sent = 0;
    page.on("request", request => { if (request.url().endsWith("/api/request")) sent++; });
    const names = () => page.evaluate(() => Object.keys(sessionStorage));
    const stored = await names();
    await tab.expire();
    const { url, before } = { url: page.url(), before: sent };
    for (const keys of ["/", "Control+z", "Escape", "ArrowLeft", "g", "2", "Shift+?"]) await page.keyboard.press(keys);
    await page.mouse.click(5, 5);
    await page.evaluate(() => {
      for (const type of ["focus", "online"]) window.dispatchEvent(new Event(type));
      document.dispatchEvent(new Event("visibilitychange"));
    });
    await page.clock.fastForward("12:00:00"); // Past midnight, too.
    await pause(500);
    const text = await page.locator("body").innerText();
    assert.match(text, /Open your diary/);
    assert.doesNotMatch(text, /Private words|Breakfast|kcal/);
    assert.equal(await page.getByRole("button", { name: "Save" }).count(), 0);
    assert.equal(sent, before, "requests while locked");
    assert.equal(stored.filter(name => /session/.test(name)).length, 1, "expected a stored session before: " + stored);
    assert.deepEqual((await names()).filter(name => /session/.test(name)), [], "a session is still stored");
    await tab.unlock();
    assert.equal(await noteField(page).inputValue(), "Private words");
    assert.equal(page.url(), url);
    assert.equal(await page.getByRole("dialog").count(), 0, "a key opened something");
  },
  async "expiry: going back while locked happens after unlocking"() {
    const tab = await open(day(17), true);
    const { page } = tab;
    await tab.button("Next day").click();
    await page.waitForURL("**date=" + day(18) + "*");
    await pause(300);
    await tab.expire();
    await page.goBack();
    assert(await tab.gate.isVisible());
    await tab.unlock();
    await (await client())("addWater", day(17), 330);
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await page.getByRole("slider", { name: "Water consumed" }).and(page.locator("[aria-valuenow='330']")).waitFor();
    assert.match(page.url(), new RegExp(day(17)));
  },
  async "expiry: open forms and dialogs come back as they were"() {
    const tab = await open(day(18), true);
    const { page } = tab;
    await quickEntry(tab, "150");
    await tab.expire();
    await tab.unlock();
    assert.equal(await page.getByLabel("Calories (kcal)").inputValue(), "150");
    await tab.button("Add to diary").click();
    await page.getByRole("dialog").waitFor({ state: "detached" });
    assert.equal((await tables(day(18))).diary_entries.length, 1);
    await tab.button("Sync settings").last().click();
    await page.locator("dialog:modal").waitFor();
    await tab.expire();
    assert.equal(await page.locator("dialog:modal").count(), 0);
    await tab.unlock();
    assert.equal(await page.locator("dialog:modal").count(), 1);
    await page.keyboard.press("Escape");
    await page.locator("dialog:modal").waitFor({ state: "detached" });
    assert(await tab.same());
  },
  async "expiry: the key prompt looks like the first one"() {
    const sizes = [{ width: 1440, height: 1024 }, { width: 360, height: 420 }];
    const pictures = async page => {
      const shots = [];
      await page.mouse.move(2, 2);
      for (const size of sizes) {
        await page.setViewportSize(size);
        await page.evaluate(() => document.fonts.ready);
        shots.push(await page.screenshot({ animations: "disabled" }));
      }
      return shots;
    };
    // WebKit can round a gradient by one step from one picture to the next.
    const alike = async (one, other) => one.equals(other) || first.evaluate(async files => {
      const [a, b] = await Promise.all(files.map(async file => {
        const image = new Image();
        image.src = "data:image/png;base64," + file;
        await image.decode();
        const canvas = document.createElement("canvas");
        canvas.width = image.width;
        canvas.height = image.height;
        const context = canvas.getContext("2d");
        context.drawImage(image, 0, 0);
        return context.getImageData(0, 0, image.width, image.height).data;
      }));
      return a.length === b.length && a.every((value, n) => Math.abs(value - b[n]) <= 1);
    }, [one.toString("base64"), other.toString("base64")]);
    // What shows past the prompt's edges is not always in the picture.
    const around = page => page.evaluate(() => [document.documentElement, document.body].flatMap(part => {
      const style = getComputedStyle(part);
      return [...style].filter(name => !/^--|size|height|width|origin/.test(name))
        .map(name => part.localName + " " + name + ": " + style.getPropertyValue(name));
    }));
    const first = await newPage();
    await first.goto(origin + "/");
    await first.locator("#nt-open:enabled").waitFor();
    const edges = await around(first);
    assert(edges.some(line => line.startsWith("body background-color: rgb(")));
    const expected = await pictures(first);
    for (const [index, theme] of ["sakura-glass", "sakura-crt", "classic-light", "paper"].entries()) {
      const appearance = { theme, type: "auto", density: "auto", corners: "auto", texture: "auto", accent: "auto" };
      await (await client())("setSetting", "web_appearance", JSON.stringify(appearance));
      const tab = await open(day(20), true);
      await tab.page.locator("[data-theme='" + theme + "']").first().waitFor();
      await tab.page.evaluate(() => window.__TAURI__.core.invoke("local", { method: "windowZoom", args: [150] }));
      await tab.page.evaluate(() => window.scrollTo(0, 200));
      await tab.expire();
      assert.deepEqual((await around(tab.page)).filter(line => !edges.includes(line)), [], "over " + theme);
      for (const [n, shot] of (await pictures(tab.page)).entries()) {
        if (await alike(shot, expected[n])) continue;
        const folder = process.env.CAPTURE;
        if (folder) for (const [name, data] of [["first", expected[n]], [theme, shot]]) writeFileSync(join(folder, "prompt-" + n + "-" + name + ".png"), data);
        assert.fail("the prompt over " + theme + " differs at " + sizes[n].width + " pixels");
      }
      await tab.page.setViewportSize(sizes[0]);
      await tab.unlock();
      assert.equal(await tab.page.evaluate(() => document.documentElement.style.zoom), "1.5", index + " zoom");
      await tab.page.context().close();
    }
  },
  async "phone: a note is saved when the page is put away, and stays open"() {
    const date = day(24);
    const tab = await open(date);
    const { page } = tab;
    const sent = [];
    page.on("request", request => {
      const { method } = request.url().endsWith("/api/request") ? request.postDataJSON() : {};
      if (method === "saveNote" || method === "addWater" || method === "logWeight") sent.push(method);
    });
    const state = () => page.evaluate(() => {
      const { ariaLabel, value, selectionStart, selectionEnd } = document.activeElement;
      return [ariaLabel, value, selectionStart, selectionEnd];
    });
    await tab.button("+250 ml").click();
    const weight = page.getByLabel("Weight in kilograms");
    await weight.fill("1,500");
    await weight.press("Enter");
    await page.getByText("Use 1500 or 1.5").waitFor();
    await draft(tab, "Typed on the bus");
    await noteField(page).evaluate(field => field.setSelectionRange(5, 5));
    await pause(300);
    assert.deepEqual(sent, ["addWater"]);

    // On a computer a covered window keeps everything as it is.
    await lookAway(page, false);
    assert.deepEqual(sent, ["addWater"]);
    assert.deepEqual(await state(), ["Daily note", "Typed on the bus", 5, 5]);

    // A phone can end a page it has put away without telling it.
    await lookAway(page);
    await becomes(() => savedNote(date), "Typed on the bus");
    assert.deepEqual(await state(), ["Daily note", "Typed on the bus", 5, 5]);
    await lookAway(page);
    assert.deepEqual(sent, ["addWater", "saveNote"]);
    await page.keyboard.type(" late");
    await lookAway(page);
    await becomes(() => savedNote(date), "Typed late on the bus");
    await page.keyboard.type("r");
    await tab.button("Save").click();
    await noteField(page).waitFor({ state: "detached" });
    assert.equal(await savedNote(date), "Typed later on the bus");

    // Nobody sees a message then. The newer note stays until the user is told.
    await page.getByText("Typed later on the bus").click();
    await noteField(page).fill("Mine");
    await (await client())("saveNote", date, "Written elsewhere");
    await lookAway(page);
    assert.equal(await savedNote(date), "Written elsewhere");
    assert.deepEqual(tab.alerts, []);
    await tab.button("Save").click();
    await tab.button("Retry").waitFor();
    assert.equal(tab.alerts.length, 1);
    assert.equal(await savedNote(date), "Written elsewhere");
    await lookAway(page);
    assert.equal(await savedNote(date), "Written elsewhere");
    await tab.button("Retry").click();
    await noteField(page).waitFor({ state: "detached" });
    assert.equal(await savedNote(date), "Mine");
    assert.equal(await weight.inputValue(), "1,500");
    assert.equal((await tables(date)).water_log[0].amount_ml, 250);
  },
  async "phone: Cancel puts back the note from before it was opened"() {
    const date = day(27);
    const tab = await open(date);
    const { page } = tab;
    const cancel = async shown => {
      await tab.button("Cancel").click();
      await noteField(page).waitFor({ state: "detached" });
      await tab.button(shown).waitFor();
    };
    // There was none. Cancel removes the one saved while away, here slowly.
    // Looking for it in the diary meanwhile doesn't lock the page.
    await draft(tab, "First");
    await tab.breakNext("saveNote", async route => {
      for (let i = 0; i < 16; i++) await savedNote(date);
      await route.continue();
    });
    await lookAway(page);
    await becomes(() => savedNote(date), "First");
    await cancel("Add note");
    assert.equal(await savedNote(date), undefined);

    await draft(tab, "Before");
    await tab.button("Save").click();
    const edit = async (...texts) => {
      await tab.button("Before").click();
      for (const text of texts) {
        await noteField(page).fill(text);
        await lookAway(page);
        await becomes(() => savedNote(date), text);
      }
    };
    await edit("Once");
    await cancel("Before");
    assert.equal(await savedNote(date), "Before");
    await edit("Once", "Twice");
    await noteField(page).fill("Never saved");
    await cancel("Before");
    assert.equal(await savedNote(date), "Before");

    // A failed one stays open like every other save, now with the old note.
    await edit("Once");
    const broken = await tab.breakNext("saveNote", route => route.fulfill({ json: { error: "Disk full" } }));
    await tab.button("Cancel").click();
    await tab.button("Retry").waitFor();
    assert.equal(broken.count, 1);
    assert.deepEqual(tab.alerts.splice(0), ["Disk full"]);
    assert.equal(await noteField(page).inputValue(), "Before");
    assert.equal(await savedNote(date), "Once");
    await tab.button("Retry").click();
    await tab.button("Before").waitFor();
    assert.equal(await savedNote(date), "Before");

    // What another program has written since stays, without a question.
    await edit("Once");
    await (await client())("saveNote", date, "Written elsewhere");
    await cancel("Written elsewhere");
    assert.equal(await savedNote(date), "Written elsewhere");
    assert.deepEqual(tab.alerts, []);
  },
  async "storage: the diary opens in a browser that keeps nothing"() {
    const tab = await open(day(25), false, {}, () => {
      for (const name of ["localStorage", "sessionStorage"]) {
        Object.defineProperty(window, name, { get() { throw new DOMException("Blocked", "SecurityError"); } });
      }
    });
    await tab.page.locator("#standalone").click();
    await draft(tab, "Nothing is stored here");
    await tab.button("Save").click();
    await noteField(tab.page).waitFor({ state: "detached" });
    assert.equal(await savedNote(day(25)), "Nothing is stored here");
    await tab.page.locator("nav").getByRole("link", { name: "Profile", exact: true }).click();
    await tab.page.getByRole("heading", { name: "Profile", exact: true }).waitFor();
  },
  async "language: a German browser reads and shows the same"() {
    const date = day(26);
    const call = await client();
    await call("addQuickCalories", { date, meal: "Lunch", kcal: 1234.5 });
    await call("addWater", date, 1500);
    const english = await open(date, true, { locale: "en-US" });
    const tab = await open(date, true, { locale: "de-DE" });
    const text = ({ page }) => page.locator("body").innerText();
    for (const view of ["Diary", "Nutrients", "Trends", "Profile", "Settings"]) {
      for (const { page } of [english, tab]) {
        await page.getByRole("link", { name: view, exact: true }).click();
        await page.locator("main h1").first().waitFor();
      }
      await pause(700);
      // On a busy machine one of them may still be loading a part.
      await becomes(async () => await text(tab) === await text(english), true).catch(() => {});
      assert.equal(await text(tab), await text(english));
    }
    await tab.page.getByRole("link", { name: "Diary", exact: true }).click();
    const weight = tab.page.getByLabel("Weight in kilograms");
    const saved = async () => (await tables(date)).weight_log.find(row => row.date === date)?.weight;
    await weight.click();
    await tab.page.keyboard.type("72,5");
    await tab.page.keyboard.press("Enter");
    await becomes(saved, 72.5);
    await weight.click();
    await tab.page.keyboard.press("ControlOrMeta+a");
    await tab.page.keyboard.type("1,500");
    await tab.page.keyboard.press("Enter");
    await tab.page.getByText("Use 1500 or 1.5").waitFor();
    assert.equal(await saved(), 72.5);
  },
  async "sessions: a tab in use is not signed out by other sign-ins"() {
    const tab = await open(day(8));
    for (let i = 0; i < 16; i++) {
      await client();
      // Keep using the first tab all along.
      if (i < 15) await tab.page.evaluate(() => window.__TAURI__.core.invoke("local", { method: "dataVersion", args: [] }));
    }
    await draft(tab, "Still here");
    await tab.button("Save").click();
    await noteField(tab.page).waitFor({ state: "detached" });
    assert.equal(await savedNote(day(8)), "Still here");
    assert.equal(await tab.gate.count(), 0, "the oldest tab was locked while in use");
  },
  async "sessions: the tab that made room keeps its draft"() {
    const tab = await open(day(9));
    await draft(tab, "Left open for a while");
    for (let i = 0; i < 16; i++) await client();
    await tab.button("Save").click();
    await tab.gate.waitFor();
    await tab.unlock();
    await noteField(tab.page).waitFor({ state: "detached" });
    assert.equal(await savedNote(day(9)), "Left open for a while");
    assert(await tab.same(), "the page was loaded again");
  },
  async "back: a page the browser kept keeps what was typed"() {
    const date = day(28);
    const tab = await open(date);
    const { page } = tab;
    const calories = page.getByLabel("Calories (kcal)");
    await quickEntry(tab, "15");
    await calories.evaluate(field => field.setSelectionRange(1, 1));
    const call = await client();
    await goBack(tab, async () => {
      await call("logWeight", { date, weight: 71.5 });
      await call("addWater", date, 500);
    });
    await reopened(tab);
    assert(await tab.same(), "the page was loaded again");
    // The day is read again around the open field.
    await page.waitForFunction(() => document.querySelector("[aria-label='Weight in kilograms']").value === "71.5");
    await page.keyboard.type("0");
    assert.equal(await calories.inputValue(), "105");
    await tab.button("Add to diary").click();
    await page.getByRole("dialog").waitFor({ state: "detached" });
    await page.locator("[data-entry]", { hasText: "105" }).waitFor();
    assert.equal((await tables(date)).diary_entries.length, 1);

    // What leaving saves is there once, also when its reply never came.
    await draft(tab, "Typed, then left");
    const note = await tab.loseReply("saveNote");
    await goBack(tab, () => pause(300));
    await reopened(tab);
    await noteField(page).waitFor({ state: "detached" });
    const water = await tab.loseReply("addWater");
    await tab.button("+250 ml").click();
    await goBack(tab, () => pause(300));
    await reopened(tab);
    await pause(1000);
    assert.deepEqual([note.count, water.count], [1, 1]);
    await becomes(() => savedNote(date), "Typed, then left");
    await becomes(async () => (await tables(date)).water_log[0].amount_ml, 750);
    assert.deepEqual(tab.alerts, []);

    // Without any text it starts over.
    await goBack(tab);
    await page.waitForFunction(() => !window.samePage && document.querySelector("#nt-open, main h1"));
    if (!await canClaim(tab)) await tab.unlock();
    await tab.button("Typed, then left").waitFor();
    if (!await canClaim(tab)) return;
    // Meanwhile a copy of the tab took its place. The key is asked for again.
    await quickEntry(tab, "160");
    await goBack(tab, () => page.evaluate(async () => {
      const { tab } = JSON.parse(sessionStorage.getItem("nutriterm.web-session.v1"));
      await new Promise(held => navigator.locks.request("nutriterm-tab-" + tab, () => {
        held();
        return new Promise(() => {});
      }));
    }));
    await tab.unlock();
    assert.equal(await calories.inputValue(), "160");
  },
  async "back: a page whose session ended shows nothing before the key"() {
    const date = day(29);
    await (await client())("addQuickCalories", { date, meal: "Lunch", kcal: 4321 });
    const tab = await open(date);
    const { page } = tab;
    let authorization;
    page.on("request", request => { authorization = request.headers().authorization ?? authorization; });
    await quickEntry(tab, "1234");
    // On screen, for "Find in page" and for a screen reader.
    const shown = async () => {
      const [text, found, fields] = await page.evaluate(() => {
        const found = window.find("4321", false, false, true);
        const fields = [...document.querySelectorAll("input:not([type=file]), textarea, main:not(#nt-unlock), nav, [role=dialog]:not(#nt-unlock)")]
          .filter(el => el.getClientRects().length).length;
        return [document.body.innerText, found, fields];
      });
      const tree = await page.locator("body").ariaSnapshot();
      return { text: /4321|Lunch/.test(text), found, fields: fields > 0, tree: /1234|4321|Lunch|Calories/.test(tree) };
    };
    const nothing = { text: false, found: false, fields: false, tree: false };
    // The check itself has to see an open page.
    assert.deepEqual(await shown(), { text: true, found: true, fields: true, tree: true });
    await page.getByLabel("Calories (kcal)").focus();
    let answer;
    const held = await tab.breakNext("dataVersion", async route => {
      await new Promise(done => { answer = done; });
      await route.continue();
    });
    await goBack(tab, async () => {
      assert.deepEqual(await shown(), nothing);
      assert.equal((await post("lock", undefined, { Authorization: authorization })).status, 204);
    });
    assert.deepEqual(await shown(), nothing);
    if (await canClaim(tab)) {
      await pause(300);
      assert.equal(held.count, 1);
      assert.deepEqual(await shown(), nothing);
      answer();
    }
    await page.locator("#nt-open:enabled").waitFor();
    await page.keyboard.type("9");
    assert.deepEqual(await shown(), nothing);
    await tab.unlock();
    assert(await tab.same(), "the page was loaded again");
    assert.equal(await page.getByLabel("Calories (kcal)").inputValue(), "1234");
  },
  async "back: what was typed for one diary is never saved in another"() {
    const otherKey = join(fixture, "other.key");
    execFileSync(web, ["keygen", otherKey], { stdio: "ignore" });
    const date = day(30);
    // Somebody else's key, then a restored backup with the same one.
    for (const [diary, file] of [["other", otherKey], ["restored", key]]) {
      if (file === key) {
        await stopHost("SIGTERM");
        cpSync(join(fixture, "diary"), join(fixture, diary), { recursive: true });
        await startHost();
      }
      const tab = await open(date);
      const { page } = tab;
      await draft(tab, "Only for my own diary");
      await stopHost("SIGTERM");
      if (file === otherKey) await goBack(tab);
      else {
        await tab.button("Save").click();
        await tab.button("Retry").waitFor();
      }
      const start = () => startHost(assets, diary, file);
      if (file === key) await retryDuring(tab, start);
      else {
        await start();
        if (await canClaim(tab)) await page.locator("#nt-open:enabled").waitFor();
      }
      await tab.gate.waitFor();
      await tab.choose(file);
      await page.waitForFunction(() => !window.samePage && document.querySelector("#nt-open, main h1"));
      if (!await canClaim(tab)) await tab.unlock(file);
      // Nothing there looks as if it had been saved.
      await tab.button("Add note").waitFor();
      await pause(1500);
      assert(!(await page.locator("body").innerText()).includes("my own diary"));
      assert.equal(await noteField(page).count(), 0);
      const call = await client(readFileSync(file, "utf8").trim());
      assert.deepEqual((await call("day", date)).tables.daily_notes, []);
      await stopHost("SIGTERM");
      await startHost();
    }
  },
  async "back: without a connection the page says so"() {
    const date = day(38);
    const tab = await open(date);
    const { page } = tab;
    await quickEntry(tab, "170");
    await goBack(tab, () => stopHost("SIGTERM"));
    await page.locator("#nt-open:enabled").waitFor();
    if (await canClaim(tab)) await page.getByText("Check the connection to your web host.").waitFor();
    assert(await page.locator("#nt-open").isVisible());
    await startHost();
    await tab.unlock();
    assert.equal(await page.getByLabel("Calories (kcal)").inputValue(), "170");
    await page.keyboard.press("Escape");
    await page.getByRole("dialog").waitFor({ state: "detached" });
    // Without any text the browser says it, on a page of its own. Playwright's
    // WebKit has none and stays on the covered page.
    await stopHost("SIGTERM");
    await goBack(tab);
    await pause(1500);
    if (engine === webkit) await tab.gate.waitFor();
    else assert(!await tab.same());
    await startHost();
  },
  async "leaving: staying after all, or a download, keeps the page in use"() {
    const date = day(39);
    const tab = await open(date);
    const { page } = tab;
    // For WebKit an answer from page.route() is never a download.
    const files = createServer(socket => socket.on("error", () => {}).once("data", () => socket.end([
      "HTTP/1.1 200 OK", "Content-Type: application/octet-stream", "Content-Length: 9",
      "Content-Disposition: attachment; filename=synthetic.txt", "Connection: close", "", "Synthetic",
    ].join("\r\n")))).listen(0, "127.0.0.1");
    await once(files.unref(), "listening");
    const file = "http://127.0.0.1:" + files.address().port + "/synthetic.txt";
    await page.evaluate(() => {
      window.left = 0;
      window.addEventListener("beforeunload", event => { if (event.isTrusted) window.left++; });
    });
    const follow = () => page.evaluate(url => { setTimeout(() => { location.href = url; }); }, file);
    const inUse = async (text, water) => {
      await pause(1000);
      assert(await tab.same(), "the page was loaded again");
      assert.equal(await page.evaluate(() => window.left), water / 250, "the page heard nothing of it");
      assert.equal(await tab.gate.count(), 0);
      await tab.button(text).waitFor();
      await tab.button("+250 ml").click();
      await becomes(async () => {
        const { daily_notes, water_log } = await tables(date);
        return [daily_notes[0]?.note, water_log[0]?.amount_ml];
      }, [text, water]);
    };
    await draft(tab, "Before staying");
    tab.stay = true;
    await follow();
    await inUse("Before staying", 250);
    tab.stay = false;
    await tab.button("Before staying").click();
    await noteField(page).fill("Before the download");
    const download = page.waitForEvent("download");
    await follow();
    await (await download).cancel();
    await inUse("Before the download", 500);
    await follow(); // With nothing typed.
    await inUse("Before the download", 750);
  },
  async "leaving: a save whose answer the browser drops then holds up no other"() {
    const date = day(40);
    const tab = await open(date);
    const { page } = tab;
    await page.route("**/nothing", route => route.fulfill({ status: 204 }));
    // Safari does that to all that is on its way when someone starts to leave.
    const dropped = await tab.breakNext("addWater", route => route.fetch());
    await tab.button("+250 ml").click();
    await becomes(() => dropped.count, 1);
    await page.evaluate(() => { location.href = "/nothing"; });
    await pause(3500);
    assert(await tab.same(), "the page was loaded again");
    await draft(tab, "Typed after staying");
    await tab.button("Save").click();
    await noteField(page).waitFor({ state: "detached" });
    assert.equal(await savedNote(date), "Typed after staying");
    assert.equal((await tables(date)).water_log[0].amount_ml, 250);
    assert.deepEqual(tab.alerts, []);
  },
  async "leaving: what is asked for again then is saved once, or refused again"() {
    const date = day(41);
    const tab = await open(date);
    const { page } = tab;
    await page.route("**/nothing", route => route.fulfill({ status: 204 }));
    // Every answer to this method, though the page never hears a dropped one.
    const listen = async (method, dropped) => {
      const given = [];
      await page.route("**/api/request", async route => {
        const asked = route.request().postDataJSON();
        if (asked.method !== method) return route.fallback();
        const turn = given.push({ id: asked.request_id }) - 1;
        const response = await route.fetch();
        given[turn].answer = await response.text();
        if (turn || !dropped) await route.fulfill({ response }).catch(() => {});
      });
      return given;
    };
    const askAgain = async given => {
      await becomes(() => given.length, 1);
      await page.evaluate(() => { location.href = "/nothing"; });
      await becomes(() => given.length, 2);
      await pause(300);
    };
    const same = async given => {
      await becomes(() => given.every(({ answer }) => answer), true);
      assert.equal(given.length, 2);
      assert.deepEqual(given[0], given[1]);
    };
    const poured = async () => (await tables(date)).water_log[0].amount_ml;

    // Only slow: another program writes, so the host still works on the first.
    const diary = new DatabaseSync(join(fixture, "diary", "diary.sqlite3"));
    const water = await listen("addWater");
    diary.exec("BEGIN IMMEDIATE");
    await tab.button("+250 ml").click();
    await askAgain(water);
    assert.deepEqual(water.map(({ answer }) => answer), [undefined, undefined]);
    diary.exec("ROLLBACK");
    await same(water);
    assert.equal(await poured(), 250);

    const food = await listen("createCustomFood");
    await page.keyboard.press("/");
    await tab.button("Create custom food").click();
    for (const [field, text] of [["name", "Slow cereal"], ["srv-name", "scoop"], ["srv-weight", "40"], ["n-1008", "400"]]) {
      await page.locator("#cf-" + field).fill(text);
    }
    diary.exec("BEGIN IMMEDIATE");
    await tab.button("Save & add to diary").click();
    await askAgain(food);
    assert.deepEqual(food.map(({ answer }) => answer), [undefined, undefined]);
    diary.exec("ROLLBACK");
    await page.getByRole("dialog").waitFor({ state: "detached" });
    await same(food);
    const foods = diary.prepare("SELECT count(*) AS count FROM foods WHERE description = 'Slow cereal'").get();
    assert.equal(foods.count, 1);
    assert.equal((await tables(date)).diary_entries.length, 1);
    diary.close();

    // Refused, as another program wrote something newer.
    const note = await listen("saveNote", true);
    await draft(tab, "Mine");
    await (await client())("saveNote", date, "Written elsewhere");
    await tab.button("Save").click();
    await askAgain(note);
    await tab.button("Retry").waitFor();
    await same(note);
    const { changed, error } = JSON.parse(note[1].answer).value;
    assert.equal(changed, true);
    assert.equal(await savedNote(date), "Written elsewhere");
    // Told once. The other box asked whether to leave.
    assert.equal(tab.alerts.splice(0).filter(text => text === error).length, 1);
    await tab.button("Cancel").click();

    // Saved by a host that has been restarted since. The diary itself knows it.
    const later = await listen("addWater", true);
    await tab.button("+250 ml").click();
    await becomes(poured, 500);
    await stopHost("SIGTERM");
    await startHost();
    await page.evaluate(() => { location.href = "/nothing"; });
    // The page looks for changes now and then. If that finds the new host first,
    // the save is asked for again only once the key has been accepted.
    await tab.gate.waitFor();
    await tab.unlock();
    await becomes(() => later.length > 1 && later.at(-1).answer?.includes('"value"'), true);
    assert(later.every(({ id }) => id === later[0].id));
    assert.equal(await poured(), 500);
    assert.deepEqual(tab.alerts, []);
  },
  async "leaving: a note, a weight and a meal time are all saved"() {
    let date = 31;
    const ways = {
      "to another page": tab => tab.page.goto(origin + "/LICENSE"),
      "by closing it": tab => tab.page.close({ runBeforeUnload: true }),
    };
    const lost = [];
    for (const [way, go] of Object.entries(ways)) for (const before of [undefined, silent]) {
      // Firefox can stop the scripts of a tab that closes. On a computer it
      // asks first, and by then all has been sent.
      if (engine === firefox && way === "by closing it" && before) continue;
      const at = day(date++);
      const tab = await open(at, false, {}, before);
      await threeEdits(tab, "Half a sentence");
      assert.deepEqual(await threeSaved(at), [undefined, undefined, undefined]);
      await go(tab);
      await becomes(() => threeSaved(at), ["Half a sentence", 68.4, "12:34"]).catch(async () => {
        lost.push(way + (before ? " without asking: " : ": ") + JSON.stringify(await threeSaved(at)));
      });
    }
    assert(!lost.length, lost.join("\n"));
  },
  async "leaving: a long note leaves room for the short fields"() {
    const date = day(35);
    const old = "\u5b57".repeat(10000);
    await (await client())("saveNote", date, old);
    const tab = await open(date, false, {}, silent);
    await threeEdits(tab, "\u6f22".repeat(10000), tab.page.locator("button", { hasText: old.slice(0, 50) }));
    await tab.page.goto(origin + "/LICENSE");
    await becomes(async () => (await threeSaved(date)).slice(1), [68.4, "12:34"]);
    console.log("     the long note itself was " + (await savedNote(date) === old ? "lost" : "saved"));
  },
  async "leaving: what another program wrote stays"() {
    for (const [at, before] of [[36, undefined], [37, silent]]) {
      const date = day(at);
      const tab = await open(date, false, {}, before);
      await draft(tab, "Mine");
      await (await client())("saveNote", date, "Written elsewhere");
      await tab.page.goto(origin + "/LICENSE");
      await pause(1000);
      assert.equal(await savedNote(date), "Written elsewhere");
    }
  },
  async "update: open pages move to the new version unless text would be lost"() {
    const next = join(fixture, "next");
    cpSync(assets, next, { recursive: true });
    appendFileSync(join(next, "sync.js"), "\n// The next version.\n");
    const script = tab => tab.page.evaluate(() => document.querySelector("script[src$='/sync.js']").src);
    const idle = await open(day(21));
    const busy = await open(day(22));
    const old = await script(idle);
    assert.equal(await script(busy), old);
    await draft(busy, "Typed during the update");
    await stopHost("SIGTERM");
    await startHost(next);
    for (const tab of [idle, busy]) {
      await tab.page.evaluate(() => { void window.__TAURI__.core.invoke("local", { method: "dataVersion", args: [] }); });
      await tab.gate.waitFor();
      await tab.unlock();
    }
    await idle.page.waitForFunction(() => !window.samePage && document.querySelector("main h1") && !document.querySelector("#nt-unlock"));
    assert.notEqual(await script(idle), old);
    await pause(2500);
    assert(await busy.same(), "the page with a draft was loaded again");
    assert.equal(await noteField(busy.page).inputValue(), "Typed during the update");
    await busy.button("Save").click();
    await noteField(busy.page).waitFor({ state: "detached" });
    assert.equal(await savedNote(day(22)), "Typed during the update");
    await stopHost("SIGTERM");
    await startHost();
  },
  async "concurrency: sixteen sign-ins writing at once lose nothing"() {
    const date = day(12);
    const clients = await Promise.all(Array.from({ length: 15 }, client));
    const refused = [];
    const started = Date.now();
    // On a slow disk one can wait its full time and be refused. It has saved
    // nothing then, so trying again must not make a second one.
    const save = async (call, ...what) => {
      for (;;) {
        try { return await call.once(randomUUID(), ...what); }
        catch (error) {
          refused.push(error.message);
          if (error.message !== "database is locked" || refused.length > 18) throw error;
        }
      }
    };
    await Promise.all(clients.map(async (call, n) => {
      for (let i = 0; i < 12; i++) {
        await save(call, "addActivity", { date, name: "Synthetic " + n + "/" + i, kcal: i + 1, included: true });
        await save(call, "addWater", date, 10);
      }
    }));
    const saved = await tables(date);
    console.log("     360 writes from 15 sessions in " + (Date.now() - started) + " ms, " + refused.length + " refused");
    assert.equal(saved.activity_entries.length, 180);
    assert.equal(saved.water_log[0].amount_ml, 1800);
  },
  async "kill: every save is there once after SIGKILL and a repeat"() {
    const date = day(13);
    let total = 0;
    let unanswered = 0;
    for (let round = 0; round < 6; round++) {
      const clients = await Promise.all(Array.from({ length: 4 }, client));
      const acknowledged = [];
      const sent = [];
      const writers = clients.map(async (call, n) => {
        for (let i = 0; ; i++) {
          const name = ["Kill", round, n, i].join("-");
          const save = [randomUUID(), "addActivity", { date, name, kcal: 1, included: true }];
          sent.push(save);
          try { await call.once(...save); } catch { return; }
          acknowledged.push(name);
        }
      });
      await pause(120 + round * 70);
      for (let i = 0; i < 400 && acknowledged.length < 4; i++) await pause(25); // On a slow disk.
      await stopHost("SIGKILL");
      await Promise.all(writers);
      await startHost();
      const names = async () => (await tables(date)).activity_entries.map(row => row.name)
        .filter(name => name.startsWith("Kill-" + round)).sort();
      const present = new Set(await names());
      assert.deepEqual(acknowledged.filter(name => !present.has(name)), [], "acknowledged but missing");
      const again = await client();
      for (const save of sent) await again.once(...save);
      assert.deepEqual(await names(), sent.map(save => save[2].name).sort(), "each save once");
      total += acknowledged.length;
      unanswered += sent.length - acknowledged.length;
    }
    assert(total > 20 && unanswered > 5, "too few writes to mean anything: " + total + " and " + unanswered);
    console.log("     " + total + " acknowledged and " + unanswered + " unanswered writes, each there once after 6 kills");
  },
  async "aborted: a request cut off half-way changes nothing"() {
    const date = day(14);
    const { session } = await (await post("unlock", secret)).json();
    const body = JSON.stringify({ method: "addWater", args: [date, 250] });
    const head = "POST /api/request HTTP/1.1\r\nHost: 127.0.0.1:" + port + "\r\nOrigin: " + origin +
      "\r\nAuthorization: Bearer " + session + "\r\nContent-Type: application/json\r\nContent-Length: " + body.length + "\r\n\r\n";
    const send = async text => {
      const socket = connect(port, "127.0.0.1");
      await once(socket, "connect");
      await new Promise(done => socket.write(text, done));
      await pause(50);
      socket.destroy();
    };
    const poured = async () => (await tables(date)).water_log[0]?.amount_ml ?? 0;
    await send(head + body.slice(0, -12));
    await pause(400);
    assert.equal(await poured(), 0);
    // A complete request is applied even when nobody waits for the reply.
    await send(head + body);
    await becomes(poured, 250);
  },
};

let failed = 0;
let ran = 0;
// A mistake in one case must not hide the others.
process.on("unhandledRejection", error => {
  failed++;
  console.log("FAIL outside a case\n     " + String(error?.message ?? error).split("\n")[0]);
});
try {
  await startHost();
  for (const [name, test] of Object.entries(cases)) {
    if (process.env.ONLY && !name.includes(process.env.ONLY)) continue;
    ran++;
    try {
      browser = await launch();
      await within(test(), 90000, "the case did not finish in 90 seconds");
      console.log("ok   " + name);
    } catch (error) {
      failed++;
      const lines = String(error.stack).match(/edits\.mjs:\d+/g) ?? [];
      console.log("FAIL " + name + "\n     " + [...String(error.message).split("\n").slice(0, 5), lines.join(" ")].join("\n     "));
      if (host.exitCode !== null || host.signalCode !== null) await startHost();
    }
    await within(browser.close(), 10000, "").catch(() => console.log("     (the browser did not close)"));
  }
} finally {
  await stopHost("SIGTERM");
  rmSync(fixture, { recursive: true });
}
assert(ran, "No case matches ONLY.");
console.log(failed ? failed + " web edit check(s) failed." : "Lost replies, restarts, expiry, updates, kills and concurrent writes passed.");
process.exitCode = failed ? 1 : 0;
