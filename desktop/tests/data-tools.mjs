// Run with Playwright installed. Native dialogs are replaced with deterministic
// IPC responses here. Rust tests cover the real file operations independently.
import * as browsers from "@playwright/test";
import { strict as assert } from "node:assert";
import { fileURLToPath } from "node:url";
import { existsSync } from "node:fs";
const script = fileURLToPath(new URL("../sync.js", import.meta.url));
const styles = ["base.css", "app.css"].map(name => fileURLToPath(new URL("../dist/" + name, import.meta.url)));
const browser = await browsers[process.env.BROWSER || "chromium"].launch();
try {
  for (const [width,height,linked] of [[1920,1080,true],[450,530,false]]) {
    const page = await browser.newPage({ viewport: { width, height } });
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    page.setDefaultTimeout(10000);
    await page.setContent('<body><div id="root"><div data-theme="sakura-glass"></div></div></body>');
    for (const path of styles) if (existsSync(path)) await page.addStyleTag({path});
    await page.evaluate(linked => {
      const data = { id:"test", source:"cronometer", mode:"skip", counts:{
        diary_entries:4, daily_meals:2, custom_foods:3, weight_log:1, body_fat_log:0,
        activity_entries:2, daily_notes:0
      }};
      // The backend sends at most 20 lines, however many rows were skipped.
      const noisy = {...data, warnings:2031, more:12,
        messages:Array.from({length:20},(_,i)=>"biometrics.csv · 90 rows from line 2 · Skipped unsupported metric: " + i)};
      window.calls = [];
      window.catalogs = [];
      window.refreshed = 0;
      window.addEventListener("diary-refresh", () => window.refreshed++);
      window.__TAURI__ = { core:{invoke:async(_, {method,args})=>{
        window.calls.push(method);
        switch(method) {
          case "dataVersion": return 1;
          case "syncStatus": return {server:linked ? "https://example.org" : null};
          case "automaticBackups": return {enabled:window.daily !== "false", days:linked ? ["2026-10-03","2026-10-01"] : []};
          case "setSetting": window.daily = args[1]; return null;
          case "toolsRestore": window.restoring = args; return {id:"backup", count:4, from:"2026-10-01", to:"2026-10-02", activities:2};
          case "toolsCancel": return null;
          case "toolsConfirm": return args[0] === "backup" ? {folder:"Copy"} : args[0]==="own" ? {...data,source:"nutriterm",skipped:1} : noisy;
          case "toolsImport": return args[0]==="nutriterm" ? {...data,source:"nutriterm",id:"own",skipped:1} :
            args[0]==="auto" ? noisy :
            args[0]==="loseit" ? {...data, source:"loseit", skipped:20, files:Array.from({length:20},(_,i)=>"daily-totals-" + i + ".csv"), weights:["lb","Weights read as pounds: 75.2 lb = 34.1 kg"]} : {...data, source:args[0], ignored:["Net Carbs"], messages:["Portion totals only"]};
          case "toolsWeightUnit": return {...data, source:"loseit", id:args[0]+args[1],
            weights:[args[1], args[1]==="kg" ? "Weights read as kilograms: 75.2 kg" : "Weights read as pounds: 75.2 lb = 34.1 kg"]};
          case "toolsExport": return {path:"Export." + args[0],count:2};
          case "toolsSources": return [{name:"Local",count:45}];
          case "toolsCatalog":
            window.catalogs.push(args[0]);
            if (window.rejectCatalog) throw new Error("Download failed");
            return window.cancelFile ? null : [{name:"Local",count:45},{name:"<strong>Test</strong>",count:11}];
          default: throw new Error("Unexpected request: " + method);
        }
      }}};
    },linked);
    await page.addScriptTag({path:script});
    await page.evaluate(() => window.dispatchEvent(new Event("open-sync")));
    const click = id => page.locator(".nt-sync #" + id).click();
    const panel = page.locator("dialog.nt-sync");
    const output = async () => (await panel.locator("output").allInnerTexts()).join("");
    const heading = text => panel.locator("h2", {hasText:text}).waitFor();
    const focused = id => panel.locator("#" + id).evaluate(node => node === document.activeElement);
    async function layout() {
      const data = await panel.evaluate(node => [node.scrollWidth, node.clientWidth]);
      assert(data[0] <= data[1]+1,"Dialog overflow " + data);
    }
    const tab = name => panel.locator('[aria-controls="' + name + '"]').click();
    await layout();
    assert.doesNotMatch(await panel.textContent(), /Review changes before uploading|Save the full diary in a new folder|Review counts before saving|Save meals, foods, quantities/);
    await panel.click({position:{x:10,y:10}});
    assert(await panel.isVisible());
    await page.mouse.click(3, 3);
    await panel.waitFor({state:"detached"});
    await page.evaluate(() => window.dispatchEvent(new Event("open-sync")));
    await panel.locator("#done:enabled").waitFor();
    if (linked) {
      const box = await panel.locator("#preview").boundingBox();
      assert(box && box.width > 0, "Preview changes should be available before the first exchange");
    }
    // Each step has its own screen, and the way back leads to where it began.
    const cancelled = () => page.evaluate(() => window.calls.filter(call => call === "toolsCancel").length);
    for (const [i, back] of ["cancel", "back"].entries()) {
      await click("restore");
      await heading("Review Backup");
      assert.match(await panel.locator("#details").innerText(), /Oct 1, 2026 – Oct 2, 2026\s+4\s+Food entries\s+2\s+Activities\s+Restore to a separate diary/);
      assert(await focused("nt-sync-title"));
      assert.equal(await panel.locator(".tabs").isVisible(), false);
      assert.equal(await page.evaluate(() => window.calls.includes("toolsConfirm")),false);
      await click(back);
      assert(await focused("restore"));
      assert.equal(await cancelled(), i + 1);
      assert(await panel.locator(".tabs").isVisible());
    }
    await click("restore");
    assert.deepEqual(await page.evaluate(() => window.restoring), []);
    await click("confirm-tool");
    assert.match(await output(), /Restored in a separate window\s+Your original diary stays here/);
    // The folder shows on request.
    assert.equal(await panel.getByText("Copy", {exact:true}).isVisible(), false);
    await panel.getByText("Show folder").click();
    assert(await panel.getByText("Copy", {exact:true}).isVisible());
    // Copies made by themselves show the last date. The page only sends a day.
    const daily = panel.getByRole("switch", {name:"Automatic backups", exact:true});
    assert(await daily.isChecked());
    assert.equal(await panel.locator("#daily-help").innerText(),
      linked ? "Latest copy · Oct 3, 2026" : "Up to five daily copies on the same disk.");
    assert.equal(await panel.locator("#dailies").isVisible(), linked);
    if (linked) {
      await panel.locator("#day").selectOption({label:"Oct 1, 2026"});
      await click("restore-day");
      assert.deepEqual(await page.evaluate(() => window.restoring), ["2026-10-01"]);
      assert.match(await panel.locator("#details").innerText(), /4\s+Food entries/);
      await click("cancel");
    }
    await daily.uncheck();
    await panel.locator("#done:enabled").waitFor();
    assert.equal(await page.evaluate(() => window.daily), "false");
    assert.equal(await daily.isChecked(), false);
    await layout();
    await tab("transfer");
    assert.equal(await panel.locator('[aria-controls="transfer"]').evaluate(button=>button===document.activeElement),true);
    await layout();
    await click("import-folder");
    const noisy = await panel.locator("#details").innerText();
    await heading("Review Import");
    assert.match(noisy,/Cronometer\s+Skip matching entries\.\s+4\s+Food entries\s+2\s+Meals\s+3\s+Foods\s+2\s+Activities\s+1\s+Measurement\s+0\s+Notes/);
    assert.match(noisy,/2,031 warnings/);
    assert.equal(noisy.match(/unsupported metric/g).length,20);
    assert.match(noisy,/12 more kinds of warning.*import-data/);
    await layout();
    await click("confirm-tool");
    assert.match(await output(),/Import complete\s+4 food entries · 2 meals[^]*2,031 warnings/);
    assert.doesNotMatch(await output(),/unsupported metric|more kinds/);
    assert(await panel.getByRole("button", {name:"View in diary"}).isVisible());
    for (const source of ["opennutritracker","sparkyfitness","opencalory","yazio","csv"]) {
      await panel.locator("#import-source").selectOption(source);
      if (source==="csv") {
        assert.match(await panel.locator("#import-help").innerText(), /totals per portion/);
        assert.match(await panel.locator("#csv-columns").innerText(), /YYYY-MM-DD[^]*columns\.csv using column,field[^]*import guide/);
        await layout();
      } else assert.equal(await panel.locator("#csv-columns").isVisible(),false);
      await click("import-folder");
      const report = await panel.locator("#details").innerText();
      assert(!report.includes("undefined"));
      assert.equal(await panel.locator("#weight-unit").isVisible(),false);
      assert.match(report,/Net Carbs/);
      assert.match(report,/Portion totals only/);
      await click("cancel");
      assert(await focused("import-folder"));
    }
    await panel.locator("#import-source").selectOption("loseit");
    await click("import-folder");
    const unit = panel.locator("#weight-unit");
    assert.equal(await unit.inputValue(), "lb");
    assert.match(await panel.locator("#details").innerText(), /Weights are in[^]*Preview\s+75\.2 lb = 34\.1 kg/);
    await panel.getByText("20 unsupported or calculated files skipped").click();
    assert.match(await panel.locator("#details").innerText(), /daily-totals-0\.csv, .*daily-totals-19\.csv/);
    await layout();
    await unit.selectOption("kg");
    await panel.getByText("75.2 kg", {exact:true}).waitFor();
    assert.equal(await unit.inputValue(), "kg");
    assert(await focused("weight-unit"));
    await click("cancel");
    await panel.locator("#import-source").selectOption("nutriterm");
    assert.equal(await panel.locator("#csv-columns").isVisible(),false);
    await click("import-folder");
    assert.match(await panel.locator("#details").innerText(),/3\s+New foods\s+1\s+Skipped\s+Food names, grams and exported nutrients only/);
    await click("confirm-tool");
    assert.match(await output(),/4 food entries · 3 new foods · 1 skipped/);
    const last = await panel.locator("#to").inputValue();
    await panel.locator("#to").fill("2020-01-01");
    await click("csv");
    assert.match(await output(),/Check the date range\s+Enter both dates/);
    assert.equal(await page.evaluate(() => window.calls.includes("toolsExport")),false);
    await panel.locator("#to").fill(last);
    for (const format of ["csv","json"]) {
      await click(format);
      assert.match(await output(),/2 entries saved/);
      await panel.getByText("Show file").click();
      assert((await output()).includes("Export." + format));
    }
    await tab("catalogs");
    await layout();
    assert.equal(await panel.locator("#sources dd").innerText(),"45");
    assert.equal(await page.evaluate(() => window.calls.includes("toolsCatalog")),false);
    assert.match(await panel.locator("#catalog-note").innerText(),/112 MB from GitHub\s+.*by name or barcode/);
    await panel.locator("#catalog").selectOption("dsld");
    assert.match(await panel.locator("#catalog-note").innerText(),/584 MB from NIH/);
    await panel.locator("#catalog").selectOption("off");
    await click("install");
    assert.match(await output(),/Catalog installed/);
    assert.equal(await panel.locator("#sources strong").count(),0);
    assert.equal(await panel.locator("#sources dd").last().innerText(),"11");
    assert.equal(await page.evaluate(() => window.refreshed),3);
    // A download starts only after its size was shown and accepted.
    const installed = () => page.evaluate(() => window.catalogs);
    for (const [id, size, provider] of [["off-library","112 MB","GitHub"], ["branded","441 MB","USDA"],
      ["dsld","584 MB","NIH"], ["sr-legacy","6 MB","USDA"], ["fndds","3 MB","USDA"]]) {
      const before = await installed();
      await panel.locator("#catalog").selectOption(id);
      assert.equal(await panel.locator("#install").innerText(),"Review download");
      await click("install");
      await heading("Review Download");
      await layout();
      const review = await panel.locator("#details").innerText();
      assert(review.includes(size) && review.includes(provider),review);
      assert.match(review,/Nothing from your diary is sent/);
      assert(await focused("nt-sync-title"));
      await page.keyboard.press("Enter");
      assert.deepEqual(await installed(),before);
      await click("cancel");
      assert(await focused("install"));
      assert.deepEqual(await installed(),before);
      assert.equal(await panel.locator("#catalog").inputValue(),id);
      await click("install");
      await panel.locator("#confirm-tool", {hasText:"Download and install"}).click();
      assert.match(await output(),/Catalog installed/);
      assert.deepEqual(await installed(),[...before,id]);
    }
    for (const id of ["branded-zip","sr-zip","fndds-zip","dsld-file","supplements"]) {
      await panel.locator("#catalog").selectOption(id);
      assert.match(await panel.locator("#catalog-note").innerText(),/No internet/);
      await click("install");
      assert.equal((await installed()).at(-1),id);
    }
    await tab("storage");
    assert.equal(await panel.locator("#linked").isVisible(),linked);
    await click("done");
    await panel.waitFor({state:"detached"});
    // Settings opens the library alone.
    await page.evaluate(() => window.dispatchEvent(new CustomEvent("open-sync",{detail:"catalogs"})));
    assert(await panel.locator("#catalogs").isVisible());
    assert.equal(await panel.locator("h2").innerText(),"Food Library");
    assert.equal(await panel.locator(".tabs").isVisible(),false);
    await layout();
    await page.evaluate(() => { window.rejectCatalog = true; });
    await click("install");
    await click("confirm-tool");
    assert.match(await output(),/Download failed/);
    assert(await panel.locator("#install").isEnabled());
    assert.equal(await panel.locator(".tabs").isVisible(),false);
    await page.evaluate(() => { window.rejectCatalog = false; window.cancelFile = true; });
    await panel.locator("#catalog").selectOption("off");
    await click("install");
    assert.equal(await output(),"");
    await panel.locator("#catalog").selectOption("branded");
    await click("install");
    const before = await page.evaluate(() => window.calls.filter(call => /^toolsCa/.test(call)));
    await page.keyboard.press("Escape");
    await panel.waitFor({state:"detached"});
    assert.deepEqual(await page.evaluate(() => window.calls.filter(call => /^toolsCa/.test(call))),before);
    assert.deepEqual(errors,[]);
    await page.close();
    console.log("Data tools passed",width,height,linked);
  }
} finally {
  await browser.close();
}
