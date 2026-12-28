// Every diary control that writes and that smoke.mjs leaves out, driven in the
// production bundle and checked in the SQLite diary it wrote.
import { strict as assert } from "node:assert";
import { openDiary, run, today, until } from "./bridge.mjs";

const diary = await openDiary();
const { page, invoke, tables, visit, button } = diary;
const day = number => "2031-03-" + String(number).padStart(2, "0");
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
const dialog = page.getByRole("dialog");
const log = (date, name, grams, meal = "Lunch") => invoke("createCustomFood", {
  date, meal, serving_qty: 1, serving_name: "cup", serving_weight_g: grams,
  description: name, nutrients: { 1008: 100 },
});
const water = async date => (await tables(date)).water_log[0]?.amount_ml ?? 0;
const sleep = async date => (await tables(date)).sleep_log.find(row => row.date === date)?.hours ?? null;
const note = async date => (await tables(date)).daily_notes[0]?.note ?? null;
const activities = async date => (await tables(date)).activity_entries.map(row => row.name);
const foods = async date => {
  const { tables: rows, catalog } = await invoke("day", date);
  return rows.diary_entries.map(row => row.meal + ": " + catalog[row.food_id].description).sort();
};
const meals = async date => (await tables(date)).daily_meals.map(row => row.meal_name);
const setting = key => invoke("getSetting", key);
async function dayAction(name) {
  await button("Day actions").click();
  await button(name).click();
}
async function openEntry(name) {
  await page.locator("[data-entry]").filter({ hasText: name }).first().click();
  await page.getByLabel("Quantity").waitFor();
}

