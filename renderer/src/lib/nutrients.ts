/**
 * USDA nutrient ID constants, display groupings, RDA reference values,
 * and calculation helpers. Mirrors the Rust TUI's `src/nutrition.rs`
 * so the web app's Diary sidebar and Nutrients page match the TUI's
 * sidebar and Nutrients dashboard exactly in item set and layout.
 *
 * Nutrient IDs are USDA FoodData Central numbers as strings — the local
 * catalog returns nutrients as a `{ [id]: amountPer100g }` map.
 * Scale by `(gramWeight / 100)` to get an entry's contribution.
 */

import type { CatalogFood } from "./catalog";

// ── USDA Nutrient IDs ──────────────────────────────────────────────
// Source of truth: src/nutrition.rs

export const NID = {
  // Macros
  ENERGY: "1008",
  PROTEIN: "1003",
  CARBS: "1005",
  FAT: "1004",

  // Fat breakdown
  SATURATED_FAT: "1258",
  MONOUNSATURATED_FAT: "1292",
  POLYUNSATURATED_FAT: "1293",
  TRANS_FAT: "1257",
  CHOLESTEROL: "1253",
  MUFA_18_1: "1268", // Oleic
  PUFA_18_2: "1269", // Linoleic (omega-6)
  PUFA_18_3: "1270", // Alpha-Linolenic (plant omega-3)
  EPA: "1278",
  DHA: "1272",

  // Carb breakdown
  FIBER: "1079",
  FIBER_SOLUBLE: "1082",
  FIBER_INSOLUBLE: "1084",
  SUGAR: "2000",
  SUCROSE: "1010",
  GLUCOSE: "1011",
  FRUCTOSE: "1012",
  LACTOSE: "1013",
  STARCH: "1009",

  // Essential amino acids
  HISTIDINE: "1221",
  ISOLEUCINE: "1212",
  LEUCINE: "1213",
  LYSINE: "1214",
  METHIONINE: "1215",
  PHENYLALANINE: "1217",
  THREONINE: "1211",
  TRYPTOPHAN: "1210",
  VALINE: "1219",

  // Non-essential amino acids
  ALANINE: "1222",
  ARGININE: "1220",
  ASPARTIC_ACID: "1223",
  GLUTAMIC_ACID: "1224",
  GLYCINE: "1225",
  PROLINE: "1226",
  SERINE: "1227",
  TYROSINE: "1218",

  // Vitamins
  VITAMIN_A: "1106",
  VITAMIN_C: "1162",
  VITAMIN_D: "1114",
  VITAMIN_E: "1109",
  VITAMIN_K: "1185",
  VITAMIN_B1: "1165", // Thiamin
  VITAMIN_B2: "1166", // Riboflavin
  VITAMIN_B3: "1167", // Niacin
  VITAMIN_B5: "1170", // Pantothenic Acid
  VITAMIN_B6: "1175",
  VITAMIN_B12: "1178",
  FOLATE: "1190",
  TOTAL_FOLATE: "1177",
  FOLIC_ACID: "1186",

  // Carotenoids & choline (TUI's EXTRA_VITAMINS)
  CHOLINE: "1180",
  RETINOL: "1105",
  BETA_CAROTENE: "1107",
  ALPHA_CAROTENE: "1108",
  LYCOPENE: "1122",
  LUTEIN_ZEAXANTHIN: "1123",

  // Minerals
  CALCIUM: "1087",
  IRON: "1089",
  MAGNESIUM: "1090",
  PHOSPHORUS: "1091",
  POTASSIUM: "1092",
  SODIUM: "1093",
  ZINC: "1095",
  COPPER: "1098",
  MANGANESE: "1101",
  SELENIUM: "1103",

  // Extra carb / mineral / vitamin entries
  ADDED_SUGARS: "1235",
  IODINE: "1100",
  BIOTIN: "1176",

  // Other
  WATER: "1051",
  ALCOHOL: "1018",
  CAFFEINE: "1057",
  THEOBROMINE: "1058",
} as const;

// ── Macros type (unchanged — used by trends & CSV export) ──────────

export type Macros = {
  kcal: number;
  protein: number;
  carbs: number;
  fat: number;
  fiber: number;
};

