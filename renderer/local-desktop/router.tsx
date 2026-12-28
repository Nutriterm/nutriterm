import { useEffect, useMemo, useState, useSyncExternalStore, type ComponentProps } from "react";
import { localIsoDate } from "@/lib/iso-date";
import { leave } from "@/lib/unsaved";
import { assistantGuide, latestRelease, sameApp, sameDocument } from "./locations";

const paths = ["diary", "nutrients", "trends", "profile", "settings"];
const routeEvent = "nutriterm-route";
const paramsEvent = "nutriterm-query";
let currentUrl = location.href;
/** What the page shows. The address is ahead of it while Back or Forward
 *  waits for a save. */
export const shownSearch = () => new URL(currentUrl).search;
const query = () => location.search;
const subscribe = (notify: () => void) => {
  window.addEventListener(paramsEvent, notify);
  return () => window.removeEventListener(paramsEvent, notify);
};

// The diary and chart range controls update history directly to avoid a
// full route change. Keep the date in the rail current on those edits too.
for (const name of ["pushState", "replaceState"] as const) {
  const write = history[name].bind(history);
  history[name] = (...args) => {
    write(...args);
    currentUrl = location.href;
    window.dispatchEvent(new Event(paramsEvent));
  };
}
const inDiary = (url: string) => (new URL(url).searchParams.get("tab") ?? "diary") === "diary";
let passing = false;
// Registered before any view's own listener, so nothing moves on early.
window.addEventListener("popstate", event => {
  if (passing) return;
  event.stopImmediatePropagation();
  leave(() => {
    const sameDiary = inDiary(currentUrl) && inDiary(location.href) && document.querySelector("[data-diary-heading]");
    currentUrl = location.href;
    window.dispatchEvent(new Event(paramsEvent));
    if (!sameDiary) return void window.dispatchEvent(new Event(routeEvent));
    // An open diary changes the day itself, from its own copies.
    passing = true;
    window.dispatchEvent(new PopStateEvent("popstate"));
    passing = false;
  }, () => history.replaceState(null, "", currentUrl));
});

export function useSearchParams() {
  const search = useSyncExternalStore(subscribe, query);
  return useMemo(() => new URLSearchParams(search), [search]);
}
export function usePathname() { return "/app/" + (useSearchParams().get("tab") || "diary"); }
export function useLinkStatus() { return { pending: false }; }

function localUrl(href: string) {
  const url = new URL(href, location.href);
  const path = url.pathname.slice("/app/".length);
  if (!href.startsWith("/app/") || !sameApp(url) || !url.pathname.startsWith("/app/") || !paths.includes(path)) {
    throw Error("Unsupported diary link.");
  }
  const params = url.searchParams;
  params.set("tab", path);
  if ((path === "diary" || path === "nutrients") && !params.has("date")) {
    params.set("date", localIsoDate(new Date()));
  }
  return "?" + params + url.hash;
}

async function navigate(href: string, replace = false) {
  const url = localUrl(href);
  leave(() => {
    if (replace) history.replaceState(null, "", url);
    else history.pushState(null, "", url);
    window.dispatchEvent(new Event(routeEvent));
  });
}
let reread: () => Promise<void> = async () => {};
const router = {
  push: (href: string) => navigate(href),
  replace: (href: string) => navigate(href, true),
  /** Done once the page has what was just saved. */
  refresh: () => {
    window.dispatchEvent(new Event("nutriterm-edited"));
    return reread();
  },
};
export function useRouter() { return router; }

export default function Link({ href, children, onClick, prefetch, ...attrs }: ComponentProps<"a"> & { prefetch?: boolean }) {
  void prefetch; // Next-specific prop, never pass it to the anchor.
  return <a {...attrs} href={href && localUrl(href)} onClick={event => {
    onClick?.(event);
    if (!event.defaultPrevented && href) {
      event.preventDefault();
      navigate(href);
    }
  }}>{children}</a>;
}

export function openSync() { window.dispatchEvent(new Event("open-sync")); }
export function openFoodLibrary() { window.dispatchEvent(new CustomEvent("open-sync", { detail: "catalogs" })); }

// The shared rail reserves this slot for account actions on the web.
export function LogoutButton({ className }: { className: string }) {
  const [status, setStatus] = useState("");
  const label = window.nutritermWeb ? "Sync settings" : "Sync & backups";
  useEffect(() => {
    function update(event: Event) { setStatus((event as CustomEvent<string>).detail); }
    window.addEventListener("nutriterm-sync-state", update);
    return () => window.removeEventListener("nutriterm-sync-state", update);
  }, []);
  return <button type="button" className={className} onClick={openSync} aria-label={label}>
    <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24"
      fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
      <path d="M3 11a9 9 0 0 1 15.5-5L21 9m0-6v6h-6m6 4a9 9 0 0 1-15.5 5L3 15m0 6v-6h6" />
    </svg>
    <span>{label}<small aria-live="polite" style={{display: "block", color: "var(--accent)"}}>{status}</small></span>
  </button>;
}

