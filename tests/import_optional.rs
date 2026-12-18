//! Exporters can include unrelated files and observations alongside valid data.
use nutriterm::db::Database;
use nutriterm::import_csv::{
    parse_import,
    persist::{persist_import, ImportMode},
    ImportSource, ParsedImport,
};
use std::process::Command;

fn parse(source: ImportSource, files: &[(&str, &str)]) -> ParsedImport {
    parse_import(
        source,
        files
            .iter()
            .map(|(name, text)| (name.to_string(), text.to_string()))
            .collect(),
    )
}

const FOOD: &str =
    "Date,Name,Meal,Quantity,Units,Calories\n02/03/2026,Milk,Lunch,\"1,000\",Grams,400\n";

#[test]
fn loseit_extra_files_reported_and_thousands_normalized_in_the_diary() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    for (name, text) in [
        ("achievements.csv", "Badge\nGold\n"),
        ("fasting-logs.csv", "Hours\n12\n"),
        ("food-logs.csv", FOOD),
    ] {
        std::fs::write(path.join(name), text).unwrap();
    }
    let result = Command::new(env!("CARGO_BIN_EXE_nutriterm"))
        .env("NUTRITERM_DATA_DIR", path.join("data"))
        .arg("--config")
        .arg(path.join("config.toml"))
        .args(["--json", "import-data"])
        .arg(path)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        report["files_skipped"],
        serde_json::json!([
            {"file":"achievements.csv","reason":"unsupported_category"},
            {"file":"fasting-logs.csv","reason":"unsupported_category"}
        ])
    );
    let db = Database::open(Some(&path.join("data"))).unwrap();
    let entries = db.get_diary_entries("2026-02-03".parse().unwrap()).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].gram_weight, 1000.0);
    assert_eq!(entries[0].calories, Some(400.0));
}

#[test]
fn still_reject_unknown_files_and_ambiguous_quantities_before_replacing() {
    let source = ImportSource::Loseit;
    let mut db = Database::open_in_memory().unwrap();
    let good = parse(source, &[("food-logs.csv", FOOD)]);
    persist_import(&mut db, source, ImportMode::Skip, &good).unwrap();
    let changed = FOOD.replace("400", "300");
    for bad in [
        parse(
            source,
            &[("food-logs.csv", &changed), ("unrecognized.csv", "x")],
        ),
        parse(
            source,
            &[("food-logs.csv", &changed.replace("1,000", "1,00"))],
        ),
        parse(
            source,
            &[("food-logs.csv", &changed.replace("1,000", "1.2,000"))],
        ),
        parse(
            source,
            &[
                ("food-logs.csv", &changed),
                ("weights.csv", "Date,Waist\n02/03/2026,34\n"),
            ],
        ),
    ] {
        assert!(persist_import(&mut db, source, ImportMode::Replace, &bad).is_err());
    }
    let entries = db.get_diary_entries("2026-02-03".parse().unwrap()).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].calories, Some(400.0));
}

fn weight(db: &Database, date: &str) -> f64 {
    db.conn()
        .query_row(
            "SELECT weight FROM weight_log WHERE date=?1 AND deleted_at IS NULL",
            [date],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn unsupported_metrics_do_not_require_a_unit_or_number_or_replace_weight() {
    let source = ImportSource::Cronometer;
    let mut db = Database::open_in_memory().unwrap();
    let measurements = |rows: &str| {
        parse(
            source,
            &[(
                "Cronometer_Biometric_Export.csv",
                &format!("Day,Metric,Unit,Amount\n{rows}"),
            )],
        )
    };
    persist_import(
        &mut db,
        source,
        ImportMode::Skip,
        &measurements("2026-02-03,Weight,kg,70\n"),
    )
    .unwrap();
    let parsed = measurements(
        "2026-02-03,Blood Pressure,mmHg,120/80\n2026-02-03,Mood,,Good\n2026-02-04,Weight,kg,71\n",
    );
    assert_eq!(
        parsed.warnings.iter().map(|w| w.row).collect::<Vec<_>>(),
        vec![2, 3]
    );
    let result = persist_import(&mut db, source, ImportMode::Replace, &parsed).unwrap();
    assert_eq!(result.replaced.weight_log, 0);
    for row in [
        "2026-02-03,Weight,,72",
        "2026-02-03,Weight,kg,120/80",
        "2026-02-03,Body Fat,%,abc",
        "2026-02-03,,kg,72",
    ] {
        assert!(persist_import(&mut db, source, ImportMode::Replace, &measurements(row)).is_err());
    }
    assert_eq!(weight(&db, "2026-02-03"), 70.0);
    assert_eq!(weight(&db, "2026-02-04"), 71.0);
}

#[test]
fn waist_only_measurements_leave_prior_mfp_weight_untouched() {
    let source = ImportSource::Mfp;
    let mut db = Database::open_in_memory().unwrap();
    let measurements = |rows: &str| {
        parse(
            source,
            &[(
                "Measurement-Summary.csv",
                &format!("Date,Weight,Waist\n{rows}"),
            )],
        )
    };
    persist_import(
        &mut db,
        source,
        ImportMode::Skip,
        &measurements("2026-02-03,150,33\n"),
    )
    .unwrap();
    let previous = weight(&db, "2026-02-03");
    let parsed = measurements("2026-02-03, ,32\n2026-02-04,160,31\n");
    assert_eq!(parsed.warnings[0].row, 2);
    let result = persist_import(&mut db, source, ImportMode::Replace, &parsed).unwrap();
    assert_eq!(result.replaced.weight_log, 0);
    assert_eq!(result.counts.weight_log, 1);
    assert_eq!(weight(&db, "2026-02-03"), previous);
    assert!(weight(&db, "2026-02-04") > previous);
    assert!(persist_import(
        &mut db,
        source,
        ImportMode::Replace,
        &measurements("2026-02-03,bad,32")
    )
    .is_err());
}
