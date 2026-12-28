import type { CatalogFood } from "@/lib/catalog";
import type {
  ActivityEntry, DiaryEntry, LatestWeight, LatestBodyFat, LatestSleep,
  UserProfile, NutrientTarget,
} from "@/lib/db/diary";
import { composeDiaryDay } from "@/lib/diary-summary";
import { localIsoDate, shiftIsoDate } from "@/lib/iso-date";
import { inTurn, unanswered, writing } from "@/lib/unsaved";
import { HISTORY_DAYS, type TrendDay } from "@/lib/trends/history";
import { profileProps } from "@/app/app/profile/profile-props";

type Day = {
  references?: Record<string, { rda: number | null; ul: number | null }>;
  tefKcal?: number;
  revision: string;
  settings: Record<string, string>;
  catalog: Record<string, CatalogFood>;
  tables: {
    activity_entries: ActivityEntry[];
    diary_entries: DiaryEntry[];
    daily_meals: { meal_name: string; meal_time: string | null; revision: string }[];
    daily_notes: { note: string }[];
    weight_log: LatestWeight[];
    body_fat_log: LatestBodyFat[];
    sleep_log: LatestSleep[];
    water_log: { amount_ml: number }[];
    user_profiles: UserProfile[];
    nutrient_targets: NutrientTarget[];
  };
};

type Call = { method: string; args: unknown[]; request_id?: string; signal?: AbortSignal };

declare global {
  interface Window {
    nutritermLocked?: boolean;
    __TAURI__?: {
      core: { invoke: <T>(command: string, request: Call | { pending: boolean }) => Promise<T> };
    };
  }
}

// Everything that changes the diary, except what the Sync & backups panel
// runs. `kitchenAuto` is left out: nobody asked for it, so nothing waits for it.
const WRITES = new Set([
  "addDiaryEntry", "addQuickCalories", "createCustomFood", "updateDiaryEntryServing", "deleteDiaryEntry",
  "moveDiaryEntry", "reorderMealEntries", "addDailyMeal", "renameDailyMeal", "deleteDailyMeal",
  "reorderDailyMeals", "setDailyMealTime", "copyPreviousDay", "clonePreviousDay", "copyDayToToday",
  "cloneDayToToday", "clearDay", "addWater", "addActivity", "addActivityFromCatalog", "updateActivity",
  "deleteActivity", "logWeight", "deleteWeight", "logBodyFat", "deleteBodyFat", "logSleep", "deleteSleep",
  "saveNote", "updateNutrientTarget", "resetAllNutrientTargets", "updateProfile", "setSetting", "kitchenSave",
  "kitchenRetire", "kitchenTemplate", "kitchenDelete", "kitchenDefault", "kitchenApply", "transferApply",
  "transferUndo", "transferRedo",
]);
// What a save changes, for those that never need another one first. When the
// page goes away they only wait for a save of the same part.
const PART: Record<string, string | undefined> = {
  saveNote: "note", logWeight: "weight", deleteWeight: "weight", logBodyFat: "fat", deleteBodyFat: "fat",
  logSleep: "sleep", deleteSleep: "sleep", addWater: "water", addActivity: "activity",
  addDailyMeal: "meals", renameDailyMeal: "meals", setDailyMealTime: "meals", updateProfile: "profile",
  updateNutrientTarget: "targets", resetAllNutrientTargets: "targets", setSetting: "settings",
};
type Write = { part?: string; pour: boolean; done: Promise<unknown> };
const waiting = new Set<Write>();
const all = (writes: Write[]) => Promise.all(writes.map(write => write.done));

// Diary operations share one bridge across desktop and web. Changes go one
// at a time in the order they were made, so an older one can't land last.
export async function local<T>(method: string, ...args: unknown[]): Promise<T> {
  const bridge = window.__TAURI__?.core;
  if (!bridge) throw Error("Open Nutriterm from the desktop app to access your local diary.");
  const write = WRITES.has(method);
  const call = { method, args: args.map(arg => arg instanceof FormData ? Object.fromEntries(arg) : arg) };
  const send = () => window.nutritermWeb && !/^(assistant|barcode|checkUpdates|installUpdate)/.test(method)
    ? askHost<T>(call, write) : bridge.invoke<T>("local", call);
  if (!write) return send();
  const part = PART[method];
  // Water adds up in any order.
  const pour = method === "addWater" && Number(args[1]) > 0;
  const before = [...waiting];
  const must = before.filter(write => !part || !write.part || (part === write.part && !(pour && write.pour)));
  const saved = inTurn(all(before), all(must)).then(send).then(reply => {
    // Another program changed what this would replace. Nothing was saved.
    const refused = reply as { changed?: boolean; error: string } | null;
    if (refused?.changed) throw Object.assign(Error(refused.error), { changed: true });
    return reply;
  });
  const mine: Write = { part, pour, done: saved.catch(() => {}).then(() => waiting.delete(mine)) };
  waiting.add(mine);
  return writing(saved);
}

const HOST_WAIT_S = 25;
function uuid() {
  // Plain http on a home network has no randomUUID.
  if (crypto.randomUUID) return crypto.randomUUID();
  const hex = Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte, i) =>
    (i === 6 ? byte & 15 | 64 : i === 8 ? byte & 63 | 128 : byte).toString(16).padStart(2, "0")).join("");
  return hex.replace(/^(.{8})(.{4})(.{4})(.{4})/, "$1-$2-$3-$4-");
}

