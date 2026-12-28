//! SQLite stays a client detail. Only named record fields cross the network.
//! In particular, the import ledger, device settings, paths, auth and catalog
//! contents never form part of a snapshot.
use super::records::*;
use crate::food::DEFAULT_MEALS;
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Params, Row};
use std::collections::BTreeSet;

mod foods;
pub(super) use foods::CATALOG;
#[cfg(test)]
mod identity_tests;
pub(super) mod portable;
#[cfg(test)]
mod portable_tests;

// These per-entity properties travel with their parent. They
// use the allocated local ID, never an ID from a different client.
fn metadata(db: &Connection, key: String) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT value FROM app_settings WHERE key=?1 AND deleted_at IS NULL",
            [key],
            |r| r.get(0),
        )
        .optional()?)
}

fn set_metadata(db: &Connection, key: String, value: Option<&str>) -> Result<()> {
    if let Some(value) = value {
        db.execute(
            "INSERT INTO app_settings(key,value) VALUES(?1,?2)
             ON CONFLICT(key) DO UPDATE SET value=?2,deleted_at=NULL",
            params![key, value],
        )?;
    } else {
        db.execute("DELETE FROM app_settings WHERE key=?1", [key])?;
    }
    Ok(())
}

pub(super) fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS sync_diaries (
            diary_id TEXT PRIMARY KEY, state BLOB NOT NULL
        );
        CREATE TABLE IF NOT EXISTS sync_pairings (
            id TEXT PRIMARY KEY, diary_id TEXT NOT NULL REFERENCES sync_diaries(diary_id)
        );
        CREATE TABLE IF NOT EXISTS sync_pending (
            diary_id TEXT PRIMARY KEY, changes BLOB NOT NULL
        );
        CREATE TABLE IF NOT EXISTS sync_validators (
            diary_id TEXT PRIMARY KEY REFERENCES sync_diaries(diary_id) ON DELETE CASCADE,
            tag TEXT NOT NULL, state_hash BLOB NOT NULL
        );
        CREATE TABLE IF NOT EXISTS sync_unused (
            wire TEXT PRIMARY KEY, data TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS sync_named (wire TEXT PRIMARY KEY);
        CREATE INDEX IF NOT EXISTS idx_sync_catalog ON foods(source_id, source_food_id);",
    )?;
    Ok(())
}

pub(super) fn cached(db: &Connection, pairing: &str) -> Result<Option<(String, Vec<u8>)>> {
    let result = db
        .query_row(
            "SELECT tag, state_hash, state FROM sync_validators JOIN sync_pairings USING(diary_id)
             JOIN sync_diaries USING(diary_id)
             WHERE sync_pairings.id=?1",
            [pairing],
            |row| {
                use sha2::{Digest, Sha256};
                let hash = Sha256::digest(row.get::<_, Vec<u8>>(2)?);
                let valid = row.get::<_, Vec<u8>>(1)? == hash[..];
                Ok((row.get::<_, String>(0)?, hash.to_vec(), valid))
            },
        )
        .optional()?;
    Ok(result.and_then(|(tag, hash, valid)| {
        (valid && super::network::valid_tag(&tag)).then_some((tag, hash))
    }))
}

fn bind(db: &Connection, key: &str, id: i64) -> Result<()> {
    let (kind, _) = key.split_once('/').context("Missing sync identity")?;
    db.prepare_cached("INSERT INTO sync_entities(kind,local_id,wire) VALUES (?1,?2,?3)")?
        .execute(params![kind, id, key])?;
    Ok(())
}

fn identity(db: &Connection, kind: &str, id: i64) -> Result<String> {
    let key: Option<String> = db
        .prepare_cached("SELECT wire FROM sync_entities WHERE kind=?1 AND local_id=?2")?
        .query_row(params![kind, id], |r| r.get(0))
        .optional()?;
    if let Some(key) = key {
        return Ok(key);
    }
    let key = format!("{kind}/{}", super::new_uuid());
    bind(db, &key, id)?;
    Ok(key)
}

