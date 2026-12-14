use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{params, Connection};

use super::{build_dedup_index, rebuild_fts, restore_pragmas, setup_bulk_pragmas};

// OFF nutrient columns → USDA nutrient IDs
const NUTRIENT_MAP: &[(&str, i64, f64)] = &[
    ("energy-kcal_100g", 1008, 1.0),   // kcal
    ("proteins_100g", 1003, 1.0),      // g
    ("fat_100g", 1004, 1.0),           // g
    ("carbohydrates_100g", 1005, 1.0), // g
    ("fiber_100g", 1079, 1.0),         // g
    ("sugars_100g", 2000, 1.0),        // g
    ("saturated-fat_100g", 1258, 1.0), // g
    ("sodium_100g", 1093, 1000.0),     // OFF=g, USDA=mg, multiply by 1000
];

/// Import Open Food Facts from a TSV file.
pub fn import_from_file(conn: &Connection, path: &Path) -> Result<()> {
    if path.extension().map(|e| e == "gz").unwrap_or(false) {
        anyhow::bail!(
            "Please decompress the file first: gunzip {}",
            path.display()
        );
    }

    eprintln!("Importing Open Food Facts from {}...", path.display());
    eprintln!("This may take several minutes for the full dataset.");

    setup_bulk_pragmas(conn)?;

    // Register source
    let now = chrono::Local::now().to_rfc3339();
    conn.execute(
        "INSERT OR IGNORE INTO food_sources (code, name, version, imported_at) VALUES (?1, ?2, ?3, ?4)",
        params!["off", "Open Food Facts", "2024", now],
    )?;
    let source_id: i64 = conn.query_row(
        "SELECT id FROM food_sources WHERE code = 'off'",
        [],
        |row| row.get(0),
    )?;

    let file = File::open(path).context("Failed to open OFF data file")?;
    let reader = BufReader::with_capacity(1024 * 1024, file); // 1MB buffer

    let mut rdr = csv::ReaderBuilder::new()
        .delimiter(b'\t')
        .flexible(true) // OFF has inconsistent column counts
        .from_reader(reader);

    let headers = rdr.headers()?.clone();

    // Find column indices
    let code_idx = headers.iter().position(|h| h == "code");
    let name_idx = headers.iter().position(|h| h == "product_name");
    let brands_idx = headers.iter().position(|h| h == "brands");
    let serving_idx = headers.iter().position(|h| h == "serving_size");

    // Map nutrient columns
    let nutrient_indices: Vec<(usize, i64, f64)> = NUTRIENT_MAP
        .iter()
        .filter_map(|(col, nid, mult)| {
            headers
                .iter()
                .position(|h| h == *col)
                .map(|idx| (idx, *nid, *mult))
        })
        .collect();

    let name_col = name_idx.context("product_name column not found in OFF data")?;

    // Dedup index: skip foods that already exist with same name+brand
    let mut dedup = build_dedup_index(conn);

    let tx = conn.unchecked_transaction()?;

    let mut food_stmt = tx.prepare(
        "INSERT INTO foods (description, brand, is_custom, is_recipe, source_id, source_food_id)
         VALUES (?1, ?2, 0, 0, ?3, ?4)",
    )?;
    let mut nutrient_stmt = tx.prepare(
        "INSERT OR IGNORE INTO food_nutrients (food_id, nutrient_id, amount) VALUES (?1, ?2, ?3)",
    )?;
    let mut portion_stmt = tx.prepare(
        "INSERT INTO food_portions (food_id, amount, unit, gram_weight, description) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;

    let mut count = 0u64;
    let mut skipped = 0u64;

    for result in rdr.records() {
        let record = match result {
            Ok(r) => r,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };

        // Get product name — skip if empty
        let name = match record.get(name_col) {
            Some(n) if !n.trim().is_empty() => n.trim(),
            _ => {
                skipped += 1;
                continue;
            }
        };

        // Parse nutrients — skip if all zero/missing
        let mut nutrients: Vec<(i64, f64)> = Vec::new();
        let mut has_any = false;
        for &(col_idx, nutrient_id, multiplier) in &nutrient_indices {
            if let Some(val_str) = record.get(col_idx) {
                if let Ok(val) = val_str.parse::<f64>() {
                    if val > 0.0 {
                        has_any = true;
                        nutrients.push((nutrient_id, val * multiplier));
                    }
                }
            }
        }

        if !has_any {
            skipped += 1;
            continue;
        }

        let barcode = code_idx.and_then(|i| record.get(i)).unwrap_or("");
        let brand = brands_idx
            .and_then(|i| record.get(i))
            .filter(|s| !s.is_empty());

        // Build description: include brand if available
        let description = if let Some(b) = brand {
            if name.to_lowercase().contains(&b.to_lowercase()) {
                name.to_string()
            } else {
                format!("{} ({})", name, b)
            }
        } else {
            name.to_string()
        };

        // Dedup check
        let key = (
            description.to_lowercase(),
            brand.unwrap_or("").to_lowercase(),
        );
        if dedup.contains_key(&key) {
            skipped += 1;
            continue;
        }

        // Insert food
        food_stmt.execute(params![description, brand, source_id, barcode])?;
        let food_id = tx.last_insert_rowid();
        dedup.insert(key, food_id);

        // Insert nutrients
        for (nutrient_id, amount) in &nutrients {
            nutrient_stmt.execute(params![food_id, nutrient_id, amount])?;
        }

        // Parse serving size if available (e.g. "30g", "1 cup (240ml)")
        if let Some(serving_str) = serving_idx
            .and_then(|i| record.get(i))
            .filter(|s| !s.is_empty())
        {
            if let Some(grams) = parse_serving_grams(serving_str) {
                portion_stmt.execute(params![food_id, 1.0, "serving", grams, serving_str])?;
            }
        }

        count += 1;

        if count.is_multiple_of(100_000) {
            eprint!("\r  Imported {} foods ({} skipped)...", count, skipped);
        }
    }

    drop(food_stmt);
    drop(nutrient_stmt);
    drop(portion_stmt);
    tx.commit()?;
    restore_pragmas(conn)?;
    rebuild_fts(conn)?;

    eprintln!(
        "\r  Done! Imported {} foods ({} skipped for missing data).",
        count, skipped
    );
    Ok(())
}

/// Try to extract gram weight from a serving size string like "30g", "100 g", "1 cup (240ml)"
fn parse_serving_grams(s: &str) -> Option<f64> {
    let s = s.trim().to_lowercase();

    // Try "Ng" or "N g" pattern
    if let Some(pos) = s.find('g') {
        let before = s[..pos].trim();
        // Make sure the 'g' is not part of a longer unit
        let after = &s[pos + 1..];
        if after.is_empty() || after.starts_with(' ') || after.starts_with(')') {
            if let Ok(val) = before.parse::<f64>() {
                return Some(val);
            }
            // Try last number before 'g': "1 cup (30g)" → find "30"
            if let Some((i, c)) = before
                .char_indices()
                .rfind(|&(_, c)| !c.is_ascii_digit() && c != '.')
            {
                if let Ok(val) = before[i + c.len_utf8()..].parse::<f64>() {
                    return Some(val);
                }
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::parse_serving_grams;

    #[test]
    fn serving_grams_plain_and_in_parentheses() {
        assert_eq!(parse_serving_grams("30g"), Some(30.0));
        assert_eq!(parse_serving_grams("100 g"), Some(100.0));
        assert_eq!(parse_serving_grams("1 cup (30g)"), Some(30.0));
        assert_eq!(parse_serving_grams("1 cup (240ml)"), None);
    }

    #[test]
    fn serving_grams_after_a_multibyte_char() {
        // Open Food Facts serving sizes are free text in every language;
        // the number used to be sliced one byte past the char before it.
        assert_eq!(parse_serving_grams("1 pièce (≈30g)"), Some(30.0));
        assert_eq!(parse_serving_grams("1 portion ~ ½·25g"), Some(25.0));
    }
}