export function macrosForEntry(food: CatalogFood, gramWeight: number): Macros {
  const scale = gramWeight / 100;
  const n = food.nutrients;
  return {
    kcal: (n[NID.ENERGY] ?? 0) * scale,
    protein: (n[NID.PROTEIN] ?? 0) * scale,
    carbs: (n[NID.CARBS] ?? 0) * scale,
    fat: (n[NID.FAT] ?? 0) * scale,
    fiber: (n[NID.FIBER] ?? 0) * scale,
  };
}

export function sumMacros(entries: Macros[]): Macros {
  return entries.reduce(
    (acc, m) => ({
      kcal: acc.kcal + m.kcal,
      protein: acc.protein + m.protein,
      carbs: acc.carbs + m.carbs,
      fat: acc.fat + m.fat,
      fiber: acc.fiber + m.fiber,
    }),
    { kcal: 0, protein: 0, carbs: 0, fat: 0, fiber: 0 },
  );
}

export function nutrientForEntry(
  food: Pick<CatalogFood, "nutrients">,
  nutrientId: string,
  gramWeight: number,
): number {
  return (food.nutrients[nutrientId] ?? 0) * (gramWeight / 100);
}

// ── Nutrient metadata table ────────────────────────────────────────
// One entry per nutrient the TUI tracks. `section` drives layout on
// the Nutrients page. `group` drives the RDA editor (null = not
// surfaced in the editor, matching the TUI where these nutrients
// don't have tunable targets).

export type NutrientSection =
  | "summary"
  | "fats"
  | "carbs"
  | "essential_aa"
  | "other_aa"
  | "vitamins"
  | "carotenoids"
  | "minerals"
  | "other";

export type NutrientInfo = {
  id: string;
  name: string;
  unit: string;
  /** Recommended daily amount from a named reputable source (see
   *  comment above each group below). `null` when no authoritative
   *  body publishes an RDA / AI — the row renders amount-only and
   *  the user can set a custom target via the editor. */
  rda: number | null;
  /** Tolerable Upper Intake Level. When set and `consumed > ul`, UIs
   *  color the row red as a health warning regardless of pct. `null`
   *  when no consensus UL exists. */
  ul: number | null;
  section: NutrientSection;
  /** Editor surface: macro / vitamin / mineral show up in the target
   *  editor. Everything else (breakdown nutrients, amino acids,
   *  carotenoids, other) is editor-invisible, matching the TUI. */
  group: "macro" | "vitamin" | "mineral" | null;
};

// Defaults target an adult male (~19-50, 70kg). Sources cited per
// group below — values are either published standards or explicitly
// marked `null` when no authoritative number exists. The editor lets
// users override per-person and writes to the shared
// `nutrient_targets` diary table.
//
// Primary sources:
//   - IOM/NASEM Dietary Reference Intakes (DRI) — US standard,
//     covers vitamins, minerals, water, fiber, linoleic, ALA,
//     choline, and individual amino acid requirements
//     (Table 10-19, DRI for Protein and Amino Acids, 2005).
//   - WHO "Sugars intake for adults and children" guideline 2015.
//   - AHA dietary recommendations (trans fat, saturated fat,
//     cholesterol) — https://www.heart.org/
//   - FDA guidance (400 mg/day caffeine safe for healthy adults).
//   - US Dietary Guidelines for Americans 2020-2025 (alcohol).

