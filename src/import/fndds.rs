use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{params, Connection};

use super::{begin_import, find_csv_prefix, read_zip_file, rebuild_fts};

const FNDDS_ZIP_URL: &str =
    "https://fdc.nal.usda.gov/fdc-datasets/FoodData_Central_survey_food_csv_2024-10-31.zip";

/// Whether the complete food list is here. A handful of cached search
/// results do not constitute an import.
pub fn is_installed(conn: &Connection) -> Result<bool> {
    let installed: i64 = conn.query_row(
        "SELECT count(*) FROM foods f JOIN food_sources s ON s.id = f.source_id
         WHERE s.code = 'fndds' AND f.id BETWEEN 175305 AND 180736",
        [],
        |row| row.get(0),
    )?;
    Ok(installed == 5332)
}

/// Download the USDA FNDDS CSV zip and import into the database.
pub fn download_and_import(conn: &Connection) -> Result<()> {
    if is_installed(conn)? {
        eprintln!("USDA FNDDS is already installed.");
        return Ok(());
    }
    eprintln!("Downloading USDA FNDDS food database (~3 MB)...");

    let response = ureq::get(FNDDS_ZIP_URL).call()?;

    let mut bytes = Vec::new();
    response
        .into_body()
        .as_reader()
        .read_to_end(&mut bytes)
        .context("Failed to read download")?;

    eprintln!(
        "Download complete ({:.1} MB). Importing...",
        bytes.len() as f64 / 1_000_000.0
    );

    let cursor = std::io::Cursor::new(bytes);
    import_from_zip(conn, cursor)
}

/// Import USDA FNDDS data from a zip file (in-memory or on disk).
pub fn import_from_zip<R: Read + Seek>(conn: &Connection, reader: R) -> Result<()> {
    let tx = begin_import(conn)?;
    insert_zip(&tx, reader)?;
    rebuild_fts(&tx)?;
    tx.commit()?;
    Ok(())
}

fn insert_zip<R: Read + Seek>(conn: &Connection, reader: R) -> Result<()> {
    let mut archive = zip::ZipArchive::new(reader).context("Failed to open zip archive")?;
    let prefix = find_csv_prefix(&archive)?;

    let nutrient_csv = read_zip_file(&mut archive, &format!("{}nutrient.csv", prefix))?;
    let food_csv = read_zip_file(&mut archive, &format!("{}food.csv", prefix))?;
    let food_nutrient_csv = read_zip_file(&mut archive, &format!("{}food_nutrient.csv", prefix))?;
    let category_csv =
        read_zip_file(&mut archive, &format!("{}food_category.csv", prefix)).unwrap_or_default();
    let portion_csv =
        read_zip_file(&mut archive, &format!("{}food_portion.csv", prefix)).unwrap_or_default();
    let measure_unit_csv =
        read_zip_file(&mut archive, &format!("{}measure_unit.csv", prefix)).unwrap_or_default();

    import_data(
        conn,
        &nutrient_csv,
        &category_csv,
        &food_csv,
        &food_nutrient_csv,
        &portion_csv,
        &measure_unit_csv,
    )
}

/// Import USDA FNDDS data from a directory of CSV files.
pub fn import_from_dir(conn: &Connection, dir: &Path) -> Result<()> {
    let nutrient_csv =
        std::fs::read_to_string(dir.join("nutrient.csv")).context("Failed to read nutrient.csv")?;
    let food_csv =
        std::fs::read_to_string(dir.join("food.csv")).context("Failed to read food.csv")?;
    let food_nutrient_csv = std::fs::read_to_string(dir.join("food_nutrient.csv"))
        .context("Failed to read food_nutrient.csv")?;
    let category_csv = std::fs::read_to_string(dir.join("food_category.csv")).unwrap_or_default();
    let portion_csv = std::fs::read_to_string(dir.join("food_portion.csv")).unwrap_or_default();
    let measure_unit_csv =
        std::fs::read_to_string(dir.join("measure_unit.csv")).unwrap_or_default();

    let tx = begin_import(conn)?;
    import_data(
        &tx,
        &nutrient_csv,
        &category_csv,
        &food_csv,
        &food_nutrient_csv,
        &portion_csv,
        &measure_unit_csv,
    )?;
    rebuild_fts(&tx)?;
    tx.commit()?;
    Ok(())
}

