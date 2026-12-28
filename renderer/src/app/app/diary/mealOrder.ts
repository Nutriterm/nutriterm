import { arrayMove } from "@dnd-kit/sortable";

export type Macros = { kcal: number; protein: number; carbs: number; fat: number };

export type EntryItem = {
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

export type MealGroup = {
  meal: string;
  time?: string | null;
  mealMacros: Macros;
  entries: EntryItem[];
  /** Changes with anything in the meal. Only the local diary has one. */
  revision?: string;
};

export const MEAL_SORT_PREFIX = "meal-sort:";

type Move = {
  next: MealGroup[];
  orders?: Record<string, string[]>;
  /** The one food that moved. The local diary needs no more than this. */
  moved?: { id: string; from: string; to: string; index: number };
};

// Keep both cards' summaries in sync with the optimistic move. The server's
// fresh snapshot replaces these totals after the write.
function withEntries(group: MealGroup, entries: EntryItem[]): MealGroup {
  const mealMacros = { kcal: 0, protein: 0, carbs: 0, fat: 0 };
  for (const { macros } of entries) {
    if (!macros) continue;
    mealMacros.kcal += macros.kcal;
    mealMacros.protein += macros.protein;
    mealMacros.carbs += macros.carbs;
    mealMacros.fat += macros.fat;
  }
  return { ...group, entries, mealMacros };
}

/**
 * The drag preview never mutates the source list. Compute both affected
 * meals from the original rows on drop, even when moving to an empty meal.
 * Arrow keys move across meal boundaries at the first and last entries.
 */
export function moveItem(
  meals: MealGroup[],
  id: string,
  target: { over: string } | { step: -1 | 1 },
): Move | null {
  if (id.startsWith(MEAL_SORT_PREFIX)) {
    const index = (key: string) => meals.findIndex((m) => MEAL_SORT_PREFIX + m.meal === key);
    const from = index(id);
    const to = "step" in target ? from + target.step : index(target.over);
    if (from < 0 || to < 0 || to >= meals.length || from === to) return null;
    return { next: arrayMove(meals, from, to) };
  }

  const container = (key: string) => meals.findIndex((m) =>
    MEAL_SORT_PREFIX + m.meal === key || m.entries.some((e) => e.id === key),
  );
  const from = container(id);
  const source = meals[from];
  if (!source) return null;
  const oldIndex = source.entries.findIndex((e) => e.id === id);
  let to = from;
  let index: number;
  if ("step" in target) {
    index = oldIndex + target.step;
    if (index < 0 || index >= source.entries.length) {
      to += target.step;
      if (!meals[to]) return null;
      index = target.step < 0 ? meals[to].entries.length : 0;
    }
  } else {
    to = container(target.over);
    if (!meals[to]) return null;
    index = meals[to].entries.findIndex((e) => e.id === target.over);
    if (index < 0) index = meals[to].entries.length - (from === to ? 1 : 0);
  }

  const next = [...meals];
  if (to === from) {
    if (oldIndex === index) return null;
    next[from] = { ...source, entries: arrayMove(source.entries, oldIndex, index) };
  } else {
    const remaining = [...source.entries];
    const [moved] = remaining.splice(oldIndex, 1);
    const entries = [...meals[to].entries];
    entries.splice(index, 0, moved);
    next[from] = withEntries(source, remaining);
    next[to] = withEntries(meals[to], entries);
  }

  const ids = (group: MealGroup) => group.entries.map((e) => e.id);
  return {
    next,
    orders: { [next[from].meal]: ids(next[from]), [next[to].meal]: ids(next[to]) },
    moved: { id, from: source.meal, to: meals[to].meal, index },
  };
}
