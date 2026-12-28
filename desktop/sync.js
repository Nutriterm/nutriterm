// The native side owns the directory, the device key and all network I/O.
(() => {
  "use strict";
  const request = (method, ...args) => window.__TAURI__.core.invoke("local", { method, args });
  // The desktop bridge rejects with a string and web uses Error.
  const reason = error => error instanceof Error ? error.message : String(error);
  const refresh = () => window.dispatchEvent(new Event("diary-refresh"));
  const web = !!window.nutritermWeb;
  const welcomeKey = "nutriterm.welcome.v1";
  // The desktop shell checks for a new diary before it opens SQLite.
  // Only remember dismissal across reloads of that window. A second
  // --data-dir shares localStorage but needs its own first-run choice.
  function welcomed() {
    try { return (web ? localStorage : sessionStorage).getItem(welcomeKey) === "done"; }
    catch { return false; }
  }
  // Store only preferences and times here. A fresh device file gets a fresh
  // random pairing ID even if the URL has not changed.
  const read = key => { try { return localStorage.getItem(key); } catch { return null; } };
  function write(key, value) {
    try {
      if (value == null) localStorage.removeItem(key);
      else localStorage.setItem(key, value);
      return true;
    } catch { return false; }
  }
  let version, dialog, busy = false, pairing, timer, autoRun, failures = 0, paused = false;
  let change = 0, pending = false, notice = "";
  let delayReason = "";
  const pref = (name, id = pairing) => "nutriterm.sync." + id + "." + name;
  const automatic = () => pairing && read(pref("enabled")) === "yes";
  const editing = () => document.querySelector('dialog[open], [role="dialog"], [role="menu"], [data-diary-calendar], input:focus, textarea:focus, select:focus, [contenteditable]:focus');
  function indicator(text) {
    notice = text;
    window.dispatchEvent(new CustomEvent("nutriterm-sync-state", { detail: text }));
  }
  function schedule(delay = 60000) {
    clearTimeout(timer);
    if (automatic() && !paused) timer = setTimeout(syncAutomatically, delay);
  }
  function success(id) {
    delayReason = "";
    if (id) write(pref("last", id), String(Date.now()));
    paused = false;
    failures = 0;
    pending = false;
    indicator("");
  }
  let modeReady = false;
  function reportMode() {
    if (!modeReady) return;
    const detail = !pairing ? "Standalone" : automatic() ? "Automatic sync" : "Manual sync";
    window.dispatchEvent(new CustomEvent("nutriterm-mode", { detail }));
  }
  window.addEventListener("nutriterm-read-mode", reportMode);
  function bind(id) {
    modeReady = true;
    if (pairing === id) return reportMode();
    delayReason = "";
    pairing = id;
    reportMode();
    change++;
    pending = false;
    failures = 0;
    paused = false;
    indicator("");
    schedule(2000);
  }
  async function syncAutomatically() {
    if (!automatic() || paused || autoRun) return;
    // An edit made just before leaving doesn't wait for the next visit.
    if (busy || dialog?.open || (document.hidden ? !pending : editing())) return schedule(10000);
    const id = pairing, start = change;
    autoRun = request("syncAuto", id);
    try {
      const result = await autoRun;
      if (pairing !== id) return;
      if (!result.applied) {
        paused = true;
        indicator("Review changes");
        return;
      }
      success(id);
      if (change !== start) {
        pending = true;
        indicator("Changes pending");
      }
      await checkVersion(result.uploaded > 0 || result.downloaded > 0);
    } catch (error) {
      if (pairing !== id) return;
      const message = reason(error);
      if (message === "A sync is already in progress. Retry shortly." ||
          message === "The diary changed during sync. Preview again." ||
          message === "The server changed during sync. Preview again.") {
        failures = 0;
        pending = true;
        indicator("Changes pending");
      } else {
        failures++;
        delayReason = message;
        indicator("Sync delayed");
      }
    } finally {
      autoRun = undefined;
      schedule(failures ? Math.min(300000, 15000 * 2 ** Math.min(failures - 1, 5)) : pending ? 2500 : 60000);
    }
  }
  window.addEventListener("nutriterm-edited", () => {
    if (!automatic()) return;
    change++;
    pending = true;
    if (!paused && !delayReason) indicator("Changes pending");
    schedule(2500);
  });
  for (const event of ["online", "focus", "pageshow"]) window.addEventListener(event, () => schedule(1500));
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) schedule(1500);
    else if (pending && !failures) schedule(0);
  });
  window.addEventListener("storage", event => {
    if (event.key === pref("enabled")) schedule(2000);
  });
  async function checkVersion(refreshAfterSync = false) {
    let changed = refreshAfterSync;
    try {
      const current = await request("dataVersion");
      if (version !== undefined && current !== version) changed = true;
      version = current;
    } catch { /* An initialization error is reported by the main view. */ }
    // Refresh the current view in place so scroll, open controls and edits
    // survive a sync or a write by another client.
    if (changed) window.dispatchEvent(new Event("nutriterm-refresh"));
  }
  // Another window, the terminal or a sync can change the diary while this
  // one is only being looked at.
  let looking = false;
  async function changes() {
    if (looking || busy || autoRun || document.hidden || window.nutritermLocked || dialog?.open ||
        (document.hasFocus() && editing())) return;
    looking = true;
    await checkVersion();
    looking = false;
  }
  void changes();
  window.addEventListener("focus", changes);
  setInterval(changes, web ? 10000 : 3000);

  const style = document.createElement("style");
  style.textContent = `
  .nt-sync {
    margin: auto; max-height: 88vh; color: var(--foreground); background: var(--surface);
    border: 1px solid var(--border); border-radius: var(--panel-radius, 14px);
    font: inherit; box-shadow: 0 20px 64px #0005; overflow-wrap: anywhere; overflow-y: auto;
  }
  .nt-sync::backdrop { background: #04060ba6; backdrop-filter: blur(4px); }
  .nt-sync [hidden] { display: none !important; }

  .welcome h2 { font-family: var(--title-font); font-size: 1.35em; font-weight: 650; letter-spacing: -.025em; }
  .welcome p { color: var(--text-dim); margin: 6px 0 14px; line-height: 1.5; }
  .welcome button {
    font: inherit; padding: 8px 12px; border: 1px solid var(--border);
    border-radius: var(--control-radius, 7px); background: var(--background); color: var(--foreground);
  }
  .welcome button { font-weight: 550; cursor: pointer; }
  .welcome button:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .welcome button:hover { border-color: var(--accent); filter: brightness(1.08); }
  .nt-sync .mode { width: 100%; padding: 16px; display: grid; grid-template-columns: 38px 1fr 16px;
    text-align: left; gap: 14px; align-items: center; margin-top: 12px; border-radius: var(--panel-radius, 14px); }
  .nt-sync .mode strong { font-size: 1.06em; }
  .nt-sync .mode > span:last-child { font-size: 20px; color: var(--accent); }
  .nt-sync .mode#standalone svg, .nt-sync .mode#standalone > span:last-child { color: var(--chart-2); }
  .nt-sync.welcome {
    width: min(530px, calc(100vw - 24px)); padding: clamp(16px,4vw,28px);
    background: radial-gradient(ellipse 72% 55% at top right, color-mix(in srgb,var(--accent) 11%,transparent), transparent), var(--surface);
  }
  .nt-sync.welcome .mode { background: color-mix(in srgb, var(--background) 55%, transparent); }
  .nt-sync.welcome .mode:hover { background: color-mix(in srgb,var(--accent) 8%,var(--surface)); }
  .nt-sync.welcome .mode#standalone:focus-visible { outline-color: var(--chart-2); }
  [data-theme="classic-light"] .nt-sync.welcome img,
  [data-theme="citrus"] .nt-sync.welcome img, [data-theme="paper"] .nt-sync.welcome img { filter: brightness(.3) sepia(.35); }
  .nt-sync.welcome > p { font-size: .89em; text-align: center; }
  @media(max-width:425px) {
    .nt-sync.welcome .mode { gap: 8px; padding: 12px; grid-template-columns: 33px 1fr 12px; }
  }
  .nt-sync .mode small { display: block; color: var(--text-dim); font-weight: 400; margin-top: 4px; line-height: 1.48; }
  .nt-sync .mode svg { width: 36px; height: 36px; color: var(--accent); background: color-mix(in srgb, currentColor 11%, transparent); padding: 8px; border-radius: 10px; }
  .nt-sync .mode:hover, .nt-sync .mode:focus-visible { background: color-mix(in srgb, var(--accent) 8%, var(--surface)); border-color: var(--accent); }
  .nt-sync.welcome img { width: 140px; margin-bottom: 28px; }
  .nt-sync.welcome h2 { font-size: 1.6em; line-height: 1.2; }
  .nt-sync.welcome p { margin: 14px 0 0; font-size: .95em; }

  .nt-tools {
    --side: 24px;
    --soft: color-mix(in srgb, var(--foreground) 4%, transparent);
    width: min(636px, calc(100vw - 32px)); max-width: none; padding: 0; overflow: hidden;
    border-radius: var(--card-radius, 14px); font-size: 14px; line-height: 1.45;
    background: radial-gradient(90% 390px at 90% 0, color-mix(in srgb, var(--accent) 6%, transparent), transparent), var(--surface);
  }
  .nt-tools[open] { display: flex; flex-direction: column; }
  .nt-tools > header, .nt-tools > footer { display: flex; align-items: center; gap: 12px; flex: none; }
  .nt-tools > header { padding: 18px var(--side) 16px; }
  .nt-tools > footer { padding: 14px var(--side); border-top: 1px solid var(--border); }
  .nt-tools h2 {
    flex: 1; min-width: 0; outline: none; letter-spacing: var(--title-spacing);
    font: var(--title-weight, 600) var(--dialog-size, 21px)/1.24 var(--title-font);
  }
  .nt-tools h3 {
    display: flex; align-items: center; gap: 9px; min-width: 0;
    font: var(--title-weight, 600) calc(var(--section-size, 17px) - 1px)/1.3 var(--title-font);
  }
  .nt-tools p, .nt-tools small { color: var(--text-dim); font-size: 13px; line-height: 1.5; }
  .nt-tools p:empty { display: none; }
  .nt-tools b { font-weight: 600; }
  .nt-tools svg { flex: none; }
  .nt-tools .body { overflow-y: auto; overscroll-behavior: contain; }
  .nt-tools section { margin: 0 var(--side); padding: 20px 0; }
  .nt-tools section + section, .nt-tools .tabs[hidden] + .body > div > section:first-child { border-top: 1px solid var(--border); }
  .nt-tools section, .nt-tools .stack { display: flex; flex-direction: column; gap: 13px; min-width: 0; }
  .nt-tools output { display: block; }
  .nt-tools :is(output, #state, #counting):empty { display: none; }
  .nt-tools .heading, .nt-tools .between { display: flex; align-items: center; justify-content: space-between; gap: 9px; }
  .nt-tools .between { flex-wrap: wrap; gap: 4px 9px; }
  .nt-tools .tile {
    display: grid; place-items: center; width: 30px; height: 30px; flex: none; border-radius: var(--control-radius, 9px);
    background: color-mix(in srgb, currentColor 10%, transparent);
  }
  .nt-tools :is(.tile, .counts span) { color: var(--accent); }
  .nt-tools span.blue { color: var(--chart-5); }
  .nt-tools span.mint { color: var(--good); }
  .nt-tools .status { display: flex; align-items: center; gap: 7px; flex: none; color: var(--good); font: 500 12px/1.5 var(--mono-font); }
  .nt-tools .status:not(:empty)::before { content: ""; width: 6px; height: 6px; border-radius: 50%; background: currentColor; }
  .nt-tools code { font: 500 13px/1.5 var(--mono-font); }
  .nt-tools .command { padding: 13px; border: 1px solid var(--border); border-radius: var(--control-radius, 9px); background: var(--background); }
  .nt-tools :is(#csv-columns, #details) code { color: var(--foreground); }
  .nt-tools details code { font-size: 12px; }
  .nt-tools .place { display: flex; align-items: center; gap: 7px; font-size: 12px; }
  .nt-tools .place code { margin-left: auto; font-size: 11.5px; flex: none; }

  .nt-tools button {
    display: inline-flex; align-items: center; justify-content: center; gap: 7px;
    min-height: 38px; padding: 8px 13px; font-weight: 600; font-size: 13px; line-height: 1.3;
    border: 1px solid var(--border); border-radius: var(--control-radius, 10px); background: var(--soft); color: var(--foreground);
  }
  .nt-tools button:enabled:hover { border-color: color-mix(in srgb, var(--accent) 55%, var(--border)); background: color-mix(in srgb, var(--foreground) 8%, transparent); }
  .nt-tools :disabled { opacity: .5; }
  .nt-tools button.primary, .nt-tools button.danger { --tone: var(--accent); color: var(--background); background: var(--tone); border-color: var(--tone); }
  .nt-tools button.danger { --tone: var(--danger); }
  .nt-tools button:is(.primary, .danger):enabled:hover { background: color-mix(in srgb, var(--tone) 85%, var(--foreground)); }
  .nt-tools button.quiet { color: var(--text-dim); background: none; border-color: transparent; }
  .nt-tools button.quiet:enabled:hover { color: var(--foreground); }
  .nt-tools button.small { min-height: 32px; padding: 5px 10px; font-size: 12px; font-weight: 500; }
  .nt-tools button.round { width: 32px; min-height: 32px; padding: 0; border-radius: 50%; flex: none; color: var(--text-dim); }
  .nt-tools .actions { display: flex; flex-wrap: wrap; gap: 8px; }
  .nt-tools > footer :is(.primary, .danger, #done) { margin-left: auto; }
  .nt-tools #done { min-width: 76px; }

  .nt-tools .tabs {
    display: grid; grid-template-columns: .88fr 1.12fr 1fr; gap: 3px; margin: 0 var(--side); padding: 4px; flex: none;
    border: 1px solid var(--border); border-radius: calc(var(--control-radius, 10px) + 2px); background: var(--background);
  }
  .nt-tools .tabs button { min-height: 34px; padding: 6px; border-color: transparent; background: none; color: var(--text-dim); }
  .nt-tools .tabs button[aria-pressed=true] {
    color: var(--accent); background: color-mix(in srgb, var(--accent) 11%, transparent);
    border-color: color-mix(in srgb, var(--accent) 15%, transparent);
  }

  .nt-tools .group { padding: 0 14px; border: 1px solid var(--border); border-radius: var(--control-radius, 13px); }
  .nt-tools :is(.group, .options button) { background: color-mix(in srgb, var(--foreground) 2%, transparent); }
  .nt-tools .group > :not(details), .nt-tools #more summary { padding: 11px 0; }
  .nt-tools .group > * + * { border-top: 1px solid var(--border); }
  .nt-tools .group > [hidden] + * { border-top: 0; }
  .nt-tools #more:has(> .toggle[hidden]) { padding: 0; border: 0; background: none; }
  .nt-tools #more:has(> .toggle[hidden]) summary { padding: 0; }
  .nt-tools .toggle { display: flex; align-items: center; justify-content: space-between; gap: 12px; font-size: 13px; cursor: pointer; }
  .nt-tools .toggle small { display: block; font-size: 12px; }
  .nt-tools .toggle input {
    appearance: none; flex: none; width: 40px; height: 23px; margin: 0; padding: 3px; border-radius: 30px; cursor: pointer;
    background: var(--border); transition: background .16s;
  }
  .nt-tools .toggle input::before { content: ""; display: block; width: 17px; height: 17px; border-radius: 50%; background: var(--foreground); transition: transform .16s; }
  .nt-tools .toggle input:checked { background: var(--accent); }
  .nt-tools .toggle input:checked::before { transform: translateX(17px); background: var(--background); }
  .nt-tools #dailies label { display: flex; align-items: center; flex-wrap: wrap; gap: 9px; font-size: 13px; }

  .nt-tools .field { display: flex; flex-direction: column; gap: 6px; min-width: 0; font-weight: 600; font-size: 12px; color: var(--text-dim); }
  .nt-tools .fields { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(190px, 100%), 1fr)); align-items: end; gap: 12px; }
  .nt-tools :is(select, .field input) {
    min-width: 0; max-width: 100%; min-height: 38px; padding: 7px 10px; font-weight: 400; font-size: 13px; line-height: 1.4;
    border: 1px solid var(--border); border-radius: var(--control-radius, 9px); background: var(--background); color: var(--foreground);
  }
  .nt-tools input[readonly] { color: var(--text-dim); }
  .nt-tools .field [aria-invalid=true] { border-color: var(--danger); }
  .nt-tools .wrong { color: var(--danger); }
  .nt-tools .open:not([hidden]) { display: flex; gap: 8px; color: var(--text-dim); }
  .nt-tools .open svg { flex: none; margin-top: .15em; color: var(--warn); }
  .nt-tools .pair { display: flex; align-items: end; gap: 9px; }
  .nt-tools .pair .field { flex: 1; }
  .nt-tools :is(#day, #prefer) { min-height: 32px; padding: 4px 8px; font-size: 12px; }

  .nt-tools details { color: var(--text-dim); font-size: 12.5px; }
  .nt-tools summary { display: flex; align-items: center; justify-content: space-between; gap: 9px; cursor: pointer; list-style: none; }
  .nt-tools summary::-webkit-details-marker { display: none; }
  .nt-tools summary:hover { color: var(--foreground); }
  .nt-tools summary:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  .nt-tools details[open] summary svg { transform: rotate(180deg); }
  .nt-tools details p { margin-top: 6px; font-size: 12.5px; }
  .nt-tools #more p { margin: 0 0 11px; }

  .nt-tools .note {
    --tone: var(--chart-5); display: flex; gap: 10px; padding: 12px 14px; font-size: 13px; border-radius: var(--control-radius, 11px);
    border: 1px solid color-mix(in srgb, var(--tone) 22%, transparent); background: color-mix(in srgb, var(--tone) 6%, transparent);
  }
  .nt-tools .good { --tone: var(--good); }
  .nt-tools .warn { --tone: var(--warn); }
  .nt-tools .bad { --tone: var(--danger); }
  .nt-tools .busy { --tone: var(--accent); }
  .nt-tools .note > svg, .nt-tools .note b { color: var(--tone); }
  .nt-tools .note > div { flex: 1; min-width: 0; }
  .nt-tools .note :is(p, details) { margin-top: 3px; font-size: 12.5px; color: color-mix(in srgb, var(--foreground) 82%, transparent); white-space: pre-line; }
  .nt-tools .note button { min-height: 24px; margin-top: 5px; padding: 0; color: var(--foreground); }
  .nt-tools output:has(.brief) { animation: nt-late .4s both; }
  .nt-tools .size { padding-left: 13px; border-left: 2px solid color-mix(in srgb, var(--accent) 45%, transparent); font-size: 13px; }
  .nt-tools :is(.bar, .progress > div) { height: 4px; border-radius: 99px; overflow: hidden; background: color-mix(in srgb, var(--foreground) 10%, transparent); }
  .nt-tools output .bar { margin-top: 13px; }
  .nt-tools .bar::before, .nt-tools .progress i { content: ""; display: block; width: 40%; height: 100%; border-radius: inherit; background: var(--accent); }
  .nt-tools section[data-busy] :is(.actions, #state) { display: none; }
  .nt-tools output:has(.note:not(.busy)) + #state { display: none; }
  @keyframes nt-late { from, 98% { max-height: 0; margin-bottom: -13px; overflow: hidden; opacity: 0; } }
  @keyframes nt-run { to { transform: translateX(150%); } }
  @keyframes nt-spin { to { transform: rotate(360deg); } }
  @media (prefers-reduced-motion: no-preference) {
    .nt-tools .bar::before { animation: nt-run 1.5s ease-in-out infinite alternate; }
    .nt-tools .busy > svg { animation: nt-spin 1.25s linear infinite; }
  }

  .nt-tools .counts { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 1px; overflow: hidden; border: 1px solid var(--border); border-radius: var(--control-radius, 12px); background: var(--border) padding-box; }
  .nt-tools .counts.two { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .nt-tools .counts > div { padding: 12px 15px; background: var(--surface); }
  .nt-tools .counts strong { display: flex; align-items: center; gap: 9px; font: 700 19px/1.3 var(--mono-font); }
  .nt-tools .counts small { font-size: 12px; }
  .nt-tools #sources .between { font-size: 13px; }
  .nt-tools #sources dd { color: var(--good); font: 500 13px var(--mono-font); }

  .nt-tools .progress { flex: 1; max-width: 60%; color: var(--text-dim); font-size: 12px; }
  .nt-tools .progress b { color: var(--warn); }
  .nt-tools .progress[data-done] b { color: var(--good); }
  .nt-tools .progress > div { margin-top: 7px; }
  .nt-tools .progress i { background: var(--good); }
  .nt-tools .row { padding-top: 12px; border-top: 1px solid var(--border); }
  .nt-tools .row > p { display: flex; align-items: center; flex-wrap: wrap; gap: 2px 7px; margin-bottom: 7px; }
  .nt-tools .row > p svg { color: var(--accent); }
  .nt-tools .row > p b { color: var(--foreground); }
  .nt-tools .row > p small { font-size: 12px; }
  .nt-tools .row .missing { margin-left: auto; color: var(--warn); font-size: 11px; }
  .nt-tools .options { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
  .nt-tools .options button { flex-direction: column; align-items: stretch; justify-content: flex-start; gap: 4px; padding: 9px 11px; font-weight: 400; text-align: left; white-space: pre-wrap; }
  .nt-tools .options button > span:first-child { display: flex; align-items: center; gap: 6px; color: var(--text-dim); font-size: 12px; }
  .nt-tools .options path + path { visibility: hidden; }
  .nt-tools .options button[aria-pressed=true] { border-color: var(--accent); background: color-mix(in srgb, var(--accent) 7%, transparent); }
  .nt-tools .options button[aria-pressed=true] > span:first-child { color: var(--accent); font-weight: 600; }
  .nt-tools .options [aria-pressed=true] path + path { visibility: visible; }

  @media (max-width: 540px) {
    .nt-tools { --side: 18px; }
    .nt-tools .tabs svg { display: none; }
    .nt-tools .tabs button { font-size: 12px; }
    .nt-tools .pair { flex-direction: column; align-items: stretch; }
  }
  @media (max-width: 480px) {
    .nt-tools {
      --side: 16px; width: calc(100vw - 12px); max-height: calc(100dvh - 30px);
      margin-bottom: max(6px, env(safe-area-inset-bottom)); border-radius: calc(var(--card-radius, 18px) + 4px);
    }
    .nt-tools::before { content: ""; flex: none; width: 36px; height: 4px; margin: 9px auto 0; border-radius: 7px; background: var(--border-field, var(--border)); }
    .nt-tools > header { padding: 12px var(--side) 15px; gap: 9px; }
    .nt-tools h2 { font-size: calc(var(--dialog-size, 21px) - 2px); }
    .nt-tools h3 { font-size: calc(var(--section-size, 17px) - 2px); }
    .nt-tools section { padding: 16px 0; }
    .nt-tools button { min-height: 42px; }
    .nt-tools :is(select, .field input) { min-height: 42px; }
    .nt-tools .actions button { flex: auto; }
    .nt-tools .actions button:is(:only-child, .quiet) { flex-basis: 100%; }
    .nt-tools .tabs { grid-template-columns: .7fr 1.1fr 1fr; }
    .nt-tools .tabs button { min-height: 39px; padding: 5px 3px; font-size: 11px; }
    .nt-tools .toggle input { width: 44px; height: 26px; }
    .nt-tools .toggle input::before { width: 20px; height: 20px; }
    .nt-tools .toggle input:checked::before { transform: translateX(18px); }
    .nt-tools .counts > div { padding: 10px; }
    .nt-tools > footer button:not(.quiet) { flex: 1; }
    .nt-tools > footer { gap: 4px; }
    .nt-tools #prefer { max-width: 54%; }
  }
  @media (pointer: coarse) {
    .nt-tools :is(button, select, .field input, #day, #prefer) { min-height: 44px; }
    .nt-tools button.round { width: 44px; }
    .nt-tools :is(.toggle, summary) { min-height: 44px; }
  }
  @media (max-height: 460px) {
    .nt-tools { overflow-y: auto; }
    .nt-tools .body { overflow: visible; flex: none; }
  }
  @media (forced-colors: active) {
    .nt-tools .toggle input { appearance: auto; }
    .nt-tools :is([aria-pressed=true], .progress i), .nt-tools .bar::before { forced-color-adjust: none; }
  }
  `;
  document.head.append(style);

  function welcome() {
    const panel = dialog = document.createElement("dialog");
    panel.className = "nt-sync welcome";
    panel.setAttribute("aria-labelledby", "nt-setup-title");
    panel.innerHTML = `
      <img src="./brand.svg" alt="Nutriterm">
      <h2 id="nt-setup-title">Where should your diary live?</h2>
      <button type="button" class="mode" autofocus id="standalone">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true"><rect x="3" y="4" width="18" height="13" rx="2"/><path d="M7 21h10m-5-4v4"/></svg>
        <span><strong>Standalone</strong><small>${web ? "Keep your diary on your Nutriterm web host." : "Log offline on this device."}</small></span>
        <span aria-hidden="true">→</span>
      </button>
      <button type="button" class="mode" id="hosted">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true"><rect x="3" y="3" width="18" height="7" rx="2"/><rect x="3" y="14" width="18" height="7" rx="2"/><path d="M6 6.5h3m-3 11h3"/></svg>
        <span><strong>Self-hosted</strong><small>Sync with your own server. Review the first sync before sending any entries.</small></span>
        <span aria-hidden="true">→</span>
      </button>
      <p>Change this anytime in Settings → Diary mode.</p>
      <p>Nutriterm is an informational tool, not medical advice.</p>`;
    panel.querySelector("#standalone").onclick = () => panel.close();
    panel.querySelector("#hosted").onclick = () => panel.close("connect");
    panel.onclose = () => {
      try { (web ? localStorage : sessionStorage).setItem(welcomeKey, "done"); }
      catch { /* Storage may be disabled. The chosen mode still works. */ }
      panel.remove();
      if (panel.returnValue === "connect") window.dispatchEvent(new Event("open-sync"));
    };
    (document.querySelector("#root [data-theme]") || document.body).append(panel);
    panel.showModal();
  }
  // The page puts its theme in place a moment after this script starts.
  async function themed() {
    for (let tries = 0; tries < 200 && !document.querySelector("#root [data-theme]"); tries++) {
      await new Promise(done => setTimeout(done, 50));
    }
  }
  request("syncStatus").then(async state => {
    bind(state.pairingId);
    if (state.server || !state.offerSetup || welcomed()) return;
    await themed();
    if (!dialog && !editing()) welcome();
  }).catch(() => { /* Settings shows errors without interrupting offline use. */ });

  const ring = "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z";
  const paths = {
    server: ["M5 3h14a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM5 14h14a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2zM7 6.5h.01M7 17.5h.01"],
    disk: ["M3 13h18v5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zl3-8h12l3 8M7 16.5h.01M11 16.5h.01"],
    swap: ["M4 8h15m-4-4 4 4-4 4M20 16H5m4-4-4 4 4 4"],
    books: ["M4 4v16M8 4v16m4-16v16m3-16 5 15"],
    close: ["m6 6 12 12M18 6 6 18"],
    back: ["m15 5-7 7 7 7"],
    next: ["m9 5 7 7-7 7"],
    more: ["m6 9 6 6 6-6"],
    sync: ["M3 11a9 9 0 0 1 15.5-5L21 9m0-6v6h-6m6 4a9 9 0 0 1-15.5 5L3 15m0 6v-6h6"],
    list: ["m3 6.5 1.5 1.5L7.5 5M3 16.5 4.5 18l3-3M12 6.5h9M12 16.5h9"],
    key: ["M5 3h9l5 5v13H5zM14 3v5h5M10.5 15a2 2 0 1 1-4 0 2 2 0 0 1 4 0h6v2"],
    history: ["M4 5v5h5M4.4 10A8 8 0 1 1 4 13M12 8v4.5l3 2"],
    save: ["M4 4h12l4 4v12H4zM8 4v5h7V4M8 20v-6h8v6"],
    folder: ["M3 19V5h6l2 3h10v11z"],
    unlink: ["M9 7H8a5 5 0 0 0 0 10h1m6-10h1a5 5 0 0 1 0 10h-1M8 3l1 2m6 14 1 2"],
    send: ["M7 17 17 7M9 7h8v8"],
    receive: ["M17 7 7 17M15 17H7V9"],
    down: ["M12 5v14m-6-6 6 6 6-6"],
    circle: [ring, "M8 12.5l2.7 2.7L16 9.5"],
    good: [ring + "M8 12.5l2.7 2.7L16 9.5"],
    bad: [ring + "M12 7.5V13m0 3.3h.01"],
    info: [ring + "M12 11v5.5m0-8.8h.01"],
    warn: ["M12 4 2.8 20h18.4zM12 10v4.5m0 2.8h.01"],
    busy: ["M12 3a9 9 0 1 0 9 9"],
    calendar: ["M4 6h16v14H4zM4 10.5h16M8 3.5V7m8-3.5V7"],
    import: ["M12 3v11m-4-4 4 4 4-4M4 15v5h16v-5"],
    export: ["M12 14V3M8 7l4-4 4 4M4 15v5h16v-5"],
    file: ["M6 3h8l4 4v14H6zM14 3v4h4"],
    sheet: ["M6 3h8l4 4v14H6zM14 3v4h4M9 12h6m-6 4h6"],
    download: ["M12 4v11m-4-4 4 4 4-4M5 20h14"],
    package: ["M12 3 4 7v10l8 4 8-4V7zM4 7l8 4 8-4M12 11v10"],
    diary: ["M12 6v14M3 4.5h6a3 3 0 0 1 3 2 3 3 0 0 1 3-2h6v13.5h-6a3 3 0 0 0-3 2 3 3 0 0 0-3-2H3z"],
    food: ["M5 3v6a2 2 0 0 0 4 0V3M7 3v18M17 21V3c-2 1-3 4-3 8h3"],
    note: ["M5 3h14v18H5zM9 8h6m-6 4h6m-6 4h3"],
    scale: ["M4 4h16v16H4zM8 9.5a6 6 0 0 1 8 0l-2.5 3h-3z"],
    activity: ["M3 12h4l3-8 4 16 3-8h4"],
    water: ["M12 3c4 5 6 7.5 6 11a6 6 0 0 1-12 0c0-3.5 2-6 6-11z"],
  };
  const svg = (name, size = 16) => name ? `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${
    paths[name].map(d => `<path d="${d}"/>`).join("")}</svg>` : "";
  function drawing(name, size) {
    const template = document.createElement("template");
    template.innerHTML = svg(name, size);
    return template.content;
  }
  // Text from a diary, a file or the server only ever goes in as text.
  function make(tag, className, ...children) {
    const node = document.createElement(tag);
    node.className = className;
    node.append(...children);
    return node;
  }
  const note = (kind, title, ...lines) => make("div", "note " + kind, drawing(kind, 18), make("div", "", make("b", "", title),
    ...lines.filter(Boolean).map(line => typeof line === "string" ? make("p", "", line) : line)));
  const fold = (title, text) => make("details", "", make("summary", "", title, drawing("more")), make("p", "", text));
  const heading = (name, text, tone = "") => make("h3", "", make("span", "tile " + tone, drawing(name, 18)), text);
  const plural = (count, one, many) => count.toLocaleString() + " " + (count === 1 ? one : many);
  const counts = rows => make("div", rows.length === 2 ? "counts two" : "counts", ...rows.map(([count, one, many, name, tone = ""]) => {
    const number = make("strong", "", count.toLocaleString());
    if (name) number.prepend(make("span", tone, drawing(name, 18)));
    return make("div", "", number, make("small", "", count === 1 ? one : many));
  }));
  const day = date => new Date(date + "T12:00").toLocaleDateString(undefined, { dateStyle: "medium" });

  // Whether others on a home network could read what goes to this address.
  // src/home_network.rs has the rules. Tailscale's 100.x addresses are encrypted.
  function readable(address) {
    const typed = address.trim();
    let host;
    try { ({ hostname: host } = new URL(typed.includes("://") ? typed : "http://" + typed)); } catch { return false; }
    if (/^https:/i.test(typed) || host === "localhost") return false;
    const [a, b] = /^[\d.]+$/.test(host) ? host.split(".").map(Number) : [];
    if (a) return a === 10 || a === 192 && b === 168 || a === 172 && b >> 4 === 1 || a === 169 && b === 254;
    return /^\[f[cd]..:|^[a-z\d-]+$/.test(host) || /^([a-z\d-]+\.)+(local|lan|home|internal|home\.arpa)$/.test(host);
  }

  window.addEventListener("open-sync", event => {
    if (dialog?.open) return;
    const libraryOnly = !web && event.detail === "catalogs";
    const panel = dialog = document.createElement("dialog");
    panel.className = "nt-sync nt-tools";
    panel.setAttribute("aria-labelledby", "nt-sync-title");
    const button = (id, label, name = "", kind = "", rest = "") =>
      `<button type="button" id="${id}" class="${kind}" ${rest}>${svg(name)}${label}</button>`;
    const title = (name, text, tone = "", rest = "") =>
      `<div class="heading"><h3><span class="tile ${tone}">${svg(name, 18)}</span>${text}</h3>${rest}</div>`;
    const toggle = (id, label, help) =>
      `<label class="toggle"><span><b id="${id}-name">${label}</b><small id="${id}-help">${help}</small></span>` +
      `<input type="checkbox" role="switch" id="${id}" aria-labelledby="${id}-name" aria-describedby="${id}-help"></label>`;
    const place = (rest = "") => `<p class="place">${svg("server")}<span class="address"></span>${rest}</p>`;
    panel.innerHTML = `
      <header>
        ${button("back", "", "back", "round", 'aria-label="Go back"')}
        <h2 id="nt-sync-title" tabindex="-1"></h2>
        ${button("close", "", "close", "round", 'aria-label="Close"')}
      </header>
      <div class="tabs" role="group" aria-label="Data tools">
        <button type="button" aria-pressed="true" aria-controls="storage">${svg("disk")}Storage</button>
        <button type="button" aria-pressed="false" aria-controls="transfer">${svg("swap")}Import / Export</button>
        <button type="button" aria-pressed="false" aria-controls="catalogs">${svg("books")}Food Library</button>
      </div>
      <div class="body">
        <div id="storage">
          <section>
            ${title("server", '<span id="sync-title">Self-Hosted Sync</span>', "", '<span class="status" id="mode"></span>')}
            <div class="between" id="linked-to" hidden><code class="address" id="address"></code><small id="last"></small></div>
            <output aria-live="polite"></output>
            <div id="state" role="status"></div>
            <div class="stack" id="pair" hidden>
              <p id="instructions"></p>
              <code class="command" id="command" hidden>--sync-server https://sync.example.org</code>
              <div class="pair" id="connect">
                <label class="field">Server address<input id="server" type="url" autocomplete="off" spellcheck="false" placeholder="http://192.168.1.20:8174" aria-describedby="server-open server-error"></label>
                ${button("choose", "Choose device file…", "key", "primary")}
              </div>
              <p class="open" id="server-open" role="status" hidden>${svg("warn")}Plain HTTP isn’t encrypted. Others on your network could read your diary.</p>
              <p class="wrong" id="server-error" role="alert" hidden></p>
            </div>
            <div class="stack" id="linked" hidden>
              <div class="stack" id="portable" hidden>
                <div id="portable-note"></div>
                <div class="actions">${button("review-foods", "Review custom copies", "", "primary")}</div>
              </div>
              <div class="actions">
                ${button("preview", "Preview changes", "list", "primary")}
                ${button("now", "Sync now", "sync")}
              </div>
              <div class="group" id="more">
                ${toggle("automatic", "Automatic sync", "While this " + (web ? "tab" : "app") + " is open")}
                <details><summary>Server source · AGPLv3${svg("more")}</summary><p>Use your paired device authorization to download the source from /source.zip on this server.</p></details>
              </div>
            </div>
          </section>
          <section>
            ${title("disk", web ? "Host Backups" : "Local Backups", "blue")}
            <output id="backup-note" aria-live="polite"></output>
            <div class="group">
              ${toggle("daily", "Automatic backups", "")}
              <div class="between" id="dailies" hidden>
                <label>Restore by date<select id="day"></select></label>${button("restore-day", "Review", "history", "small")}
              </div>
            </div>
            <div class="actions" id="files">
              ${button("backup", "Save backup…", "save")}
              ${button("restore", "Restore from folder…", "folder")}
              ${button("open-copy", "Open restored…", "", "quiet")}
            </div>
          </section>
        </div>
        <div id="transfer" hidden>
          <section>
            ${title("import", "Import Diary")}
            <output aria-live="polite"></output>
            <p id="import-help"></p>
            <div class="fields">
              <label class="field">Source<select id="import-source">
                <option value="auto">Detect CSV folder automatically</option>
                <option value="nutriterm">Nutriterm · CSV or JSON</option>
                <option value="cronometer">Cronometer</option>
                <option value="mfp">MyFitnessPal</option>
                <option value="loseit">Lose It!</option>
                <option value="opennutritracker">OpenNutriTracker</option>
                <option value="sparkyfitness">SparkyFitness</option>
                <option value="opencalory">openCalory</option>
                <option value="yazio">YAZIO Exporter · experimental</option>
                <option value="csv">Custom CSV</option>
              </select></label>
              <label class="field">Repeat imports<select id="import-mode">
                <option value="skip">Skip matching entries</option>
                <option value="append">Include duplicates</option>
              </select></label>
            </div>
            <details id="csv-columns" open hidden>
              <summary>CSV columns${svg("more")}</summary>
              <p>Use <code>date</code> (YYYY-MM-DD), <code>food</code>, <code>grams</code>, <code>calories</code>, <code>protein_g</code>, <code>carbs_g</code> and <code>fat_g</code>.</p>
              <p>For different headings, map them in <code>columns.csv</code> using <code>column,field</code>. See the import guide for more formats.</p>
            </details>
            <div class="actions">${button("import-folder", "Choose CSV folder…", "folder", "primary")}</div>
          </section>
          <section>
            ${title("export", "Export Food Entries", "mint")}
            <div class="fields">
              <label class="field">Start date<input id="from" type="date" required></label>
              <label class="field">End date<input id="to" type="date" required></label>
            </div>
            <output aria-live="polite"></output>
            <div class="actions">${button("csv", "Save CSV…", "sheet")}${button("json", "Save JSON…", "file")}</div>
          </section>
        </div>
        <div id="catalogs" hidden>
          <section>
            ${title("disk", "On This Device", "mint")}
            <output id="installed" aria-live="polite"></output>
            <div class="stack" id="counting" role="status"></div>
            <dl class="group" id="sources" hidden></dl>
          </section>
          <section>
            ${title("books", "Add or Update Foods")}
            <p>Install optional catalogs on each computer. Your diary stays on this device.</p>
            <label class="field">Catalog<select id="catalog">
              <optgroup label="Download">
                <option value="off-library">Open Food Facts</option>
                <option value="branded">USDA Branded Foods</option>
                <option value="dsld">NIH Dietary Supplement Label Database</option>
                <option value="sr-legacy">USDA SR Legacy</option>
                <option value="fndds">USDA Survey Foods (FNDDS)</option>
              </optgroup>
              <optgroup label="On this device">
                <option value="off">Open Food Facts · uncompressed TSV</option>
                <option value="branded-zip">USDA Branded Foods · CSV ZIP</option>
                <option value="sr-zip">USDA SR Legacy · CSV ZIP</option>
                <option value="fndds-zip">USDA Survey Foods · CSV ZIP</option>
                <option value="dsld-file">NIH DSLD · JSON ZIP or JSON</option>
                <option value="supplements">Bundled supplements</option>
              </optgroup>
            </select></label>
            <div id="catalog-note"></div>
            <output id="installing" aria-live="polite"></output>
            <div class="actions">${button("install", "", "", "primary")}</div>
          </section>
        </div>
        <div id="review" hidden>
          <section>
            ${place('<code id="revision"></code>')}
            <p id="review-help"></p>
            <output aria-live="polite"></output>
            <div class="stack" id="summary" role="status"></div>
            <div class="between" id="choosing">
              <div class="progress" role="status"><span id="left"></span><div><i></i></div></div>
              <select id="prefer" aria-label="Set all choices">
                <option value="">Set all choices…</option>
                <option value="local">Keep all from ${web ? "web diary" : "this device"}</option>
                <option value="remote">Keep all from server</option>
                <option value="none">Clear choices</option>
              </select>
            </div>
            <div class="stack" id="choices"></div>
            <div class="between" id="pages">
              ${button("previous", "Previous", "back", "small")}<small id="range"></small>${button("next", "Next", "next", "small")}
            </div>
          </section>
        </div>
        <div id="copies" hidden>
          <section>
            <p>Replace catalog foods with custom copies that sync to phones. Nutrients and amounts stay the same.</p>
            <div class="stack" id="foods"></div>
            <div class="actions" id="back-up-first">${button("backup-first", "Save backup…", "save")}</div>
            <output aria-live="polite"></output>
          </section>
        </div>
        <div id="leave" hidden>
          <section>
            ${place()}
            <p>Both diaries stay intact. Future changes won’t sync.</p>
            <output aria-live="polite"></output>
            <div id="revoke"></div>
          </section>
        </div>
        <div id="confirm" hidden>
          <section>
            <div class="stack" id="details"></div>
            <output aria-live="polite"></output>
          </section>
        </div>
      </div>
      <footer>
        ${button("disconnect", "Disconnect…", "unlink", "quiet", 'data-on="storage"')}
        ${button("done", "Done", "", "", 'data-on="storage transfer catalogs"')}
        ${button("cancel", "Cancel", "", "quiet", 'data-on="review copies leave confirm"')}
        ${button("apply", "", "", "primary", 'data-on="review"')}
        ${button("copy-foods", "Use custom copies", "", "primary", 'data-on="copies"')}
        ${button("leave-server", "Disconnect", "unlink", "danger", 'data-on="leave"')}
        ${button("confirm-tool", "", "", "primary", 'data-on="confirm"')}
      </footer>`;
    const el = id => panel.querySelector("#" + id);
    const dress = (id, text, name) => el(id).replaceChildren(drawing(name), text);
    const body = panel.querySelector(".body");
    const tabs = panel.querySelector(".tabs");
    const buttons = [...tabs.children];

    // One screen for each step. A step opened from a tab goes back to it.
    let screen, tab = "storage", opener, visits = 0, slot;
    let linked = false, preview, tool;
    const stepping = () => screen !== tab;
    function show(which, heading = libraryOnly ? "Food Library" : web ? "Sync Settings" : "Sync & Backups") {
      screen = which;
      visits++;
      if (buttons.some(node => node.getAttribute("aria-controls") === which)) tab = which;
      for (const node of body.children) node.hidden = node.id !== which;
      for (const node of panel.querySelectorAll("footer button")) node.hidden = !node.dataset.on.split(" ").includes(which);
      if (!linked) el("disconnect").hidden = true;
      for (const node of buttons) node.setAttribute("aria-pressed", String(node.getAttribute("aria-controls") === tab));
      tabs.hidden = web || libraryOnly || stepping();
      el("back").hidden = !stepping();
      el("nt-sync-title").textContent = heading;
      dress("cancel", "Cancel");
      panel.scrollTop = body.scrollTop = 0;
      clear();
      slot = el(which).querySelector("output");
    }
    function focusOn(node) {
      const shown = node?.isConnected ? node : node?.id && el(node.id);
      const target = [shown, tabs.querySelector("[aria-pressed=true]"), el("done"), el("nt-sync-title")]
        .find(node => node?.getClientRects().length);
      target.focus({ preventScroll: true });
    }
    const arrive = () => focusOn(stepping() ? el("nt-sync-title") : opener);

    // A message shows in the part of the panel it is about.
    function clear() {
      for (const output of panel.querySelectorAll("output")) {
        output.replaceChildren();
        output.parentElement.removeAttribute("data-busy");
      }
    }
    function message(kind, title, ...lines) {
      clear();
      slot.replaceChildren(note(kind, title, ...lines));
      slot.scrollIntoView({ block: "nearest" });
    }
    function working(title, line) {
      message("busy", title, line);
      // Most requests answer at once. Only a longer one shows this.
      if (title === "Working…") return slot.firstChild.classList.add("brief");
      slot.append(make("div", "bar"));
      slot.parentElement.dataset.busy = "";
    }
    // What went wrong, then what to do about it.
    function failed(error) {
      const text = reason(error), end = text.search(/[.!?]\s/) + 1;
      message("bad", (end ? text.slice(0, end) : text).replace(/\.$/, ""), end ? text.slice(end).trim() : "");
    }
    // One control at a time owns the panel. An action waits for an automatic
    // transfer first. Until it starts, Done and Escape still work, and closing
    // the panel withdraws it. Reading the settings never waits or blocks them.
    let owned = false;
    function run(action, title = "Working…", next = "") {
      return async event => {
        if (busy || owned) return;
        owned = true;
        let started = false;
        const reading = action === update;
        const trigger = event?.currentTarget;
        const visit = visits;
        const closers = [el("done"), el("close")];
        const free = reading ? [...closers, ...buttons] : closers;
        const controls = [...panel.querySelectorAll("button, input, select")].filter(node => !node.disabled);
        for (const control of controls) control.disabled = !free.includes(control);
        if (trigger && !stepping()) opener = trigger;
        slot = (trigger?.closest("section") || el(screen)).querySelector("output");
        try {
          if (!reading) {
            if (autoRun) {
              working("Finishing the current sync…", next);
              await autoRun.catch(() => {});
              if (!panel.open) return;
            }
            busy = started = true;
            for (const node of closers) node.disabled = true;
          }
          working(title);
          await action();
          if (slot.querySelector(".busy")) clear();
        }
        catch (error) {
          if (reason(error).includes("Pairing changed")) {
            try { await update(); } catch { /* Keep the original error. */ }
          }
          // A review the diary or server has outrun starts over.
          if (screen === "review" && /preview/i.test(reason(error))) show("storage");
          failed(error);
        }
        finally {
          // A withdrawn action must not release one in a newer panel.
          if (started) busy = false;
          owned = false;
          for (const control of controls) control.disabled = false;
          if (screen === "review") edges();
          if (trigger && panel.open) {
            if (visits === visit) focusOn(trigger);
            else arrive();
          }
        }
      };
    }
    function details() {
      const last = pairing && read(pref("last"));
      el("mode").textContent = !linked ? (web ? "Web host" : "Standalone") : automatic() ? "Auto sync" : "Manual sync";
      el("last").textContent = [notice === "Changes pending" && notice, last && "Last sync · " +
        new Date(Number(last)).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" })].filter(Boolean).join(" · ");
      const state = !linked ? ""
        : notice === "Review changes" ? note("warn", "Changes to review", automatic() && "Automatic sync is paused until you review them.")
        : delayReason ? note("warn", "Sync delayed", delayReason)
        : !last ? note("info", "Ready for your first sync", "Review and apply the first transfer to enable automatic sync.") : "";
      // Read out only what is new.
      if ((state ? state.textContent : "") !== el("state").textContent) el("state").replaceChildren(...[state].filter(Boolean));
      el("automatic").closest(".toggle").hidden = !last;
      el("automatic").checked = !!automatic();
      el("now").hidden = !last;
      dress("now", delayReason ? "Retry sync" : "Sync now", "sync");
    }
    el("automatic").onchange = () => {
      if (!pairing || !read(pref("last"))) return;
      const enable = el("automatic").checked;
      const saved = write(pref("enabled"), enable ? "yes" : null);
      if (!automatic() && !paused) indicator("");
      details();
      slot = el("storage").querySelector("output");
      if (saved) clear();
      else message("bad", "Couldn’t save automatic sync", "Your previous setting is still in effect.");
      reportMode();
      schedule(2000);
    };
    async function update() {
      const { server, pairingId, allowedServer } = await request("syncStatus");
      if (!panel.open) return;
      // An open review or confirmation was for the other pairing.
      if (pairingId !== pairing && ["review", "copies", "leave"].includes(screen)) show("storage");
      bind(pairingId);
      linked = Boolean(server);
      if (web) {
        el("server").readOnly = true;
        el("server").value = allowedServer || "";
        el("server").oninput();
        el("connect").hidden = !allowedServer;
        el("command").hidden = Boolean(allowedServer);
      }
      el("instructions").textContent = (web ? "Your web host stores this diary. " : "Sync is optional. Your diary still works offline. ") +
        (web && !allowedServer ? "Start Nutriterm Web with your server address to enable sync."
          : "Choose the device file from your server to preview changes.");
      el("sync-title").textContent = linked ? "Self-Hosted Server" : "Self-Hosted Sync";
      el("pair").hidden = linked;
      el("linked").hidden = el("linked-to").hidden = !linked;
      el("disconnect").hidden = !linked || screen !== "storage";
      for (const node of panel.querySelectorAll(".address")) node.textContent = server || "";
      details();
      void optionalFoods();
    }
    // Phones can't open foods from an optional catalog. Offer copies here,
    // without holding up the rest of the panel if the check is slow or fails.
    let foodRead = 0;
    async function optionalFoods() {
      const read = ++foodRead;
      let foods = [];
      if (linked) try { foods = await request("optionalFoods"); } catch { /* Sync still works. */ }
      if (!panel.open || read !== foodRead) return;
      el("portable").hidden = !foods.length;
      el("preview").classList.toggle("primary", !foods.length);
      el("portable-note").replaceChildren(note("warn", plural(foods.length, "food needs", "foods need") + " an optional catalog",
        "Each computer needs the same catalog. Phones can only open custom copies."));
    }
    el("review-foods").onclick = run(async () => {
      foodRead++; // A late check must not replace what is reviewed here.
      const { foods, entries, template_items, ingredients } = await request("portableFoods", false);
      if (!foods.length) return optionalFoods();
      const names = foods.slice(0, 5).map(food => food.name);
      if (foods.length > 5) names.push("and " + (foods.length - 5) + " more");
      show("copies", "Review Custom Copies");
      el("foods").replaceChildren(
        make("div", "group", ...names.map(name => make("div", "", make("b", "", name)))),
        counts([[entries, "Diary entry", "Diary entries"], [template_items, "Template item", "Template items"],
          [ingredients, "Recipe ingredient", "Recipe ingredients"]]),
        note("warn", "This clears undo history", "Save a backup before continuing."));
    });
    el("copy-foods").onclick = run(async () => {
      const { foods } = await request("portableFoods", true);
      show("storage");
      await optionalFoods();
      window.dispatchEvent(new Event("nutriterm-edited"));
      await checkVersion(true);
      message("good", plural(foods.length, "custom food", "custom foods") + " created", "Preview changes to share them with other devices.");
    });

    // A first transfer, removals and every conflict are reviewed before
    // anything is sent. Choices are planned once more for the final counts.
    const pageSize = 4;
    const here = web ? " in the web diary" : " on this device";
    const sides = [["local", web ? "Web diary" : "This device"], ["remote", "Server"]];
    const kinds = { entry: "food", food: "food", template: "food", layout: "food", weight: "scale", fat: "scale", activity: "activity", water: "water" };
    const decisions = new Map();
    let plan, offset, missing;
    const undecided = () => preview.conflicts.length - decisions.size;
    function summarize() {
      const { conflicts } = preview;
      const { uploaded, downloaded, revision, auto_merged = 0, removed_local = 0, removed_remote = 0 } = plan || preview;
      const removed = plan ? removed_local + removed_remote : 0;
      const first = !read(pref("last"));
      el("nt-sync-title").textContent = conflicts.length ? (plan ? "Review Choices" : "Resolve Conflicts")
        : removed ? "Review Removals" : first ? "Review First Sync" : "Review Changes";
      el("review-help").textContent = conflicts.length
        ? (plan ? "Review what you’ll keep. Selecting a different copy updates your choices."
          : "Choose the copy to keep, including deletions. Keep a meal and its entries on the same side.") : "";
      el("revision").textContent = "Rev. " + revision;
      const nodes = [];
      if (plan) nodes.push(counts([[uploaded, "To send", "To send", "send", "blue"], [downloaded, "To receive", "To receive", "receive", "mint"]]));
      if (removed) nodes.push(note("warn", plural(removed, "record", "records") + " will be removed",
        removed_local + here + " and " + removed_remote + " on the server. Check both counts before continuing."));
      if (auto_merged) nodes.push(make("p", "", plural(auto_merged, "independent edit was", "independent edits were") + " combined" + here + "."));
      if (!conflicts.length && !removed) nodes.push(make("p", "", "Nothing changes until you apply this transfer." +
        (first ? " You can turn on automatic sync afterward." : "")));
      el("summary").replaceChildren(...nodes);
      el("summary").hidden = !nodes.length;
      const left = undecided();
      el("choosing").hidden = Boolean(plan);
      el("left").replaceChildren(make("b", "", left ? left + " left" : "All chosen"), " · " + decisions.size + " of " + conflicts.length);
      el("left").parentElement.toggleAttribute("data-done", !left);
      panel.querySelector(".progress i").style.width = 100 * decisions.size / (conflicts.length || 1) + "%";
      dress("cancel", !conflicts.length ? "Cancel" : plan ? "Edit choices" : "Back to storage");
      el("apply").className = removed ? "danger" : "primary";
      if (removed) dress("apply", "Confirm removals and sync");
      else if (plan) dress("apply", "Apply changes", "sync");
      else if (left) dress("apply", "Next unresolved", "down");
      else dress("apply", "Review choices", "list");
    }
    function edges() {
      el("previous").disabled = !offset;
      el("next").disabled = offset + pageSize >= preview.conflicts.length;
    }
    // Only what differs goes under each side. What both share goes beside the
    // name, unless the name already says it. A deleted copy is just that.
    function compare(key, name) {
      const rows = preview.differences?.[key] || [];
      const record = rows.find(row => row.field === "Record");
      const isDay = text => /^\d{4}-\d\d-\d\d$/.test(text);
      const plain = text => isDay(text) ? day(text) : text || "Unset";
      const said = text => (" · " + name + " · ").includes(" · " + text + " · ") || (isDay(text) && name !== key);
      const gone = side => rows.length > 0 && rows.every(row => row[side] === "Deleted");
      const parts = sides.map(([side]) => record && !gone(side) ? record[side].split(" · ") : []);
      const alike = parts[0].length === parts[1].length;
      const lines = sides.map(([side], at) => {
        if (gone(side)) return ["Deleted"];
        const alone = gone(sides[1 - at][0]);
        const own = parts[at].filter((part, i) => alike ? part !== parts[1 - at][i] : !said(part));
        const fields = rows.filter(row => row !== record && !own.includes(row[side]) &&
          !(alone && (row.field === "Order" || row[side] === "Unset" || said(row[side]))));
        // A copy the name already says in full still shows something to choose.
        if (!own.length && !fields.length) return [record ? record[side] : rows.map(row => plain(row[side])).join(" · ")].filter(Boolean);
        return [own.map(plain).join(" · "), ...fields.map(row => {
          const [, field, unit] = /^(.*) \((.+)\)$/.exec(row.field) || [0, row.field];
          return field === name.split(" · ")[0] ? plain(row[side]) + (unit ? " " + unit : "")
            : make("span", "", make("small", "", row.field + " "), plain(row[side]));
        })].filter(Boolean);
      });
      return { lines, shared: alike ? parts[0].filter((part, i) => part === parts[1][i] && !said(part)).map(plain) : [] };
    }
    function mark() {
      for (const row of el("choices").children) {
        const choice = decisions.get(row.dataset.key);
        for (const option of row.querySelectorAll("button")) option.setAttribute("aria-pressed", String(option.dataset.side === choice));
        row.querySelector(".missing").hidden = !missing || Boolean(choice);
      }
    }
    function choose(key, side) {
      if (decisions.get(key) !== side) decisions.set(key, side);
      else if (plan) return;
      else decisions.delete(key);
      plan = undefined;
      mark();
      summarize();
    }
    function render() {
      const { conflicts, titles = {} } = preview;
      const stop = Math.min(offset + pageSize, conflicts.length);
      el("pages").hidden = conflicts.length <= pageSize;
      el("range").textContent = (offset + 1) + "–" + stop + " of " + conflicts.length;
      edges();
      el("choices").hidden = !conflicts.length;
      el("choices").replaceChildren(...conflicts.slice(offset, stop).map(key => {
        const name = titles[key] || key;
        const { shared, lines } = compare(key, name);
        const [first, ...rest] = name.split(" · ");
        const missed = make("small", "missing", "Choose one");
        const row = make("div", "row", make("p", "", drawing(kinds[key.split("/")[0]] || "note"), make("b", "", first),
          make("small", "", [...rest, ...shared].join(" · ")), missed),
          make("div", "options", ...sides.map(([side, label], at) => {
            const option = make("button", "", make("span", "", drawing("circle", 15), label), ...lines[at].map(line => make("span", "", line)));
            option.type = "button";
            option.dataset.side = side;
            option.onclick = () => choose(key, side);
            return option;
          })));
        row.dataset.key = key;
        row.setAttribute("role", "group");
        row.setAttribute("aria-label", name);
        return row;
      }));
      mark();
      summarize();
    }
    function turn(step) {
      offset += step;
      render();
      body.scrollTop = 0;
      const pressed = el(step < 0 ? "previous" : "next");
      if (pressed.disabled) el("choices").querySelector("button").focus({ preventScroll: true });
    }
    el("previous").onclick = () => turn(-pageSize);
    el("next").onclick = () => turn(pageSize);
    function review(result) {
      if (result.applied) {
        success(pairing);
        show("storage");
        details();
        message("good", "Sync complete", result.uploaded.toLocaleString() + " sent · " + result.downloaded.toLocaleString() + " received");
        void optionalFoods();
        void checkVersion(true);
        return;
      }
      preview = result;
      decisions.clear();
      offset = 0;
      missing = false;
      plan = result.conflicts.length ? undefined : result;
      if (result.conflicts.length || result.removed_local || result.removed_remote) {
        paused = true;
        indicator("Review changes");
      }
      show("review");
      render();
    }
    el("prefer").onchange = () => {
      const side = el("prefer").value;
      el("prefer").value = "";
      decisions.clear();
      if (side !== "none") for (const key of preview.conflicts) decisions.set(key, side);
      missing = false;
      mark();
      summarize();
    };
    el("server").oninput = () => {
      el("server-open").hidden = !readable(el("server").value);
      el("server-error").hidden = true;
      el("server").removeAttribute("aria-invalid");
    };
    el("choose").onclick = run(async () => {
      const server = el("server").value.trim();
      el("server").oninput();
      try { if (!await request("syncConnect", server)) return; }
      catch (error) {
        if (!/address/.test(reason(error))) throw error;
        el("server-error").textContent = reason(error);
        el("server-error").hidden = false;
        el("server").setAttribute("aria-invalid", "true");
        return;
      }
      await update();
      working("Checking for changes…");
      review(await request("syncPreview", pairing));
    });
    el("preview").onclick = run(async () => review(await request("syncPreview", pairing)),
      "Checking for changes…", "Your preview will open next.");
    el("now").onclick = run(async () => {
      try { review(await request("syncNow", pairing)); }
      catch (error) {
        dress("now", "Retry sync", "sync");
        throw error;
      }
    }, "Syncing changes…");
    const choices = () => decisions.size ? Object.fromEntries(decisions) : null;
    const planned = run(async () => {
      plan = await request("syncPlan", preview.preview_id, choices());
      offset = 0;
      show("review");
      render();
    });
    const applied = run(async () => review(await request("syncApply", preview.preview_id, choices())), "Syncing changes…");
    el("apply").onclick = event => {
      if (plan) return applied(event);
      if (!undecided()) return planned(event);
      const key = preview.conflicts.find(key => !decisions.has(key));
      const at = preview.conflicts.indexOf(key);
      offset = at - at % pageSize;
      missing = true;
      render();
      const option = el("choices").children[at % pageSize].querySelector("button");
      option.focus();
      option.closest(".row").scrollIntoView({ block: "nearest" });
    };
    const saveBackup = run(async () => {
      const folder = await request("backup");
      if (folder) message("good", "Backup saved", fold("Show folder", folder));
    });
    el("backup").onclick = el("backup-first").onclick = saveBackup;
    el("back-up-first").hidden = el("files").hidden = web;
    el("revoke").append(note("warn", "Revoke access separately", "Remove this device on your server to revoke its access."));
    el("disconnect").onclick = event => {
      opener = event.currentTarget;
      show("leave", "Disconnect Server");
      arrive();
    };
    el("leave-server").onclick = run(async () => {
      await request("syncDisconnect", pairing);
      if (pairing) {
        write(pref("enabled"), null);
        write(pref("last"), null);
      }
      show("storage");
      await update();
    });

    // A backup, an import and a download each show what they will do first.
    function confirm(next, heading, label, name, ...nodes) {
      tool = next;
      if (screen !== "confirm") show("confirm", heading);
      el("details").replaceChildren(...nodes);
      dress("confirm-tool", label, name);
    }
    const reviewBackup = byDay => run(async () => {
      const result = await (byDay ? request("toolsRestore", el("day").value) : request("toolsRestore"));
      if (!result) return;
      const dates = !result.count ? "No food entries" : result.from === result.to ? day(result.to) : day(result.from) + " – " + day(result.to);
      confirm({ id: result.id, kind: "restore" }, "Review Backup", "Restore to new folder…", "folder", ...[
        heading("calendar", dates, "blue"),
        counts([[result.count, "Food entry", "Food entries", "food"], [result.activities, "Activity", "Activities", "activity", "mint"]]),
        result.upgrade && note("warn", "Older backup", "Only the restored copy will upgrade. The original backup still works with version 0.6.1."),
        note("info", "Restore to a separate diary", "Choose a new folder. The copy opens offline in another window. Your current diary and device key stay here."),
        make("p", "", "Use Open restored to return to the copy later."),
      ].filter(Boolean));
    });
    el("restore").onclick = reviewBackup(false);
    el("restore-day").onclick = reviewBackup(true);
    function restored(result) {
      if (result) message("good", "Restored in a separate window", "Your original diary stays here.", fold("Show folder", result.folder));
    }
    el("open-copy").onclick = run(async () => restored(await request("toolsOpenCopy")));
    // Each program that opens this diary makes these by itself.
    async function dailies() {
      const { enabled, days } = await request("automaticBackups");
      el("daily").checked = enabled;
      el("daily-help").textContent = days.length ? "Latest copy · " + day(days[0]) : "Up to five daily copies on the same disk.";
      el("day").replaceChildren(...days.map(date => new Option(day(date), date)));
      el("dailies").hidden = web || !days.length;
    }
    el("daily").onchange = run(async () => {
      try { await request("setSetting", "automatic_backups", String(el("daily").checked)); }
      finally { await dailies(); }
    });
    void dailies().catch(() => { el("daily").closest(".group").hidden = true; });

    el("import-source").onchange = () => {
      const source = el("import-source").value, own = source === "nutriterm";
      el("csv-columns").hidden = source !== "csv";
      dress("import-folder", own ? "Choose Nutriterm file…" : "Choose CSV folder…", own ? "file" : "folder");
      el("import-help").textContent = own
        ? "One CSV or JSON file up to 64 MB. Imports calories and macros as custom foods. Restore a backup for a full diary."
        : source === "csv" ? "Use totals per portion. Limit the folder to 64 MB."
        : "Choose a folder with the original unzipped CSV files, up to 64 MB. Review before importing.";
    };
    el("import-source").onchange();
    function tally({ source, counts: c, skipped }) {
      return source === "nutriterm" ? [[c.diary_entries, "Food entry", "Food entries"], [c.custom_foods, "New food", "New foods"], [skipped, "Skipped", "Skipped"]]
        : [[c.diary_entries, "Food entry", "Food entries"], [c.daily_meals, "Meal", "Meals"], [c.custom_foods, "Food", "Foods"],
          [c.activity_entries, "Activity", "Activities"], [c.weight_log + c.body_fat_log, "Measurement", "Measurements"], [c.daily_notes, "Note", "Notes"]];
    }
    function reviewImport(data) {
      const own = data.source === "nutriterm", { files = [], messages = [], ignored = [] } = data;
      const option = [...el("import-source").options].find(option => option.value === data.source);
      const warnings = data.warnings || messages.length;
      let weights;
      if (data.weights) {
        const unit = make("select", "", new Option("Pounds", "lb"), new Option("Kilograms", "kg"));
        unit.id = "weight-unit";
        unit.value = data.weights[0];
        unit.onchange = run(async () => reviewImport(await request("toolsWeightUnit", tool.id, unit.value)));
        const example = make("p", "", make("small", "", "Preview"), make("br", ""), make("code", "", data.weights[1].replace(/^[^:]*: /, "")));
        example.setAttribute("aria-live", "polite");
        weights = make("div", "group", make("div", "fields", make("label", "field", "Weights are in", unit), example));
      }
      confirm({ id: data.id, kind: "import" }, "Review Import", "Import now", "import", ...[
        heading("sheet", option?.textContent || data.source),
        make("p", "", data.mode === "skip" ? "Skip matching entries." : "Append entries, including duplicates."),
        counts(tally(data)),
        weights,
        own && note("info", "Food names, grams and exported nutrients only", "Restore a backup for meal times, recipes, micronutrients and other records."),
        data.different && make("p", "", plural(data.different, "changed entry", "changed entries") + " kept as saved."),
        warnings && note("warn", plural(warnings, "warning", "warnings") + " · Check the source files", messages.join("\n"),
          data.more && data.more + " more kinds of warning. To list every row, preview the folder in the terminal with nutriterm --json import-data ./export --dry-run"),
        data.legacy && note("warn", "Older imports detected", "Check your original files for missing nutrients or units."),
        ignored.length && make("p", "", (ignored.length < 12 ? "Ignored columns · " : "Ignored columns (first 12) · ") + ignored.join(", ")),
        !own && data.skipped && fold(plural(data.skipped, "unsupported or calculated file", "unsupported or calculated files") + " skipped",
          files.join(", ") + (data.skipped > files.length ? " and " + (data.skipped - files.length) + " more" : "")),
      ].filter(Boolean));
    }
    el("import-folder").onclick = run(async () => {
      const result = await request("toolsImport", el("import-source").value, el("import-mode").value);
      if (result) reviewImport(result);
    });
    // The review already listed the files and warnings. Keep only their counts.
    function imported(data) {
      const own = data.source === "nutriterm";
      const text = [...tally(data).map(([count, one, many]) => plural(count, one, many).toLowerCase()),
        data.different && plural(data.different, "changed entry", "changed entries") + " kept as saved",
        !own && data.skipped && plural(data.skipped, "file", "files") + " skipped",
        data.warnings && plural(data.warnings, "warning", "warnings")].filter(Boolean).join(" · ");
      const open = make("button", "quiet", drawing("diary"), "View in diary");
      open.type = "button";
      open.onclick = () => {
        panel.close();
        document.querySelector('nav[aria-label="Nutriterm"] a')?.click();
      };
      message("good", "Import complete", text, open);
    }
    el("confirm-tool").onclick = run(async () => {
      const { id, kind } = tool;
      tool = undefined;
      show(tab);
      if (kind === "catalog") return installCatalog(id);
      if (kind === "restore") slot = el("backup-note");
      working(kind === "restore" ? "Working…" : "Importing…");
      const result = await request("toolsConfirm", id);
      if (kind === "restore") return restored(result);
      refresh();
      imported(result);
    });
    const withdraw = run(async () => {
      const { id } = tool;
      tool = undefined;
      show(tab);
      await request("toolsCancel", id);
    });
    el("cancel").onclick = el("back").onclick = event => {
      if (screen === "review" && plan && preview.conflicts.length) {
        plan = undefined;
        show("review");
        render();
        return arrive();
      }
      if (tool && tool.kind !== "catalog") return withdraw(event);
      tool = undefined;
      show(tab);
      arrive();
    };

    const today = new Date();
    const localDate = date => [date.getFullYear(), String(date.getMonth()+1).padStart(2,"0"), String(date.getDate()).padStart(2,"0")].join("-");
    el("to").value = localDate(today);
    today.setDate(today.getDate() - 30);
    el("from").value = localDate(today);
    for (const format of ["csv", "json"]) el(format).onclick = run(async () => {
      const from = el("from").value, to = el("to").value;
      const wrong = !from || !to || to < from;
      for (const id of ["from", "to"]) el(id).setAttribute("aria-invalid", String(wrong));
      if (wrong) return message("bad", "Check the date range", "Enter both dates. The end date must be on or after the start date.");
      const result = await request("toolsExport", format, from, to);
      if (result) message("good", plural(result.count, "entry", "entries") + " saved", fold("Show file", result.path));
    });

    let sourceRead = 0;
    const counting = (...nodes) => el("counting").replaceChildren(...nodes);
    function sources(items) {
      sourceRead++; // Newer than any count still being read.
      counting();
      el("sources").hidden = !items.length;
      el("sources").replaceChildren(...items.map(({ name, count }) =>
        make("div", "between", make("dt", "", name), make("dd", "", count.toLocaleString()))));
    }
    async function countFoods() {
      const read = ++sourceRead;
      counting();
      if (el("sources").hidden) counting(note("busy", "Counting foods…"), make("div", "bar"));
      try {
        const items = await request("toolsSources");
        if (panel.open && read === sourceRead) sources(items);
      } catch (error) {
        if (!panel.open || read !== sourceRead) return;
        const again = make("button", "", drawing("sync"), "Try again");
        again.type = "button";
        again.onclick = countFoods;
        counting(note("bad", "Couldn’t count installed foods", reason(error)), make("div", "actions", again));
      }
    }
    // Changing tabs only reads, so it never waits for a transfer.
    for (const node of buttons) node.onclick = () => {
      show(node.getAttribute("aria-controls"));
      node.focus({ preventScroll: true });
      if (screen === "catalogs") void countFoods();
    };
    const downloads = {
      "off-library": ["About 112 MB from GitHub", "Search 520,432 packaged foods by name or barcode."],
      branded: ["About 441 MB from USDA", "Allow several GB of free disk space and memory. Installation may take several minutes."],
      dsld: ["About 584 MB from NIH", "Allow 1 GB of free space and a minute or two to install."],
      "sr-legacy": ["About 6 MB from USDA", "Included with new diaries."],
      fndds: ["About 3 MB from USDA", "Included with new diaries. Only missing foods download."],
    };
    const catalog = () => el("catalog").selectedOptions[0];
    const size = ([amount, text]) => make("div", "size", make("b", "", amount), make("p", "", text));
    el("catalog").onchange = () => {
      const download = downloads[catalog().value];
      el("catalog-note").replaceChildren(download ? size(download) : make("p", "", "No internet connection needed."));
      if (download) dress("install", "Review download", "download");
      else if (catalog().value === "supplements") dress("install", "Install", "package");
      else dress("install", "Choose file and import…", "folder");
    };
    el("catalog").onchange();
    async function installCatalog(id) {
      slot = el("installing");
      working("Installing catalog…");
      const result = await request("toolsCatalog", id);
      if (!result) return;
      sources(result);
      refresh();
      slot = el("installed");
      message("good", "Catalog installed", catalog().textContent);
    }
    el("install").onclick = event => {
      const id = catalog().value;
      if (!downloads[id]) return run(() => installCatalog(id))(event);
      opener = event.currentTarget;
      confirm({ id, kind: "catalog" }, "Review Download", "Download and install", "download",
        heading("package", catalog().textContent), size(downloads[id]),
        note("good", "Your diary stays private", "Nothing from your diary is sent during the download."));
      arrive();
    };
    el("done").onclick = el("close").onclick = () => panel.close();
    // Native dialogs report the backdrop as the dialog itself, including
    // on WebKit. Ignore padding clicks and drags that start in the panel.
    const outside = event => {
      if (event.target !== panel) return false;
      const r = panel.getBoundingClientRect();
      return event.clientX < r.left || event.clientX >= r.right ||
        event.clientY < r.top || event.clientY >= r.bottom;
    };
    let backdrop = false;
    panel.addEventListener("pointerdown", event => {
      backdrop = !busy && event.button === 0 && outside(event);
    });
    panel.addEventListener("click", event => {
      if (backdrop && !busy && outside(event)) panel.close();
      backdrop = false;
    });
    panel.addEventListener("cancel", event => { if (busy) event.preventDefault(); });
    // Chromium lets a second Escape close a dialog without a cancel event.
    const hold = event => { if (busy && event.key === "Escape") event.preventDefault(); };
    window.addEventListener("keydown", hold, true);
    window.addEventListener("nutriterm-sync-state", details);
    panel.addEventListener("close", () => {
      window.removeEventListener("keydown", hold, true);
      window.removeEventListener("nutriterm-sync-state", details);
      if (tool && tool.kind !== "catalog") void request("toolsCancel", tool.id).catch(() => {});
      panel.remove();
      void changes();
      schedule(pending ? 2500 : 60000);
    });
    (document.querySelector("#root [data-theme]") || document.body).append(panel);
    show(libraryOnly ? "catalogs" : "storage");
    panel.showModal();
    el("nt-sync-title").focus();
    if (libraryOnly) void countFoods();
    void run(update)();
  });
})();
