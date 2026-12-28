import type { ActivityEntry, DiaryEntry, NutrientTarget, UserProfile } from "@/lib/db/diary";
import type { resolveEntryFoods } from "@/lib/db/entry-foods";
import { DEFAULT_MEALS } from "@/lib/db/default-meals";
import {
  macrosForEntry,
  sumMacros,
  dailyNutrientSummary,
  targetForDay,
  upperLimitForDay,
  NID,
  NUTRIENTS,
  type Macros,
  type NutrientRow,
} from "@/lib/nutrients";
import {
  activityLabel,
  activityMultiplier,
  dailyCalorieEstimate,
  macroGramsForBudget,
} from "@/lib/nutrition";

// Per-entry shape DiaryMealsBoard expects (mirrors EntryItem in
// DragDrop.tsx; declared here so the snapshot type is self-contained
// and the API route handler can serialize it without importing client
// component types).
export type DiaryViewEntry = {
  id: string;
  foodId: number | null;
  foodDescription: string | null;
  foodBrand: string | null;
  servingQty: number;
  servingUnit: string | null;
  gramWeight: number;
  perServing?: boolean;
  macros: Macros | null;
};

export type DiaryViewMeal = {
  meal: string;
  mealMacros: Macros;
  entries: DiaryViewEntry[];
};

export type DiaryTargetEditorRow = {
  inactiveMacro?: boolean;
  id: string;
  name: string;
  unit: string;
  defaultRda: number | null;
  defaultUl: number | null;
  currentRda: number | null;
  currentUl: number | null;
  section: (typeof NUTRIENTS)[number]["section"];
};

// The complete payload the diary view needs for one date. All fields
// are JSON-serializable so this round-trips cleanly through the
// /api/diary/day route handler.
export type DiaryDaySnapshot = {
  date: string;
  revision?: string;
  /** Which of the page's own reads this came from. */
  read?: number;
  allMeals: string[];
  meals: DiaryViewMeal[];
  dayTotal: Macros;
  activityKcal: number;
  budget: number | null;
  remaining: number | null;
  energy?: {
    tefKcal?: number;
    bmr: number;
    base: number;
    extra: number;
    goal: number;
    level: string;
    macroTargets: ReturnType<typeof macroGramsForBudget>;
  } | null;
  waterMl: number;
  waterTargetMl: number;
  sleepHours: number | null;
  weightOnDate: number | null;
  bodyFatOnDate: number | null;
  weightDate?: string;
  bodyFatDate?: string;
  note: string | null;
  activities: ActivityEntry[];
  nutrientSummary: NutrientRow[];
  targetEditorRows: DiaryTargetEditorRow[];
};


