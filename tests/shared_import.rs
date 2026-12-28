//! Imports that are repeated, interrupted, replaced or undone after
//! the user edited what they brought in.

use anyhow::Result;
use chrono::NaiveDate;
use nutriterm::db::Database;
use nutriterm::import_csv::{
    parse_import,
    persist::{persist_import, undo_import, ImportMode},
    ImportSource, ParsedImport, Warning,
};
use std::collections::HashMap;

fn parsed(source: ImportSource, folder: &str) -> Result<ParsedImport> {
    let dir = format!(
        "{}/tests/fixtures/imports/{folder}/minimal",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut files = HashMap::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if name.ends_with(".csv") {
            files.insert(name, std::fs::read_to_string(&path)?);
        }
    }
    Ok(parse_import(source, files))
}

const TABLES: [&str; 7] = [
    "diary_entries",
    "foods",
    "daily_meals",
    "weight_log",
    "body_fat_log",
    "activity_entries",
    "daily_notes",
];

fn live(db: &Database) -> Result<Vec<i64>> {
    TABLES
        .iter()
        .map(|t| {
            let sql = format!("SELECT count(*) FROM {t} WHERE deleted_at IS NULL");
            Ok(db.conn().query_row(&sql, [], |r| r.get(0))?)
        })
        .collect()
}

/// A day with an imported note.
const NOTED: &str = "2025-06-22";

fn rewrite_note(db: &Database) -> Result<()> {
    anyhow::ensure!(db.get_note(NOTED.parse()?).is_some(), "no imported note");
    db.save_note(NOTED.parse()?, "My own words")
}

fn correct_weight(db: &Database, day: &str) -> Result<()> {
    anyhow::ensure!(db.get_weight(day.parse()?).is_some(), "no imported weight");
    nutriterm::desktop::initialize(db)?;
    let args = serde_json::json!([{"date":day,"weight":64.3}]);
    nutriterm::desktop::dispatch(db, "logWeight", args)?;
    assert_eq!(db.get_weight(day.parse()?), Some(64.3));
    Ok(())
}

fn check(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
}

#[test]
fn a_failed_import_saves_nothing() -> Result<()> {
    let data = parsed(ImportSource::Cronometer, "cronometer")?;
    let mut wrong = vec![];
    for mode in [ImportMode::Skip, ImportMode::Replace, ImportMode::Append] {
        for table in ["diary_entries", "daily_notes", "activity_entries"] {
            let mut db = Database::open_in_memory()?;
            if mode == ImportMode::Replace {
                persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &data)?;
            }
            let before = live(&db)?;
            db.conn().execute_batch(&format!(
                "CREATE TEMP TRIGGER fail BEFORE INSERT ON {table}
                 BEGIN SELECT RAISE(ABORT, 'disk full'); END;"
            ))?;
            let said = persist_import(&mut db, ImportSource::Cronometer, mode, &data);
            if said.is_ok() || live(&db)? != before {
                wrong.push(format!("{mode:?} {table}: {before:?} -> {:?}", live(&db)?));
            }
        }
    }
    check(wrong);
    Ok(())
}

#[test]
fn a_repeated_import_keeps_edits_made_in_between() -> Result<()> {
    let data = parsed(ImportSource::Cronometer, "cronometer")?;
    let mut wrong = vec![];
    for mode in [ImportMode::Skip, ImportMode::Replace] {
        let mut db = Database::open_in_memory()?;
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &data)?;
        let (entry, day): (i64, String) = db.conn().query_row(
            "SELECT id, date FROM diary_entries WHERE deleted_at IS NULL ORDER BY id LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let date = day.parse()?;
        db.set_serving(entry, 2.0, 777.0, None)?;
        rewrite_note(&db)?;
        // 2026-05-07 has an imported weight, which the user corrects by hand.
        let weighed: NaiveDate = "2026-05-07".parse()?;
        correct_weight(&db, "2026-05-07")?;
        let count = live(&db)?;
        let done = persist_import(&mut db, ImportSource::Cronometer, mode, &data)?;
        let grams: Vec<f64> = db
            .get_diary_entries(date)?
            .iter()
            .map(|e| e.gram_weight)
            .collect();
        if !grams.contains(&777.0) {
            wrong.push(format!("{mode:?}: edited serving gone, day now {grams:?}"));
        }
        let note = db.get_note(NOTED.parse()?);
        if note.as_deref() != Some("My own words") {
            wrong.push(format!("{mode:?}: note now {note:?}"));
        }
        let weight = db.get_weight(weighed);
        if weight != Some(64.3) {
            wrong.push(format!("{mode:?}: weight now {weight:?}"));
        }
        if mode == ImportMode::Skip && live(&db)? != count {
            wrong.push(format!("Skip added rows: {count:?} -> {:?}", live(&db)?));
        }
        println!("{mode:?} {:?} replaced {:?}", done.counts, done.replaced);
    }
    check(wrong);
    Ok(())
}

