// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
//! End-to-end CSV and catalog checks. These use only synthetic exports.
use nutriterm::db::Database;
use nutriterm::import_csv::{
    parse_import,
    persist::{persist_import, run_import, ImportMode},
    ImportSource,
};
use std::collections::HashMap;
use std::process::Command;

const CRON: &str = "Cronometer_Food_Recipe_Export.csv";
const HEADER: &str =
    "Day,Food Name,Amount,Energy (kcal),Vitamin D (IU),Vitamin C (mg),Calcium (mg),Group\n";
const MILK: &str = "2026-02-03,Milk,250 g,100,400,20,500,Lunch\n";
const BREAD: &str = "2026-02-03,Bread,30 g,70,0,2,6,Breakfast\n";

fn parse(source: ImportSource, files: &[(&str, &str)]) -> nutriterm::import_csv::ParsedImport {
    parse_import(
        source,
        files
            .iter()
            .map(|(f, x)| (f.to_string(), x.to_string()))
            .collect::<HashMap<_, _>>(),
    )
}

fn diary(db: &Database) -> Vec<nutriterm::food::DiaryEntry> {
    db.get_diary_entries("2026-02-03".parse().unwrap()).unwrap()
}

fn cron(rows: &str) -> nutriterm::import_csv::ParsedImport {
    parse(
        ImportSource::Cronometer,
        &[(CRON, &format!("{HEADER}{rows}"))],
    )
}

#[test]
fn imported_meals_follow_the_diary_layout_instead_of_alphabetical_order() {
    let mut db = Database::open_in_memory().unwrap();
    let rows = format!("{BREAD}{MILK}{}", MILK.replace("Lunch", "Dinner"));
    let day = "2026-02-03".parse().unwrap();
    for mode in [ImportMode::Skip, ImportMode::Replace] {
        persist_import(&mut db, ImportSource::Cronometer, mode, &cron(&rows)).unwrap();
        assert_eq!(
            db.get_daily_meals(day).unwrap(),
            ["Breakfast", "Lunch", "Dinner"]
        );
    }
}

#[test]
fn csv_before_or_after_catalog_has_same_units_and_real_portions() {
    for first in [true, false] {
        let mut db = Database::open_in_memory().unwrap();
        if first {
            nutriterm::import::ensure_bundled(db.conn(), true).unwrap();
        }
        persist_import(
            &mut db,
            ImportSource::Cronometer,
            ImportMode::Skip,
            &cron(MILK),
        )
        .unwrap();
        nutriterm::import::ensure_bundled(db.conn(), true).unwrap();
        let d = diary(&db);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].meal, "Lunch");
        assert_eq!(d[0].gram_weight, 250.0);
        assert_eq!(d[0].calories, Some(100.0));
        assert_eq!(
            db.get_food_portions(d[0].food_id).unwrap()[0].gram_weight,
            250.0
        );
        let nutrients = db.get_food_nutrients(d[0].food_id).unwrap();
        for (id, expected) in [(1008, 40.0), (1114, 4.0), (1162, 8.0), (1087, 200.0)] {
            assert_eq!(
                nutrients
                    .iter()
                    .find(|v| v.nutrient_id == id)
                    .unwrap()
                    .amount,
                expected
            );
        }
    }
}

#[test]
fn reordered_entries_and_deliberate_repeats_match_by_occurrence() {
    let mut db = Database::open_in_memory().unwrap();
    for (rows, count) in [
        (MILK.to_owned(), 1),
        (format!("{BREAD}{MILK}"), 1),
        (format!("{MILK}{BREAD}{MILK}"), 1),
        (format!("{MILK}{MILK}{BREAD}"), 0),
    ] {
        let result = persist_import(
            &mut db,
            ImportSource::Cronometer,
            ImportMode::Skip,
            &cron(&rows),
        )
        .unwrap();
        assert_eq!(result.counts.diary_entries, count);
    }
    let d = diary(&db);
    assert_eq!(d.len(), 3);
    assert_eq!(d.iter().filter_map(|e| e.calories).sum::<f64>(), 270.0);
}

