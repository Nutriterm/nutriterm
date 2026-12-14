use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{params, Connection};

use super::{
    build_dedup_index, find_csv_prefix, read_zip_file, rebuild_fts, restore_pragmas,
    setup_bulk_pragmas,
};

const BRANDED_ZIP_URL: &str =
    "https://fdc.nal.usda.gov/fdc-datasets/FoodData_Central_branded_food_csv_2024-10-31.zip";

/// Download the USDA Branded Foods CSV zip and import.
pub fn download_and_import(conn: &Connection) -> Result<()> {
    eprintln!("Downloading USDA Branded Foods database (~427 MB)...");
    eprintln!("This is a large download and may take several minutes.");

    let response = ureq::get(BRANDED_ZIP_URL).call()?;

    let mut bytes = Vec::new();
    response
        .into_body()
        .as_reader()
        .read_to_end(&mut bytes)
        .context("Failed to read download")?;

    eprintln!(
        "Download complete ({:.0} MB). Importing...",
        bytes.len() as f64 / 1_000_000.0
    );

    let cursor = std::io::Cursor::new(bytes);
    import_from_zip(conn, cursor)
}

/// Import USDA Branded Foods data from a zip file (in-memory or on disk).
pub fn import_from_zip<R: Read + Seek>(conn: &Connection, reader: R) -> Result<()> {
    let mut archive = zip::ZipArchive::new(reader).context("Failed to open zip archive")?;
    let prefix = find_csv_prefix(&archive)?;

    // Read CSV files from the archive
    let nutrient_csv = read_zip_file(&mut archive, &format!("{}nutrient.csv", prefix))?;
    let food_csv = read_zip_file(&mut archive, &format!("{}food.csv", prefix))?;
    let food_nutrient_csv = read_zip_file(&mut archive, &format!("{}food_nutrient.csv", prefix))?;

    // branded_food.csv has brand info
    let branded_csv =
        read_zip_file(&mut archive, &format!("{}branded_food.csv", prefix)).unwrap_or_default();

    // These may or may not exist in the branded dataset
    let portion_csv =
        read_zip_file(&mut archive, &format!("{}food_portion.csv", prefix)).unwrap_or_default();
    let measure_unit_csv =
        read_zip_file(&mut archive, &format!("{}measure_unit.csv", prefix)).unwrap_or_default();
    let category_csv =
        read_zip_file(&mut archive, &format!("{}food_category.csv", prefix)).unwrap_or_default();

    import_data(
        conn,
        &nutrient_csv,
        &category_csv,
        &food_csv,
        &food_nutrient_csv,
        &branded_csv,
        &portion_csv,
        &measure_unit_csv,
    )
}

/// Import USDA Branded Foods data from a directory of CSV files.
pub fn import_from_dir(conn: &Connection, dir: &Path) -> Result<()> {
    let nutrient_csv =
        std::fs::read_to_string(dir.join("nutrient.csv")).context("Failed to read nutrient.csv")?;
    let food_csv =
        std::fs::read_to_string(dir.join("food.csv")).context("Failed to read food.csv")?;
    let food_nutrient_csv = std::fs::read_to_string(dir.join("food_nutrient.csv"))
        .context("Failed to read food_nutrient.csv")?;
    let branded_csv = std::fs::read_to_string(dir.join("branded_food.csv")).unwrap_or_default();
    let portion_csv = std::fs::read_to_string(dir.join("food_portion.csv")).unwrap_or_default();
    let measure_unit_csv =
        std::fs::read_to_string(dir.join("measure_unit.csv")).unwrap_or_default();
    let category_csv = std::fs::read_to_string(dir.join("food_category.csv")).unwrap_or_default();

    import_data(
        conn,
        &nutrient_csv,
        &category_csv,
        &food_csv,
        &food_nutrient_csv,
        &branded_csv,
        &portion_csv,
        &measure_unit_csv,
    )
}

