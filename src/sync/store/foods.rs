//! Catalog references use a source's own identifier. A missing or ambiguous
//! catalog must never silently attach an entry to the wrong local food.
//! Recipes and custom foods carry their own servings and nutrient facts.
use super::{bind, identity, local_id, required_id, rows_with};
use crate::sync::records::{Extra, Food, FoodRef, Record, Records};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

fn unit(value: &str) -> String {
    let normalized = value.trim().to_ascii_uppercase();
    match normalized.as_str() {
        "MCG" | "µG" | "μG" => "UG".into(),
        _ => normalized,
    }
}

// A barcode can keep its identity after a nutrition label changes. Bind a
// reference to every measured nutrient, including reported zeroes. The hash
// is independent of local row IDs, ingestion order, and translated labels.
pub(super) fn facts_digest(db: &Connection, food_id: i64) -> Result<String> {
    let mut digest = Sha256::new();
    let mut stmt = db.prepare_cached(
        "SELECT f.nutrient_id,n.unit,f.amount FROM food_nutrients f
         LEFT JOIN nutrients n ON n.id=f.nutrient_id
         WHERE f.food_id=?1 ORDER BY f.nutrient_id",
    )?;
    let mut iter = stmt.query([food_id])?;
    while let Some(row) = iter.next()? {
        let id: i64 = row.get(0)?;
        let units = unit(&row.get::<_, String>(1)?);
        let amount: f64 = row.get(2)?;
        ensure!(
            amount.is_finite(),
            "Invalid nutrient amount in the local catalog."
        );
        add_fact(&mut digest, id, &units, amount);
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn add_fact(digest: &mut Sha256, id: i64, units: &str, amount: f64) {
    digest.update(id.to_be_bytes());
    digest.update((units.len() as u64).to_be_bytes());
    digest.update(units.as_bytes());
    digest.update(amount.to_be_bytes());
}

/// The same digest for facts that arrived with a custom food.
pub(super) fn recorded_facts(food: &Food) -> String {
    let mut rows: Vec<_> = food.nutrients.iter().collect();
    rows.sort_by_key(|row| row.0);
    let mut digest = Sha256::new();
    for (id, _, units, amount) in rows {
        add_fact(&mut digest, *id, &unit(units), *amount);
    }
    format!("{:x}", digest.finalize())
}

// A year of meals often references the same catalog row hundreds of times.
// Reuse the nutrient lookup only within this read of the SQLite snapshot.
#[derive(Default)]
pub(super) struct References(std::collections::HashMap<i64, FoodRef>);

impl References {
    pub(super) fn get(&mut self, db: &Connection, id: i64) -> Result<FoodRef> {
        if let Some(food) = self.0.get(&id) {
            return Ok(food.clone());
        }
        let food = reference(db, id)?;
        self.0.insert(id, food.clone());
        Ok(food)
    }
}

fn reference(db: &Connection, id: i64) -> Result<FoodRef> {
    let mut stmt = db.prepare_cached(
        "SELECT f.is_custom=1 OR f.is_recipe=1,s.code,f.source_food_id,f.description
         FROM foods f LEFT JOIN food_sources s ON s.id=f.source_id WHERE f.id=?1",
    )?;
    let (private, source, source_id, description): (bool, Option<String>, Option<String>, String) =
        stmt.query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    if private {
        return Ok(FoodRef::Custom(identity(db, "food", id)?));
    }
    let source = source.context("Local food missing catalog source")?;
    Ok(FoodRef::Catalog {
        label: (!super::portable::bundled(&source)).then(|| super::label(&description)),
        source,
        id: source_id.context("Local food missing source identifier")?,
        facts: facts_digest(db, id)?,
    })
}

#[derive(Debug)]
pub(super) struct CatalogIssue(String);

impl std::fmt::Display for CatalogIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CatalogIssue {}

/// A catalog food by its source's own identifier. The plus sign keeps SQLite
/// off the index on `is_custom`, which matches the whole catalog.
pub(in crate::sync) const CATALOG: &str = "FROM foods f JOIN food_sources s ON s.id=f.source_id
     WHERE s.code=?1 AND f.source_food_id=?2 AND +f.is_custom=0 AND f.is_recipe=0";

pub(super) fn resolve(db: &Connection, r: &FoodRef) -> Result<i64> {
    match r {
        FoodRef::Custom(k) => required_id(db, k),
        FoodRef::Catalog {
            source,
            id,
            facts,
            label,
        } => {
            let mut stmt = db.prepare_cached(&format!("SELECT f.id {CATALOG} LIMIT 2"))?;
            let mut iter = stmt.query(params![source, id])?;
            let issue = |reason: &str| {
                CatalogIssue(format!(
                    "{reason} for {} food {}{}. Install the matching catalog or make custom copies on the device with the catalog, then sync again.",
                    super::label(source),
                    super::label(id),
                    label
                        .as_ref()
                        .map_or_else(String::new, |s| format!(" ({})", super::label(s)))
                ))
            };
            let found = iter.next()?.ok_or_else(|| issue("No match"))?.get(0)?;
            ensure!(iter.next()?.is_none(), issue("Multiple matches"));
            ensure!(
                &facts_digest(db, found)? == facts,
                issue("Nutrition facts differ")
            );
            Ok(found)
        }
    }
}

pub(super) fn read(
    db: &Connection,
    out: &mut Records,
    refs: &mut References,
    named: &BTreeSet<String>,
) -> Result<()> {
    rows_with(db,
        "WITH RECURSIVE needed(id) AS (
            SELECT id FROM foods WHERE (is_custom=1 OR is_recipe=1) AND deleted_at IS NULL
            UNION SELECT food_id FROM diary_entries WHERE deleted_at IS NULL
            UNION SELECT e.food_id FROM day_template_entries e JOIN day_templates t ON t.id=e.template_id
              WHERE e.deleted_at IS NULL AND t.deleted_at IS NULL
            UNION SELECT s.local_id FROM json_each(?1) JOIN sync_named n ON n.wire=value
              JOIN sync_entities s ON s.wire=n.wire WHERE s.kind='food'
            UNION SELECT i.food_id FROM recipe_ingredients i JOIN needed n ON i.recipe_id=n.id
         )
         SELECT f.id,f.description,f.brand,f.is_recipe,f.created_at,f.deleted_at IS NOT NULL,
           (SELECT gtin FROM food_barcodes WHERE food_id=f.id)
         FROM foods f JOIN needed n ON n.id=f.id WHERE f.is_custom=1 OR f.is_recipe=1",
        [serde_json::to_string(named)?],
        |row| {
            let id = row.get(0)?;
            let key = identity(db,"food",id)?;
            let nutrients = db.prepare_cached(
                "SELECT n.id,n.name,n.unit,fn.amount FROM food_nutrients fn JOIN nutrients n ON fn.nutrient_id=n.id
                 WHERE fn.food_id=?1 ORDER BY n.id"
            )?.query_map([id],|r| {
                let nutrient = r.get(0)?;
                // The CLI seeds its own names before first-run catalog setup.
                // Known ID labels are presentation, not a nutrient change.
                let name = match crate::nutrition::nutrient_name(nutrient) {
                    Some(label) => label.to_owned(),
                    None => r.get(1)?,
                };
                Ok((nutrient,name,unit(&r.get::<_,String>(2)?),r.get(3)?))
            })?
                .collect::<rusqlite::Result<_>>()?;
            let portions = db.prepare_cached(
                "SELECT amount,unit,gram_weight,description FROM food_portions WHERE food_id=?1 ORDER BY id"
            )?.query_map([id],|r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut ingredients = Vec::new();
            let mut stmt = db.prepare_cached("SELECT food_id,gram_weight,sort_order FROM recipe_ingredients
                   WHERE recipe_id=?1 ORDER BY sort_order,food_id")?;
            let mut iter = stmt.query([id])?;
            while let Some(r) = iter.next()? {
                ingredients.push((refs.get(db,r.get(0)?)?,r.get(1)?,r.get(2)?));
            }
            out.insert(key,Record::Food(Food{
                servings: super::metadata(db,format!("recipe_servings/{id}"))?.and_then(|s|s.parse().ok()),
                yield_grams: super::metadata(db,format!("recipe_yield/{id}"))?.map(|s|s.parse()).transpose()?,
                description:row.get(1)?,brand:row.get(2)?,recipe:row.get(3)?,created_at:row.get(4)?,
                retired:row.get(5)?,gtin:row.get(6)?,nutrients,portions,ingredients,extra:Extra::default(),
            }));
            Ok(())
        },
    )
}

pub(super) fn save(db: &Connection, key: &str, food: &Food) -> Result<()> {
    let id = if let Some(id) = local_id(db, key)? {
        id
    } else {
        let id = crate::db::next_local_food_id(db);
        let available: bool = db.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM foods WHERE id=?1)",
            [id],
            |r| r.get(0),
        )?;
        ensure!(available, "Cannot allocate a custom food.");
        bind(db, key, id)?;
        id
    };
    db.execute(
        "INSERT INTO foods(id,description,brand,is_recipe,is_custom,created_at,deleted_at)
         VALUES (?1,?2,?3,?4,?5,?6,CASE WHEN ?7 THEN CURRENT_TIMESTAMP END)
         ON CONFLICT(id) DO UPDATE SET description=?2,brand=?3,is_recipe=?4,is_custom=?5,created_at=?6,
             deleted_at=excluded.deleted_at WHERE foods.is_custom=1 OR foods.is_recipe=1",
        params![id,food.description,food.brand,food.recipe,!food.recipe,food.created_at,food.retired],
    )?;
    ensure!(db.changes() == 1, "Cannot replace a catalog food.");
    if let Some(code) = &food.gtin {
        crate::barcode::assign(db, id, code)?;
    } else {
        db.execute("DELETE FROM food_barcodes WHERE food_id=?1", [id])?;
    }
    db.execute("DELETE FROM foods_fts WHERE rowid=?1", [id])?;
    if !food.retired {
        db.execute(
            "INSERT INTO foods_fts(rowid,description,brand) VALUES (?1,?2,COALESCE(?3,''))",
            params![id, food.description, food.brand],
        )?;
    }
    Ok(())
}

pub(super) fn details(db: &Connection, key: &str, food: &Food) -> Result<()> {
    let id = required_id(db, key)?;
    db.execute("DELETE FROM food_nutrients WHERE food_id=?1", [id])?;
    for (nutrient, name, units, amount) in &food.nutrients {
        let expected = crate::nutrition::nutrient_unit(*nutrient);
        ensure!(
            !units.is_empty() && (expected.is_empty() || unit(expected) == *units),
            "Unexpected unit for a synced nutrient."
        );
        db.execute(
            "INSERT OR IGNORE INTO nutrients(id,name,unit) VALUES (?1,?2,?3)",
            params![nutrient, name, units],
        )?;
        let local: String = db.query_row(
            "SELECT unit FROM nutrients WHERE id=?1",
            [nutrient],
            |row| row.get(0),
        )?;
        ensure!(
            unit(&local) == *units,
            "Nutrient units differ between devices."
        );
        db.execute(
            "INSERT INTO food_nutrients(food_id,nutrient_id,amount) VALUES (?1,?2,?3)",
            params![id, nutrient, amount],
        )?;
    }
    db.execute("DELETE FROM food_portions WHERE food_id=?1", [id])?;
    for (qty, unit, grams, description) in &food.portions {
        db.execute("INSERT INTO food_portions(food_id,amount,unit,gram_weight,description) VALUES (?1,?2,?3,?4,?5)",
            params![id,qty,unit,grams,description])?;
    }
    super::set_metadata(
        db,
        format!("recipe_servings/{id}"),
        food.servings.map(|s| s.to_string()).as_deref(),
    )?;
    super::set_metadata(
        db,
        format!("recipe_yield/{id}"),
        food.yield_grams.map(|g| g.to_string()).as_deref(),
    )?;
    db.execute("DELETE FROM recipe_ingredients WHERE recipe_id=?1", [id])?;
    for (r, grams, order) in &food.ingredients {
        db.execute("INSERT INTO recipe_ingredients(recipe_id,food_id,gram_weight,sort_order) VALUES (?1,?2,?3,?4)",
            params![id,resolve(db,r)?,grams,order])?;
    }
    Ok(())
}
