// Exercise the launcher from outside the extracted directory. All browser
// and sync state lives in the disposable working directory set by verify.py.
import { strict as assert } from "node:assert";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import {
  existsSync, mkdtempSync, readFileSync, readdirSync, realpathSync, renameSync, statSync, symlinkSync,
  writeFileSync,
} from "node:fs";
import { connect, createServer } from "node:net";
import { networkInterfaces } from "node:os";
import { resolve, join } from "node:path";
import { createInterface } from "node:readline";
import { chromium } from "@playwright/test";

// The launcher writes the real folder into the service, even behind a link.
const kit = realpathSync(process.argv[2]);
const command = join(kit, "start");
const fixture = mkdtempSync(resolve("private folder."));
const home = join(fixture, "NutritermServer");
const browser = await chromium.launch();
const day = "2031-06-11";
const errors = [];
const env = { ...process.env, HOME: fixture };
delete env.NUTRITERM_SERVER_HOME;
let child, exit;

function run(args, ok = true) {
  const result = spawnSync(command, args, { cwd: fixture, env, timeout: 60000, encoding: "utf8" });
  if (result.error) throw result.error;
  if (ok && result.status !== 0) console.error(result.stderr);
  assert.equal(result.status === 0, ok, args[0]);
  return result.stdout;
}

function refused(args, reason) {
  const result = spawnSync(command, args, { cwd: fixture, env, timeout: 60000, encoding: "utf8" });
  if (result.error) throw result.error;
  assert.notEqual(result.status, 0, args.join(" "));
  assert.match(result.stderr, reason);
}

// A refused or finished run must not leave a partial file or folder around.
const leftovers = () => readdirSync(fixture).filter(name => /unfinished|restoring/.test(name));
const members = file => spawnSync("tar", ["-tzf", file], { encoding: "utf8" }).stdout.split("\n");
const synced = store => JSON.parse(readFileSync(join(store, "sync/diary.json"), "utf8"));

async function ports() {
  const web = createServer(), sync = createServer();
  for (const server of [web, sync]) {
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
  }
  env.NUTRITERM_PORT = String(sync.address().port);
  env.NUTRITERM_WEB_PORT = String(web.address().port);
  await Promise.all([web, sync].map(server => new Promise(done => server.close(done))));
}

async function shutdown() {
  if (!child) return;
  if (child.exitCode === null && child.signalCode === null) child.kill("SIGINT");
  await exit;
  child = undefined;
}

async function launch(args, message) {
  child = spawn(command, args, { cwd: fixture, env, stdio: ["ignore", "pipe", "inherit"] });
  exit = once(child, "exit");
  const lines = createInterface({ input: child.stdout }), said = [];
  await Promise.race([
    new Promise(done => lines.on("line", line => { said.push(line); if (line.startsWith(message)) done(); })),
    exit.then(() => { throw Error("Launcher stopped before startup completed."); }),
  ]);
  return said;
}

async function open(store, standalone = false) {
  const origin = "http://127.0.0.1:" + env.NUTRITERM_WEB_PORT;
  await launch(standalone ? ["web"] : [], "Nutriterm ready at " + origin);
  assert.equal((await fetch(origin + "/healthz")).status, 204);
  assert.equal(statSync(store).mode & 0o777, 0o700);
  for (const file of standalone ? ["browser.key"] : ["browser.key", "webhost.token"]) {
    assert.equal(statSync(join(store, file)).mode & 0o777, 0o600);
  }
  const page = await browser.newPage();
  page.setDefaultTimeout(20000);
  page.on("pageerror", error => errors.push(error.message));
  await page.goto(origin + "/?tab=diary&date=" + day);
  assert.match(await page.locator("#nt-source").textContent(), /AGPLv3/);
  for (const file of ["RENDERER-LICENSES.txt", "fonts/OFL-JetBrainsMono.txt",
                      "fonts/OFL-VT323.txt", "media/OFL-Inter.txt"]) {
    assert.equal(await page.locator(`#nt-unlock a[href="/${file}"]`).count(), 1);
    const response = await fetch(origin + "/" + file, { redirect: "error" });
    assert.equal(response.status, 200);
    assert(Buffer.from(await response.arrayBuffer()).equals(readFileSync(join(kit, "assets", file))));
  }
  await page.locator("#nt-file").setInputFiles(join(store, "browser.key"));
  await page.locator("#nt-unlock").waitFor({ state: "detached" });
  await page.locator("main h1").first().waitFor();
  const call = (method, ...args) => page.evaluate(
    payload => window.__TAURI__.core.invoke("local", payload), { method, args });
  return { page, call };
}

