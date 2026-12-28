//! Synthetic files only. The corresponding exporter schemas are in docs/import.md.
use nutriterm::db::Database;
use nutriterm::import_csv::{
    detect_export, parse_import,
    persist::{persist_import, run_import, undo_import, ImportMode},
    ImportSource::{self, *},
    ParsedImport,
};
use std::collections::HashMap;
use std::process::Command;

fn parse(source: ImportSource, files: &[(&str, &str)]) -> ParsedImport {
    let files: HashMap<_, _> = files
        .iter()
        .map(|(name, csv)| (name.to_string(), csv.to_string()))
        .collect();
    if source != Csv || files.contains_key("columns.csv") {
        assert_eq!(detect_export(&files), Some(source));
    }
    parse_import(source, files)
}

const INTAKES: &str = "id,date_time,type,amount,unit,meal_name,meal_source,kcal_per_100g,protein_per_100g,sodium_per_100g,vitamin_a_per_100g,meal_data_version,meal_serving_quantity,meal_serving_unit
a,2026-05-11T02:30:00.000,breakfast,50,g,Oats,off,400,10,0.12,0.0001,,,
b,2026-05-11T03:30:00+05:00,snack,50,serving,Fruit,off,80,,120,100,1,25,g";
const ACTIVITY: &str = "id,date,duration,burned_kcal,activity_code,specific_activity,type
a,2026-05-11T02:00:00.000,40,200,1234,Walk,running";
const BOUNDARY: &str = "day_start_offset_minutes\n240";
const SPARK: &str =
    "Date,Meal,Food,Brand,Quantity,Unit,Calories (kJ),Protein (g),Carbs (g),Fat (g),Vitamin A (μg)
\"Feb 03, 2026\",Lunch,\"Bread, pita\",Brand,50,g,418,2,18,2,50
\"Feb 03, 2026\",Total,,,,,418,2,18,2,50";
const EXERCISE: &str =
    "Date,Exercise Name,Duration (minutes),Calories Burned (kcal),Sets,Reps,Weight (kg)
\"Feb 03, 2026\",Curl,30,102,3,6,12";
const OPEN: &str = "date,recordedAt,id,name,source,amount,unit,calories,proteinG,netCarbsG,carbsG,vitaminB12Mcg,note
2026-05-10,2026-05-10T21:30:00Z,abc,Pears,custom,2,each,160,0.9,18,25,2.4,Test";
const YAZ: &str = "date,daytime,product_id,product_name,amount,serving,energy,carb,protein,fat
2026-05-10,dinner,r1,Soup,2,portion,160,19,12,4
2026-05-10,dinner,r1,Soup,2,portion,160,19,12,4";

#[test]
fn cronometer_short_filenames_keep_unreported_nutrients_unknown() {
    let entries =
        "Day,Time,Group,Food Name,Amount,Category\n2026-05-10,8:12 AM,Lunch,Pita,1 slice,Bread";
    let parsed = parse(
        Cronometer,
        &[
            ("servings.csv", entries),
            (
                "dailysummary.csv",
                "Date,Group,Energy (kcal)\n2026-05-10,Total,200",
            ),
        ],
    );
    assert_eq!(parsed.files_skipped.len(), 1);
    assert!(parsed
        .warnings
        .iter()
        .any(|w| w.message.contains("No nutrient columns")));
    assert_eq!(parsed.custom_foods.len(), 1);
    assert!(parsed.custom_foods[0].nutrients.is_empty());
    let mut db = Database::open_in_memory().unwrap();
    persist_import(&mut db, Cronometer, ImportMode::Skip, &parsed).unwrap();
    let day = "2026-05-10".parse().unwrap();
    let entry = &db.get_diary_entries(day).unwrap()[0];
    assert_eq!(entry.calories, None);
    assert_eq!(entry.serving_unit.as_deref(), Some("1 slice"));
}

