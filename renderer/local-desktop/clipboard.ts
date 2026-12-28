import { useSyncExternalStore } from "react";
import type { DiaryDaySnapshot } from "@/lib/db/diary-day-snapshot";
import type { RowKey } from "@/app/app/diary/RowSelection";

export type Selection = { meals: string[]; entries: string[]; activities: string[] };
export type Clipboard = Selection & { source: { date: string; revision: string }; cut: boolean };

// Both desktop workflows use the same session-local clipboard. No diary
// data goes to the system clipboard or to browser storage.
let value: Clipboard | null = null;
const listeners = new Set<() => void>();
const subscribe = (fn: () => void) => { listeners.add(fn); return () => { listeners.delete(fn); }; };
export function useClipboard() { return useSyncExternalStore(subscribe, () => value); }
export function setClipboard(next: Clipboard | null) {
  value = next;
  listeners.forEach(fn => fn());
}

export function contents(s: Selection) {
  return ([
    [s.meals.length, "meal"], [s.entries.length, "food"], [s.activities.length, "activity"],
  ] as const).filter(([n]) => n > 0).map(([n, kind]) =>
    n + " " + (n === 1 ? kind : kind === "activity" ? "activities" : kind + "s")
  ).join(" · ");
}

type Snapshot = Pick<DiaryDaySnapshot, "meals" | "activities">;
export function rowOrder({ meals, activities }: Snapshot): RowKey[] {
  const rows: RowKey[] = [];
  for (const { meal, entries } of meals) {
    rows.push(`meal:${meal}`);
    for (const e of entries) rows.push(`entry:${e.id}`);
  }
  for (const a of activities) rows.push(`activity:${a.id}`);
  return rows;
}

// A meal includes its time and children. A subset of foods never carries
// the heading, even if all its foods were individually checked.
export function changeRows(snapshot: Snapshot, picked: Set<RowKey>, key: RowKey, anchor?: RowKey) {
  const rows = rowOrder(snapshot);
  const start = anchor === undefined ? -1 : rows.indexOf(anchor);
  const end = rows.indexOf(key);
  if (end < 0) return picked;
  const next = start < 0 ? new Set(picked) : new Set<RowKey>();
  const mark = start >= 0 || !picked.has(key);
  const toggle = (k: RowKey) => mark ? next.add(k) : next.delete(k);
  for (const row of start < 0 ? [key] : rows.slice(Math.min(start, end), Math.max(start, end) + 1)) {
    // Crossing a meal boundary with Shift must not select unvisited foods.
    if (row.startsWith("meal:") && start >= 0 && row !== anchor && row !== key) continue;
    toggle(row);
    for (const { meal, entries } of snapshot.meals) {
      if (row === "meal:" + meal) {
        for (const e of entries) toggle(`entry:${e.id}`);
      } else if (!mark && entries.some(e => row === "entry:" + e.id)) {
        next.delete(`meal:${meal}`);
      }
    }
  }
  return next;
}

export function selectedRows(rows: Set<RowKey>): Selection {
  const selected: Selection = { meals: [], entries: [], activities: [] };
  for (const row of rows) {
    if (row.startsWith("meal:")) selected.meals.push(row.slice(5));
    if (row.startsWith("entry:")) selected.entries.push(row.slice(6));
    if (row.startsWith("activity:")) selected.activities.push(row.slice(9));
  }
  return selected;
}