export const NUTRIENTS: NutrientInfo[] = [
  // Summary — IOM DRI for a 2000 kcal reference diet
  { id: NID.ENERGY, name: "Energy", unit: "kcal", rda: 2000, ul: null, section: "summary", group: "macro" },
  { id: NID.PROTEIN, name: "Protein", unit: "g", rda: 56, ul: null, section: "summary", group: "macro" },
  { id: NID.CARBS, name: "Carbohydrate", unit: "g", rda: 275, ul: null, section: "summary", group: "macro" },
  { id: NID.FAT, name: "Total Fat", unit: "g", rda: 78, ul: null, section: "summary", group: "macro" },

  // Fat breakdown — sources vary by species, cited inline
  // Both saturated fat defaults follow the selected day's energy budget.
  { id: NID.SATURATED_FAT, name: "Saturated", unit: "g", rda: null, ul: null, section: "fats", group: "macro" },
  // MUFA total: no DRI (IOM doesn't set an AI)
  { id: NID.MONOUNSATURATED_FAT, name: "Monounsaturated", unit: "g", rda: null, ul: null, section: "fats", group: null },
  // PUFA total: no DRI — individual linoleic/ALA have AIs below
  { id: NID.POLYUNSATURATED_FAT, name: "Polyunsaturated", unit: "g", rda: null, ul: null, section: "fats", group: null },
  // Trans Fat: AHA — "as low as possible"; ≤1% of energy ≈ 2 g
  { id: NID.TRANS_FAT, name: "Trans Fat", unit: "g", rda: 2, ul: 2, section: "fats", group: null },
  // Cholesterol: AHA ≤300 mg/day
  { id: NID.CHOLESTEROL, name: "Cholesterol", unit: "mg", rda: 300, ul: null, section: "fats", group: "macro" },
  // Oleic (18:1): no DRI
  { id: NID.MUFA_18_1, name: "Oleic (18:1)", unit: "g", rda: null, ul: null, section: "fats", group: null },
  // Linoleic (18:2, n-6): IOM AI 17 g/day
  { id: NID.PUFA_18_2, name: "Linoleic (18:2, n-6)", unit: "g", rda: 17, ul: null, section: "fats", group: null },
  // Alpha-Linolenic (18:3, n-3): IOM AI 1.6 g/day
  { id: NID.PUFA_18_3, name: "Alpha-Linolenic (18:3)", unit: "g", rda: 1.6, ul: null, section: "fats", group: null },
  // EPA / DHA: no IOM DRI individually (AHA recommends ~500 mg/day
  // combined EPA+DHA, which we can't split cleanly between IDs).
  { id: NID.EPA, name: "EPA (20:5, n-3)", unit: "g", rda: null, ul: null, section: "fats", group: null },
  { id: NID.DHA, name: "DHA (22:6, n-3)", unit: "g", rda: null, ul: null, section: "fats", group: null },

  // Carb breakdown — IOM DRI for total fiber; WHO for sugars;
  // no DRI for sub-species (IOM doesn't split fiber solubility or
  // individual mono/disaccharides).
  { id: NID.FIBER, name: "Fiber (total)", unit: "g", rda: 38, ul: null, section: "carbs", group: "macro" },
  { id: NID.FIBER_SOLUBLE, name: "Fiber (soluble)", unit: "g", rda: null, ul: null, section: "carbs", group: null },
  { id: NID.FIBER_INSOLUBLE, name: "Fiber (insoluble)", unit: "g", rda: null, ul: null, section: "carbs", group: null },
  // WHO free-sugars <10% of energy ≈ 50 g/day; treated as ceiling
  { id: NID.SUGAR, name: "Sugars (total)", unit: "g", rda: 50, ul: 50, section: "carbs", group: "macro" },
  // Added Sugars: FDA Daily Value 50 g/day (2016 label rule);
  // Dietary Guidelines <10% of energy on 2000 kcal. Same ceiling.
  { id: NID.ADDED_SUGARS, name: "Added Sugars", unit: "g", rda: 50, ul: 50, section: "carbs", group: "macro" },
  { id: NID.SUCROSE, name: "Sucrose", unit: "g", rda: null, ul: null, section: "carbs", group: null },
  { id: NID.GLUCOSE, name: "Glucose", unit: "g", rda: null, ul: null, section: "carbs", group: null },
  { id: NID.FRUCTOSE, name: "Fructose", unit: "g", rda: null, ul: null, section: "carbs", group: null },
  { id: NID.LACTOSE, name: "Lactose", unit: "g", rda: null, ul: null, section: "carbs", group: null },
  { id: NID.STARCH, name: "Starch", unit: "g", rda: null, ul: null, section: "carbs", group: null },

  // Essential amino acids — IOM DRI 2005 Table 10-19 × 70kg adult.
  // Met and Phe have no individual IOM values (IOM publishes
  // Met+Cys and Phe+Tyr combined); we split the group value in
  // half as a pragmatic approximation.
  { id: NID.HISTIDINE, name: "Histidine", unit: "g", rda: 0.98, ul: null, section: "essential_aa", group: null }, // 14 mg/kg
  { id: NID.ISOLEUCINE, name: "Isoleucine", unit: "g", rda: 1.33, ul: null, section: "essential_aa", group: null }, // 19 mg/kg
  { id: NID.LEUCINE, name: "Leucine", unit: "g", rda: 2.94, ul: null, section: "essential_aa", group: null }, // 42 mg/kg
  { id: NID.LYSINE, name: "Lysine", unit: "g", rda: 2.66, ul: null, section: "essential_aa", group: null }, // 38 mg/kg
  { id: NID.METHIONINE, name: "Methionine", unit: "g", rda: 0.67, ul: null, section: "essential_aa", group: null }, // Met+Cys 19 mg/kg, Met alone ≈ half
  { id: NID.PHENYLALANINE, name: "Phenylalanine", unit: "g", rda: 1.16, ul: null, section: "essential_aa", group: null }, // Phe+Tyr 33 mg/kg, Phe alone ≈ half
  { id: NID.THREONINE, name: "Threonine", unit: "g", rda: 1.40, ul: null, section: "essential_aa", group: null }, // 20 mg/kg
  { id: NID.TRYPTOPHAN, name: "Tryptophan", unit: "g", rda: 0.35, ul: null, section: "essential_aa", group: null }, // 5 mg/kg
  { id: NID.VALINE, name: "Valine", unit: "g", rda: 1.68, ul: null, section: "essential_aa", group: null }, // 24 mg/kg

  // Non-essential amino acids — body synthesizes, no DRI exists.
  // Editor lets users set targets if they care.
  { id: NID.ALANINE, name: "Alanine", unit: "g", rda: null, ul: null, section: "other_aa", group: null },
  { id: NID.ARGININE, name: "Arginine", unit: "g", rda: null, ul: null, section: "other_aa", group: null },
  { id: NID.ASPARTIC_ACID, name: "Aspartic Acid", unit: "g", rda: null, ul: null, section: "other_aa", group: null },
  { id: NID.GLUTAMIC_ACID, name: "Glutamic Acid", unit: "g", rda: null, ul: null, section: "other_aa", group: null },
  { id: NID.GLYCINE, name: "Glycine", unit: "g", rda: null, ul: null, section: "other_aa", group: null },
  { id: NID.PROLINE, name: "Proline", unit: "g", rda: null, ul: null, section: "other_aa", group: null },
  { id: NID.SERINE, name: "Serine", unit: "g", rda: null, ul: null, section: "other_aa", group: null },
  { id: NID.TYROSINE, name: "Tyrosine", unit: "g", rda: null, ul: null, section: "other_aa", group: null },

  // Vitamins — IOM DRI for adult males (19-50)
  { id: NID.VITAMIN_A, name: "Vitamin A (RAE)", unit: "mcg", rda: 900, ul: 3000, section: "vitamins", group: "vitamin" },
  { id: NID.VITAMIN_C, name: "Vitamin C", unit: "mg", rda: 90, ul: 2000, section: "vitamins", group: "vitamin" },
  { id: NID.VITAMIN_D, name: "Vitamin D", unit: "mcg", rda: 15, ul: 100, section: "vitamins", group: "vitamin" },
  { id: NID.VITAMIN_E, name: "Vitamin E", unit: "mg", rda: 15, ul: 1000, section: "vitamins", group: "vitamin" },
  { id: NID.VITAMIN_K, name: "Vitamin K", unit: "mcg", rda: 120, ul: null, section: "vitamins", group: "vitamin" },
  { id: NID.VITAMIN_B1, name: "Thiamin (B1)", unit: "mg", rda: 1.2, ul: null, section: "vitamins", group: "vitamin" },
  { id: NID.VITAMIN_B2, name: "Riboflavin (B2)", unit: "mg", rda: 1.3, ul: null, section: "vitamins", group: "vitamin" },
  { id: NID.VITAMIN_B3, name: "Niacin (B3)", unit: "mg", rda: 16, ul: 35, section: "vitamins", group: "vitamin" },
  { id: NID.VITAMIN_B5, name: "Pantothenic Acid (B5)", unit: "mg", rda: 5, ul: null, section: "vitamins", group: "vitamin" },
  { id: NID.VITAMIN_B6, name: "Vitamin B6", unit: "mg", rda: 1.3, ul: 100, section: "vitamins", group: "vitamin" },
  // Biotin (B7): IOM AI 30 mcg/day for adults, no UL established.
  // Sits between B6 and Folate so the B-vitamins read in numerical
  // order (B1, B2, B3, B5, B6, B7, B9, B12), matching the TUI.
  { id: NID.BIOTIN, name: "Biotin (B7)", unit: "mcg", rda: 30, ul: null, section: "vitamins", group: "vitamin" },
  { id: NID.FOLATE, name: "Folate (DFE)", unit: "mcg", rda: 400, ul: null, section: "vitamins", group: "vitamin" },
  { id: NID.TOTAL_FOLATE, name: "Folate, total", unit: "mcg", rda: null, ul: null, section: "vitamins", group: "vitamin" },
  { id: NID.FOLIC_ACID, name: "Folic acid", unit: "mcg", rda: null, ul: 1000, section: "vitamins", group: "vitamin" },
  { id: NID.VITAMIN_B12, name: "Vitamin B12", unit: "mcg", rda: 2.4, ul: null, section: "vitamins", group: "vitamin" },

  // Choline & carotenoids — IOM AI for Choline; IOM does not
  // publish separate DRIs for individual carotenoids or for
  // preformed retinol (retinol is counted within Vitamin A RAE).
  { id: NID.CHOLINE, name: "Choline", unit: "mg", rda: 550, ul: 3500, section: "carotenoids", group: "vitamin" },
  { id: NID.RETINOL, name: "Retinol", unit: "mcg", rda: null, ul: null, section: "carotenoids", group: null },
  { id: NID.BETA_CAROTENE, name: "Beta-Carotene", unit: "mcg", rda: null, ul: null, section: "carotenoids", group: null },
  { id: NID.ALPHA_CAROTENE, name: "Alpha-Carotene", unit: "mcg", rda: null, ul: null, section: "carotenoids", group: null },
  { id: NID.LYCOPENE, name: "Lycopene", unit: "mcg", rda: null, ul: null, section: "carotenoids", group: null },
  { id: NID.LUTEIN_ZEAXANTHIN, name: "Lutein + Zeaxanthin", unit: "mcg", rda: null, ul: null, section: "carotenoids", group: null },

  // Minerals — IOM DRI for adult males (19-50)
  { id: NID.CALCIUM, name: "Calcium", unit: "mg", rda: 1000, ul: 2500, section: "minerals", group: "mineral" },
  { id: NID.IRON, name: "Iron", unit: "mg", rda: 8, ul: 45, section: "minerals", group: "mineral" },
  { id: NID.MAGNESIUM, name: "Magnesium", unit: "mg", rda: 400, ul: null, section: "minerals", group: "mineral" },
  { id: NID.PHOSPHORUS, name: "Phosphorus", unit: "mg", rda: 700, ul: 4000, section: "minerals", group: "mineral" },
  { id: NID.POTASSIUM, name: "Potassium", unit: "mg", rda: 3400, ul: null, section: "minerals", group: "mineral" },
  { id: NID.SODIUM, name: "Sodium", unit: "mg", rda: 1500, ul: 2300, section: "minerals", group: "mineral" },
  { id: NID.ZINC, name: "Zinc", unit: "mg", rda: 11, ul: 40, section: "minerals", group: "mineral" },
  { id: NID.COPPER, name: "Copper", unit: "mg", rda: 0.9, ul: 10, section: "minerals", group: "mineral" },
  { id: NID.MANGANESE, name: "Manganese", unit: "mg", rda: 2.3, ul: 11, section: "minerals", group: "mineral" },
  { id: NID.SELENIUM, name: "Selenium", unit: "mcg", rda: 55, ul: 400, section: "minerals", group: "mineral" },
  // Iodine: IOM DRI 150 mcg/day, UL 1100 mcg/day for adults.
  { id: NID.IODINE, name: "Iodine", unit: "mcg", rda: 150, ul: 1100, section: "minerals", group: "mineral" },

  // Other
  // Water: IOM AI 3.7 L/day for adult males (total from all sources).
  // Food-derived water only here — the Diary sidebar's top row uses
  // the separate water log.
  { id: NID.WATER, name: "Water in food", unit: "g", rda: 3700, ul: null, section: "other", group: null },
  // Alcohol: no positive RDA — Dietary Guidelines 2020-25 frame it
  // strictly as a ceiling (≤2 drinks ≈ 28 g ethanol for men).
  // UL-only means the row shows amount + unit and turns red when
  // exceeded, without a misleading "50% of target" bar.
  { id: NID.ALCOHOL, name: "Alcohol", unit: "g", rda: null, ul: 28, section: "other", group: null },
  // Caffeine: FDA 400 mg/day is a ceiling, not a recommendation.
  { id: NID.CAFFEINE, name: "Caffeine", unit: "mg", rda: null, ul: 400, section: "other", group: null },
  // Theobromine: no FDA / IOM guidance.
  { id: NID.THEOBROMINE, name: "Theobromine", unit: "mg", rda: null, ul: null, section: "other", group: null },
];

