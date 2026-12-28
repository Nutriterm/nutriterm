//! Portable copies of optional catalog foods.
//!
//! Every client resolves the bundled catalogs. A Branded, DSLD or Open Food
//! Facts reference only resolves where that catalog is installed, and phones
//! can't install them. A custom food already carries its own facts to every
//! client. On request, copy each referenced optional food to a custom one
//! and move its references across. No new wire format is involved.
//!
//! The copy's identity comes from the source, the source's identifier and
//! every nutrient. Two devices converting the same food offline produce the
//! same record. A label revision has other facts, so it gets its own copy.
use super::{bind, foods, local_id, FoodRef, Record, Records};
use crate::db::Database;
use crate::sync::concurrent;
use crate::sync::records::{self, references, references_mut};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

/// The range every client accepts for a nutrient and for a serving weight.
const MAX_AMOUNT: f64 = 1e12;
const WEIGHTS: std::ops::RangeInclusive<f64> = 0.001..=100_000.0;

// The live foods a snapshot has to describe, as in foods::read.
const NEEDED: &str = "WITH RECURSIVE needed(id) AS (
    SELECT id FROM foods WHERE (is_custom=1 OR is_recipe=1) AND deleted_at IS NULL
    UNION SELECT food_id FROM diary_entries WHERE deleted_at IS NULL
    UNION SELECT e.food_id FROM day_template_entries e JOIN day_templates t ON t.id=e.template_id
      WHERE e.deleted_at IS NULL AND t.deleted_at IS NULL
    UNION SELECT i.food_id FROM recipe_ingredients i JOIN needed n ON i.recipe_id=n.id
  )
  SELECT f.id,s.code,COALESCE(f.source_food_id,''),f.description,f.brand
  FROM needed n JOIN foods f ON f.id=n.id JOIN food_sources s ON s.id=f.source_id
  WHERE COALESCE(f.is_custom,0)=0 AND COALESCE(f.is_recipe,0)=0
  ORDER BY f.description,f.id";

#[derive(Debug, Clone, Serialize)]
pub struct OptionalFood {
    pub source: String,
    pub id: String,
    pub name: String,
    #[serde(skip)]
    local: i64,
    #[serde(skip)]
    description: String,
    #[serde(skip)]
    brand: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PortableCopies {
    pub foods: Vec<OptionalFood>,
    pub entries: usize,
    pub template_items: usize,
    pub ingredients: usize,
    pub applied: bool,
}

pub(super) fn bundled(source: &str) -> bool {
    matches!(source, "sr_legacy" | "fndds" | "supplements")
}

fn key(source: &str, id: &str, facts: &str, label: &[&str]) -> String {
    let mut digest = Sha256::new();
    digest.update(b"nutriterm/portable/v1");
    for part in [source, id, facts].iter().chain(label) {
        digest.update((part.len() as u64).to_be_bytes());
        digest.update(part.as_bytes());
    }
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest.finalize()[..16]);
    let uuid = uuid::Builder::from_custom_bytes(bytes).into_uuid();
    format!("food/{uuid}")
}

// Catalog text can hold control characters that no client accepts.
fn clean(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(in crate::sync) fn used(db: &Connection) -> Result<Vec<OptionalFood>> {
    let mut stmt = db.prepare(NEEDED)?;
    let rows = stmt.query_map([], |r| {
        let description: String = r.get(3)?;
        let source: String = r.get(1)?;
        let id: String = r.get(2)?;
        let mut name = clean(&description);
        if name.is_empty() {
            name = clean(&format!("Food {source} {id}"));
        }
        Ok(OptionalFood {
            local: r.get(0)?,
            source,
            id,
            name,
            description,
            brand: r.get(4)?,
        })
    })?;
    let mut foods = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    foods.retain(|food| !bundled(&food.source));
    Ok(foods)
}

/// Distinct optional references among these records.
pub(in crate::sync) fn count<'a>(sides: impl IntoIterator<Item = &'a Records>) -> usize {
    let mut found = HashSet::new();
    for record in sides.into_iter().flat_map(BTreeMap::values) {
        references(record, |r| {
            if matches!(r, FoodRef::Catalog { source, .. } if !bundled(source)) {
                found.insert(r.clone());
            }
        });
    }
    found.len()
}

