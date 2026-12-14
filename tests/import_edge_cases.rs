//! Parser robustness — edge cases that the happy-path / fixture
//! tests don't reach. None of these go through SQLite; they
//! construct in-memory CSV strings and verify the parsers handle
//! malformed / extreme input without panicking.

use std::collections::HashMap;

use nutriterm::import_csv::{cronometer, detect_source, loseit, mfp, ImportSource};

fn one(name: &str, content: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    m.insert(name.to_string(), content.to_string());
    m
}

// ── Empty / header-only CSVs ────────────────────────────────────────

#[test]
fn cronometer_header_only_food_recipe_returns_no_rows() {
    let csv = "Day,Food Name,Amount,Energy (kcal),Category\n";
    let parsed = cronometer::parse(one("Cronometer_Food_Recipe_Export.csv", csv));
    assert_eq!(parsed.diary_entries.len(), 0);
    assert_eq!(parsed.custom_foods.len(), 0);
    assert_eq!(parsed.daily_meals.len(), 0);
}

#[test]
fn mfp_header_only_nutrition_returns_no_rows() {
    let csv = "Date,Meal,Calories,Protein (g)\n";
    let parsed = mfp::parse(one("Nutrition-Summary.csv", csv));
    assert_eq!(parsed.diary_entries.len(), 0);
    assert_eq!(parsed.custom_foods.len(), 0);
}

#[test]
fn loseit_header_only_food_logs_returns_no_rows() {
    let csv = "Date,Name,Icon,Meal,Quantity,Units,Calories,Deleted\n";
    let parsed = loseit::parse(one("food-logs.csv", csv));
    assert_eq!(parsed.diary_entries.len(), 0);
}

#[test]
fn empty_string_input_doesnt_panic() {
    // Truly empty file (no header, no rows).
    let parsed = cronometer::parse(one("Cronometer_Food_Recipe_Export.csv", ""));
    assert_eq!(parsed.diary_entries.len(), 0);
}

// ── Malformed rows skipped, valid rows kept ─────────────────────────

#[test]
fn cronometer_food_recipe_skips_rows_missing_required_fields() {
    let csv = "\
Day,Food Name,Amount,Energy (kcal),Category
2025-01-01,\"Apple\",\"1.0 medium\",95,Fruits
,\"Banana\",\"1.0 medium\",100,Fruits
2025-01-01,,\"1.0\",,
2025-01-02,\"Orange\",,100,Fruits
2025-01-03,\"Mango\",\"1.0 each\",110,Fruits
";
    let parsed = cronometer::parse(one("Cronometer_Food_Recipe_Export.csv", csv));
    // 5 rows in CSV; only Apple + Mango have complete (date, name, amount).
    assert_eq!(parsed.diary_entries.len(), 2);
}

#[test]
fn loseit_skips_deleted_and_invalid_dates() {
    let csv = "\
Date,Name,Icon,Meal,Quantity,Units,Calories,Deleted,Fat (g),Protein (g),Carbohydrates (g),Saturated Fat (g),Sugars (g),Fiber (g),Cholesterol (mg),Sodium (mg)
05/06/2026,\"Good\",X,Lunch,1.0,Each,100,0,0,0,0,0,0,0,0,0
05/06/2026,\"Tombstoned\",X,Lunch,1.0,Each,100,1,0,0,0,0,0,0,0,0
05/06/2026,\"AlsoDeleted\",X,Lunch,1.0,Each,100,true,0,0,0,0,0,0,0,0
not-a-date,\"BadDate\",X,Lunch,1.0,Each,100,0,0,0,0,0,0,0,0,0
13/45/2026,\"BadComponents\",X,Lunch,1.0,Each,100,0,0,0,0,0,0,0,0,0
";
    let parsed = loseit::parse(one("food-logs.csv", csv));
    // Tombstoned rows skipped; bad dates skipped; only 'Good' + the
    // out-of-range '13/45/2026' (which our parser still formats as
    // "2026-13-45") survive — that's a real-world choice: we trust
    // the source date format and let downstream catch absurdities.
    let names: Vec<&str> = parsed
        .custom_foods
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert!(names.contains(&"Good"));
    assert!(!names.contains(&"Tombstoned"));
    assert!(!names.contains(&"AlsoDeleted"));
    assert!(!names.contains(&"BadDate")); // 'not-a-date' has no '/' → None
}

