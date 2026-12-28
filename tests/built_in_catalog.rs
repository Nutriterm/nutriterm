//! `data/catalog.zip` must give the same foods as the USDA archives beside
//! it. After changing one of those, write it again with
//! `cargo test --release --test built_in_catalog -- --ignored`.
use std::collections::BTreeSet;
use std::fs::File;
use std::io::Write;

use anyhow::Result;
use nutriterm::db::Database;
use nutriterm::import::{ensure_bundled, fndds, sr_legacy, supplements};
use nutriterm::search::FoodSearch;
use rusqlite::types::Value;
use rusqlite::Connection;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/data");

fn add_archives(db: &Database) -> Result<()> {
    sr_legacy::import_from_zip(db.conn(), File::open(format!("{DATA}/sr_legacy.zip"))?)?;
    fndds::import_from_zip(db.conn(), File::open(format!("{DATA}/fndds.zip"))?)?;
    supplements::import_builtin(db.conn())
}

fn built_in() -> Result<Database> {
    let db = Database::open_in_memory()?;
    ensure_bundled(db.conn(), true)?;
    Ok(db)
}

/// Compares two diaries value by value and returns the number of rows.
fn same_rows(left: &Connection, right: &Connection, sql: &str) -> Result<usize> {
    let mut left = left.prepare(sql)?;
    let mut right = right.prepare(sql)?;
    let columns = left.column_count();
    let (mut left, mut right) = (left.query([])?, right.query([])?);
    let mut count = 0;
    loop {
        let (a, b) = (left.next()?, right.next()?);
        assert_eq!(a.is_some(), b.is_some(), "{sql}: after {count} rows");
        let (Some(a), Some(b)) = (a, b) else {
            return Ok(count);
        };
        for column in 0..columns {
            let (a, b): (Value, Value) = (a.get(column)?, b.get(column)?);
            assert_eq!(a, b, "{sql}: row {count}, column {column}");
        }
        count += 1;
    }
}