/// Once either side has a verified copy, its original reference and the copy
/// name the same facts. Compare them as one food. Otherwise converting on
/// one device would conflict with a quantity edited on another, and logging
/// from the catalog again would bring the unavailable reference back.
pub(in crate::sync) fn unify<'a>(sides: [&'a Records; 3]) -> [Cow<'a, Records>; 3] {
    let mut copies: HashMap<FoodRef, Option<String>> = HashMap::new();
    for record in sides.into_iter().flat_map(BTreeMap::values) {
        references(record, |r| {
            let FoodRef::Catalog {
                source, id, facts, ..
            } = r
            else {
                return;
            };
            if bundled(source) || copies.contains_key(r) {
                return;
            }
            let key = key(source, id, facts, &[]);
            let live = sides[1..].iter().any(|side| side.contains_key(&key));
            let exact = sides.iter().filter_map(|side| side.get(&key)).all(
                |rec| matches!(rec, Record::Food(f) if !f.recipe && foods::recorded_facts(f) == *facts),
            );
            copies.insert(r.clone(), (live && exact).then_some(key));
        });
    }
    sides.map(|side| {
        let mut result = Cow::Borrowed(side);
        if copies.values().all(Option::is_none) {
            return result;
        }
        for (key, record) in side {
            let mut affected = false;
            references(record, |r| {
                affected |= matches!(copies.get(r), Some(Some(_)));
            });
            if !affected {
                continue;
            }
            if let Some(record) = result.to_mut().get_mut(key) {
                references_mut(record, |r| {
                    if let Some(Some(copy)) = copies.get(r) {
                        *r = FoodRef::Custom(copy.clone());
                    }
                });
            }
        }
        result
    })
}