#[test]
fn loseit_non_ascii_date_is_skipped_not_a_panic() {
    // ISO-shaped dates whose 10th byte lands inside a multi-byte
    // character used to panic on the byte slice.
    let csv = "\
Date,Name,Icon,Meal,Quantity,Units,Calories,Deleted,Fat (g),Protein (g),Carbohydrates (g),Saturated Fat (g),Sugars (g),Fiber (g),Cholesterol (mg),Sodium (mg)
2026-05-0\u{e9}x,\"Accent\",X,Lunch,1.0,Each,100,0,0,0,0,0,0,0,0,0
2026-05-\u{65e5},\"Wide\",X,Lunch,1.0,Each,100,0,0,0,0,0,0,0,0,0
2026-05-06,\"Good\",X,Lunch,1.0,Each,100,0,0,0,0,0,0,0,0,0
";
    for file in [
        "food-logs.csv",
        "weights.csv",
        "exercise-logs.csv",
        "notes.csv",
    ] {
        let _ = loseit::parse(one(file, csv));
    }
    let parsed = loseit::parse(one("food-logs.csv", csv));
    let dates: Vec<&str> = parsed
        .diary_entries
        .iter()
        .map(|e| e.date.as_str())
        .collect();
    assert_eq!(dates, vec!["2026-05-06"]);
}

#[test]
fn loseit_strips_thousands_separator_in_calorie_columns() {
    let csv = "\
Date,Name,Icon,Meal,Quantity,Units,Calories,Deleted,Fat (g),Protein (g),Carbohydrates (g),Saturated Fat (g),Sugars (g),Fiber (g),Cholesterol (mg),Sodium (mg)
05/06/2026,\"Big\",X,Lunch,1.0,Each,\"1,234,567\",0,0,0,0,0,0,0,0,\"99,999\"
";
    let parsed = loseit::parse(one("food-logs.csv", csv));
    let food = &parsed.custom_foods[0];
    assert_eq!(food.nutrients.get("1008"), Some(&1234567.0));
    assert_eq!(food.nutrients.get("1093"), Some(&99999.0));
}

#[test]
fn cronometer_biometric_warns_for_each_unsupported_metric() {
    let csv = "\
Day,Metric,Unit,Amount
2026-01-01,\"Heart Rate\",bpm,72
2026-01-01,\"Respiration Rate\",brpm,16
2026-01-02,\"Blood Pressure Systolic\",mmHg,120
2026-01-02,\"Weight\",lbs,180
";
    let parsed = cronometer::parse(one("Cronometer_Biometric_Export.csv", csv));
    assert_eq!(parsed.warnings.len(), 3);
    assert_eq!(parsed.weight_log.len(), 1); // only the Weight row
    assert_eq!(parsed.body_fat_log.len(), 0);
}

#[test]
fn cronometer_food_name_with_quoted_comma_round_trips_intact() {
    // Cronometer real-world example: \"GNC, Vitamin C, 1000mg\"
    let csv = "\
Day,Food Name,Amount,Energy (kcal),Category
2025-05-09,\"Brand, With, Commas\",\"1.00 caplet\",100,Supplements
";
    let parsed = cronometer::parse(one("Cronometer_Food_Recipe_Export.csv", csv));
    assert_eq!(parsed.custom_foods.len(), 1);
    assert_eq!(parsed.custom_foods[0].name, "Brand, With, Commas");
}

