/**
 * Allowed report reasons. Mirrors the CHECK constraint on
 * `food_reports.reason` in 0011_food_reports.sql — keeping the
 * source-of-truth here in TS makes the form values type-safe and
 * prevents a client-side typo from getting rejected by Postgres.
 *
 * Lives in its own file (not in `report-food-actions.ts`) because
 * Next.js requires `"use server"` files to export only async
 * functions; const arrays and types must live elsewhere.
 */
export const FOOD_REPORT_REASONS = [
  "wrong_calories",
  "wrong_macros",
  "wrong_name",
  "duplicate",
  "other",
] as const;

export type FoodReportReason = (typeof FOOD_REPORT_REASONS)[number];

export interface ReportFoodInput {
  /** USDA catalog id (positive). Either this or `food_remote_id`. */
  food_id?: number | null;
  /** custom_foods.id UUID. Either this or `food_id`. */
  food_remote_id?: string | null;
  reason: FoodReportReason;
  comment?: string;
}

export interface ReportFoodResult {
  ok: boolean;
  error?: string;
  /** Returned on success so the UI can show a confirmation. */
  report_id?: string;
}