export const NUTRIENTS_BY_ID: Map<string, NutrientInfo> = new Map(
  NUTRIENTS.map((n) => [n.id, n]),
);

/** IDs of the five macro rows shown in the Diary sidebar (matches the
 *  TUI sidebar's "Macros" block — narrower than the Nutrients page
 *  summary, which also includes Total Fat and excludes Fiber/SatFat). */
export const SIDEBAR_MACROS: readonly string[] = [
  NID.PROTEIN,
  NID.CARBS,
  NID.FAT,
  NID.FIBER,
  NID.SATURATED_FAT,
] as const;

/** IDs for the Diary sidebar's bottom "Caffeine & Alcohol" block. */
export const SIDEBAR_CAFFEINE_ALCOHOL: readonly string[] = [
  NID.CAFFEINE,
  NID.ALCOHOL,
] as const;

// ── Aggregation ────────────────────────────────────────────────────

/** Contribution of a single food to a nutrient's daily total. Used
 *  by the hover tooltip to show "where did this nutrient come from
 *  today?" — matches the TUI's `nutrient_breakdown_by_food` query. */
export type NutrientContributor = {
  foodName: string;
  amount: number;
};

export type NutrientRow = {
  info: NutrientInfo;
  consumed: number;
  /** Present when some foods lack a value. A reported zero counts. */
  coverage?: { missing: number; total: number; examples: string[] };
  customTarget?: boolean;
  /** Percentage of RDA consumed, or null without a target or any
   *  reported value on a day with entries. */
  pct: number | null;
  /** True when a UL is defined for this nutrient and the consumed
   *  amount exceeds it. UIs render these rows in a warning color. */
  overUl: boolean;
  /** Foods contributing to this nutrient today, sorted descending by
   *  contribution. Empty when nothing was logged. The tooltip caps
   *  its own display length — we return the full list here so UI can
   *  decide how much to show. */
  breakdown: NutrientContributor[];
};

