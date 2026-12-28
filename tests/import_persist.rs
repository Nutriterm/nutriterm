//! Integration tests for `import_csv::persist::persist_import` and
//! `undo_import` against a real in-memory SQLite. Catches the SQL
//! semantics the unit-test mocks don't (ON CONFLICT DO NOTHING,
//! soft-delete in Replace mode, batch_id propagation, foreign-key
//! resolution between custom_foods and diary_entries).

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use nutriterm::db::Database;
use nutriterm::import_csv::{
    parse_import,
    persist::{persist_import, undo_import, ImportMode},
    ImportSource,
};

fn fixture_dir(source: &str, set: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/imports")
        .join(source)
        .join(set)
}

fn load_files(source: &str, set: &str) -> HashMap<String, String> {
    let dir = fixture_dir(source, set);
    let mut out = HashMap::new();
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".csv") {
            continue;
        }
        out.insert(name, fs::read_to_string(&path).unwrap());
    }
    out
}

/// Seed the nutrients table so the food_nutrients FK doesn't trip
/// on inserts. Only the macros are needed for the minimal fixtures.
fn seed_nutrients(db: &Database) {
    for (id, name, unit) in [
        (1008, "Energy", "KCAL"),
        (1003, "Protein", "G"),
        (1004, "Fat", "G"),
        (1005, "Carbs", "G"),
        (1079, "Fiber", "G"),
        (1087, "Calcium", "MG"),
        (1089, "Iron", "MG"),
        (1093, "Sodium", "MG"),
        (1162, "Vitamin C", "MG"),
        (1253, "Cholesterol", "MG"),
        (1258, "Saturated", "G"),
        (2000, "Sugars", "G"),
    ] {
        db.conn()
            .execute(
                "INSERT OR IGNORE INTO nutrients (id, name, unit) VALUES (?1, ?2, ?3)",
                rusqlite::params![id, name, unit],
            )
            .unwrap();
    }
}

fn count(db: &Database, table: &str, where_clause: &str) -> i64 {
    let sql = format!("SELECT COUNT(*) FROM {} WHERE {}", table, where_clause);
    db.conn().query_row(&sql, [], |r| r.get(0)).unwrap()
}

fn open_db() -> Database {
    let db = Database::open_in_memory().unwrap();
    seed_nutrients(&db);
    db
}

// ── Cronometer minimal — full happy path ────────────────────────────

