// The page at phone width: what fits, and that nothing a computer offers is
// missing. Every change is checked in the SQLite diary it wrote.
import { strict as assert } from "node:assert";
import { openDiary, run, today, until } from "./bridge.mjs";

const diary = await openDiary();
const { page, invoke, tables, visit, button } = diary;
await page.emulateMedia({ reducedMotion: "reduce" }); // Sheets are measured where they end up.
const day = number => "2031-02-" + String(number).padStart(2, "0");
const sheet = page.getByRole("dialog");
const size = (width = 390, height = 844) => page.setViewportSize({ width, height });
const closed = () => sheet.waitFor({ state: "detached" });
const more = () => button("Diary options").click();
const log = (date, meal, name, nutrients = { 1008: 100 }) => invoke("createCustomFood", {
  date, meal, serving_qty: 1, serving_name: "cup", serving_weight_g: 100, description: name, nutrients,
});
const foods = async date => {
  const { tables: rows, catalog } = await invoke("day", date);
  return rows.diary_entries.map(row => row.meal + ": " + catalog[row.food_id].description).sort();
};
const meals = async date => (await tables(date)).daily_meals.map(row => row.meal_name);
const profile = async key => (await tables()).user_profiles[0]?.[key];
const sideways = () => page.evaluate(() => {
  const { scrollWidth, clientWidth } = document.documentElement;
  return scrollWidth - clientWidth;
});
// What a finger 44 pixels wide would miss. A target can be larger than it looks.
const small = scope => page.locator(scope).evaluateAll(all => all
  .filter(el => el.checkVisibility({ visibilityProperty: true }) && el.offsetWidth)
  .filter(el => {
    el.scrollIntoView({ block: "center" });
    const { left, top, width, height } = el.getBoundingClientRect();
    const x = left + width / 2, y = top + height / 2;
    return ![[x - 21, y], [x + 21, y], [x, y - 21], [x, y + 21]]
      .every(([x, y]) => el.contains(document.elementFromPoint(x, y)));
  })
  .map(el => `${el.ariaLabel || el.textContent.trim()}: ${el.offsetWidth} × ${el.offsetHeight}`));