/** Ask the browser host, for as long as someone would wait. */
async function askHost<T>(call: Call, write: boolean) {
  const same = JSON.stringify([call.method, call.args]);
  const request_id = write ? unanswered.get(same) ?? uuid() : undefined;
  const giveUp = new AbortController();
  let timer: number | undefined;
  const late = new Promise<never>((_, reject) => {
    let left = HOST_WAIT_S;
    timer = window.setInterval(() => {
      // Behind the key prompt the request itself waits, and then starts over.
      if (window.nutritermLocked) left = HOST_WAIT_S;
      else if (--left <= 0) {
        reject(Object.assign(Error("Couldn’t reach this diary. Check the web host."), { unanswered: true }));
        giveUp.abort();
      }
    }, 1000);
  });
  try {
    const reply = window.__TAURI__!.core.invoke<T>("local", { ...call, request_id, signal: giveUp.signal });
    const value = await Promise.race([reply, late]);
    unanswered.delete(same);
    return value;
  } catch (error) {
    if (request_id && (error as { unanswered?: boolean }).unanswered) {
      unanswered.set(same, request_id);
      // It may have been saved all the same. Show what the diary has now.
      window.dispatchEvent(new Event("nutriterm-unanswered"));
    } else unanswered.delete(same);
    throw error;
  } finally {
    clearInterval(timer);
  }
}

let filled = "";
/** A new default template fills a blank today at once, not the next time it opens. */
export function setDefaultTemplate(id: number | null) {
  filled = "";
  return local("kitchenDefault", { id });
}
/** Fill a blank today from the default template when it opens. */
export async function fillToday(date: string, opening = false) {
  if (!opening && filled === date) return;
  // False while another program is saving. The next read tries again.
  if (await local("kitchenAuto", date) !== false) filled = date;
}

// What the days on screen were made from, and the foods seen so far, so an
// edit can be shown before its day has been read again.
let moments = 0;
export const moment = () => ++moments;
const raw = new Map<number, Day>();
export const rawDay = ({ read }: { read?: number }) => raw.get(read ?? 0);
const foods = new Map<number, CatalogFood>();
export const seenFood = (id: number) => foods.get(id);
export async function readFoods(ids: number[]) {
  const found = await local<CatalogFood[]>("foods", ids);
  for (const food of found) foods.set(food.id, food);
  return found;
}

export async function readDay(date: string) {
  const read = moment();
  const data = await local<Day>("day", date, localIsoDate(new Date()));
  raw.set(read, data);
  if (raw.size > 40) raw.delete(raw.keys().next().value!);
  for (const food of Object.values(data.catalog)) foods.set(food.id, food);
  const { day, ...rest } = composeDay(date, data);
  return { ...rest, day: { ...day, read } };
}

export function composeDay(date: string, { tables, settings, catalog, revision, tefKcal, references }: Day) {
  const entries = tables.diary_entries;
  const day = composeDiaryDay(date, {
    references,
    entries,
    tefKcal,
    foods: new Map(Object.entries(catalog).map(([id, food]) => [Number(id), food])),
    keyOf: entry => entry.food_id,
    keyed: entries.map(entry => ({ ...entry, food_id: entry.food_id ?? 0 })),
    activities: tables.activity_entries,
    dailyMeals: tables.daily_meals.map(row => row.meal_name),
    note: tables.daily_notes[0]?.note ?? null,
    weightOnDate: tables.weight_log[0]?.weight ?? null,
    bodyFatOnDate: tables.body_fat_log[0]?.body_fat_pct ?? null,
    sleepHours: tables.sleep_log[0]?.hours ?? null,
    waterMl: tables.water_log[0]?.amount_ml ?? 0,
    waterTargetRaw: settings.water_target_ml ?? null,
    profile: tables.user_profiles[0] ?? null,
    customTargets: tables.nutrient_targets,
  });
  const meals = new Map(tables.daily_meals.map(row => [row.meal_name, row]));
  day.meals = day.meals.map(group => {
    const row = meals.get(group.meal);
    return { ...group, time: row?.meal_time ?? null, revision: row?.revision };
  });
  return { day: {
    ...day, revision, weightDate: tables.weight_log[0]?.date,
    bodyFatDate: tables.body_fat_log[0]?.date,
  }, settings, tables, references };
}

export function historyRows(end: string, count: number, nutrients?: string[]) {
  return local<TrendDay[]>("history", shiftIsoDate(end, 1 - count), end, nutrients);
}

export async function readProfile(date: string, tables: Day["tables"], references: Day["references"]) {
  const rows = await local<TrendDay[]>("measurements", shiftIsoDate(date, 1 - HISTORY_DAYS), date);
  return profileProps({
    profile: tables.user_profiles[0] ?? null,
    latestWeight: tables.weight_log[0] ?? null,
    latestBodyFat: tables.body_fat_log[0] ?? null,
    customTargets: tables.nutrient_targets,
    weightEntries: rows.flatMap(({ date, values }) =>
      values.weight == null ? [] : [{ date, weight: values.weight, note: null }]),
    bodyFatEntries: rows.flatMap(({ date, values }) =>
      values.body_fat == null ? [] : [{ date, body_fat_pct: values.body_fat }]),
    sleepEntries: rows.flatMap(({ date, values }) =>
      values.sleep == null ? [] : [{ date, hours: values.sleep }]),
  }, references);
}
