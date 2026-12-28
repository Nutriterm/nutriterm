// What happens to an edit that meets another program, a slow or failed write,
// or a user who moves on before saving. Every case checks the SQLite diary.
import { strict as assert } from "node:assert";
import { openDiary, run, until } from "./bridge.mjs";

const diary = await openDiary();
const { page, invoke, other, tables, visit, button } = diary;
const day = number => "2031-04-" + String(number).padStart(2, "0");
const later = "2031-05-02";
const weightField = page.getByLabel("Weight in kilograms");
const noteField = page.getByRole("textbox", { name: "Daily note" });
const more = button("+250 ml");
const slider = page.getByRole("slider", { name: "Water consumed" });
const heading = name => page.getByRole("heading", { level: 1, name, exact: true }).waitFor();
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
const log = (date, name, grams, meal = "Lunch") => invoke("createCustomFood", {
  date, meal, serving_qty: 1, serving_name: "cup", serving_weight_g: grams,
  description: name, nutrients: { 1008: 100 },
});
const refresh = () => page.evaluate(() => window.dispatchEvent(new Event("nutriterm-refresh")));
const water = async date => (await tables(date)).water_log[0]?.amount_ml ?? 0;
const weight = async date => (await tables(date)).weight_log.find(row => row.date === date)?.weight ?? null;
const note = async date => (await tables(date)).daily_notes[0]?.note ?? null;
const sleep = async date => (await tables(date)).sleep_log[0]?.hours ?? null;
const first = async date => (await tables(date)).diary_entries[0];
const meals = async date => (await tables(date)).daily_meals.map(row => row.meal_name);
const target = async (id, key) => (await tables(day(20))).nutrient_targets
  .find(row => row.nutrient_id === id)?.[key] ?? null;
const badNumber = "72e";
// Leave with the keyboard, as nothing blurs the focused field first.
async function leave() {
  await page.keyboard.press("Control+2");
  await heading("Nutrients");
  await pause(250);
}
const close = () => page.evaluate(() => window.dispatchEvent(new Event("nutriterm-close-profile")));
const guarded = () => page.evaluate(() => window.profilePending === true);
const focused = field => field.evaluate(el => el === document.activeElement);
const sent = method => diary.operations.filter(name => name === method).length;
// With the mouse, as a row that is still being added may not take it.
async function press(control) {
  await control.scrollIntoViewIfNeeded();
  const { x, y, width, height } = await control.boundingBox();
  assert(y >= 0 && y + height <= await page.evaluate(() => innerHeight), "out of view");
  await page.mouse.click(x + width / 2, y + height / 2);
}

