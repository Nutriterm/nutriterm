/**
 * Trend chart metric universe — what every chart slot on the Trends
 * tab can pick from. Mirrors the TUI's chart_metric universe
 * (`src/app.rs::all_chart_metric_ids`):
 *   - Weight + Water as special "lifestyle" metrics with their own data
 *     paths (the body_fat / sleep tables, etc.).
 *   - Every nutrient from `lib/nutrients.ts` available via the diary
 *     entries → catalog roll-up.
 *
 * Surfaces store a user's chart picks against `MetricKey` so a future
 * metric (rename, reorder, addition) doesn't invalidate stored
 * preferences — the key is opaque from the persistence layer's
 * perspective.
 */

import { NUTRIENTS, type NutrientInfo } from "@/lib/nutrients";

/** A serializable id for a chart's selected metric. `weight`, `water`,
 *  `sleep` are reserved keys for the lifestyle metrics; otherwise it's
 *  a USDA nutrient id (string, matching the keys in
 *  `food.nutrients`). */
export type MetricKey = "weight" | "water" | "sleep" | `nutrient:${string}`;

/** Build a nutrient-style MetricKey from a USDA id. */
export function nutrientMetric(id: string): MetricKey {
  return `nutrient:${id}` as MetricKey;
}

export type MetricGroup = "lifestyle" | "macros" | "fats" | "carbs" |
  "essential_aa" | "other_aa" | "vitamins" | "carotenoids" | "minerals" | "other";

export type TrendMetric = {
  key: MetricKey;
  label: string;
  unit: string;
  group: MetricGroup;
  /** USDA nutrient id when the metric resolves through the diary
   *  entries; null for lifestyle metrics. */
  nutrientId: string | null;
  /** Reference lines to draw on the chart. Empty when no canonical
   *  RDA/UL applies (lifestyle weight, etc.). */
  rda: number | null;
  ul: number | null;
};

const SECTION_TO_GROUP: Record<NutrientInfo["section"], MetricGroup> = {
  summary: "macros",
  fats: "fats",
  carbs: "carbs",
  essential_aa: "essential_aa",
  other_aa: "other_aa",
  vitamins: "vitamins",
  carotenoids: "carotenoids",
  minerals: "minerals",
  other: "other",
};

const LIFESTYLE_METRICS: TrendMetric[] = [
  {
    key: "weight",
    label: "Weight",
    unit: "kg",
    group: "lifestyle",
    nutrientId: null,
    rda: null,
    ul: null,
  },
  {
    key: "water",
    label: "Water",
    unit: "ml",
    group: "lifestyle",
    nutrientId: null,
    rda: null,
    ul: null,
  },
  {
    key: "sleep",
    label: "Sleep",
    unit: "h",
    group: "lifestyle",
    nutrientId: null,
    rda: null,
    ul: null,
  },
];

const NUTRIENT_METRICS: TrendMetric[] = NUTRIENTS.map((n) => ({
  key: nutrientMetric(n.id),
  label: n.name,
  unit: n.unit,
  group: SECTION_TO_GROUP[n.section],
  nutrientId: n.id,
  rda: n.rda,
  ul: n.ul,
}));

export const TREND_METRICS: TrendMetric[] = [
  ...LIFESTYLE_METRICS,
  ...NUTRIENT_METRICS,
];

const TREND_METRICS_BY_KEY = new Map<MetricKey, TrendMetric>(
  TREND_METRICS.map((m) => [m.key, m]),
);

export function findMetric(key: MetricKey): TrendMetric | undefined {
  return TREND_METRICS_BY_KEY.get(key);
}

/**
 * Filter the metric list by a free-text query — same UX as the TUI's
 * type-to-search dropdown (`chart_dropdown_filter`). Empty / blank
 * query returns everything in canonical order.
 */
export function filterMetrics(query: string): TrendMetric[] {
  const q = query.trim().toLowerCase();
  if (q.length === 0) return TREND_METRICS;
  return TREND_METRICS.filter((m) => m.label.toLowerCase().includes(q));
}

/** Same starting order as the native Timeline. Saved picks win per slot. */
export const WEB_DEFAULT_PICKS: MetricKey[] = [
  nutrientMetric("1008"), // Energy
  nutrientMetric("1003"), // Protein
  "water",
  "weight",
  nutrientMetric("1079"), // Fiber
  nutrientMetric("1089"), // Iron
];