#[test]
fn mfp_nutrition_handles_embedded_newline_in_quoted_note() {
    // The user's real MFP export had Note cells containing a newline,
    // which CSV libraries should treat as a single field.
    let csv = "\
Date,Meal,Calories,Fat (g),Protein (g),Note
2026-05-04,Lunch,500,20,30,\"first line
second line\"
2026-05-05,Dinner,400,15,20,plain
";
    let parsed = mfp::parse(one("Nutrition-Summary.csv", csv));
    assert_eq!(parsed.diary_entries.len(), 2);
    let lunch = parsed
        .custom_foods
        .iter()
        .find(|f| f.external_id.contains("Lunch"))
        .unwrap();
    assert_eq!(lunch.comments.as_deref(), Some("first line\nsecond line"));
}

#[test]
fn mfp_nutrition_skips_rows_with_blank_meal() {
    let csv = "\
Date,Meal,Calories,Protein (g)
2026-05-04,Lunch,500,30
2026-05-04,,400,20
2026-05-05,Dinner,300,15
";
    let parsed = mfp::parse(one("Nutrition-Summary.csv", csv));
    assert_eq!(parsed.diary_entries.len(), 2); // blank-meal row dropped
}

// ── Files-skipped routing for unknown filenames ─────────────────────

#[test]
fn cronometer_unknown_filename_records_as_skipped() {
    let parsed = cronometer::parse(one("totally-random.csv", "a,b\n1,2"));
    let files: Vec<&str> = parsed
        .files_skipped
        .iter()
        .map(|s| s.file.as_str())
        .collect();
    assert!(files.contains(&"totally-random.csv"));
}

// ── Source detection — mixed bundles + case-insensitivity ───────────

#[test]
fn detect_source_picks_majority_when_filenames_mixed() {
    // 3 cronometer-shaped + 1 loseit-shaped → cronometer wins.
    let names = vec![
        "Cronometer_Food_Recipe_Export.csv".into(),
        "Cronometer_Biometric_Export.csv".into(),
        "Cronometer_Exercise_Export.csv".into(),
        "food-logs.csv".into(),
    ];
    assert_eq!(detect_source(&names), Some(ImportSource::Cronometer));
}

#[test]
fn detect_source_picks_loseit_when_it_outnumbers_mfp() {
    let names = vec![
        "food-logs.csv".into(),
        "weights.csv".into(),
        "exercise-logs.csv".into(),
        "Nutrition-Summary.csv".into(),
    ];
    assert_eq!(detect_source(&names), Some(ImportSource::Loseit));
}

#[test]
fn detect_source_loseit_filenames_are_case_insensitive() {
    let names = vec!["FOOD-LOGS.CSV".to_string(), "Weights.csv".to_string()];
    assert_eq!(detect_source(&names), Some(ImportSource::Loseit));
}

// ── Cronometer Daily_Nutrition is skipped, even when alone ──────────

#[test]
fn cronometer_only_daily_nutrition_yields_no_data_but_marks_skip() {
    let csv = "Date,Energy (kcal),Completed\n2025-05-09,1781.09,false\n";
    let parsed = cronometer::parse(one("Cronometer_Daily_Nutrition_Export.csv", csv));
    assert_eq!(parsed.diary_entries.len(), 0);
    assert_eq!(parsed.files_skipped.len(), 1);
    assert_eq!(parsed.files_skipped[0].reason, "computed_locally");
}

// ── Header schema drift detection ───────────────────────────────────

