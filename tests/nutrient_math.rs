//! Layer-1 nutrient-math regression test.
//!
//! Pins down `daily_macro_totals` / `daily_nutrient_totals` arithmetic
//! against fixed `(food, gram_weight)` inputs. Catches drift in the SQL
//! aggregations independent of the USDA dataset or any food matching.
//!
//! Layer 2 (`cronometer_comparison.rs`) compares against a real-world
//! tracker — but if that test diverges, this one tells us whether the
//! root cause is our math or the food/database mapping.
//!
//! Hand-computed expectations are documented inline so a reviewer can
//! verify the assertions without re-running the math.

use chrono::NaiveDate;
use nutriterm::db::Database;
use nutriterm::nutrition::{
    CARBOHYDRATE, ENERGY_KCAL, FIBER, PROTEIN, SATURATED_FAT, SUGAR, TOTAL_FAT,
};
use rusqlite::params;

/// Per-100g nutrient profile. Hand-picked round numbers so totals are
/// trivial to verify by inspection.
struct Food {
    id: i64,
    description: &'static str,
    /// (nutrient_id, amount_per_100g)
    nutrients: &'static [(i64, f64)],
}

/// Three foods that together exercise every macro the test asserts.
const FOODS: &[Food] = &[
    Food {
        id: 1,
        description: "Test Chicken",
        // 165 kcal, 31g P, 0g C, 3.6g F, 0g fiber, 0g sugar, 1.0g satfat per 100g
        nutrients: &[
            (ENERGY_KCAL, 165.0),
            (PROTEIN, 31.0),
            (CARBOHYDRATE, 0.0),
            (TOTAL_FAT, 3.6),
            (FIBER, 0.0),
            (SUGAR, 0.0),
            (SATURATED_FAT, 1.0),
        ],
    },
    Food {
        id: 2,
        description: "Test Rice",
        // 130 kcal, 2.7g P, 28g C, 0.3g F, 0.4g fiber, 0.1g sugar, 0.1g satfat per 100g
        nutrients: &[
            (ENERGY_KCAL, 130.0),
            (PROTEIN, 2.7),
            (CARBOHYDRATE, 28.0),
            (TOTAL_FAT, 0.3),
            (FIBER, 0.4),
            (SUGAR, 0.1),
            (SATURATED_FAT, 0.1),
        ],
    },
    Food {
        id: 3,
        description: "Test Apple",
        // 52 kcal, 0.3g P, 14g C, 0.2g F, 2.4g fiber, 10g sugar, 0g satfat per 100g
        nutrients: &[
            (ENERGY_KCAL, 52.0),
            (PROTEIN, 0.3),
            (CARBOHYDRATE, 14.0),
            (TOTAL_FAT, 0.2),
            (FIBER, 2.4),
            (SUGAR, 10.0),
            (SATURATED_FAT, 0.0),
        ],
    },
];

fn seed(db: &Database) {
    let conn = db.conn();
    // The seven nutrient rows the test references. display_order is
    // arbitrary but must satisfy any NOT NULL constraints.
    let nutrients: &[(i64, &str, &str)] = &[
        (ENERGY_KCAL, "Energy", "KCAL"),
        (PROTEIN, "Protein", "G"),
        (CARBOHYDRATE, "Carbohydrate", "G"),
        (TOTAL_FAT, "Total lipid (fat)", "G"),
        (FIBER, "Fiber", "G"),
        (SUGAR, "Sugars", "G"),
        (SATURATED_FAT, "Saturated fat", "G"),
    ];
    for (id, name, unit) in nutrients {
        conn.execute(
            "INSERT INTO nutrients (id, name, unit, display_order) VALUES (?1, ?2, ?3, ?1)",
            params![id, name, unit],
        )
        .unwrap();
    }
    for f in FOODS {
        conn.execute(
            "INSERT INTO foods (id, description, is_custom, is_recipe) VALUES (?1, ?2, 0, 0)",
            params![f.id, f.description],
        )
        .unwrap();
        for (nid, amt) in f.nutrients {
            conn.execute(
                "INSERT INTO food_nutrients (food_id, nutrient_id, amount) VALUES (?1, ?2, ?3)",
                params![f.id, nid, amt],
            )
            .unwrap();
        }
    }
}

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 1, 15).unwrap()
}

