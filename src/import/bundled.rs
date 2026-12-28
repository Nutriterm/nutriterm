//! The built-in USDA foods. `data/catalog.zip` holds what importing the two
//! archives beside it gives, already matched and in id order, because
//! reading those on the first run took seconds. `tests/built_in_catalog.rs`
//! writes the file and fails when it differs from the archives.
use std::collections::HashSet;

use anyhow::{Context, Result};
use rusqlite::{params, Connection, Statement, Transaction};
use serde::de::DeserializeOwned;

use super::{fndds, read_zip_file, sr_legacy};

const CATALOG: &[u8] = include_bytes!("../../data/catalog.zip");

fn read(name: &str) -> Result<String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(CATALOG))?;
    read_zip_file(&mut archive, name)
}

fn rows<T: DeserializeOwned>(name: &str) -> Result<Vec<T>> {
    csv::Reader::from_reader(read(name)?.as_bytes())
        .into_deserialize()
        .collect::<csv::Result<_>>()
        .with_context(|| format!("Could not read the built-in {name}"))
}

/// Diary imports may precede installation of the food catalog.
pub(crate) fn ensure_nutrient_definitions(conn: &Connection) -> Result<()> {
    let mut put = conn.prepare(
        "INSERT OR IGNORE INTO nutrients (id, name, unit, nutrient_nbr, display_order)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for row in rows::<(i64, String, String, String, i64)>("nutrients.csv")? {
        put.execute(row)?;
    }
    Ok(())
}

pub(super) fn insert(tx: &Transaction<'_>) -> Result<()> {
    ensure_nutrient_definitions(tx)?;
    let mut put = tx.prepare("INSERT OR IGNORE INTO food_categories (id, name) VALUES (?1, ?2)")?;
    for row in rows::<(i64, String)>("categories.csv")? {
        put.execute(row)?;
    }

    let sr_legacy = sr_legacy::register_source(tx)?;
    let fndds = fndds::register_source(tx)?;
    let mut put = tx.prepare(
        "INSERT INTO foods
         (id, description, category_id, is_custom, is_recipe, source_id, source_food_id)
         VALUES (?1, ?2, ?3, 0, 0, ?4, ?5)",
    )?;
    for (id, name, category, source, source_id) in
        rows::<(i64, String, Option<i64>, String, String)>("foods.csv")?
    {
        let source = match source.as_str() {
            "sr_legacy" => sr_legacy,
            "fndds" => fndds,
            _ => anyhow::bail!("Unknown source for built-in food {id}"),
        };
        put.execute(params![id, name, category, source, source_id])?;
    }

    insert_amounts(tx)?;

    // Only SR Legacy numbers its portions. SQLite numbers the others.
    let mut put = tx.prepare(
        "INSERT OR IGNORE INTO food_portions (id, food_id, amount, unit, gram_weight, description)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for row in rows::<(Option<i64>, i64, f64, String, f64, String)>("portions.csv")? {
        put.execute(row)?;
    }
    Ok(())
}

/// Until 1.0, an own food saved before the catalog left the survey foods
/// without amounts for its nutrients. One of them, milk, tells for all.
pub(crate) const LACKS_CALORIES: &str = "EXISTS (
    SELECT 1 FROM foods WHERE id = 175306 AND source_food_id = '2705384'
       AND NOT EXISTS (SELECT 1 FROM food_nutrients
                       WHERE food_id = 175306 AND nutrient_id = 1008))";

/// Add what such a diary lacks and leave every amount it has alone.
pub(crate) fn restore_survey_amounts(conn: &Connection) -> Result<()> {
    let sql = format!("SELECT {LACKS_CALORIES}");
    if !conn.query_row(&sql, [], |row| row.get::<_, bool>(0))? {
        return Ok(());
    }
    ensure_nutrient_definitions(conn)?;
    let survey = conn
        .prepare(
            "SELECT f.id FROM foods f JOIN food_sources s ON s.id = f.source_id
             WHERE s.code = 'fndds'",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<HashSet<i64>>>()?;
    let mut put = conn.prepare(
        "INSERT OR IGNORE INTO food_nutrients (food_id, nutrient_id, amount) VALUES (?1, ?2, ?3)",
    )?;
    each_amount(|food, nutrient, amount| {
        if survey.contains(&food) {
            put.execute(params![food, nutrient, amount])?;
        }
        Ok(())
    })
}

/// A statement for every amount would take twice as long.
fn insert_amounts(tx: &Transaction<'_>) -> Result<()> {
    const TOGETHER: usize = 128;
    let prepare = |rows: usize| {
        let values = vec!["(?, ?, ?)"; rows].join(", ");
        tx.prepare(&format!(
            "INSERT OR IGNORE INTO food_nutrients (food_id, nutrient_id, amount) VALUES {values}"
        ))
    };
    let mut put = prepare(TOGETHER)?;
    let mut amounts = Vec::with_capacity(TOGETHER);
    each_amount(|food, nutrient, amount| {
        amounts.push((food, nutrient, amount));
        if amounts.len() == TOGETHER {
            insert_together(&mut put, &amounts)?;
            amounts.clear();
        }
        Ok(())
    })?;
    if !amounts.is_empty() {
        insert_together(&mut prepare(amounts.len())?, &amounts)?;
    }
    Ok(())
}

/// One line for each food and one column for each nutrient, empty when
/// unknown.
fn each_amount(mut take: impl FnMut(i64, i64, f64) -> Result<()>) -> Result<()> {
    let text = read("amounts.csv")?;
    let mut lines = text.lines();
    let nutrients = lines
        .next()
        .context("The built-in amounts are empty")?
        .split(',')
        .skip(1)
        .map(str::parse)
        .collect::<Result<Vec<i64>, _>>()?;
    for line in lines {
        let (food, cells) = line.split_once(',').context("A built-in food is cut off")?;
        let food: i64 = food.parse()?;
        for (amount, nutrient) in cells.split(',').zip(&nutrients) {
            if !amount.is_empty() {
                take(food, *nutrient, amount.parse()?)?;
            }
        }
    }
    Ok(())
}

fn insert_together(put: &mut Statement<'_>, amounts: &[(i64, i64, f64)]) -> Result<()> {
    for (row, (food, nutrient, amount)) in amounts.iter().enumerate() {
        put.raw_bind_parameter(row * 3 + 1, food)?;
        put.raw_bind_parameter(row * 3 + 2, nutrient)?;
        put.raw_bind_parameter(row * 3 + 3, amount)?;
    }
    put.raw_execute()?;
    Ok(())
}