#[allow(clippy::too_many_arguments)]
fn import_data(
    conn: &Connection,
    nutrient_csv: &str,
    category_csv: &str,
    food_csv: &str,
    food_nutrient_csv: &str,
    branded_csv: &str,
    portion_csv: &str,
    measure_unit_csv: &str,
) -> Result<()> {
    setup_bulk_pragmas(conn)?;

    // Register source
    let now = chrono::Local::now().to_rfc3339();
    conn.execute(
        "INSERT OR IGNORE INTO food_sources (code, name, version, imported_at) VALUES (?1, ?2, ?3, ?4)",
        params!["branded", "USDA Branded Foods", "2024-10", now],
    )?;
    let source_id: i64 = conn.query_row(
        "SELECT id FROM food_sources WHERE code = 'branded'",
        [],
        |row| row.get(0),
    )?;

    let tx = conn.unchecked_transaction()?;

    // 1. Nutrients (reuse/merge with existing)
    eprint!("  Importing nutrients...");
    let nutrient_count = import_nutrients(&tx, nutrient_csv)?;
    eprintln!(" {}", nutrient_count);

    // 2. Categories
    if !category_csv.is_empty() {
        eprint!("  Importing categories...");
        let cat_count = import_categories(&tx, category_csv)?;
        eprintln!(" {}", cat_count);
    }

    // 3. Parse brand info first (FDC ID -> brand name, serving info)
    eprint!("  Parsing brand info...");
    let (brand_map, serving_map) = parse_branded_food(branded_csv)?;
    eprintln!(" {} brands", brand_map.len());

    // 4. Foods with ID remapping (to avoid collisions with SR Legacy)
    eprint!("  Importing foods...");
    let (food_count, id_remap) = import_foods_remapped(&tx, food_csv, source_id, &brand_map)?;
    eprintln!(" {}", food_count);

    // 5. Food nutrients using remapped IDs
    eprint!("  Importing nutrient values...");
    let fn_count = import_food_nutrients_remapped(&tx, food_nutrient_csv, &id_remap)?;
    eprintln!(" {}", fn_count);

    // 6. Portions from branded_food.csv serving info + food_portion.csv
    eprint!("  Importing portions...");
    let portion_count = import_branded_portions(&tx, &serving_map, &id_remap)?;
    if !portion_csv.is_empty() && !measure_unit_csv.is_empty() {
        let measure_units = parse_measure_units(measure_unit_csv)?;
        let extra = import_portions_remapped(&tx, portion_csv, &measure_units, &id_remap)?;
        eprintln!(" {} (+ {} from portions file)", portion_count, extra);
    } else {
        eprintln!(" {}", portion_count);
    }

    tx.commit()?;
    restore_pragmas(conn)?;
    rebuild_fts(conn)?;

    eprintln!(
        "Done! Imported {} branded foods, {} nutrient values.",
        food_count, fn_count
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// CSV import helpers
// ---------------------------------------------------------------------------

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

        stmt.execute(params![id, name, unit, nutrient_nbr, rank])?;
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

        stmt.execute(params![id, description])?;
        count += 1;
    }

    Ok(count)
}

/// Parse branded_food.csv to extract brand names and serving info.
///
/// Returns:
/// - `HashMap<i64, String>`: fdc_id -> brand name
/// - `HashMap<i64, (f64, String, String)>`: fdc_id -> (serving_size, serving_size_unit, household_serving_fulltext)
#[allow(
    clippy::type_complexity,
    reason = "the two maps are documented field by field above"
)]
fn parse_branded_food(
    csv_data: &str,
) -> Result<(HashMap<i64, String>, HashMap<i64, (f64, String, String)>)> {
    let mut brands: HashMap<i64, String> = HashMap::new();
    let mut servings: HashMap<i64, (f64, String, String)> = HashMap::new();

    if csv_data.is_empty() {
        return Ok((brands, servings));
    }

    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    let headers = rdr.headers()?.clone();

    // Find column indices by name since column order may vary
    let fdc_id_idx = headers.iter().position(|h| h == "fdc_id");
    let brand_owner_idx = headers.iter().position(|h| h == "brand_owner");
    let brand_name_idx = headers.iter().position(|h| h == "brand_name");
    let serving_size_idx = headers.iter().position(|h| h == "serving_size");
    let serving_unit_idx = headers.iter().position(|h| h == "serving_size_unit");
    let household_idx = headers
        .iter()
        .position(|h| h == "household_serving_fulltext");

    let fdc_col = fdc_id_idx.unwrap_or(0);

    for result in rdr.records() {
        let record = result?;
        let fdc_id: i64 = match record.get(fdc_col).and_then(|v| v.parse().ok()) {
            Some(id) => id,
            None => continue,
        };

        // Brand: prefer brand_name, fall back to brand_owner
        let brand = brand_name_idx
            .and_then(|i| record.get(i))
            .filter(|s| !s.is_empty())
            .or_else(|| {
                brand_owner_idx
                    .and_then(|i| record.get(i))
                    .filter(|s| !s.is_empty())
            });
        if let Some(b) = brand {
            brands.insert(fdc_id, b.to_string());
        }

        // Serving info
        if let Some(size_idx) = serving_size_idx {
            if let Some(size_str) = record.get(size_idx) {
                if let Ok(size) = size_str.parse::<f64>() {
                    let unit = serving_unit_idx
                        .and_then(|i| record.get(i))
                        .unwrap_or("g")
                        .to_string();
                    let household = household_idx
                        .and_then(|i| record.get(i))
                        .unwrap_or("")
                        .to_string();
                    servings.insert(fdc_id, (size, unit, household));
                }
            }
        }
    }

    Ok((brands, servings))
}

