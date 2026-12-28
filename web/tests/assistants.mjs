// An assistant's key, made and revoked in Settings. It opens `/mcp` and nothing
// else, and nothing else opens that. Run: node assistants.mjs WEB_EXECUTABLE ASSETS
import { strict as assert } from "node:assert";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { request } from "node:http";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { chromium, firefox, webkit } from "@playwright/test";

const [web, assets] = process.argv.slice(2).map(arg => resolve(arg));
assert(web && assets, "Expected a web executable and a renderer directory.");
const fixture = mkdtempSync(resolve("web-assistants-"));
const file = name => join(fixture, name);
execFileSync(web, ["keygen", file("browser.key")], { stdio: "ignore" });
const host = spawn(web, ["--data-dir", file("diary"), "--port", "0", "--assets", assets,
  "--key-file", file("browser.key")], { stdio: ["ignore", "pipe", "inherit"] });
const engine = { chromium, firefox, webkit }[process.env.BROWSER || "chromium"];
const browser = await engine.launch({ executablePath: process.env.BROWSER_PATH || undefined });
try {
  const [line] = await once(createInterface({ input: host.stdout }), "line", { signal: AbortSignal.timeout(120000) });
  const origin = line.match(/http:\/\/127\.0\.0\.1:\d+$/)[0];
  // Unlike fetch, this can name another host.
  const send = (path, body, headers = {}, method = "POST") => new Promise((done, failed) => {
    const sent = request(origin + path, { method, headers: { "Content-Type": "application/json", ...headers } }, async reply => {
      let text = "";
      for await (const part of reply) text += part;
      done({ status: reply.statusCode, headers: reply.headers, text });
    });
    sent.on("error", failed);
    sent.end(typeof body === "string" ? body : JSON.stringify(body));
  });
  const bearer = key => ({ Authorization: "Bearer " + key });
  const call = (name, args = {}) => ({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name, arguments: args } });
  const ping = { jsonrpc: "2.0", id: 1, method: "ping" };
  const ask = async (key, message, headers) => {
    const reply = await send("/mcp", message, { ...bearer(key), ...headers });
    return { ...reply, body: reply.text ? JSON.parse(reply.text) : null };
  };
  assert.equal((await send("/mcp", ping)).status, 404, "there is nothing here without a key");

  const context = await browser.newContext({ viewport: { width: 1440, height: 1024 }, timezoneId: "Pacific/Auckland" });
  await context.addInitScript(() => localStorage.setItem("nutriterm.welcome.v1", "done"));
  const page = await context.newPage();
  page.setDefaultTimeout(30000);
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  page.on("console", m => { if (m.type() === "error") errors.push(m.text().slice(0, 120)); });
  const session = page.waitForResponse(reply => reply.url().endsWith("/api/unlock"));
  await page.goto(origin + "/?tab=settings");
  await page.locator("#nt-file").setInputFiles(file("browser.key"));
  const { session: token } = await (await session).json();
  const card = page.locator(".local-assistants");
  await card.waitFor();
  const picture = async title => {
    if (process.env.CAPTURE) {
      await card.scrollIntoViewIfNeeded();
      await page.screenshot({ path: join(process.env.CAPTURE, title + ".png"), animations: "disabled" });
    }
  };
  const make = async (name, access) => {
    await card.getByLabel("Assistant name").fill(name);
    if (access) await card.getByLabel("Access").selectOption({ label: access });
    await card.getByRole("button", { name: "Create key" }).click();
    await card.getByText("Copy this key now. It won’t be shown again.").waitFor();
    assert.equal(await card.locator("code").first().innerText(), origin + "/mcp");
    const key = await card.locator("code").last().innerText();
    assert.match(key, /^nutriterm_mcp_[0-9a-f]{64}$/);
    return key;
  };
  const done = () => card.getByRole("button", { name: "Done" }).click();
  await picture("assistants-empty");
  const reader = await make("Kitchen tablet");
  await picture("assistants-key");
  await done();
  const writer = await make("Home server", "Read and log");
  await done();
  assert(!(await page.content()).includes(writer), "a key is shown once");
  assert.deepEqual(await card.locator("dt").allInnerTexts(), ["Kitchen tablet Read only", "Home server Read and log"]);
  await picture("assistants");

  // Each key does what was chosen, whatever it asks for.
  const list = { jsonrpc: "2.0", id: 1, method: "tools/list" };
  const tools = async key => (await ask(key, list)).body.result.tools.map(tool => tool.name);
  assert(!(await tools(reader)).includes("log_water") && (await tools(writer)).includes("log_water"));
  const water = call("log_water", { amount_ml: 250 });
  assert.equal((await ask(reader, water)).body.error.code, -32602);
  const logged = (await ask(writer, water)).body.result.structuredContent;
  const today = await page.evaluate(() => new Date().toLocaleDateString("en-CA"));
  assert.equal(logged.date, today, "today is the browser's");
  const day = await page.evaluate(date => window.__TAURI__.core.invoke("local", { method: "day", args: [date] }), today);
  assert.equal(day.tables.water_log[0].amount_ml, 250, "only one of them logged");

  // Neither key works in the other's place.
  const local = { method: "assistantKeys", args: [] };
  assert.equal((await send("/api/request", local, { Origin: origin, ...bearer(token) })).status, 200);
  for (const key of [reader, writer]) {
    assert.equal((await send("/api/request", local, { Origin: origin, ...bearer(key) })).status, 401);
    assert.notEqual((await send("/api/unlock", key, { Origin: origin })).status, 200);
  }
  const secret = readFileSync(file("browser.key"), "utf8").trim();
  for (const key of [token, secret, "", writer.slice(0, -1), writer + "0"]) {
    const reply = await ask(key, ping);
    assert.deepEqual([reply.status, reply.headers["www-authenticate"]], [401, "Bearer"]);
  }
  assert.equal((await send("/mcp", ping, { Cookie: "session=" + writer })).status, 401);
  assert.equal((await send("/mcp?key=" + writer, ping)).status, 401);

  // A page on another site, or one that points its own name here, gets nothing.
  assert.equal((await ask(writer, ping)).status, 200, "an assistant has no origin");
  assert.equal((await ask(writer, ping, { Origin: origin })).status, 200);
  const elsewhere = [{ Origin: "https://example.org" }, { Origin: "null" }, { Host: "example.org" },
    { Host: "localhost:1" }, { Host: "example.org", Origin: "http://example.org" }];
  for (const headers of elsewhere) {
    const reply = await send("/mcp", water, { ...bearer(writer), ...headers });
    assert.equal(reply.status, 403, JSON.stringify(headers));
    assert(!("access-control-allow-origin" in reply.headers));
  }
  assert.equal((await send("/api/request", local, bearer(token))).status, 403, "only /mcp works without an origin");
  assert.equal((await send("/mcp", "", bearer(writer), "GET")).status, 405);
  assert.equal((await send("/mcp", "", bearer(writer), "DELETE")).status, 405);
  assert.equal((await ask(writer, "{")).body.error.code, -32700);
  assert.equal((await send("/mcp", ping, { ...bearer(writer), "Content-Type": "text/plain" })).status, 415);
  assert.equal((await send("/mcp", "[" + " ".repeat(300000) + "]", bearer(writer))).status, 413);

  // Two themes and a phone. Nothing leaves the card.
  for (const theme of ["classic-light", "sakura-glass"]) {
    await page.evaluate(theme => window.__TAURI__.core.invoke("local", { method: "setSetting", args: ["web_appearance",
      JSON.stringify({ theme, type: "auto", density: "auto", corners: "auto", texture: "off", accent: "auto" })] }), theme);
    await page.reload();
    await page.locator("#nt-file").or(card).first().waitFor();
    if (await page.locator("#nt-file").count()) await page.locator("#nt-file").setInputFiles(file("browser.key"));
    await card.getByText("Kitchen tablet").waitFor();
    const spare = await make("Spare");
    await picture("assistants-" + theme);
    await page.setViewportSize({ width: 360, height: 740 });
    assert(await card.evaluate(el => el.scrollWidth <= el.clientWidth));
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    await picture("assistants-phone-" + theme);
    await page.setViewportSize({ width: 1440, height: 1024 });
    await done();
    await card.getByRole("button", { name: "Revoke Spare" }).click();
    await card.getByText("Spare").waitFor({ state: "detached" });
    assert.equal((await ask(spare, ping)).status, 401);
  }

  // A revoked key stops at once, and the last one takes the address with it.
  await card.getByRole("button", { name: "Revoke Home server" }).click();
  await card.getByText("Home server").waitFor({ state: "detached" });
  assert.equal((await ask(writer, water)).status, 401);
  assert.equal((await ask(reader, ping)).status, 200);
  await card.getByRole("button", { name: "Revoke Kitchen tablet" }).click();
  await card.getByText("Kitchen tablet").waitFor({ state: "detached" });
  assert.equal((await ask(reader, ping)).status, 404);
  const kept = readFileSync(file("diary/web-assistants.json"), "utf8");
  assert.deepEqual(JSON.parse(kept).keys, []);
  assert.deepEqual(errors, []);
  console.log("Made, used and revoked assistant keys that open only their own address.");
} finally {
  await browser.close();
  if (host.exitCode === null && host.signalCode === null) {
    const gone = once(host, "exit");
    host.kill("SIGTERM");
    await gone;
  }
  rmSync(fixture, { recursive: true });
}
