// Port of nutriterm/src/nutrition.rs — just the bits the web client
// needs. The TUI stays the source of truth; this file only exists so
// the web can show derived numbers (BMR, TDEE, calorie budget) without
// a round trip through the Rust side.

export const ACTIVITY_LEVELS: {
  key: string;
  label: string;
  description: string;
  multiplier: number;
}[] = [
  { key: "sedentary", label: "Sedentary", description: "Little or no exercise", multiplier: 1.2 },
  { key: "light", label: "Lightly Active", description: "Light exercise 1-3 days/week", multiplier: 1.375 },
  { key: "moderate", label: "Moderately Active", description: "Moderate exercise 3-5 days/week", multiplier: 1.55 },
  { key: "active", label: "Very Active", description: "Hard exercise 6-7 days/week", multiplier: 1.725 },
  { key: "very_active", label: "Extra Active", description: "Very hard exercise + physical job", multiplier: 1.9 },
];

export function activityMultiplier(level: string | null | undefined): number | null {
  if (!level) return null;
  const entry = ACTIVITY_LEVELS.find((l) => l.key === level.toLowerCase());
  return entry?.multiplier ?? null;
}

export function activityLabel(level: string | null | undefined): string | null {
  if (!level) return null;
  const entry = ACTIVITY_LEVELS.find((l) => l.key === level.toLowerCase());
  return entry?.label ?? null;
}

// Mifflin-St Jeor
export function bmrMifflin(
  sex: string,
  weightKg: number,
  heightCm: number,
  age: number,
): number {
  const base = 10 * weightKg + 6.25 * heightCm - 5 * age;
  return sex.toLowerCase() === "male" ? base + 5 : base - 161;
}

export function bmi(weightKg: number, heightCm: number): number {
  const hM = heightCm / 100;
  return weightKg / (hM * hM);
}

export function bmiCategory(value: number): string {
  if (value < 18.5) return "Underweight";
  if (value < 25) return "Normal";
  if (value < 30) return "Overweight";
  if (value < 35) return "Obese I";
  if (value < 40) return "Obese II";
  return "Obese III";
}

// Tailwind text color class for each BMI category. Used by the profile
// sidebar so the BMI badge turns amber/red when out of the healthy
// range without having to hardcode the mapping in the view.
export function bmiCategoryColorClass(category: string): string {
  switch (category) {
    case "Normal":
      return "text-green-400";
    case "Underweight":
    case "Overweight":
      return "text-yellow-400";
    default:
      return "text-red-400";
  }
}

export const KCAL_PER_KG_FAT = 7700;

export function kcalDeltaPerDay(kgPerWeek: number): number {
  return (kgPerWeek * KCAL_PER_KG_FAT) / 7;
}

// Convert "kg/week" into the per-day energy delta label the profile
// shows next to the rate input, e.g. "+500 kcal/day surplus",
// "-250 kcal/day deficit", or "maintenance".
export function weightGoalLabel(kgPerWeek: number): string {
  const kcal = Math.round(kcalDeltaPerDay(kgPerWeek));
  if (kcal === 0) return "maintenance";
  if (kcal > 0) return `+${kcal} kcal/day surplus`;
  return `${kcal} kcal/day deficit`;
}

// Macro-specific kcal-per-gram constants — same as the TUI.
export const KCAL_PER_G_PROTEIN = 4;
export const KCAL_PER_G_CARBS = 4;
export const KCAL_PER_G_FAT = 9;

// Given a daily calorie budget and a percentage split, return the
// target grams for each macro. Returns null if budget is null.
export function macroGramsForBudget(
  budget: number | null,
  proteinPct: number,
  carbsPct: number,
  fatPct: number,
): { protein: number; carbs: number; fat: number } | null {
  if (budget == null) return null;
  return {
    protein: Math.round((budget * proteinPct) / 100 / KCAL_PER_G_PROTEIN),
    carbs: Math.round((budget * carbsPct) / 100 / KCAL_PER_G_CARBS),
    fat: Math.round((budget * fatPct) / 100 / KCAL_PER_G_FAT),
  };
}

// ── Height unit helpers ───────────────────────────────────────────
// The profile form lets the user pick cm or ft'in. Storage is always
// cm. These helpers convert in both directions cleanly for the UI.

export function cmToFeetInches(cm: number): { feet: number; inches: number } {
  const totalInches = cm / 2.54;
  const feet = Math.floor(totalInches / 12);
  const inches = Math.round(totalInches - feet * 12);
  if (inches === 12) return { feet: feet + 1, inches: 0 };
  return { feet, inches };
}

export function feetInchesToCm(feet: number, inches: number): number {
  return Math.round(((feet * 12 + inches) * 2.54) * 10) / 10;
}

export function tdeeForProfile(
  bmr: number,
  level: string | null,
  additionalActivityKcal: number | null,
): number {
  const resolved = level ?? "moderate";
  const base =
    resolved.toLowerCase() === "custom"
      ? bmr
      : bmr * (activityMultiplier(resolved) ?? 1.55);
  return base + (additionalActivityKcal ?? 0);
}

export type Profile = {
  age: number | null;
  sex: string | null;
  height_cm: number | null;
  activity_level: string | null;
  calorie_target: number | null;
  protein_pct: number | null;
  carbs_pct: number | null;
  fat_pct: number | null;
  additional_activity_kcal: number | null;
  weight_goal_kg_per_week: number | null;
  tef_enabled: boolean | null;
};

// Full calorie budget calculation including weight goal and custom
// calorie target overrides. Only a calculated budget needs a weigh-in.
export function dailyCalorieBudget(
  profile: Profile,
  latestWeightKg: number | null,
  extraTodayKcal: number,
): number | null {
  return dailyCalorieEstimate(profile, latestWeightKg, extraTodayKcal)?.budget ?? null;
}

// Keep the diary's breakdown and the total on the same calculation path.
export function dailyCalorieEstimate(
  profile: Profile,
  latestWeightKg: number | null,
  extraTodayKcal: number,
) {
  const isCustom = profile.activity_level === "custom";
  // The custom-target breakdown hides BMR. Never require or estimate
  // a resting rate in order to use an explicit calorie target.
  let bmr = 0;
  if (profile.sex && latestWeightKg != null && profile.height_cm != null && profile.age != null) {
    bmr = bmrMifflin(profile.sex, latestWeightKg, profile.height_cm, profile.age);
  } else if (!isCustom || profile.calorie_target == null) {
    return null;
  }
  const extra = profile.additional_activity_kcal ?? 0;
  const base = isCustom
    ? (profile.calorie_target ?? bmr)
    : tdeeForProfile(bmr, profile.activity_level, null);
  const kcalDelta =
    profile.weight_goal_kg_per_week != null
      ? kcalDeltaPerDay(profile.weight_goal_kg_per_week)
      : 0;
  return {
    bmr,
    base,
    extra,
    goal: kcalDelta,
    budget: base + extra + kcalDelta + extraTodayKcal,
  };
}
