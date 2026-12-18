//! Integration tests for the non-sr_legacy USDA importers + Open Food
//! Facts + DSLD + the bundled supplements list. The sr_legacy path is
//! exercised by `import_integration.rs`; this file covers everything
//! else under `src/import/`.
//!
//! All five paths use synthetic in-memory fixtures so the tests stay
//! fast and offline — no real USDA / OFF / NIH downloads.

use std::io::Write;

use rusqlite::Connection;

// Mirror of the setup_schema helper from `import_integration.rs`.
// Rust integration tests can't share helpers across files without a
// `mod common` indirection, and the schema is the same shape (all
// importers write to the same tables).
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
        INSERT INTO schema_version (version) VALUES (1);
        ",
    )
    .unwrap();
}

// ─────────────────────────────────────────────────────────────────
// branded.rs — USDA Branded Foods importer
// ─────────────────────────────────────────────────────────────────

fn create_branded_zip() -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();

        zip.start_file("br/nutrient.csv", opts).unwrap();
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

        zip.start_file("br/food_category.csv", opts).unwrap();
        zip.write_all(b"\"id\",\"code\",\"description\"\n").unwrap();
        zip.write_all(b"\"1\",\"0100\",\"Snacks\"\n").unwrap();

        zip.start_file("br/food.csv", opts).unwrap();
        zip.write_all(
            b"\"fdc_id\",\"data_type\",\"description\",\"food_category_id\",\"publication_date\"\n",
        )
        .unwrap();
        zip.write_all(b"\"5001\",\"branded_food\",\"Crunchy Crackers\",\"1\",\"2024-10-31\"\n")
            .unwrap();
        zip.write_all(b"\"5002\",\"branded_food\",\"Salty Pretzels\",\"1\",\"2024-10-31\"\n")
            .unwrap();

        zip.start_file("br/food_nutrient.csv", opts).unwrap();
        zip.write_all(b"\"id\",\"fdc_id\",\"nutrient_id\",\"amount\",\"data_points\",\"derivation_id\",\"min\",\"max\",\"median\",\"footnote\",\"min_year_acquired\"\n").unwrap();
        zip.write_all(b"\"1\",\"5001\",\"1008\",\"450\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(b"\"2\",\"5001\",\"1003\",\"7\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(b"\"3\",\"5002\",\"1008\",\"380\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(b"\"4\",\"5002\",\"1003\",\"10\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();

        zip.start_file("br/branded_food.csv", opts).unwrap();
        zip.write_all(b"\"fdc_id\",\"brand_owner\",\"brand_name\",\"serving_size\",\"serving_size_unit\",\"household_serving_fulltext\"\n").unwrap();
        zip.write_all(
            b"\"5001\",\"Yummy Foods Inc\",\"Crunchy\",\"30\",\"g\",\"about 5 crackers\"\n",
        )
        .unwrap();
        // brand_owner-only — exercises the brand_name fallback to brand_owner
        zip.write_all(b"\"5002\",\"Snacks Inc\",\"\",\"28\",\"g\",\"\"\n")
            .unwrap();

        zip.finish().unwrap();
    }
    buf.into_inner()
}