// Use the same daily energy budget as the diary, including the day's
// activities. A saved nutrient override still wins over the default.
export function saturatedFatGrams(budget?: number | null) {
  return budget != null && budget > 0 ? budget * 0.10 / 9 : null;
}

export function targetForDay(info: NutrientInfo, budget?: number | null) {
  if (info.id === NID.SATURATED_FAT) return saturatedFatGrams(budget);
  return info.id === NID.ENERGY && budget != null && budget > 0 ? budget : info.rda;
}

export function upperLimitForDay(info: NutrientInfo, budget?: number | null) {
  return info.id === NID.SATURATED_FAT ? saturatedFatGrams(budget) : info.ul;
}

/** Compute how much of each tracked nutrient has been consumed, given
 *  diary entries + their resolved catalog foods. Returns one row per
 *  `NUTRIENTS` entry, preserving order. `customRda` / `customUl`
 *  override the built-in defaults for any nutrient the user has
 *  tuned via the `nutrient_targets` diary table. */
export function dailyNutrientSummary(
  entries: Array<{ food_id: number; gram_weight: number }>,
  foods: Map<number, CatalogFood>,
  customRda?: Map<string, number>,
  customUl?: Map<string, number>,
  budget?: number | null,
  nutrients: readonly NutrientInfo[] = NUTRIENTS,
): NutrientRow[] {
  return nutrients.map((info) => {
    // Per-food contributions → aggregated by food name so multiple
    // entries of the same food collapse into one row, then sorted
    // highest-first.
    const perFood = new Map<string, number>();
    const examples = new Set<string>();
    let missing = 0;
    let consumed = 0;
    for (const entry of entries) {
      const food = foods.get(entry.food_id);
      if (!food || !Number.isFinite(food.nutrients[info.id])) {
        missing++;
        // The same foods may lack dozens of nutrients. Keep the
        // snapshot bounded while still explaining incomplete totals.
        if (food?.description && examples.size < 4) examples.add(food.description);
        continue;
      }
      const contrib = nutrientForEntry(food, info.id, entry.gram_weight);
      if (contrib <= 0) continue;
      consumed += contrib;
      const name = food.description ?? `Food #${entry.food_id}`;
      perFood.set(name, (perFood.get(name) ?? 0) + contrib);
    }
    const breakdown: NutrientContributor[] = [...perFood.entries()]
      .map(([foodName, amount]) => ({ foodName, amount }))
      .sort((a, b) => b.amount - a.amount);

    const rda = customRda?.get(info.id) ?? targetForDay(info, budget);
    const ul = customUl?.get(info.id) ?? upperLimitForDay(info, budget);
    const unknown = missing > 0 && missing === entries.length;
    const pct = !unknown && rda != null && rda > 0 ? (consumed / rda) * 100 : null;
    const overUl = ul != null && consumed > ul;
    return {
      info: { ...info, rda, ul },
      ...(missing && { coverage: { missing, total: entries.length, examples: [...examples] } }),
      ...((customRda?.has(info.id) || customUl?.has(info.id)) && { customTarget: true }),
      consumed,
      pct,
      overUl,
      breakdown,
    };
  });
}