fn import_data(
    conn: &Connection,
    nutrient_csv: &str,
    category_csv: &str,
    food_csv: &str,
    food_nutrient_csv: &str,
    portion_csv: &str,
    measure_unit_csv: &str,
) -> Result<()> {
    let source_id = register_source(conn)?;

    import_nutrients(conn, nutrient_csv)?;
    if !category_csv.is_empty() {
        import_categories(conn, category_csv)?;
    }
    let ids = import_foods_remapped(conn, food_csv, source_id)?;
    import_food_nutrients_remapped(conn, food_nutrient_csv, &ids)?;
    if !portion_csv.is_empty() && !measure_unit_csv.is_empty() {
        let units = parse_measure_units(measure_unit_csv)?;
        import_portions_remapped(conn, portion_csv, &units, &ids)?;
    }
    Ok(())
}

/// Get or create the fndds source.
pub(super) fn register_source(conn: &Connection) -> Result<i64> {
    let now = chrono::Local::now().to_rfc3339();
    conn.execute(
        "INSERT OR IGNORE INTO food_sources (code, name, version, imported_at) VALUES (?1, ?2, ?3, ?4)",
        params!["fndds", "USDA FNDDS", "2024-10", now],
    )?;
    Ok(conn.query_row(
        "SELECT id FROM food_sources WHERE code = 'fndds'",
        [],
        |row| row.get(0),
    )?)
}

// ---------------------------------------------------------------------------
// CSV import helpers
// ---------------------------------------------------------------------------

fn import_nutrients(conn: &Connection, csv_data: &str) -> Result<usize> {
    // The amounts are matched by number. An own food saved first added its
    // nutrients without one.
    let mut stmt = conn.prepare(
        "INSERT INTO nutrients (id, name, unit, nutrient_nbr, display_order)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (id) DO UPDATE SET nutrient_nbr = excluded.nutrient_nbr
         WHERE nutrient_nbr IS NULL",
    )?;

    let mut count = 0;
    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    for result in rdr.records() {
        let record = result?;
        let id: i64 = record[0].parse()?;
        let name = &record[1];
        let unit = &record[2];
        let nutrient_nbr = &record[3];
        let rank: i32 = record[4].parse::<f64>().map(|r| r as i32).unwrap_or(9999);

        stmt.execute(params![id, name, unit, nutrient_nbr, rank])?;
        count += 1;
    }

    Ok(count)
}

fn import_categories(conn: &Connection, csv_data: &str) -> Result<usize> {
    let mut stmt =
        conn.prepare("INSERT OR IGNORE INTO food_categories (id, name) VALUES (?1, ?2)")?;

    let mut count = 0;
    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    for result in rdr.records() {
        let record = result?;
        let id: i64 = record[0].parse()?;
        let description = &record[2]; // skip 'code', use 'description'

        stmt.execute(params![id, description])?;
        count += 1;
    }

    Ok(count)
}

/// The October 2024 FNDDS catalog preserves the gaps left by duplicate
/// names. Derive IDs from the original FDC IDs, never from import order.
/// Other user-supplied datasets retain SQLite's automatic allocation.
fn catalog_id(fdc_id: i64) -> Option<i64> {
    (2_705_383..=2_710_814)
        .contains(&fdc_id)
        .then(|| 175_305 + (fdc_id - 2_705_383))
}

fn import_foods_remapped(
    conn: &Connection,
    csv_data: &str,
    source_id: i64,
) -> Result<HashMap<i64, i64>> {
    let mut stmt = conn.prepare(
        "INSERT INTO foods (description, category_id, is_custom, is_recipe, source_id, source_food_id, id)
         VALUES (?1, ?2, 0, 0, ?3, ?4, ?5)",
    )?;

    // Cache valid category IDs to avoid per-row FK lookups
    let valid_categories: std::collections::HashSet<i64> = {
        let mut stmt = conn.prepare("SELECT id FROM food_categories")?;
        let ids: Vec<i64> = stmt
            .query_map([], |row| row.get(0))?
            .filter_map(|r| r.ok())
            .collect();
        ids.into_iter().collect()
    };

    // A custom food must never receive a catalog food's nutrients or
    // portions. Re-importing an existing food must not append them either.
    let mut dedup = super::catalog_names(conn)?;

    let mut remap: HashMap<i64, i64> = HashMap::new();
    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());

    for result in rdr.records() {
        let record = result?;
        let fdc_id: i64 = match record[0].parse() {
            Ok(id) => id,
            Err(_) => continue,
        };
        let description = &record[2];
        let category_id: Option<i64> = record
            .get(3)
            .and_then(|v| v.parse().ok())
            .filter(|cid| valid_categories.contains(cid));

        if !dedup.insert(description.to_lowercase()) {
            continue;
        }

        stmt.execute(params![
            description,
            category_id,
            source_id,
            fdc_id.to_string(),
            catalog_id(fdc_id)
        ])
        .with_context(|| {
            format!("Cannot add FNDDS food {fdc_id} without changing existing data")
        })?;
        let new_id = conn.last_insert_rowid();
        remap.insert(fdc_id, new_id);
    }

    Ok(remap)
}