/** Compute all totals from one consistent snapshot of the day. */
export function composeDiaryDay(date: string, {
  references,
  entries, foods, keyOf, keyed, activities, waterMl, sleepHours, note, profile,
  weightOnDate, bodyFatOnDate, dailyMeals, waterTargetRaw, customTargets, tefKcal = 0,
}: Awaited<ReturnType<typeof resolveEntryFoods<DiaryEntry>>> & {
  references?: Record<string, { rda: number | null; ul: number | null }>;
  entries: DiaryEntry[];
  tefKcal?: number;
  activities: ActivityEntry[];
  waterMl: number;
  sleepHours: number | null;
  note: string | null;
  profile: UserProfile | null;
  weightOnDate: number | null;
  bodyFatOnDate: number | null;
  dailyMeals: string[];
  waterTargetRaw: string | null;
  customTargets: NutrientTarget[];
}): DiaryDaySnapshot {
  const waterTargetMl = parseInt(waterTargetRaw ?? "2500", 10) || 2500;

  const entryMacros = new Map<string, Macros>();
  for (const e of keyed) {
    const food = foods.get(e.food_id);
    if (food) entryMacros.set(e.id, macrosForEntry(food, e.gram_weight));
  }
  const dayTotal = sumMacros(Array.from(entryMacros.values()));

  const rdaOverrides = new Map<string, number>();
  const ulOverrides = new Map<string, number>();
  for (const t of customTargets) {
    const id = String(t.nutrient_id);
    if (t.rda != null) rdaOverrides.set(id, t.rda);
    if (t.ul != null) ulOverrides.set(id, t.ul);
  }
  const activityKcal = activities.reduce(
    (s, a) => s + (a.included ? a.kcal : 0),
    0,
  );
  const estimate =
    profile
      ? dailyCalorieEstimate(profile, weightOnDate, activityKcal + tefKcal)
      : null;
  const budget = estimate?.budget ?? null;
  const mode = profile?.nutrition_mode;
  const usesMacros = mode === "macros" || mode === "custom";
  let energy: DiaryDaySnapshot["energy"] = null;
  if (profile && estimate) {
    // Send only the results, never the profile used to compute them.
    const { bmr, base, extra, goal } = estimate;
    const level = profile.activity_level;
    energy = {
      bmr, base, extra, goal,
      ...(tefKcal ? { tefKcal } : {}),
      level: level?.toLowerCase() === "custom"
        ? "custom"
        : `${activityLabel(level) ?? activityLabel("moderate")} × ${activityMultiplier(level) ?? activityMultiplier("moderate")}`,
      macroTargets: usesMacros
        ? macroGramsForBudget(budget, profile.protein_pct ?? 30, profile.carbs_pct ?? 40, profile.fat_pct ?? 30)
        : null,
    };
  }
  // Keep stored gram targets available to the editor. Only use them for
  // progress when that mode is active, even if no budget can be calculated.
  const defaults = NUTRIENTS.map(info => ({ ...info, ...references?.[info.id] }));
  const split = energy?.macroTargets;
  const macroGoals = new Map<string, number | null>([
    [NID.PROTEIN, split?.protein ?? null],
    [NID.CARBS, split?.carbs ?? null],
    [NID.FAT, split?.fat ?? null],
  ]);
  const fixed = (id: string) => (usesMacros || mode === "recommended") && macroGoals.has(id);
  const activeRda = new Map(rdaOverrides);
  const activeUl = new Map(ulOverrides);
  const active = defaults.map(info => {
    if (!fixed(info.id)) return info;
    activeRda.delete(info.id);
    activeUl.delete(info.id);
    return usesMacros ? { ...info, rda: macroGoals.get(info.id) ?? null, ul: null } : info;
  });
  const nutrientSummary = dailyNutrientSummary(keyed, foods, activeRda, activeUl, budget, active);

  const targetEditorRows: DiaryTargetEditorRow[] = defaults.map((info) => ({
    ...(fixed(info.id) && { inactiveMacro: true }),
    id: info.id,
    name: info.name,
    unit: info.unit,
    defaultRda: targetForDay(info, budget),
    defaultUl: upperLimitForDay(info, budget),
    currentRda: rdaOverrides.get(info.id) ?? targetForDay(info, budget),
    currentUl: ulOverrides.get(info.id) ?? upperLimitForDay(info, budget),
    section: info.section,
  }));
  const remaining = budget ? budget - dayTotal.kcal : null;

  const grouped = new Map<string, DiaryEntry[]>();
  for (const e of entries) {
    const list = grouped.get(e.meal) ?? [];
    list.push(e);
    grouped.set(e.meal, list);
  }

  const orderedMeals = dailyMeals.length > 0 ? dailyMeals : DEFAULT_MEALS;
  const allMeals = [
    ...orderedMeals,
    ...Array.from(grouped.keys()).filter((m) => !orderedMeals.includes(m)),
  ];

  const meals: DiaryViewMeal[] = allMeals.map((mealName) => {
    const list = grouped.get(mealName) ?? [];
    return {
      meal: mealName,
      mealMacros: sumMacros(
        list
          .map((e) => entryMacros.get(e.id))
          .filter((m): m is Macros => !!m),
      ),
      entries: list.map((e) => {
        const key = keyOf(e);
        const food = key == null ? undefined : foods.get(key);
        return {
          id: e.id,
          foodId: e.food_id,
          foodDescription: food?.description ?? null,
          foodBrand: food?.brand ?? null,
          servingQty: e.serving_qty,
          servingUnit: e.serving_unit,
          gramWeight: e.gram_weight,
          // A supplement label gives the amounts of a serving, not its weight.
          perServing: food?.portions?.some((p) => p.unit === "label serving") ?? false,
          macros: entryMacros.get(e.id) ?? null,
        };
      }),
    };
  });

  return {
    date,
    allMeals,
    meals,
    dayTotal,
    activityKcal,
    budget,
    remaining,
    energy,
    waterMl,
    waterTargetMl,
    sleepHours,
    weightOnDate,
    bodyFatOnDate,
    note,
    activities,
    nutrientSummary,
    targetEditorRows,
  };
}