#[test]
fn cronometer_minimal_persist_skip_inserts_every_table() {
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    let result = persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed)
        .expect("persist succeeds");

    // Per the minimal fixture (4 diary rows, 6 unique foods, 2
    // weights, 1 body fat, 2 activities, 2 notes, 2 daily_meals).
    assert_eq!(result.counts.diary_entries, 4);
    assert_eq!(result.counts.custom_foods, 6);
    assert_eq!(result.counts.weight_log, 2);
    assert_eq!(result.counts.body_fat_log, 1);
    assert_eq!(result.counts.activity_entries, 2);
    assert_eq!(result.counts.daily_notes, 2);
    assert_eq!(result.counts.daily_meals, 2);

    // Batch row was created and marked success.
    let status: String = db
        .conn()
        .query_row(
            "SELECT status FROM import_batches WHERE id = ?1",
            rusqlite::params![result.batch_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "success");

    // file_summary populated (not the empty default).
    let summary: String = db
        .conn()
        .query_row(
            "SELECT file_summary FROM import_batches WHERE id = ?1",
            rusqlite::params![result.batch_id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(summary.contains("\"diary_entries\":4"));
}

#[test]
fn cronometer_minimal_persist_tags_every_row_with_provenance() {
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    let result =
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();

    // Every imported row in every table carries (source, batch_id).
    for table in [
        "diary_entries",
        "weight_log",
        "body_fat_log",
        "activity_entries",
        "daily_notes",
        "daily_meals",
        "foods",
    ] {
        let total = count(&db, table, "import_source IS NOT NULL");
        assert!(
            total > 0,
            "{} should have imported rows with import_source",
            table
        );
        let mismatched = count(
            &db,
            table,
            &format!(
                "import_source IS NOT NULL AND (import_source != 'cronometer' OR import_batch_id != '{}')",
                result.batch_id
            ),
        );
        assert_eq!(
            mismatched, 0,
            "{} has rows with mismatched provenance",
            table
        );
    }
}

// ── Skip mode — re-import is a no-op ────────────────────────────────

#[test]
fn skip_mode_second_import_is_a_no_op() {
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    let first =
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();
    let second =
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();

    // Second batch's counts are zero (everything collided on the
    // partial unique index).
    assert_eq!(second.counts.diary_entries, 0);
    assert_eq!(second.counts.custom_foods, 0);
    assert_eq!(second.counts.weight_log, 0);
    assert_eq!(second.counts.body_fat_log, 0);
    assert_eq!(second.counts.activity_entries, 0);

    // Total row counts haven't changed: only the first batch's rows exist.
    let diary_total = count(&db, "diary_entries", "deleted_at IS NULL");
    assert_eq!(diary_total, first.counts.diary_entries as i64);
}

// ── Replace mode — old imports get tombstoned ───────────────────────

#[test]
fn replace_mode_soft_deletes_prior_imports_in_date_range() {
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    let first =
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();
    let second = persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Replace,
        &parsed,
    )
    .unwrap();

    // First batch's diary rows are tombstoned.
    let first_alive = count(
        &db,
        "diary_entries",
        &format!(
            "import_batch_id = '{}' AND deleted_at IS NULL",
            first.batch_id
        ),
    );
    assert_eq!(first_alive, 0, "Replace should tombstone first batch");
    // The rows the new file still has came back in place, now under
    // the new batch, rather than as duplicates.
    let second_alive = count(
        &db,
        "diary_entries",
        &format!(
            "import_batch_id = '{}' AND deleted_at IS NULL",
            second.batch_id
        ),
    );
    assert_eq!(second_alive, 4);
    assert_eq!(count(&db, "diary_entries", "1 = 1"), 4, "no duplicate rows");
}

// ── Append mode — same data inserted twice without dedupe ───────────

#[test]
fn append_mode_inserts_without_dedupe() {
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    let _ = persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();
    let appended = persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Append,
        &parsed,
    )
    .unwrap();

    assert!(
        appended.counts.diary_entries > 0,
        "Append should insert even with prior imports present"
    );
    // Total live diary rows = first batch + appended.
    let total = count(&db, "diary_entries", "deleted_at IS NULL");
    assert_eq!(total, 4 + appended.counts.diary_entries as i64);
}

// ── Undo — clean removal of a single batch ──────────────────────────

#[test]
fn undo_import_tombstones_only_the_named_batch() {
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    let first =
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();
    // Second import (different mode just to vary) — append so rows
    // aren't deduped against the first.
    let second = persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Append,
        &parsed,
    )
    .unwrap();

    // Sanity: both batches have live rows.
    assert!(
        count(
            &db,
            "diary_entries",
            &format!(
                "import_batch_id = '{}' AND deleted_at IS NULL",
                first.batch_id
            )
        ) > 0
    );
    assert!(
        count(
            &db,
            "diary_entries",
            &format!(
                "import_batch_id = '{}' AND deleted_at IS NULL",
                second.batch_id
            )
        ) > 0
    );

    let undone = undo_import(&mut db, &first.batch_id).unwrap();
    assert!(
        undone.diary_entries > 0,
        "undo should soft-delete diary rows"
    );

    // First batch's rows are now tombstoned, second batch's are intact.
    assert_eq!(
        count(
            &db,
            "diary_entries",
            &format!(
                "import_batch_id = '{}' AND deleted_at IS NULL",
                first.batch_id
            )
        ),
        0
    );
    assert!(
        count(
            &db,
            "diary_entries",
            &format!(
                "import_batch_id = '{}' AND deleted_at IS NULL",
                second.batch_id
            )
        ) > 0
    );
}

// ── Diary entries reference the right custom_food via food_id ───────