/// Import food_nutrient records using the ID remap.
fn import_food_nutrients_remapped(
    conn: &Connection,
    csv_data: &str,
    id_remap: &HashMap<i64, i64>,
) -> Result<usize> {
    // Build nutrient_nbr → nutrient_id mapping for FNDDS
    // FNDDS food_nutrient.csv may reference nutrients by nutrient_nbr instead of id
    let valid_nutrients: std::collections::HashSet<i64> = {
        let mut s = conn.prepare("SELECT id FROM nutrients")?;
        let ids: Vec<i64> = s
            .query_map([], |row| row.get(0))?
            .filter_map(|r| r.ok())
            .collect();
        ids.into_iter().collect()
    };
    let nbr_to_id: HashMap<i64, i64> = {
        let mut s =
            conn.prepare("SELECT nutrient_nbr, id FROM nutrients WHERE nutrient_nbr IS NOT NULL")?;
        let pairs: Vec<(String, i64)> = s
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|r| r.ok())
            .collect();
        pairs
            .into_iter()
            .filter_map(|(nbr, id)| nbr.parse::<i64>().ok().map(|n| (n, id)))
            .collect()
    };

    let mut stmt = conn.prepare(
        "INSERT OR IGNORE INTO food_nutrients (food_id, nutrient_id, amount) VALUES (?1, ?2, ?3)",
    )?;

    let mut count = 0;
    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    for result in rdr.records() {
        let record = result?;
        let orig_fdc_id: i64 = match record[1].parse() {
            Ok(id) => id,
            Err(_) => continue,
        };
        let new_id = match id_remap.get(&orig_fdc_id) {
            Some(&id) => id,
            None => continue,
        };
        let raw_nutrient_id: i64 = match record[2].parse() {
            Ok(id) => id,
            Err(_) => continue,
        };
        // Try direct ID first, then remap via nutrient_nbr
        let nutrient_id = if valid_nutrients.contains(&raw_nutrient_id) {
            raw_nutrient_id
        } else if let Some(&mapped_id) = nbr_to_id.get(&raw_nutrient_id) {
            mapped_id
        } else {
            continue;
        };
        let Ok(amount) = record[3].trim().parse::<f64>() else {
            continue;
        };
        if !amount.is_finite() {
            continue;
        }

        stmt.execute(params![new_id, nutrient_id, amount])?;
        count += 1;
    }

    Ok(count)
}

fn parse_measure_units(csv_data: &str) -> Result<HashMap<String, String>> {
    let mut units = HashMap::new();
    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    for result in rdr.records() {
        let record = result?;
        let id = record[0].to_string();
        let name = record[1].to_string();
        units.insert(id, name);
    }
    Ok(units)
}

/// Import food_portion.csv records using the ID remap.
fn import_portions_remapped(
    conn: &Connection,
    csv_data: &str,
    measure_units: &HashMap<String, String>,
    id_remap: &HashMap<i64, i64>,
) -> Result<usize> {
    let mut stmt = conn.prepare(
        "INSERT INTO food_portions (food_id, amount, unit, gram_weight, description)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;

    let mut count = 0;
    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    for result in rdr.records() {
        let record = result?;
        let orig_fdc_id: i64 = match record[1].parse() {
            Ok(id) => id,
            Err(_) => continue,
        };
        let new_id = match id_remap.get(&orig_fdc_id) {
            Some(&id) => id,
            None => continue,
        };
        let amount: f64 = record[3].parse().unwrap_or(1.0);
        let measure_unit_id = &record[4];
        let portion_description = record.get(5).unwrap_or("");
        let modifier = record.get(6).unwrap_or("");
        let gram_weight: f64 = record[7].parse().unwrap_or(0.0);

        if gram_weight <= 0.0 {
            continue;
        }

        let unit = measure_units
            .get(measure_unit_id)
            .map(|s| s.as_str())
            .unwrap_or("g");

        let description = if !portion_description.is_empty() {
            portion_description.to_string()
        } else if !modifier.is_empty() {
            modifier.to_string()
        } else {
            format!("{} {}", amount, unit)
        };

        stmt.execute(params![new_id, amount, unit, gram_weight, description])?;
        count += 1;
    }

    Ok(count)
}