#[test]
fn open_nutri_tracker_handles_day_boundary_portions_and_legacy_units() {
    let parsed = parse(
        OpenNutriTracker,
        &[
            ("user_intake.csv", INTAKES),
            ("user_activity.csv", ACTIVITY),
            ("tracked_day_boundary.csv", BOUNDARY),
            (
                "user_tracked_day.csv",
                "day,calories_tracked\n2026-05-10,240",
            ),
        ],
    );
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(parsed.files_skipped.len(), 1);
    for f in &parsed.custom_foods {
        assert_eq!(f.nutrients["1093"], 120.0);
        assert_eq!(f.nutrients["1106"], 100.0);
    }
    let mut db = Database::open_in_memory().unwrap();
    let day = "2026-05-10".parse().unwrap();
    let import =
        |db: &mut Database| persist_import(db, parsed.source, ImportMode::Skip, &parsed).unwrap();
    let batch = import(&mut db);
    assert_eq!(batch.counts.diary_entries, 2);
    let entries = db.get_diary_entries(day).unwrap();
    assert_eq!(entries[0].calories, Some(200.0));
    assert_eq!(entries[0].protein, Some(5.0));
    assert_eq!(entries[1].calories, Some(40.0));
    assert_eq!(entries[1].protein, None);
    assert_eq!(entries[1].gram_weight, 50.0);
    assert_eq!(entries[1].meal, "Snacks");
    assert_eq!(db.daily_activities(day)[0].duration_minutes, Some(40));
    let repeated = import(&mut db);
    assert_eq!(repeated.counts.diary_entries, 0);
    assert_eq!(repeated.counts.activity_entries, 0);
    undo_import(&mut db, &batch.batch_id).unwrap();
    assert!(db.get_diary_entries(day).unwrap().is_empty());
    assert!(db.daily_activities(day).is_empty());
    let again = import(&mut db);
    assert_eq!(again.counts.diary_entries, 2);
    assert_eq!(again.counts.activity_entries, 1);
}

#[test]
fn open_nutri_tracker_amount_is_already_in_base_units() {
    let entries = INTAKES
        .replace("50,g,Oats", "130,ml,Juice")
        .replace("50,serving,Fruit", "28.35,oz,Fruit");
    let parsed = parse(OpenNutriTracker, &[("user_intake.csv", &entries)]);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(parsed.custom_foods[0].serving_description, "130 ml");
    assert_eq!(parsed.custom_foods[0].nutrients["1008"], 520.0);
    assert_eq!(parsed.custom_foods[1].serving_description, "100 g");
    assert_eq!(parsed.custom_foods[1].nutrients["1008"], 80.0);
    let mut db = Database::open_in_memory().unwrap();
    persist_import(&mut db, parsed.source, ImportMode::Skip, &parsed).unwrap();
    let entries = db.get_diary_entries("2026-05-11".parse().unwrap()).unwrap();
    assert_eq!(entries[0].serving_unit.as_deref(), Some("130 ml"));
    assert_eq!(entries[1].gram_weight, 28.35);
    assert!((entries[1].calories.unwrap() - 22.68).abs() < 1e-8);
    let mixed = entries_for_ambiguous_units();
    assert_eq!(mixed.custom_foods[0].serving_description, "50 units");
    assert_eq!(mixed.custom_foods[0].nutrients["1008"], 200.0);
    assert_eq!(mixed.custom_foods[1].serving_description, "50 ml");
    assert_eq!(mixed.custom_foods[1].nutrients["1008"], 40.0);
}

fn entries_for_ambiguous_units() -> ParsedImport {
    let source = INTAKES
        .replace("50,g,Oats", "50,g/ml,Oats")
        .replace("25,g", "25,ml");
    parse(OpenNutriTracker, &[("user_intake.csv", &source)])
}

#[test]
fn sparky_omits_rollups_and_exercise_weights() {
    let parsed = parse(SparkyFitness, &[("food.csv", SPARK), ("run.csv", EXERCISE)]);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(parsed.diary_entries.len(), 1);
    assert_eq!(parsed.activity_entries.len(), 1);
    assert!(parsed.weight_log.is_empty());
    let food = &parsed.custom_foods[0];
    assert_eq!(food.name, "Bread, pita (Brand)");
    assert_eq!(food.nutrients["1106"], 100.0);
    let mut db = Database::open_in_memory().unwrap();
    persist_import(&mut db, parsed.source, ImportMode::Skip, &parsed).unwrap();
    let day = "2026-02-03".parse().unwrap();
    let entry = &db.get_diary_entries(day).unwrap()[0];
    assert!((entry.calories.unwrap() - 418.0 / 4.184).abs() < 0.00001);
    assert_eq!(entry.gram_weight, 50.0);
    assert_eq!(db.daily_activities(day)[0].duration_minutes, Some(30));
}

/// The header and cells of a Body Measurements report, for one weight unit.
fn sparky_body(unit: &str, weight: &str) -> String {
    format!(
        "\"Date\",\"Weight ({unit})\",\"Neck (cm)\",\"Waist (cm)\",\"Hips (cm)\",\"Steps\",\"Height (cm)\",\"Body Fat %\"
\"Feb 03, 2026\",\"{weight}\",\"38.0\",\"80.5\",\"\",\"9120\",\"178.0\",\"18.2\"
\"Feb 04, 2026\",\"\",\"\",\"81.0\",\"\",\"4100\",\"\",\"\"
\"Feb 05, 2026\",\"\",\"\",\"\",\"\",\"\",\"\",\"18.0\""
    )
}