#[test]
fn replacing_an_import_counts_what_it_kept() -> Result<()> {
    let day = "2026-02-03".parse()?;
    let data = parse_import(
        ImportSource::Loseit,
        HashMap::from([
            (
                "food-logs.csv".to_owned(),
                "Date,Name,Meal,Quantity,Units,Calories\n\
                 02/03/2026,Milk,Lunch,250,g,100\n\
                 02/03/2026,Bread,Lunch,50,g,120\n\
                 02/03/2026,Apple,Lunch,150,g,80\n"
                    .to_owned(),
            ),
            (
                "exercise-logs.csv".to_owned(),
                "Date,Name,Type,Quantity,Units,Calories\n\
                 02/03/2026,Walk,Exercise,60,Minutes,300\n\
                 02/03/2026,Swim,Exercise,30,Minutes,200\n"
                    .to_owned(),
            ),
        ]),
    );
    for older in [false, true] {
        let mut db = Database::open_in_memory()?;
        persist_import(&mut db, ImportSource::Loseit, ImportMode::Skip, &data)?;
        if older {
            // Nutriterm 0.6.1 numbered the rows of the file.
            db.conn().execute_batch(
                "UPDATE import_batches SET file_summary='{}';
                 UPDATE diary_entries SET import_external_id='2026-02-03|' || id;
                 UPDATE activity_entries SET import_external_id='2026-02-03|' || id;",
            )?;
        }
        for entry in db.get_diary_entries(day)? {
            match entry.food_name.as_str() {
                "Milk" => db.set_serving(entry.id, 1.0, 500.0, None)?,
                "Bread" => assert!(db.move_diary_entry(entry.id, "Dinner")?),
                _ => (),
            }
        }
        for activity in db.activities_on(day)? {
            if activity.name == "Walk" {
                db.update_activity(activity.id, "Walk", 250, true)?;
            }
        }
        let done = persist_import(&mut db, ImportSource::Loseit, ImportMode::Replace, &data)?;
        assert_eq!(done.kept.diary_entries, 2, "older {older}");
        assert_eq!(done.kept.activity_entries, 1, "older {older}");
        assert_eq!(done.replaced.diary_entries, 1, "older {older}");
        let mut food: Vec<_> = db
            .get_diary_entries(day)?
            .into_iter()
            .map(|e| (e.food_name, e.meal, e.gram_weight))
            .collect();
        food.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            food,
            [
                ("Apple".to_owned(), "Lunch".to_owned(), 150.0),
                ("Bread".to_owned(), "Dinner".to_owned(), 50.0),
                ("Milk".to_owned(), "Lunch".to_owned(), 500.0),
            ],
            "older {older}"
        );
        let mut kcal: Vec<_> = db.activities_on(day)?.iter().map(|a| a.kcal).collect();
        kcal.sort();
        assert_eq!(kcal, [200, 250], "older {older}");
    }
    Ok(())
}

#[test]
fn undoing_an_import_keeps_what_the_user_changed_since() -> Result<()> {
    let data = parsed(ImportSource::Cronometer, "cronometer")?;
    let mut db = Database::open_in_memory()?;
    let batch = persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &data)?;
    let (entry, day): (i64, String) = db.conn().query_row(
        "SELECT id, date FROM diary_entries WHERE deleted_at IS NULL ORDER BY id LIMIT 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    db.set_serving(entry, 2.0, 777.0, None)?;
    rewrite_note(&db)?;
    correct_weight(&db, "2026-05-07")?;
    undo_import(&mut db, &batch.batch_id)?;
    let mut wrong = vec![];
    if db.get_weight("2026-05-07".parse()?).is_none() {
        wrong.push("corrected weight removed".to_owned());
    }
    if db.get_diary_entries(day.parse()?)?.is_empty() {
        wrong.push("edited serving removed".to_owned());
    }
    if db.get_note(NOTED.parse()?).is_none() {
        wrong.push("rewritten note removed".to_owned());
    }
    check(wrong);
    Ok(())
}