export function bindRoutes(onNavigate: () => void, onRefresh: (event?: Event) => Promise<void>, beforeSearch?: () => void) {
  reread = onRefresh;
  const fields = 'input, textarea, select, [contenteditable], [role="textbox"], [role="combobox"]';
  const dialogs = 'dialog[open], [role="dialog"], [role="alertdialog"], [role="menu"]';
  let midnight = localIsoDate(new Date());
  let pointerDown = false;
  let prefixUntil = 0;
  const clear = () => { pointerDown = false; prefixUntil = 0; };
  const pressed = () => { pointerDown = true; prefixUntil = 0; };
  const released = () => { pointerDown = false; };
  const navigated = () => { midnight = localIsoDate(new Date()); };
  function followToday() {
    const today = localIsoDate(new Date());
    if (today === midnight || document.hidden) return;
    const params = new URLSearchParams(location.search);
    const tab = params.get("tab") ?? "diary";
    if ((tab !== "diary" && tab !== "nutrients") || (params.get("date") ?? midnight) !== midnight) {
      midnight = today;
      return;
    }
    // Keep edits and selections on their original date. Recheck on the
    // next tick, including after a laptop wakes from a multi-day sleep.
    if (pointerDown || document.activeElement?.closest(fields) ||
        (tab === "diary" && !document.querySelector("[data-diary-heading]")) || document.querySelector(
          dialogs + ', [aria-busy="true"], [aria-label="Clear diary selection"], main [inert], main textarea, [data-unsaved], main [role="alert"]'
        )) return;
    midnight = today;
    params.set("date", today);
    history.replaceState(null, "", "?" + params);
    onNavigate();
  }
  // The app ships one local document. Reject any unhandled outbound
  // anchor in shared views, including middle-clicks and custom schemes.
  function allowDocumentLinks(event: MouseEvent) {
    const anchor = event.target instanceof Element && event.target.closest("a[href]");
    if (!anchor) return;
    try {
      const url = new URL(anchor.getAttribute("href")!, location.href);
      if (sameDocument(url)) return;
      if (window.nutritermWeb && anchor.getAttribute("target") === "_blank" &&
          anchor.getAttribute("rel")?.split(/\s+/).includes("noreferrer") &&
          (url.protocol === "https:" || url.protocol === "http:") &&
          [latestRelease, assistantGuide, window.nutritermSourceUrl, location.origin + "/LICENSE",
           location.origin + "/RENDERER-LICENSES.txt"].includes(url.href)) return;
    } catch { /* Invalid link. */ }
    event.preventDefault();
  }
  function shortcut(event: KeyboardEvent) {
    const prefixed = prefixUntil > performance.now();
    prefixUntil = 0;
    if (event.defaultPrevented || event.isComposing || event.altKey ||
        document.querySelector(dialogs)) return;
    const typing = event.target instanceof Element && event.target.closest(fields);
    const modified = event.ctrlKey || event.metaKey;
    const web = window.nutritermWeb;
    if (event.shiftKey && (modified || (event.key !== "/" && !(web && prefixed)))) return;
    if (web && !typing && !modified && !event.repeat && event.key.toLowerCase() === "g") {
      prefixUntil = performance.now() + 1400;
      return;
    }
    let target: HTMLElement | null = null;
    const digit = /^[1-5]$/.test(event.key) ? event.key : /^Digit([1-5])$/.exec(event.code)?.[1];
    if (web ? !modified && prefixed && !typing && digit : modified) {
      const index = event.key === "," ? 5 : Number(digit);
      if (index > 0 && index <= paths.length) target = document.querySelector(
        'nav[aria-label="Nutriterm"] a:nth-child(' + index + ')');
    } else if (!modified && event.key === "/" && !typing && !event.repeat) {
      target = document.querySelector("[data-diary-heading] button");
      if (!target && !document.querySelector("[data-unsaved]")) {
        target = document.querySelector('nav[aria-label="Nutriterm"] a:first-child');
        if (target) beforeSearch?.();
      }
    }
    if (target) {
      event.preventDefault();
      target.click();
    }
  }
  window.addEventListener(routeEvent, onNavigate);
  window.addEventListener("diary-refresh", onRefresh);
  window.addEventListener("nutriterm-refresh", onRefresh);
  window.addEventListener("nutriterm-unanswered", onRefresh);
  window.addEventListener("keydown", shortcut);
  window.addEventListener("blur", clear);
  window.addEventListener("pointerdown", pressed);
  window.addEventListener("pointerup", released);
  window.addEventListener("pointercancel", released);
  window.addEventListener(paramsEvent, navigated);
  window.addEventListener("focus", followToday);
  document.addEventListener("visibilitychange", followToday);
  const timer = window.setInterval(followToday, 30000);
  window.addEventListener("click", allowDocumentLinks, true);
  window.addEventListener("auxclick", allowDocumentLinks, true);
  return () => {
    window.removeEventListener(routeEvent, onNavigate);
    window.removeEventListener("diary-refresh", onRefresh);
    window.removeEventListener("nutriterm-refresh", onRefresh);
    window.removeEventListener("nutriterm-unanswered", onRefresh);
    window.removeEventListener("keydown", shortcut);
    window.removeEventListener("blur", clear);
    window.removeEventListener("pointerdown", pressed);
    window.removeEventListener("pointerup", released);
    window.removeEventListener("pointercancel", released);
    window.removeEventListener(paramsEvent, navigated);
    window.removeEventListener("focus", followToday);
    document.removeEventListener("visibilitychange", followToday);
    window.clearInterval(timer);
    window.removeEventListener("click", allowDocumentLinks, true);
    window.removeEventListener("auxclick", allowDocumentLinks, true);
  };
}