#[test]
fn sparky_measurements_bring_weight_and_body_fat_in_every_unit() {
    for (unit, weight, kg) in [
        ("kg", "71.4", 71.4),
        ("lbs", "157.5", 157.5 * 0.45359237),
        ("st_lbs", "11st 3.5lbs", 157.5 * 0.45359237),
        ("st_lbs", "12st 0lbs", 168.0 * 0.45359237),
    ] {
        let body = sparky_body(unit, weight);
        let parsed = parse(
            SparkyFitness,
            &[
                ("food.csv", SPARK),
                ("run.csv", EXERCISE),
                ("body - measurements.csv", &body),
            ],
        );
        assert!(parsed.errors.is_empty(), "{unit}: {:?}", parsed.errors);
        assert_eq!(parsed.files_processed.len(), 3);
        // The 12 kg curl isn't a body weight, nor is a day of only steps.
        assert_eq!(parsed.weight_log.len(), 1, "{unit}");
        assert_eq!(parsed.weight_log[0].date, "2026-02-03");
        // Pounds are stored to the nearest 10 g, as from every other app.
        assert!(
            (parsed.weight_log[0].weight_kg - kg).abs() < 0.0051,
            "{unit}"
        );
        let fat: Vec<_> = parsed
            .body_fat_log
            .iter()
            .map(|f| (f.date.as_str(), f.body_fat_pct))
            .collect();
        assert_eq!(fat, [("2026-02-03", 18.2), ("2026-02-05", 18.0)]);

        let mut db = Database::open_in_memory().unwrap();
        persist_import(&mut db, parsed.source, ImportMode::Skip, &parsed).unwrap();
        let day = "2026-02-03".parse().unwrap();
        assert!((db.get_weight(day).unwrap() - kg).abs() < 0.0051);
        assert_eq!(db.get_diary_entries(day).unwrap().len(), 1);
        let again = persist_import(&mut db, parsed.source, ImportMode::Skip, &parsed).unwrap();
        assert_eq!(again.counts.weight_log + again.counts.diary_entries, 0);
    }
    let bad = parse(
        SparkyFitness,
        &[("body.csv", &sparky_body("st_lbs", "71.4"))],
    );
    assert!(bad.errors[0].message.contains("11st"), "{:?}", bad.errors);
}

#[test]
fn another_report_in_the_folder_is_listed_and_does_not_stop_the_food() {
    const SLEEP: &str = "Date,Bedtime,Wake Time,Duration,Score,Weight (%)
\"Feb 03, 2026\",23:10,07:05,7h 55m,82,40";
    let cases = [
        (SparkyFitness, "food.csv", SPARK),
        (OpenNutriTracker, "user_intake.csv", INTAKES),
        (OpenCalory, "food.csv", OPEN),
        (Yazio, "consumed.csv", YAZ),
        (
            Cronometer,
            "servings.csv",
            "Day,Group,Food Name,Amount,Energy (kcal)\n2026-02-03,Lunch,Pita,50 g,120",
        ),
        (
            Mfp,
            "Nutrition-Summary-2026.csv",
            "Date,Meal,Calories\n2026-02-03,Lunch,120",
        ),
    ];
    for (source, name, food) in cases {
        // Sorted before and after the food file.
        let files = [("a-sleep.csv", SLEEP), (name, food), ("z.csv", "Sum\n1")];
        let parsed = parse(source, &files);
        assert!(parsed.errors.is_empty(), "{source:?}: {:?}", parsed.errors);
        let skipped: Vec<_> = parsed.files_skipped.iter().map(|s| &*s.file).collect();
        assert_eq!(skipped, ["a-sleep.csv", "z.csv"], "{source:?}");
        let mut db = Database::open_in_memory().unwrap();
        let saved = persist_import(&mut db, source, ImportMode::Skip, &parsed).unwrap();
        assert!(saved.counts.diary_entries > 0, "{source:?}");
    }
    // Nothing recognised, or only exercise, may mean a translated food diary.
    for files in [
        vec![("sleep.csv", SLEEP)],
        vec![("sleep.csv", SLEEP), ("run.csv", EXERCISE)],
    ] {
        let files = files
            .into_iter()
            .map(|(n, c)| (n.into(), c.into()))
            .collect();
        let parsed = parse_import(SparkyFitness, files);
        let mut db = Database::open_in_memory().unwrap();
        let error = persist_import(&mut db, SparkyFitness, ImportMode::Skip, &parsed).unwrap_err();
        assert!(error.to_string().starts_with("sleep.csv: "), "{error}");
    }
}