async function pair(page, store, keepWeb = false) {
  await page.locator("#hosted").click();
  const files = page.waitForEvent("filechooser");
  await page.locator(".nt-sync #choose").click();
  await (await files).setFiles(join(store, "webhost.token"));
  if (keepWeb) {
    // Both copies have a time for the same meal.
    await page.locator(".nt-sync #left", { hasText: "1 left" }).waitFor();
    await page.locator(".nt-sync #prefer").selectOption({ label: "Keep all from web diary" });
    await page.locator(".nt-sync #apply", { hasText: "Review choices" }).click();
    await page.locator(".nt-sync #apply", { hasText: "Apply changes" }).click();
  } else {
    await page.locator(".nt-sync #apply").click();
  }
  await page.locator(".nt-sync #automatic").waitFor();
  await page.locator(".nt-sync #done").click();
}

try {
  await ports();
  const originalPorts = { NUTRITERM_PORT: env.NUTRITERM_PORT, NUTRITERM_WEB_PORT: env.NUTRITERM_WEB_PORT };
  assert.match(run(["help"]), /Web and Sync/);
  assert(!existsSync(home));
  const first = await open(home);
  run([], false);
  await pair(first.page, home);
  const endpoint = "http://127.0.0.1:" + env.NUTRITERM_PORT;
  const health = await fetch(endpoint + "/healthz", { redirect: "error" });
  assert.match(health.headers.get("link"), /<\/source\.zip>/);
  const source = await fetch(endpoint + "/source.zip", {
    headers: { Authorization: "Bearer " + readFileSync(join(home, "webhost.token"), "utf8").trim() },
    redirect: "error",
  });
  assert.equal(source.status, 200);
  assert.equal(source.headers.get("content-type"), "application/zip");
  writeFileSync("source.zip", Buffer.from(await source.arrayBuffer()), { flag: "wx", mode: 0o600 });
  await first.call("setDailyMealTime", day, "Breakfast", "07:45");
  const pairing = (await first.call("syncStatus")).pairingId;
  assert((await first.call("syncNow", pairing)).applied);
  run(["pair", "desk"]);
  run(["pair", "desk"], false);
  assert.match(run(["devices"]), /desk/);
  run(["revoke", "desk"]);
  assert.equal(run(["devices"]).trim(), "webhost");
  const snapshot = join(fixture, "new backup.json");
  assert.match(run(["backup-sync", snapshot]), /haven't synced/);
  run(["backup-sync", snapshot], false);
  refused(["restore-sync", snapshot], /already has data/);
  // Leave one edit unsynced. Only the full backup may claim to hold it.
  await first.call("setDailyMealTime", day, "Lunch", "12:30");
  const full = join(fixture, "full backup.tar.gz");
  refused(["backup", full], /running/);
  assert(!existsSync(full));
  await first.page.close();
  await shutdown();

  refused(["backup", join(fixture, "old name.json")], /backup-sync/);
  refused(["backup", join(home, "inside.tar.gz")], /outside/);
  refused(["backup", join(fixture, "missing", "backup.tar.gz")], /existing folder/);
  const atBackup = synced(home);
  // A full restore must not inherit release checks. A recent attempt keeps
  // the original host offline when we reopen it in this test.
  writeFileSync(join(home, "diary/web-updates.json"),
    JSON.stringify({ enabled: true, attempted: Math.floor(Date.now() / 1000) }), { flag: "wx" });
  writeFileSync(join(home, "diary/web-barcodes.json"), JSON.stringify({ always: true }), { flag: "wx" });
  writeFileSync(join(home, "diary/web-assistants.json"), JSON.stringify({ utc_offset: 0, keys: [] }), { flag: "wx" });
  assert.match(run(["backup", full]), /Saved everything/);
  assert.equal(statSync(full).mode & 0o777, 0o600);
  for (const file of ["browser.key", "webhost.token", "diary/diary.sqlite3", "sync/diary.json"]) {
    assert(members(full).includes("./" + file), file);
  }
  const original = readFileSync(full);
  refused(["backup", full], /already exists/);
  assert(readFileSync(full).equals(original));
  run(["backup"]);
  assert.equal(readdirSync(fixture).filter(name => /^nutriterm-backup-.*\.tar\.gz$/.test(name)).length, 1);
  refused(["restore", full], /already has data/);
  assert.deepEqual(leftovers(), []);
  console.log("Full backup held the unsynced edit, refused a running server and replaced nothing.");

  const reopened = await open(home);
  // Only a kit built with the release key can install updates itself.
  const { installs, ...updates } = await reopened.call("updateStatus");
  assert.deepEqual(updates, { enabled: true, due: false });
  assert.equal(typeof installs, "boolean");
  console.log(installs ? "This kit can install updates." : "This kit only links to new releases.");
  assert.equal((await reopened.call("day", day)).tables.daily_meals[0].meal_time, "07:45");
  assert((await reopened.call("syncNow", (await reopened.call("syncStatus")).pairingId)).applied);
  await reopened.page.close();
  await shutdown();
  console.log("Launcher, unlock, first transfer, pair, revoke, backup, duplicate checks and restart passed.");

  env.NUTRITERM_SERVER_HOME = join(fixture, "Recovered folder");
  await ports();
  const cut = join(fixture, "cut short.tar.gz");
  writeFileSync(cut, original.subarray(0, original.length >> 1), { flag: "wx" });
  refused(["restore", cut], /damaged/);
  refused(["restore", snapshot], /restore-sync/);
  assert.deepEqual(readdirSync(env.NUTRITERM_SERVER_HOME), []);
  const previous = readFileSync(join(home, "webhost.token"), "utf8").trim();
  run(["restore", full]);
  assert(readFileSync(full).equals(original));
  assert.deepEqual(leftovers(), []);
  assert.deepEqual(readdirSync(env.NUTRITERM_SERVER_HOME).sort(), ["browser.key", "diary", "sync"]);
  assert(!existsSync(join(env.NUTRITERM_SERVER_HOME, "diary/sync.json")));
  assert(!existsSync(join(env.NUTRITERM_SERVER_HOME, "diary/web-updates.json")));
  assert(!existsSync(join(env.NUTRITERM_SERVER_HOME, "diary/web-barcodes.json")));
  assert(!existsSync(join(env.NUTRITERM_SERVER_HOME, "diary/web-assistants.json")));
  assert.deepEqual(synced(env.NUTRITERM_SERVER_HOME).records, atBackup.records);
  assert.notEqual(synced(env.NUTRITERM_SERVER_HOME).diary_id, atBackup.diary_id);
  assert.equal(run(["devices"]).trim(), "");
  const whole = await open(env.NUTRITERM_SERVER_HOME);
  assert.equal((await whole.call("updateStatus")).enabled, false);
  const times = async view => Object.fromEntries(
    (await view.call("day", day)).tables.daily_meals.map(meal => [meal.meal_name, meal.meal_time]));
  const restored = await times(whole);
  assert.equal(restored.Breakfast, "07:45");
  assert.equal(restored.Lunch, "12:30");
  const old = await fetch("http://127.0.0.1:" + env.NUTRITERM_PORT + "/v1/diary",
    { headers: { Authorization: "Bearer " + previous } });
  assert.equal(old.status, 401);
  await whole.page.locator("#standalone").click();
  await whole.page.close();
  await shutdown();

  // Check the side copy first. Pair only after returning to the original address.
  const retained = home + "-old";
  const originalId = synced(home).diary_id;
  renameSync(home, retained);
  renameSync(env.NUTRITERM_SERVER_HOME, home);
  delete env.NUTRITERM_SERVER_HOME;
  Object.assign(env, originalPorts);
  const primary = await open(home);
  assert.deepEqual(await times(primary), restored);
  await primary.call("setDailyMealTime", day, "Breakfast", "08:00");
  await pair(primary.page, home, true);
  assert.deepEqual(await times(primary), { ...restored, Breakfast: "08:00" });
  for (const time of ["08:00", "12:30"]) {
    assert(JSON.stringify(synced(home).records).includes(time), time);
  }
  assert.equal(synced(retained).diary_id, originalId);
  assert.notEqual(synced(home).diary_id, originalId);
  await primary.page.close();
  await shutdown();
  console.log("Restored beside the original, checked both edits and paired at the original address.");

  env.NUTRITERM_SERVER_HOME = join(fixture, "Copy of sync");
  await ports();
  run(["restore-sync", snapshot]);
  const recovered = await open(env.NUTRITERM_SERVER_HOME);
  // The server never saw this one. Nothing disagrees, so it joins the day.
  await recovered.call("setDailyMealTime", day, "Lunch", "12:30");
  await pair(recovered.page, env.NUTRITERM_SERVER_HOME);
  assert.deepEqual(await times(recovered), restored);
  assert(JSON.stringify(synced(env.NUTRITERM_SERVER_HOME).records).includes("12:30"));
  await recovered.page.close();
  await shutdown();

  env.NUTRITERM_SERVER_HOME = join(fixture, "Standalone");
  const local = await open(env.NUTRITERM_SERVER_HOME, true);
  await local.page.locator("#standalone").click();
  assert.equal((await local.call("syncStatus")).allowedServer, null);
  assert(!existsSync(join(env.NUTRITERM_SERVER_HOME, "sync")));
  await local.call("setDailyMealTime", day, "Dinner", "19:15");
  refused(["backup", join(fixture, "too early.tar.gz")], /running/);
  await local.page.close();
  await shutdown();
  // Sync has nothing here. Its snapshot must not pass for a diary backup.
  const alone = join(fixture, "web only.tar.gz");
  refused(["backup-sync", join(fixture, "nothing.json")], /full backup/);
  assert(!existsSync(join(fixture, "nothing.json")));
  // Someone may keep the diary on another disk and link to it.
  const elsewhere = join(fixture, "Other disk");
  renameSync(join(env.NUTRITERM_SERVER_HOME, "diary"), elsewhere);
  symlinkSync(elsewhere, join(env.NUTRITERM_SERVER_HOME, "diary"));
  run(["backup", alone]);
  assert(members(alone).includes("./diary/diary.sqlite3"));
  env.NUTRITERM_SERVER_HOME = join(fixture, "Standalone again");
  await ports();
  run(["restore", alone]);
  assert(!existsSync(join(env.NUTRITERM_SERVER_HOME, "sync")));
  const again = await open(env.NUTRITERM_SERVER_HOME, true);
  assert.equal((await times(again)).Dinner, "19:15");
  // Web copies its diary soon after it starts. Go back to that copy.
  let days = [];
  for (let i = 0; i < 60 && !days.length; i++) {
    await new Promise(done => setTimeout(done, 1000));
    days = (await again.call("automaticBackups")).days;
  }
  assert.equal(days.length, 1);
  await again.call("setDailyMealTime", day, "Dinner", "21:00");
  await again.page.close();
  await shutdown();
  const plain = join(fixture, "plain.tar.gz"), dated = join(fixture, "dated.tar.gz");
  refused(["backup", "2000-01-01", dated], new RegExp("has:\n" + days[0]));
  run(["backup", plain]);
  run(["backup", days[0], dated]);
  for (const file of [plain, dated]) {
    assert.equal(members(file).filter(name => name === "./diary/diary.sqlite3").length, 1);
    assert(!members(file).some(name => name.includes("automatic-backups")));
  }
  env.NUTRITERM_SERVER_HOME = join(fixture, "Earlier day");
  await ports();
  run(["restore", dated]);
  const earlier = await open(env.NUTRITERM_SERVER_HOME, true);
  assert.equal((await times(earlier)).Dinner, "19:15");
  await earlier.page.close();
  await shutdown();
  console.log("Restored into a fresh diary, verified synced meal time and recovered Web alone.");

  env.NUTRITERM_SERVER_HOME = join(fixture, "Sync alone");
  await launch(["sync"], "Sync address");
  run(["pair", "classic"]);
  assert.equal(run(["devices"]).trim(), "classic");
  assert.equal((await fetch("http://127.0.0.1:" + env.NUTRITERM_PORT + "/healthz")).status, 204);
  assert(!existsSync(join(env.NUTRITERM_SERVER_HOME, "browser.key")));
  await shutdown();
  console.log("Sync-only launch, device pairing and health check passed.");

  // Other devices at home connect over plain HTTP, but only after --home.
  const address = spawnSync(join(kit, "nutriterm-sync"), ["address"], { encoding: "utf8" }).stdout.trim();
  assert(Object.values(networkInterfaces()).flat().some(one => one.address === address), address);
  const opens = port => new Promise(done => {
    const socket = connect(port, address, () => { socket.destroy(); done(true); });
    socket.on("error", () => done(false));
  });
  env.NUTRITERM_SERVER_HOME = join(fixture, "At home");
  await ports();
  await launch([], "Nutriterm ready at");
  assert.deepEqual([await opens(env.NUTRITERM_WEB_PORT), await opens(env.NUTRITERM_PORT)], [false, false]);
  await shutdown();
  const said = await launch(["--home"], "Nutriterm ready at http://127.0.0.1:" + env.NUTRITERM_WEB_PORT);
  const near = "http://" + address + ":";
  for (const line of ["Sync address  " + near + env.NUTRITERM_PORT, "Web address  " + near + env.NUTRITERM_WEB_PORT,
                      "Plain HTTP isn’t encrypted. Others on your network could read your diary."]) {
    assert(said.includes(line), said.join("\n"));
  }
  assert.equal((await fetch(near + env.NUTRITERM_PORT + "/healthz")).status, 204);
  const visitor = await browser.newPage();
  visitor.setDefaultTimeout(20000);
  visitor.on("pageerror", error => errors.push(error.message));
  await visitor.goto(near + env.NUTRITERM_WEB_PORT + "/?tab=diary&date=" + day);
  assert.equal(await visitor.evaluate(() => isSecureContext), false);
  await visitor.locator("#nt-file").setInputFiles(join(env.NUTRITERM_SERVER_HOME, "browser.key"));
  await visitor.locator("#nt-unlock").waitFor({ state: "detached" });
  await visitor.locator("main h1").first().waitFor();
  const ask = (method, ...args) => visitor.evaluate(
    payload => window.__TAURI__.core.invoke("local", payload), { method, args });
  await ask("setDailyMealTime", day, "Dinner", "18:20");
  await pair(visitor, env.NUTRITERM_SERVER_HOME);
  assert(JSON.stringify(synced(env.NUTRITERM_SERVER_HOME).records).includes("18:20"));
  await visitor.close();
  await shutdown();
  assert(run(["service-file", "--home"]).includes('Environment="NUTRITERM_LISTEN=0.0.0.0"'));
  assert(!run(["service-file"]).includes("NUTRITERM_LISTEN"));
  env.NUTRITERM_LISTEN = "8.8.8.8";
  refused(["service-file"], /home network/);
  delete env.NUTRITERM_LISTEN;
  env.NUTRITERM_SERVER_HOME = join(fixture, "Sync alone");
  console.log("Another device at home opened Web and synced, only after --home.");

  // Print a service without installing it. Its paths can contain spaces.
  const unit = run(["service-file"]);
  assert(unit.includes(`Environment="NUTRITERM_SERVER_HOME=${env.NUTRITERM_SERVER_HOME}"`));
  assert(unit.includes(`ExecStart="${command}"`));
  writeFileSync("nutriterm.service", unit, { flag: "wx" });
  if (spawnSync("systemd-analyze", ["--version"]).status === 0) {
    const check = spawnSync("systemd-analyze", ["--user", "verify", "./nutriterm.service"], { encoding: "utf8" });
    assert.equal(check.status, 0, check.stderr);
    assert(!/nutriterm\.service/.test(check.stderr), check.stderr);
    console.log("systemd accepted the service file.");
  }
  env.NUTRITERM_SERVER_HOME = join(fixture, 'Quoted "folder"');
  refused(["service-file"], /without quotes/);
  env.NUTRITERM_SERVER_HOME = join(fixture, "Never started");
  refused(["backup"], /no Nutriterm data/);
  assert(!existsSync(env.NUTRITERM_SERVER_HOME));

  // The launcher forwards an HTTPS origin and keeps the source link rule.
  env.NUTRITERM_WEB_ORIGIN = "https://diary.invalid";
  await ports();
  refused(["web"], /NUTRITERM_SOURCE_URL/);
  env.NUTRITERM_SOURCE_URL = "https://source.invalid/nutriterm.tar.gz";
  await launch(["web"], "Nutriterm ready at https://diary.invalid");
  await shutdown();
  console.log("Service file, missing data folder and HTTPS origin checks passed.");
  assert.deepEqual(errors, []);
} finally {
  await shutdown();
  await browser.close();
}
