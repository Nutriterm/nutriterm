// The desktop renderer only needs its local invocation interface. The browser
// key unlocks one tab. A separate operator-approved device file enables sync.
(() => {
  "use strict";
  const storage = "nutriterm.web-session.v1";
  const gate = document.getElementById("nt-unlock");
  const picker = document.getElementById("nt-file");
  const open = document.getElementById("nt-open");
  const message = document.getElementById("nt-message");
  // The folder is named after this version's files.
  const [, version] = new URL(document.currentScript.src).pathname.split("/");
  const send = (path, init) => fetch("/api/" + path, {
    method: "POST", cache: "no-store", credentials: "omit", redirect: "error",
    mode: "same-origin", ...init,
  });
  const pause = ms => new Promise(done => setTimeout(done, ms));
  // Browsers leave randomUUID out of pages on plain HTTP.
  const uuid = () => crypto.randomUUID?.() ?? "10000000-1000-4000-8000-100000000000".replace(/[018]/g,
    digit => (digit ^ crypto.getRandomValues(new Uint8Array(1))[0] & 15 >> digit / 4).toString(16));
  let locked; // Set while the key prompt covers an open page.
  let focused; // The field someone was in when they left a page that is kept.
  let emptied = []; // Safari would do that to fields without autofill in it.
  let expiry;
  let unlocks = 0;
  let asking = 0;
  let lasting = 0; // Bytes on their way that outlive the page.
  let installing = false;
  let diary; // Which one the open page shows.
  let session;
  try {
    const saved = JSON.parse(sessionStorage.getItem(storage));
    if (saved?.expires > Date.now() && /^[0-9a-f]{64}$/.test(saved?.id)
        && /^[0-9a-f-]{36}$/.test(saved?.tab)) session = saved;
  } catch { /* A private session works without tab storage. */ }

  // A duplicated tab inherits sessionStorage. Only the original page can
  // resume its diary connection and its undo history. Keep the independent
  // random tab name separate from the credential.
  async function claimTab() {
    if (!navigator.locks || !session.tab) return false;
    return new Promise(resolve => {
      navigator.locks.request("nutriterm-tab-" + session.tab, { ifAvailable: true }, lock => {
        resolve(Boolean(lock));
        if (lock) return new Promise(release =>
          window.addEventListener("pagehide", () => release(), { once: true }));
      }).catch(() => resolve(false));
    });
  }

  function forget() {
    session = null;
    try { sessionStorage.removeItem(storage); } catch { /* in memory only */ }
  }
  function headers() {
    if (!session) throw Error("This diary is locked.");
    return { Authorization: "Bearer " + session.id, "Content-Type": "application/json" };
  }
  window.nutritermWeb = true;
  // Capture the operator's source offer before removing the unlock screen.
  window.nutritermSourceUrl = document.querySelector("#nt-source a[rel=noreferrer]:not([href='/LICENSE'])")?.href;
  window.nutritermWebLock = () => {
    if (!session) return;
    const authorization = headers();
    forget();
    document.body.hidden = true;
    void send("lock", { headers: authorization, keepalive: true }).catch(() => {});
    location.reload();
  };
  // Safari can keep a page someone left and bring it back with all that was
  // typed. It leaves out of sight, and only the key prompt shows until the host
  // has accepted its session or the key again. Without any text it starts over.
  // A download or a link that opens elsewhere has no "pagehide".
  window.addEventListener("pagehide", event => {
    if (!event.persisted) return;
    emptied = [...document.querySelectorAll("input[autocomplete=off]")];
    for (const field of emptied) field.autocomplete = "on";
    if (locked) return;
    focused = document.activeElement;
    document.documentElement.dataset.ntLocked = "";
  });
  window.addEventListener("pageshow", async event => {
    if (!event.persisted) return;
    for (const field of emptied) field.autocomplete = "off";
    if (locked) return;
    const keep = session && unsaved();
    delete document.documentElement.dataset.ntLocked; // Or it has no scroll position.
    cover(focused);
    focused = null;
    if (!keep) {
      message.textContent = "Opening diary…";
      return location.reload();
    }
    if (session.expires <= Date.now()) return forget();
    await unlock();
    if (!locked) window.dispatchEvent(new Event("nutriterm-refresh"));
  });

  // Everything a covered page must not hear. Its own listeners come later.
  const typed = new Set();
  window.addEventListener("input", event => {
    for (const field of typed) if (!field.isConnected) typed.delete(field);
    typed.add(event.target);
  }, true);
  for (const type of ["keydown", "keypress", "keyup", "pointerdown", "pointerup", "pointercancel",
    "mousedown", "mouseup", "click", "dblclick", "auxclick", "contextmenu", "touchstart", "touchend",
    "wheel", "copy", "cut", "paste", "focus", "blur", "focusin", "focusout", "close", "cancel", "popstate"]) {
    window.addEventListener(type, event => {
      if (!locked && !focused) return;
      event.stopImmediatePropagation();
      if (type === "popstate" && locked) locked.moved = true;
      if (type !== "click") return;
      if (open.contains(event.target)) picker.click();
      // Leaving the page would lose what it holds.
      const link = event.target.closest?.("a");
      if (link) link.target = "_blank";
    }, true);
  }

  // The host doesn't know this tab any more: twelve hours passed, it restarted,
  // or newer tabs took its place.
  function expire() {
    if (locked) return;
    forget();
    if (!installing) return cover();
    // The new version brings its own page.
    document.body.hidden = true;
    location.reload();
  }
  // The page and all that was typed in it wait out of sight until the key is
  // chosen again.
  function cover(field = document.activeElement) {
    clearTimeout(expiry);
    const root = document.documentElement;
    const { style: { zoom } } = root;
    const { scrollX: left, scrollY: top } = window;
    const dialogs = [...document.querySelectorAll("dialog:modal")];
    const state = locked = { moved: false };
    state.opened = new Promise(resolve => {
      state.uncover = () => {
        gate.remove();
        gate.removeAttribute("role");
        delete root.dataset.ntLocked;
        root.style.zoom = zoom;
        for (const dialog of dialogs) dialog.showModal();
        field?.focus({ preventScroll: true });
        window.scrollTo(left, top);
        locked = null;
        window.nutritermLocked = false;
        resolve();
        if (state.moved) window.dispatchEvent(new PopStateEvent("popstate", { state: history.state }));
        // Read what changed meanwhile, as when someone comes back to the window.
        window.dispatchEvent(new Event("focus"));
      };
    });
    window.nutritermLocked = true;
    // A modal dialog would keep the prompt out of reach.
    for (const dialog of dialogs) dialog.close();
    for (const { srcObject } of document.querySelectorAll("video")) {
      for (const camera of srcObject?.getTracks() ?? []) camera.stop();
    }
    for (const details of gate.querySelectorAll("details")) details.open = false;
    message.textContent = "";
    open.disabled = false;
    // The page never moves on to a new day under an open dialog.
    gate.setAttribute("role", "dialog");
    root.style.zoom = "";
    root.dataset.ntLocked = "";
    document.body.append(gate);
    window.scrollTo(0, 0);
  }

  const unsaved = () => [...typed].some(field => field.isConnected)
    || document.querySelector('textarea, dialog[open], [role="dialog"]')
    || !window.dispatchEvent(new Event("beforeunload", { cancelable: true }));
  // Open the new version once nothing can get lost. Otherwise this page keeps
  // working and tries again after the next lock.
  async function renew() {
    do await pause(1000); while (asking && !locked);
    if (!locked && !unsaved()) location.reload();
  }

  // When someone starts to leave, Safari drops the answers to all that is on its
  // way and tells nobody. If they stay or come back, every later save would wait
  // for them. So stop waiting then, which asks again.
  const unheard = new Map();
  for (const type of ["beforeunload", "pagehide"]) {
    window.addEventListener(type, event => {
      if (!event.isTrusted) return;
      const left = Date.now() + 100;
      setTimeout(() => {
        for (const [drop, since] of unheard) if (since < left) drop();
      }, 2000);
    });
  }
  // One try. Unless the host itself says no, the save may have happened.
  async function ask(body, options) {
    const init = { headers: headers(), body, ...options };
    const unanswered = error => Object.assign(error, { unanswered: true });
    const text = "Couldn’t reach this diary. Check the web host.";
    let response, reply, drop;
    const dropped = new Promise((_, reject) => { drop = reject; });
    unheard.set(drop, Date.now());
    try {
      response = await Promise.race([send("request", init), dropped]);
      if (response.ok) reply = await Promise.race([response.json(), dropped]);
    } catch { throw unanswered(TypeError(text)); } finally { unheard.delete(drop); }
    if (response.status === 401) {
      throw Object.assign(unanswered(Error("Unlock your diary again.")), { expired: true });
    }
    if (!reply) throw unanswered(Error(text));
    if (reply.error) throw Error(reply.error);
    return reply.value;
  }
  // The host answers a repeated id with the first result, so a lost reply can
  // be asked for again without saving twice. It keeps them for an hour. A page
  // can sleep for longer.
  async function request(method, args, save, signal) {
    const request_id = save ?? uuid();
    const body = JSON.stringify({ method, args, request_id });
    // Let a last save finish even if the tab is closing. Browsers take 64 KiB
    // for all of them together, so a long one leaves room for the short ones.
    const last = save || method === "updateProfile";
    const size = last ? new Blob([body]).size : Infinity;
    let lost;
    asking++;
    try {
      for (;;) {
        await locked?.opened;
        if (lost && Date.now() - lost.since > 50 * 60 * 1000) throw lost.error;
        const used = session;
        const since = Date.now();
        const keepalive = lasting + size <= (size < 4096 ? 65536 : 60000);
        if (keepalive) lasting += size;
        try {
          return await ask(body, { signal, keepalive });
        } catch (error) {
          if (error.expired) {
            if (session === used) expire();
            continue;
          }
          if (!error.unanswered || !request_id || lost || signal?.aborted) throw error;
          lost = { error, since };
          await pause(500);
        } finally {
          if (keepalive) lasting -= size;
        }
      }
    } finally {
      asking--;
    }
  }
  function chooseDevice() {
    return new Promise(resolve => {
      const file = document.createElement("input");
      file.type = "file";
      file.onchange = () => resolve(file.files[0]);
      file.oncancel = () => resolve(null);
      file.click();
    });
  }
  // The host answers at once, then restarts into the new version. Sessions end
  // with the old one, so request() reloads this page when the new one is up.
  async function installUpdate(args) {
    const mark = "nutriterm.update";
    let state = await request("installUpdate", args);
    let contact = Date.now();
    try { sessionStorage.setItem(mark, args[0]); } catch { /* No result to show later. */ }
    while (state === "working") {
      await new Promise(done => setTimeout(done, 1000));
      try {
        state = await request("installStatus", []);
        contact = Date.now();
      } catch {
        // Backing up a large diary takes a while. Show the host's own page
        // or the browser's error after that.
        if (session && Date.now() - contact > 5 * 60 * 1000) window.nutritermWebLock();
        if (!session) return new Promise(() => {});
      }
    }
    try { sessionStorage.removeItem(mark); } catch { /* Nothing was saved. */ }
    throw Error("Couldn’t install the update.");
  }
  async function invoke(command, { method, args, request_id, signal }) {
    if (command !== "local" || !Array.isArray(args)) throw Error("Unsupported command.");
    if (method === "windowZoom") {
      const scale = args[0];
      if (!Number.isFinite(scale) || scale < 50 || scale > 200) throw Error("Invalid zoom.");
      document.documentElement.style.zoom = String(scale / 100);
      return null;
    }
    if (method === "displayLayout") return null;
    if (method === "installUpdate") {
      installing = true;
      return installUpdate(args).finally(() => { installing = false; });
    }
    // Each sign-in counts versions from its own start.
    if (method === "dataVersion") return unlocks + "." + await request(method, args);
    if (method === "syncConnect") {
      const file = await chooseDevice();
      if (!file) return null;
      if (file.size > 128) throw Error("Choose the device file created on your sync server.");
      const key = (await file.text()).trim();
      if (!/^[0-9a-f]{64}$/.test(key)) throw Error("Choose the device file created on your sync server.");
      return request(method, [args[0], key], request_id, signal);
    }
    return request(method, args, request_id, signal);
  }
  function script(file) {
    return new Promise((resolve, reject) => {
      const tag = document.createElement("script");
      tag.src = file;
      tag.onload = resolve;
      tag.onerror = () => reject(Error("Reload this page to reconnect."));
      document.head.appendChild(tag);
    });
  }
  async function start() {
    window.__TAURI__ = { core: { invoke } };
    await script("/" + version + "/app.js");
    await script("/" + version + "/sync.js");
    if (!locked) gate.remove();
  }
  async function unlock(file) {
    open.disabled = true;
    message.textContent = "Opening diary…";
    let current = version;
    try {
      if (file) {
        if (file.size > 128) throw Error("Choose the browser key created on this host.");
        const key = (await file.text()).trim();
        if (!/^nutriterm-web-v1:[0-9a-f]{64}$/.test(key)) throw Error("Choose the browser key created on this host.");
        // The host may keep another time zone, and an assistant asks it for today.
        const offset = { "Nutriterm-UTC-Offset": String(-new Date().getTimezoneOffset()) };
        const response = await send("unlock", { body: key, headers: offset });
        if (!response.ok) throw Error("This key didn’t open the diary. Check your browser key.");
        const { session: id, assets, diary } = await response.json();
        current = assets;
        session = { id, diary, expires: Date.now() + 12 * 60 * 60 * 1000, tab: uuid() };
        if (await claimTab()) {
          try { sessionStorage.setItem(storage, JSON.stringify(session)); } catch { /* in memory only */ }
        }
      } else if (!await claimTab()) {
        forget();
        message.textContent = "";
        open.disabled = false;
        return;
      }
      // A broken or inaccessible sync configuration should never block local use.
      await ask(JSON.stringify({ method: "dataVersion", args: [] }));
      unlocks++;
      expiry = setTimeout(expire, Math.max(0, session.expires - Date.now()));
      if (!locked) {
        ({ diary } = session);
        return await start();
      }
      if (session.diary !== diary) {
        // Nothing typed for one diary is ever saved in another.
        document.body.hidden = true;
        return location.reload();
      }
      locked.uncover();
      if (current !== version) void renew();
    } catch (error) {
      if (error.expired) forget();
      message.textContent = error instanceof TypeError ? "Check the connection to your web host." : error.message;
      open.disabled = false;
    }
  }
  open.onclick = () => picker.click();
  picker.onchange = () => {
    const file = picker.files[0];
    picker.value = "";
    if (file) void unlock(file);
  };
  if (session) void unlock();
  else open.disabled = false;
})();
