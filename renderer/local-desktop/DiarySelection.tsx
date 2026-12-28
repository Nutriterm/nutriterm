import { useEffect, useRef, useState, type MouseEvent } from "react";
import { errorMessage } from "@/app/app/diary/action-result";
import type { DiaryInteractionProps } from "@/app/app/diary/DiaryView";
import { RowSelection, type RowKey } from "@/app/app/diary/RowSelection";
import { shiftIsoDate } from "@/lib/iso-date";
import { changeRows, contents, rowOrder, selectedRows, setClipboard, useClipboard, type Clipboard } from "./clipboard";
import { local } from "./diary";
import { useRouter } from "./router";
import styles from "./DiarySelection.module.css";

const rowOf = (node: EventTarget | null) => node instanceof Element
  ? node.closest<HTMLElement>("[data-diary-row]")?.dataset.diaryRow as RowKey | undefined
  : undefined;
const field = "input, textarea, select, [contenteditable], [role=slider]";
const modal = 'dialog[open], [role="dialog"], [role="menu"], [data-diary-calendar]';
const empty = new Set<RowKey>();

export function DiarySelection(props: DiaryInteractionProps) {
  // Selections describe visible rows. Only the clipboard can cross a date
  // or revision boundary. Do not remount the diary's editors on refresh.
  const { snapshot, onDateChange, changingDay, children } = props;
  const { date, revision } = snapshot;
  const [selection, setSelection] = useState<{ revision?: string; rows: Set<RowKey>; anchor?: RowKey }>();
  const active = !!selection && selection.revision === revision && !changingDay;
  const picked = active ? selection.rows : empty;
  const clip = useClipboard();
  const [destination, setDestination] = useState({ date, meal: "" });
  const slot = destination.date === date && snapshot.allMeals.includes(destination.meal) ? destination.meal : "";
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const container = useRef<HTMLDivElement>(null);
  const lastRow = useRef<{ date: string; revision?: string; meal: string } | null>(null);
  function rememberRow(target: Element) {
    const meal = target.closest("section[data-meal]")?.getAttribute("aria-label");
    if (meal) lastRow.current = { date, revision, meal };
  }
  function loggingMeal() {
    const row = lastRow.current;
    if (row && row.date === date && row.revision === revision && snapshot.allMeals.includes(row.meal)) {
      return row.meal;
    }
    // Entry ids are allocated when logged, independent of meal display order.
    let latest = 0;
    let meal: string | undefined;
    for (const group of snapshot.meals) {
      for (const entry of group.entries) {
        if (Number(entry.id) > latest) {
          latest = Number(entry.id);
          meal = group.meal;
        }
      }
    }
    return meal;
  }
  const router = useRouter();
  const locked = busy || changingDay;
  const hasFoods = !!clip?.entries.length;
  const same = clip?.source.date === date;
  const blocked = same && clip?.cut && (!slot || clip.activities.length > 0);

  function clear() {
    setSelection(undefined);
    setClipboard(null);
    setError("");
    setDestination({ date, meal: "" });
  }
  function mark(key: RowKey, extend: boolean, from?: RowKey) {
    const anchor = extend ? selection?.anchor ?? from : undefined;
    setError("");
    setClipboard(null);
    setSelection({ revision, rows: changeRows(snapshot, picked, key, anchor), anchor: anchor ?? key });
  }
  function click(e: MouseEvent) {
    if (locked || !(e.target instanceof Element) || !e.currentTarget.contains(e.target) ||
        e.target.closest(field + ", [role=dialog]") || document.querySelector(modal)) return;
    rememberRow(e.target);
    // A click on the card, name or food row chooses the destination.
    // Explicit actions (add, delete, time, quantity) stay usable.
    if (hasFoods && !e.ctrlKey && !e.metaKey && !e.shiftKey) {
      const card = e.target.closest<HTMLElement>("section[data-meal]");
      const button = e.target.closest("button");
      if (!card || (button && !button.matches("[data-choose-meal], [data-entry], [aria-roledescription=sortable]"))) return;
      e.preventDefault();
      e.stopPropagation();
      const row = e.target.closest<HTMLElement>("[data-diary-row]") ?? card.querySelector<HTMLElement>("[data-diary-row]");
      row?.focus({ preventScroll: true });
      choose(card);
      return;
    }
    const key = rowOf(e.target);
    if (!key || !(active || e.ctrlKey || e.metaKey || e.shiftKey)) return;
    e.preventDefault();
    e.stopPropagation();
    mark(key, e.shiftKey);
  }
  function choose(card: Element) {
    const meal = card.getAttribute("aria-label");
    if (!meal || !snapshot.allMeals.includes(meal)) return;
    setError("");
    setDestination({ date, meal });
  }
  function marked(key: RowKey) {
    if (picked.has(key)) return true;
    if (key.startsWith("meal:") && snapshot.meals.find(m => m.meal === key.slice(5))
      ?.entries.some(e => picked.has(`entry:${e.id}`))) return "mixed" as const;
    return false;
  }
  async function paste(data: Clipboard, target: string) {
    if (locked) return;
    setBusy(true);
    setError("");
    try {
      await local("transferApply", { ...data, to: date, slot: target || null });
      clear();
      // A copy across days may be pasted again. Moving or writing to the
      // original day invalidates the clipboard revision.
      if (!data.cut && data.source.date !== date) setClipboard(data);
      router.refresh();
    } catch (err) {
      setError(errorMessage(err));
    } finally { setBusy(false); }
  }
  function collect(action: "copy" | "cut" | "duplicate", focused?: RowKey) {
    if (!revision || locked) return;
    const rows = picked.size ? picked : focused && changeRows(snapshot, empty, focused);
    if (!rows?.size) return;
    const data = { ...selectedRows(rows), source: { date, revision }, cut: action === "cut" };
    if (action === "duplicate") return void paste(data, "");
    clear();
    setClipboard(data);
  }
  useEffect(() => {
    function keydown(event: KeyboardEvent) {
      if (locked || event.altKey || event.defaultPrevented || event.isComposing ||
          document.querySelector(modal + ', [aria-grabbed="true"], [aria-pressed="true"][aria-roledescription="sortable"]') ||
          (event.target instanceof Element && event.target.closest(field) &&
           !(event.target.matches("[data-paste-select]") && (event.ctrlKey || event.metaKey) &&
             event.key.toLowerCase() === "v"))) return;
      const row = rowOf(event.target);
      const key = event.key.toLowerCase();
      const command = event.ctrlKey || event.metaKey;
      if (command) {
        if (event.shiftKey || event.repeat || !window.getSelection()?.isCollapsed) return;
        if (key === "a" && (active || row)) {
          setSelection({ revision, rows: new Set(rowOrder(snapshot)) });
          setClipboard(null);
        } else if (key === "v" && clip) {
          if (!blocked) void paste(clip, slot);
        } else if ((row || picked.size) && ["c", "x", "d"].includes(key)) {
          collect(key === "c" ? "copy" : key === "x" ? "cut" : "duplicate", row);
        } else return;
        event.preventDefault();
        return;
      }
      if (key === "escape" && (clip || active || error)) {
        event.preventDefault();
        clear();
        return;
      }
      if (!row && !active && !clip && event.target !== document.body) return;
      if ((key === "arrowleft" || key === "arrowright") && !event.shiftKey && !active) {
        event.preventDefault();
        onDateChange(shiftIsoDate(date, key === "arrowleft" ? -1 : 1));
        setDestination({ date, meal: "" });
        return;
      }
      if (key === " " && row && event.target instanceof HTMLElement && event.target.dataset.diaryRow) {
        event.preventDefault();
        mark(row, event.shiftKey);
        return;
      }
      if (key !== "arrowdown" && key !== "arrowup") return;
      const items = Array.from(container.current?.querySelectorAll<HTMLElement>("[data-diary-row]:not([inert], [hidden] *)") ?? []);
      const index = items.findIndex(el => el.dataset.diaryRow === row);
      const step = key === "arrowup" ? -1 : 1;
      const next = items[index === -1 ? (step === 1 ? 0 : items.length - 1) : index + step];
      if (!next) return;
      const id = rowOf(next)!;
      event.preventDefault();
      if (event.shiftKey) mark(id, true, row);
      next.focus({ preventScroll: true });
      next.scrollIntoView({ block: "nearest" });
    }
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  });
  const visible = active || !!clip || !!error;
  return <RowSelection.Provider value={{ active, marked, loggingMeal, pasteInto: hasFoods ? slot : undefined, toggle: () => {
    clear();
    if (!active) setSelection({ revision, rows: empty });
  } }}>
    <div ref={container} className={styles.day} data-selecting={active} onClickCapture={click}
      onFocusCapture={e => {
        if (locked || !e.currentTarget.contains(e.target) ||
            !e.target.matches("[data-diary-row], [data-choose-meal], [data-entry]")) return;
        rememberRow(e.target);
        if (!hasFoods) return;
        const card = e.target.closest("section[data-meal]");
        if (card) choose(card);
      }}>
      {children}
    </div>
    {visible && !changingDay && <div className={styles.dock} role="group" aria-label="Diary selection">
      {error && <p role="alert">{error}</p>}
      {active && <>
        <span role="status">{contents(selectedRows(picked)) || "Select rows"}</span>
        <button type="button" onClick={() => setSelection({ revision, rows: new Set(rowOrder(snapshot)) })}>All</button>
        <button type="button" disabled={!picked.size || busy} onClick={() => collect("cut")}>Cut</button>
        <button type="button" disabled={!picked.size || busy} onClick={() => collect("duplicate")}>Duplicate</button>
        <button type="button" className={styles.primary} disabled={!picked.size || busy}
          onClick={() => collect("copy")}>Copy</button>
      </>}
      {clip && <>
        <span role="status">{clip.cut ? "Cut" : "Copied"} · {contents(clip)} · {clip.source.date}</span>
        {hasFoods && <select data-paste-select="" aria-label="Paste into" value={slot} disabled={busy}
          onChange={e => setDestination({ date, meal: e.target.value })}>
          <option value="">Keep meal names</option>
          {snapshot.allMeals.map(meal => <option key={meal} value={meal}>{meal}</option>)}
        </select>}
        <button type="button" className={styles.primary} disabled={busy || blocked}
          onClick={() => void paste(clip, slot)}>Paste</button>
        {blocked && <small>{clip.activities.length ? "Choose another day" : "Choose another meal or day"}</small>}
        {slot && clip.meals.length > 0 && <small>Keep meal headings and times in place</small>}
      </>}
      <button type="button" disabled={busy} aria-label="Clear diary selection" title="Clear (Esc)" onClick={clear}>✕</button>
    </div>}
  </RowSelection.Provider>;
}
