import { errorMessage } from "@/app/app/diary/action-result";
import type { Services } from "@/app/app/installed/DesktopSurface";
import { local } from "./diary";
import { addFood, changeFood, deleteFood, moveFood } from "./edits";
import { localIsoDate } from "@/lib/iso-date";

type Action = keyof Services["actions"] | "addQuickCalories" | "addWater";

// Shared forms use a discriminated result for validation and save failures.
// Reads and preferences have their own try/catch UI and must reject instead.
function mutation(name: Action) {
  return async (...args: unknown[]) => {
    try {
      return await local(name, ...args);
    } catch (error) {
      const { changed } = Object(error) as { changed?: boolean };
      return { ok: false, error: errorMessage(error), changed };
    }
  };
}

const add = mutation("addDiaryEntry");
const change = mutation("updateDiaryEntryServing");
const remove = mutation("deleteDiaryEntry");
const move = mutation("moveDiaryEntry");
export const addDiaryEntry = (entry: Parameters<typeof addFood>[0]) => addFood(entry, () => add(entry));
export const updateDiaryEntryServing = (entry: Parameters<typeof changeFood>[0]) => changeFood(entry, () => change(entry));
export const deleteDiaryEntry = (id: string) => deleteFood(id, () => remove(id));
export const moveDiaryEntry = (id: string, meal: string, edit: Parameters<typeof moveFood>[2]) =>
  moveFood(id, meal, edit, () => move(id, meal, edit));
export const addQuickCalories = mutation("addQuickCalories");
export const createCustomFood = mutation("createCustomFood");
export const addDailyMeal = mutation("addDailyMeal");
export const renameDailyMeal = mutation("renameDailyMeal");
export const deleteDailyMeal = mutation("deleteDailyMeal");
export const reorderDailyMeals = mutation("reorderDailyMeals");
// The difference, so water added elsewhere in the meantime stays.
const pour = mutation("addWater");
export const setWaterTotal = (date: string, _total: number, change: number) => pour(date, change);
export const addActivity = mutation("addActivity");
export const deleteActivity = mutation("deleteActivity");
export const logWeight = mutation("logWeight");
export const deleteWeight = mutation("deleteWeight");
export const logBodyFat = mutation("logBodyFat");
export const deleteBodyFat = mutation("deleteBodyFat");
export const logSleep = mutation("logSleep");
export const deleteSleep = mutation("deleteSleep");
export const reorderMealEntries = mutation("reorderMealEntries");
export const copyPreviousDay = mutation("copyPreviousDay");
export const clonePreviousDay = mutation("clonePreviousDay");
export const copyDayToToday = mutation("copyDayToToday");
export const cloneDayToToday = mutation("cloneDayToToday");
export const clearDay = mutation("clearDay");
export const saveNote = mutation("saveNote");
export const addActivityFromCatalog = mutation("addActivityFromCatalog");
export const updateNutrientTarget = mutation("updateNutrientTarget");
export const resetAllNutrientTargets = mutation("resetAllNutrientTargets");
export const updateProfile = mutation("updateProfile");

export const getRecentCatalogActivities = (...args: unknown[]) => local("getRecentCatalogActivities", ...args);
export const searchActivityCatalog = (...args: unknown[]) => local("searchActivityCatalog", ...args);
export const getFrequentFoodIds = (days = 30, limit = 15) =>
  local("getFrequentFoodIds", days, limit, localIsoDate(new Date()));
export const getFrequentServings = <T>() =>
  local<T[]>("getFrequentFoodIds", 30, 15, localIsoDate(new Date()), "portions");
export const setSetting = (...args: unknown[]) => local("setSetting", ...args);

// Excluded from the local UI. Never forward reports or analytics off device.
export async function reportFood() { throw Error("Food reports are unavailable offline."); }
export function captureEvent() {}