#[test]
fn branded_synthetic_zip_imports_foods_with_brand_and_serving_portion() {
    let conn = Connection::open_in_memory().unwrap();
    setup_schema(&conn);

    let bytes = create_branded_zip();
    let cursor = std::io::Cursor::new(bytes);
    nutriterm::import::branded::import_from_zip(&conn, cursor)
        .expect("branded import should succeed");

    // food_sources row exists with the expected code
    let code: String = conn
        .query_row(
            "SELECT code FROM food_sources WHERE code = 'branded'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(code, "branded");

    // Two foods imported, brand carried over from branded_food.csv
    let brand_a: String = conn
        .query_row(
            "SELECT brand FROM foods WHERE description = 'Crunchy Crackers'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(brand_a, "Crunchy");

    // Empty brand_name + present brand_owner → import falls back to brand_owner.
    let brand_b: String = conn
        .query_row(
            "SELECT brand FROM foods WHERE description = 'Salty Pretzels'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(brand_b, "Snacks Inc");

    // Nutrient values are linked through the FDC-ID remap.
    let kcal: f64 = conn
        .query_row(
            "SELECT amount FROM food_nutrients
             WHERE food_id = (SELECT id FROM foods WHERE description = 'Crunchy Crackers')
               AND nutrient_id = 1008",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!((kcal - 450.0).abs() < 0.01);

    // Branded portion is created from serving_size + household_serving_fulltext.
    let portion_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM food_portions
             WHERE food_id = (SELECT id FROM foods WHERE description = 'Crunchy Crackers')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(portion_count >= 1);
}

#[test]
fn branded_dedups_against_existing_foods() {
    let conn = Connection::open_in_memory().unwrap();
    setup_schema(&conn);

    // Pre-seed a food matching one of the branded entries (case-insensitive
    // description+brand match → expected to be deduplicated, not duplicated).
    conn.execute(
        "INSERT INTO foods (description, brand) VALUES ('crunchy crackers', 'crunchy')",
        [],
    )
    .unwrap();

    let cursor = std::io::Cursor::new(create_branded_zip());
    nutriterm::import::branded::import_from_zip(&conn, cursor).unwrap();

    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM foods WHERE LOWER(description) = 'crunchy crackers'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1, "dedup should keep exactly one Crunchy Crackers row");
}

// ─────────────────────────────────────────────────────────────────
// fndds.rs — USDA FNDDS importer (same shape as sr_legacy)
// ─────────────────────────────────────────────────────────────────

fn create_fndds_zip() -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();

        zip.start_file("fndds/nutrient.csv", opts).unwrap();
        zip.write_all(b"\"id\",\"name\",\"unit_name\",\"nutrient_nbr\",\"rank\"\n")
            .unwrap();
        zip.write_all(b"\"1008\",\"Energy\",\"KCAL\",\"208\",\"300\"\n")
            .unwrap();
        zip.write_all(b"\"1003\",\"Protein\",\"G\",\"203\",\"600\"\n")
            .unwrap();

        zip.start_file("fndds/food_category.csv", opts).unwrap();
        zip.write_all(b"\"id\",\"code\",\"description\"\n").unwrap();
        zip.write_all(b"\"2\",\"0200\",\"Cooked Foods\"\n").unwrap();

        zip.start_file("fndds/food.csv", opts).unwrap();
        zip.write_all(
            b"\"fdc_id\",\"data_type\",\"description\",\"food_category_id\",\"publication_date\"\n",
        )
        .unwrap();
        zip.write_all(
            b"\"7001\",\"survey_fndds_food\",\"Rice, white, cooked\",\"2\",\"2024-10-31\"\n",
        )
        .unwrap();

        zip.start_file("fndds/food_nutrient.csv", opts).unwrap();
        zip.write_all(b"\"id\",\"fdc_id\",\"nutrient_id\",\"amount\",\"data_points\",\"derivation_id\",\"min\",\"max\",\"median\",\"footnote\",\"min_year_acquired\"\n").unwrap();
        zip.write_all(b"\"1\",\"7001\",\"1008\",\"130\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();
        zip.write_all(b"\"2\",\"7001\",\"1003\",\"2.7\",\"\",\"\",\"\",\"\",\"\",\"\",\"\"\n")
            .unwrap();

        zip.start_file("fndds/food_portion.csv", opts).unwrap();
        zip.write_all(b"\"id\",\"fdc_id\",\"seq_num\",\"amount\",\"measure_unit_id\",\"portion_description\",\"modifier\",\"gram_weight\",\"data_points\",\"footnote\",\"min_year_acquired\"\n").unwrap();
        zip.write_all(
            b"\"1\",\"7001\",\"1\",\"1\",\"1000\",\"1 cup\",\"\",\"158\",\"\",\"\",\"\"\n",
        )
        .unwrap();

        zip.start_file("fndds/measure_unit.csv", opts).unwrap();
        zip.write_all(b"\"id\",\"name\"\n").unwrap();
        zip.write_all(b"\"1000\",\"cup\"\n").unwrap();

        zip.finish().unwrap();
    }
    buf.into_inner()
}

#[test]
fn fndds_synthetic_zip_imports_food_with_portion() {
    let conn = Connection::open_in_memory().unwrap();
    setup_schema(&conn);

    let cursor = std::io::Cursor::new(create_fndds_zip());
    nutriterm::import::fndds::import_from_zip(&conn, cursor).expect("fndds import should succeed");

    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM foods WHERE description LIKE 'Rice%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);

    let kcal: f64 = conn
        .query_row(
            "SELECT amount FROM food_nutrients
             WHERE food_id = (SELECT id FROM foods WHERE description = 'Rice, white, cooked')
               AND nutrient_id = 1008",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!((kcal - 130.0).abs() < 0.01);

    // Portion uses the measure_unit lookup (1000 → "cup")
    let unit: String = conn
        .query_row(
            "SELECT unit FROM food_portions
             WHERE food_id = (SELECT id FROM foods WHERE description = 'Rice, white, cooked')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(unit, "cup");
}

// ─────────────────────────────────────────────────────────────────
// off.rs — Open Food Facts TSV importer
// ─────────────────────────────────────────────────────────────────

#[test]
fn failed_catalog_import_preserves_journal_diary_and_source_list() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().to_path_buf();
    let db = nutriterm::db::Database::open(Some(&data)).unwrap();
    let conn = db.conn();
    let food = db.create_custom_food("Soup", 15.0, 1.0, 2.0, 0.0).unwrap();
    let date = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
    db.add_diary_entry(date, "Lunch", food, 1.0, None, 100.0)
        .unwrap();
    let sync = || {
        conn.query_row("PRAGMA synchronous", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let original = sync();
    conn.execute_batch(
        "CREATE TEMP TRIGGER fail_second BEFORE INSERT ON foods
         WHEN NEW.description = 'Second' BEGIN SELECT RAISE(ABORT, 'interrupted'); END;",
    )
    .unwrap();
    let path = dir.path().join("sample.tsv");
    std::fs::write(
        &path,
        "product_name\tenergy-kcal_100g\nFirst\t0\nSecond\t12\n",
    )
    .unwrap();
    let error = nutriterm::import::off::import_from_file(conn, &path).unwrap_err();
    assert!(error.to_string().contains("interrupted"));
    assert_eq!(sync(), original);
    let journal: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(journal, "wal");
    assert!(!db.has_source("off"));
    assert_eq!(db.food_count(), 1);
    assert_eq!(db.get_diary_entries(date).unwrap()[0].food_id, food);
    conn.execute_batch("DROP TRIGGER fail_second").unwrap();
    nutriterm::import::off::import_from_file(conn, &path).unwrap();
    assert_eq!(db.food_count(), 3);
    assert_eq!(sync(), original);
    let hits = db.search_foods("first", 1);
    assert_eq!(hits.len(), 1);
    let amount: f64 = conn
        .query_row(
            "SELECT amount FROM food_nutrients WHERE food_id = ?1 AND nutrient_id = 1008",
            [hits[0].0],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(amount, 0.0);
}

#[test]
fn off_synthetic_tsv_imports_with_nutrient_rescaling() {
    let conn = Connection::open_in_memory().unwrap();
    setup_schema(&conn);

    // Need the four macro nutrient IDs to exist for the FK constraint.
    for (id, name, unit) in [
        (1008, "Energy", "KCAL"),
        (1003, "Protein", "G"),
        (1004, "Fat", "G"),
        (1005, "Carbohydrate", "G"),
        (1093, "Sodium", "MG"),
    ] {
        conn.execute(
            "INSERT INTO nutrients (id, name, unit) VALUES (?1, ?2, ?3)",
            rusqlite::params![id, name, unit],
        )
        .unwrap();
    }

    // Build a small TSV — tab-separated headers + two rows.
    let tsv = "code\tproduct_name\tbrands\tserving_size\tenergy-kcal_100g\tproteins_100g\tfat_100g\tcarbohydrates_100g\tsodium_100g\n\
        1234567890123\tHazelnut Spread\tNutella\t15g\t539\t6.3\t30.9\t57.5\t0.107\n\
        9876543210987\tNo Nutrients Snack\tBrandX\t30g\t\t\t\t\t\n";

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("off.tsv");
    std::fs::write(&path, tsv).unwrap();
    nutriterm::import::off::import_from_file(&conn, &path).expect("off import should succeed");

    // The empty-nutrient row is skipped (has_any check); only one food lands.
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM foods", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);

    // Sodium rescaled from g (OFF) to mg (USDA) — 0.107 g → 107 mg.
    let sodium_mg: f64 = conn
        .query_row(
            "SELECT amount FROM food_nutrients
             WHERE food_id = (SELECT id FROM foods LIMIT 1) AND nutrient_id = 1093",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!((sodium_mg - 107.0).abs() < 0.5, "sodium_mg = {}", sodium_mg);

    // Serving size "15g" → 15.0 grams of "serving" portion.
    let portion: f64 = conn
        .query_row(
            "SELECT gram_weight FROM food_portions
             WHERE food_id = (SELECT id FROM foods LIMIT 1)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!((portion - 15.0).abs() < 0.01);
}

#[test]
fn off_refuses_gzipped_input() {
    let conn = Connection::open_in_memory().unwrap();
    setup_schema(&conn);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("off.tsv.gz");
    std::fs::write(&path, b"placeholder").unwrap();

    let err =
        nutriterm::import::off::import_from_file(&conn, &path).expect_err("expected gzip refusal");
    assert!(format!("{:?}", err).to_lowercase().contains("decompress"));
}

// ─────────────────────────────────────────────────────────────────
// dsld.rs — NIH DSLD JSON cache importer
// ─────────────────────────────────────────────────────────────────

#[test]
fn dsld_json_cache_imports_supplements_with_iu_conversion() {
    let conn = Connection::open_in_memory().unwrap();
    setup_schema(&conn);

    // Vitamin A (1106) and Vitamin C (1162) need to exist in nutrients;
    // DSLD insert FK-references the nutrients table.
    for (id, name, unit) in [
        (1106, "Vitamin A, RAE", "MCG"),
        (1162, "Vitamin C", "MG"),
        (1114, "Vitamin D", "MCG"),
    ] {
        conn.execute(
            "INSERT INTO nutrients (id, name, unit) VALUES (?1, ?2, ?3)",
            rusqlite::params![id, name, unit],
        )
        .unwrap();
    }

    // Two supplement labels, one with IU vitamin D (which gets converted).
    let json = r#"[
        {
            "fullName": "Multi-vitamin Daily",
            "brandName": "WellnessCo",
            "id": 100001,
            "ingredientRows": [
                {"ingredientGroup": "Vitamin C", "quantity": [{"quantity": 60.0, "unit": "mg"}]},
                {"ingredientGroup": "Folate", "quantity": [{"quantity": 40.0, "unit": "mcg DFE"}]},
                {"ingredientGroup": "Vitamin A", "quantity": [{"quantity": 700.0, "unit": "mcg"}]}
            ]
        },
        {
            "fullName": "Sunshine Drops",
            "brandName": "WellnessCo",
            "id": 100002,
            "ingredientRows": [
                {"ingredientGroup": "Vitamin D", "quantity": [{"quantity": 1000.0, "unit": "iu"}]}
            ]
        },
        {
            "fullName": "Empty Label",
            "brandName": "WellnessCo",
            "id": 100003,
            "ingredientRows": []
        }
    ]"#;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dsld.json");
    std::fs::write(&path, json).unwrap();
    let report = nutriterm::import::dsld::import_from_cache(&conn, &path)
        .expect("dsld import should succeed");
    // This small catalog has no DFE definition. The other nutrients survive.
    assert_eq!(report.skipped_nutrients, 1);

    // Empty-ingredients label is skipped → only 2 foods land.
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM foods", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 2);

    // 1000 IU Vitamin D → 25 mcg (USDA stores mcg).
    let vit_d: f64 = conn
        .query_row(
            "SELECT amount FROM food_nutrients
             WHERE food_id = (SELECT id FROM foods WHERE description LIKE 'Sunshine%')
               AND nutrient_id = 1114",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!((vit_d - 25.0).abs() < 0.01, "vit D mcg = {}", vit_d);

    // Brand was woven into the description (brand not already in name).
    let desc: String = conn
        .query_row(
            "SELECT description FROM foods WHERE source_food_id = '100001'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        desc.contains("WellnessCo"),
        "expected brand in desc: {}",
        desc
    );
}

// ─────────────────────────────────────────────────────────────────
// supplements.rs — bundled JSON list
// ─────────────────────────────────────────────────────────────────

// Nutrient IDs the bundled supplements.json references — pre-seeded
// in the test schema so the FK constraint on food_nutrients is
// satisfied. Production runs hit this only after sr_legacy import has
// already populated nutrients.
const SUPPLEMENT_NUTRIENT_IDS: &[i64] = &[
    1003, 1004, 1005, 1008, 1079, 1087, 1089, 1090, 1091, 1092, 1093, 1095, 1096, 1098, 1100, 1101,
    1102, 1103, 1106, 1109, 1114, 1162, 1165, 1166, 1167, 1170, 1175, 1176, 1177, 1178, 1180, 1185,
    1190, 1253, 1258,
];

fn seed_supplement_nutrients(conn: &Connection) {
    for &id in SUPPLEMENT_NUTRIENT_IDS {
        conn.execute(
            "INSERT INTO nutrients (id, name, unit) VALUES (?1, ?2, ?3)",
            rusqlite::params![id, format!("nutrient_{}", id), "g"],
        )
        .unwrap();
    }
}

#[test]
fn supplements_builtin_imports_into_empty_db() {
    let conn = Connection::open_in_memory().unwrap();
    setup_schema(&conn);
    seed_supplement_nutrients(&conn);

    nutriterm::import::supplements::import_builtin(&conn)
        .expect("bundled supplements should import");

    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM foods", [], |r| r.get(0))
        .unwrap();
    // The bundled list is non-empty; specific count varies as we curate
    // it, so only assert "at least one" rather than pin a number that
    // would force this test to be edited every time we add a supplement.
    assert!(n > 0, "expected at least one bundled supplement, got {}", n);

    let source_code: String = conn
        .query_row(
            "SELECT code FROM food_sources WHERE code = 'supplements'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(source_code, "supplements");

    // Each supplement should have at least one portion (the serving size).
    let portion_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM food_portions
             WHERE food_id IN (SELECT id FROM foods WHERE source_id =
                 (SELECT id FROM food_sources WHERE code = 'supplements'))",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(portion_count > 0);
}

#[test]
fn supplements_dedups_against_existing_food_with_same_name() {
    let conn = Connection::open_in_memory().unwrap();
    setup_schema(&conn);
    seed_supplement_nutrients(&conn);

    nutriterm::import::supplements::import_builtin(&conn).unwrap();
    let first_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM foods", [], |r| r.get(0))
        .unwrap();

    // Run again — every row should dedup and no new foods land.
    nutriterm::import::supplements::import_builtin(&conn).unwrap();
    let second_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM foods", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        first_count, second_count,
        "second run should be a no-op (dedup)"
    );
}