/// Every table there is, so that a new one can't be left out.
fn same_diaries(left: &Connection, right: &Connection) -> Result<()> {
    let tables: Vec<String> = left
        .prepare(
            "SELECT name FROM sqlite_schema
             WHERE type = 'table' AND name NOT GLOB 'foods_fts_*' ORDER BY name",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut filled = Vec::new();
    for table in &tables {
        let sql = match table.as_str() {
            "food_sources" => "SELECT id, code, name, version FROM food_sources ORDER BY id".into(),
            "foods_fts" => "SELECT rowid, * FROM foods_fts ORDER BY rowid".into(),
            "food_nutrients" => "SELECT * FROM food_nutrients ORDER BY food_id, nutrient_id".into(),
            // An import that adds no source still uses up a number.
            "sqlite_sequence" => {
                "SELECT * FROM sqlite_sequence WHERE name <> 'food_sources' ORDER BY name".into()
            }
            _ => format!("SELECT * FROM {table} ORDER BY rowid"),
        };
        filled.push((table.as_str(), same_rows(left, right, &sql)?));
    }
    for expected in [
        ("food_categories", 28),
        ("food_nutrients", 991_165),
        ("food_portions", 36_210),
        ("food_sources", 3),
        ("foods", 13_324),
        ("foods_fts", 13_324),
        ("nutrients", 477),
    ] {
        assert!(filled.contains(&expected), "{expected:?} not in {filled:?}");
    }
    Ok(())
}

fn found(db: &Database, query: &str) -> Vec<(i64, String)> {
    FoodSearch::new()
        .rank(query, db.search_foods(query, 50), 50)
        .into_iter()
        .map(|food| (food.food_id, food.description))
        .collect()
}

#[test]
fn the_built_in_catalog_is_what_the_usda_archives_give() -> Result<()> {
    let expected = Database::open_in_memory()?;
    add_archives(&expected)?;
    let db = built_in()?;
    same_diaries(db.conn(), expected.conn())?;

    // Every 20th word of the names, and what people type.
    let words: BTreeSet<String> = db
        .conn()
        .prepare("SELECT lower(description) FROM foods")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .iter()
        .flat_map(|name| name.split(|c: char| !c.is_alphanumeric()))
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    let typed = "banana/chicken breast/chicken breast raw/greek yogurt/milk/oat milk/eggs/\
        egg white/brown rice cooked/bread whole wheat/cheddar cheese/apple pie/coffee black/\
        peanut butter/salmon/olive oil/potatoes/sweet potato/pizza/vitamin d/omega 3/creatine/\
        ch/b/2% milk/avocado toast/berries";
    let sample = words.iter().map(String::as_str).step_by(20);
    let mut with_results = 0;
    for query in typed.split('/').chain(sample) {
        let results = found(&db, query);
        assert_eq!(results, found(&expected, query), "{query}");
        with_results += usize::from(!results.is_empty());
    }
    assert!(with_results > 150, "{with_results}");

    // Importing the same foods again changes nothing.
    add_archives(&db)?;
    same_diaries(db.conn(), expected.conn())
}

#[test]
fn own_foods_saved_first_stay_and_the_catalog_is_the_same() -> Result<()> {
    let db = Database::open_in_memory()?;
    let own = db.create_custom_food("Banana special", 123.0, 1.0, 2.0, 3.0)?;
    ensure_bundled(db.conn(), true)?;
    assert_eq!(db.get_food_macros(own)?.calories, 123.0);
    assert_eq!(db.get_food_portions(own)?.len(), 1);
    assert_eq!(found(&db, "banana special")[0].0, own);

    let other = built_in()?;
    for (sql, rows) in [
        ("SELECT * FROM foods WHERE id > 0 ORDER BY id", 13_324),
        (
            "SELECT * FROM food_nutrients WHERE food_id > 0 ORDER BY food_id, nutrient_id",
            991_165,
        ),
        (
            "SELECT * FROM food_portions WHERE food_id > 0 ORDER BY id",
            36_210,
        ),
    ] {
        assert_eq!(same_rows(db.conn(), other.conn(), sql)?, rows, "{sql}");
    }
    Ok(())
}

/// Up to 1.0's previews, an own food saved before the catalog left the survey
/// foods without the amounts of its nutrients.
#[test]
fn survey_foods_without_calories_get_them_back_once() -> Result<()> {
    const MILK: i64 = 175_306;
    let new = built_in()?;
    for version in [1, 2] {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join("diary");
        let day = "2031-04-01".parse()?;
        let db = Database::open(Some(&dir))?;
        let own = db.create_custom_food("Oats", 123.0, 1.0, 2.0, 3.0)?;
        ensure_bundled(db.conn(), true)?;
        db.add_diary_entry(day, "Lunch", MILK, 1.0, None, 100.0)?;
        db.conn().execute_batch(&format!(
            "DELETE FROM food_nutrients WHERE nutrient_id IN (1008, 1003, 1005, 1004, 1079, 2000, 1093)
               AND food_id IN (SELECT f.id FROM foods f JOIN food_sources s ON s.id = f.source_id
                               WHERE s.code = 'fndds');
             UPDATE food_nutrients SET amount = 7 WHERE food_id = {MILK} AND nutrient_id = 1087;
             UPDATE schema_version SET version = {version};"
        ))?;
        assert_eq!(db.get_food_macros(MILK)?.calories, 0.0);
        drop(db);

        if version == 1 {
            Database::upgrade_diary(&dir)?;
        }
        let db = Database::open(Some(&dir))?;
        assert_eq!(db.get_food_macros(MILK)?.calories, 52.0);
        assert_eq!(db.get_food_macros(own)?.calories, 123.0);
        let entries = db.get_diary_entries(day)?;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].gram_weight, 100.0);
        // An amount that is there is not replaced.
        let changed = "SELECT * FROM food_nutrients WHERE food_id > 0
             AND NOT (food_id = 175306 AND nutrient_id = 1087) ORDER BY food_id, nutrient_id";
        assert_eq!(same_rows(db.conn(), new.conn(), changed)?, 991_164);
        let kept: f64 = db.conn().query_row(
            "SELECT amount FROM food_nutrients WHERE food_id = 175306 AND nutrient_id = 1087",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(kept, 7.0);

        // The next start finds nothing to do, so it doesn't wait for a save.
        let _saving = db.write_transaction()?;
        let started = std::time::Instant::now();
        Database::open(Some(&dir))?;
        assert!(
            started.elapsed().as_secs() < 5,
            "waited for another program"
        );
    }
    Ok(())
}