#[test]
fn diary_entries_link_to_their_custom_foods_via_food_id() {
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    let _ = persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();

    // Every imported diary row's food_id should resolve to an
    // imported foods row from the same batch.
    let orphans: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM diary_entries d
              WHERE d.import_source = 'cronometer'
                AND NOT EXISTS (
                  SELECT 1 FROM foods f
                   WHERE f.id = d.food_id AND f.import_source = 'cronometer'
                )",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        orphans, 0,
        "every imported diary row should link to a food row"
    );
}

// ── MFP minimal — synthetic foods + meal slot from source ───────────

#[test]
fn mfp_minimal_persists_synthetic_meal_foods_correctly() {
    let mut db = open_db();
    let parsed = parse_import(ImportSource::Mfp, load_files("mfp", "minimal"));
    let result = persist_import(&mut db, ImportSource::Mfp, ImportMode::Skip, &parsed)
        .expect("persist succeeds");

    // 3 (date, meal) rows in the fixture → 3 synthetic foods + 3 diary entries.
    assert_eq!(result.counts.diary_entries, 3);
    assert_eq!(result.counts.custom_foods, 3);
    assert_eq!(result.counts.weight_log, 1);
    assert_eq!(result.counts.activity_entries, 2);

    // Meal slots came straight from the source (no Cronometer Import).
    let cron_import_meal: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM diary_entries WHERE meal = 'Cronometer Import'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        cron_import_meal, 0,
        "MFP should NOT use the Cronometer Import meal"
    );
}

// ── LoseIt minimal — meal slot + lbs→kg ─────────────────────────────

#[test]
fn loseit_minimal_persists_with_correct_meal_slots_and_kg() {
    let mut db = open_db();
    let parsed = parse_import(ImportSource::Loseit, load_files("loseit", "minimal"));
    let result = persist_import(&mut db, ImportSource::Loseit, ImportMode::Skip, &parsed).unwrap();

    assert_eq!(result.counts.diary_entries, 4);
    assert_eq!(result.counts.weight_log, 1);
    assert_eq!(result.counts.activity_entries, 2);
    assert_eq!(result.counts.daily_notes, 1);

    // Weight should be in kg, not lbs (189 → 85.73)
    let weight: f64 = db
        .conn()
        .query_row(
            "SELECT weight FROM weight_log WHERE import_source = 'loseit' LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        (weight - 85.73).abs() < 0.01,
        "expected ~85.73 kg, got {}",
        weight
    );
}

// ── Empty parsed import — graceful no-op ────────────────────────────

#[test]
fn empty_parsed_import_creates_batch_with_zero_counts() {
    let mut db = open_db();
    let empty_files: HashMap<String, String> = HashMap::new();
    let parsed = parse_import(ImportSource::Cronometer, empty_files);
    let result =
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();

    assert_eq!(result.counts.diary_entries, 0);
    assert_eq!(result.counts.custom_foods, 0);

    // Batch row still landed, status='success'.
    let status: String = db
        .conn()
        .query_row(
            "SELECT status FROM import_batches WHERE id = ?1",
            rusqlite::params![result.batch_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "success");
}

// ── Manual rows (NULL provenance) untouched by import + undo ────────

#[test]
fn manual_rows_untouched_by_imports_or_undo() {
    let mut db = open_db();
    // Manual diary entry: no import_source, no batch.
    db.conn()
        .execute(
            "INSERT INTO foods (id, description, is_custom, created_at, updated_at)
         VALUES (1, 'Manual Food', 1, '2026-01-01', '2026-01-01')",
            [],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO diary_entries
            (date, meal, food_id, serving_qty, gram_weight, created_at, updated_at)
         VALUES ('2026-01-01', 'Snacks', 1, 1, 100, '2026-01-01', '2026-01-01')",
            [],
        )
        .unwrap();

    // Import then undo — neither should touch the manual row.
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    let r = persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();
    let _ = undo_import(&mut db, &r.batch_id).unwrap();

    let manual_alive: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM diary_entries
              WHERE import_source IS NULL AND deleted_at IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        manual_alive, 1,
        "manual diary row must survive both import and undo"
    );
}

// ── Helpers for hand-built imports ──────────────────────────────────

use std::collections::BTreeMap;

use nutriterm::import_csv::{ParsedCustomFood, ParsedDailyMeal, ParsedDiaryEntry, ParsedImport};