fn insert(db: &Connection, key: &str, food: &OptionalFood) -> Result<i64> {
    let excessive: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM food_nutrients
         WHERE food_id=?1 AND NOT (amount BETWEEN 0 AND ?2))",
        params![food.local, MAX_AMOUNT],
        |r| r.get(0),
    )?;
    ensure!(
        !excessive,
        "Can't copy {} ({} {}). Its catalog has an invalid nutrient amount. No changes made.",
        records::label(&food.name),
        records::label(&food.source),
        records::label(&food.id)
    );
    let id = crate::db::next_local_food_id(db);
    bind(db, key, id)?;
    let brand = food.brand.as_deref().map(clean).filter(|s| !s.is_empty());
    // No timestamp. Another device's copy has to be the same record.
    db.execute(
        "INSERT INTO foods(id,description,brand,is_recipe,is_custom) VALUES (?1,?2,?3,0,1)",
        params![id, food.name, brand],
    )?;
    db.execute(
        "INSERT INTO food_barcodes(food_id,gtin)
         SELECT ?1,gtin FROM food_barcodes WHERE food_id=?2",
        params![id, food.local],
    )?;
    db.execute(
        "INSERT INTO foods_fts(rowid,description,brand) VALUES (?1,?2,COALESCE(?3,''))",
        params![id, food.name, brand],
    )?;
    db.execute(
        "INSERT INTO food_nutrients(food_id,nutrient_id,amount)
         SELECT ?1,nutrient_id,amount FROM food_nutrients WHERE food_id=?2",
        params![id, food.local],
    )?;
    // Catalog imports can list a merged product's servings in any order.
    // Sort them, and leave out weights that no client would accept.
    let mut portions = db
        .prepare("SELECT gram_weight,description,unit,amount FROM food_portions WHERE food_id=?1")?
        .query_map([food.local], |r| {
            Ok((
                r.get::<_, f64>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, f64>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    portions.retain(|p| WEIGHTS.contains(&p.0) && p.3 > 0.0 && p.3 <= MAX_AMOUNT);
    for (grams, name, unit, _) in &mut portions {
        *unit = clean(unit);
        *name = name.as_deref().map(clean).filter(|s| !s.is_empty());
        if name.is_none() && unit.is_empty() {
            *name = Some(format!("{grams} g"));
        }
    }
    portions.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then_with(|| (&a.1, &a.2).cmp(&(&b.1, &b.2)))
            .then_with(|| a.3.total_cmp(&b.3))
    });
    portions.dedup();
    for (grams, name, unit, amount) in portions {
        db.execute(
            "INSERT INTO food_portions(food_id,amount,unit,gram_weight,description)
             VALUES (?1,?2,?3,?4,?5)",
            params![id, amount, unit, grams, name],
        )?;
    }
    Ok(id)
}

// Put the original references back and leave out the copies. What remains
// has to be the diary we started from.
fn original(mut records: Records, copies: &BTreeMap<String, FoodRef>) -> Result<Records> {
    records.retain(|key, _| !copies.contains_key(key));
    for record in records.values_mut() {
        references_mut(record, |r| {
            if let FoodRef::Custom(key) = r {
                if let Some(source) = copies.get(key) {
                    *r = source.clone();
                }
            }
        });
    }
    let mut records = concurrent::recipes(&records)?.into_owned();
    for record in records.values_mut() {
        if let Record::Food(food) = record {
            // Ingredients that tie on position are read back by local ID.
            food.ingredients.sort_by_cached_key(|(food, _, order)| {
                (*order, serde_json::to_string(food).unwrap_or_default())
            });
        }
    }
    Ok(records)
}

/// Rehearse or save copies for every optional food this diary references.
/// A rehearsal runs the same writes and checks, then rolls them back.
pub(in crate::sync) fn convert(db: &Database, apply: bool) -> Result<PortableCopies> {
    super::initialize(&db.conn)?;
    let tx = Transaction::new_unchecked(&db.conn, TransactionBehavior::Immediate)?;
    let mut result = PortableCopies {
        foods: used(&tx)?,
        entries: 0,
        template_items: 0,
        ingredients: 0,
        applied: false,
    };
    if result.foods.is_empty() {
        return Ok(result);
    }
    let before = super::read(&tx).context("Could not read the local diary")?;
    let mut copies = BTreeMap::new();
    for food in &result.foods {
        let facts = foods::facts_digest(&tx, food.local)?;
        let rows: i64 = tx.query_row(
            &format!("SELECT COUNT(*) {}", foods::CATALOG),
            params![food.source, food.id],
            |r| r.get(0),
        )?;
        // Some labels have no barcode, or share one. Never fold two such
        // products into one name because their nutrients happen to match.
        let brand = food.brand.as_deref().unwrap_or_default();
        let label: &[&str] = if food.id.is_empty() || rows != 1 {
            &[&food.description, brand]
        } else {
            &[]
        };
        let key = key(&food.source, &food.id, &facts, label);
        let copy = match local_id(&tx, &key)? {
            Some(id) => {
                let custom: bool = tx.query_row(
                    "SELECT is_custom=1 AND is_recipe=0 FROM foods WHERE id=?1",
                    [id],
                    |r| r.get(0),
                )?;
                ensure!(
                    custom && foods::facts_digest(&tx, id)? == facts,
                    "An earlier copy of {} has different nutrition facts. No changes made.",
                    records::label(&food.name)
                );
                id
            }
            None => insert(&tx, &key, food)?,
        };
        copies.insert(
            key,
            FoodRef::Catalog {
                source: food.source.clone(),
                id: food.id.clone(),
                facts,
                label: None,
            },
        );
        result.entries += tx.execute(
            "UPDATE diary_entries SET food_id=?1 WHERE food_id=?2 AND deleted_at IS NULL",
            [copy, food.local],
        )?;
        result.template_items += tx.execute(
            "UPDATE day_template_entries SET food_id=?1 WHERE food_id=?2 AND deleted_at IS NULL
             AND template_id IN (SELECT id FROM day_templates WHERE deleted_at IS NULL)",
            [copy, food.local],
        )?;
        // A recipe can already list the copy beside the catalog food. Each
        // ingredient has a single row, so keep their combined weight.
        let joined = tx.execute(
            "UPDATE recipe_ingredients AS a
             SET gram_weight=a.gram_weight+b.gram_weight,sort_order=MIN(a.sort_order,b.sort_order)
             FROM recipe_ingredients b
             WHERE a.food_id=?1 AND b.food_id=?2 AND a.recipe_id=b.recipe_id",
            [copy, food.local],
        )?;
        tx.execute(
            "DELETE FROM recipe_ingredients WHERE food_id=?2
             AND recipe_id IN (SELECT recipe_id FROM recipe_ingredients WHERE food_id=?1)",
            [copy, food.local],
        )?;
        result.ingredients += joined
            + tx.execute(
                "UPDATE recipe_ingredients SET food_id=?1 WHERE food_id=?2",
                [copy, food.local],
            )?;
    }
    let after = super::read(&tx)?;
    let added: Records = after
        .iter()
        .filter(|(key, _)| copies.contains_key(*key))
        .map(|(key, record)| (key.clone(), record.clone()))
        .collect();
    records::validate(&added)?;
    ensure!(
        used(&tx)?.is_empty()
            && added.len() == copies.len()
            && original(before, &copies)? == original(after, &copies)?,
        "Could not copy these foods without changing other records. No changes made."
    );
    if apply {
        tx.commit()?;
        result.applied = true;
    }
    Ok(result)
}