#[test]
fn open_calory_keeps_records_separate_from_totals_and_prevents_duplicate_ids() {
    let weights = "date,recordedAt,id,weightKg,weightLb,source,note\n2026-05-10,,a,65,143,manual,";
    let totals = "date,logsCount,calories,caloriesTarget\n2026-05-10,1,160,2000";
    let parsed = parse(
        OpenCalory,
        &[
            ("food.csv", OPEN),
            ("weights.csv", weights),
            ("days.csv", totals),
        ],
    );
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(parsed.files_skipped.len(), 1);
    assert_eq!(parsed.weight_log[0].weight_kg, 65.0);
    assert_eq!(parsed.custom_foods[0].nutrients["1178"], 2.4);
    assert_eq!(parsed.custom_foods[0].nutrients["1005"], 25.0);
    assert!(parsed.daily_notes.is_empty());
    let mut db = Database::open_in_memory().unwrap();
    persist_import(&mut db, parsed.source, ImportMode::Skip, &parsed).unwrap();
    let changed = parse(OpenCalory, &[("food.csv", &OPEN.replace("160", "170"))]);
    let repeat = persist_import(&mut db, parsed.source, ImportMode::Skip, &changed).unwrap();
    assert_eq!(repeat.differing_skipped, 1);
    assert_eq!(repeat.counts.diary_entries, 0);
    let duplicate = parse(OpenCalory, &[("food.csv", OPEN), ("extra.csv", OPEN)]);
    assert!(!duplicate.errors.is_empty());
}

#[test]
fn editable_imported_minutes_do_not_recalculate_calories() {
    use nutriterm::desktop::dispatch;
    use serde_json::json;
    let parsed = parse(SparkyFitness, &[("exercise.csv", EXERCISE)]);
    let mut db = Database::open_in_memory().unwrap();
    persist_import(&mut db, parsed.source, ImportMode::Skip, &parsed).unwrap();
    let day = "2026-02-03";
    for minutes in [30, 60, 0, 1441] {
        let original =
            dispatch(&db, "day", json!([day])).unwrap()["tables"]["activity_entries"][0].clone();
        assert_eq!(original["activity_catalog_id"], json!(null));
        let result = dispatch(
            &db,
            "updateActivity",
            json!([{
                "id": original["id"], "date":day, "previous":original,
                "name":"Evening curl", "kcal":original["kcal"], "duration_minutes":minutes,"included":true
            }]),
        );
        assert_eq!(result.is_ok(), matches!(minutes, 30 | 60), "{result:?}");
    }
    let updated = &db.daily_activities(day.parse().unwrap())[0];
    assert_eq!(updated.kcal, 102);
    assert_eq!(updated.duration_minutes, Some(60));
    assert_eq!(updated.name, "Evening curl");
}

#[test]
fn open_calory_multiple_weighins_use_latest_timestamp_even_out_of_order() {
    let rows = "date,recordedAt,id,weightKg,weightLb,source,note
2026-05-10,2026-05-10T10:30:00Z,a,65,143,manual,
2026-05-10,2026-05-10T13:30:00Z,b,64,141,manual,
2026-05-10,2026-05-10T14:00:00+03:00,c,66,145,manual,";
    let parsed = parse(OpenCalory, &[("weights.csv", rows)]);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(parsed.weight_log.len(), 1);
    assert_eq!(parsed.weight_log[0].weight_kg, 64.0);
    assert_eq!(parsed.warnings.len(), 2);
    let ambiguous = rows.replace("2026-05-10T13:30:00Z", "");
    assert!(!parse(OpenCalory, &[("weights.csv", &ambiguous)])
        .errors
        .is_empty());
}

#[test]
fn explicit_zero_may_be_a_placeholder_but_is_never_silently_erased() {
    for (source, input) in [
        (SparkyFitness, SPARK.replace("418,2,18", "418,0,18")),
        (OpenCalory, OPEN.replace("160,0.9", "160,0")),
    ] {
        let parsed = parse(source, &[("food.csv", &input)]);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        assert!(parsed.warnings.iter().any(|w| w.message.contains("zeros")));
        assert_eq!(parsed.custom_foods[0].nutrients["1003"], 0.0);
    }
}