const cases = {
  // Water
  async "water: two quick pours both count"() {
    const date = day(1);
    await visit(date);
    await diary.hold("addWater");
    await more.click();
    await diary.held("addWater");
    // A button that waits for the first save would lose the second click.
    await more.evaluate(el => el.click());
    await diary.release("addWater");
    await until(() => water(date), 500);
  },
  async "water: a pour adds to one logged by another program"() {
    const date = day(2);
    await visit(date);
    await other("addWater", date, 750);
    await more.click();
    await until(() => water(date), 1000);
  },
  async "water: an arrow step adds to a total changed by another program"() {
    const date = day(3);
    await visit(date);
    await other("addWater", date, 400);
    await slider.press("ArrowRight");
    await until(() => water(date), 450);
  },
  async "water: a failed pour is shown and can be retried"() {
    const date = day(4);
    await visit(date);
    await diary.fail("addWater");
    await more.click();
    const retry = page.getByRole("button", { name: /^Unsaved · Retry/ });
    await retry.waitFor();
    assert.equal(await water(date), 0);
    await retry.click();
    await until(() => water(date), 250);
    await retry.waitFor({ state: "detached" });
  },

  // Notes
  async "note: text changed elsewhere is not replaced silently"() {
    const date = day(5);
    await invoke("saveNote", date, "Morning");
    await visit(date);
    await button("Morning").click();
    await noteField.fill("Morning and evening");
    await other("saveNote", date, "Written on the phone");
    const before = diary.alerts.length;
    await button("Save").click();
    await pause(400);
    assert(await note(date) === "Written on the phone" || diary.alerts.length > before,
      "the other note was replaced by " + JSON.stringify(await note(date)) + " without a word");
  },
  async "note: a refresh keeps the text being typed"() {
    const date = day(6);
    await visit(date);
    await button("Add note").click();
    await noteField.fill("Half a sentence");
    await other("logSleep", date, 7);
    await refresh();
    await page.getByText("7h", { exact: true }).waitFor();
    assert.equal(await noteField.inputValue(), "Half a sentence");
  },
  async "note: finishing an import or food download keeps the text being typed"() {
    const date = day(25);
    await visit(date);
    await button("Add note").click();
    await noteField.fill("Half a sentence");
    await page.evaluate(() => window.dispatchEvent(new Event("diary-refresh")));
    await pause(500);
    const kept = await noteField.count() ? await noteField.inputValue() : await note(date);
    assert.equal(kept, "Half a sentence");
  },
  async "note: a draft survives a change of day"() {
    const date = day(7);
    await visit(date);
    await button("Add note").click();
    await noteField.fill("Unfinished");
    await button("Next day").click();
    await page.waitForFunction(d => location.search.includes(d), day(8));
    await pause(300);
    await button("Previous day").click();
    await page.waitForFunction(d => location.search.includes(d), date);
    await pause(300);
    const kept = await noteField.count() ? await noteField.inputValue() : await note(date);
    assert.equal(kept, "Unfinished");
  },
  async "note: a failed save keeps the text and offers a retry"() {
    const date = day(8);
    await visit(date);
    await button("Add note").click();
    await noteField.fill("Keep me");
    await diary.fail("saveNote");
    await button("Save").click();
    await button("Retry").waitFor();
    assert.equal(await noteField.inputValue(), "Keep me");
    await button("Retry").click();
    await until(() => note(date), "Keep me");
  },
  async "note: a day that can't be read after a save is read again, then said"() {
    await visit(day(28));
    const notice = page.getByRole("alert").filter({ hasText: "Couldn’t open your diary" });
    const before = sent("day");
    await diary.fail("day");
    await button("Add note").click();
    await noteField.fill("First");
    await button("Save").click();
    await until(() => sent("day") > before, true, "the day wasn't read again");
    assert.equal(await notice.count(), 0);
    await diary.fail("day", 99);
    await button("First").click();
    await noteField.fill("Second");
    await button("Save").click();
    await notice.waitFor();
    await diary.fail("day", 0);
    await notice.getByRole("button", { name: "Retry" }).click();
    await notice.waitFor({ state: "detached" });
    await button("Second").waitFor();
  },
  async "note: a save without an answer is reported once"() {
    await visit(day(29));
    await button("Add note").click();
    await noteField.fill("Keep me");
    // As in a browser whose web host is gone.
    await page.evaluate(() => {
      const { core } = window.__TAURI__, { invoke } = core;
      window.nutritermWeb = true;
      window.asked = [];
      core.invoke = async (command, call) => {
        if (command !== "local") return invoke(command, call);
        window.asked.push(call.method);
        throw Object.assign(Error("No answer"), { unanswered: true });
      };
    });
    await button("Save").click();
    await page.waitForFunction(() => window.asked.filter(method => method === "day").length === 2);
    await pause(100);
    assert.equal(await button("Retry").count(), 1);
    assert.equal(await noteField.inputValue(), "Keep me");
    await button("Cancel").click();
  },

  async "note: a save nobody answers says so, but not behind the key prompt"() {
    await visit(day(29));
    await button("Add note").click();
    await noteField.fill("Keep me");
    await page.evaluate(() => {
      const { core } = window.__TAURI__, { invoke } = core, { setInterval } = window;
      window.setInterval = (tick, ms) => setInterval(tick, ms / 100); // 25 s in a quarter.
      window.nutritermWeb = window.nutritermLocked = true;
      core.invoke = (command, call) => command === "local" ? new Promise(() => {}) : invoke(command, call);
    });
    const before = diary.alerts.length;
    await button("Save").click();
    await pause(600);
    assert.equal(diary.alerts.length, before, "it gave up while locked");
    await page.evaluate(() => { window.nutritermLocked = false; });
    await until(() => diary.alerts.length, before + 1);
    assert.equal(diary.alerts.at(-1), "Couldn’t reach this diary. Check the web host.");
    await button("Retry").waitFor();
    assert.equal(await noteField.inputValue(), "Keep me");
    await button("Cancel").click();
  },

  // Weight, body fat and sleep
  async "weight: the last of two quick values wins"() {
    const date = day(9);
    await visit(date);
    await diary.hold("logWeight");
    await weightField.fill("71");
    await weightField.press("Enter");
    await diary.held("logWeight");
    await weightField.fill("72");
    await weightField.press("Enter");
    await pause(200);
    await diary.release("logWeight");
    await pause(400);
    await until(() => weight(date), 72);
  },
  async "weight: changing it back during a slow write wins"() {
    const date = day(10);
    await invoke("logWeight", { date, weight: 70 });
    await visit(date);
    await diary.hold("logWeight");
    await weightField.fill("71");
    await weightField.press("Enter");
    await diary.held("logWeight");
    await weightField.fill("70.0");
    await weightField.press("Enter");
    await pause(200);
    await diary.release("logWeight");
    await pause(400);
    await until(() => weight(date), 70);
  },
  async "weight: text that is not a number never clears the day"() {
    const date = day(11);
    await invoke("logWeight", { date, weight: 70 });
    await visit(date);
    await weightField.click();
    await weightField.press("ControlOrMeta+a");
    await page.keyboard.type(badNumber);
    await page.keyboard.press("Enter");
    await pause(400);
    assert.equal(await weight(date), 70);
  },
  async "weight: a decimal comma is not a number ten times larger, or nothing"() {
    const date = day(11);
    await invoke("logWeight", { date, weight: 70 });
    await visit(date);
    await weightField.click();
    await weightField.press("ControlOrMeta+a");
    await page.keyboard.type("72,5");
    const shown = await weightField.inputValue();
    await page.keyboard.press("Enter");
    await pause(400);
    const saved = await weight(date);
    assert(saved === 72.5 || saved === 70, "72,5 was read as " + JSON.stringify(shown) + " and saved as " + saved);
  },
  async "amount: a decimal comma means the same inline and in the entry editor"() {
    const date = day(10);
    await invoke("createCustomFood", { date, meal: "Lunch", serving_qty: 1, serving_name: "cup",
      serving_weight_g: 100, description: "Synthetic comma", nutrients: { 1008: 100 } });
    const amount = async () => {
      const { tables: rows, catalog } = await invoke("day", date);
      return rows.diary_entries.find(row => catalog[row.food_id].description === "Synthetic comma").serving_qty;
    };
    await visit(date);
    await page.getByRole("button", { name: /^Amount of Synthetic comma/ }).click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type("1,5");
    await page.keyboard.press("Enter");
    await until(amount, 1.5);
    await invoke("updateDiaryEntryServing", { id: (await tables(date)).diary_entries
      .find(row => row.serving_qty === 1.5).id, serving_qty: 1, gram_weight: 100 });
    await visit(date);
    await page.locator("[data-entry]").filter({ hasText: "Synthetic comma" }).first().click();
    const field = page.getByLabel("Quantity");
    await field.click();
    await field.press("ControlOrMeta+a");
    await page.keyboard.type("1,5");
    const shown = await field.inputValue();
    await button("Save").click();
    await pause(500);
    const saved = await amount();
    assert(saved === 1.5 || saved === 1, "1,5 was read as " + JSON.stringify(shown) + " and saved as " + saved);
  },
  async "weight: a keyboard shortcut saves the value being typed"() {
    const date = day(12);
    await visit(date);
    await weightField.click();
    await page.keyboard.type("68.5");
    await leave();
    assert.equal(await weight(date), 68.5);
  },
  async "weight: clicking another view saves the value being typed"() {
    const date = day(13);
    await visit(date);
    await weightField.click();
    await page.keyboard.type("67");
    await page.getByRole("link", { name: "Nutrients" }).first().click();
    await heading("Nutrients");
    await until(() => weight(date), 67);
  },
  async "weight: Back saves the value being typed"() {
    const date = day(14);
    await visit(day(15));
    await button("Previous day").click();
    await page.waitForFunction(d => location.search.includes(d), date);
    await pause(200);
    await weightField.click();
    await page.keyboard.type("64");
    // The day stays until its weight is saved, however slow the disk is.
    await diary.hold("logWeight");
    await page.goBack();
    await diary.held("logWeight");
    await pause(300);
    assert.equal(await weightField.inputValue(), "64");
    await diary.release("logWeight");
    await page.waitForFunction(() => document.querySelector('[aria-label="Weight in kilograms"]')?.value === "");
    assert.deepEqual([await weight(date), await weight(day(15))], [64, null]);
  },
  async "weight: a failed save on the way out is noticed"() {
    const date = day(15);
    await visit(date);
    await weightField.click();
    await page.keyboard.type("63");
    await diary.fail("logWeight", 2); // Leaving the field asks once, the link again.
    await page.getByRole("link", { name: "Nutrients" }).first().click();
    await pause(500);
    assert(diary.alerts.at(-1)?.includes("Diary busy"), "no message");
    // The typed value should still be there to retry.
    assert.equal(await weightField.count() ? await weightField.inputValue() : "gone", "63");
  },
  async "sleep: a keyboard shortcut saves the value being typed"() {
    const date = day(12);
    await visit(date);
    await button("Sleep: change").click();
    await page.keyboard.type("730");
    await leave();
    assert.equal(await sleep(date), 7.5);
  },

  // Water target, amounts and meal names
  async "water target: a keyboard shortcut saves the value being typed"() {
    await visit(day(12));
    await page.getByTitle("Click to change daily water goal").click();
    await page.keyboard.type("3.2");
    await leave();
    assert.equal((await invoke("day", day(12))).settings.water_target_ml, "3200");
  },
  async "amount: a keyboard shortcut saves the value being typed"() {
    const date = day(16);
    await log(date, "Shortcut soup", 200);
    await visit(date);
    await page.getByRole("button", { name: /^Amount of Shortcut soup/ }).click();
    await page.keyboard.type("2");
    await leave();
    assert.equal((await first(date)).serving_qty, 2);
  },
  async "meal name: a keyboard shortcut saves the rename being typed"() {
    const date = day(16);
    await visit(date);
    await button("Rename Lunch").click();
    await page.keyboard.type("Brunch");
    await leave();
    assert((await meals(date)).includes("Brunch"), (await meals(date)).join());
  },
  async "meal name: a keyboard shortcut saves the new meal being typed"() {
    const date = day(16);
    await visit(date);
    await button("+ New meal").click();
    await page.keyboard.type("Late snack");
    await leave();
    assert((await meals(date)).includes("Late snack"), (await meals(date)).join());
  },
  async "meal name: a rename that fails on the way out keeps the view and the text"() {
    const date = day(28);
    await visit(date);
    await button("Rename Lunch").click();
    const field = page.locator("input:focus");
    await page.keyboard.type("Brunch");
    await diary.hold("renameDailyMeal");
    await page.keyboard.press("Enter");
    await diary.held("renameDailyMeal");
    await page.keyboard.press("Control+2");
    await pause(100);
    await diary.release("renameDailyMeal", "Diary busy");
    await page.getByText("Diary busy").waitFor();
    assert.equal(await field.inputValue(), "Brunch");
    assert(!page.url().includes("tab=nutrients"), "the diary was left behind");
    await field.press("Enter");
    await button("Rename Brunch").waitFor();
    await until(async () => (await meals(date)).includes("Brunch"), true);
  },
  async "meal time: a time set elsewhere is replaced only when saved again"() {
    const date = day(28), clock = page.getByLabel("Meal time", { exact: true });
    const time = async () => (await tables(date)).daily_meals.find(row => row.meal_name === "Dinner").meal_time;
    await visit(date);
    await button("Set time for Dinner").click();
    await clock.fill("18:30");
    await other("setDailyMealTime", date, "Dinner", "19:15");
    await button("Save time").click();
    await page.getByText("Changed elsewhere. Save again to replace.").waitFor();
    assert.equal(await time(), "19:15");
    assert.equal(await clock.inputValue(), "18:30");
    await button("Save time").click();
    await clock.waitFor({ state: "detached" });
    assert.equal(await time(), "18:30");
  },
  async "amount: a change made elsewhere is not replaced silently"() {
    const date = day(17);
    await log(date, "Stale stew", 200);
    await visit(date);
    const { id } = await first(date);
    await page.getByRole("button", { name: /^Amount of Stale stew/ }).click();
    await other("updateDiaryEntryServing", { id, serving_qty: 3, gram_weight: 600 });
    await page.keyboard.type("2");
    await page.keyboard.press("Enter");
    await pause(400);
    assert(await page.getByRole("alert").count() || (await first(date)).serving_qty === 3,
      "3 cups became " + (await first(date)).serving_qty + " without a word");
  },
  async "entry editor: moving with a stale amount keeps the newer one"() {
    const date = day(18);
    await log(date, "Moved stew", 200);
    await visit(date);
    const { id } = await first(date);
    await page.locator(`[data-entry="${id}"]`).click();
    await page.getByLabel("Quantity").fill("4");
    await other("updateDiaryEntryServing", { id, serving_qty: 250, gram_weight: 250, serving_unit: "g" });
    const before = diary.alerts.length;
    await button("Dinner").click();
    await pause(400);
    const saved = await first(date);
    assert(saved.gram_weight === 250 || diary.alerts.length > before,
      "250 g became " + saved.gram_weight + " g without a word");
  },
  async "amount: the new value never flashes back to the old one"() {
    const date = day(19);
    await log(date, "Steady stew", 200);
    await visit(date);
    await page.getByRole("button", { name: /^Amount of Steady stew/ }).click();
    await page.evaluate(() => {
      window.seen = [];
      const look = () => {
        const button = document.querySelector('button[aria-label^="Amount of Steady stew"]:not([hidden])');
        if (button) window.seen.push(button.innerText);
        requestAnimationFrame(look);
      };
      look();
    });
    await page.keyboard.type("2");
    await page.keyboard.press("Enter");
    await page.getByRole("button", { name: /^Amount of Steady stew: 2 / }).waitFor();
    const seen = [...new Set(await page.evaluate(() => window.seen))];
    assert(seen.every(text => text.startsWith("2 ")), "painted " + seen.join(" then "));
  },
  async "amount: a second change made while the first is saved is kept"() {
    const date = day(27);
    await log(date, "Quick stew", 200);
    await visit(date);
    const saved = async () => (await first(date)).serving_qty;
    // The first with Enter, the other by leaving.
    for (const [now, next, done] of [[2, 3, () => page.keyboard.press("Enter")], [4, 5, leave]]) {
      await diary.hold("updateDiaryEntryServing");
      for (const [amount, save] of [[now, () => page.keyboard.press("Enter")], [next, null]]) {
        await page.getByRole("button", { name: /^Amount of Quick stew/ }).click();
        await page.keyboard.type(String(amount));
        await save?.();
        await diary.held("updateDiaryEntryServing");
      }
      const left = done();
      await pause(100);
      await diary.release("updateDiaryEntryServing");
      await left;
      await until(saved, next);
    }
  },

  // A second change right after the first must not meet it as somebody else's.
  // Held here, the page still shows what it read before the first was saved.
  // A click made then isn't lost: it opens the editor on the new value.
  async "twice in a row: a meal time"() {
    const date = day(29), clock = page.getByLabel("Meal time", { exact: true });
    const time = async () => (await tables(date)).daily_meals.find(row => row.meal_name === "Breakfast").meal_time;
    await visit(date);
    await button("Set time for Breakfast").click();
    await clock.fill("07:30");
    await diary.hold("day");
    await button("Save time").click();
    await diary.held("day");
    await button("Set time for Breakfast").click();
    await pause(100);
    assert.equal(await clock.count(), 0, "it opens on the time before");
    await diary.release("day");
    assert.equal(await clock.inputValue(), "07:30");
    await clock.fill("08:00");
    await button("Save time").click();
    await clock.waitFor({ state: "detached" });
    assert.equal(await time(), "08:00");
  },
  async "twice in a row: an activity"() {
    const date = day(29), name = page.getByLabel("Activity name");
    await invoke("addActivity", { date, name: "First walk", kcal: 90, included: true });
    await visit(date);
    await button("Edit activity First walk").click();
    await name.fill("Second walk");
    await diary.hold("day");
    await button("Save activity").click();
    await diary.held("day");
    await button("Edit activity First walk").click();
    await pause(100);
    assert.equal(await name.count(), 0, "it opens on the activity before");
    await diary.release("day");
    assert.equal(await name.inputValue(), "Second walk");
    await name.fill("Third walk");
    await button("Save activity").click();
    await name.waitFor({ state: "detached" });
    assert.deepEqual((await tables(date)).activity_entries.map(row => row.name), ["Third walk"]);
  },
  async "twice in a row: sleep"() {
    const date = day(29), hours = page.getByLabel("Sleep, hours");
    await visit(date);
    await button("Sleep: change").click();
    await hours.fill("7:30");
    await diary.hold("day");
    await page.keyboard.press("Enter");
    await diary.held("day");
    await button("Sleep: change").click();
    await pause(100);
    assert.equal(await hours.count(), 0, "it opens on the sleep before");
    await diary.release("day");
    assert.equal(await hours.inputValue(), "7");
    await hours.fill("8:15");
    await page.keyboard.press("Enter");
    await until(() => sleep(date), 8.25);
  },
  async "twice in a row: a food clicked while it moves to another meal"() {
    const date = "2031-05-01", quantity = page.getByLabel("Quantity");
    await log(date, "Hurried stew", 200);
    await visit(date);
    const row = page.locator("[data-entry]").filter({ hasText: "Hurried stew" });
    await row.click();
    await quantity.fill("2");
    await diary.hold("moveDiaryEntry");
    await page.getByRole("dialog").getByRole("button", { name: "Dinner", exact: true }).click();
    await diary.held("moveDiaryEntry");
    await page.keyboard.press("Escape");
    await quantity.waitFor({ state: "detached" });
    await row.click();
    await pause(100);
    assert.equal(await quantity.count(), 0, "it opens on the food before");
    await diary.release("moveDiaryEntry");
    assert.equal(await quantity.inputValue(), "2");
    await quantity.fill("3");
    await button("Save").click();
    await quantity.waitFor({ state: "detached" });
    const { meal, serving_qty } = await first(date);
    assert.deepEqual([meal, serving_qty], ["Dinner", 3]);
  },
  async "twice in a row: a food moved to another meal"() {
    const date = day(29), quantity = page.getByLabel("Quantity");
    await log(date, "Moving stew", 200);
    await visit(date);
    const row = page.locator("[data-entry]").filter({ hasText: "Moving stew" });
    await row.click();
    await quantity.fill("2");
    await diary.hold("moveDiaryEntry");
    await page.getByRole("dialog").getByRole("button", { name: "Dinner", exact: true }).click();
    await diary.held("moveDiaryEntry");
    await page.keyboard.press("Escape");
    await quantity.waitFor({ state: "detached" });
    await row.click();
    await pause(100);
    assert.equal(await quantity.count(), 0, "it opens on the food before");
    await diary.hold("day");
    await diary.release("moveDiaryEntry");
    await diary.held("day");
    await row.click();
    assert.equal(await quantity.inputValue(), "2");
    await quantity.fill("3");
    await button("Save").click();
    await quantity.waitFor({ state: "detached" });
    const { meal, serving_qty } = await first(date);
    assert.deepEqual([meal, serving_qty], ["Dinner", 3]);
    await diary.release("day");
  },
  async "twice in a row: a target, with its dialog closed in between"() {
    await invoke("updateNutrientTarget", { nutrient_id: "1162", rda: 120, ul: 1500 });
    await visit(day(20), "nutrients");
    const field = page.getByLabel(/^Daily target for Vitamin C/);
    await button("Edit targets").click();
    await page.getByRole("textbox", { name: "Filter nutrients" }).fill("Vitamin C");
    await field.fill("130");
    await diary.hold("day");
    await field.press("Enter");
    await diary.held("day");
    await field.press("Escape");
    await field.waitFor({ state: "detached" });
    await button("Edit targets").click();
    await pause(100);
    assert.equal(await field.count(), 0, "it opens on the target before");
    await diary.release("day");
    await field.fill("140");
    await field.press("Enter");
    await until(() => target(1162, "rda"), 140);
  },
  async "waiting click: the next click or key drops it"() {
    const clock = page.getByLabel("Meal time", { exact: true });
    await visit(later);
    for (const [time, meanwhile] of [["07:30", () => page.keyboard.press("Tab")], ["08:00", () => button("Day actions").click()]]) {
      await button(/^(Set|Change) time for Breakfast/).click();
      await clock.fill(time);
      await diary.hold("day");
      await button("Save time").click();
      await diary.held("day");
      await button(/^(Set|Change) time for Breakfast/).click();
      await meanwhile();
      await diary.release("day");
      await button("Change time for Breakfast, " + time).waitFor();
      await pause(100);
      assert.equal(await clock.count(), 0, "it opens over what was done since");
    }
  },
  async "waiting click: an editor doesn't wait for somebody else's save"() {
    const clock = page.getByLabel("Meal time", { exact: true });
    await visit(later);
    await diary.hold("addWater");
    await more.click();
    await diary.held("addWater");
    await button("Set time for Lunch").click();
    await pause(100);
    const opened = await clock.count();
    await diary.release("addWater");
    assert.equal(opened, 1);
  },
  async "asked right after a save: deleting a meal"() {
    await log(later, "Own stew", 200);
    await visit(later);
    await page.getByRole("button", { name: /^Amount of Own stew/ }).click();
    await page.keyboard.type("2");
    await diary.hold("day");
    await page.keyboard.press("Enter");
    await diary.held("day");
    await button("Delete meal Lunch").click();
    await pause(100);
    assert.equal(await page.getByRole("dialog").count(), 0, "it asks about the meal before");
    await diary.release("day");
    await button("Delete meal + 1 entry").click();
    await until(async () => (await tables(later)).diary_entries.length, 0);
  },
  async "asked right after a save: clearing the day"() {
    const dialog = page.getByRole("dialog");
    await log(later, "Own soup", 200, "Dinner");
    await visit(later);
    await page.getByRole("button", { name: /^Amount of Own soup/ }).click();
    await page.keyboard.type("2");
    await diary.hold("updateDiaryEntryServing");
    await page.keyboard.press("Enter");
    await diary.held("updateDiaryEntryServing");
    await button("Day actions").click();
    await button("Clear day").click();
    await pause(100);
    assert.equal(await dialog.count(), 0, "it asks about the day before");
    await diary.release("updateDiaryEntryServing");
    await dialog.getByRole("button", { name: "Clear day", exact: true }).click();
    await until(async () => (await tables(later)).diary_entries.length, 0);
  },
  async "asked right after a save: replacing the day with a template"() {
    await log(later, "Own salad", 200, "Dinner");
    await invoke("kitchenTemplate", { date: later, name: "Own day", meal: null });
    await visit(later);
    await page.getByRole("button", { name: /^Amount of Own salad/ }).click();
    await page.keyboard.type("2");
    await diary.hold("day");
    await page.keyboard.press("Enter");
    await diary.held("day");
    await button("Library").click();
    await button("Templates").click();
    await page.getByRole("button", { name: /^Own day/ }).click();
    await button("Replace day").click();
    await pause(100);
    assert.equal(await button("Replace all foods").count(), 0, "it asks about the day before");
    await diary.release("day");
    await button("Replace all foods").click();
    await until(async () => (await tables(later)).diary_entries.map(row => row.gram_weight).join(), "200");
  },
  async "asked right after a save: it asks even if that save fails"() {
    await visit(later);
    await button("Add note").click();
    await noteField.fill("Not saved");
    await diary.hold("saveNote");
    await button("Save").click();
    await diary.held("saveNote");
    await button("Day actions").click();
    await button("Clear day").click();
    await pause(100);
    assert.equal(await page.getByRole("dialog").count(), 0);
    await diary.release("saveNote", "Diary busy");
    await page.getByRole("dialog").getByRole("button", { name: "Clear day", exact: true }).waitFor();
  },

  // Targets and profile
  async "targets: tabbing on from a saved field keeps the next one usable"() {
    await visit(day(20), "nutrients");
    await button("Edit targets").click();
    await page.getByRole("textbox", { name: "Filter nutrients" }).fill("Vitamin C");
    await page.getByLabel(/^Daily target for Vitamin C/).fill("120");
    await page.keyboard.press("Tab");
    await page.keyboard.type("15");
    await until(() => target(1162, "rda"), 120);
    await pause(400);
    await page.keyboard.type("00");
    assert.equal(await page.getByLabel(/^Upper limit for Vitamin C/).inputValue(), "1500");
  },
  async "targets: text that is not a number never clears a target"() {
    await invoke("updateNutrientTarget", { nutrient_id: "1162", rda: 120, ul: 1500 });
    await visit(day(20), "nutrients");
    await button("Edit targets").click();
    await page.getByRole("textbox", { name: "Filter nutrients" }).fill("Vitamin C");
    await page.getByLabel(/^Upper limit for Vitamin C/).click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type(badNumber);
    await page.keyboard.press("Tab");
    await pause(400);
    assert.equal(await target(1162, "ul"), 1500);
  },
  async "targets: Escape in a field drops the typed value"() {
    await invoke("updateNutrientTarget", { nutrient_id: "1162", rda: 120, ul: 1500 });
    await visit(day(20), "nutrients");
    await button("Edit targets").click();
    await page.getByRole("textbox", { name: "Filter nutrients" }).fill("Vitamin C");
    await page.getByLabel(/^Upper limit for Vitamin C/).fill("1600");
    await page.keyboard.press("Escape");
    await page.getByRole("dialog").waitFor({ state: "detached" });
    await pause(900); // Longer than typing waits before it saves.
    assert.equal(await target(1162, "ul"), 1500);
    assert(!await guarded(), "the dropped text still counts as unsaved");
  },
  async "targets: a number is short until its field has the focus, and leaving it saves nothing"() {
    const exact = 25.666666666666668;
    await invoke("updateNutrientTarget", { nutrient_id: "1258", rda: exact, ul: 0.0042 });
    await visit(day(20), "nutrients");
    await button("Edit targets").click();
    await page.getByRole("textbox", { name: "Filter nutrients" }).fill("Saturated");
    const rda = page.getByLabel(/^Daily target for Saturated/), ul = page.getByLabel(/^Upper limit for Saturated/);
    assert.deepEqual([await rda.inputValue(), await ul.inputValue()], ["25.67", "0.0042"]);
    const before = sent("updateNutrientTarget");
    await rda.focus();
    assert.equal(await rda.inputValue(), String(exact));
    await page.keyboard.press("Enter");
    await page.keyboard.press("Tab");
    await until(() => rda.inputValue(), "25.67");
    await page.keyboard.press("Shift+Tab");
    await button("Done").click();
    await page.getByRole("dialog").waitFor({ state: "detached" });
    await pause(400);
    assert.equal(sent("updateNutrientTarget"), before, "it saved a number nobody typed");
    assert.equal(await target(1258, "rda"), exact);
    // Tab selects all of it, so that typing replaces it.
    await button("Edit targets").click();
    await ul.focus();
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.type("20.125");
    await page.keyboard.press("Enter");
    await until(() => target(1258, "rda"), 20.125);
    await ul.focus();
    await until(() => rda.inputValue(), "20.13");
    await invoke("updateNutrientTarget", { nutrient_id: "1258", rda: null, ul: null });
  },
  async "targets: one that didn't save stays in the list until it is"() {
    await invoke("updateNutrientTarget", { nutrient_id: "1162", rda: 120, ul: 1500 });
    await visit(day(20), "nutrients");
    await button("Edit targets").click();
    const dialog = page.getByRole("dialog", { name: "Custom Nutrient Targets" });
    const filter = page.getByRole("textbox", { name: "Filter nutrients" });
    const field = page.getByLabel(/^Daily target for Vitamin C/);
    await diary.fail("updateNutrientTarget");
    await field.fill("130");
    await filter.focus();
    await dialog.getByText("Vitamin C didn’t save.").waitFor();
    await dialog.getByText("1 unsaved change", { exact: true }).waitFor();
    await filter.fill("Iron");
    await page.getByLabel("Nutrient group").selectOption("Minerals");
    await page.getByLabel(/^Daily target for Iron/).waitFor();
    assert.equal(await field.inputValue(), "130");
    assert.equal(await target(1162, "rda"), 120);
    await button("Retry").click();
    await until(() => target(1162, "rda"), 130);
    await field.waitFor({ state: "detached" });
    assert.equal(await dialog.getByText(/unsaved change/).count(), 0);
    assert.equal(await page.getByLabel(/^Daily target for/).count(), 1);
  },
  async "targets: Edited shows the changed ones, and a reset one until it is asked for again"() {
    await invoke("resetAllNutrientTargets");
    for (const nutrient_id of ["1162", "1089"]) await invoke("updateNutrientTarget", { nutrient_id, rda: 77 });
    await visit(day(20), "nutrients");
    await button("Edit targets").click();
    const rows = page.getByLabel(/^Daily target for/), edited = page.getByRole("button", { name: /^Edited/ });
    const names = () => rows.evaluateAll(all => all.map(el => el.ariaLabel.replace("Daily target for ", "")).join());
    const all = await rows.count();
    await until(() => edited.innerText(), "Edited 2");
    await edited.click();
    assert.equal(await edited.getAttribute("aria-pressed"), "true");
    assert.equal(await names(), "Vitamin C (mg),Iron (mg)");
    await button("Reset Vitamin C to defaults").click();
    await until(() => target(1162, "rda"), null);
    await until(() => edited.innerText(), "Edited 1");
    assert.equal(await names(), "Vitamin C (mg),Iron (mg)", "the row went away under the pointer");
    await edited.click();
    assert.equal(await rows.count(), all);
    await edited.click();
    assert.equal(await names(), "Iron (mg)");
    await page.getByLabel("Nutrient group").selectOption("Vitamins");
    await page.getByText("No edited targets here").waitFor();
    await button("Clear filters").click();
    assert.equal(await rows.count(), all);
    await button("Reset Iron to defaults").click();
    await until(() => target(1089, "rda"), null);
  },
  async "profile: a calorie target that can't be read keeps the saved one"() {
    const date = day(20);
    await invoke("updateProfile", {
      editedFields: ["activity_level", "calorie_target"],
      age: 40, sex: "female", height_cm: 170, activity_level: "custom", calorie_target: 2100,
      protein_pct: 30, carbs_pct: 40, fat_pct: 30, nutrition_mode: "macros",
      additional_activity_kcal: 120, weight_goal_kg_per_week: 0, tef_enabled: false,
    });
    await visit(date, "profile");
    await page.locator("#profile-calorie-target").click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type(badNumber);
    await page.keyboard.press("Tab");
    await pause(900);
    assert.equal((await tables(date)).user_profiles[0].calorie_target, 2100);
  },
  async "profile: one field saved here keeps another changed elsewhere"() {
    const date = day(20);
    await visit(date, "profile");
    const before = (await tables(date)).user_profiles[0];
    await other("updateProfile", { ...before, editedFields: ["height_cm"], height_cm: 181 });
    await page.locator("#profile-age").fill("41");
    await page.keyboard.press("Enter");
    await until(async () => (await tables(date)).user_profiles[0].age, 41);
    assert.equal((await tables(date)).user_profiles[0].height_cm, 181);
  },
  async "profile: a field that goes below zero gets a keyboard with a minus"() {
    await visit(day(20), "profile");
    const keyboard = id => page.locator(id).getAttribute("inputmode");
    assert.equal(await keyboard("#profile-rate"), "text");
    assert.equal(await keyboard("#profile-extra-kcal"), "text");
    assert.equal(await keyboard("#profile-age"), "decimal");
  },
  async "profile: guided setup says what is wrong at the field, and closes without losing an answer"() {
    const date = day(20);
    await visit(date, "profile");
    const guide = page.getByRole("dialog", { name: "Guided Setup" });
    const age = guide.getByLabel("Age"), opener = button("Guided setup");
    await opener.click();
    assert.equal(await page.locator("#profile-age").count(), 1, "the page behind has the same fields");
    await age.fill("400");
    await button("Continue").click();
    await guide.getByText("Step 1 of 5").waitFor();
    const message = guide.locator("p").filter({ hasText: "Enter your age in whole years" });
    const [field, said] = [await age.boundingBox(), await message.boundingBox()];
    assert(said.y >= field.y + field.height && said.y < field.y + field.height + 20, "the message isn't under the field");
    assert.match(await guide.getByRole("alert").innerText(), /^Not saved/);
    assert.equal((await tables(date)).user_profiles[0].age, 41);
    await button("Discard changes").click();
    assert.equal(await age.inputValue(), "41");
    await age.fill("42");
    await button("Continue").click();
    await guide.getByText("Step 2 of 5").waitFor();
    // The next step's fields don't keep what this one's held.
    assert.equal(await guide.getByLabel("Additional activity kcal").inputValue(), "120");
    await guide.getByLabel("Calorie target").fill("2200");
    await page.keyboard.press("Escape");
    await guide.waitFor({ state: "detached" });
    assert(await focused(opener), "focus is lost");
    await until(async () => (await tables(date)).user_profiles[0].calorie_target, 2200);
    assert.equal((await tables(date)).user_profiles[0].age, 42);
    assert.equal(await page.locator("#profile-calorie-target").inputValue(), "2200");
  },
  async "profile: Recommended shows the grams the diary counts to"() {
    const date = day(20);
    await visit(date, "profile");
    await button("Recommended").click();
    await until(async () => (await tables(date)).user_profiles[0].nutrition_mode, "recommended");
    const grams = page.locator("[data-profile-energy] dd").first();
    await until(() => grams.innerText(), "46 g"); // For a woman. A man gets 56.
    await visit(date);
    assert.match(await page.getByTitle(/Edit protein target/).innerText(), /\/ 46g$/);
    await visit(date, "profile");
    await button("Macros").click();
    await until(async () => (await tables(date)).user_profiles[0].nutrition_mode, "macros");
  },
  async "profile: measurement dates picked in a calendar, which opens over the page"() {
    await invoke("logWeight", { date: day(1), weight: 70 });
    await invoke("logWeight", { date: day(2), weight: 71 });
    await visit(day(20), "profile");
    const range = page.getByLabel("Period");
    await range.selectOption({ label: "Custom" });
    await page.getByLabel("From").fill(day(1));
    await button("Open end calendar").click();
    const calendar = page.getByRole("dialog");
    const box = await calendar.boundingBox();
    const middle = await page.evaluate(() => innerWidth / 2);
    assert(Math.abs(box.x + box.width / 2 - middle) < 12, "the calendar is inside the card");
    await page.keyboard.press("Escape");
    await calendar.waitFor({ state: "detached" });
    await button("Open end calendar").click();
    await button("Choose " + day(2)).click();
    await button("Apply").click();
    const shown = page.locator("[data-profile-measurements] output");
    await until(() => shown.innerText(), "Apr 1 – Apr 2, 2031 · 2 days");
    assert(await focused(range), "focus is lost");
    await visit(day(20), "profile");
    await until(() => shown.innerText(), "Apr 1 – Apr 2, 2031 · 2 days", "the dates were forgotten");
    await button("Reset").click();
    assert.equal(await range.inputValue(), "90");
  },
  async "charts: fetched once the first page is painted, and Profile waits for that"() {
    await invoke("logWeight", { date: day(1), weight: 70 });
    await invoke("logWeight", { date: day(2), weight: 71 });
    const asked = [];
    let title;
    await page.route("**/charts.js", async route => {
      title ??= await page.locator("main h1").innerText();
      await new Promise(go => asked.push(go));
      await route.fallback();
    });
    await visit(day(20));
    await until(() => asked.length, 1);
    assert.equal(title, "Diary", "asked for before the day was there");
    // Profile is only shown once they are here, so nothing moves afterwards.
    const shown = page.evaluate(() => new Promise(resolve => {
      const heights = [];
      let ready;
      (function look() {
        const main = document.querySelector("main");
        if (main?.querySelector("h1")?.innerText.trim() === "Profile") {
          ready ??= Boolean(window.nutritermCharts);
          heights.push(main.scrollHeight);
          if (document.querySelector(".recharts-line-curve")) return resolve({ ready, heights });
        }
        requestAnimationFrame(look);
      })();
    }));
    await page.getByRole("link", { name: "Profile" }).first().click();
    await page.getByText("Loading…", { exact: true }).waitFor();
    await pause(300);
    asked[0]();
    const { ready, heights } = await shown;
    assert(ready, "Profile was shown before its charts were loaded");
    assert.equal(new Set(heights).size, 1, "Profile moved: " + heights);
    assert.equal(await page.locator('script[src$="charts.js"]').count(), 1, "fetched twice");
    await page.unroute("**/charts.js");
  },
  async "charts: an early fetch that fails says nothing, and Profile fetches them again"() {
    await invoke("logWeight", { date: day(1), weight: 70 });
    await invoke("logWeight", { date: day(2), weight: 71 });
    let asked = 0;
    await page.route("**/charts.js", route => ++asked === 1 ? route.abort() : route.fallback());
    const failed = page.waitForEvent("requestfailed", request => request.url().endsWith("/charts.js"));
    await visit(day(20));
    await failed;
    await pause(300);
    assert.equal(await page.getByRole("alert").count(), 0);
    await heading("Diary");
    await page.getByRole("link", { name: "Profile" }).first().click();
    await page.locator(".recharts-line-curve").first().waitFor({ state: "attached" });
    assert.equal(asked, 2);
    await page.unroute("**/charts.js");
  },

  // Leaving the app
  async "closing the window waits for a note draft"() {
    await visit(day(21));
    await button("Add note").click();
    await noteField.fill("Closing");
    assert(await guarded(), "the shell was not told about the draft");
  },
  async "closing the window saves the weight being typed"() {
    await visit(day(21));
    await weightField.click();
    await page.keyboard.type("66");
    assert(await guarded(), "the shell was not told about the typed value");
    await close();
    await page.waitForFunction(() => window.closedAfterSave);
    assert.equal(await weight(day(21)), 66);
  },
  async "closing the window waits for a write in progress"() {
    await visit(day(22));
    await diary.hold("addWater");
    await more.click();
    await diary.held("addWater");
    assert(await guarded(), "the shell was not told about the write");
    await diary.release("addWater");
  },
  // Only a browser can take the page away before the first save is answered.
  async "leaving the desktop app's page saves in turn, and hides nothing"() {
    const date = "2031-05-03";
    await visit(date);
    await page.route("**/nothing", route => route.fulfill({ status: 204 }));
    await button("Add note").click();
    await noteField.fill("Typed first");
    await weightField.click();
    await page.keyboard.type("64");
    const waiting = () => page.evaluate(() => Object.keys(window.held).filter(name => window.held[name].length));
    await diary.hold("saveNote");
    await diary.hold("logWeight");
    await page.evaluate(() => { location.href = "/nothing"; });
    await until(async () => (await waiting()).length > 0, true);
    await page.evaluate(() => {
      window.dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true }));
      window.dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true }));
    });
    await pause(300);
    const [first, ...rest] = await waiting();
    assert.deepEqual(rest, [], "the second didn't wait for the first");
    assert(await weightField.isVisible());
    await diary.release(first);
    const second = first === "saveNote" ? "logWeight" : "saveNote";
    await diary.held(second);
    await diary.release(second);
    await until(() => weight(date), 64);
    await until(() => note(date), "Typed first");
  },
  async "closing the window again closes it without what can't be saved"() {
    await visit(day(21));
    await weightField.fill("66x");
    await button("Next day").focus();
    await close();
    await until(() => focused(weightField), true, "the field that kept it open isn't focused");
    await pause(600);
    assert.equal(await page.evaluate(() => window.closedAfterSave), undefined, "closed at the first attempt");
    await close();
    await page.waitForFunction(() => window.closedAfterSave);
    await pause(200); // The shell looks once more as the window goes.
    assert(!await guarded(), "the text given up holds the window again");
  },
  async "closing the window with a double click is one attempt"() {
    await visit(day(22));
    await weightField.fill("67x");
    await close();
    await pause(150);
    await close();
    await pause(300);
    assert.equal(await page.evaluate(() => window.closedAfterSave), undefined, "closed after an instant refusal");
    // The same with a save that is refused after the second click.
    await weightField.fill("67");
    await other("logWeight", { date: day(22), weight: 70 });
    await diary.hold("logWeight");
    await close();
    await diary.held("logWeight");
    await pause(600);
    await close();
    await diary.release("logWeight");
    await button("Unsaved · Retry").waitFor();
    await pause(300);
    assert.equal(await page.evaluate(() => window.closedAfterSave), undefined, "closed while saving");
    assert.equal(await weight(day(22)), 70);
    assert.equal(await weightField.inputValue(), "67");
    assert(await guarded(), "the shell was not told about the text that is left");
    await button("Unsaved · Retry").click();
    await until(() => weight(day(22)), 67);
  },
  async "closing the window asks again after more typing"() {
    await visit(day(21));
    await weightField.fill("66x");
    await close();
    await pause(600);
    await page.keyboard.type("y");
    await close();
    await pause(600);
    assert.equal(await page.evaluate(() => window.closedAfterSave), undefined, "closed on new text");
    assert.equal(await weightField.inputValue(), "66xy");
    await close();
    await page.waitForFunction(() => window.closedAfterSave);
  },

  // What keeps the user on a day or a view
  async "a refused change of view puts the cursor in the field"() {
    const date = day(26);
    await log(date, "Kept stew", 200);
    await visit(date);
    const amount = page.getByRole("textbox", { name: /^Amount of Kept stew/ });
    const liters = page.getByLabel("Daily water target in liters");
    const minutes = page.getByLabel("Sleep, minutes");
    const meal = page.getByPlaceholder("Meal name");
    const editors = {
      weight: [weightField, () => weightField.fill("70x"), async () => {
        await weightField.fill("");
        await weightField.press("Enter");
      }],
      // Its dialog covers the page, but the app can still be told to go.
      activity: [page.getByLabel("Energy (kcal)"), async () => {
        await button("+ Custom").click();
        await page.getByLabel("Activity name").fill("Walk");
      }, () => button("Cancel").click()],
      // Its field is disabled while the refused save finishes.
      "water target": [liters, async () => {
        await page.getByTitle("Click to change daily water goal").click();
        await diary.fail("setSetting", 2);
        await liters.fill("3.1");
      }, () => liters.press("Escape")],
      sleep: [minutes, async () => {
        await button("Sleep: change").click();
        await page.getByLabel("Sleep, hours").fill("7");
        await minutes.fill("75");
        await page.getByLabel("Sleep, hours").focus();
      }, () => minutes.press("Escape")],
      amount: [amount, async () => {
        await page.getByRole("button", { name: /^Amount of Kept stew/ }).click();
        await amount.fill("0");
      }, () => amount.press("Escape")],
      note: [noteField, async () => {
        await button("Add note").click();
        await diary.fail("saveNote");
        await noteField.fill("Kept note");
      }, () => button("Cancel").click()],
      "new meal": [meal, async () => {
        await button("+ New meal").click();
        await meal.fill("Lunch");
      }, () => meal.press("Escape")],
    };
    for (const [name, [field, type, undo]] of Object.entries(editors)) {
      await type();
      const trends = page.locator("a", { hasText: "Trends" }).first();
      if (name === "activity") await trends.evaluate(link => link.click());
      else await trends.click();
      await until(() => focused(field), true, name + " isn't focused");
      assert(await field.evaluate(el => {
        const { top, bottom } = el.getBoundingClientRect();
        return top >= 0 && bottom <= innerHeight;
      }), name + " is out of view");
      assert(!page.url().includes("tab=trends"), name + " was left behind");
      await undo();
      await until(guarded, false, name + " still counts as unsaved");
    }
  },
  async "a refused change of view goes to the profile field or target"() {
    await visit(day(20), "profile");
    await page.locator("#profile-age").fill("4x");
    await page.getByRole("link", { name: "Trends" }).first().click();
    await until(() => focused(page.locator("#profile-age")), true, "the age isn't focused");
    await button("Discard changes").click();
    await visit(day(20), "nutrients");
    await button("Edit targets").click();
    await page.getByRole("textbox", { name: "Filter nutrients" }).fill("Vitamin C");
    const limit = page.getByLabel(/^Upper limit for Vitamin C/);
    await limit.fill("15x");
    await button("Close").click();
    await until(() => focused(limit), true, "the limit isn't focused");
    await limit.fill("1500");
    await page.keyboard.press("Enter");
    await until(() => target(1162, "ul"), 1500);
  },

  async "search: starts on the key, and takes the keys pressed meanwhile as one"() {
    await log(day(20), "Turnip", 100);
    await visit(day(20));
    await button("+ Add food").first().click();
    const field = page.getByLabel("Search foods");
    await field.press("t");
    // Timers go off in turn, so a search that waits longer comes second.
    const first = page.evaluate(() => new Promise(resolve => {
      const { core } = window.__TAURI__, { invoke } = core;
      document.activeElement.addEventListener("input", () => setTimeout(() => {
        core.invoke = invoke;
        resolve("after a pause");
      }, 40), { once: true, capture: true });
      core.invoke = (command, call) => {
        if (call.method === "search") resolve("at once");
        return invoke(command, call);
      };
    }));
    await field.press("u");
    assert.equal(await first, "at once");
    await pause(300);
    const before = sent("search");
    await diary.hold("search");
    await field.press("r");
    await diary.held("search");
    for (const key of "nip") await field.press(key);
    await diary.release("search");
    await page.locator("[data-food-choice]").filter({ hasText: "Turnip" }).first().waitFor();
    assert.equal(sent("search") - before, 2);
  },

  // Rows shown before their save is answered
  async "a food changed, deleted or added shows at once, and goes back if that fails"() {
    const date = day(30);
    await log(day(20), "Soup to repeat", 100);
    await log(date, "Quick soup", 200);
    await visit(date);
    const foods = page.locator("[data-entry]");
    const total = async () => parseInt((await page.locator('[aria-label^="Daily energy, "]')
      .getAttribute("aria-label")).slice("Daily energy, ".length));
    const before = await total();
    assert(before > 0, "nothing to add up");
    async function refused(method, rows, added, act) {
      await diary.hold(method);
      await act();
      await diary.held(method);
      await until(() => foods.count(), rows, method + ": rows while it is saved");
      await until(async () => added(await total()), true, method + ": total while it is saved");
      await diary.release(method, "Diary busy");
      await until(() => foods.count(), 1, method + ": rows after it failed");
      await until(total, before, method + ": total after it failed");
      await page.keyboard.press("Escape");
      await page.getByRole("dialog").waitFor({ state: "detached" });
    }
    await refused("updateDiaryEntryServing", 1, kcal => kcal === before * 3, async () => {
      await page.getByRole("button", { name: /^Amount of Quick soup/ }).click();
      await page.keyboard.type("3");
      await page.keyboard.press("Enter");
    });
    await refused("deleteDiaryEntry", 0, kcal => kcal === 0, async () => {
      await foods.click();
      await page.getByRole("dialog").getByRole("button", { name: "Delete", exact: true }).click();
    });
    await refused("addDiaryEntry", 2, kcal => kcal > before, async () => {
      await button("+ Add food").first().click();
      await page.locator('button[aria-label^="Repeat "]').first().click();
    });
  },
  async "an activity just added can't be deleted before its save is answered"() {
    const date = day(26);
    await visit(date);
    await diary.hold("addActivity");
    await button("+ Custom").click();
    await page.getByLabel("Activity name").fill("Slow walk");
    await page.getByLabel("Energy (kcal)").fill("90");
    await button("Add to diary").click();
    await diary.held("addActivity");
    await page.keyboard.press("Escape");
    const row = page.locator('[data-diary-row^="activity:optimistic-"]');
    const before = [sent("deleteActivity"), diary.alerts.length];
    await press(row.locator('button[aria-label^="Delete"]'));
    await diary.release("addActivity"); // Saves go in turn, so a delete would follow now.
    await row.waitFor({ state: "detached" });
    await pause(300);
    assert.deepEqual([sent("deleteActivity"), diary.alerts.length], before);
    await button("Delete activity: Slow walk").click();
    await until(async () => (await tables(date)).activity_entries.length, 0);
  },
  async "a food just added takes no change before its save is answered"() {
    const date = day(26);
    await log(day(20), "Food to repeat", 100);
    await visit(date);
    await diary.hold("addDiaryEntry");
    await page.getByRole("button", { name: "Add food to Dinner" }).or(
      page.getByRole("button", { name: "Log first food in Dinner" })).first().click();
    await page.locator('button[aria-label^="Repeat "]').first().click();
    await diary.held("addDiaryEntry");
    const row = page.locator('[data-diary-row^="entry:new-"]');
    await row.waitFor();
    await page.keyboard.press("Escape"); // The search waits for the answer.
    await page.getByRole("dialog").waitFor({ state: "detached" });
    const before = [sent("updateDiaryEntryServing"), diary.alerts.length];
    await press(row.locator('button[aria-label^="Amount of"]'));
    await page.keyboard.type("2");
    await page.keyboard.press("Enter");
    await diary.release("addDiaryEntry");
    await row.waitFor({ state: "detached" });
    await pause(300);
    assert.deepEqual([sent("updateDiaryEntryServing"), diary.alerts.length], before);
    const added = (await tables(date)).diary_entries.find(entry => entry.meal === "Dinner");
    await page.locator(`[data-diary-row="entry:${added.id}"]`).getByRole("button", { name: /^Amount of/ }).click();
    await page.keyboard.type("2");
    await page.keyboard.press("Enter");
    await until(async () => (await tables(date)).diary_entries.find(entry => entry.id === added.id).serving_qty, 2);
  },

  // Units
  async "units: a new unit is saved when the number stays the same"() {
    const date = day(22);
    await log(date, "Buttered toast", 30);
    await visit(date);
    await page.locator("[data-entry]").filter({ hasText: "Buttered toast" }).click();
    await page.getByRole("button", { name: /^cup/ }).click();
    await page.getByRole("option", { name: "grams" }).click();
    await page.getByLabel("Quantity").fill("1");
    await button("Save").click();
    await until(async () => (await first(date)).gram_weight, 1);
  },

  // Midnight
  async "midnight: a day left open under another page doesn't take tomorrow's food"() {
    for (const [place, title] of [[2, "Nutrients"], [3, "Trends"], [4, "Profile"]]) {
      await page.clock.setFixedTime(new Date(day(25) + "T23:58:00-04:00"));
      await visit(day(25));
      await page.keyboard.press("Control+" + place);
      await heading(title);
      await page.clock.setFixedTime(new Date(day(26) + "T07:30:00-04:00"));
      await page.evaluate(() => window.dispatchEvent(new Event("focus")));
      await page.keyboard.press("Control+1");
      await page.waitForFunction(d => location.search.includes("tab=diary") && location.search.includes(d), day(26));
      // A past day someone picked is still there after a look at another page.
      await visit(day(20));
      await page.keyboard.press("Control+" + place);
      await heading(title);
      await page.evaluate(() => window.dispatchEvent(new Event("focus")));
      await page.keyboard.press("Control+1");
      await page.waitForFunction(d => location.search.includes("tab=diary") && location.search.includes(d), day(20));
    }
  },
  async "midnight: an edit in progress stays on its day"() {
    await page.clock.setFixedTime(new Date(day(23) + "T23:59:20-04:00"));
    await visit(day(23));
    await weightField.click();
    await page.keyboard.type("61");
    await page.clock.setFixedTime(new Date(day(24) + "T00:00:40-04:00"));
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await pause(150);
    assert.match(page.url(), new RegExp("date=" + day(23)));
    await page.keyboard.press("Enter");
    await until(() => weight(day(23)), 61);
    assert.equal(await weight(day(24)), null);
    await pause(200);
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await page.waitForFunction(d => location.search.includes(d), day(24));
  },
};

let failed = 1;
try {
  failed = await run(cases);
  if (diary.errors.length) console.log("Page errors:\n" + diary.errors.join("\n"));
} finally {
  await diary.close();
}
console.log(failed ? failed + " edit check(s) failed." : "Unsaved, slow, failed and concurrent edits passed.");
process.exitCode = failed ? 1 : 0;