/// A small Cronometer-shaped import whose foods and diary rows are
/// all tagged with `tag`, so two calls with different tags look like
/// two different export files.
fn tagged_import(tag: &str, n: usize) -> ParsedImport {
    let mut p = ParsedImport::empty(ImportSource::Cronometer);
    for i in 0..n {
        let food_ext = format!("diary|{} food {}|1 serving", tag, i);
        p.custom_foods.push(ParsedCustomFood {
            external_id: food_ext.clone(),
            name: format!("{} food {}", tag, i),
            serving_description: "1 serving".to_string(),
            comments: None,
            category: None,
            nutrients: BTreeMap::from([
                ("1008".to_string(), 100.0 + i as f64),
                ("1003".to_string(), 10.0),
            ]),
        });
        p.diary_entries.push(ParsedDiaryEntry {
            external_id: format!("2026-02-01|{}|{}", tag, i),
            date: "2026-02-01".to_string(),
            meal: "Cronometer Import".to_string(),
            food_external_id: food_ext,
            qty: 1.0,
            gram_weight: 100.0,
            logged_at: None,
        });
    }
    p
}

/// (import_external_id → foods.id) for every live imported food.
fn imported_food_ids(db: &Database) -> BTreeMap<String, i64> {
    let mut stmt = db
        .conn()
        .prepare(
            "SELECT import_external_id, id FROM foods
              WHERE import_source IS NOT NULL AND deleted_at IS NULL",
        )
        .unwrap();
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    rows
}

/// Live imported diary rows whose food is missing or tombstoned.
fn diary_rows_without_a_live_food(db: &Database) -> i64 {
    db.conn()
        .query_row(
            "SELECT COUNT(*) FROM diary_entries d
              WHERE d.import_source IS NOT NULL AND d.deleted_at IS NULL
                AND NOT EXISTS (
                  SELECT 1 FROM foods f WHERE f.id = d.food_id AND f.deleted_at IS NULL
                )",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

// ── Imported food ids: deterministic, custom-food shaped ────────────

#[test]
fn a_second_import_with_different_foods_keeps_every_food_and_entry() {
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();

    let later = tagged_import("Later", 3);
    let second =
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &later).unwrap();

    assert_eq!(
        second.counts.custom_foods, 3,
        "the new file's foods must be stored"
    );
    assert_eq!(
        second.counts.diary_entries, 3,
        "the new file's diary rows must be stored"
    );
    // Each new diary row points at the food it was logged against.
    let names: Vec<String> = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT f.description FROM diary_entries d JOIN foods f ON f.id = d.food_id
                  WHERE d.import_batch_id = ?1 ORDER BY f.description",
            )
            .unwrap();
        let rows = stmt
            .query_map(rusqlite::params![second.batch_id], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        rows
    };
    assert_eq!(names, vec!["Later food 0", "Later food 1", "Later food 2"]);
    assert_eq!(diary_rows_without_a_live_food(&db), 0);
}

