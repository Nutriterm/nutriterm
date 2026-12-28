// Browser-side state machine. Native and HTTP persistence have their own integration tests.
import * as browsers from "@playwright/test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
const path = name => fileURLToPath(new URL("../" + name, import.meta.url));
// The Rust, Go, Java, Swift and phone page checks read the same list.
const homeNetwork = JSON.parse(readFileSync(path("../../tests/fixtures/home-network.json"), "utf8"));
const browser = await browsers[process.env.BROWSER || "chromium"].launch();
try {
  for (const [web, width] of [[true, 390], [false, 1280]]) {
    const page = await browser.newPage({ viewport:{width, height:740} });
    const errors = [];
    let bare = false;
    page.setDefaultTimeout(10000);
    page.on("pageerror", e => errors.push(e.message));
    await page.route("http://127.0.0.1:8175/**", route => route.fulfill({
      contentType:"text/html",body:'<body><div id="root">' + (bare ? "" : '<div data-theme="sakura-glass"></div>') + "</div></body>"
    }));
    await page.clock.install();
    const setup = async fresh => {
      await page.goto("http://127.0.0.1:8175/");
      for (const css of ["base.css","app.css"]) await page.addStyleTag({path:path("dist/" + css)});
      await page.evaluate(({web,fresh}) => {
        window.nutritermWeb = web;
        window.calls = [];
        window.version = 1;
        window.refreshes = [];
        window.foods = null; // Not the panel's element with this id.
        for (const type of ["nutriterm-refresh", "diary-refresh"]) {
          window.addEventListener(type, () => window.refreshes.push(type));
        }
        window.outcome = "ok";
        window.syncStates = [];
        window.addEventListener("nutriterm-mode", event => window.diaryMode = event.detail);
        window.addEventListener("nutriterm-sync-state", event => window.syncStates.push(event.detail));
        let connected = false;
        let generation = 0;
        window.repair = () => generation++;
        // Keep a request open to see what the panel allows meanwhile.
        const held = {};
        window.hold = method => held[method] = [];
        window.release = method => {
          for (const done of held[method]) done();
          delete held[method];
        };
        const url = "https://sync.example.org";
        const report = {revision:3, uploaded:2, downloaded:1, applied:false, conflicts:[], preview_id:"test"};
        window.__TAURI__ = { core:{invoke:async(_, {method,args}) => {
          window.calls.push([method,...args]);
          if (held[method]) await new Promise(done => held[method].push(done));
          if (["syncAuto","syncPreview","syncNow","syncDisconnect"].includes(method)
            && args[0] !== "pair-" + generation) throw Error("Pairing changed.");
          switch (method) {
            case "dataVersion": return window.version;
            case "syncStatus": return {offerSetup:fresh, server:connected ? url : null,
              pairingId:connected ? "pair-" + generation : null, allowedServer:web && fresh ? url : null};
            case "syncConnect":
              if (args[0] !== url) throw "This address needs HTTPS. Plain HTTP only works on a home network.";
              connected = true;
              generation++;
              return true;
            case "syncDisconnect": connected = false; return;
            case "syncAuto":
              if (window.outcome === "busy") {
                const message = "A sync is already in progress. Retry shortly.";
                throw web ? Error(message) : message;
              }
              if (window.outcome === "diary" || window.outcome === "server") {
                const message = "The " + window.outcome + " changed during sync. Preview again.";
                throw web ? Error(message) : message;
              }
              if (window.outcome === "offline") throw Error("offline");
              if (window.outcome === "slow") {
                await new Promise(done => window.finish = done);
                window.outcome = "ok";
              }
              if (window.outcome === "ok") {
                window.version++;
                return {...report,applied:true,downloaded:0};
              }
              // fall through to review
            case "syncPreview":
              if (window.outcome === "many") return {...report,
                conflicts:Array.from({length:103},(_,i)=>"entry/"+i),
                titles:{"entry/0":"Apple · Lunch · Dec 26","entry/2":"Weight · Dec 23","entry/3":"Oats, raw · Breakfast · Dec 24"},
                differences:{"entry/0":[{field:"Food", local:"Apple", remote:"Deleted"}],
                  "entry/2":[{field:"Weight (kg)", local:"69.9", remote:"70.1"}],
                  "entry/3":[{field:"Record", local:"2026-12-24 · Breakfast · Oats, raw · 65 g", remote:"2026-12-24 · Snacks · Oats, raw · 80 g"},
                    {field:"Meal", local:"Breakfast", remote:"Snacks"}, {field:"Serving", local:"65 g", remote:"80 g"}]}};
              if (window.outcome === "removals") return {...report,removed_remote:1};
              return window.outcome === "review" ? {...report,conflicts:["note/a","note/b"]} : report;
            case "syncPlan": return {...report,removed_local:2,removed_remote:1};
            case "syncApply": return {...report,applied:true};
            case "toolsSources": return [{name:"Local",count:45}];
            case "optionalFoods":
              if (!window.foods) throw Error("Not supported");
              return window.foods;
            case "portableFoods": {
              const foods = window.foods;
              if (args[0]) window.foods = [];
              return {foods,entries:9,template_items:2,ingredients:1,applied:args[0]};
            }
            default: throw Error("Unexpected " + method);
          }
        }}};
      },{web,fresh});
      await page.addScriptTag({path:path("sync.js")});
    };
    const event = name => page.evaluate(name => window.dispatchEvent(new Event(name)), name);
    const open = () => event("open-sync");
    const calls = method => page.evaluate(name => window.calls.filter(([m]) => m === name), method);
    const click = id => page.locator("#" + id).click();
    const hold = method => page.evaluate(name => window.hold(name), method);
    const release = method => page.evaluate(name => window.release(name), method);
    const output = async () => (await page.locator(".nt-sync output").allInnerTexts()).join("");
    const heading = text => page.locator(".nt-sync h2", {hasText:text}).waitFor();
    const focused = id => page.locator("#" + id).evaluate(node => node === document.activeElement);
    const option = (row, side) => page.locator("#choices .row").nth(row).locator('[data-side="' + side + '"]');
    const pressed = (row, side) => option(row, side).evaluate(node => node.getAttribute("aria-pressed") === "true");
    const closed = () => page.locator("dialog").waitFor({state:"detached"});
    await setup(false);
    assert.equal(await page.locator("dialog").count(),0);
    // Another program's change shows by itself, without a click or a sync.
    await page.waitForFunction(() => window.calls.some(([method]) => method === "dataVersion"));
    await page.evaluate(() => window.version++);
    await page.clock.fastForward(web ? 10000 : 3000);
    await page.waitForFunction(() => window.refreshes.length === 1);
    if (web) {
      await open();
      await page.locator("#instructions").waitFor();
      await page.locator("#pair").getByText("Start Nutriterm Web with your server address to enable sync.").waitFor();
      assert.match(await page.locator("#pair").innerText(),/--sync-server/);
      assert.equal(await page.locator("#choose").isVisible(),false);
    } else {
      // Another desktop diary has completed setup in this WebView profile.
      await page.evaluate(() => localStorage.setItem("nutriterm.welcome.v1", "done"));
    }
    // The first screen waits for the page's theme, and opens inside it.
    bare = true;
    await setup(true);
    await page.waitForFunction(() => window.diaryMode === "Standalone");
    await page.waitForTimeout(300);
    assert.equal(await page.locator("dialog").count(), 0, "opened before the theme");
    await page.evaluate(() => { document.querySelector("#root").innerHTML = '<div data-theme="sakura-glass"></div>'; });
    await page.locator("#root [data-theme] > .welcome #standalone").waitFor();
    bare = false;
    await setup(true);
    await page.locator("#standalone").waitFor();
    assert(await page.locator(".welcome").evaluate(d => d.scrollWidth <= d.clientWidth + 1));
    await page.locator(".welcome").getByText("Nutriterm is an informational tool, not medical advice.", {exact:true}).waitFor();
    await event("nutriterm-read-mode");
    assert.equal(await page.evaluate(() => window.diaryMode), "Standalone");
    if (web) await click("hosted");
    else {
      await page.keyboard.press("Enter");
      await page.locator("dialog").waitFor({state:"detached"});
      await setup(true);
      assert.equal(await page.locator("dialog").count(),0);
      // A different window and fresh data directory get a new choice.
      await page.evaluate(() => sessionStorage.clear());
      await setup(true);
      await click("standalone");
      await page.locator("dialog").waitFor({state:"detached"});
      await setup(false);
      assert.equal(await page.locator("dialog").count(),0);
      await open();
    }
    await page.locator("#server").waitFor();
    if (web) {
      assert.equal(await page.locator("#backup").isVisible(), false);
      assert.equal(await page.locator("#server").isEditable(), false);
    } else {
      // Say who else could read plain HTTP, except in a VPN's tunnel or on this computer.
      for (const [list, hosts] of Object.entries(homeNetwork)) for (const host of hosts) {
        if (["nearby", "far"].includes(list) || !URL.canParse("http://" + host)) continue;
        if (new URL("http://" + host).hostname !== host.toLowerCase()) continue;
        for (const [address, warned] of [[host + ":8174", list === "home"], ["http://" + host, list === "home"], ["https://" + host, false]]) {
          await page.locator("#server").fill(address);
          assert.equal(await page.locator("#server-open").isVisible(), warned, address);
        }
      }
      // An address that can't work is refused beside its field.
      await page.locator("#server").fill("http://sync.example.org");
      await click("choose");
      await page.locator("#server-error", {hasText:"This address needs HTTPS. Plain HTTP only works on a home network."}).waitFor();
      assert.equal(await page.locator("#server").getAttribute("aria-invalid"), "true");
      await page.locator("#server").fill("https://sync.example.org");
      assert.equal(await page.locator("#server-error").isVisible(), false);
    }
    // Going back leaves the pairing in place and sends nothing.
    await click("choose");
    await heading("Review First Sync");
    assert.match(await page.locator("#review").innerText(), /Nothing changes until you apply this transfer/);
    assert(await focused("nt-sync-title"));
    await click("back");
    await page.locator("#state", {hasText:"Ready for your first sync"}).waitFor();
    for (const id of ["automatic", "now"]) assert.equal(await page.locator("#" + id).isVisible(),false);
    assert.deepEqual(await calls("syncApply"),[]);
    await click("preview");
    await page.locator("#apply").waitFor();
    assert.equal(await page.locator("#automatic").isVisible(),false);
    await click("apply");
    await page.locator("output", {hasText:"Sync complete"}).waitFor();
    assert.match(await output(), /2 sent · 1 received/);
    assert.deepEqual(await calls("syncApply"),[["syncApply","test",null]]);
    assert.equal(await page.evaluate(() => window.diaryMode), "Manual sync");
    await page.locator("#automatic").check();
    assert.equal(await page.evaluate(() => window.diaryMode), "Automatic sync");
    await click("done");
    await page.locator("dialog").waitFor({state:"detached"});
    // Keep IPC time between assertions out of the 2499/2500 ms boundary.
    await page.clock.pauseAt(new Date(await page.evaluate(() => Date.now() + 100)));
    await event("nutriterm-edited");
    await page.clock.fastForward(3000);
    assert.deepEqual(await calls("syncAuto"),[["syncAuto","pair-1"]]);
    const refreshes = () => page.evaluate(() => window.refreshes);
    assert.deepEqual(await refreshes(), ["nutriterm-refresh", "nutriterm-refresh"]);
    await event("focus");
    assert.equal((await refreshes()).length, 2);
    await page.evaluate(() => window.version++);
    await event("focus");
    assert.deepEqual(await refreshes(), Array(3).fill("nutriterm-refresh"));
    // An edit made just before leaving is sent then. Nothing else is.
    const hide = hidden => page.evaluate(hidden => {
      Object.defineProperty(document, "hidden", { configurable: true, get: () => hidden });
      document.dispatchEvent(new Event("visibilitychange"));
    }, hidden);
    await hide(true);
    await page.clock.fastForward(1500);
    assert.equal((await calls("syncAuto")).length, 1);
    await event("nutriterm-edited");
    await hide(true);
    await page.clock.fastForward(1);
    assert.equal((await calls("syncAuto")).length, 2);
    await hide(false);
    await page.evaluate(() => {
      window.calls = window.calls.filter(([method]) => method !== "syncAuto").concat([["syncAuto"]]);
    });
    await page.evaluate(() => window.outcome = "diary");
    await page.clock.fastForward(1500);
    assert.equal((await calls("syncAuto")).length, 2);
    await page.evaluate(() => window.outcome = "server");
    await page.clock.fastForward(2499);
    assert.equal((await calls("syncAuto")).length, 2);
    await page.clock.fastForward(1);
    assert.equal((await calls("syncAuto")).length, 3);
    assert.deepEqual(await page.evaluate(() => window.syncStates.slice(-2)), ["Changes pending", "Changes pending"]);
    await page.evaluate(() => window.outcome = "busy");
    await page.clock.fastForward(2500);
    assert.equal((await calls("syncAuto")).length, 4);
    assert.equal(await page.evaluate(() => window.syncStates.at(-1)), "Changes pending");
    await page.evaluate(() => window.outcome = "ok");
    await page.clock.fastForward(2500);
    assert.equal((await calls("syncAuto")).length, 5);
    assert.equal(await page.evaluate(() => window.syncStates.at(-1)), "");
    // A transfer can take minutes. The settings open without waiting for it
    // and show its result when it ends.
    await page.evaluate(() => window.outcome = "slow");
    await event("nutriterm-edited");
    await page.clock.fastForward(2500);
    assert.equal((await calls("syncAuto")).length, 6);
    await open();
    assert.match(await page.locator("#address").innerText(), /sync\.example\.org/);
    assert(await page.locator("#done").isEnabled());
    assert.match(await page.locator("#last").innerText(), /Changes pending/);
    if (!web) {
      // Tabs only read. A slow count leaves the panel usable, and one from
      // an earlier visit never replaces a newer result.
      const tab = name => page.locator('.tabs [aria-controls="' + name + '"]').click();
      await tab("transfer");
      assert(await page.locator("#import-folder").isEnabled());
      await hold("toolsSources");
      await tab("catalogs");
      assert.match(await page.locator("#counting").innerText(), /Counting foods/);
      assert(await page.locator("#install").isEnabled());
      assert(await page.locator("#done").isEnabled());
      await tab("storage");
      await release("toolsSources");
      await tab("catalogs");
      assert.equal(await page.locator("#sources dd").innerText(), "45");
      assert.equal(await page.locator("#counting").isVisible(), false);
      await tab("storage");
      assert.equal(await output(), "");
    }
    // An action waits for the transfer. Closing the panel withdraws it.
    const previews = (await calls("syncPreview")).length;
    for (const close of [() => page.keyboard.press("Escape"), () => click("done"), () => click("close"), () => page.mouse.click(3, 3)]) {
      await click("preview");
      assert.match(await output(), /Finishing the current sync/);
      assert.equal(await page.locator("#now").isEnabled(), false);
      await close();
      await closed();
      await open();
      await page.locator("#preview:enabled").waitFor();
    }
    await click("preview");
    assert.equal((await calls("syncPreview")).length, previews);
    await hold("syncPreview");
    await page.evaluate(() => window.finish());
    assert.doesNotMatch(await page.locator("#last").innerText(), /Changes pending/);
    // Only the open panel's action starts. It then holds the panel open,
    // even against a second Escape.
    assert.equal((await calls("syncPreview")).length, previews + 1);
    assert.match(await output(), /Checking for changes/);
    for (const id of ["done", "close"]) assert.equal(await page.locator("#" + id).isEnabled(), false);
    await page.mouse.click(3, 3);
    await page.keyboard.press("Escape");
    await page.keyboard.press("Escape");
    assert.equal(await page.locator("dialog[open]").count(), 1);
    await release("syncPreview");
    assert.match(await page.locator("#summary").innerText(), /2\s+To send\s+1\s+To receive/);
    await heading("Review Changes");
    await click("close");
    await closed();
    // Optional foods load on their own. Late results stay out of a closed panel.
    const checks = (await calls("optionalFoods")).length;
    await hold("optionalFoods");
    await open();
    await page.locator("#preview:enabled").waitFor();
    assert(await page.locator("#done").isEnabled());
    assert.equal(await output(), "");
    await click("done");
    await closed();
    await release("optionalFoods");
    await hold("syncStatus");
    await open();
    assert(await page.locator("#done").isEnabled());
    assert.equal(await page.locator("#backup").isEnabled(), false);
    await page.keyboard.press("Escape");
    await closed();
    await release("syncStatus");
    assert.equal((await calls("optionalFoods")).length, checks + 1);
    assert.equal((await calls("syncAuto")).length, 6);
    await page.evaluate(() => window.outcome = "offline");
    await event("online");
    await page.clock.fastForward(2000);
    assert.equal(await page.evaluate(() => window.syncStates.at(-1)), "Sync delayed");
    await event("nutriterm-edited");
    assert.equal(await page.evaluate(() => window.syncStates.at(-1)), "Sync delayed");
    await open();
    assert.match(await page.locator("#state").innerText(),/Sync delayed\s+offline/);
    await page.locator("#now:enabled", {hasText:"Retry sync"}).waitFor();
    await click("done");
    await closed();
    await page.evaluate(() => window.outcome = "review");
    await page.clock.fastForward(16000);
    assert.equal((await calls("syncAuto")).length,8);
    await page.clock.fastForward(65000);
    assert.equal((await calls("syncAuto")).length,8);
    await open();
    assert.match(await page.locator("#state").innerText(),/Changes to review/);
    await click("preview");
    await heading("Resolve Conflicts");
    assert.match(await page.locator("#left").innerText(),/2 left · 0 of 2/);
    assert.doesNotMatch(await page.locator("#review").innerText(),/To send|To receive/);
    assert.match(await page.locator("#review").innerText(),/including deletions\. Keep a meal and its entries on the same side/);
    // With choices left, the button goes to the next one instead.
    await page.locator("#apply", {hasText:"Next unresolved"}).click();
    assert(await option(0, "local").evaluate(node => node === document.activeElement));
    assert.equal(await page.locator(".missing:visible").count(), 2);
    await option(0, "local").click();
    await click("apply");
    assert(await option(1, "local").evaluate(node => node === document.activeElement));
    assert.equal(await page.locator(".missing:visible").count(), 1);
    assert.deepEqual([(await calls("syncPlan")).length, (await calls("syncApply")).length],[0,1]);
    await option(1, "remote").click();
    await page.locator("#apply", {hasText:"Review choices"}).click();
    await heading("Review Choices");
    assert.equal((await calls("syncApply")).length,1);
    assert.match(await page.locator("#summary").innerText(),
      web ? /2 in the web diary and 1 on the server/ : /3 records will be removed\s+2 on this device and 1 on the server/);
    assert.match(await page.locator("#summary").innerText(),/2\s+To send\s+1\s+To receive/);
    // Editing keeps the choices and asks for the final counts again.
    await page.locator("#cancel", {hasText:"Edit choices"}).click();
    await heading("Resolve Conflicts");
    assert.deepEqual([await pressed(0, "local"), await pressed(1, "remote")], [true, true]);
    await click("apply");
    await page.locator("#apply", {hasText:"Confirm removals and sync"}).click();
    await page.locator("output", {hasText:"Sync complete"}).waitFor();
    assert.deepEqual((await calls("syncApply")).at(-1),["syncApply","test",{"note/a":"local","note/b":"remote"}]);
    assert.equal(await page.locator("#state").isVisible(),false);
    // Removals alone are still confirmed on their own.
    await page.evaluate(() => window.outcome = "removals");
    await click("preview");
    await heading("Review Removals");
    assert.match(await page.locator("#summary").innerText(),/1 record will be removed/);
    await page.locator("#apply", {hasText:"Confirm removals and sync"}).waitFor();
    await click("cancel");
    assert(await focused("preview"));
    assert.equal((await calls("syncApply")).length,2);
    await page.evaluate(() => window.outcome = "many");
    await click("preview");
    assert.equal(await page.locator("#choices .row").count(),4);
    assert.equal(await page.locator("#range").innerText(),"1–4 of 103");
    assert.equal(await page.locator("#previous").isEnabled(),false);
    // Named after what it is, or by its key when nothing names it.
    assert.match(await page.locator("#choices .row").nth(0).innerText(),/^Apple\s*Lunch · Dec 26\s+(Web diary|This device)\s+Apple\s+Server\s+Deleted$/);
    assert.match(await page.locator("#choices .row").nth(1).innerText(),/^entry\/1\s/);
    // Each side shows only what differs, with its unit, and no field twice.
    assert.match(await page.locator("#choices .row").nth(2).innerText(),/^Weight\s*Dec 23\s+(Web diary|This device)\s+69\.9 kg\s+Server\s+70\.1 kg$/);
    assert.match(await page.locator("#choices .row").nth(3).innerText(),
      /^Oats, raw\s*Breakfast · Dec 24\s+(Web diary|This device)\s+Breakfast · 65 g\s+Server\s+Snacks · 80 g$/);
    assert(await page.locator(".nt-sync").evaluate(d => d.scrollWidth <= d.clientWidth + 1));
    await page.locator("#prefer").selectOption("local");
    assert.match(await page.locator("#left").innerText(),/All chosen · 103 of 103/);
    for (let i = 0; i < 12; i++) await click("next");
    assert.equal(await page.locator("#range").innerText(),"49–52 of 103");
    // Choosing the same side again clears it. The button finds it from any page.
    await option(2, "local").click();
    for (let i = 0; i < 13; i++) await click("next");
    assert.equal(await page.locator("#choices .row").count(),3);
    assert.equal(await page.locator("#next").isEnabled(),false);
    assert(await option(0, "local").evaluate(node => node === document.activeElement));
    await option(2, "remote").click();
    await click("previous");
    await click("next");
    assert(await pressed(2, "remote"));
    await page.locator("#apply", {hasText:"Next unresolved"}).click();
    assert.equal(await page.locator("#range").innerText(),"49–52 of 103");
    assert(await option(2, "local").evaluate(node => node === document.activeElement));
    await option(2, "remote").click();
    await click("apply");
    await heading("Review Choices");
    assert.equal(await page.locator("#range").innerText(),"1–4 of 103");
    // Another choice needs new counts before it can be applied.
    await option(1, "remote").click();
    await heading("Resolve Conflicts");
    await page.locator("#apply", {hasText:"Review choices"}).click();
    assert.equal((await calls("syncApply")).length,2);
    await page.locator("#apply", {hasText:"Confirm removals and sync"}).click();
    await page.locator("output", {hasText:"Sync complete"}).waitFor();
    const resolved = (await calls("syncApply")).at(-1)[2];
    assert.equal(Object.keys(resolved).length,103);
    assert.deepEqual(Object.keys(resolved).filter(key => resolved[key] === "remote").sort(),["entry/1","entry/102","entry/50"]);
    // A failed check leaves the offer out and the rest of the panel usable.
    assert.equal(await page.locator("#portable").isVisible(),false);
    await click("done");
    await page.locator("dialog").waitFor({state:"detached"});
    await page.evaluate(() => window.foods = Array.from({length:7}, (_,i) => ({source:"branded",id:String(i),name:"<b>Snack " + i})));
    await open();
    await page.locator("#portable").waitFor();
    assert.match(await page.locator("#portable-note").innerText(),/7 foods need an optional catalog/);
    await click("review-foods");
    await heading("Review Custom Copies");
    assert.deepEqual(await calls("portableFoods"),[["portableFoods",false]]);
    assert.match(await page.locator("#copies").innerText(),
      /<b>Snack 4\s+and 2 more\s+9\s+Diary entries\s+2\s+Template items\s+1\s+Recipe ingredient\s+This clears undo history\s+Save a backup before continuing/);
    assert.equal(await page.locator("#backup-first").isVisible(), !web);
    assert(await page.locator(".nt-sync").evaluate(d => d.scrollWidth <= d.clientWidth + 1));
    await click("close");
    await page.locator("dialog").waitFor({state:"detached"});
    // Closing the panel or going back withdraws the pending confirmation.
    await open();
    await click("review-foods");
    await click("back");
    assert(await focused("review-foods"));
    await click("review-foods");
    await page.locator("#copy-foods", {hasText:"Use custom copies"}).click();
    await page.locator("#portable").waitFor({state:"hidden"});
    assert.match(await output(),/7 custom foods created/);
    assert.deepEqual(await calls("portableFoods"),[["portableFoods",false],["portableFoods",false],["portableFoods",false],["portableFoods",true]]);
    await click("disconnect");
    await heading("Disconnect Server");
    assert.match(await page.locator("#leave").innerText(),/sync\.example\.org\s+Both diaries stay intact\..*\s+Revoke access separately/);
    await click("cancel");
    assert(await focused("disconnect"));
    await click("disconnect");
    assert.equal((await calls("syncDisconnect")).length,0);
    await page.evaluate(() => window.repair());
    await click("leave-server");
    assert.match(await output(), /Pairing changed/);
    await click("disconnect");
    await click("leave-server");
    assert.equal(await page.evaluate(() => window.diaryMode), "Standalone");
    assert.deepEqual(await calls("syncDisconnect"), [["syncDisconnect","pair-1"],["syncDisconnect","pair-2"]]);
    assert.equal(await page.locator("#disconnect").isVisible(),false);
    await page.evaluate(() => window.outcome = "ok");
    if (!web) await page.locator("#server").fill("https://sync.example.org");
    await click("choose");
    await heading("Review First Sync");
    assert.equal(await page.locator("#automatic").isVisible(),false);
    await click("close");
    await event("online");
    await page.clock.fastForward(65000);
    assert.equal((await calls("syncAuto")).length,8);
    assert.deepEqual(errors,[]);
    console.log("Mode chooser, preview, retry, review, disconnect and new pairing passed", web ? "web" : "desktop");
    await page.close();
  }
} finally { await browser.close(); }