#[test]
fn repeated_name_and_serving_keep_each_snapshot_across_batches() {
    for split in [true, false] {
        let mut db = Database::open_in_memory().unwrap();
        let second = MILK.replace("02-03", "02-04").replace(",100,", ",200,");
        let batches = if split {
            vec![MILK.to_string(), second]
        } else {
            vec![format!("{MILK}{second}")]
        };
        for rows in batches {
            persist_import(
                &mut db,
                ImportSource::Cronometer,
                ImportMode::Skip,
                &cron(&rows),
            )
            .unwrap();
        }
        assert_eq!(diary(&db)[0].calories, Some(100.0));
        assert_eq!(
            db.get_diary_entries("2026-02-04".parse().unwrap()).unwrap()[0].calories,
            Some(200.0)
        );
    }
}

#[test]
fn earlier_batches_are_compared_without_rewriting_old_values() {
    let mut db = Database::open_in_memory().unwrap();
    let r = persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Skip,
        &cron(MILK),
    )
    .unwrap();
    let id = diary(&db)[0].id;
    db.conn()
        .execute(
            "UPDATE import_batches SET file_summary='{}' WHERE id=?1",
            [r.batch_id],
        )
        .unwrap();
    db.conn().execute("UPDATE diary_entries SET import_external_id='2026-02-03|0',gram_weight=100.0,meal='Cronometer Import' WHERE id=?1",[id]).unwrap();
    let rows = cron(&format!("{BREAD}{MILK}"));
    let preview = run_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Skip,
        &rows,
        true,
    )
    .unwrap();
    assert_eq!(preview.legacy[0].differing_entries, 1);
    assert_eq!(preview.counts.diary_entries, 1);
    assert_eq!(diary(&db).len(), 1);
    for expected in [1, 0] {
        let res =
            persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &rows).unwrap();
        assert_eq!(res.counts.diary_entries, expected);
    }
    assert_eq!(diary(&db).len(), 2);
    assert_eq!(db.diary_entry(id).unwrap().gram_weight, 100.0);
}

#[test]
fn changed_exports_are_reported_instead_of_doubling_the_day() {
    let mfp = |csv: &str| parse(ImportSource::Mfp, &[("Nutrition-Summary.csv", csv)]);
    let first = "Date,Meal,Calories\n2026-02-03,Lunch,400\n";
    let revised = "Date,Meal,Calories\n2026-02-03,Lunch,600\n";
    let fiber = "Date,Meal,Calories,Fiber\n2026-02-03,Lunch,400,3\n";
    let mut db = Database::open_in_memory().unwrap();
    persist_import(&mut db, ImportSource::Mfp, ImportMode::Skip, &mfp(first)).unwrap();
    for csv in [revised, fiber] {
        for preview in [true, false] {
            let r = run_import(
                &mut db,
                ImportSource::Mfp,
                ImportMode::Skip,
                &mfp(csv),
                preview,
            )
            .unwrap();
            assert_eq!(r.counts.diary_entries, 0);
            assert_eq!(r.counts.custom_foods, 0);
            assert_eq!(r.differing_skipped, 1);
            assert_eq!(diary(&db).len(), 1);
            assert_eq!(diary(&db)[0].calories, Some(400.));
        }
    }
    persist_import(
        &mut db,
        ImportSource::Mfp,
        ImportMode::Replace,
        &mfp(revised),
    )
    .unwrap();
    assert_eq!(diary(&db).len(), 1);
    assert_eq!(diary(&db)[0].calories, Some(600.));

    let mut db = Database::open_in_memory().unwrap();
    let rows = format!("{MILK}{BREAD}");
    persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Skip,
        &cron(&rows),
    )
    .unwrap();
    let iron = format!(
        "{}{}",
        HEADER.replace("Group", "Iron (mg),Group"),
        rows.replace(",Lunch", ",4,Lunch")
            .replace(",Breakfast", ",3,Breakfast")
    );
    let more = parse(ImportSource::Cronometer, &[(CRON, &iron)]);
    let r = persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &more).unwrap();
    assert_eq!(r.differing_skipped, 2);
    assert_eq!(
        diary(&db).iter().filter_map(|e| e.calories).sum::<f64>(),
        170.
    );
}