#[test]
fn imported_food_ids_are_deterministic_negative_and_clear_of_manual_ids() {
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );

    let mut a = open_db();
    let manual = a
        .create_custom_food("Manual oats", 380.0, 13.0, 67.0, 7.0)
        .unwrap();
    assert_eq!(manual, -1);
    let recipe = a
        .create_recipe("Manual recipe", &[(manual, 50.0)], 1.0)
        .unwrap();
    assert_eq!(recipe, -2);
    persist_import(&mut a, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();

    let mut b = open_db();
    persist_import(&mut b, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();

    let ids_a = imported_food_ids(&a);
    let ids_b = imported_food_ids(&b);
    assert_eq!(ids_a.len(), 6);
    assert_eq!(
        ids_a, ids_b,
        "the same (source, external id) must map to the same id"
    );
    for (ext, id) in &ids_a {
        assert!(*id < 0, "{ext} got non-custom id {id}");
        assert!(*id != manual && *id != recipe, "{ext} reused a manual id");
    }

    // The manual allocator keeps counting down from where it was,
    // not from below the imported ids.
    let next = a
        .create_custom_food("Manual rice", 360.0, 7.0, 79.0, 1.0)
        .unwrap();
    assert_eq!(next, -3);
}

#[test]
fn imported_food_id_is_stable_in_its_band_and_keyed_by_source() {
    use nutriterm::db::{IMPORTED_FOOD_ID_SPAN, IMPORTED_FOOD_ID_TOP};
    use nutriterm::import_csv::persist::imported_food_id;

    let a = imported_food_id("cronometer", "food_export|71233903");
    assert_eq!(a, imported_food_id("cronometer", "food_export|71233903"));
    assert_ne!(a, imported_food_id("mfp", "food_export|71233903"));
    assert_ne!(a, imported_food_id("cronometer", "food_export|71233904"));
    for id in [
        a,
        imported_food_id("", ""),
        imported_food_id("loseit", &"x".repeat(500)),
    ] {
        assert!(id <= IMPORTED_FOOD_ID_TOP, "{id} above the band");
        assert!(
            id > IMPORTED_FOOD_ID_TOP - IMPORTED_FOOD_ID_SPAN,
            "{id} below the band"
        );
    }
}

// ── Append mode keeps diary rows whose food already exists ──────────

#[test]
fn append_mode_twice_keeps_every_diary_entry_without_duplicating_foods() {
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    let first = persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Append,
        &parsed,
    )
    .unwrap();
    let second = persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Append,
        &parsed,
    )
    .unwrap();

    assert_eq!(first.counts.diary_entries, 4);
    assert_eq!(
        second.counts.diary_entries, 4,
        "second append dropped diary rows"
    );
    assert_eq!(count(&db, "diary_entries", "deleted_at IS NULL"), 8);
    // Foods are identified by (source, external id), so appending the
    // same export again logs against the same six foods.
    assert_eq!(
        count(
            &db,
            "foods",
            "import_source IS NOT NULL AND deleted_at IS NULL"
        ),
        6
    );
    assert_eq!(diary_rows_without_a_live_food(&db), 0);
}

#[test]
fn undoing_an_import_keeps_foods_a_later_import_still_uses() {
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    let first =
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();
    let second = persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Append,
        &parsed,
    )
    .unwrap();
    assert_eq!(second.counts.diary_entries, 4);

    undo_import(&mut db, &first.batch_id).unwrap();

    assert_eq!(count(&db, "diary_entries", "deleted_at IS NULL"), 4);
    assert_eq!(
        diary_rows_without_a_live_food(&db),
        0,
        "undo orphaned the later import"
    );
}

// ── Nutrients of imported custom foods are stored ───────────────────