#[test]
fn yazio_flags_lookup_failures_and_low_energy_but_keeps_measured_grams() {
    let rows = format!(
        "{YAZ}
2026-05-10,dinner,r3,,25,gram,,,,
2026-05-10,dinner,r4,Oats,150,gram,5.1,0.2,0.1,0.2
2026-05-10,dinner,r5,Bread,75,g,,,,"
    );
    let parsed = parse(Yazio, &[("consumed.csv", &rows)]);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    for (line, msg) in [
        (1, "Experimental"),
        (4, "Skipped"),
        (5, "Very low"),
        (6, "unknown"),
    ] {
        assert!(parsed
            .warnings
            .iter()
            .any(|w| w.row == line && w.message.contains(msg)));
    }
    let mut db = Database::open_in_memory().unwrap();
    persist_import(&mut db, parsed.source, ImportMode::Skip, &parsed).unwrap();
    let entries = db.get_diary_entries("2026-05-10".parse().unwrap()).unwrap();
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[2].gram_weight, 150.0);
    assert!((entries[2].calories.unwrap() - 5.1).abs() < 1e-8);
    assert_eq!(entries[3].gram_weight, 75.0);
    assert_eq!(entries[3].calories, None);
}

#[test]
fn yazio_preserves_each_logged_portion_and_multiplicity() {
    let parsed = parse(Yazio, &[("consumed.csv", YAZ)]);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(parsed.custom_foods.len(), 1);
    assert_eq!(parsed.diary_entries.len(), 2);
    let mut db = Database::open_in_memory().unwrap();
    let import =
        |db: &mut Database| persist_import(db, parsed.source, ImportMode::Skip, &parsed).unwrap();
    assert_eq!(import(&mut db).counts.diary_entries, 2);
    assert_eq!(import(&mut db).counts.diary_entries, 0);
    for entry in db.get_diary_entries("2026-05-10".parse().unwrap()).unwrap() {
        assert_eq!(entry.calories, Some(160.0));
        assert_eq!(entry.serving_unit.as_deref(), Some("2 portions"));
        assert_eq!(entry.meal, "Dinner");
    }
}

#[test]
fn custom_daily_totals_measurements_and_activities() {
    let records = parse(
        Csv,
        &[
            ("meals.csv", "date,daily_kcal,protein_g\n2026-03-04,1879,95"),
            (
                "activity.csv",
                "date,activity,burned_kcal,duration_min\n2026-03-04,Hike,120.8,30",
            ),
            (
                "journal.csv",
                "date,weight_lb,body_fat_pct,note\n2026-03-04,160,18,\"Walk, rain\"",
            ),
        ],
    );
    let mut db = Database::open_in_memory().unwrap();
    let day = "2026-03-04".parse().unwrap();
    let save = |db: &mut Database, mode| persist_import(db, records.source, mode, &records);
    assert!(save(&mut db, ImportMode::Replace).is_err());
    let saved = save(&mut db, ImportMode::Skip).unwrap();
    assert_eq!(db.get_note(day).as_deref(), Some("Walk, rain"));
    assert_eq!(db.get_weight(day), Some(72.57));
    assert_eq!(db.get_body_fat(day), Some(18.0));
    assert_eq!(db.daily_activities(day)[0].kcal, 121);
    assert_eq!(db.get_diary_entries(day).unwrap()[0].calories, Some(1879.0));
    let again = save(&mut db, ImportMode::Skip).unwrap();
    assert_eq!(again.counts.daily_notes, 0);
    undo_import(&mut db, &saved.batch_id).unwrap();
    assert_eq!(db.get_note(day), None);
}