#[test]
fn cronometer_food_recipe_skipped_when_required_column_renamed() {
    // 'Day' renamed to 'Date' (a plausible future Cronometer change).
    let csv = "\
Date,Food Name,Amount,Energy (kcal),Category
2025-05-09,\"Apple\",\"1.0 medium\",95,Fruits
";
    let parsed = cronometer::parse(one("Cronometer_Food_Recipe_Export.csv", csv));
    assert_eq!(
        parsed.diary_entries.len(),
        0,
        "rejected file imports zero rows"
    );
    assert_eq!(parsed.files_processed.len(), 0);
    let skip = parsed
        .files_skipped
        .iter()
        .find(|s| s.file.contains("Food_Recipe"))
        .expect("file should be in files_skipped");
    assert_eq!(skip.reason, "schema_mismatch");
    let warn = parsed
        .warnings
        .iter()
        .find(|w| w.file.contains("Food_Recipe"))
        .expect("schema warning should fire");
    assert_eq!(warn.row, 0); // header-level
    assert!(warn.message.contains("Day"));
    assert!(warn.message.contains("format may have changed"));
}

#[test]
fn cronometer_unrecognized_columns_recorded_without_blocking_parse() {
    let csv = "\
Day,Food Name,Amount,Energy (kcal),Category,NewVitamin (mg),AnotherNew (ug)
2025-05-09,\"Apple\",\"1.0 medium\",95,Fruits,1.5,2.5
";
    let parsed = cronometer::parse(one("Cronometer_Food_Recipe_Export.csv", csv));
    assert_eq!(parsed.diary_entries.len(), 1);
    assert_eq!(parsed.unknown_headers.len(), 1);
    let entry = &parsed.unknown_headers[0];
    assert!(entry.file.contains("Food_Recipe"));
    assert_eq!(entry.headers, vec!["AnotherNew (ug)", "NewVitamin (mg)"]);
}

#[test]
fn one_bad_file_doesnt_block_other_files_in_the_bundle() {
    let recipe = "\
Day,Food Name,Energy (kcal)
2025-05-09,\"Apple\",95
"; // Missing 'Amount' (required)
    let notes = "\
Day,Note
2025-06-22,\"450cals running\"
";
    let mut files = HashMap::new();
    files.insert(
        "Cronometer_Food_Recipe_Export.csv".to_string(),
        recipe.to_string(),
    );
    files.insert("Cronometer_Notes_Export.csv".to_string(), notes.to_string());
    let parsed = cronometer::parse(files);
    assert_eq!(parsed.daily_notes.len(), 1, "Notes still got through");
    let recipe_skip = parsed
        .files_skipped
        .iter()
        .find(|s| s.file.contains("Food_Recipe"))
        .unwrap();
    assert_eq!(recipe_skip.reason, "schema_mismatch");
}

#[test]
fn mfp_skipped_when_calories_column_missing() {
    let csv = "Date,Meal,Protein (g),Note\n2026-05-04,Lunch,30,first\n";
    let parsed = mfp::parse(one("Nutrition-Summary.csv", csv));
    assert_eq!(parsed.diary_entries.len(), 0);
    assert_eq!(parsed.files_skipped[0].reason, "schema_mismatch");
    assert!(parsed.warnings[0].message.contains("Calories"));
}

#[test]
fn loseit_skipped_when_meal_column_missing() {
    let csv = "\
Date,Name,Icon,Quantity,Units,Calories,Deleted
05/06/2026,\"Apple\",X,1.0,Each,95,0
";
    let parsed = loseit::parse(one("food-logs.csv", csv));
    assert_eq!(parsed.diary_entries.len(), 0);
    assert_eq!(parsed.files_skipped[0].reason, "schema_mismatch");
    assert!(parsed.warnings[0].message.contains("Meal"));
}

// ── Output is canonically sorted regardless of input order ──────────

#[test]
fn output_arrays_are_sorted_by_external_id() {
    let csv = "\
Day,Food Name,Amount,Energy (kcal),Category
2025-12-31,\"Z Last\",\"1\",100,X
2025-01-01,\"A First\",\"1\",100,X
2025-06-15,\"M Middle\",\"1\",100,X
";
    let parsed = cronometer::parse(one("Cronometer_Food_Recipe_Export.csv", csv));
    let ids: Vec<&str> = parsed
        .diary_entries
        .iter()
        .map(|e| e.external_id.as_str())
        .collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted);
}
