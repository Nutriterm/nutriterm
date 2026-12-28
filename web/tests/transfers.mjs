// A large diary on its way through the web host: long charts, a first upload
// and a first download. Meanwhile other tabs, and the same one, keep reading
// and saving. Run: node transfers.mjs WEB_EXECUTABLE SYNC_EXECUTABLE ASSETS
import { strict as assert } from "node:assert";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { connect, createServer } from "node:net";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";

const [web, sync, assets] = process.argv.slice(2).map(arg => resolve(arg));
assert(web && sync && assets, "Expected web and sync executables and a renderer directory.");
const days = Number(process.env.DAYS ?? 365);
const fixture = mkdtempSync(resolve("web-transfers-"));
const file = name => join(fixture, name);
const pause = ms => new Promise(done => setTimeout(done, ms));
const date = offset => new Date(Date.UTC(2030, 11, 31) - offset * 864e5).toISOString().slice(0, 10);
const processes = [];
function start(exe, args, env = {}) {
  const child = spawn(exe, args, { cwd: fixture, env: { ...process.env, ...env }, stdio: ["ignore", "pipe", "inherit"] });
  processes.push(child);
  return child;
}
async function startWeb(name, endpoint) {
  const key = file(name + ".key");
  execFileSync(web, ["keygen", key], { stdio: "ignore" });
  const server = start(web, ["--data-dir", file(name), "--port", "0", "--assets", assets, "--key-file", key, "--sync-server", endpoint]);
  const [line] = await once(createInterface({ input: server.stdout }), "line", { signal: AbortSignal.timeout(120000) });
  const origin = line.match(/http:\/\/127\.0\.0\.1:\d+$/)[0];
  const post = (path, body, extra) => fetch(origin + "/api/" + path, {
    method: "POST", headers: { "Content-Type": "application/json", Origin: origin, ...extra }, body,
  });
  const signIn = async () => {
    const { session } = await (await post("unlock", readFileSync(key, "utf8").trim())).json();
    const call = async (method, ...args) => {
      const response = await post("request", JSON.stringify({ method, args }), { Authorization: "Bearer " + session });
      if (!response.ok) throw Error("HTTP " + response.status);
      const { error, value } = await response.json();
      if (error) throw Error(method + ": " + error);
      return value;
    };
    return Object.assign(call, { session, origin, post });
  };
  return signIn;
}
const timed = async work => {
  const from = performance.now();
  const value = await work;
  return { value, ms: Math.round(performance.now() - from) };
};
// Read and save from other tabs until the work is done.
async function beside(label, signIn, work) {
  const [reader, saver] = [await signIn(), await signIn()];
  let running = true;
  const longest = { read: 0, save: 0 };
  const count = { read: 0, save: 0 };
  const keep = async (kind, call) => {
    while (running) {
      longest[kind] = Math.max(longest[kind], (await timed(call())).ms);
      count[kind]++;
      await pause(20);
    }
  };
  const tabs = Promise.all([
    keep("read", () => reader("day", date(3), date(0))),
    keep("read", () => reader("history", date(30), date(0))),
    keep("save", () => saver("addWater", date(2), 1)),
  ]);
  tabs.catch(() => { /* Reported below, with the work's own error first. */ });
  const { value, ms } = await timed(work().finally(() => { running = false; }));
  await tabs;
  console.log("     " + label + ": " + ms + " ms. Meanwhile " + count.read + " reads, longest " + longest.read +
    " ms, and " + count.save + " saves, longest " + longest.save + " ms");
  assert(count.read > 1 && count.save > 0, "nothing ran beside it");
  return { value, ms, longest };
}

