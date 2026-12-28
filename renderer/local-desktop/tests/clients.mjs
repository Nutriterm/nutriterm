// A desktop window next to another program on the same diary: the terminal
// app, a second window or a sync. The window reads the diary again when it
// gains focus, so the interesting moments are between the two.
import { strict as assert } from "node:assert";
import { openDiary, run, until } from "./bridge.mjs";

const diary = await openDiary();
const { page, invoke, other, tables, visit, button } = diary;
const day = number => "2031-02-" + String(number).padStart(2, "0");
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
const dialog = page.getByRole("dialog");
const nutrients = { 1008: 100 };
const add = (call, date, name, meal = "Lunch") => call("createCustomFood", {
  date, meal, serving_qty: 1, serving_name: "cup", serving_weight_g: 100, description: name, nutrients,
});
const names = async date => {
  const { tables: rows, catalog } = await invoke("day", date);
  return rows.diary_entries.map(row => row.meal + ": " + catalog[row.food_id].description).sort();
};
const water = async date => (await tables(date)).water_log[0]?.amount_ml ?? 0;
// Clicking an inactive window focuses it and presses the button at once.
const clickFromAnotherWindow = name => page.evaluate(label => {
  window.dispatchEvent(new Event("focus"));
  [...document.querySelectorAll("button")].find(el => el.getAttribute("aria-label") === label).click();
}, name);