#[test]
fn legacy_import_keys_preserve_edits_to_meals_and_exercise() {
    let mfp = parse(
        ImportSource::Mfp,
        &[(
            "Nutrition-Summary.csv",
            "Date,Meal,Calories\n2026-02-03,Lunch,400\n",
        )],
    );
    let lose = parse(
        ImportSource::Loseit,
        &[
            (
                "food-logs.csv",
                "Date,Name,Meal,Quantity,Units,Calories\n02/03/2026,Milk,Lunch,250,g,100\n",
            ),
            (
                "exercise-logs.csv",
                "Date,Name,Type,Quantity,Units,Calories\n02/03/2026,Walk,Exercise,60,Minutes,300\n",
            ),
        ],
    );
    let day = "2026-02-03".parse().unwrap();
    for (src, input, key) in [
        (ImportSource::Mfp, mfp, "2026-02-03|Lunch"),
        (ImportSource::Loseit, lose, "2026-02-03|0"),
    ] {
        let mut db = Database::open_in_memory().unwrap();
        let r = persist_import(&mut db, src, ImportMode::Skip, &input).unwrap();
        db.conn()
            .execute(
                "UPDATE import_batches SET file_summary='{}' WHERE id=?1",
                [&r.batch_id],
            )
            .unwrap();
        db.conn()
            .execute(
                "UPDATE diary_entries SET import_external_id=?1 WHERE import_batch_id=?2",
                [key, &r.batch_id],
            )
            .unwrap();
        assert!(db.rename_daily_meal(day, "Lunch", "Supper").unwrap());
        if src == ImportSource::Loseit {
            db.conn().execute("UPDATE activity_entries SET import_external_id='2026-02-03|0' WHERE import_batch_id=?1", [&r.batch_id]).unwrap();
            let id = db.daily_activities(day)[0].id;
            db.update_activity(id, "Walk", 250, true).unwrap();
        }
        let again = persist_import(&mut db, src, ImportMode::Skip, &input).unwrap();
        assert_eq!(again.counts.diary_entries, 0);
        assert_eq!(again.counts.activity_entries, 0);
        assert_eq!(diary(&db).len(), 1);
        assert_eq!(diary(&db)[0].meal, "Supper");
        if src == ImportSource::Loseit {
            let activities = db.daily_activities(day);
            assert_eq!(activities.len(), 1);
            assert_eq!(activities[0].kcal, 250);
        }
    }
}