#[test]
fn imported_custom_foods_keep_their_nutrients() {
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();

    let id: i64 = db
        .conn()
        .query_row(
            "SELECT id FROM foods
             WHERE description = 'Chicken Breast, Cooked' AND import_source = 'cronometer'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let amount = |nid: i64| -> Option<f64> {
        db.conn()
            .query_row(
                "SELECT amount FROM food_nutrients WHERE food_id = ?1 AND nutrient_id = ?2",
                rusqlite::params![id, nid],
                |r| r.get(0),
            )
            .ok()
    };
    assert_eq!(amount(1008), Some(165.0));
    assert_eq!(amount(1003), Some(31.0));
    assert_eq!(amount(1004), Some(3.6));
    assert_eq!(amount(1093), Some(74.0));

    // The diary totals for the day add up to what Cronometer logged:
    // chicken 165 kcal + two apples 190 kcal.
    let day = chrono::NaiveDate::from_ymd_opt(2025, 5, 10).unwrap();
    let totals = db.daily_macro_totals(day).unwrap();
    assert!(
        (totals.calories - 355.0).abs() < 1e-6,
        "calories {}",
        totals.calories
    );
    assert!(
        (totals.protein - 32.0).abs() < 1e-6,
        "protein {}",
        totals.protein
    );

    // The food carries its serving so it can be logged again.
    let portion: (String, f64) = db
        .conn()
        .query_row(
            "SELECT description, gram_weight FROM food_portions WHERE food_id = ?1",
            rusqlite::params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(portion, ("100.00 g".to_string(), 100.0));

    // And it turns up in search, as the user's own food.
    let hits = db.search_foods("chicken breast", 20);
    assert!(
        hits.iter().any(|(hit, _, _)| *hit == id),
        "not searchable: {hits:?}"
    );
}

#[test]
fn imported_nutrients_survive_a_database_without_nutrient_definitions() {
    // A database that never imported the USDA tables has no nutrient
    // definitions. The core macros must still land.
    let mut db = Database::open_in_memory().unwrap();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();
    let day = chrono::NaiveDate::from_ymd_opt(2025, 5, 10).unwrap();
    let totals = db.daily_macro_totals(day).unwrap();
    assert!(
        (totals.calories - 355.0).abs() < 1e-6,
        "calories {}",
        totals.calories
    );
}

// ── Replace mode and re-imports put the rows back ───────────────────

#[test]
fn replace_mode_leaves_the_new_files_rows_live() {
    let entry_ids = |db: &Database| -> Vec<i64> {
        let mut stmt = db
            .conn()
            .prepare("SELECT id FROM diary_entries WHERE deleted_at IS NULL ORDER BY 1")
            .unwrap();
        let ids = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        ids
    };
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();
    let before = entry_ids(&db);
    let replaced = persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Replace,
        &parsed,
    )
    .unwrap();
    assert_eq!(entry_ids(&db), before);

    // Foods the replaced rows didn't use were never retired, so they
    // keep the first import's batch; all six stay live.
    assert_eq!(
        count(
            &db,
            "foods",
            "import_source IS NOT NULL AND deleted_at IS NULL"
        ),
        6
    );
    for (table, expected) in [
        ("diary_entries", 4),
        ("weight_log", 2),
        ("body_fat_log", 1),
        ("activity_entries", 2),
        ("daily_notes", 2),
        ("daily_meals", 2),
    ] {
        let live = count(
            &db,
            table,
            &format!(
                "import_batch_id = '{}' AND deleted_at IS NULL",
                replaced.batch_id
            ),
        );
        assert_eq!(live, expected, "{table}: Replace left the new rows deleted");
    }
    assert_eq!(replaced.counts.diary_entries, 4);
    assert_eq!(diary_rows_without_a_live_food(&db), 0);
}

#[test]
fn replace_mode_drops_rows_the_new_file_no_longer_has() {
    let mut db = open_db();
    let full = tagged_import("Food", 3);
    persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &full).unwrap();

    let mut trimmed = tagged_import("Food", 3);
    trimmed.diary_entries.truncate(2);
    persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Replace,
        &trimmed,
    )
    .unwrap();

    assert_eq!(count(&db, "diary_entries", "deleted_at IS NULL"), 2);
    assert_eq!(count(&db, "diary_entries", "deleted_at IS NOT NULL"), 1);
}

#[test]
fn replace_after_undo_brings_the_rows_back() {
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    let first =
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();
    undo_import(&mut db, &first.batch_id).unwrap();
    let again = persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Replace,
        &parsed,
    )
    .unwrap();

    assert_eq!(again.counts.diary_entries, 4);
    assert_eq!(again.counts.custom_foods, 6);
    assert_eq!(count(&db, "diary_entries", "deleted_at IS NULL"), 4);
    assert_eq!(count(&db, "weight_log", "deleted_at IS NULL"), 2);
    assert_eq!(diary_rows_without_a_live_food(&db), 0);
}

#[test]
fn skip_after_undo_brings_the_rows_back() {
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    let first =
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();
    let ids_before = count(&db, "diary_entries", "1 = 1");
    undo_import(&mut db, &first.batch_id).unwrap();
    let again =
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();

    assert_eq!(again.counts.diary_entries, 4);
    assert_eq!(count(&db, "diary_entries", "deleted_at IS NULL"), 4);
    assert_eq!(count(&db, "weight_log", "deleted_at IS NULL"), 2);
    assert_eq!(
        count(&db, "diary_entries", "1 = 1"),
        ids_before,
        "revived in place, not inserted again"
    );
    assert_eq!(diary_rows_without_a_live_food(&db), 0);
}