#[test]
fn reject_ambiguous_or_incomplete_files_before_writing() {
    let mut db = Database::open_in_memory().unwrap();
    let good = "date,food,calories\n2026-02-03,Soup,80";
    for bad in [
        "date,food,calories\n02/03/2026,Lemon,12",
        "date,food,protein_g\n2026-02-03,Milk,-1",
        "date,food,kcal\n2026-02-03,Milk,NaN",
        "date,food,kcal\n2026-02-03,Milk,inf",
        "date,food,kcal,calories\n2026-02-03,Milk,0,4",
        "date,food,grams,kcal\n2026-02-03,Milk,0,40",
        "date,food,calories\n2026-02-03,Milk,",
        "date,food,protein_per_100g\n2026-02-03,Milk,1",
        "date,food,carbs_pct\n2026-02-03,Milk,45",
        "date,daily_kcal\n2026-02-03,90",
        "date,body_fat_pct\n2026-02-03,109",
        "date,weight_kg\n2026-02-03,64\n2026-02-03,61",
        "date,food,kcal\n2026-02-03,Milk,0,extra",
    ] {
        let parsed = parse(Csv, &[("a.csv", good), ("b.csv", bad)]);
        assert!(
            run_import(&mut db, Csv, ImportMode::Skip, &parsed, false).is_err(),
            "{bad}"
        );
    }
    for map in [
        "column,field\nWho,food",
        "column,field\nfood,foo",
        "column,field\nfood,food\nfood,meal",
    ] {
        let parsed = parse(Csv, &[("a.csv", good), ("columns.csv", map)]);
        assert!(!parsed.errors.is_empty());
    }
    let parsed = parse(
        OpenNutriTracker,
        &[("food.csv", &INTAKES.replace("50,g", "0,g"))],
    );
    assert!(!parsed.errors.is_empty());
    let parsed = parse(
        OpenNutriTracker,
        &[
            ("food.csv", INTAKES),
            ("tracked_day_boundary.csv", "day_start_offset_minutes\n1440"),
        ],
    );
    assert!(!parsed.errors.is_empty());
    let mixed = HashMap::from([("a.csv".into(), YAZ.into()), ("b.csv".into(), OPEN.into())]);
    assert_eq!(detect_export(&mixed), None);
    assert!(db
        .get_diary_entries("2026-02-03".parse().unwrap())
        .unwrap()
        .is_empty());
}

#[test]
fn weighed_meals_without_entry_ids_share_profiles_but_keep_distinct_portions() {
    use std::fmt::Write;
    let day = chrono::NaiveDate::from_ymd_opt(2021, 1, 1).unwrap();
    let mut rows = String::from("date,meal,food,grams,calories,protein_g\n");
    for offset in 0..30 {
        let d = day + chrono::Duration::days(offset);
        for meal in ["Breakfast", "Lunch", "Dinner", "Snacks"] {
            writeln!(rows, "{d},{meal},Fruit,100,58,1").unwrap();
            writeln!(rows, "{d},{meal},Oats,50,193,8").unwrap();
            writeln!(rows, "{d},{meal},Oats,75,289.5,12").unwrap();
        }
    }
    let parsed = parse(Csv, &[("year.csv", &rows)]);
    let mut db = Database::open_in_memory().unwrap();
    let run = |db: &mut Database, preview| {
        run_import(db, Csv, ImportMode::Skip, &parsed, preview)
            .unwrap()
            .counts
    };
    assert_eq!(run(&mut db, true).diary_entries, 360);
    assert!(db.get_diary_entries(day).unwrap().is_empty());
    let counts = run(&mut db, false);
    assert_eq!(counts.diary_entries, 360);
    assert_eq!(counts.custom_foods, 2);
    assert_eq!(run(&mut db, false).diary_entries, 0);
    let entries = db.get_diary_entries(day).unwrap();
    assert_eq!(entries.len(), 12);
    for (grams, calories) in [(50.0, 193.0), (75.0, 289.5)] {
        assert_eq!(
            entries
                .iter()
                .filter(|e| e.gram_weight == grams && e.calories == Some(calories))
                .count(),
            4
        );
    }
}

/// Synthetic oats, with kcal, protein and fat per 100 g.
const OATS: [f64; 3] = [386.7, 16.9, 6.9];
const WEIGHTS: [f64; 8] = [35.0, 40.0, 47.5, 50.0, 60.0, 75.0, 83.0, 120.0];

/// Import twice. Return the number of foods and the saved entries.
fn import_oats(source: ImportSource, rows: &str) -> (usize, Vec<nutriterm::food::DiaryEntry>) {
    let parsed = parse(source, &[("food.csv", rows)]);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    let mut db = Database::open_in_memory().unwrap();
    let run = |db: &mut Database| persist_import(db, source, ImportMode::Skip, &parsed).unwrap();
    let foods = run(&mut db).counts.custom_foods;
    let again = run(&mut db);
    assert_eq!(again.counts.diary_entries, 0);
    assert_eq!(again.counts.custom_foods, 0);
    assert_eq!(again.differing_skipped, 0);
    let day = "2026-02-03".parse().unwrap();
    (foods, db.get_diary_entries(day).unwrap())
}

