import type { CachedProfilePageData } from "@/lib/db/profile-cached";
import {
  bmi,
  bmiCategory,
  bmrMifflin,
  tdeeForProfile,
  dailyCalorieBudget,
  macroGramsForBudget,
} from "@/lib/nutrition";
import { NID, NUTRIENTS } from "@/lib/nutrients";
import type { MacroTarget } from "./ProfileForm";
import type { ProfileData } from "./actions";

/** Reference targets for the person's age and sex, by nutrient id. */
type References = Record<string, { rda: number | null; ul: number | null }>;

const DEFAULT_PROFILE: ProfileData = {
  age: 0,
  sex: "male",
  height_cm: 0,
  activity_level: "moderate",
  weight_goal_kg_per_week: 0,
  nutrition_mode: "recommended",
  protein_pct: 30,
  carbs_pct: 40,
  fat_pct: 30,
  tef_enabled: false,
  additional_activity_kcal: 0,
  calorie_target: null,
};

export function profileProps({
  profile, latestWeight, latestBodyFat, weightEntries, sleepEntries,
  bodyFatEntries, customTargets,
}: CachedProfilePageData, references: References = {}) {
  const weightKg = latestWeight?.weight ?? null;

  // Build the 3 macro target rows the profile's Targets mode edits
  // inline. These write into the same `nutrient_targets` rows that
  // the full Nutrients-tab editor uses, so changes made here are
  // visible on /app/nutrients and in the TUI instantly.
  const macroTargets = buildMacroTargets(customTargets, references);

  const bmrValue =
    profile?.sex && profile.height_cm != null && profile.age != null && weightKg
      ? bmrMifflin(profile.sex, weightKg, profile.height_cm, profile.age)
      : null;
  const tdeeValue =
    bmrValue != null
      ? tdeeForProfile(
          bmrValue,
          profile!.activity_level,
          profile!.additional_activity_kcal,
        )
      : null;
  const budget = profile ? dailyCalorieBudget(profile, weightKg, 0) : null;
  const bmiValue =
    profile?.height_cm != null && weightKg
      ? bmi(weightKg, profile.height_cm)
      : null;
  const bmiLabel = bmiValue != null ? bmiCategory(bmiValue) : null;

  // Series for the three inline trend charts. Sorted oldest → newest
  // matches the TUI's chart layout and is what ProfileTrendChart
  // expects.
  const weightSeries = weightEntries.map((w) => ({
    date: w.date,
    value: w.weight,
  }));
  const sleepSeries = sleepEntries.map((s) => ({
    date: s.date,
    value: s.hours,
  }));
  const bodyFatSeries = bodyFatEntries.map((b) => ({
    date: b.date,
    value: b.body_fat_pct,
  }));

  const initial: ProfileData = profile
    ? {
        age: profile.age ?? 0,
        sex: profile.sex ?? "male",
        height_cm: profile.height_cm ?? 0,
        activity_level: profile.activity_level ?? "moderate",
        weight_goal_kg_per_week: profile.weight_goal_kg_per_week ?? 0,
        // Map the legacy "custom" value onto "macros" — they mean the
        // same thing (user-chosen protein/carbs/fat split).
        nutrition_mode:
          (profile.nutrition_mode ?? "recommended") === "custom"
            ? "macros"
            : (profile.nutrition_mode ?? "recommended"),
        protein_pct: profile.protein_pct ?? 30,
        carbs_pct: profile.carbs_pct ?? 40,
        fat_pct: profile.fat_pct ?? 30,
        tef_enabled: profile.tef_enabled ?? false,
        additional_activity_kcal: profile.additional_activity_kcal ?? 0,
        calorie_target: profile.calorie_target ?? null,
      }
    : DEFAULT_PROFILE;

  const macroGrams = macroGramsForBudget(
    budget,
    initial.protein_pct,
    initial.carbs_pct,
    initial.fat_pct,
  );

  return {
    initial, macroTargets,
    latestWeight: latestWeight && { weight: latestWeight.weight, date: latestWeight.date },
    latestBodyFat: latestBodyFat && { body_fat_pct: latestBodyFat.body_fat_pct, date: latestBodyFat.date },
    bmiValue, bmiLabel, bmrValue, tdeeValue, budget, macroGrams,
    weightSeries, sleepSeries, bodyFatSeries,
  };
}

function buildMacroTargets(
  customTargets: Array<{ nutrient_id: number; rda: number | null; ul: number | null }>,
  references: References,
): MacroTarget[] {
  const rdaOverrides = new Map<string, number>();
  const ulOverrides = new Map<string, number>();
  for (const t of customTargets) {
    const id = String(t.nutrient_id);
    if (t.rda != null) rdaOverrides.set(id, t.rda);
    if (t.ul != null) ulOverrides.set(id, t.ul);
  }
  return [NID.PROTEIN, NID.CARBS, NID.FAT].map((id) => {
    const info = { ...NUTRIENTS.find((n) => n.id === id)!, ...references[id] };
    return {
      id,
      name: info.name,
      unit: info.unit,
      defaultRda: info.rda,
      defaultUl: info.ul,
      currentRda: rdaOverrides.get(id) ?? info.rda,
      currentUl: ulOverrides.get(id) ?? info.ul,
    };
  });
}