/// Import foods WITHOUT specifying the `id` column, letting SQLite auto-assign
/// new row IDs. Returns the count and a remap from original FDC ID -> new DB ID.
fn import_foods_remapped(
    conn: &Connection,
    csv_data: &str,
    source_id: i64,
    brand_map: &HashMap<i64, String>,
) -> Result<(usize, HashMap<i64, i64>)> {
    let mut stmt = conn.prepare(
        "INSERT INTO foods (description, category_id, brand, is_custom, is_recipe, source_id, source_food_id)
         VALUES (?1, ?2, ?3, 0, 0, ?4, ?5)",
    )?;

    // Cache valid category IDs to avoid FK violations
    let valid_categories: std::collections::HashSet<i64> = {
        let mut s = conn.prepare("SELECT id FROM food_categories")?;
        let ids: Vec<i64> = s
            .query_map([], |row| row.get(0))?
            .filter_map(|r| r.ok())
            .collect();
        ids.into_iter().collect()
    };

    // Dedup index: skip foods that already exist with same name+brand
    let mut dedup = build_dedup_index(conn);

    let mut remap: HashMap<i64, i64> = HashMap::new();
    let mut count = 0;
    let mut skipped = 0usize;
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
        let brand = brand_map.get(&fdc_id).map(|s| s.as_str());

        // Dedup check
        let key = (
            description.to_lowercase(),
            brand.unwrap_or("").to_lowercase(),
        );
        if let Some(&existing_id) = dedup.get(&key) {
            remap.insert(fdc_id, existing_id);
            skipped += 1;
            continue;
        }

        stmt.execute(params![
            description,
            category_id,
            brand,
            source_id,
            fdc_id.to_string()
        ])?;
        let new_id = conn.last_insert_rowid();
        remap.insert(fdc_id, new_id);
        dedup.insert(key, new_id);
        count += 1;

        if count % 50000 == 0 {
            eprint!(
                "\r  Importing foods... {} ({} dupes skipped)",
                count, skipped
            );
        }
    }

    if skipped > 0 {
        eprint!(" ({} dupes skipped)", skipped);
    }
    Ok((count, remap))
}

/// Import food_nutrient records using the ID remap so that `food_id` references
/// the newly-assigned DB IDs instead of the original FDC IDs.
fn import_food_nutrients_remapped(
    conn: &Connection,
    csv_data: &str,
    id_remap: &HashMap<i64, i64>,
) -> Result<usize> {
    // Cache valid nutrient IDs to avoid FK violations
    let valid_nutrients: std::collections::HashSet<i64> = {
        let mut s = conn.prepare("SELECT id FROM nutrients")?;
        let ids: Vec<i64> = s
            .query_map([], |row| row.get(0))?
            .filter_map(|r| r.ok())
            .collect();
        ids.into_iter().collect()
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
        let nutrient_id: i64 = match record[2].parse() {
            Ok(id) => id,
            Err(_) => continue,
        };
        if !valid_nutrients.contains(&nutrient_id) {
            continue;
        }
        let amount: f64 = record[3].parse().unwrap_or(0.0);

        stmt.execute(params![new_id, nutrient_id, amount])?;
        count += 1;

        if count % 500000 == 0 {
            eprint!("\r  Importing nutrient values... {}", count);
        }
    }

    Ok(count)
}

/// Create portion entries from branded_food.csv serving size info.
fn import_branded_portions(
    conn: &Connection,
    serving_map: &HashMap<i64, (f64, String, String)>,
    id_remap: &HashMap<i64, i64>,
) -> Result<usize> {
    let mut stmt = conn.prepare(
        "INSERT INTO food_portions (food_id, amount, unit, gram_weight, description)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;

    let mut count = 0;
    for (fdc_id, (size, unit, household)) in serving_map {
        let new_id = match id_remap.get(fdc_id) {
            Some(&id) => id,
            None => continue,
        };

        if *size <= 0.0 {
            continue;
        }

        let desc = if !household.is_empty() {
            household.clone()
        } else {
            format!("{} {}", size, unit)
        };

        stmt.execute(params![new_id, 1.0, unit, size, desc])?;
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

/// Import food_portion.csv records using the ID remap.
fn import_portions_remapped(
    conn: &Connection,
    csv_data: &str,
    measure_units: &HashMap<String, String>,
    id_remap: &HashMap<i64, i64>,
) -> Result<usize> {
    // Columns: id, fdc_id, seq_num, amount, measure_unit_id, portion_description, modifier, gram_weight, ...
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

        stmt.execute(params![new_id, amount, unit, gram_weight, description])?;
        count += 1;
    }

    Ok(count)
}