/// Survey files give a nutrient's number instead of its id.
#[test]
fn survey_foods_imported_after_an_own_food_keep_their_calories() -> Result<()> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, text) in [
        (
            "nutrient.csv",
            "id,name,unit_name,nutrient_nbr,rank\n1008,Energy,KCAL,208,300\n\
             1003,Protein,G,203,600\n1087,\"Calcium, Ca\",MG,301,5300\n",
        ),
        (
            "food.csv",
            "fdc_id,data_type,description,food_category_id,publication_date\n\
             2999999,survey_fndds_food,Stew of next year,,2026-10-31\n",
        ),
        (
            "food_nutrient.csv",
            "id,fdc_id,nutrient_id,amount\n1,2999999,208,120\n2,2999999,203,7.5\n\
             3,2999999,301,40\n",
        ),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(text.as_bytes())?;
    }
    let file = zip.finish()?.into_inner();

    for catalog_first in [true, false] {
        let db = Database::open_in_memory()?;
        db.create_custom_food("Oats", 123.0, 1.0, 2.0, 3.0)?;
        if catalog_first {
            ensure_bundled(db.conn(), true)?;
        }
        fndds::import_from_zip(db.conn(), std::io::Cursor::new(&file))?;
        let amounts: Vec<(i64, f64)> = db
            .conn()
            .prepare(
                "SELECT nutrient_id, amount FROM food_nutrients n JOIN foods f ON f.id = n.food_id
                 WHERE f.source_food_id = '2999999' ORDER BY 1",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let expected = [(1003, 7.5), (1008, 120.0), (1087, 40.0)];
        assert_eq!(amounts, expected, "catalog first: {catalog_first}");
    }
    Ok(())
}

#[test]
fn a_diary_with_a_catalog_is_neither_changed_nor_locked() -> Result<()> {
    for downloaded in [true, false] {
        let dir = tempfile::tempdir()?;
        let path = dir.path().to_path_buf();
        let db = Database::open(Some(&path))?;
        if downloaded {
            db.conn().execute_batch(
                "INSERT INTO foods (id, description, brand) VALUES (3000000, 'Oats', 'Mill')",
            )?;
        } else {
            ensure_bundled(db.conn(), true)?;
        }
        let foods = db.food_count();
        // Another program that is writing doesn't hold up the check.
        let writer = Database::open(Some(&path))?;
        writer.conn().execute_batch("BEGIN IMMEDIATE")?;
        let changes = db.conn().total_changes();
        db.conn().busy_timeout(std::time::Duration::ZERO)?;
        ensure_bundled(db.conn(), true)?;
        assert_eq!(db.conn().total_changes(), changes);
        assert_eq!(db.food_count(), foods);
    }
    Ok(())
}

#[test]
fn setup_checks_foreign_keys_again_when_it_ends() -> Result<()> {
    let db = Database::open_in_memory()?;
    let conn = db.conn();
    let checked = || conn.query_row("PRAGMA foreign_keys", [], |row| row.get::<_, bool>(0));
    assert!(checked()?);
    conn.execute_batch(
        "CREATE TEMP TRIGGER fail BEFORE INSERT ON food_portions
         BEGIN SELECT RAISE(ABORT, 'full'); END",
    )?;
    assert!(ensure_bundled(conn, true).is_err());
    assert!(checked()?);
    assert_eq!(db.food_count(), 0);
    conn.execute_batch("DROP TRIGGER fail")?;
    ensure_bundled(conn, true)?;
    assert!(checked()?);
    let broken = conn.prepare("PRAGMA foreign_key_check")?.exists([])?;
    assert!(!broken);
    Ok(())
}