#[test]
fn unrounded_portions_of_one_food_share_a_single_record() {
    use std::fmt::Write;
    let mut rows = String::from("date,meal,food,grams,kcal,protein_g,fat_g\n");
    for g in WEIGHTS {
        let [kcal, protein, fat] = OATS.map(|n| n * g / 100.0);
        writeln!(rows, "2026-02-03,Lunch,Oats,{g},{kcal},{protein},{fat}").unwrap();
    }
    let (foods, entries) = import_oats(Csv, &rows);
    assert_eq!(foods, 1);
    assert_eq!(entries.len(), WEIGHTS.len());
    for (e, g) in entries.iter().zip(WEIGHTS) {
        assert_eq!(e.gram_weight, g);
        for (saved, per_100g) in [e.calories, e.protein, e.fat].into_iter().zip(OATS) {
            assert!((saved.unwrap() - per_100g * g / 100.0).abs() < 1e-5);
        }
    }
}

#[test]
fn portions_rounded_by_the_tracker_keep_their_exported_values() {
    use std::fmt::Write;
    // SparkyFitness writes whole calories and one decimal for macros.
    let mut rows = String::from(
        "Date,Meal,Food,Brand,Quantity,Unit,Calories (kcal),Protein (g),Carbs (g),Fat (g)\n",
    );
    let exported = WEIGHTS.map(|g| {
        let [kcal, protein, fat] = OATS.map(|n| n * g / 100.0);
        let tenth = |n: f64| (n * 10.0).round() / 10.0;
        [kcal.round(), tenth(protein), tenth(fat)]
    });
    for (g, [kcal, protein, fat]) in WEIGHTS.iter().zip(exported) {
        writeln!(
            rows,
            "\"Feb 03, 2026\",Lunch,Oats,,{g},g,{kcal},{protein},1,{fat}"
        )
        .unwrap();
    }
    let (foods, entries) = import_oats(SparkyFitness, &rows);
    assert!((2..=WEIGHTS.len()).contains(&foods), "{foods}");
    assert_eq!(entries.len(), WEIGHTS.len());
    for ((e, g), original) in entries.iter().zip(WEIGHTS).zip(exported) {
        assert_eq!(e.gram_weight, g);
        for (saved, value) in [e.calories, e.protein, e.fat].into_iter().zip(original) {
            assert!((saved.unwrap() - value).abs() < 1e-5, "{g} g");
        }
    }
}

/// Food name, stored identity and time of logging, in diary order.
fn logged(db: &Database, day: &str) -> Vec<[String; 3]> {
    let entries = db.get_diary_entries(day.parse().unwrap()).unwrap();
    entries
        .into_iter()
        .map(|e| {
            let read = |column: &str| {
                let sql = format!("SELECT {column} FROM diary_entries WHERE id=?1");
                db.conn().query_row(&sql, [e.id], |row| row.get(0)).unwrap()
            };
            let (id, time) = (read("import_external_id"), read("created_at"));
            [e.food_name, id, time]
        })
        .collect()
}

#[test]
fn mapped_rows_keep_file_order_times_and_stable_identities() {
    let header = OPEN.lines().next().unwrap();
    let open = format!(
        "{header}
2026-05-10,2026-05-10T21:30:00Z,z,Pears,custom,2,each,160,0.9,18,25,2.4,
2026-05-10,2026-05-10T23:30:00-04:00,m,Beans,custom,50,g,60,4,8,10,,
2026-05-10,,a,Apple,custom,1,each,90,0,18,20,,"
    );
    let intake = INTAKES
        .replace("\na,", "\nz,")
        .replace(",snack,", ",breakfast,");
    let custom = "date,meal,food,grams,kcal
2026-05-10,Warmup,Oats,50,193.35
2026-05-10,Warmup,Oats,50,193.35
2026-05-10,After,Fruit,100,58";
    for (source, input, day, expected) in [
        (
            OpenCalory,
            open.as_str(),
            "2026-05-10",
            vec![
                ["Pears", "v2:mapped-id:food:z:1", "2026-05-10T21:30:00.000Z"],
                ["Beans", "v2:mapped-id:food:m:1", "2026-05-11T03:30:00.000Z"],
                ["Apple", "v2:mapped-id:food:a:1", "2026-05-10T00:00:00.000Z"],
            ],
        ),
        (
            OpenNutriTracker,
            intake.as_str(),
            "2026-05-11",
            vec![
                ["Oats", "v2:mapped-id:food:z:1", "2026-05-11T02:30:00.000Z"],
                ["Fruit", "v2:mapped-id:food:b:1", "2026-05-10T22:30:00.000Z"],
            ],
        ),
        (
            Csv,
            custom,
            "2026-05-10",
            vec![
                [
                    "Oats",
                    r#"v2:["2026-05-10","Warmup","Oats",50.0]:1"#,
                    "2026-05-10T00:00:00.000Z",
                ],
                [
                    "Oats",
                    r#"v2:["2026-05-10","Warmup","Oats",50.0]:2"#,
                    "2026-05-10T00:00:00.000Z",
                ],
                [
                    "Fruit",
                    r#"v2:["2026-05-10","After","Fruit",100.0]:1"#,
                    "2026-05-10T00:00:00.000Z",
                ],
            ],
        ),
    ] {
        let parsed = parse(source, &[("food.csv", input)]);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        let mut db = Database::open_in_memory().unwrap();
        let batch = persist_import(&mut db, source, ImportMode::Skip, &parsed).unwrap();
        assert_eq!(logged(&db, day), expected);
        // An undone import returns with the times and identities of its rows,
        // even if an earlier build had stamped them with the import itself.
        undo_import(&mut db, &batch.batch_id).unwrap();
        db.conn()
            .execute(
                "UPDATE diary_entries SET created_at='2026-12-01T00:00:00Z'
                 WHERE import_batch_id=?1",
                [&batch.batch_id],
            )
            .unwrap();
        persist_import(&mut db, source, ImportMode::Skip, &parsed).unwrap();
        assert_eq!(logged(&db, day), expected);
    }
}

