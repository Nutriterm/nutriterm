import { useMemo, useSyncExternalStore } from "react";
import type { CatalogFood } from "@/lib/catalog";
import type { DiaryEntry } from "@/lib/db/diary";
import type { DiaryDaySnapshot } from "@/lib/diary-summary";
import { macrosForEntry, sumMacros } from "@/lib/nutrients";
import { composeDay, moment, rawDay, readFoods, seenFood } from "./diary";

// Foods added, changed or deleted here show at once, before the diary has
// been read again. They go away if the save fails. The totals come from the
// same code as any other day's, given the same rows the diary will have.
type Edit = {
  change: (rows: DiaryEntry[], date: string) => DiaryEntry[];
  food?: CatalogFood;
  /** When it was saved. A day read after that has it already. */
  saved?: number;
};
let edits: Edit[] = [];
const watching = new Set<() => void>();
function show(next: Edit[]) {
  edits = next;
  for (const notify of watching) notify();
}
function subscribe(notify: () => void) {
  watching.add(notify);
  return () => { watching.delete(notify); };
}

type Reply = { ok?: boolean; error?: string; id?: string };
async function shown(edit: Edit, write: () => Promise<unknown>) {
  show([...edits.slice(-20), edit]);
  const reply = await write() as Reply;
  if (reply.error) show(edits.filter(other => other !== edit));
  else edit.saved = moment();
  return reply;
}

type Serving = { serving_qty: number; serving_unit: string | null; gram_weight: number };

export async function addFood(entry: Serving & { date: string; meal: string; food_id: number }, write: () => Promise<unknown>) {
  const row: DiaryEntry = { ...entry, id: "new-" + moment(), food_remote_id: null, sort_order: 0 };
  const edit: Edit = {
    food: seenFood(entry.food_id),
    change: (rows, date) => edit.food && date === entry.date && !rows.some(other => other.id === row.id) ? [...rows, row] : rows,
  };
  // A food repeated from the menu may not have been on screen yet.
  if (!edit.food) void readFoods([entry.food_id]).then(([food]) => {
    edit.food = food;
    if (edits.includes(edit)) show([...edits]);
  }, () => {});
  const reply = await shown(edit, write);
  if (reply.id) {
    // Its buttons work from here on, without waiting for the day.
    row.id = reply.id;
    show([...edits]);
  }
  return reply;
}

export function changeFood({ id, serving_qty, serving_unit, gram_weight }: Serving & { id: string }, write: () => Promise<unknown>) {
  const serving = { serving_qty, serving_unit, gram_weight };
  return shown({
    change: rows => rows.some(row => row.id === id) ? rows.map(row => row.id === id ? { ...row, ...serving } : row) : rows,
  }, write);
}

export function deleteFood(id: string, write: () => Promise<unknown>) {
  return shown({ change: rows => rows.some(row => row.id === id) ? rows.filter(row => row.id !== id) : rows }, write);
}

/** Only shown once saved, as the editor it is moved from goes with its row. */
export async function moveFood(id: string, meal: string, edit: Partial<Serving>, write: () => Promise<unknown>) {
  const reply = await write() as Reply;
  if (!reply.error) show([...edits.slice(-20), {
    saved: moment(),
    change(rows) {
      const row = rows.find(row => row.id === id);
      if (!row) return rows;
      const { serving_qty, serving_unit, gram_weight } = { ...row, ...edit };
      return [...rows.filter(other => other !== row), { ...row, meal, serving_qty, serving_unit, gram_weight }];
    },
  }]);
  return reply;
}

/** The day as it will read once the saves in progress are done. */
export function usePendingFoods(day: DiaryDaySnapshot) {
  const list = useSyncExternalStore(subscribe, () => edits);
  return useMemo(() => {
    const raw = rawDay(day);
    if (!raw) return day;
    let rows = raw.tables.diary_entries;
    let { catalog } = raw;
    for (const edit of list) {
      if (edit.saved !== undefined && edit.saved < day.read!) continue;
      rows = edit.change(rows, day.date);
      if (edit.food) catalog = { ...catalog, [edit.food.id]: edit.food };
    }
    if (rows === raw.tables.diary_entries) return day;
    const { protein, carbs, fat } = sumMacros(rows.flatMap(row => {
      const food = catalog[row.food_id!];
      return food ? [macrosForEntry(food, row.gram_weight)] : [];
    }));
    return { ...composeDay(day.date, {
      ...raw, catalog, tables: { ...raw.tables, diary_entries: rows },
      // The same thermic effect of food as nutrition.rs.
      tefKcal: raw.tables.user_profiles[0]?.tef_enabled ? protein * 4 * 0.25 + carbs * 4 * 0.08 + fat * 9 * 0.02 : 0,
    }).day, read: day.read };
  }, [day, list]);
}