const cases = {
  async "every page fits, with long names and five-figure calories"() {
    const long = "Slow-cooked chickpea, butternut squash and preserved-lemon tagine with toasted almonds";
    await invoke("addDailyMeal", today, "Second breakfast after the early morning swim practice");
    await log(today, "Second breakfast after the early morning swim practice", long, { 1008: 12850, 1003: 1012.4, 1005: 1240, 1004: 410.9 });
    await log(today, "Lunch", "Averyveryverylongfoodnamewithoutanybreaksatallthatkeepsgoing");
    await invoke("addActivity", { date: today, name: "Mountain ultramarathon with everybody from the office", kcal: 12345, included: true });
    await invoke("logWeight", { date: today, weight: 169.3 });
    for (const [width, height] of [[320, 568], [350, 700], [390, 844], [430, 932], [760, 1000]]) {
      await size(width, height);
      for (const tab of ["diary", "nutrients", "trends", "profile", "settings"]) {
        await visit(today, tab);
        if (tab === "diary") await button("Expand All").or(button("Collapse All")).waitFor();
        assert.equal(await sideways(), 0, tab + " scrolls sideways at " + width);
        const tabs = await page.locator("nav a:visible").evaluateAll(links => links.map(link => {
          const { bottom, height, width } = link.getBoundingClientRect();
          return link.textContent.trim() + (bottom <= innerHeight && bottom > innerHeight - 40 && height >= 44 && width >= 44 ? "" : " is out of reach");
        }));
        assert.deepEqual(tabs, ["Diary", "Nutrients", "Trends", "Profile", "Settings"], tab + " at " + width);
        const heading = await page.locator("main h1:visible").first().boundingBox();
        assert(heading?.y >= 0 && heading.y < 64, `${tab}’s name is at ${heading?.y} at ${width}`);
      }
    }
    await size(390);
    await visit(today);
    await page.locator("[data-meal]").last().scrollIntoViewIfNeeded();
    assert((await page.getByRole("button", { name: "Diary options" }).boundingBox()).y < 64, "the header stays");
  },
  async "nothing is cut or covered on the narrowest phone"() {
    const date = day(16);
    await log(date, "Breakfast", "Narrow porridge", { 1008: 1400 });
    await invoke("setDailyMealTime", date, "Breakfast", "07:30");
    await size(320, 568);
    await visit(date);
    const name = page.locator("section[aria-label=Breakfast] h2").first().getByText("Breakfast", { exact: true });
    assert((await name.boundingBox()).height < 30, "the meal’s name is on one line");
    const gap = await page.locator("main h1:visible").evaluate(h1 => {
      const words = document.createRange();
      words.selectNodeContents(h1);
      return document.querySelector('[aria-label="Previous day"]').getBoundingClientRect().left - words.getBoundingClientRect().right;
    });
    assert(gap >= 0, `the date covers ${-gap}px of the page’s name`);
    const cut = () => sheet.last().evaluate(el => [el, ...el.querySelectorAll("*")]
      .filter(el => /auto|scroll|hidden|clip/.test(getComputedStyle(el).overflowX) && el.clientWidth > 1 && el.scrollWidth > el.clientWidth + 1 && !el.matches("input"))
      .map(el => `${el.className}: ${el.scrollWidth} in ${el.clientWidth}`));
    const check = async what => {
      await sheet.last().waitFor();
      assert.deepEqual(await cut(), [], what);
    };
    await more();
    await check("the menu");
    await page.keyboard.press("Escape");
    await button("Add food to Breakfast").first().click();
    await check("adding a food");
    const shut = await sheet.getByRole("button", { name: "Close", exact: true }).boundingBox();
    const mark = await sheet.getByRole("combobox", { name: /meal/i }).locator("+ svg").boundingBox();
    assert(mark.x + mark.width <= shut.x, "the close button covers the mark beside the meal");
    await page.getByLabel("Search foods").fill("strawberries raw");
    await sheet.locator("[data-food-row]").first().click();
    await check("a portion");
    await page.keyboard.press("Escape");
    await page.keyboard.press("Escape");
    await closed();
    await button("Add Activity").click();
    await sheet.getByLabel("Search activities").fill("running");
    await sheet.getByTestId("activity-results").getByRole("button").first().click();
    await sheet.getByLabel("Duration (minutes)").waitFor();
    await check("an activity");
    await visit(date, "profile");
    for (const part of await page.locator("[data-part]").all()) {
      await part.click();
      await check("part of the profile");
      await page.keyboard.press("Escape");
      await closed();
    }
    await button("Guided Setup").click();
    await check("guided setup");
  },
  async "touch targets on every page"() {
    await size();
    for (const [tab, scope] of [
      // Manage Meals has larger buttons for what the meal's handle does.
      ["diary", "[data-page-heading] button, [data-section-bar] button, [data-meal] button:not([aria-label^=Move]), nav a"],
      ["nutrients", "[data-page-heading] button, [data-nutrient-overview] button"],
      ["trends", "[data-page-heading] button"],
      ["profile", "[data-page-heading] button, [data-section-bar] :is(a, button, select), [data-part]"],
    ]) {
      await visit(today, tab);
      await page.waitForTimeout(100);
      assert.deepEqual(await small(scope), [], tab);
    }
  },
  async "the diary's menu holds the whole toolbar"() {
    const date = day(1);
    await log(date, "Lunch", "Menu soup");
    await size();
    await visit(date);
    await more();
    for (const name of ["Library", "Transfer", "Select Rows", "New Meal", "Journal", "Sync & Backups", "Undo", "Redo", "Copy, Clone or Clear Day"]) {
      assert(await sheet.getByRole("button", { name, exact: true }).isVisible(), name);
    }
    const next = await button("Next day").boundingBox();
    assert(await page.evaluate(([x, y]) => !document.elementFromPoint(x, y).closest("button"), [next.x + 22, next.y + 22]), "the date is behind it");
    await page.keyboard.press("Escape");
    await closed();
    assert.equal(await page.evaluate(() => document.activeElement.ariaLabel), "Diary options");
    await more();
    await button("Copy, Clone or Clear Day").click();
    await button("Clear day").click();
    await sheet.getByText("Menu soup").or(sheet.getByRole("button", { name: /clear/i })).first().waitFor();
    assert.deepEqual(await foods(date), ["Lunch: Menu soup"], "asks first");
    await sheet.getByRole("button", { name: /clear/i }).last().click();
    await until(() => foods(date), []);
    await closed();
    await more();
    await button("Undo").click();
    await until(() => foods(date), ["Lunch: Menu soup"]);
    assert(await button("Redo").isVisible(), "the sheet stays for another step");
    await button("Redo").click();
    await until(() => foods(date), []);
  },
  async "meals: rename, time, order, delete and a new one"() {
    const date = day(2);
    await log(date, "Lunch", "Order soup");
    await size();
    await visit(date);
    const before = await page.locator("main section[data-meal]").evaluateAll(all => all.map(el => el.ariaLabel));
    await page.getByTitle("Manage meals").click();
    await sheet.getByRole("button", { name: "Move " + before[1] + " up" }).click();
    await until(() => page.locator("main section[data-meal]").evaluateAll(all => all.map(el => el.ariaLabel)),
      [before[1], before[0], ...before.slice(2)]);
    await sheet.getByRole("button", { name: "Rename Snacks" }).click();
    await page.keyboard.press("ControlOrMeta+a");
    await page.keyboard.type("Bites");
    await page.keyboard.press("Enter");
    await until(async () => (await meals(date)).includes("Bites"), true);
    await sheet.getByRole("button", { name: "Delete meal Bites" }).click();
    await sheet.last().getByRole("button", { name: "Delete meal", exact: true }).click();
    await until(async () => (await meals(date)).includes("Bites"), false);
    await sheet.getByRole("button", { name: "New Meal" }).click();
    await page.keyboard.type("Second lunch");
    await page.keyboard.press("Enter");
    await until(async () => (await meals(date)).includes("Second lunch"), true);
  },
  async "food: search, portion, meal and quick calories"() {
    const date = day(3);
    await size();
    await visit(date);
    await button("Add food to Dinner").or(button("Log first food in Dinner")).first().click();
    await page.getByLabel("Search foods").fill("strawberries raw");
    await sheet.locator("[data-food-row]").first().click();
    await page.getByLabel("Quantity").fill("2");
    const number = await page.getByLabel("Quantity").evaluate(el => getComputedStyle(el).fontSize);
    assert(Number.parseFloat(number) > 20, "the amount is large, not " + number);
    const foot = await sheet.locator("[data-sheet-foot]").boundingBox();
    assert(foot.y + foot.height <= 844 && foot.y > 600, "the button stays at the bottom");
    await sheet.locator("[data-sheet-action=main]").click();
    await until(async () => (await foods(date)).length, 1);
    assert.match((await foods(date))[0], /^Dinner: Strawberries/);
    assert.equal((await tables(date)).diary_entries[0].serving_qty, 2);
    await closed();
    await button("Add food to Dinner").first().click();
    await button("Quick Add").click();
    await page.getByLabel("Calories (kcal)").fill("150");
    await sheet.getByRole("button", { name: "Lunch", exact: true }).click();
    await button("Add to diary").click();
    await until(async () => (await foods(date)).filter(name => /^Lunch: Quick/.test(name)).length, 1);
  },
  async "a barcode: the camera waits for its button, and a number does without"() {
    await size();
    await visit(day(17));
    await page.evaluate(() => {
      window.asked = 0;
      window.refuse = false;
      window.BarcodeDetector = class { async detect() { return []; } };
      Object.defineProperty(navigator, "mediaDevices", { configurable: true, value: { async getUserMedia() {
        window.asked++;
        if (window.refuse) throw new DOMException("", "NotAllowedError");
        const canvas = document.createElement("canvas");
        canvas.getContext("2d").fillRect(0, 0, 9, 9);
        return canvas.captureStream();
      } } });
    });
    const asked = () => page.evaluate(() => window.asked);
    await button("Add food to Breakfast").or(button("Log first food in Breakfast")).first().click();
    await button("Barcode").click();
    const number = page.getByLabel("Package number");
    await number.waitFor();
    await page.waitForTimeout(300);
    assert.equal(await asked(), 0, "opening Barcode asks for the camera");
    const { width, height } = await button("Scan with camera").boundingBox();
    assert(width > 300 && height >= 44, `the camera’s button is ${width} × ${height}`);
    await button("Scan with camera").click();
    await sheet.locator("video").waitFor();
    assert.equal(await asked(), 1);
    await button("Stop camera").click();
    await sheet.locator("video").waitFor({ state: "detached" });
    await page.evaluate(() => { window.refuse = true; });
    await button("Scan with camera").click();
    await sheet.getByText("Camera access is off").waitFor();
    await number.fill("036000291452");
    await button("Just this once").waitFor();
    assert.equal(await asked(), 2);
    // As in the phone app: the lasting choice comes first, and is the filled button.
    const look = await Promise.all(["Always look up online", "Just this once"].map(name =>
      button(name).evaluate(el => [el.getBoundingClientRect().top, getComputedStyle(el).backgroundImage !== "none"])));
    assert(look[0][0] < look[1][0], "Just this once comes first");
    assert.deepEqual(look.map(([, filled]) => filled), [true, false]);
  },
  async "a food: portion, order and delete"() {
    const date = day(4);
    await log(date, "Breakfast", "Sheet porridge");
    await size();
    await visit(date);
    await page.locator("[data-entry]").filter({ hasText: "Sheet porridge" }).first().click();
    const heading = sheet.getByRole("heading", { name: "Sheet porridge" });
    assert.equal(await heading.evaluate(el => getComputedStyle(el).textTransform), "none", "a food keeps its own spelling");
    await page.getByLabel("Quantity").fill("3");
    await sheet.getByRole("button", { name: /save/i }).click();
    await until(async () => (await tables(date)).diary_entries[0].serving_qty, 3);
    await closed();
    await page.locator("[data-entry]").filter({ hasText: "Sheet porridge" }).first().click();
    await sheet.getByRole("button", { name: /delete|remove/i }).first().click();
    await until(() => foods(date), []);
  },
  async "rows are chosen from the menu and copied to another day"() {
    const from = day(5), to = day(6);
    await log(from, "Lunch", "Copied stew");
    await size();
    await visit(from);
    await more();
    await button("Select Rows").click();
    await closed();
    await page.locator("[data-entry]").filter({ hasText: "Copied stew" }).first().click();
    const dock = page.getByRole("group", { name: "Diary selection" });
    const box = await dock.boundingBox();
    assert(box.x >= 0 && box.x + box.width <= 390 && box.y + box.height <= 844 - 60, "the dock is over the tab bar");
    await dock.getByRole("button", { name: /^Copy/ }).click();
    await page.getByRole("button", { name: /Next day/i }).first().click();
    await dock.getByRole("button", { name: /^Paste/ }).click();
    await until(() => foods(to), ["Lunch: Copied stew"]);
    assert.deepEqual(await foods(from), ["Lunch: Copied stew"]);
  },
  async "a long sheet scrolls under its button, and a calendar covers it"() {
    const date = day(9);
    for (let i = 0; i < 12; i++) await log(date, "Lunch", "Sheet dish " + i);
    await size(390, 640);
    await visit(date);
    await more();
    await button("Transfer").click();
    await sheet.getByText("Sheet dish 11", { exact: true }).waitFor();
    const body = sheet.locator("[data-sheet-body]");
    const box = await body.boundingBox(), foot = await sheet.locator("[data-sheet-foot]").boundingBox();
    assert(box.y + box.height <= foot.y + 1 && foot.y + foot.height <= 640, "the button is under the list, on screen");
    await sheet.getByRole("combobox", { name: /^Destination/ }).scrollIntoViewIfNeeded();
    const last = await sheet.getByRole("combobox", { name: /^Destination/ }).boundingBox();
    assert(last.y >= box.y && last.y + last.height <= foot.y, "the end can be scrolled to");
    await button("Open source calendar").click();
    const month = await sheet.last().boundingBox();
    assert(month.width > 350 && month.y + month.height <= 640, "the calendar has the width of the page");
    await page.keyboard.press("Escape");
    await page.keyboard.press("Escape");
    await closed();
    await more();
    await button("Library").click();
    await button("Templates").click();
    await button("+ Save meal or day").click();
    await page.getByLabel("Template name").fill("Long day");
    await button("Save template").click();
    await sheet.getByRole("button", { name: /^Long day/ }).click();
    await button("Add to diary").scrollIntoViewIfNeeded();
    const add = await button("Add to diary").boundingBox();
    assert(add.y + add.height <= 640, "a long template can be added");
    await button("Add to diary").click();
    await until(async () => (await foods(date)).length, 24);
    await closed();
    await visit(date, "profile");
    await page.getByLabel("Period").selectOption("custom");
    await button("Open start calendar").click();
    const start = await sheet.last().boundingBox();
    assert(start.width > 350 && start.y + start.height <= 640, "so has the one over the dates");
  },
  async "journal: measurements, a note and an activity"() {
    const date = day(7);
    await size();
    await visit(date);
    await more();
    await button("Journal").click();
    await page.getByLabel("Weight in kilograms").fill("71.5");
    await page.keyboard.press("Enter");
    await until(async () => (await tables(date)).weight_log.find(row => row.date === date)?.weight, 71.5);
    await button("Add note").click();
    await page.getByRole("textbox", { name: "Daily note" }).fill("Slept badly");
    await button("Save").click();
    await until(async () => (await tables(date)).daily_notes[0]?.note, "Slept badly");
    const activities = async () => (await tables(date)).activity_entries.map(row => row.name);
    await button("Add Activity").click();
    await sheet.getByLabel("Search activities").fill("running");
    await sheet.getByTestId("activity-results").getByRole("button").first().click();
    const add = await sheet.getByRole("button", { name: "Add to diary" }).boundingBox();
    assert(add.height >= 44 && add.y + add.height <= 844, "the button is on screen");
    await sheet.getByRole("button", { name: "Add to diary" }).click();
    await closed();
    await until(async () => (await activities()).length, 1);
    await button("+ Custom").click();
    await sheet.getByLabel("Activity name").fill("Snow shovelling");
    await sheet.getByLabel("Energy (kcal)").fill("180");
    await sheet.getByRole("button", { name: "Add to diary" }).click();
    await closed();
    await until(async () => (await activities()).includes("Snow shovelling"), true);
  },
  async "nutrients: a count filters, and the summary folds away"() {
    const date = day(10);
    await log(date, "Lunch", "Thin soup", { 1008: 100, 1003: 2, 1089: 1 });
    await size();
    await visit(date, "nutrients");
    const rows = page.locator("[data-nutrient-row]");
    await rows.first().waitFor();
    const all = await rows.count();
    const under = page.getByRole("group", { name: "Daily target overview" }).getByRole("button", { name: /^Under/ });
    await under.click();
    const some = await rows.count();
    assert(some > 0 && some < all, some + " of " + all);
    await button("Hide nutrient filters").click();
    assert.equal(await under.isVisible(), false);
    assert.equal(await rows.count(), all, "a filter out of sight hides nothing");
    await page.getByLabel("Find nutrient").fill("iron");
    await until(() => rows.count(), 1);
  },
  async "trends: every range, custom dates and one chart"() {
    await size();
    await visit(today, "trends");
    await page.getByRole("button", { name: /^More ranges/ }).click();
    for (const name of [/180/, /2 years|730/, /5 years/, /10 years/]) {
      assert(await page.getByRole("group", { name: "Chart range" }).getByRole("button", { name }).first().isVisible(), String(name));
    }
    await button("Custom date range").click();
    await page.getByLabel("Start date", { exact: true }).fill("2031-04-01");
    await page.getByLabel("End date", { exact: true }).fill("2031-04-10");
    await button("Apply range").click();
    await closed();
    await until(() => page.getByRole("button", { name: /^More ranges, / }).count(), 1, "the choice is named while folded");
  },
  async "profile: each part has a sheet that saves"() {
    await size();
    await visit(today, "profile");
    // What another sheet still lacks doesn't hold this one open.
    await page.locator("[data-part=activity]").click();
    await sheet.getByLabel("Activity level").selectOption("light");
    await sheet.getByRole("button", { name: "Done" }).click();
    await closed();
    await page.getByRole("alert").filter({ hasText: "Not saved." }).waitFor();
    await page.locator("[data-part=personal]").click();
    await sheet.getByLabel("Age").fill("41");
    await sheet.getByLabel("Centimetres").fill("173");
    await sheet.getByRole("button", { name: "Done" }).click();
    await closed();
    await until(() => profile("age"), 41);
    await page.locator("[data-part=personal]").filter({ hasText: "41 yr" }).waitFor();
    // Leaving the sheet doesn't lose what can't be saved.
    await page.locator("[data-part=personal]").click();
    await sheet.getByLabel("Age").fill("400");
    await page.keyboard.press("Escape");
    assert(await sheet.isVisible());
    await sheet.getByLabel("Age").fill("42");
    await page.keyboard.press("Escape");
    await closed();
    await until(() => profile("age"), 42);
    await button("Edit profile").click();
    for (const name of [/Body Details/, /Activity & Energy/, /Weight Goal/, /Nutrition Mode/, /Guided Setup/]) {
      assert(await sheet.getByRole("button", { name }).isVisible(), String(name));
    }
    await sheet.getByRole("button", { name: /Nutrition Mode/ }).click();
    await sheet.getByRole("button", { name: "Macros", exact: true }).click();
    await until(() => profile("nutrition_mode"), "macros");
  },
  async "profile: measurements lead to their charts and to the diary"() {
    await size();
    await visit(today, "profile");
    await page.locator("button").filter({ hasText: /^Weight169.3/ }).click();
    const chart = await page.locator("[data-profile-measurements] a").filter({ hasText: /169/ }).boundingBox();
    assert(chart.y > 64 && chart.y < 780, "the chart is on screen");
    await page.getByLabel("Period").selectOption("custom");
    await sheet.getByLabel("From", { exact: true }).fill("2031-04-01");
    await sheet.getByRole("button", { name: "Apply" }).click();
    await closed();
    await page.getByRole("link", { name: /Log Measurements/ }).click();
    await page.locator("[data-journal]").waitFor();
  },
  async "a sheet keeps what was typed when the phone is turned"() {
    await size();
    await visit(day(8));
    await button("Add food to Lunch").or(button("Log first food in Lunch")).first().click();
    await button("Quick Add").click();
    await page.getByLabel("Calories (kcal)").fill("222");
    await size(844, 390);
    assert.equal(await page.getByLabel("Calories (kcal)").inputValue(), "222");
    await size();
    assert.equal(await page.getByLabel("Calories (kcal)").inputValue(), "222");
    // The keyboard leaves about this much.
    await size(390, 400);
    await button("Add to diary").scrollIntoViewIfNeeded();
    const box = await button("Add to diary").boundingBox();
    assert(box.y >= 0 && box.y + box.height <= 400, "its button can be reached over the keyboard");
    await button("Add to diary").click();
    await until(async () => (await tables(day(8))).diary_entries.length, 1);
  },
  async "the update notice leaves the tabs and the page's end free"() {
    await page.addInitScript(() => {
      if (!sessionStorage.getItem("update")) return;
      const { core } = window.__TAURI__, { invoke } = core;
      core.invoke = async (command, call) => call.method === "updateStatus" ? { enabled: true, due: true }
        : call.method === "checkUpdates" ? { version: "99.0.0", newer: true, installable: true } : invoke(command, call);
    });
    await size(320, 568);
    await page.evaluate(() => sessionStorage.setItem("update", "1"));
    await visit(day(9));
    const notice = page.locator(".update-notice");
    await notice.waitFor();
    const box = await notice.boundingBox();
    const tabs = await page.locator("nav:visible").boundingBox();
    assert(box.x >= 0 && box.x + box.width <= 320 && box.y + box.height <= tabs.y, "it stays over the tabs");
    await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
    const last = await page.locator("main button:visible").last().boundingBox();
    assert(last.y + last.height <= box.y, "the last button can be reached");
    await more();
    await button("Select Rows").click();
    await notice.waitFor({ state: "hidden" });
    await button("Clear diary selection").click();
    await button("Dismiss update notice").click();
    await notice.waitFor({ state: "detached" });
    await page.evaluate(() => sessionStorage.removeItem("update"));
  },
  async "one pixel wider is the computer layout"() {
    for (const tab of ["diary", "nutrients", "trends", "profile"]) {
      await visit(today, tab);
      await page.locator("main h1:visible").waitFor();
      // WebKit on Linux leaves its scrollbar out of the width.
      for (let width = 761; width < 780; width++) {
        await size(width, 1000);
        if (await page.evaluate(() => !matchMedia("(max-width: 760px)").matches)) break;
      }
      await until(() => button("Diary options").or(button("Edit profile")).count(), 0, tab);
      assert.equal(await page.locator("[data-section-bar]:visible h2").filter({ hasText: /Journal|My Profile|Measurement/ }).count(), 0, tab);
      const link = await page.locator("nav a:visible").first().boundingBox();
      assert(link.y < 500, tab + " keeps its side bar");
    }
  },
};

try {
  const failed = await run(cases);
  assert.deepEqual(diary.errors, [], "page errors");
  console.log(failed ? failed + " phone check(s) failed." : "The page fits a phone and still does everything.");
  process.exitCode = failed ? 1 : 0;
} finally {
  await diary.close();
}