// ── Trends — per-day nutrient series ───────────────────────────────

/** One date in the trend output — value=0 for days with no contributing
 *  entries so the chart x-axis stays continuous. Mirrors the shared
 *  Kotlin `TrendPoint` (commonMain `Nutrients.kt`). */
export type TrendPoint = { date: string; value: number };

/** Diary-entry shape the trend math actually needs. Same shape the
 *  Kotlin shared module uses (`TrendDiaryEntry`) so the algorithm
 *  stays in lockstep across surfaces. */
export type TrendDiaryEntry = {
  date: string;
  food_id: number;
  gram_weight: number;
};

/**
 * Per-day total of [nutrientId] over the inclusive range
 * [fromDate..toDate]. Each entry's contribution is
 * `food.nutrients[nutrientId] * (gram_weight / 100)` summed by date.
 *
 * Missing dates fill with 0 so the chart x-axis is continuous (the
 * TUI does the same in `fill_date_gaps`). [fromDate] / [toDate] are
 * ISO `yyyy-MM-dd` — pure string arithmetic via Date so we avoid
 * timezone-sensitive code on the chart layer.
 *
 * Mirror of `dailyNutrientTrend` in
 * `shared/.../nutrients/Nutrients.kt`. The Kotlin tests own the spec;
 * the web tests here verify byte-for-byte agreement on a fixture.
 */