const cases = {
  async "water: plus, minus, arrow keys and the target"() {
    const date = day(1);
    await visit(date);
    await button("+250 ml").click();
    await until(() => water(date), 250);
    await button("+250 ml").click();
    await until(() => water(date), 500);
    await button("−250 ml").click();
    await until(() => water(date), 250);
    await page.getByRole("slider", { name: "Water consumed" }).press("ArrowRight");
    await until(() => water(date), 300);
    await page.getByTitle("Click to change daily water goal").click();
    await page.getByLabel("Daily water target in liters").fill("2.4");
    await page.keyboard.press("Enter");
    await until(() => setting("water_target_ml"), "2400");
    await page.getByTitle("Click to change daily water goal").filter({ hasText: "2.4 L" }).waitFor();
  },
  async "sleep: set, change and clear"() {
    const date = day(2);
    await visit(date);
    await button("Sleep: change").click();
    await page.getByLabel("Sleep, hours").fill("7");
    await page.getByLabel("Sleep, minutes").fill("30");
    await page.keyboard.press("Enter");
    await until(() => sleep(date), 7.5);
    await button("Sleep: change").click();
    await page.getByLabel("Sleep, hours").fill("8");
    await page.keyboard.press("Enter");
    await until(() => sleep(date), 8.5);
    await button("Sleep: change").click();
    await page.getByLabel("Sleep, hours").fill("");
    await page.getByLabel("Sleep, minutes").fill("");
    await page.keyboard.press("Enter");
    await until(() => sleep(date), null);
  },
  async "weight and body fat: set, then clear by emptying"() {
    const date = day(3);
    const read = async table => (await tables(date))[table].filter(row => row.date === date).length;
    await visit(date);
    for (const [label, table, value] of [["Weight in kilograms", "weight_log", "71.5"], ["Body fat percentage", "body_fat_log", "18.5"]]) {
      const field = page.getByLabel(label);
      await field.fill(value);
      await field.press("Enter");
      await until(() => read(table), 1);
      await page.locator('[data-unsaved]').waitFor({ state: "detached" });
      await field.fill("");
      await field.press("Enter");
      await until(() => read(table), 0);
    }
  },
  async "note: write, change, cancel and empty"() {
    const date = day(4);
    const field = page.getByRole("textbox", { name: "Daily note" });
    await visit(date);
    await button("Add note").click();
    await field.fill("First line\nSecond line");
    await button("Save").click();
    await until(() => note(date), "First line\nSecond line");
    await page.getByRole("button", { name: /^First line/ }).click();
    await field.fill("Changed");
    await button("Save").click();
    await until(() => note(date), "Changed");
    await button("Changed").click();
    await field.fill("Not kept");
    await button("Cancel").click();
    assert.equal(await note(date), "Changed");
    await button("Changed").click();
    await field.fill("");
    await button("Save").click();
    await button("Add note").waitFor();
    assert(!await note(date));
  },
  async "meals: add, rename, delete an empty one and one with food"() {
    const date = day(5);
    await visit(date);
    await button("+ New meal").click();
    await page.getByPlaceholder("Meal name").fill("Second breakfast");
    await page.keyboard.press("Enter");
    await until(async () => (await meals(date)).includes("Second breakfast"), true);
    await button("Rename Second breakfast").click();
    await page.locator("input[data-unsaved]").fill("Elevenses");
    await page.keyboard.press("Enter");
    await until(async () => (await meals(date)).includes("Elevenses"), true);
    assert(!(await meals(date)).includes("Second breakfast"));
    await log(date, "Synthetic toast", 40, "Elevenses");
    await log(date, "Synthetic soup", 300, "Dinner");
    await visit(date);
    await button("Delete meal Elevenses").click();
    await button("Cancel").click();
    assert.equal((await foods(date)).length, 2);
    await button("Delete meal Elevenses").click();
    await button("Delete meal + 1 entry").click();
    await until(() => foods(date), ["Dinner: Synthetic soup"]);
    assert(!(await meals(date)).includes("Elevenses"));
    await button("Delete meal Snacks").click();
    await dialog.getByRole("button", { name: "Delete meal", exact: true }).click();
    await until(async () => (await meals(date)).includes("Snacks"), false);
    assert.deepEqual(await foods(date), ["Dinner: Synthetic soup"]);
  },
  async "activities: custom, from the catalog and delete"() {
    const date = day(6);
    await visit(date);
    await button("+ Custom").click();
    await page.getByLabel("Activity name").fill("Synthetic walk");
    await page.getByLabel("Energy (kcal)").fill("90");
    await button("Add to diary").click();
    await until(() => activities(date), ["Synthetic walk"]);
    await button("Search activities").click();
    await page.getByLabel("Search activities").last().fill("running");
    const hit = dialog.getByRole("button", { name: /running/i }).first();
    await hit.click();
    await page.getByLabel("Duration (minutes)").fill("20");
    const kcal = Number.parseInt(await page.getByTestId("kcal-preview").innerText());
    await button("Add to diary").click();
    await until(async () => (await activities(date)).length, 2);
    const added = (await tables(date)).activity_entries.find(row => row.name !== "Synthetic walk");
    assert.equal(added.duration_minutes, 20);
    assert.equal(added.kcal, kcal, "the diary has another estimate than the one shown");
    await button("Delete activity: Synthetic walk").click();
    await until(() => activities(date), [added.name]);
  },
  async "activities: found with the keyboard, or added as one's own"() {
    const date = day(9), opener = button("Search activities");
    const catalog = await invoke("searchActivityCatalog", { limit: 1000 });
    assert.ok(catalog.some(row => row.category === "walking"), "the end of the catalog is cut off");
    await visit(date);
    await opener.click();
    await dialog.getByText(/^(Recent|\d+) activities$/).waitFor();
    if (await button("Browse all").count()) await button("Browse all").click();
    await dialog.getByText(catalog.length + " activities", { exact: true }).waitFor();
    await page.getByLabel("Activity category").selectOption("Cycling");
    const cycling = catalog.filter(row => row.category === "cycling");
    await dialog.getByText(cycling.length + " activities", { exact: true }).waitFor();
    assert.equal(await dialog.getByTestId("activity-results").getByRole("button").count(), cycling.length);
    const search = dialog.getByLabel("Search activities");
    await search.press("Enter");
    await page.getByRole("dialog", { name: cycling[0].name }).waitFor();
    assert.equal(await page.getByLabel("Duration (minutes)").evaluate(el => el === document.activeElement), true);
    await button("45 min").click();
    const kcal = Number.parseInt(await page.getByTestId("kcal-preview").innerText());
    await page.getByLabel("Duration (minutes)").press("Enter");
    await until(() => activities(date), [cycling[0].name]);
    const [ride] = (await tables(date)).activity_entries;
    assert.deepEqual([ride.duration_minutes, ride.kcal], [45, kcal]);
    await dialog.waitFor({ state: "detached" });
    assert.equal(await opener.evaluate(el => el === document.activeElement), true, "focus is lost");
    await opener.click();
    await dialog.getByText("Recent activities", { exact: true }).waitFor();
    await search.fill("Snow shovelling");
    await dialog.getByText("No matches for “Snow shovelling”").waitFor();
    await search.press("Enter");
    await page.getByLabel("Energy (kcal)").fill("180");
    await page.keyboard.press("Enter");
    await until(async () => (await activities(date)).toSorted(), [cycling[0].name, "Snow shovelling"].toSorted());
    const own = (await tables(date)).activity_entries.find(row => row.name === "Snow shovelling");
    assert.deepEqual([own.kcal, own.duration_minutes, own.activity_catalog_id], [180, null, null]);
  },
  async "entry editor: amount, unit, meal with an edit, delete"() {
    const date = day(7);
    await log(date, "Synthetic rice", 150);
    await log(date, "Synthetic beans", 90);
    const row = async name => {
      const { tables: rows, catalog } = await invoke("day", date);
      return rows.diary_entries.find(entry => catalog[entry.food_id].description === name);
    };
    await visit(date);
    await openEntry("Synthetic rice");
    await page.getByLabel("Quantity").fill("2");
    await button("Save").click();
    await until(async () => (await row("Synthetic rice")).gram_weight, 300);
    await page.getByLabel("Quantity").waitFor({ state: "detached" });
    await openEntry("Synthetic rice");
    await page.getByLabel("Quantity").fill("3");
    await dialog.getByRole("button", { name: "Dinner", exact: true }).click();
    await until(async () => (await row("Synthetic rice")).meal, "Dinner");
    assert.equal((await row("Synthetic rice")).gram_weight, 450, "moving dropped the edit");
    await page.getByLabel("Quantity").waitFor({ state: "detached" });
    await openEntry("Synthetic beans");
    await button("Delete").click();
    await until(() => foods(date), ["Dinner: Synthetic rice"]);
  },
  async "order: Alt+arrow moves a food within and between meals"() {
    const date = day(8);
    for (const name of ["Synthetic one", "Synthetic two"]) await log(date, name, 100);
    await visit(date);
    const order = async () => {
      const { tables: rows, catalog } = await invoke("day", date);
      return rows.diary_entries.toSorted((a, b) => a.meal.localeCompare(b.meal) || a.sort_order - b.sort_order)
        .map(row => row.meal + ": " + catalog[row.food_id].description);
    };
    await button("Move Synthetic two").press("Alt+ArrowUp");
    await until(order, ["Lunch: Synthetic two", "Lunch: Synthetic one"]);
    await page.locator('[aria-busy="false"]').first().waitFor();
    await button("Move Synthetic one").press("Alt+ArrowDown");
    await until(order, ["Dinner: Synthetic one", "Lunch: Synthetic two"]);
  },
  async "day: copy and clone from the day before, then clear"() {
    const from = day(10), date = day(11);
    await log(from, "Synthetic source", 100);
    await invoke("addActivity", { date: from, name: "Synthetic row", kcal: 50, included: true });
    await log(date, "Synthetic own", 100);
    await visit(date);
    await dayAction("Copy previous day");
    await until(() => foods(date), ["Lunch: Synthetic own", "Lunch: Synthetic source"]);
    await dayAction("Clone previous day (replace)");
    await button("Clone (replace)").click();
    await until(() => foods(date), ["Lunch: Synthetic source"]);
    assert.deepEqual(await activities(date), ["Synthetic row"]);
    await dialog.waitFor({ state: "detached" });
    await dayAction("Clear day");
    await dialog.getByRole("button", { name: "Clear day", exact: true }).click();
    await until(() => foods(date), []);
    assert.deepEqual(await activities(date), []);
    assert.deepEqual(await foods(from), ["Lunch: Synthetic source"], "the source day changed");
  },
  async "day: copy and clone an older day to today"() {
    const from = day(12);
    await log(from, "Synthetic older", 100);
    await log(today, "Synthetic now", 100);
    await visit(from);
    await dayAction("Copy this day to today");
    await page.waitForURL("**date=" + today + "**");
    await until(() => foods(today), ["Lunch: Synthetic now", "Lunch: Synthetic older"]);
    await visit(from);
    await dayAction("Clone this day to today (replace)");
    await button("Clone (replace)").click();
    await page.waitForURL("**date=" + today + "**");
    await until(() => foods(today), ["Lunch: Synthetic older"]);
  },
  async "library: edit and retire a food without touching logged ones"() {
    const date = day(14);
    await log(date, "Synthetic label", 100);
    await visit(date);
    await button("Library").click();
    await dialog.getByRole("button", { name: /Synthetic label/ }).click();
    await button("Edit").click();
    await page.getByLabel("Food name").fill("Synthetic label, corrected");
    await dialog.locator('input[name="1008"]').fill("250");
    await button("Save food").click();
    await dialog.getByText("Saved to your library.").waitFor();
    const { tables: rows, catalog } = await invoke("day", date);
    assert.equal(catalog[rows.diary_entries[0].food_id].nutrients["1008"], 100, "a logged food changed");
    await button("Retire").click();
    await button("Remove from library").click();
    await dialog.getByText("Removed from library.").waitFor();
    assert.equal((await invoke("search", "Synthetic label, corrected", 20)).length, 0);
    assert.equal((await foods(date)).length, 1);
  },
  async "templates: apply, replace a day, set the default and delete"() {
    const from = day(16), date = day(17);
    await log(from, "Synthetic lunch", 100);
    await log(from, "Synthetic dinner", 100, "Dinner");
    await visit(from);
    await button("Library").click();
    await button("Templates").click();
    await dialog.getByRole("button", { name: /Save meal or day/ }).click();
    await page.getByLabel("Template name").fill("Synthetic day");
    await button("Save template").click();
    await dialog.getByText("Template saved.").waitFor();
    await log(date, "Synthetic other", 100);
    await visit(date);
    const open = async () => {
      await button("Library").click();
      await button("Templates").click();
      await dialog.getByRole("button", { name: /Synthetic day/ }).click();
    };
    await open();
    await button("Add to diary").click();
    await until(async () => (await foods(date)).length, 3);
    await dialog.waitFor({ state: "detached" });
    await open();
    await button("Replace day").click();
    await button("Replace all foods").click();
    await until(() => foods(date), ["Dinner: Synthetic dinner", "Lunch: Synthetic lunch"]);
    await dialog.waitFor({ state: "detached" });
    await open();
    await button("Set as default").click();
    await dialog.getByText("Default saved.").waitFor();
    await dialog.getByRole("button", { name: /Synthetic day/ }).click();
    await button("Clear default").click();
    await dialog.getByText("Default cleared.").waitFor();
    await dialog.getByRole("button", { name: /Synthetic day/ }).click();
    await button("Delete").click();
    await button("Delete template").click();
    await dialog.getByText("Template deleted.").waitFor();
    assert.equal((await invoke("kitchenIndex", date)).templates.length, 0);
    assert.equal((await foods(date)).length, 2, "deleting a template changed the diary");
  },
  async "targets: an upper limit, then back to the default"() {
    await visit(day(20), "nutrients");
    await button("Edit targets").click();
    const limit = page.getByLabel(/^Upper limit for Vitamin C /);
    const row = async () => (await tables(day(20))).nutrient_targets.find(target => target.nutrient_id === 1162) ?? null;
    const before = await limit.inputValue();
    await limit.fill("1500");
    await limit.press("Enter");
    await until(async () => (await row())?.ul, 1500);
    await page.waitForFunction(() => document.querySelector('input[aria-label^="Upper limit for Vitamin C "]')?.hasAttribute("data-custom"));
    await limit.fill("");
    await limit.press("Enter");
    await until(async () => (await row())?.ul ?? null, null);
    await page.waitForFunction(value => document.querySelector('input[aria-label^="Upper limit for Vitamin C "]')?.value === value, before);
  },
  async "double clicks and held keys add one of each"() {
    const date = day(22);
    await visit(date);
    // Each button gets the second click before the first write is done.
    await button("+ Custom").click();
    await page.getByLabel("Activity name").fill("Synthetic double");
    await page.getByLabel("Energy (kcal)").fill("10");
    await button("Add to diary").dblclick();
    await until(async () => (await activities(date)).length > 0, true);
    await pause(300);
    assert.deepEqual(await activities(date), ["Synthetic double"]);
    await page.keyboard.press("/");
    await button("Quick entry").click();
    await page.getByLabel("Calories (kcal)").fill("120");
    await button("Add to diary").dblclick();
    await dialog.waitFor({ state: "detached" });
    await pause(300);
    assert.equal((await foods(date)).length, 1, "quick entry");
    await page.keyboard.press("/");
    await page.locator('button[aria-label^="Repeat "]').first().dblclick();
    await dialog.waitFor({ state: "detached" });
    await pause(300);
    assert.equal((await foods(date)).length, 2, "repeat");
    await page.keyboard.press("/");
    await page.getByLabel("Search foods").fill("banana");
    await page.locator("[data-food-choice]").first().click();
    await page.getByLabel("Quantity").waitFor();
    await button("Add to diary").dblclick();
    await dialog.waitFor({ state: "detached" });
    await pause(300);
    assert.equal((await foods(date)).length, 3, "search");
  },
};

try {
  const failed = await run(cases);
  assert.deepEqual(diary.errors, [], "page errors");
  console.log(failed ? failed + " action check(s) failed." : "Every other diary control wrote what it showed.");
  process.exitCode = failed ? 1 : 0;
} finally {
  await diary.close();
}
