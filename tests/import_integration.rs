//! Integration test for the USDA import pipeline.
//! Covers both the bundled archive and synthetic CSV fixtures.

use std::io::Write;

use rusqlite::Connection;

// We test using the import module's public functions directly via the connection.

fn setup_schema(conn: &Connection) {
    conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS schema_version (version INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS nutrients (
            id INTEGER PRIMARY KEY, name TEXT NOT NULL, unit TEXT NOT NULL,
            nutrient_nbr TEXT, display_order INTEGER DEFAULT 999
        );
        CREATE TABLE IF NOT EXISTS food_categories (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS food_sources (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            code TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
            version TEXT, imported_at TEXT
        );
        CREATE TABLE IF NOT EXISTS foods (
            id INTEGER PRIMARY KEY, description TEXT NOT NULL,
            category_id INTEGER REFERENCES food_categories(id),
            brand TEXT, is_custom INTEGER DEFAULT 0, is_recipe INTEGER DEFAULT 0, created_at TEXT,
            source_id INTEGER REFERENCES food_sources(id), source_food_id TEXT, deleted_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_foods_description ON foods(description);
        CREATE TABLE IF NOT EXISTS food_nutrients (
            food_id INTEGER NOT NULL REFERENCES foods(id),
            nutrient_id INTEGER NOT NULL REFERENCES nutrients(id),
            amount REAL NOT NULL, PRIMARY KEY (food_id, nutrient_id)
        );
        CREATE TABLE IF NOT EXISTS food_portions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            food_id INTEGER NOT NULL REFERENCES foods(id),
            amount REAL NOT NULL, unit TEXT NOT NULL, gram_weight REAL NOT NULL, description TEXT
        );
        CREATE TABLE IF NOT EXISTS diary_entries (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            date TEXT NOT NULL, meal TEXT NOT NULL,
            food_id INTEGER NOT NULL REFERENCES foods(id),
            serving_qty REAL NOT NULL DEFAULT 1.0, serving_unit TEXT,
            gram_weight REAL NOT NULL, created_at TEXT NOT NULL, sort_order INTEGER DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS recipe_ingredients (
            recipe_id INTEGER NOT NULL REFERENCES foods(id),
            food_id INTEGER NOT NULL REFERENCES foods(id),
            gram_weight REAL NOT NULL, sort_order INTEGER DEFAULT 0,
            PRIMARY KEY (recipe_id, food_id)
        );
        CREATE TABLE IF NOT EXISTS weight_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            date TEXT NOT NULL UNIQUE, weight REAL NOT NULL, note TEXT
        );
        CREATE TABLE IF NOT EXISTS user_profile (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            age INTEGER, sex TEXT, height_cm REAL, weight_kg REAL,
            activity_level TEXT, calorie_target INTEGER,
            protein_pct INTEGER DEFAULT 30, carbs_pct INTEGER DEFAULT 40, fat_pct INTEGER DEFAULT 30,
            updated_at TEXT
        );
        INSERT INTO schema_version (version) VALUES (1);
        ",
    ).unwrap();
}

fn create_test_zip() -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default();

        // nutrient.csv
        zip.start_file("test/nutrient.csv", options).unwrap();
        zip.write_all(b"\"id\",\"name\",\"unit_name\",\"nutrient_nbr\",\"rank\"\n")
            .unwrap();
        zip.write_all(b"\"1008\",\"Energy\",\"KCAL\",\"208\",\"300\"\n")
            .unwrap();
        zip.write_all(b"\"1003\",\"Protein\",\"G\",\"203\",\"600\"\n")
            .unwrap();
        zip.write_all(b"\"1004\",\"Total lipid (fat)\",\"G\",\"204\",\"800\"\n")
            .unwrap();
        zip.write_all(b"\"1005\",\"Carbohydrate, by difference\",\"G\",\"205\",\"1110\"\n")
            .unwrap();

        // food_category.csv
        zip.start_file("test/food_category.csv", options).unwrap();
        zip.write_all(b"\"id\",\"code\",\"description\"\n").unwrap();
        zip.write_all(b"\"1\",\"0100\",\"Dairy and Egg Products\"\n")
            .unwrap();
        zip.write_all(b"\"5\",\"0500\",\"Poultry Products\"\n")
            .unwrap();

        // food.csv
        zip.start_file("test/food.csv", options).unwrap();
        zip.write_all(
            b"\"fdc_id\",\"data_type\",\"description\",\"food_category_id\",\"publication_date\"\n",
        )
        .unwrap();
        zip.write_all(b"\"100\",\"sr_legacy_food\",\"Egg, whole, raw\",\"1\",\"2019-04-01\"\n")
            .unwrap();
        zip.write_all(b"\"200\",\"sr_legacy_food\",\"Chicken breast, raw\",\"5\",\"2019-04-01\"\n")
            .unwrap();
        zip.write_all(b"\"300\",\"sr_legacy_food\",\"Cheese, cheddar\",\"1\",\"2019-04-01\"\n")
            .unwrap();

        // food_nutrient.csv
        zip.start_file("test/food_nutrient.csv", options).unwrap();
        zip.write_all(b"\"id\",\"fdc_id\",\"nutrient_id\",\"amount\",\"data_points\",\"derivation_id\",\"min\",\"max\",\"median\",\"footnote\",\"min_year_acquired\"\n").unwrap();
        // Egg: 143 kcal, 12.6g protein, 9.5g fat, 0.7g carbs per 100g
        zip.write_all(b"\"1\",\"100\",\"1008\",\"143\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(b"\"2\",\"100\",\"1003\",\"12.6\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(b"\"3\",\"100\",\"1004\",\"9.5\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(b"\"4\",\"100\",\"1005\",\"0.7\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        // Chicken: 165 kcal, 31g protein, 3.6g fat, 0g carbs
        zip.write_all(b"\"5\",\"200\",\"1008\",\"165\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(b"\"6\",\"200\",\"1003\",\"31\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(b"\"7\",\"200\",\"1004\",\"3.6\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(b"\"8\",\"200\",\"1005\",\"0\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        // Cheddar: 403 kcal, 25g protein, 33g fat, 1.3g carbs
        zip.write_all(b"\"9\",\"300\",\"1008\",\"403\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(b"\"10\",\"300\",\"1003\",\"25\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(b"\"11\",\"300\",\"1004\",\"33\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(b"\"12\",\"300\",\"1005\",\"1.3\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();

        // food_portion.csv
        zip.start_file("test/food_portion.csv", options).unwrap();
        zip.write_all(b"\"id\",\"fdc_id\",\"seq_num\",\"amount\",\"measure_unit_id\",\"portion_description\",\"modifier\",\"gram_weight\",\"data_points\",\"footnote\",\"min_year_acquired\"\n").unwrap();
        zip.write_all(b"\"1\",\"100\",\"1\",\"1\",\"9999\",\"\",\"large\",\"50\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(
            b"\"2\",\"200\",\"1\",\"1\",\"9999\",\"1 breast half\",\"\",\"172\",\"\",\"\",\"\"\n",
        )
        .unwrap();
        zip.write_all(b"\"3\",\"300\",\"1\",\"1\",\"1004\",\"\",\"slice\",\"28\",\"\",\"\",\"\"\n")
            .unwrap();

        // measure_unit.csv
        zip.start_file("test/measure_unit.csv", options).unwrap();
        zip.write_all(b"\"id\",\"name\"\n").unwrap();
        zip.write_all(b"\"9999\",\"undetermined\"\n").unwrap();
        zip.write_all(b"\"1004\",\"oz\"\n").unwrap();

        zip.finish().unwrap();
    }
    buf.into_inner()
}

#[test]
fn test_import_from_synthetic_zip() {
    let conn = Connection::open_in_memory().unwrap();
    setup_schema(&conn);

    let zip_data = create_test_zip();
    let cursor = std::io::Cursor::new(zip_data);

    // Use the import module
    nutriterm::import::sr_legacy::import_from_zip(&conn, cursor).unwrap();

    // Verify foods
    let food_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM foods", [], |row| row.get(0))
        .unwrap();
    assert_eq!(food_count, 3);

    // Verify nutrients
    let nutrient_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM nutrients", [], |row| row.get(0))
        .unwrap();
    assert_eq!(nutrient_count, 4);

    // Verify food_nutrients
    let fn_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM food_nutrients", [], |row| row.get(0))
        .unwrap();
    assert_eq!(fn_count, 12); // 3 foods x 4 nutrients

    // Verify specific nutrient value: chicken breast protein = 31g per 100g
    let chicken_protein: f64 = conn
        .query_row(
            "SELECT amount FROM food_nutrients WHERE food_id = 200 AND nutrient_id = 1003",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!((chicken_protein - 31.0).abs() < 0.01);

    // Verify portions
    let portion_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM food_portions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(portion_count, 3);

    // Verify chicken portion gram weight
    let chicken_portion: f64 = conn
        .query_row(
            "SELECT gram_weight FROM food_portions WHERE food_id = 200",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!((chicken_portion - 172.0).abs() < 0.01);

    // Verify categories
    let cat_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM food_categories", [], |row| row.get(0))
        .unwrap();
    assert_eq!(cat_count, 2);
}

#[test]
fn test_embedded_sr_legacy_zip_is_valid() {
    let conn = Connection::open_in_memory().unwrap();
    setup_schema(&conn);

    nutriterm::import::sr_legacy::import_embedded(&conn).unwrap();

    let food_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM foods", [], |row| row.get(0))
        .unwrap();
    assert_eq!(food_count, 7793);

    // Spot check: chicken breast exists with correct calories
    let cal: f64 = conn
        .query_row(
            "SELECT fn.amount FROM food_nutrients fn
             JOIN foods f ON f.id = fn.food_id
             WHERE f.description LIKE '%Chicken breast%' AND fn.nutrient_id = 1008
             LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(cal > 100.0 && cal < 300.0);
}

#[test]
fn test_import_from_bundled_zip_file() {
    let zip_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/sr_legacy.zip");
    let conn = Connection::open_in_memory().unwrap();
    setup_schema(&conn);

    let file = std::fs::File::open(zip_path).unwrap();
    nutriterm::import::sr_legacy::import_from_zip(&conn, file).unwrap();

    let food_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM foods", [], |row| row.get(0))
        .unwrap();
    assert_eq!(food_count, 7793);

    let fn_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM food_nutrients", [], |row| row.get(0))
        .unwrap();
    assert_eq!(fn_count, 644125);

    let portion_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM food_portions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(portion_count, 14449);
}

#[test]
fn bundled_setup_rolls_back_before_retrying_a_failed_import() {
    let db = nutriterm::db::Database::open_in_memory().unwrap();
    let conn = db.conn();
    conn.execute_batch(
        "CREATE TEMP TRIGGER interrupt_setup BEFORE INSERT ON food_sources
         WHEN NEW.code = 'supplements'
         BEGIN SELECT RAISE(ABORT, 'interrupted setup'); END;",
    )
    .unwrap();
    let error = nutriterm::import::ensure_bundled(conn, true).unwrap_err();
    assert!(error.to_string().contains("interrupted setup"), "{error}");
    assert!(!db.has_food_data());
    conn.execute_batch("DROP TRIGGER interrupt_setup;").unwrap();
    nutriterm::import::ensure_bundled(conn, true).unwrap();
    assert_eq!(db.search_foods("banana", 1)[0].0, 173944);
    assert!(db.has_source("supplements"));
    assert!(db.has_source("fndds"));
    assert_eq!(db.food_count(), 13324);
    assert_eq!(
        db.get_food(175334).unwrap().unwrap().description,
        "Oat milk"
    );
    assert_eq!(
        db.get_food(175533).unwrap().unwrap().description,
        "Whipped topping"
    );
    assert_eq!(
        db.get_food(180108).unwrap().unwrap().description,
        "Olive oil"
    );
    assert_eq!(
        db.get_food(2163356).unwrap().unwrap().description,
        "Inositol 500 mg"
    );
    let portions = db.get_food_portions(175334).unwrap().len();
    assert!(portions > 0);
    let zip = include_bytes!("../data/fndds.zip");
    nutriterm::import::fndds::import_from_zip(conn, std::io::Cursor::new(zip)).unwrap();
    assert_eq!(db.food_count(), 13324);
    assert_eq!(db.get_food_portions(175334).unwrap().len(), portions);
}

#[test]
fn custom_names_do_not_shadow_bundled_foods_on_repeat_import() {
    let db = nutriterm::db::Database::open_in_memory().unwrap();
    let conn = db.conn();
    let oat = db
        .create_custom_food("Oat milk", 123.0, 1.0, 2.0, 3.0)
        .unwrap();
    let name = "Inositol 500 mg";
    let supp = db.create_custom_food(name, 10.0, 1.0, 0.0, 0.0).unwrap();
    nutriterm::import::ensure_bundled(conn, true).unwrap();
    assert_eq!(db.food_count(), 13326);
    let zip = include_bytes!("../data/fndds.zip");
    nutriterm::import::fndds::import_from_zip(conn, std::io::Cursor::new(zip)).unwrap();
    nutriterm::import::supplements::import_builtin(conn).unwrap();
    assert_eq!(db.food_count(), 13326);
    assert_eq!(db.get_food_macros(oat).unwrap().calories, 123.0);
    assert_eq!(db.get_food_macros(supp).unwrap().calories, 10.0);
    assert_eq!(db.get_food_portions(oat).unwrap().len(), 1);
    assert_eq!(db.get_food_portions(supp).unwrap().len(), 1);
}

#[test]
fn existing_food_ids_are_not_reassigned_to_fndds() {
    let db = nutriterm::db::Database::open_in_memory().unwrap();
    let conn = db.conn();
    conn.execute(
        "INSERT INTO foods (id, description, is_custom, is_recipe) VALUES (175305, 'Legacy supplement', 0, 0)",
        [],
    )
    .unwrap();
    nutriterm::import::ensure_bundled(conn, true).unwrap();
    assert_eq!(db.food_count(), 1);
    let zip = include_bytes!("../data/fndds.zip");
    let result = nutriterm::import::fndds::import_from_zip(conn, std::io::Cursor::new(zip));
    assert!(result.is_err());
    assert_eq!(db.food_count(), 1);
    assert_eq!(
        db.get_food(175305).unwrap().unwrap().description,
        "Legacy supplement"
    );
    assert!(!db.has_source("fndds"));
}
