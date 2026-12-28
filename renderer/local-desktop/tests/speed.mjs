// Timings of the production bundle over a five-year diary of about 22,000
// entries. They print and never fail, as machines differ. Times run from the
// click or key to the result in the page, with the bridge call included.
import { statSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { openDiary, today } from "./bridge.mjs";

const diary = await openDiary({ timers: true });
const { page, invoke, visit, button } = diary;
const runs = Number(process.env.RUNS || 15);
const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
const shift = (date, days) => new Date(Date.parse(date) + days * 86400000).toISOString().slice(0, 10);
const middle = list => list.toSorted((a, b) => a - b)[Math.floor(list.length / 2)];
function report(name, took, calls) {
  const median = middle(took.map(row => row.ms));
  const slowest = Math.max(...took.map(row => row.ms));
  const used = took.at(-1).calls;
  console.log(name.padEnd(46) + " median " + median.toFixed(1).padStart(7) + " ms  slowest " +
    slowest.toFixed(1).padStart(7) + " ms" + (calls === false ? "" : "  [" + used.join(", ") + "]"));
}

try {
  await invoke("fixture:years", today);
  await page.addInitScript(() => {
    // Note each command with its own duration.
    window.calls = [];
    const { core } = window.__TAURI__;
    const invoke = core.invoke;
    core.invoke = async (command, request) => {
      const from = performance.now();
      try {
        return await invoke(command, request);
      } finally {
        if (request.method) window.calls.push(request.method + " " + Math.round(performance.now() - from));
        window.answered?.();
      }
    };
    // Resolves with the time from the action to `ready`, which is asked again
    // after every change of the page and every answer.
    window.time = (act, ready) => new Promise((resolve, reject) => {
      window.calls = [];
      window.answered = check;
      const from = performance.now();
      const watch = new MutationObserver(check);
      const limit = setTimeout(() => { watch.disconnect(); reject(Error("Never became ready")); }, 15000);
      function check() {
        if (!ready()) return;
        watch.disconnect();
        window.answered = null;
        clearTimeout(limit);
        const ms = performance.now() - from;
        setTimeout(() => resolve({ ms, calls: window.calls }), 0);
      }
      watch.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
      act();
      check();
    });
    window.named = name => [...document.querySelectorAll("button")]
      .find(el => (el.getAttribute("aria-label") ?? el.innerText.trim()) === name && el.offsetParent);
  });
  const repeat = async (name, once, times = runs) => {
    const took = [];
    for (let i = 0; i < times; i++) took.push(await once(i));
    report(name, took);
  };
  const size = name => statSync(fileURLToPath(new URL("../dist/" + name, import.meta.url))).size;
  console.log("app.js " + size("app.js") + ", app.css " + size("app.css") + ", base.css " + size("base.css") + " bytes");

  // The core on its own, without the page.
  const core = async (name, ...args) => {
    const took = [];
    for (let i = 0; i < runs; i++) {
      const from = performance.now();
      await invoke(name, ...(typeof args[0] === "function" ? args[0](i) : args));
      took.push({ ms: performance.now() - from, calls: [] });
    }
    report("core: " + name + " " + JSON.stringify(typeof args[0] === "function" ? args[0](0) : args).slice(0, 26), took, false);
  };
  await core("day", today, today);
  await core("day", i => [shift(today, -400 - i), today]);
  await core("kitchenAuto", today);
  await core("history", shift(today, -29), today);
  await core("history", shift(today, -3649), today);
  await core("measurements", shift(today, -3649), today);
  await core("search", "ch", 20);
  await core("search", "chicken", 20);
  await core("getFrequentFoodIds", 30, 15, today, "portions");
  await core("dates", shift(today, -40), today);

  // Start: from navigation to the first row of today's diary.
  const starts = [];
  for (let i = 0; i < runs; i++) {
    await page.goto("about:blank");
    await page.goto("https://local.test/index.html?tab=diary&date=" + today);
    await page.locator("[data-entry]").first().waitFor();
    starts.push(await page.evaluate(() => {
      const script = performance.getEntriesByType("resource").find(row => row.name.endsWith("/app.js"));
      return { ms: performance.now(), calls: window.calls, script: script?.responseEnd ?? 0,
        paint: performance.getEntriesByName("first-contentful-paint")[0]?.startTime ?? 0 };
    }));
  }
  report("start: open the app on today", starts);
  console.log("  script loaded " + middle(starts.map(row => row.script)).toFixed(0) + " ms, first paint " +
    middle(starts.map(row => row.paint)).toFixed(0) + " ms");

  const settled = () => page.evaluate(() => new Promise(done => setTimeout(done, 150)));
  const openToday = async () => {
    await visit(today);
    await page.locator("[data-entry]").first().waitFor();
    await settled();
  };
  const changeDay = name => page.evaluate(name => {
    const old = document.querySelector("[data-entry]");
    return window.time(() => window.named(name).click(),
      () => !old.isConnected && document.querySelector("[data-entry]"));
  }, name);
  await openToday();
  await repeat("change day: a new day", () => changeDay("Previous day"));
  await repeat("change day: a day seen before", () => changeDay("Next day"), 10);

  await openToday();
  for (const [name, title] of [["Nutrients", "Nutrients"], ["Trends", "Trends"], ["Profile", "Profile"],
    ["Settings", "Settings"], ["Diary", "Diary"]]) {
    const took = [];
    for (let i = 0; i < 8; i++) {
      await page.evaluate(() => document.querySelector('nav[aria-label="Nutriterm"] a:nth-child(5)').click());
      await page.getByRole("heading", { level: 1, name: "Settings" }).waitFor();
      if (name === "Settings") {
        await page.evaluate(() => document.querySelector('nav[aria-label="Nutriterm"] a:nth-child(4)').click());
        await page.getByRole("heading", { level: 1, name: "Profile" }).waitFor();
      }
      await settled();
      took.push(await page.evaluate(([name, title]) => window.time(
        () => [...document.querySelectorAll('nav[aria-label="Nutriterm"] a')].find(a => a.innerText.trim().startsWith(name)).click(),
        () => document.querySelector("main h1")?.innerText.trim() === title), [name, title]));
    }
    report("open view: " + name, took);
  }
  await repeat("open view: Profile, first time since the start", async () => {
    await openToday();
    return page.evaluate(() => window.time(
      () => document.querySelector('nav[aria-label="Nutriterm"] a:nth-child(4)').click(),
      () => document.querySelector("main .recharts-surface")));
  }, 8);
  await page.goto("https://local.test/index.html?tab=trends&range=1825");
  await page.getByRole("heading", { level: 1, name: "Trends" }).waitFor();
  await settled();
  await repeat("open view: Trends over five years", () => page.evaluate(async () => {
    const links = [...document.querySelectorAll('nav[aria-label="Nutriterm"] a')];
    links[4].click();
    await new Promise(done => setTimeout(done, 400));
    return window.time(() => history.back(), () => document.querySelector("main h1")?.innerText.trim() === "Trends");
  }), 5);

  await openToday();
  const closed =() => page.getByRole("dialog").waitFor({ state: "detached" });
  await repeat("dialog: Add food", async () => {
    const took = await page.evaluate(() => window.time(() => window.named("+ Add food").click(),
      () => document.querySelector("[data-food-results] button")));
    await page.keyboard.press("Escape");
    await closed();
    return took;
  });
  await repeat("dialog: edit an entry", async () => {
    const took = await page.evaluate(() => window.time(() => document.querySelector("[data-entry]").click(),
      () => document.querySelector('[role="dialog"] input, input[aria-label="Quantity"]')));
    await page.keyboard.press("Escape");
    await closed();
    return took;
  });

  await button("+ Add food").first().click();
  const field = page.getByLabel("Search foods");
  for (const word of ["chicken", "milk"]) {
    const took = [];
    for (let run = 0; run < 3; run++) {
      await field.fill("");
      for (let n = 1; n <= word.length; n++) {
        await settled();
        if (n < 2) { await field.press(word[0]); continue; }
        const timing = page.evaluate(() => window.time(() => {}, (() => {
          let cleared = false;
          return () => {
            const rows = document.querySelectorAll("[data-food-choice]").length;
            if (!rows) cleared = true;
            return cleared && rows > 0;
          };
        })()));
        await pause(20);
        await field.press(word[n - 1]);
        took.push(await timing);
      }
    }
    // The clock starts before the key is sent. Take that wait off.
    report("search: each key of " + JSON.stringify(word), took.map(row => ({ ...row, ms: row.ms - 20 })));
  }
  await page.keyboard.press("Escape");
  await closed();

  await repeat("add: repeat a food from the menu", async () => {
    await closed(); // The food can show before the menu goes.
    await page.evaluate(() => window.named("+ Add food").click());
    await page.locator('button[aria-label^="Repeat "]').first().waitFor();
    await settled();
    return page.evaluate(() => {
      const before = document.querySelectorAll("[data-entry]").length;
      return window.time(() => document.querySelector('button[aria-label^="Repeat "]').click(),
        () => document.querySelectorAll("[data-entry]").length > before);
    });
  });
  await settled();
  await repeat("edit: change an amount", async i => {
    const amount = page.getByRole("button", { name: /^Amount of/ }).first();
    await amount.click();
    await page.keyboard.type(String(50 + i));
    return page.evaluate(want => window.time(
      () => document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })),
      () => document.querySelector('button[aria-label^="Amount of"]:not([hidden])')?.innerText.includes(want)), String(50 + i));
  });
  await settled();
  await repeat("delete: an entry from its editor", async () => {
    await page.locator("[data-entry]").last().click();
    await page.getByLabel("Quantity").waitFor();
    await settled();
    return page.evaluate(() => {
      const before = document.querySelectorAll("[data-entry]").length;
      return window.time(() => [...document.querySelectorAll('[role="dialog"] button')].find(b => b.innerText === "Delete").click(),
        () => document.querySelectorAll("[data-entry]").length < before);
    });
  }, 10);
  await settled();
  await repeat("water: +250 shown", async () => {
    await settled();
    return page.evaluate(() => {
      const meter = document.querySelector('[role="slider"][aria-label="Water consumed"]');
      const before = meter.getAttribute("aria-valuenow");
      return window.time(() => window.named("+250 ml").click(), () => meter.getAttribute("aria-valuenow") !== before);
    });
  }, 10);
  await repeat("water: +250 until it can be pressed again", async () => {
    await settled();
    return page.evaluate(() => {
      const more = window.named("+250 ml");
      return window.time(() => more.click(), () => !more.disabled);
    });
  }, 10);

  // A long read beside an edit.
  await openToday();
  const alone = await page.evaluate(() => window.time(() => window.named("+250 ml").click(),
    () => window.calls.some(call => /^(addWater|setWaterTotal)/.test(call))));
  await settled();
  const behind = await page.evaluate(day => {
    const { core } = window.__TAURI__;
    void core.invoke("local", { method: "history", args: ["2021-04-25", day] });
    return window.time(() => window.named("+250 ml").click(),
      () => window.calls.some(call => /^(addWater|setWaterTotal)/.test(call)));
  }, today);
  console.log("a pour on its own " + alone.ms.toFixed(1) + " ms, behind a ten-year chart " + behind.ms.toFixed(1) + " ms");
  if (diary.errors.length) console.log("Page errors: " + diary.errors.join("\n"));
} finally {
  await diary.close();
}
