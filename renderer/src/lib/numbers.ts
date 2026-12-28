const NUMBER = /^[+-]?(?:\d+(?:[.,]\d*)?|[.,]\d+)$/;
const TWO_READINGS = /^([+-]?\d*[1-9]\d*),(\d{3})$/;

/** What every Nutriterm app accepts, as [min, max]. */
export const LIMITS = {
  grams: [0.001, 100_000],
  recipeServings: [0.01, 10_000],
  foodNutrient: [0, 1_000_000_000],
  quickMacro: [0, 100_000],
  age: [1, 150],
  heightCm: [40, 300],
  calorieTarget: [0, 1_000_000],
  extraActivity: [-10_000, 30_000],
  weeklyGoalKg: [-2, 2],
  macroPercent: [0, 100],
  nutrientTarget: [0, 100_000],
  weightKg: [1, 500],
  bodyFat: [0, 100],
  waterTargetMl: [1, 1_000_000],
  waterDayMl: [0, 20_000],
  activityMinutes: [1, 1440],
  activityKcal: [0, 10_000_000],
} as const;

export function within(value: number, [min, max]: readonly [number, number]) {
  return value >= min && value <= max;
}

/**
 * The number someone typed, by the rule every Nutriterm app follows: a
 * single point or comma marks the decimals. NaN for anything else, so
 * check for an empty field first and never save or clear on NaN.
 */
export function readNumber(text: string): number {
  const typed = text.trim();
  if (!NUMBER.test(typed) || TWO_READINGS.test(typed)) return NaN;
  const number = Number(typed.replace(",", "."));
  return Number.isFinite(number) ? number : NaN;
}

/** "1,500" is 1500 to some and 1.5 to others. Name both instead of guessing. */
export function numberHint(text: string): string {
  const parts = TWO_READINGS.exec(text.trim());
  return parts ? `Use ${Number(parts[1] + parts[2])} or ${Number(parts[1] + "." + parts[2])}` : "";
}

/** What to say about text that can't be read, or "" when it can. */
export function numberError(text: string): string {
  return text.trim() && Number.isNaN(readNumber(text)) ? numberHint(text) || "Enter a number." : "";
}
