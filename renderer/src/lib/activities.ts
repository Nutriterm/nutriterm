// Activity-catalog helpers shared by the diary UI and the server
// actions that record entries from the catalog.
//
// MET (Metabolic Equivalent of Task) values come from the Compendium
// of Physical Activities. The kcal estimate is the standard formula:
//
//     kcal = MET × weight_kg × duration_hours
//
// This is the same approximation MyFitnessPal / Cronometer / Lose It
// use under the hood. It's not personalized for VO2max or efficiency,
// but it's the right ballpark for tracking and consistent across all
// the apps a user might compare against.

export const DEFAULT_WEIGHT_KG = 73;
export const MIN_DURATION_MINUTES = 1;
export const MAX_DURATION_MINUTES = 24 * 60; // 24h — same hard cap as the DB CHECK.

export interface CatalogActivity {
  id: number;
  name: string;
  category: string;
  met: number;
  intensity: "light" | "moderate" | "vigorous";
}

/**
 * Compute the kcal a catalog activity burns for a given weight and
 * duration. The DB CHECK already enforces the duration is in
 * (0, 1440] for catalog-linked entries, but we re-check here so
 * server actions can fail with a friendlier message before the round
 * trip.
 *
 * Returns a non-negative integer rounded to the nearest kcal — that
 * matches the shape of `activity_entries.kcal` (int) so the value
 * can be inserted directly.
 *
 * If `weightKg` is missing/non-positive (no weight ever logged), we
 * fall back to {@link DEFAULT_WEIGHT_KG} so users without a weight
 * history still get a reasonable estimate. The UI is responsible for
 * surfacing a "log your weight for a more accurate number" hint
 * when this fallback kicks in.
 */
export function kcalFromMet(
  met: number,
  weightKg: number | null | undefined,
  durationMinutes: number,
): number {
  if (!Number.isFinite(met) || met <= 0) return 0;
  if (!Number.isFinite(durationMinutes) || durationMinutes < MIN_DURATION_MINUTES) {
    return 0;
  }
  const cappedDuration = Math.min(durationMinutes, MAX_DURATION_MINUTES);

  const effectiveWeight =
    typeof weightKg === "number" && Number.isFinite(weightKg) && weightKg > 0
      ? weightKg
      : DEFAULT_WEIGHT_KG;

  const hours = cappedDuration / 60;
  return Math.round(met * effectiveWeight * hours);
}

/**
 * `true` when `kcalFromMet` would have used the default weight, so
 * the UI can show "estimated using a default 73kg — log your weight
 * for a more personal number" instead of silently using the fallback.
 */
export function usedDefaultWeight(weightKg: number | null | undefined): boolean {
  return !(typeof weightKg === "number" && Number.isFinite(weightKg) && weightKg > 0);
}

/**
 * Human-readable category label for the UI. We keep the DB column
 * values short + machine-friendly (`'cardio_machine'`, `'mind_body'`)
 * and map to display strings here.
 */
const CATEGORY_LABELS: Record<string, string> = {
  running: "Running",
  walking: "Walking & hiking",
  cycling: "Cycling",
  swimming: "Swimming & water",
  strength: "Strength training",
  cardio_machine: "Cardio machines",
  mind_body: "Yoga, Pilates, mind-body",
  sports: "Sports",
  combat: "Combat sports",
  climbing: "Climbing & adventure",
  winter: "Winter sports",
  dance: "Dance",
  household: "Household & yard work",
  occupation: "Occupational",
  conditioning: "Conditioning & HIIT",
  misc: "Other",
};

export function categoryLabel(category: string): string {
  return CATEGORY_LABELS[category] ?? category;
}

export const ACTIVITY_CATEGORIES = Object.keys(CATEGORY_LABELS);