#[test]
fn replace_is_per_category_and_date_and_rejects_bad_components() {
    let mut db = Database::open_in_memory().unwrap();
    let mfp = ImportSource::Mfp;
    let food = "Nutrition-Summary.csv";
    let valid = "Date, Meal, Calories\n2026-02-03,Lunch,100\n";
    let exercise = (
        "Exercise-Summary.csv",
        "Date,Exercise,Exercise Calories\n2026-02-03,Run,200\n",
    );
    persist_import(
        &mut db,
        mfp,
        ImportMode::Skip,
        &parse(mfp, &[(food, valid)]),
    )
    .unwrap();
    for invalid in [
        "Date,Meal\n2026-02-03,Lunch\n",
        "Date,Meal,Calories\n2026-02-30,Lunch,300\n",
        "Date,Meal,Calories\n2026-02-03,Quick Add,-120\n",
        "Date,Meal,Calories\n2026-02-03,Lu\u{1b}nch,120\n",
        "Date,Meal,Calories\n02/03/2026,Lunch,300\n",
    ] {
        let err = persist_import(
            &mut db,
            mfp,
            ImportMode::Replace,
            &parse(mfp, &[(food, invalid), exercise]),
        )
        .unwrap_err();
        assert!(err.to_string().contains("Nutrition-Summary.csv:"));
        assert_eq!(diary(&db).len(), 1);
        assert_eq!(
            db.conn()
                .query_row("SELECT COUNT(*) FROM activity_entries", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
    let result =
        persist_import(&mut db, mfp, ImportMode::Replace, &parse(mfp, &[exercise])).unwrap();
    assert_eq!(result.replaced.diary_entries, 0);
    assert_eq!(result.counts.activity_entries, 1);
    let months = parse(
        mfp,
        &[
            (
                "Nutrition-Summary-Jan.csv",
                &valid.replace("02-03", "01-03"),
            ),
            (
                "Nutrition-Summary-Mar.csv",
                &valid.replace("02-03", "03-03"),
            ),
        ],
    );
    let result = persist_import(&mut db, mfp, ImportMode::Replace, &months).unwrap();
    assert_eq!(result.counts.diary_entries, 2);
    assert_eq!(diary(&db).len(), 1);
}

#[test]
fn malformed_legacy_dates_are_reported_without_guessing() {
    let mut db = Database::open_in_memory().unwrap();
    let source = ImportSource::Cronometer;
    let batch = persist_import(&mut db, source, ImportMode::Skip, &cron(MILK)).unwrap();
    db.conn()
        .execute(
            "UPDATE import_batches SET file_summary='{}' WHERE id=?1",
            [batch.batch_id],
        )
        .unwrap();
    db.conn()
        .execute(
            "UPDATE diary_entries SET date='02/03/2026' WHERE import_source='cronometer'",
            [],
        )
        .unwrap();
    let report = run_import(&mut db, source, ImportMode::Skip, &cron(MILK), true).unwrap();
    assert_eq!(report.legacy[0].malformed_dates, 1);
    let error = db.all_diary_entries().unwrap_err().to_string();
    assert!(error.contains("invalid date"), "{error}");
    assert!(diary(&db).is_empty());
}

#[test]
fn validation_reports_file_and_line_and_keeps_old_data() {
    let mut db = Database::open_in_memory().unwrap();
    persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Skip,
        &cron(MILK),
    )
    .unwrap();
    for bad in [
        MILK.replace("250 g", "0 g"),
        MILK.replace("02-03", "02-30"),
        MILK.replace("400", "unknown"),
    ] {
        let e = persist_import(
            &mut db,
            ImportSource::Cronometer,
            ImportMode::Replace,
            &cron(&format!("{BREAD}{bad}")),
        )
        .unwrap_err();
        assert!(e.to_string().contains(&format!("{CRON}:3")), "{e}");
        assert_eq!(diary(&db).len(), 1);
    }
}

/// A removed food keeps its row for the days that used it.
#[test]
fn a_removed_food_comes_back_without_changing_past_days() {
    let export = |kcal: u32| {
        let rows = format!("Food ID,Food Name,Amount,Energy (kcal)\n71,Blue bowl,100 g,{kcal}\n");
        parse(
            ImportSource::Cronometer,
            &[("Cronometer_Food_Export.csv", &rows)],
        )
    };
    for (mode, used) in [
        (ImportMode::Skip, true),
        (ImportMode::Replace, true),
        (ImportMode::Append, true),
        (ImportMode::Skip, false),
    ] {
        let mut db = Database::open_in_memory().unwrap();
        persist_import(
            &mut db,
            ImportSource::Cronometer,
            ImportMode::Skip,
            &export(90),
        )
        .unwrap();
        let food = db.search_foods("Blue bowl", 5)[0].0;
        let day = "2026-02-03".parse().unwrap();
        if used {
            db.add_diary_entry(day, "Lunch", food, 1.0, None, 100.0)
                .unwrap();
        }
        assert!(db.delete_custom_food(food).unwrap());
        assert!(db.search_foods("Blue bowl", 5).is_empty());
        persist_import(&mut db, ImportSource::Cronometer, mode, &export(400)).unwrap();
        let found = db.search_foods("Blue bowl", 5);
        assert_eq!(found.len(), 1);
        let kcal = if used { 90.0 } else { 400.0 };
        assert_eq!(
            db.search_macros(found[0].0).unwrap().kcal,
            Some(kcal),
            "{mode:?}"
        );
        if used {
            assert_eq!(diary(&db)[0].calories, Some(90.0), "{mode:?}");
        }
    }
}

/// Version 0.6.1 kept a serving without a weight as a real 100 g.
#[test]
fn an_upgrade_counts_older_servings_that_have_no_weight() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_path_buf();
    let mut db = Database::open(Some(&path)).unwrap();
    let rows = "Date,Name,Meal,Quantity,Units,Calories\n2026-02-03,Walnuts,Lunch,1,oz,185\n\
        2026-02-03,Bread,Lunch,50,g,130\n2026-02-03,Rice,Lunch,1,cup,200\n";
    let files = parse(ImportSource::Loseit, &[("food-logs.csv", rows)]);
    persist_import(&mut db, ImportSource::Loseit, ImportMode::Skip, &files).unwrap();
    db.conn()
        .execute_batch(
            "UPDATE food_portions SET unit = description;
             UPDATE diary_entries SET gram_weight = 56.7
              WHERE food_id = (SELECT id FROM foods WHERE description = 'Walnuts');",
        )
        .unwrap();
    let food = |db: &Database, name: &str| db.search_foods(name, 1)[0].0;
    let rice = food(&db, "Rice");
    db.create_recipe("Bowl", &[(rice, 100.0)], 1.0).unwrap();
    db.conn()
        .execute("UPDATE schema_version SET version = 1", [])
        .unwrap();
    drop(db);

    Database::upgrade_diary(&path).unwrap();
    let db = Database::open(Some(&path)).unwrap();
    let counted = |name: &str| {
        let portions = db.get_food_portions(food(&db, name)).unwrap();
        assert_eq!(portions.len(), 1);
        nutriterm::food::per_serving(&portions)
    };
    assert_eq!(
        ["Walnuts", "Bread", "Rice"].map(counted),
        [true, false, false]
    );
    let entries = diary(&db);
    let walnuts = entries.iter().find(|e| e.food_name == "Walnuts").unwrap();
    assert_eq!(walnuts.serving_unit.as_deref(), Some("1 oz"));
    assert!((walnuts.serving_qty - 0.567).abs() < 1e-9);
    assert!((walnuts.calories.unwrap() - 104.895).abs() < 1e-6);
}

#[test]
fn notes_on_one_day_are_preserved() {
    let parsed = parse(
        ImportSource::Cronometer,
        &[(
            "Cronometer_Notes_Export.csv",
            "Day,Note\n2026-02-03,First\n2026-02-03,Second\n",
        )],
    );
    assert_eq!(parsed.daily_notes.len(), 1);
    assert_eq!(parsed.daily_notes[0].note, "First\nSecond");
}

#[test]
fn loseit_reorder_and_non_iso_dates() {
    let mut db = Database::open_in_memory().unwrap();
    let head = "Date,Name,Meal,Quantity,Units,Calories\n";
    let a = "02/03/2026,Milk,Lunch,250,g,100\n";
    let b = "02/03/2026,Bread,Breakfast,30,g,70\n";
    for rows in [
        format!("{head}{a}"),
        format!("{head}{b}{a}"),
        format!("{head}{a}{b}"),
    ] {
        let parsed = parse(ImportSource::Loseit, &[("food-logs.csv", &rows)]);
        persist_import(&mut db, ImportSource::Loseit, ImportMode::Skip, &parsed).unwrap();
    }
    let d = diary(&db);
    assert_eq!(d.len(), 2);
    assert!((d.iter().filter_map(|e| e.calories).sum::<f64>() - 170.0).abs() < 1e-8);
    assert_eq!(d.iter().map(|e| e.gram_weight).sum::<f64>(), 280.0);
}

#[test]
fn supplement_units_preserve_valid_rows_and_reject_invalid_amounts() {
    let db = Database::open_in_memory().unwrap();
    nutriterm::import::ensure_bundled(db.conn(), true).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.json");
    let data = r#"[{"fullName":"Unit Example","id":123,"ingredientRows":[
        {"ingredientGroup":"Vitamin C","quantity":[{"quantity":1,"unit":"Gram(s)"}]},
        {"ingredientGroup":"Folate","quantity":[{"quantity":400,"unit":"mcg DFE"}]},
        {"ingredientGroup":"Folic Acid","quantity":[{"quantity":240,"unit":"mcg"}]},
        {"ingredientGroup":"Zinc","quantity":[{"quantity":1,"unit":"NP"}]},
        {"ingredientGroup":"Protein","quantity":[{"quantity":5,"unit":"g"}]},
        {"ingredientGroup":"Vitamin B12","quantity":[{"quantity":1,"unit":"mg"}]},
        {"ingredientGroup":"Vitamin D","quantity":[{"quantity":400,"unit":"IU"}]}
    ]},{"fullName":"Unsupported Example","id":124,"ingredientRows":[
        {"ingredientGroup":"Vitamin C","quantity":[{"quantity":1,"unit":"IU"}]}
    ]}]"#;
    std::fs::write(&path, data.replace(":400,", ":-400,")).unwrap();
    assert!(nutriterm::import::dsld::import_from_file(db.conn(), &path).is_err());
    assert!(!db.has_source("dsld"));
    std::fs::write(&path, data).unwrap();
    let report = nutriterm::import::dsld::import_from_file(db.conn(), &path).unwrap();
    assert_eq!(report.imported, 1);
    assert_eq!(report.skipped_labels, 1);
    assert_eq!(report.skipped_nutrients, 2);
    let id = db.search_foods("Unit Example", 1)[0].0;
    let nutrients = db.get_food_nutrients(id).unwrap();
    assert!(!nutrients
        .iter()
        .any(|n| matches!(n.nutrient_id, 1177 | 1095)));
    for (id, expected) in [
        (1162, 1000.0),
        (1178, 1000.0),
        (1114, 10.0),
        (1190, 400.0),
        (1186, 240.0),
        (1003, 5.0),
    ] {
        assert!(
            (nutrients
                .iter()
                .find(|v| v.nutrient_id == id)
                .unwrap()
                .amount
                - expected)
                .abs()
                < 1e-8
        );
    }
}