const cases = {
  async "side by side: a pour in the terminal, then a click on +250 here"() {
    const date = day(1);
    await visit(date);
    await button("+250 ml").waitFor();
    await other("addWater", date, 500);
    await clickFromAnotherWindow("+250 ml");
    await until(() => water(date), 750);
  },
  async "side by side: the other program's change appears on focus"() {
    const date = day(2);
    await visit(date);
    await add(other, date, "Synthetic from the terminal");
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await page.getByText("Synthetic from the terminal").first().waitFor();
  },
  async "side by side: the other program's change appears without a click"() {
    const date = day(3);
    await visit(date);
    await add(other, date, "Synthetic unseen");
    await page.getByText("Synthetic unseen").first().waitFor({ timeout: 5000 });
  },
  async "deleting a meal only removes the foods it counted"() {
    const date = day(4);
    await add(invoke, date, "Synthetic seen");
    await visit(date);
    await button("Delete meal Lunch").click();
    await add(other, date, "Synthetic unseen");
    await button("Delete meal + 1 entry").click();
    await pause(500);
    assert((await names(date)).some(name => name.endsWith("Synthetic unseen")),
      "a food added after the question was deleted too");
  },
  async "clearing a day only removes what was on screen"() {
    const date = day(5);
    await add(invoke, date, "Synthetic seen");
    await visit(date);
    await button("Day actions").click();
    await button("Clear day").click();
    await add(other, date, "Synthetic unseen");
    await dialog.getByRole("button", { name: "Clear day", exact: true }).click();
    await pause(500);
    assert((await names(date)).some(name => name.endsWith("Synthetic unseen")),
      "a food added after the question was deleted too");
  },
  async "ordering foods here keeps a move made elsewhere"() {
    const date = day(6);
    for (const name of ["Synthetic a", "Synthetic b", "Synthetic c"]) await add(invoke, date, name);
    await visit(date);
    const entry = (await tables(date)).diary_entries[0];
    await other("moveDiaryEntry", entry.id, "Dinner");
    await button("Move Synthetic c").press("Alt+ArrowUp");
    await pause(500);
    assert((await names(date)).includes("Dinner: Synthetic a"), (await names(date)).join(", "));
  },
  async "an entry deleted elsewhere can't be changed, and says so"() {
    const date = day(7);
    await add(invoke, date, "Synthetic gone");
    await visit(date);
    await page.locator("[data-entry]").first().click();
    await page.getByLabel("Quantity").fill("3");
    await other("deleteDiaryEntry", (await tables(date)).diary_entries[0].id);
    const before = diary.alerts.length;
    await button("Save").click();
    await until(() => diary.alerts.length > before, true, "no message");
    assert.deepEqual(await names(date), []);
    await button("Cancel").click(); // Unsaved text would hold up the next page.
  },
  async "adding to a meal renamed elsewhere is refused, and says so"() {
    const date = "2031-04-10"; // "Repeat" lists the last 30 days only.
    await add(invoke, date, "Synthetic first");
    await visit(date);
    await page.getByRole("button", { name: "Add food to Lunch" }).first().click();
    await other("renameDailyMeal", { date, oldName: "Lunch", newName: "Brunch" });
    await page.locator('button[aria-label^="Repeat "]').first().click();
    const message = dialog.getByRole("alert").first();
    await message.waitFor();
    console.log("     it said: " + await message.innerText());
    assert.deepEqual(await names(date), ["Brunch: Synthetic first"]);
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "detached" });
  },
  async "undo refuses to overwrite a newer change"() {
    const date = day(9);
    await add(invoke, date, "Synthetic undone");
    await visit(date);
    const { id } = (await tables(date)).diary_entries[0];
    await page.getByRole("button", { name: /^Amount of Synthetic undone/ }).click();
    await page.keyboard.type("2");
    await page.keyboard.press("Enter");
    await until(async () => (await tables(date)).diary_entries[0].serving_qty, 2);
    await page.locator('button[title="Undo · serving"]:enabled').waitFor();
    await other("updateDiaryEntryServing", { id, serving_qty: 5, gram_weight: 500 });
    // Unless the window has noticed by now, and offers no undo any more.
    const offered = await page.evaluate(() => {
      const undo = document.querySelector('button[title="Undo · serving"]');
      undo?.click();
      return Boolean(undo);
    });
    await pause(500);
    assert.equal((await tables(date)).diary_entries[0].serving_qty, 5);
    assert(!offered || await page.getByRole("alert").count(), "no message");
  },
  async "long write elsewhere: an edit is kept and its failure shown"() {
    const date = day(10);
    await visit(date);
    await invoke("fixture:lock");
    const field = page.getByLabel("Weight in kilograms");
    const started = Date.now();
    await field.fill("70");
    await field.press("Enter");
    await page.getByRole("button", { name: "Unsaved · Retry" }).waitFor({ timeout: 40000 });
    console.log("     the failure showed after " + Math.round((Date.now() - started) / 100) / 10 + " s: " + diary.alerts.at(-1));
    assert.equal(await field.inputValue(), "70");
    await invoke("fixture:unlock");
    await page.getByRole("button", { name: "Unsaved · Retry" }).click();
    await until(async () => (await tables(date)).weight_log.find(row => row.date === date)?.weight, 70);
  },
  // The default template only applies near the real date, which the fixed
  // clock of the other cases is years away from.
  async "default template: fills today once, and not again after clearing"() {
    const now = new Date();
    const date = [now.getFullYear(), String(now.getMonth() + 1).padStart(2, "0"), String(now.getDate()).padStart(2, "0")].join("-");
    const real = await openDiary({ now: now.toISOString() });
    try {
      await real.invoke("createCustomFood", { date: "2020-01-01", meal: "Lunch", serving_qty: 1, serving_name: "cup",
        serving_weight_g: 100, description: "Synthetic usual", nutrients });
      await real.invoke("kitchenTemplate", { date: "2020-01-01", name: "Synthetic usual day", meal: null });
      const [template] = (await real.invoke("kitchenIndex", date)).templates;
      await real.invoke("kitchenDefault", { id: template.id });
      await real.visit(date);
      await real.page.getByText("Synthetic usual").first().waitFor();
      await real.page.reload();
      await real.page.getByText("Synthetic usual").first().waitFor();
      assert.equal((await real.tables(date)).diary_entries.length, 1);
      await real.button("Day actions").click();
      await real.button("Clear day").click();
      await real.page.getByRole("dialog").getByRole("button", { name: "Clear day", exact: true }).click();
      await real.page.getByText("Synthetic usual").first().waitFor({ state: "detached" });
      await real.page.reload();
      await real.page.locator("main h1").first().waitFor();
      assert.equal((await real.tables(date)).diary_entries.length, 0);
    } finally {
      await real.close();
    }
  },
  async "long write elsewhere: today's diary still opens"() {
    const now = new Date();
    const real = await openDiary({ now: now.toISOString() });
    try {
      await real.visit("2020-01-01");
      await real.invoke("fixture:lock");
      const started = Date.now();
      await real.page.goto("https://local.test/index.html?tab=diary");
      await real.page.locator("main h1:text-is('Diary'), main [role=alert]").first().waitFor({ timeout: 60000 });
      const waited = Date.now() - started;
      const failed = await real.page.locator("main [role=alert]").count();
      await real.invoke("fixture:unlock");
      assert(!failed && waited < 3000, "after " + Math.round(waited / 100) / 10 + " s: " +
        (failed ? await real.page.locator("main [role=alert]").innerText() : "opened"));
    } finally {
      await real.close();
    }
  },
  async "long write elsewhere: other days can still be read"() {
    const date = day(11);
    await visit(date);
    await invoke("fixture:lock");
    try {
      await button("+250 ml").click();
      const started = Date.now();
      await button("Previous day").click();
      await page.waitForFunction(() => !document.querySelector("main [inert]") && location.search.includes("02-10"), null, { timeout: 40000 });
      const waited = Date.now() - started;
      assert(waited < 2000, "the day before took " + Math.round(waited / 100) / 10 + " s, behind the blocked write");
    } finally {
      await invoke("fixture:unlock");
    }
  },
};

try {
  const failed = await run(cases);
  if (diary.errors.length) console.log("Page errors:\n" + diary.errors.join("\n"));
  console.log(failed ? failed + " client check(s) failed." : "Two programs on one diary passed.");
  process.exitCode = failed ? 1 : 0;
} finally {
  await diary.close();
}