try {
  const reservation = createServer().listen(0, "127.0.0.1");
  await once(reservation, "listening");
  const address = "127.0.0.1:" + reservation.address().port;
  await new Promise(done => reservation.close(done));
  const endpoint = "http://" + address;
  const env = { NUTRITERM_SYNC_DATA: file("server"), NUTRITERM_SYNC_LISTEN: address };
  start(sync, ["serve"], env);
  const first = await startWeb("first", endpoint);
  const tab = await first();

  // One full day, copied to all others.
  const foods = await tab("search", "raw", 18);
  assert.equal(foods.length, 18);
  const meals = ["Breakfast", "Lunch", "Dinner", "Snacks"];
  for (const [n, food] of foods.entries()) {
    await tab("addDiaryEntry", { date: date(0), meal: meals[n % 4], food_id: food.id, serving_qty: 1, serving_unit: "g", gram_weight: 40 + n });
  }
  await tab("addActivity", { date: date(0), name: "Synthetic walk", kcal: 90, included: true });
  const seeding = await timed((async () => {
    for (let n = 1; n < days; n++) await tab("copyDayToToday", date(0), date(n));
  })());
  console.log("     " + days + " days with " + (await tab("day", date(5), date(0))).tables.diary_entries.length + " foods each, written in " + seeding.ms + " ms");

  // The same tab saves while its own long chart is still being read.
  const chart = timed(tab("history", date(3650), date(0)));
  await pause(20);
  const save = await timed(tab("addWater", date(1), 1));
  const { ms } = await chart;
  console.log("     a ten-year chart: " + ms + " ms, a save during it: " + save.ms + " ms");
  assert(save.ms < ms / 3, "the save waited for the chart");

  // Choices for thousands of conflicts fit in one request.
  const choices = Object.fromEntries(Array.from({ length: 30000 }, (_, n) => ["diary_entries/00000000-0000-0000-0000-" + String(n).padStart(12, "0"), "remote"]));
  await assert.rejects(tab("syncPlan", "0", choices), /Pair the web host/);
  const tooLong = await tab.post("request", "9".repeat(9 << 20), { Authorization: "Bearer " + tab.session })
    .then(response => response.status, () => "closed");
  assert(tooLong === 413 || tooLong === "closed", "nine MiB: " + tooLong);

  // The start of a long request that never ends.
  const { hostname, port } = new URL(tab.origin);
  const crawl = async session => {
    const socket = connect(port, hostname);
    await once(socket, "connect");
    socket.on("error", () => { /* The host stops at the end. */ });
    socket.write("POST /api/request HTTP/1.1\r\nHost: " + hostname + ":" + port + "\r\nOrigin: " + tab.origin + "\r\nAuthorization: Bearer " +
      session + "\r\nContent-Type: application/json\r\nContent-Length: 500000\r\n\r\n{\"method\":");
    return socket;
  };
  // A stranger is turned away without being listened to.
  const stranger = await crawl("0".repeat(64));
  const [refused] = await once(stranger, "data", { signal: AbortSignal.timeout(5000) });
  assert.match(String(refused), /^HTTP\/1.1 401 /);
  stranger.destroy();
  // One that is signed in holds up nobody. It stays open until the end.
  const slow = await crawl(tab.session);

  for (const name of ["first", "second"]) execFileSync(sync, ["pair", name, file(name + ".token")], { cwd: fixture, env: { ...process.env, ...env }, stdio: "ignore" });
  const pair = async (call, name) => {
    await call("syncConnect", endpoint, readFileSync(file(name + ".token"), "utf8").trim());
    return (await call("syncStatus")).pairingId;
  };
  // A sync asks for another look when the diary changes under it, so the
  // saves beside it stop for the exchange itself.
  const pairing = await pair(tab, "first");
  await beside("reviewing the first upload", first, () => tab("syncPreview", pairing));
  const upload = await tab("syncPreview", pairing);
  const uploaded = await timed(tab("syncApply", upload.preview_id, null));
  assert(uploaded.value.applied && uploaded.value.uploaded > days);
  console.log("     first upload: " + uploaded.ms + " ms for " + uploaded.value.uploaded + " records");

  const second = await startWeb("second", endpoint);
  const other = await second();
  const secondPairing = await pair(other, "second");
  const download = await other("syncPreview", secondPairing);
  const watcher = await second();
  let done = false;
  const reads = [];
  const applying = timed(other("syncApply", download.preview_id, null)).finally(() => { done = true; });
  while (!done) {
    reads.push((await timed(watcher("history", date(30), date(0)))).ms);
    await pause(20);
  }
  const downloaded = await applying;
  assert(downloaded.value.applied && downloaded.value.downloaded > days);
  console.log("     first download: " + downloaded.ms + " ms for " + downloaded.value.downloaded + " records. Meanwhile " + reads.length + " reads, longest " + Math.max(...reads) + " ms");
  assert(reads.length > 2 && Math.max(...reads) < Math.max(1500, downloaded.ms / 2), "reading waited for the download");
  await beside("a sync with nothing new", second, () => other("syncPreview", secondPairing));
  assert.equal((await other("day", date(5), date(0))).tables.diary_entries.length, 18);
  slow.destroy();
  console.log("Long charts and large transfers left the other tabs free.");
} finally {
  await Promise.all(processes.map(async child => {
    if (child.exitCode !== null || child.signalCode !== null) return;
    const gone = once(child, "exit");
    child.kill("SIGTERM");
    await gone;
  }));
  rmSync(fixture, { recursive: true });
}