#[test]
fn a_failed_import_gives_its_own_reason() -> Result<()> {
    let data = parsed(ImportSource::Mfp, "mfp")?;
    let mut db = Database::open_in_memory()?;
    db.conn().execute_batch(
        "CREATE TEMP TRIGGER fail BEFORE INSERT ON diary_entries
         BEGIN SELECT RAISE(ABORT, 'no room for the entry'); END;
         CREATE TEMP TRIGGER fail_log BEFORE INSERT ON import_batches
         WHEN NEW.status = 'failed'
         BEGIN SELECT RAISE(ABORT, 'no room for the log'); END;",
    )?;
    let said = persist_import(&mut db, ImportSource::Mfp, ImportMode::Skip, &data);
    let said = format!("{:#}", said.unwrap_err());
    assert!(said.contains("no room for the entry"), "{said}");
    Ok(())
}

#[test]
fn a_refused_import_says_why_in_whole_sentences() -> Result<()> {
    let mut db = Database::open_in_memory()?;
    for reason in ["Use YYYY-MM-DD for dates", "Use YYYY-MM-DD for dates."] {
        let mut data = ParsedImport::empty(ImportSource::Mfp);
        data.errors.push(Warning {
            file: "diary.csv".into(),
            row: 3,
            message: reason.into(),
        });
        let said = persist_import(&mut db, ImportSource::Mfp, ImportMode::Skip, &data);
        assert_eq!(
            said.unwrap_err().to_string(),
            "diary.csv:3 — Use YYYY-MM-DD for dates. No records imported."
        );
    }
    Ok(())
}

/// A phone stops syncing the whole diary at one value past these limits.
#[test]
fn a_file_with_an_impossible_amount_is_refused() -> Result<()> {
    let food = "date,food,grams,kcal\n2026-02-03,Rice,";
    let run = "date,activity,burned_kcal\n2026-02-03,Run,";
    let mfp = "Date,Exercise,Exercise Calories\n2026-02-03,Run,";
    let read = |source, name: &str, text: String| {
        parse_import(source, HashMap::from([(name.to_owned(), text)]))
    };
    for (source, name, text, fits, past) in [
        (ImportSource::Csv, "food.csv", food, "100000,9", "100001,9"),
        (ImportSource::Csv, "food.csv", food, "0.001,1", "0.0005,1"),
        (ImportSource::Csv, "run.csv", run, "10000000", "10000001"),
        (
            ImportSource::Mfp,
            "Exercise-Summary.csv",
            mfp,
            "10000000",
            "10000001",
        ),
    ] {
        let good = read(source, name, format!("{text}{fits}\n"));
        assert!(good.errors.is_empty(), "{fits}: {:?}", good.errors);
        assert_eq!(good.diary_entries.len() + good.activity_entries.len(), 1);
        let bad = read(source, name, format!("{text}{past}\n"));
        assert_eq!(bad.errors.len(), 1, "{past}");
        assert_eq!(bad.errors[0].row, 2, "{past}");
    }
    Ok(())
}

/// Progress goes straight to stderr, so this runs itself in a process of its
/// own to see it.
#[test]
fn a_quiet_import_prints_nothing() -> Result<()> {
    const QUIET: &str = "NUTRITERM_TEST_QUIET_IMPORT";
    if let Some(quiet) = std::env::var_os(QUIET) {
        nutriterm::import::set_quiet(quiet == "1");
        let db = Database::open_in_memory()?;
        let zip = concat!(env!("CARGO_MANIFEST_DIR"), "/data/sr_legacy.zip");
        let zip = std::fs::File::open(zip)?;
        return nutriterm::import::sr_legacy::import_from_zip(db.conn(), zip);
    }
    let printed = |quiet: &str| -> Result<String> {
        let run = std::process::Command::new(std::env::current_exe()?)
            .args(["--exact", "a_quiet_import_prints_nothing", "--nocapture"])
            .env(QUIET, quiet)
            .output()?;
        let said = String::from_utf8(run.stdout)?;
        let printed = String::from_utf8(run.stderr)?;
        anyhow::ensure!(said.contains("1 passed"), "{said}{printed}");
        Ok(printed)
    };
    let usual = printed("0")?;
    assert!(usual.contains("Rebuilding search index... done"), "{usual}");
    assert_eq!(printed("1")?, "");
    Ok(())
}

#[test]
fn an_import_waits_for_another_program() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().to_owned();
    let mut db = Database::open(Some(&path))?;
    let data = parsed(ImportSource::Mfp, "mfp")?;
    let other = Database::open(Some(&path))?;
    let writing = other.write_transaction()?;
    other.log_water("2026-01-01".parse()?, 250)?;
    std::thread::scope(|scope| -> Result<()> {
        let import = scope.spawn(|| {
            let done = persist_import(&mut db, ImportSource::Mfp, ImportMode::Skip, &data)?;
            undo_import(&mut db, &done.batch_id)
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!import.is_finished(), "it didn't have to wait");
        writing.commit()?;
        let undone = import.join().unwrap()?;
        assert!(undone.diary_entries > 0);
        Ok(())
    })
}