#[test]
fn dsld_cli_reports_skipped_units_and_labels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("labels.json");
    std::fs::write(
        &path,
        r#"[{"fullName":"Test","id":1,"ingredientRows":[
        {"ingredientGroup":"Folate","quantity":[{"quantity":400,"unit":"mcg DFE"}]},
        {"ingredientGroup":"Zinc","quantity":[{"quantity":1,"unit":"NP"}]}
    ]},{"fullName":"No nutrients","id":2,"ingredientRows":[]}]"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_nutriterm"))
        .env("NUTRITERM_DATA_DIR", dir.path().join("data"))
        .arg("--config")
        .arg(dir.path().join("config.toml"))
        .args(["--json", "import", "--source", "dsld"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["imported"], 1);
    assert_eq!(report["skipped_labels"], 1);
    assert_eq!(report["skipped_nutrients"], 1);
}

#[test]
fn preview_and_relog_from_the_cli() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    std::fs::write(p.join(CRON), format!("{HEADER}{MILK}")).unwrap();
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_nutriterm"))
            .env("NUTRITERM_DATA_DIR", p.join("data"))
            .args([
                "--config",
                p.join("config.toml").to_str().unwrap(),
                "--json",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let path = p.to_str().unwrap();
    let preview = run(&["import-data", path, "--dry-run"]);
    assert_eq!(preview["dry_run"], true);
    assert!(preview["batch_id"].is_null());
    assert_eq!(preview["counts"]["diary_entries"], 1);
    assert_eq!(
        run(&["list", "--date", "2026-02-03"])["entries"],
        serde_json::json!([])
    );
    assert_eq!(run(&["import-data", path])["counts"]["diary_entries"], 1);
    let id = run(&["search", "Milk"])["results"][0]["food_id"]
        .as_i64()
        .unwrap();
    assert_eq!(
        run(&["log", &format!("--id={id}"), "--grams", "250"])["calories"],
        100.0
    );
}