#[test]
fn imported_history_stays_behind_what_was_logged_since() {
    let mut db = Database::open_in_memory().unwrap();
    let today = chrono::Local::now().date_naive();
    let tea = db.create_custom_food("Tea", 2.0, 0.0, 0.0, 0.0).unwrap();
    db.add_diary_entry(today, "Lunch", tea, 1.0, None, 250.0)
        .unwrap();
    let rows = "date,food,kcal
2026-02-03,Soup,80
2026-03-03,Bread,120
2099-02-03,Plan,80";
    let parsed = parse(Csv, &[("food.csv", rows)]);
    let start = chrono::Utc::now().to_rfc3339();
    persist_import(&mut db, Csv, ImportMode::Skip, &parsed).unwrap();
    let recent = db.recent_foods(9).unwrap();
    let names: Vec<_> = recent.iter().map(|food| food.name.as_str()).collect();
    assert_eq!(names, ["Plan", "Tea", "Bread", "Soup"]);
    // A meal planned ahead can't stay the most recent food until its date.
    let [_, _, time] = &logged(&db, "2099-02-03")[0];
    assert!(
        time[..19] >= start[..19] && time.as_str() < "2099",
        "{time}"
    );
}

#[test]
fn custom_mapping_cli_preview_import_and_reopen() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    std::fs::write(
        dir.join("columns.csv"),
        "column,field\nLogged,date\nDish,food\nEnergy,kcal\nMass,grams\nProtein,protein_g\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("entries.csv"),
        "\u{feff}Logged,\"Dish\",Mass,Energy,Protein,Net Carbs\n2026-02-03,\"Bread, pita\",50,120,4,14\n",
    ).unwrap();
    let run = |args: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_nutriterm"))
            .env("NUTRITERM_DATA_DIR", dir.join("data"))
            .arg("--config")
            .arg(dir.join("config.toml"))
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()
    };
    let folder = dir.to_str().unwrap();
    let preview = run(&["import-data", folder, "--dry-run"]);
    assert_eq!(preview["source"], "csv");
    assert_eq!(preview["counts"]["diary_entries"], 1);
    assert_eq!(preview["unknown_headers"][0]["headers"][0], "Net Carbs");
    assert_eq!(
        run(&["list", "--date", "2026-02-03"])["entries"],
        serde_json::json!([])
    );
    let saved = run(&["import-data", folder, "--source", "csv"]);
    assert_eq!(saved["counts"]["diary_entries"], 1);
    assert_eq!(run(&["import-data", folder])["counts"]["diary_entries"], 0);
    let list = run(&["list", "--date", "2026-02-03"]);
    assert_eq!(list["entries"].as_array().unwrap().len(), 1);
    // Reopen the actual CLI file in the terminal UI and verify the rendered row.
    let db = Database::open(Some(&dir.join("data"))).unwrap();
    let mut app = nutriterm::app::App::new(nutriterm::config::Config::default(), db);
    app.input_mode = nutriterm::app::InputMode::Normal;
    app.selected_date = "2026-02-03".parse().unwrap();
    app.refresh_diary();
    let mut tui = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 40)).unwrap();
    tui.draw(|f| nutriterm::ui::render(f, &app)).unwrap();
    let buffer = tui.backend().buffer();
    let line = (0..40)
        .map(|y| {
            (0..140)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .find(|line| line.contains("Bread, pita"))
        .unwrap();
    assert!(line.contains("50g") && line.contains("120"), "{line}");
}
