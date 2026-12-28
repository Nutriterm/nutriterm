use anyhow::Result;
use rusqlite::{params, Connection};

use super::{begin_import, catalog_names, rebuild_fts};

const SUPPLEMENTS_JSON: &str = include_str!("../../data/supplements.json");
// Stable catalog IDs, indexed by supp_N. Never compact this range when
// an earlier entry is skipped or another dataset is installed first.
const FIRST_SUPPLEMENT_ID: i64 = 2_163_158;

#[derive(serde::Deserialize)]
struct Supplement {
    name: String,
    serving: String,
    serving_grams: f64,
    nutrients: Vec<(i64, f64)>,
}

/// Early catalogs filed three explicit DFE label values as total folate.
/// Only correct the original rows, leaving edits and other sources alone.
pub(crate) fn correct_dfe_labels(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE food_nutrients AS old SET nutrient_id = 1190
         WHERE old.nutrient_id = 1177 AND old.food_id IN (2163170, 2163171, 2163172)
           AND EXISTS (SELECT 1 FROM nutrients WHERE id = 1190)
           AND NOT EXISTS (SELECT 1 FROM food_nutrients n
                           WHERE n.food_id = old.food_id AND n.nutrient_id = 1190)
           AND EXISTS (
                SELECT 1 FROM foods f JOIN food_sources s ON f.source_id = s.id
                WHERE f.id = old.food_id AND s.code = 'supplements'
                  AND f.is_custom = 0 AND f.is_recipe = 0
                  AND (f.id, f.source_food_id, f.description, old.amount) IN (
                    (2163170, 'supp_12', 'Folate (Folic Acid) 400 mcg DFE', 80000),
                    (2163171, 'supp_13', 'Folate (Folic Acid) 800 mcg DFE', 160000),
                    (2163172, 'supp_14', 'Methylfolate 1000 mcg DFE', 200000)
                  ))",
        [],
    )?;
    Ok(())
}

/// Import the built-in curated supplement list into the database.
pub fn import_builtin(conn: &Connection) -> Result<()> {
    let tx = begin_import(conn)?;
    let (count, skipped) = insert_builtin(&tx)?;
    rebuild_fts(&tx)?;
    tx.commit()?;
    eprintln!("Imported {count} supplements ({skipped} skipped as duplicates).");
    Ok(())
}

pub(super) fn insert_builtin(conn: &rusqlite::Transaction<'_>) -> Result<(u64, u64)> {
    let supplements: Vec<Supplement> = serde_json::from_str(SUPPLEMENTS_JSON)?;

    // Register source
    let now = chrono::Local::now().to_rfc3339();
    conn.execute(
        "INSERT OR IGNORE INTO food_sources (code, name, version, imported_at) VALUES (?1, ?2, ?3, ?4)",
        params!["supplements", "Built-in Supplements", "1.0", now],
    )?;
    let source_id: i64 = conn.query_row(
        "SELECT id FROM food_sources WHERE code = 'supplements'",
        [],
        |row| row.get(0),
    )?;

    let mut names = catalog_names(conn)?;

    let mut count: u64 = 0;
    let mut skipped: u64 = 0;

    for (index, supp) in supplements.iter().enumerate() {
        if !names.insert(supp.name.to_lowercase()) {
            skipped += 1;
            continue;
        }

        // Insert the food
        let food_id = FIRST_SUPPLEMENT_ID + index as i64;
        conn.execute(
            "INSERT INTO foods (id, description, is_custom, is_recipe, source_id, source_food_id)
             VALUES (?1, ?2, 0, 0, ?3, ?4)",
            params![food_id, supp.name, source_id, format!("supp_{index}")],
        )?;

        // Insert nutrients (amounts are per serving, convert to per-100g for consistency)
        let scale = if supp.serving_grams > 0.0 {
            100.0 / supp.serving_grams
        } else {
            1.0
        };
        for (nutrient_id, amount) in &supp.nutrients {
            conn.execute(
                "INSERT OR IGNORE INTO food_nutrients (food_id, nutrient_id, amount) VALUES (?1, ?2, ?3)",
                params![food_id, nutrient_id, amount * scale],
            )?;
        }

        // Add a portion for the serving size
        conn.execute(
            "INSERT INTO food_portions (food_id, amount, unit, gram_weight, description) VALUES (?1, 1, ?2, ?3, ?4)",
            params![food_id, supp.serving, supp.serving_grams, supp.serving],
        )?;

        count += 1;
    }

    Ok((count, skipped))
}