#[test]
fn skip_leaves_an_imported_row_the_user_deleted() {
    // Skip never overwrites what the user did: a row they deleted
    // (its import not undone) stays deleted.
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();
    let deleted_id: i64 = db
        .conn()
        .query_row(
            "SELECT id FROM diary_entries ORDER BY id LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    db.delete_diary_entry(deleted_id).unwrap();

    let again =
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();

    assert_eq!(again.counts.diary_entries, 0);
    assert_eq!(count(&db, "diary_entries", "deleted_at IS NULL"), 3);
    assert_eq!(
        count(
            &db,
            "diary_entries",
            &format!("id = {deleted_id} AND deleted_at IS NOT NULL")
        ),
        1
    );
}

#[test]
fn replace_keeps_foods_that_older_diary_rows_still_use() {
    let mut db = open_db();
    let mut older = tagged_import("Old", 2);
    for e in &mut older.diary_entries {
        e.date = "2025-01-01".to_string();
        e.external_id = e.external_id.replace("2026-02-01", "2025-01-01");
    }
    persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &older).unwrap();
    // A later export covering a different date range replaces its
    // own range only; January 2025 still points at its foods.
    persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Replace,
        &tagged_import("New", 1),
    )
    .unwrap();

    assert_eq!(count(&db, "diary_entries", "deleted_at IS NULL"), 3);
    assert_eq!(diary_rows_without_a_live_food(&db), 0);
}

// ── Replace and undo retire only what they displaced ────────────────

#[test]
fn replace_keeps_unlogged_foods_from_another_import() {
    let mut db = open_db();
    let mut list = tagged_import("List", 2);
    list.diary_entries.clear();
    persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &list).unwrap();
    let mut old_day = tagged_import("Old", 1);
    persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Skip,
        &old_day,
    )
    .unwrap();

    // The same day again from a newer export with a different food.
    old_day = tagged_import("New", 1);
    persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Replace,
        &old_day,
    )
    .unwrap();

    let live: Vec<String> = imported_food_ids(&db).into_keys().collect();
    assert!(
        live.iter().filter(|k| k.contains("List food")).count() == 2,
        "the unlogged list lost foods: {live:?}"
    );
    assert!(
        !live.iter().any(|k| k.contains("Old food")),
        "the displaced row's food should go: {live:?}"
    );
    assert!(live.iter().any(|k| k.contains("New food")));
}

#[test]
fn replace_keeps_a_meal_slot_with_entries_logged_by_hand() {
    let mut db = open_db();
    let mut first = tagged_import("A", 1);
    first.daily_meals.push(ParsedDailyMeal {
        external_id: "2026-02-01|Supper".into(),
        date: "2026-02-01".into(),
        meal_name: "Supper".into(),
    });
    persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &first).unwrap();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 2, 1).unwrap();
    let food_id = *imported_food_ids(&db).values().next().unwrap();
    db.add_diary_entry(day, "Supper", food_id, 1.0, None, 100.0)
        .unwrap();

    persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Replace,
        &tagged_import("A", 1),
    )
    .unwrap();

    assert_eq!(
        count(
            &db,
            "daily_meals",
            "date = '2026-02-01' AND meal_name = 'Supper' AND deleted_at IS NULL"
        ),
        1,
        "the slot still holds an entry logged by hand"
    );
}

#[test]
fn undoing_the_last_user_of_a_food_whose_import_was_undone_retires_it() {
    // The first import's undo kept its foods because the second import
    // used them. Undoing the second frees them, so they go too.
    let mut db = open_db();
    let parsed = parse_import(
        ImportSource::Cronometer,
        load_files("cronometer", "minimal"),
    );
    let first =
        persist_import(&mut db, ImportSource::Cronometer, ImportMode::Skip, &parsed).unwrap();
    let second = persist_import(
        &mut db,
        ImportSource::Cronometer,
        ImportMode::Append,
        &parsed,
    )
    .unwrap();
    undo_import(&mut db, &first.batch_id).unwrap();
    assert!(!imported_food_ids(&db).is_empty());

    undo_import(&mut db, &second.batch_id).unwrap();

    assert_eq!(imported_food_ids(&db), BTreeMap::new());
}