/// Multi-food, multi-meal aggregation with fractional grams.
///
/// Plate:
///   Lunch  : 200 g chicken (food 1) + 150 g rice (food 2)
///   Snack  :  82.5 g apple (food 3)
///
/// Expected totals (sum of `amount_per_100g * grams / 100`):
///   kcal      = 165*2.0 + 130*1.5 + 52*0.825   =  330 + 195 + 42.9   = 567.9
///   protein   =  31*2.0 + 2.7*1.5 + 0.3*0.825  =   62 + 4.05 + 0.2475 =  66.2975
///   carbs     =   0*2.0 +  28*1.5 +  14*0.825  =    0 +   42 + 11.55 =  53.55
///   fat       = 3.6*2.0 + 0.3*1.5 + 0.2*0.825  =  7.2 + 0.45 + 0.165 =   7.815
///   fiber     =   0     + 0.4*1.5 + 2.4*0.825  =    0 +  0.6 +  1.98 =   2.58
///   sugar     =   0     + 0.1*1.5 +  10*0.825  =    0 + 0.15 +  8.25 =   8.4
///   satfat    = 1.0*2.0 + 0.1*1.5 +   0        =    2 + 0.15 +   0   =   2.15
#[test]
fn macro_totals_aggregate_across_meals_and_fractional_grams() {
    let db = Database::open_in_memory().unwrap();
    seed(&db);

    db.add_diary_entry(day(), "Lunch", 1, 2.0, Some("200g"), 200.0)
        .unwrap();
    db.add_diary_entry(day(), "Lunch", 2, 1.5, Some("150g"), 150.0)
        .unwrap();
    db.add_diary_entry(day(), "Snack", 3, 0.825, Some("82.5g"), 82.5)
        .unwrap();

    let totals = db.daily_macro_totals(day()).unwrap();
    assert_close(totals.calories, 567.9, "calories");
    assert_close(totals.protein, 66.2975, "protein");
    assert_close(totals.carbs, 53.55, "carbs");
    assert_close(totals.fat, 7.815, "fat");
    assert_close(totals.fiber, 2.58, "fiber");
    assert_close(totals.sugar, 8.4, "sugar");
    assert_close(totals.saturated_fat, 2.15, "saturated_fat");
}

/// `daily_nutrient_totals` (the dashboard query) and `daily_macro_totals`
/// (the summary bar) compute against the same source rows — they must
/// agree to the floating-point byte for every nutrient.
#[test]
fn nutrient_totals_match_macro_totals() {
    let db = Database::open_in_memory().unwrap();
    seed(&db);
    db.add_diary_entry(day(), "Lunch", 1, 2.0, Some("200g"), 200.0)
        .unwrap();
    db.add_diary_entry(day(), "Lunch", 2, 1.5, Some("150g"), 150.0)
        .unwrap();
    db.add_diary_entry(day(), "Snack", 3, 0.825, Some("82.5g"), 82.5)
        .unwrap();

    let macros = db.daily_macro_totals(day()).unwrap();
    let dash = db.daily_nutrient_totals(day()).unwrap();

    let pick = |id: i64| -> f64 { dash.iter().find(|n| n.nutrient_id == id).unwrap().amount };
    assert_close(pick(ENERGY_KCAL), macros.calories, "kcal cross-check");
    assert_close(pick(PROTEIN), macros.protein, "protein cross-check");
    assert_close(pick(CARBOHYDRATE), macros.carbs, "carbs cross-check");
    assert_close(pick(TOTAL_FAT), macros.fat, "fat cross-check");
    assert_close(pick(FIBER), macros.fiber, "fiber cross-check");
    assert_close(pick(SUGAR), macros.sugar, "sugar cross-check");
    assert_close(
        pick(SATURATED_FAT),
        macros.saturated_fat,
        "satfat cross-check",
    );
}

#[test]
fn soft_deleted_entries_excluded_from_totals() {
    let db = Database::open_in_memory().unwrap();
    seed(&db);
    let keep = db
        .add_diary_entry(day(), "Lunch", 1, 1.0, Some("100g"), 100.0)
        .unwrap();
    let nuke = db
        .add_diary_entry(day(), "Lunch", 2, 1.0, Some("100g"), 100.0)
        .unwrap();

    db.delete_diary_entry(nuke).unwrap();

    let totals = db.daily_macro_totals(day()).unwrap();
    // Only the chicken row should contribute: 165 kcal / 31 P / 0 C / 3.6 F.
    assert_close(totals.calories, 165.0, "calories after delete");
    assert_close(totals.protein, 31.0, "protein after delete");
    assert_close(totals.carbs, 0.0, "carbs after delete");
    assert_close(totals.fat, 3.6, "fat after delete");

    // Keep-row sanity: it's still listed.
    let entries = db.get_diary_entries(day()).unwrap();
    assert_eq!(entries.len(), 1, "deleted entry should be hidden");
    assert_eq!(entries[0].id, keep);
}

/// Empty day returns zero macros and an empty nutrient list — not an
/// error, and not NaN.
#[test]
fn empty_day_returns_zeroes_not_errors() {
    let db = Database::open_in_memory().unwrap();
    seed(&db);
    let totals = db.daily_macro_totals(day()).unwrap();
    assert_eq!(totals.calories, 0.0);
    assert_eq!(totals.protein, 0.0);
    assert_eq!(totals.carbs, 0.0);
    assert_eq!(totals.fat, 0.0);
    assert!(db.daily_nutrient_totals(day()).unwrap().is_empty());
}

/// Tolerance ~1e-6 (well below floating-point noise but tight enough to
/// catch any wrong-formula regression — e.g. dividing by 1000 instead of 100).
#[track_caller]
fn assert_close(actual: f64, expected: f64, label: &str) {
    let diff = (actual - expected).abs();
    assert!(
        diff < 1e-6,
        "{label}: expected {expected}, got {actual} (diff {diff})"
    );
}