#[test]
#[ignore = "writes data/catalog.zip"]
fn write_the_built_in_catalog() -> Result<()> {
    let db = Database::open_in_memory()?;
    add_archives(&db)?;
    let conn = db.conn();
    let mut zip = zip::ZipWriter::new(File::create(format!("{DATA}/catalog.zip"))?);
    let options = zip::write::SimpleFileOptions::default().compression_level(Some(9));

    // The supplements keep their own file.
    for (name, sql) in [
        (
            "nutrients.csv",
            "SELECT id, name, unit, nutrient_nbr, display_order FROM nutrients ORDER BY id",
        ),
        (
            "categories.csv",
            "SELECT id, name FROM food_categories ORDER BY id",
        ),
        (
            "foods.csv",
            "SELECT f.id, f.description, f.category_id, s.code AS source, f.source_food_id
             FROM foods f JOIN food_sources s ON s.id = f.source_id
             WHERE s.code <> 'supplements' ORDER BY f.id",
        ),
        (
            "portions.csv",
            "SELECT iif(s.code = 'sr_legacy', p.id, NULL) AS id, p.food_id, p.amount, p.unit,
                    p.gram_weight, p.description
             FROM food_portions p JOIN foods f ON f.id = p.food_id
             JOIN food_sources s ON s.id = f.source_id
             WHERE s.code <> 'supplements' ORDER BY p.id",
        ),
    ] {
        zip.start_file(name, options)?;
        let mut csv = csv::Writer::from_writer(&mut zip);
        let mut query = conn.prepare(sql)?;
        csv.write_record(query.column_names())?;
        let columns = query.column_count();
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            for column in 0..columns {
                csv.write_field(match row.get(column)? {
                    Value::Null => String::new(),
                    Value::Integer(number) => number.to_string(),
                    Value::Real(number) => number.to_string(),
                    Value::Text(text) => text,
                    Value::Blob(_) => anyhow::bail!("Unexpected value in {name}"),
                })?;
            }
            csv.write_record(None::<&[u8]>)?;
        }
        csv.flush()?;
    }

    zip.start_file("amounts.csv", options)?;
    const AMOUNTS: &str = "FROM food_nutrients n JOIN foods f ON f.id = n.food_id
         JOIN food_sources s ON s.id = f.source_id WHERE s.code <> 'supplements'";
    let nutrients: Vec<i64> = conn
        .prepare(&format!(
            "SELECT DISTINCT n.nutrient_id {AMOUNTS} ORDER BY 1"
        ))?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    write!(zip, "food_id")?;
    for id in &nutrients {
        write!(zip, ",{id}")?;
    }
    let mut query = conn.prepare(&format!(
        "SELECT n.food_id, n.nutrient_id, n.amount {AMOUNTS} ORDER BY 1, 2"
    ))?;
    let mut rows = query.query([])?;
    let (mut food, mut column) = (0, nutrients.len());
    while let Some(row) = rows.next()? {
        let (id, nutrient, amount): (i64, i64, f64) = (row.get(0)?, row.get(1)?, row.get(2)?);
        if id != food {
            write!(zip, "{}\n{id}", ",".repeat(nutrients.len() - column))?;
            (food, column) = (id, 0);
        }
        let place = nutrients.iter().position(|id| *id == nutrient).unwrap();
        write!(zip, "{}{amount}", ",".repeat(place + 1 - column))?;
        column = place + 1;
    }
    writeln!(zip, "{}", ",".repeat(nutrients.len() - column))?;
    zip.finish()?;
    Ok(())
}