export function dailyNutrientTrend(
  entries: TrendDiaryEntry[],
  foods: ReadonlyMap<number, Pick<CatalogFood, "nutrients">>,
  nutrientId: string,
  fromDate: string,
  toDate: string,
): TrendPoint[] {
  const perDate = new Map<string, number>();
  for (const entry of entries) {
    if (entry.date < fromDate || entry.date > toDate) continue;
    const food = foods.get(entry.food_id);
    if (!food) continue;
    const contrib = nutrientForEntry(food, nutrientId, entry.gram_weight);
    if (contrib === 0) continue;
    perDate.set(entry.date, (perDate.get(entry.date) ?? 0) + contrib);
  }
  return enumerateDates(fromDate, toDate).map((date) => ({
    date,
    value: perDate.get(date) ?? 0,
  }));
}

/** Inclusive ISO date sequence from [fromDate] to [toDate]. UTC math
 *  so DST / timezone shifts don't off-by-one the result. */
export function enumerateDates(fromDate: string, toDate: string): string[] {
  const from = new Date(`${fromDate}T00:00:00Z`);
  const to = new Date(`${toDate}T00:00:00Z`);
  if (Number.isNaN(from.getTime()) || Number.isNaN(to.getTime())) return [];
  if (to < from) return [];
  const out: string[] = [];
  const cursor = new Date(from);
  while (cursor <= to) {
    out.push(cursor.toISOString().slice(0, 10));
    cursor.setUTCDate(cursor.getUTCDate() + 1);
  }
  return out;
}

// ── Legacy re-exports (for the existing target editor) ─────────────

/** Flat list of all nutrients the editor considers. The target editor
 *  filters by `group` so non-editable rows (amino acids, breakdowns,
 *  carotenoids, etc.) are automatically excluded. */
export const NUTRIENT_RDA: NutrientInfo[] = NUTRIENTS;
