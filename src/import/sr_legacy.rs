use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{params, Connection};

use super::{find_csv_prefix, read_zip_file, rebuild_fts};

const SR_LEGACY_ZIP: &[u8] = include_bytes!("../../data/sr_legacy.zip");

const USDA_ZIP_URL: &str =
    "https://fdc.nal.usda.gov/fdc-datasets/FoodData_Central_sr_legacy_food_csv_2018-04.zip";

/// Import the embedded SR Legacy database (no network required).
#[allow(dead_code, reason = "standalone library importer")]
pub fn import_embedded(conn: &Connection) -> Result<()> {
    import_from_zip(conn, std::io::Cursor::new(SR_LEGACY_ZIP))
}

pub(super) fn insert_embedded(tx: &rusqlite::Transaction<'_>) -> Result<()> {
    insert_zip(tx, std::io::Cursor::new(SR_LEGACY_ZIP))
}

/// Diary imports may precede installation of the food catalog.
pub(crate) fn ensure_nutrient_definitions(conn: &Connection) -> Result<()> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(SR_LEGACY_ZIP))?;
    let prefix = find_csv_prefix(&archive)?;
    let csv = read_zip_file(&mut archive, &format!("{prefix}nutrient.csv"))?;
    import_nutrients(conn, &csv)?;
    Ok(())
}

/// Download the USDA SR Legacy CSV zip and import into the database.
pub fn download_and_import(conn: &Connection) -> Result<()> {
    eprintln!("Downloading USDA SR Legacy food database (5.8 MB)...");

    let response = ureq::get(USDA_ZIP_URL).call()?;

    let mut bytes = Vec::new();
    response
        .into_body()
        .as_reader()
        .read_to_end(&mut bytes)
        .context("Failed to read download")?;

    eprintln!("Download complete. Importing...");

    let cursor = std::io::Cursor::new(bytes);
    import_from_zip(conn, cursor)
}

/// Import USDA data from a zip file (in-memory or on disk).
pub fn import_from_zip<R: Read + Seek>(conn: &Connection, reader: R) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    insert_zip(&tx, reader)?;
    rebuild_fts(&tx)?;
    tx.commit()?;
    Ok(())
}