fn local_id(db: &Connection, key: &str) -> Result<Option<i64>> {
    Ok(db
        .prepare_cached("SELECT local_id FROM sync_entities WHERE wire=?1")?
        .query_row([key], |r| r.get(0))
        .optional()?)
}

fn required_id(db: &Connection, key: &str) -> Result<i64> {
    local_id(db, key)?.context("Missing local sync identity")
}

fn rows(db: &Connection, sql: &str, f: impl FnMut(&Row<'_>) -> Result<()>) -> Result<()> {
    rows_with(db, sql, [], f)
}

fn rows_with(
    db: &Connection,
    sql: &str,
    values: impl Params,
    mut f: impl FnMut(&Row<'_>) -> Result<()>,
) -> Result<()> {
    let mut statement = db.prepare_cached(sql)?;
    let mut iter = statement.query(values)?;
    while let Some(row) = iter.next()? {
        f(row)?;
    }
    Ok(())
}

fn item(db: &Connection, row: &Row<'_>, refs: &mut foods::References) -> Result<Item> {
    Ok(Item {
        meal: row.get("meal")?,
        food: refs.get(db, row.get("food_id")?)?,
        quantity: row.get("serving_qty")?,
        unit: row.get("serving_unit")?,
        grams: row.get("gram_weight")?,
        order: row.get("sort_order")?,
        extra: Extra::default(),
    })
}

/// The tables have no place for what a later version added. It waits in one
/// of its own, in the shape it came in, until that version takes it over.
fn read_unused(db: &Connection, out: &mut Records) -> Result<()> {
    rows(db, "SELECT wire,data FROM sync_unused", |r| {
        let (key, data): (String, String) = (r.get(0)?, r.get(1)?);
        let unused = serde_json::from_str(&data)?;
        if let Some(record) = out.get_mut(&key) {
            record.reuse(unused);
        } else if !understood(&key) {
            out.insert(key, Record::Other(unused));
        } // Its record was deleted here, and undo can still bring that back
        Ok(())
    })
}

fn save_unused(db: &Connection, key: &str, record: &Record) -> Result<()> {
    let unused = record.unused();
    if unused.is_empty() {
        db.prepare_cached("DELETE FROM sync_unused WHERE wire=?1")?
            .execute([key])?;
    } else {
        db.prepare_cached(
            "INSERT INTO sync_unused(wire,data) VALUES (?1,?2)
             ON CONFLICT(wire) DO UPDATE SET data=?2",
        )?
        .execute(params![key, serde_json::to_string(&unused)?])?;
    }
    Ok(())
}

pub(super) fn read(db: &Connection) -> Result<Records> {
    let mut out = read_rows(db)?;
    let mut refs = foods::References::default();
    // What a later version added can name a food that was removed here. It
    // stays in the diary, and can name another one in turn.
    let mut named = BTreeSet::new();
    loop {
        foods::read(db, &mut out, &mut refs, &named)?;
        read_unused(db, &mut out)?;
        let before = named.len();
        for record in out.values() {
            mentions(record, &mut |key| _ = named.insert(key.to_owned()));
        }
        if named.len() == before {
            return Ok(out);
        }
    }
}

fn read_rows(db: &Connection) -> Result<Records> {
    let mut out = Records::new();
    let mut refs = foods::References::default();
    rows(
        db,
        "SELECT id,date,created_at,meal,food_id,serving_qty,serving_unit,gram_weight,sort_order
               FROM diary_entries WHERE deleted_at IS NULL",
        |r| {
            let key = identity(db, "entry", r.get(0)?)?;
            out.insert(
                key,
                Record::Entry(Entry {
                    date: r.get(1)?,
                    created_at: r.get(2)?,
                    item: item(db, r, &mut refs)?,
                    extra: Extra::default(),
                }),
            );
            Ok(())
        },
    )?;
    rows(db, "SELECT id,date,name,kcal,included,sort_order,created_at,activity_catalog_id,duration_minutes
               FROM activity_entries WHERE deleted_at IS NULL", |r| {
        let key = identity(db,"activity",r.get(0)?)?;
        out.insert(key,Record::Activity(Activity{
            date:r.get(1)?, name:r.get(2)?, kcal:r.get(3)?, included:r.get(4)?, order:r.get(5)?,
            created_at:r.get(6)?, catalog_id:r.get(7)?, duration_minutes:r.get(8)?, extra:Extra::default(),
        }));
        Ok(())
    })?;
    rows(
        db,
        "SELECT id,name,created_at,is_default FROM day_templates WHERE deleted_at IS NULL",
        |r| {
            let id = r.get(0)?;
            let key = identity(db, "template", id)?;
            let mut statement = db.prepare_cached("SELECT meal,food_id,serving_qty,serving_unit,gram_weight,sort_order
             FROM day_template_entries WHERE template_id=?1 AND deleted_at IS NULL ORDER BY sort_order,id")?;
            let mut iter = statement.query([id])?;
            let mut items = Vec::new();
            while let Some(row) = iter.next()? {
                items.push(item(db, row, &mut refs)?);
            }
            if r.get::<_, bool>(3)? {
                out.insert("default".into(), Record::Default(key.clone()));
            }
            out.insert(
                key,
                Record::Template(Template {
                    kind: metadata(db, format!("template_kind/{id}"))?,
                    name: r.get(1)?,
                    created_at: r.get(2)?,
                    items,
                    extra: Extra::default(),
                }),
            );
            Ok(())
        },
    )?;
    rows(db, "SELECT date FROM day_template_applications", |r| {
        out.insert(
            format!("applied/{}", r.get::<_, String>(0)?),
            Record::Applied(true),
        );
        Ok(())
    })?;

    let mut meals = Vec::new();
    rows(db, "SELECT name FROM meals ORDER BY sort_order,id", |r| {
        meals.push(r.get(0)?);
        Ok(())
    })?;
    if meals != DEFAULT_MEALS {
        out.insert("meals".into(), Record::Meals(meals));
    }
    rows(
        db,
        "SELECT date,meal_name,meal_time FROM daily_meals
         WHERE deleted_at IS NULL ORDER BY date,sort_order,meal_name",
        |r| {
            let key = format!("layout/{}", r.get::<_, String>(0)?);
            if let Record::Layout(v) = out.entry(key).or_insert_with(|| Record::Layout(vec![])) {
                v.push(match r.get(2)? {
                    Some(time) => MealSlot::Timed(r.get(1)?, time),
                    None => MealSlot::Untimed(r.get(1)?),
                });
            }
            Ok(())
        },
    )?;
    rows(
        db,
        "SELECT date,amount_ml,created_at FROM water_log WHERE deleted_at IS NULL ORDER BY date,id",
        |r| {
            let key = format!("water/{}", r.get::<_, String>(0)?);
            if let Record::Water(v) = out.entry(key).or_insert_with(|| Record::Water(vec![])) {
                v.push((r.get(1)?, r.get(2)?));
            }
            Ok(())
        },
    )?;
    rows(
        db,
        "SELECT date,note FROM daily_notes WHERE deleted_at IS NULL",
        |r| {
            out.insert(
                format!("note/{}", r.get::<_, String>(0)?),
                Record::Note(r.get(1)?),
            );
            Ok(())
        },
    )?;
    rows(
        db,
        "SELECT date,hours FROM sleep_log WHERE deleted_at IS NULL",
        |r| {
            out.insert(
                format!("sleep/{}", r.get::<_, String>(0)?),
                Record::Sleep(r.get(1)?),
            );
            Ok(())
        },
    )?;
    rows(
        db,
        "SELECT date,weight,note FROM weight_log WHERE deleted_at IS NULL",
        |r| {
            out.insert(
                format!("weight/{}", r.get::<_, String>(0)?),
                Record::Weight(r.get(1)?, r.get(2)?),
            );
            Ok(())
        },
    )?;
    rows(
        db,
        "SELECT date,body_fat_pct,note FROM body_fat_log WHERE deleted_at IS NULL",
        |r| {
            out.insert(
                format!("fat/{}", r.get::<_, String>(0)?),
                Record::Fat(r.get(1)?, r.get(2)?),
            );
            Ok(())
        },
    )?;
    rows(
        db,
        "SELECT nutrient_id,rda,ul FROM nutrient_targets WHERE deleted_at IS NULL",
        |r| {
            out.insert(
                format!("target/{}", r.get::<_, i64>(0)?),
                Record::Target(r.get(1)?, r.get(2)?),
            );
            Ok(())
        },
    )?;
    rows(
        db,
        "SELECT value FROM app_settings WHERE key='water_target_ml' AND deleted_at IS NULL",
        |r| {
            out.insert("setting/water_target_ml".into(), Record::Setting(r.get(0)?));
            Ok(())
        },
    )?;
    rows(db,"SELECT age,sex,height_cm,weight_kg,activity_level,calorie_target,protein_pct,carbs_pct,fat_pct,
              nutrition_mode,activity_multiplier,additional_activity_kcal,weight_goal_kg_per_week,tef_enabled
              FROM user_profile WHERE id=1 AND deleted_at IS NULL",|r|{
        out.insert("profile".into(),Record::Profile(Profile{
            age:r.get(0)?,sex:r.get(1)?,height_cm:r.get(2)?,weight_kg:r.get(3)?,activity_level:r.get(4)?,
            calorie_target:r.get(5)?,protein_pct:r.get(6)?,carbs_pct:r.get(7)?,fat_pct:r.get(8)?,
            nutrition_mode:r.get(9)?,multiplier:r.get(10)?,additional_activity_kcal:r.get(11)?,
            weight_goal_kg_per_week:r.get(12)?,tef_enabled:r.get(13)?,extra:Extra::default(),
        }));
        Ok(())
    })?;
    Ok(out)
}

fn set_meals(db: &Connection, names: impl IntoIterator<Item = impl AsRef<str>>) -> Result<()> {
    db.execute("DELETE FROM meals", [])?;
    for (i, name) in names.into_iter().enumerate() {
        db.execute(
            "INSERT INTO meals(name,sort_order) VALUES (?1,?2)",
            params![name.as_ref(), i as i64],
        )?;
    }
    Ok(())
}

fn remove(db: &Connection, key: &str, record: &Record) -> Result<()> {
    let id = key.split_once('/').map(|(_, id)| id).unwrap_or("");
    let statement = match record {
        Record::Entry(_) => "UPDATE diary_entries SET deleted_at=CURRENT_TIMESTAMP WHERE id=?1",
        Record::Activity(_) => "UPDATE activity_entries SET deleted_at=CURRENT_TIMESTAMP WHERE id=?1",
        Record::Template(_) => {
            db.execute("UPDATE day_template_entries SET deleted_at=CURRENT_TIMESTAMP WHERE template_id=?1 AND deleted_at IS NULL",[required_id(db,key)?])?;
            "UPDATE day_templates SET deleted_at=CURRENT_TIMESTAMP WHERE id=?1"
        }
        Record::Food(_) => {
            db.execute("DELETE FROM foods_fts WHERE rowid=?1",[required_id(db,key)?])?;
            "UPDATE foods SET deleted_at=CURRENT_TIMESTAMP WHERE id=?1"
        }
        Record::Layout(_) => "UPDATE daily_meals SET deleted_at=CURRENT_TIMESTAMP WHERE date=?1 AND deleted_at IS NULL",
        Record::Water(_) => "UPDATE water_log SET deleted_at=CURRENT_TIMESTAMP WHERE date=?1 AND deleted_at IS NULL",
        Record::Sleep(_) => "UPDATE sleep_log SET deleted_at=CURRENT_TIMESTAMP WHERE date=?1",
        Record::Note(_) => "UPDATE daily_notes SET deleted_at=CURRENT_TIMESTAMP WHERE date=?1",
        Record::Weight(..) => "UPDATE weight_log SET deleted_at=CURRENT_TIMESTAMP WHERE date=?1",
        Record::Fat(..) => "UPDATE body_fat_log SET deleted_at=CURRENT_TIMESTAMP WHERE date=?1",
        Record::Target(..) => "UPDATE nutrient_targets SET deleted_at=CURRENT_TIMESTAMP WHERE nutrient_id=?1",
        Record::Setting(_) => "UPDATE app_settings SET deleted_at=CURRENT_TIMESTAMP WHERE key=?1",
        Record::Applied(_) => "DELETE FROM day_template_applications WHERE date=?1",
        Record::Meals(_) => return set_meals(db,DEFAULT_MEALS),
        Record::Profile(_) => {
            db.execute("UPDATE user_profile SET deleted_at=CURRENT_TIMESTAMP WHERE id=1",[])?;
            return Ok(());
        }
        Record::Default(_) => return Ok(()),
        Record::Other(_) => "DELETE FROM sync_unused WHERE wire=?1",
    };
    if matches!(record, Record::Other(_)) {
        db.execute(statement, [key])?;
    } else if matches!(
        record,
        Record::Entry(_) | Record::Activity(_) | Record::Food(_) | Record::Template(_)
    ) {
        db.execute(statement, [required_id(db, key)?])?;
    } else {
        db.execute(statement, [id])?;
    }
    Ok(())
}

// A row that was corrected on another device leaves its import here too, as
// after a correction on this one. Replacing or undoing that import would undo
// the correction. Another order in the day or meal doesn't count.
fn save_entity(db: &Connection, key: &str, record: &Record) -> Result<()> {
    let existing = local_id(db, key)?;
    let id = match record {
        Record::Entry(e) => {
            let i = &e.item;
            db.prepare_cached(
                "INSERT INTO diary_entries(id,date,meal,food_id,serving_qty,serving_unit,gram_weight,sort_order,created_at)
                   VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(id) DO UPDATE SET
                   date=?2,meal=?3,food_id=?4,serving_qty=?5,serving_unit=?6,gram_weight=?7,sort_order=?8,created_at=?9,deleted_at=NULL,
                   import_batch_id=CASE WHEN (date,meal,food_id,serving_qty,serving_unit,gram_weight) IS (?2,?3,?4,?5,?6,?7)
                                        THEN import_batch_id END"
            )?.execute(params![existing,e.date,i.meal,foods::resolve(db,&i.food)?,i.quantity,i.unit,i.grams,i.order,e.created_at])?;
            existing.unwrap_or_else(|| db.last_insert_rowid())
        }
        Record::Activity(a) => {
            db.prepare_cached(
                "INSERT INTO activity_entries(id,date,name,kcal,included,sort_order,created_at,activity_catalog_id,duration_minutes)
                   VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(id) DO UPDATE SET
                   date=?2,name=?3,kcal=?4,included=?5,sort_order=?6,created_at=?7,activity_catalog_id=?8,duration_minutes=?9,deleted_at=NULL,
                   import_batch_id=CASE WHEN (date,name,kcal,included,activity_catalog_id,duration_minutes) IS (?2,?3,?4,?5,?8,?9)
                                        THEN import_batch_id END"
            )?.execute(params![existing,a.date,a.name,a.kcal,a.included,a.order,a.created_at,a.catalog_id,a.duration_minutes])?;
            existing.unwrap_or_else(|| db.last_insert_rowid())
        }
        Record::Template(t) => {
            db.execute(
                "INSERT INTO day_templates(id,name,created_at) VALUES (?1,?2,?3)
                  ON CONFLICT(id) DO UPDATE SET name=?2,created_at=?3,deleted_at=NULL",
                params![existing, t.name, t.created_at],
            )?;
            let id = existing.unwrap_or_else(|| db.last_insert_rowid());
            set_metadata(db, format!("template_kind/{id}"), t.kind.as_deref())?;
            db.execute("UPDATE day_template_entries SET deleted_at=CURRENT_TIMESTAMP WHERE template_id=?1 AND deleted_at IS NULL",[id])?;
            for i in &t.items {
                db.execute("INSERT INTO day_template_entries(template_id,meal,food_id,serving_qty,serving_unit,gram_weight,sort_order)
                      VALUES (?1,?2,?3,?4,?5,?6,?7)",params![id,i.meal,foods::resolve(db,&i.food)?,i.quantity,i.unit,i.grams,i.order])?;
            }
            id
        }
        _ => anyhow::bail!("Unexpected sync entity"),
    };
    if existing.is_none() {
        // Local insert triggers assign a provisional ID to every new row.
        // This insert came from a peer. Keep the peer's existing ID instead.
        let (kind, _) = key.split_once('/').context("Missing sync identity")?;
        let changed = db
            .prepare_cached("UPDATE sync_entities SET wire=?1 WHERE kind=?2 AND local_id=?3")?
            .execute(params![key, kind, id])?;
        ensure!(changed == 1, "Missing identity for imported record");
    }
    Ok(())
}

fn save(db: &Connection, key: &str, value: &Record) -> Result<()> {
    let id = key.split_once('/').map(|(_, id)| id).unwrap_or("");
    match value {
        Record::Entry(_) | Record::Activity(_) | Record::Template(_) => {
            save_entity(db, key, value)?
        }
        Record::Food(f) => foods::details(db, key, f)?,
        Record::Layout(slots) => {
            remove(db, key, value)?;
            for (i, slot) in slots.iter().enumerate() {
                let (name, time) = slot.fields();
                db.execute(
                    "INSERT INTO daily_meals(date,meal_name,sort_order,meal_time) VALUES (?1,?2,?3,?4)
                    ON CONFLICT(date,meal_name) DO UPDATE SET sort_order=?3,deleted_at=NULL,meal_time=?4",
                    params![id, name, i as i64, time],
                )?;
            }
        }
        Record::Water(pours) => {
            remove(db, key, value)?;
            for (ml, at) in pours {
                db.execute(
                    "INSERT INTO water_log(date,amount_ml,created_at) VALUES (?1,?2,?3)",
                    params![id, ml, at],
                )?;
            }
        }
        Record::Sleep(h) => {
            db.execute(
                "INSERT INTO sleep_log(date,hours,updated_at) VALUES (?1,?2,CURRENT_TIMESTAMP)
                ON CONFLICT(date) DO UPDATE SET hours=?2,deleted_at=NULL",
                params![id, h],
            )?;
        }
        Record::Note(note) => {
            db.execute(
                "INSERT INTO daily_notes(date,note,updated_at) VALUES (?1,?2,CURRENT_TIMESTAMP)
                ON CONFLICT(date) DO UPDATE SET note=?2,deleted_at=NULL,import_batch_id=NULL",
                params![id, note],
            )?;
        }
        Record::Fat(pct, note) => {
            db.execute(
                "INSERT INTO body_fat_log(date,body_fat_pct,note) VALUES (?1,?2,?3)
                ON CONFLICT(date) DO UPDATE SET body_fat_pct=?2,note=?3,deleted_at=NULL,import_batch_id=NULL",
                params![id, pct, note],
            )?;
        }
        Record::Weight(weight, note) => {
            db.execute(
                "INSERT INTO weight_log(date,weight,note) VALUES (?1,?2,?3)
                ON CONFLICT(date) DO UPDATE SET weight=?2,note=?3,deleted_at=NULL,import_batch_id=NULL",
                params![id, weight, note],
            )?;
        }
        Record::Target(rda, ul) => {
            db.execute(
                "INSERT INTO nutrient_targets(nutrient_id,rda,ul) VALUES (?1,?2,?3)
                ON CONFLICT(nutrient_id) DO UPDATE SET rda=?2,ul=?3,deleted_at=NULL",
                params![id, rda, ul],
            )?;
        }
        Record::Setting(s) => {
            ensure!(id == "water_target_ml", "Unexpected setting");
            db.execute(
                "INSERT INTO app_settings(key,value) VALUES (?1,?2)
                ON CONFLICT(key) DO UPDATE SET value=?2,deleted_at=NULL",
                params![id, s],
            )?;
        }
        Record::Profile(p) => {
            db.execute("INSERT OR REPLACE INTO user_profile(id,age,sex,height_cm,weight_kg,activity_level,calorie_target,
                protein_pct,carbs_pct,fat_pct,nutrition_mode,activity_multiplier,additional_activity_kcal,weight_goal_kg_per_week,tef_enabled,updated_at)
                VALUES (1,?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,CURRENT_TIMESTAMP)",
                params![p.age,p.sex,p.height_cm,p.weight_kg,p.activity_level,p.calorie_target,p.protein_pct,
                    p.carbs_pct,p.fat_pct,p.nutrition_mode,p.multiplier,p.additional_activity_kcal,p.weight_goal_kg_per_week,p.tef_enabled])?;
        }
        Record::Meals(names) => set_meals(db, names)?,
        Record::Applied(_) => {
            // This date marker suppresses auto-apply even after its template
            // was deleted. The original local template ID isn't portable.
            db.execute("INSERT INTO day_template_applications(date,template_id,applied_at) VALUES (?1,0,CURRENT_TIMESTAMP)",[id])?;
        }
        Record::Default(_) => (), // resolved after template IDs have been allocated
        Record::Other(_) => (),
    }
    save_unused(db, key, value)
}

// Expose only the bounded catalog diagnostic. Other errors can include SQL,
// local paths or arbitrary database details.
pub(super) fn import_error(error: anyhow::Error) -> anyhow::Error {
    if error.is::<foods::CatalogIssue>() {
        error
    } else {
        error.context("Cannot import these records. Check the food catalogs and try again.")
    }
}

pub(super) fn apply(db: &Connection, local: &Records, merged: &Records) -> Result<()> {
    let default_changed = local.get("default") != merged.get("default");
    if default_changed {
        db.execute(
            "UPDATE day_templates SET is_default=0 WHERE is_default=1",
            [],
        )?;
    }
    for (key, record) in local {
        if !merged.contains_key(key) {
            remove(db, key, record)?;
        }
    }
    let changes = merged.iter().filter(|(key, v)| local.get(*key) != Some(*v));
    for (key, record) in changes.clone() {
        if let Record::Food(f) = record {
            foods::save(db, key, f)?;
        }
    }
    for (key, record) in changes {
        save(db, key, record).map_err(|error| {
            if let Some(issue) = error.downcast_ref::<foods::CatalogIssue>() {
                let message = format!("Cannot import {}. {issue}", record.subject(key));
                error.context(message)
            } else {
                error
            }
        })?;
    }
    if default_changed {
        if let Some(Record::Default(key)) = merged.get("default") {
            db.execute(
                "UPDATE day_templates SET is_default=1 WHERE id=?1",
                [required_id(db, key)?],
            )?;
        }
    }
    db.execute("DELETE FROM sync_named", [])?;
    let mut named = BTreeSet::new();
    for record in merged.values() {
        mentions(record, &mut |key| _ = named.insert(key.to_owned()));
    }
    for key in named.iter().filter(|key| merged.contains_key(*key)) {
        db.execute("INSERT INTO sync_named(wire) VALUES (?1)", [key])?;
    }
    Ok(())
}
