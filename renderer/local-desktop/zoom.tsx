import { useEffect, useState, useSyncExternalStore } from "react";
import { local } from "./diary";

const min = 50;
const max = 200;
const step = 5;
const key = "nutriterm.window-zoom";
type Direction = -1 | 0 | 1;
type Keys = Pick<KeyboardEvent, "ctrlKey" | "metaKey" | "altKey" | "key" | "code">;

export function zoomKey(e: Keys): Direction | null {
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return null;
  if (e.key === "+" || e.key === "=" || e.code === "NumpadAdd") return 1;
  if (e.key === "-" || e.key === "_" || e.code === "NumpadSubtract") return -1;
  if (e.key === "0" || e.code === "Numpad0") return 0;
  return null;
}

export function nextZoom(level: number, direction: Direction) {
  return direction === 0 ? 100 : Math.max(min, Math.min(max, level + direction * step));
}

export function wheelSteps() {
  let travel = 0;
  let last = -Infinity;
  let stepped = -Infinity;
  return (delta: number, mode: number, now: number): Direction => {
    if (now - last > 300 || travel * delta < 0) travel = 0;
    last = now;
    travel += delta * (mode === 1 ? 40 : mode === 2 ? 400 : 1);
    if (Math.abs(travel) < 25 || now - stepped < 150) return 0;
    travel = 0;
    stepped = now;
    return delta < 0 ? 1 : -1;
  };
}

function read(name: string) {
  try {
    const n = Number(localStorage.getItem(name));
    if (n >= min && n <= max && n % step === 0) return n;
  } catch { /* Storage may be disabled. */ }
  return null;
}

let level = 100;
let layout = "";
const listeners = new Set<() => void>();
function subscribe(callback: () => void) {
  listeners.add(callback);
  return () => { listeners.delete(callback); };
}

// Serialize native calls so quick wheel and keyboard input cannot restore
// an older level over a newer one. Zoom belongs to the device, not the diary.
let queue = Promise.resolve();
function schedule(direction?: Direction) {
  queue = queue.then(async () => {
    let next: number;
    if (direction === undefined) {
      const screens = await local<string | null>("displayLayout").catch(() => null);
      const name = screens ? key + "." + screens : key;
      if (layout === name || (!screens && layout)) return;
      layout = name;
      next = read(layout) ?? read(key) ?? level;
    } else {
      next = nextZoom(level, direction);
    }
    if (next !== level) await local("windowZoom", next);
    level = next;
    try {
      localStorage.setItem(key, String(next));
      if (layout !== key) localStorage.setItem(layout, String(next));
    } catch { /* Keep the change for the current window. */ }
    listeners.forEach(listener => listener());
    if (direction !== undefined) announce("Zoom " + next + "%");
  }).catch(() => announce("Couldn’t change zoom"));
}

function announce(message: string) {
  window.dispatchEvent(new CustomEvent("nutriterm-zoom", { detail: message }));
}

export function WindowZoom() {
  const percent = useSyncExternalStore(subscribe, () => level);
  return <div className="local-zoom" role="group" aria-label="Window zoom">
    <span>Window zoom</span>
    <button type="button" disabled={percent <= min} aria-label="Zoom out" onClick={() => schedule(-1)}>−</button>
    <button type="button" title="Reset zoom to 100%" aria-label="Reset zoom" onClick={() => schedule(0)}>{percent}%</button>
    <button type="button" disabled={percent >= max} aria-label="Zoom in" onClick={() => schedule(1)}>+</button>
  </div>;
}

export function ZoomFeedback() {
  const [message, setMessage] = useState("");
  useEffect(() => {
    let hide: number;
    let refresh: number;
    const wheel = wheelSteps();
    const show = (e: Event) => {
      clearTimeout(hide);
      setMessage((e as CustomEvent<string>).detail);
      hide = window.setTimeout(() => setMessage(""), 1200);
    };
    const onKey = (e: KeyboardEvent) => {
      const direction = zoomKey(e);
      if (direction === null || e.defaultPrevented || e.isComposing) return;
      e.preventDefault();
      schedule(direction);
    };
    const onWheel = (e: WheelEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.defaultPrevented || !e.deltaY) return;
      e.preventDefault();
      const change = wheel(e.deltaY, e.deltaMode, performance.now());
      if (change) schedule(change);
    };
    const checkLayout = () => {
      clearTimeout(refresh);
      refresh = window.setTimeout(() => schedule(), 250);
    };
    window.addEventListener("nutriterm-zoom", show);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("wheel", onWheel, { passive: false });
    window.addEventListener("resize", checkLayout);
    window.addEventListener("focus", checkLayout);
    schedule();
    return () => {
      clearTimeout(hide);
      clearTimeout(refresh);
      window.removeEventListener("nutriterm-zoom", show);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("wheel", onWheel);
      window.removeEventListener("resize", checkLayout);
      window.removeEventListener("focus", checkLayout);
    };
  }, []);
  return <div aria-live="polite" className="local-zoom-feedback">{message}</div>;
}