fn insert_zip<R: Read + Seek>(conn: &Connection, reader: R) -> Result<()> {
    let mut archive = zip::ZipArchive::new(reader).context("Failed to open zip archive")?;

    // Find the subdirectory prefix (the zip contains a top-level folder)
    let prefix = find_csv_prefix(&archive)?;

    // Read all CSV files from the archive into memory
    let nutrient_csv = read_zip_file(&mut archive, &format!("{}nutrient.csv", prefix))?;
    let category_csv = read_zip_file(&mut archive, &format!("{}food_category.csv", prefix))?;
    let food_csv = read_zip_file(&mut archive, &format!("{}food.csv", prefix))?;
    let food_nutrient_csv = read_zip_file(&mut archive, &format!("{}food_nutrient.csv", prefix))?;
    let portion_csv = read_zip_file(&mut archive, &format!("{}food_portion.csv", prefix))?;
    let measure_unit_csv = read_zip_file(&mut archive, &format!("{}measure_unit.csv", prefix))?;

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

/// Import USDA data from a directory of CSV files.
pub fn import_from_dir(conn: &Connection, dir: &Path) -> Result<()> {
    let nutrient_csv =
        std::fs::read_to_string(dir.join("nutrient.csv")).context("Failed to read nutrient.csv")?;
    let category_csv = std::fs::read_to_string(dir.join("food_category.csv"))
        .context("Failed to read food_category.csv")?;
    let food_csv =
        std::fs::read_to_string(dir.join("food.csv")).context("Failed to read food.csv")?;
    let food_nutrient_csv = std::fs::read_to_string(dir.join("food_nutrient.csv"))
        .context("Failed to read food_nutrient.csv")?;
    let portion_csv = std::fs::read_to_string(dir.join("food_portion.csv"))
        .context("Failed to read food_portion.csv")?;
    let measure_unit_csv = std::fs::read_to_string(dir.join("measure_unit.csv"))
        .context("Failed to read measure_unit.csv")?;

    let tx = conn.unchecked_transaction()?;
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
    // Get or create the sr_legacy source
    let now = chrono::Local::now().to_rfc3339();
    conn.execute(
        "INSERT OR IGNORE INTO food_sources (code, name, version, imported_at) VALUES (?1, ?2, ?3, ?4)",
        params!["sr_legacy", "USDA SR Legacy", "2018-04", now],
    )?;
    let source_id: i64 = conn.query_row(
        "SELECT id FROM food_sources WHERE code = 'sr_legacy'",
        [],
        |row| row.get(0),
    )?;

    import_nutrients(conn, nutrient_csv)?;
    import_categories(conn, category_csv)?;
    import_foods(conn, food_csv, source_id)?;
    import_food_nutrients(conn, food_nutrient_csv)?;
    let units = parse_measure_units(measure_unit_csv)?;
    import_portions(conn, portion_csv, &units)?;
    Ok(())
}

fn import_nutrients(conn: &Connection, csv_data: &str) -> Result<usize> {
    // Columns: id, name, unit_name, nutrient_nbr, rank
    let mut stmt = conn.prepare(
        "INSERT OR IGNORE INTO nutrients (id, name, unit, nutrient_nbr, display_order)
         VALUES (?1, ?2, ?3, ?4, ?5)",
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

        stmt.execute(rusqlite::params![id, name, unit, nutrient_nbr, rank])?;
        count += 1;
    }

    Ok(count)
}

fn import_categories(conn: &Connection, csv_data: &str) -> Result<usize> {
    // Columns: id, code, description
    let mut stmt =
        conn.prepare("INSERT OR IGNORE INTO food_categories (id, name) VALUES (?1, ?2)")?;

    let mut count = 0;
    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    for result in rdr.records() {
        let record = result?;
        let id: i64 = record[0].parse()?;
        let description = &record[2]; // skip 'code', use 'description'

        stmt.execute(rusqlite::params![id, description])?;
        count += 1;
    }

    Ok(count)
}

fn import_foods(conn: &Connection, csv_data: &str, source_id: i64) -> Result<usize> {
    // Columns: fdc_id, data_type, description, food_category_id, publication_date
    let mut stmt = conn.prepare(
        "INSERT OR IGNORE INTO foods
         (id, description, category_id, is_custom, is_recipe, source_id, source_food_id)
         VALUES (?1, ?2, ?3, 0, 0, ?4, CAST(?1 AS TEXT))",
    )?;

    let mut count = 0;
    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    for result in rdr.records() {
        let record = result?;
        let fdc_id: i64 = record[0].parse()?;
        let description = &record[2];
        let category_id: Option<i64> = record[3].parse().ok();

        stmt.execute(params![fdc_id, description, category_id, source_id])?;
        count += 1;
    }

    Ok(count)
}

fn import_food_nutrients(conn: &Connection, csv_data: &str) -> Result<usize> {
    // Columns: id, fdc_id, nutrient_id, amount, data_points, derivation_id, min, max, median, footnote, min_year_acquired
    let mut stmt = conn.prepare(
        "INSERT OR IGNORE INTO food_nutrients (food_id, nutrient_id, amount)
         VALUES (?1, ?2, ?3)",
    )?;

    let mut count = 0;
    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    for result in rdr.records() {
        let record = result?;
        let fdc_id: i64 = record[1].parse()?;
        let nutrient_id: i64 = record[2].parse()?;
        let Ok(amount) = record[3].trim().parse::<f64>() else {
            continue;
        };
        if !amount.is_finite() {
            continue;
        }

        stmt.execute(rusqlite::params![fdc_id, nutrient_id, amount])?;
        count += 1;
    }

    Ok(count)
}

fn parse_measure_units(csv_data: &str) -> Result<HashMap<String, String>> {
    // Columns: id, name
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

fn import_portions(
    conn: &Connection,
    csv_data: &str,
    measure_units: &HashMap<String, String>,
) -> Result<usize> {
    // Columns: id, fdc_id, seq_num, amount, measure_unit_id, portion_description, modifier, gram_weight, ...
    let mut stmt = conn.prepare(
        "INSERT OR IGNORE INTO food_portions (id, food_id, amount, unit, gram_weight, description)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;

    let mut count = 0;
    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    for result in rdr.records() {
        let record = result?;
        let id: i64 = record[0].parse()?;
        let fdc_id: i64 = record[1].parse()?;
        let amount: f64 = record[3].parse().unwrap_or(1.0);
        let measure_unit_id = &record[4];
        let portion_description = record.get(5).unwrap_or("");
        let modifier = record.get(6).unwrap_or("");
        let gram_weight: f64 = record[7].parse().unwrap_or(0.0);

        if gram_weight <= 0.0 {
            continue;
        }

        // Resolve unit name from measure_unit lookup
        let unit = measure_units
            .get(measure_unit_id)
            .map(|s| s.as_str())
            .unwrap_or("g");

        // Build a useful description from portion_description or modifier
        let description = if !portion_description.is_empty() {
            portion_description.to_string()
        } else if !modifier.is_empty() {
            modifier.to_string()
        } else {
            format!("{} {}", amount, unit)
        };

        stmt.execute(rusqlite::params![
            id,
            fdc_id,
            amount,
            unit,
            gram_weight,
            description
        ])?;
        count += 1;
    }

    Ok(count)
}
