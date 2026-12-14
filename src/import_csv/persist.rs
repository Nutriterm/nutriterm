use anyhow::{Context, Result};
use chrono::Utc;
use rusqlite::{params, OptionalExtension, Transaction};
use uuid::Uuid;

use super::types::{ImportSource, ParsedCustomFood, ParsedImport};
use crate::db::{Database, IMPORTED_FOOD_ID_SPAN, IMPORTED_FOOD_ID_TOP};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    Skip,
    Replace,
    Append,
}

impl ImportMode {
    fn as_db_str(&self) -> &'static str {
        match self {
            ImportMode::Skip => "skip",
            ImportMode::Replace => "replace",
            ImportMode::Append => "append",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PersistCounts {
    pub custom_foods: usize,
    pub diary_entries: usize,
    pub daily_meals: usize,
    pub weight_log: usize,
    pub body_fat_log: usize,
    pub activity_entries: usize,
    pub daily_notes: usize,
}

#[derive(Debug, Clone)]
pub struct PersistResult {
    pub batch_id: String,
    pub counts: PersistCounts,
}

pub fn imported_food_id(source: &str, external_id: &str) -> i64 {
    // 64-bit FNV-1a: stable across Rust releases and platforms, which
    // std's DefaultHasher does not promise.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in source.bytes().chain([0u8]).chain(external_id.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    IMPORTED_FOOD_ID_TOP - (hash % IMPORTED_FOOD_ID_SPAN as u64) as i64
}

/// First id at or below `start` that no foods row holds, wrapping
/// within the import band.
fn free_imported_food_id(tx: &Transaction, start: i64) -> Result<i64> {
    let bottom = IMPORTED_FOOD_ID_TOP - (IMPORTED_FOOD_ID_SPAN - 1);
    let mut id = start;
    loop {
        let taken: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM foods WHERE id = ?1)",
            params![id],
            |row| row.get(0),
        )?;
        if !taken {
            return Ok(id);
        }
        id = if id <= bottom {
            IMPORTED_FOOD_ID_TOP
        } else {
            id - 1
        };
    }
}

fn source_str(src: ImportSource) -> &'static str {
    match src {
        ImportSource::Cronometer => "cronometer",
        ImportSource::Mfp => "mfp",
        ImportSource::Loseit => "loseit",
    }
}

pub fn persist_import(
    db: &mut Database,
    source: ImportSource,
    mode: ImportMode,
    parsed: &ParsedImport,
) -> Result<PersistResult> {
    // Imported foods carry their macros even in a database that never
    // loaded the USDA nutrient definitions.
    db.ensure_core_macro_nutrients()?;
    let conn = db.conn_mut();
    let tx = conn.transaction().context("begin import transaction")?;

    let batch_id = Uuid::new_v4().to_string();
    let now = Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    tx.execute(
        "INSERT INTO import_batches
            (id, source, mode, started_at, status, file_summary)
         VALUES (?1, ?2, ?3, ?4, 'running', '{}')",
        params![batch_id, source_str(source), mode.as_db_str(), now],
    )
    .context("open import_batches row")?;

    if mode == ImportMode::Replace {
        delete_existing_imports(&tx, source, parsed)?;
    }

    let counts = match write_all(&tx, &batch_id, source, mode, parsed) {
        Ok(c) => c,
        Err(e) => {
            // Mark the batch failed before bubbling up. The rollback
            // below would normally undo the batch row too — write the
            // failure status outside the transaction so it persists.
            let msg = format!("{}", e).chars().take(1000).collect::<String>();
            tx.rollback().ok();
            let conn = db.conn();
            conn.execute(
                "INSERT INTO import_batches
                    (id, source, mode, started_at, status, file_summary, error_message)
                 VALUES (?1, ?2, ?3, ?4, 'failed', '{}', ?5)",
                params![batch_id, source_str(source), mode.as_db_str(), now, msg],
            )?;
            return Err(e);
        }
    };

    let summary_json = serde_json::json!({
        "counts": {
            "custom_foods":     counts.custom_foods,
            "diary_entries":    counts.diary_entries,
            "daily_meals":      counts.daily_meals,
            "weight_log":       counts.weight_log,
            "body_fat_log":     counts.body_fat_log,
            "activity_entries": counts.activity_entries,
            "daily_notes":      counts.daily_notes,
        },
        "warnings":         parsed.warnings,
        "files_processed":  parsed.files_processed,
        "files_skipped":    parsed.files_skipped,
    })
    .to_string();
    tx.execute(
        "UPDATE import_batches
            SET status = 'success',
                finished_at = ?2,
                file_summary = ?3
          WHERE id = ?1",
        params![
            batch_id,
            Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
            summary_json
        ],
    )?;

    tx.commit().context("commit import transaction")?;
    Ok(PersistResult { batch_id, counts })
}

fn delete_existing_imports(
    tx: &Transaction,
    source: ImportSource,
    parsed: &ParsedImport,
) -> Result<()> {
    let src = source_str(source);
    let mut dates: Vec<&str> = Vec::new();
    for r in &parsed.diary_entries {
        dates.push(&r.date);
    }
    for r in &parsed.weight_log {
        dates.push(&r.date);
    }
    for r in &parsed.body_fat_log {
        dates.push(&r.date);
    }
    for r in &parsed.activity_entries {
        dates.push(&r.date);
    }
    for r in &parsed.daily_notes {
        dates.push(&r.date);
    }
    for r in &parsed.daily_meals {
        dates.push(&r.date);
    }

    dates.sort();
    let (Some(start), Some(end)) = (dates.first().copied(), dates.last().copied()) else {
        return Ok(());
    };
    // The foods the displaced diary rows use, read before they go.
    let swept_foods: Vec<i64> = {
        let mut stmt = tx.prepare(
            "SELECT DISTINCT food_id FROM diary_entries
              WHERE import_source = ?1 AND date BETWEEN ?2 AND ?3
                AND deleted_at IS NULL",
        )?;
        let ids = stmt
            .query_map(params![src, start, end], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        ids
    };
    for table in [
        "diary_entries",
        "weight_log",
        "body_fat_log",
        "activity_entries",
        "daily_notes",
    ] {
        tx.execute(
            &format!(
                "UPDATE {t} SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                  WHERE import_source = ?1
                    AND date BETWEEN ?2 AND ?3
                    AND deleted_at IS NULL",
                t = table
            ),
            params![src, start, end],
        )?;
    }
    // A meal slot someone still logs into (by hand, or from another
    // source) stays.
    tx.execute(
        "UPDATE daily_meals SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
          WHERE import_source = ?1
            AND date BETWEEN ?2 AND ?3
            AND deleted_at IS NULL
            AND NOT EXISTS (
              SELECT 1 FROM diary_entries d
               WHERE d.date = daily_meals.date AND d.meal = daily_meals.meal_name
                 AND d.deleted_at IS NULL
            )",
        params![src, start, end],
    )?;

    for food_id in swept_foods {
        tx.execute(
            "UPDATE foods SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
              WHERE id = ?1 AND import_source = ?2 AND deleted_at IS NULL
                AND NOT EXISTS (
                  SELECT 1 FROM diary_entries d
                   WHERE d.food_id = foods.id AND d.deleted_at IS NULL
                )",
            params![food_id, src],
        )?;
    }
    Ok(())
}

fn write_food_details(tx: &Transaction, food_id: i64, food: &ParsedCustomFood) -> Result<()> {
    tx.execute(
        "DELETE FROM food_nutrients WHERE food_id = ?1",
        params![food_id],
    )?;
    for (nid, amount) in &food.nutrients {
        let Ok(nid) = nid.parse::<i64>() else {
            continue;
        };
        // Only nutrients this database defines: the foreign key on
        // food_nutrients.nutrient_id refuses the rest, as in the
        // catalog cache. The core macros are always defined.
        tx.execute(
            "INSERT OR REPLACE INTO food_nutrients (food_id, nutrient_id, amount)
             SELECT ?1, id, ?3 FROM nutrients WHERE id = ?2",
            params![food_id, nid, amount],
        )?;
    }

    let serving = match food.serving_description.trim() {
        "" => "1 serving",
        s => s,
    };
    tx.execute(
        "DELETE FROM food_portions WHERE food_id = ?1",
        params![food_id],
    )?;
    tx.execute(
        "INSERT INTO food_portions (food_id, amount, unit, gram_weight, description)
         VALUES (?1, 1, ?2, 100, ?2)",
        params![food_id, serving],
    )?;

    let _ = tx.execute("DELETE FROM foods_fts WHERE rowid = ?1", params![food_id]);
    let _ = tx.execute(
        "INSERT INTO foods_fts (rowid, description, brand) VALUES (?1, ?2, '')",
        params![food_id, food.name],
    );
    Ok(())
}

fn revive_tombstone(mode: ImportMode, table: &str, columns: &[&str]) -> String {
    let which = match mode {
        ImportMode::Append => return String::new(),
        ImportMode::Replace => String::new(),
        ImportMode::Skip => format!(
            " AND EXISTS (SELECT 1 FROM import_batches b
                           WHERE b.id = {table}.import_batch_id
                             AND b.deleted_at IS NOT NULL)"
        ),
    };
    let sets: Vec<String> = columns
        .iter()
        .map(|c| format!("{c} = excluded.{c}"))
        .collect();
    format!(
        " ON CONFLICT DO UPDATE SET {}, deleted_at = NULL
           WHERE {table}.deleted_at IS NOT NULL{which}",
        sets.join(", ")
    )
}

const PROVENANCE: [&str; 3] = ["import_source", "import_batch_id", "import_external_id"];

fn with_provenance<'a>(columns: &[&'a str]) -> Vec<&'a str> {
    columns.iter().copied().chain(PROVENANCE).collect()
}

fn write_all(
    tx: &Transaction,
    batch_id: &str,
    source: ImportSource,
    mode: ImportMode,
    parsed: &ParsedImport,
) -> Result<PersistCounts> {
    let src = source_str(source);
    let now = Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();

    // ── custom_foods → foods table (is_custom = 1) ─────────────
    // Insert and remember a map from external_id → local foods.id
    // so diary_entries can reference the right food.
    let mut food_id_map: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    let mut food_count = 0;
    for food in &parsed.custom_foods {
        // Foods keep their external id in every mode (see the module
        // doc): with none, an Append-mode food could never be found
        // again, and the next append would duplicate it.
        let external_id = Some(food.external_id.as_str());
        // A food an earlier import from this source brought in keeps
        // its row; diary entries point at it.
        let existing: Option<(i64, bool)> = tx
            .query_row(
                "SELECT id, deleted_at IS NOT NULL FROM foods
                  WHERE import_source = ?1 AND import_external_id = ?2",
                params![src, food.external_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let synthetic_id = match existing {
            Some((id, false)) => {
                food_id_map.insert(food.external_id.clone(), id);
                continue;
            }
            Some((id, true)) => {
                // Soft-deleted by Replace mode or an undo. The unique
                // index on (source, external id) still holds the row,
                // so an insert would be refused: bring it back instead.
                tx.execute(
                    "UPDATE foods
                        SET description = ?2, deleted_at = NULL, updated_at = ?3,
                            import_batch_id = ?4
                      WHERE id = ?1",
                    params![id, food.name, now, batch_id],
                )?;
                id
            }
            None => {
                let id = free_imported_food_id(tx, imported_food_id(src, &food.external_id))?;
                let inserted = tx.execute(
                    "INSERT OR IGNORE INTO foods
                        (id, description, brand, is_custom, is_recipe,
                         created_at, updated_at,
                         import_source, import_batch_id, import_external_id)
                     VALUES (?1, ?2, ?3, 1, 0,
                             ?4, ?4,
                             ?5, ?6, ?7)",
                    params![
                        id,
                        food.name,
                        Option::<String>::None,
                        now,
                        src,
                        batch_id,
                        external_id,
                    ],
                )?;
                if inserted == 0 {
                    continue;
                }
                id
            }
        };
        food_count += 1;
        food_id_map.insert(food.external_id.clone(), synthetic_id);
        write_food_details(tx, synthetic_id, food)?;
    }

    // ── daily_meals (idempotent on PK) ─────────────────────────
    let mut meal_count = 0;
    for m in &parsed.daily_meals {
        let external_id = if mode == ImportMode::Append {
            None
        } else {
            Some(m.external_id.as_str())
        };
        let inserted = tx.execute(
            &format!(
                "INSERT OR IGNORE INTO daily_meals
                    (date, meal_name, sort_order, updated_at,
                     import_source, import_batch_id, import_external_id)
                 VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6){}",
                revive_tombstone(mode, "daily_meals", &with_provenance(&["updated_at"]))
            ),
            params![m.date, m.meal_name, now, src, batch_id, external_id],
        )?;
        if inserted > 0 {
            meal_count += 1;
        }
    }

    // ── diary_entries ─────────────────────────────────────────
    let mut diary_count = 0;
    for (i, e) in parsed.diary_entries.iter().enumerate() {
        // Every diary row's food is in the same file and was stored or
        // matched above. Fail the import rather than drop the row.
        let Some(food_id) = food_id_map.get(&e.food_external_id).copied() else {
            anyhow::bail!(
                "diary row {} refers to food {:?}, which the import could not store",
                e.external_id,
                e.food_external_id
            );
        };
        let external_id = if mode == ImportMode::Append {
            None
        } else {
            Some(e.external_id.as_str())
        };
        let created_at = now.clone();
        let revive = revive_tombstone(
            mode,
            "diary_entries",
            &with_provenance(&[
                "date",
                "meal",
                "food_id",
                "serving_qty",
                "serving_unit",
                "gram_weight",
                "sort_order",
                "updated_at",
            ]),
        );
        let inserted = tx.execute(
            &format!(
                "INSERT OR IGNORE INTO diary_entries
                    (date, meal, food_id, serving_qty, serving_unit, gram_weight,
                     created_at, sort_order, updated_at,
                     import_source, import_batch_id, import_external_id)
                 VALUES (?1, ?2, ?3, ?4, NULL, ?5,
                         ?6, ?7, ?6,
                         ?8, ?9, ?10){revive}"
            ),
            params![
                e.date,
                e.meal,
                food_id,
                e.qty,
                e.gram_weight,
                created_at,
                i as i64,
                src,
                batch_id,
                external_id,
            ],
        )?;
        if inserted > 0 {
            diary_count += 1;
        }
    }

    // ── weight_log ────────────────────────────────────────────
    let mut weight_count = 0;
    for w in &parsed.weight_log {
        let external_id = if mode == ImportMode::Append {
            None
        } else {
            Some(w.external_id.as_str())
        };
        let inserted = tx.execute(
            &format!(
                "INSERT OR IGNORE INTO weight_log
                    (date, weight, updated_at,
                     import_source, import_batch_id, import_external_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6){}",
                revive_tombstone(
                    mode,
                    "weight_log",
                    &with_provenance(&["weight", "note", "updated_at"])
                )
            ),
            params![w.date, w.weight_kg, now, src, batch_id, external_id],
        )?;
        if inserted > 0 {
            weight_count += 1;
        }
    }

    // ── body_fat_log ──────────────────────────────────────────
    let mut bf_count = 0;
    for b in &parsed.body_fat_log {
        let external_id = if mode == ImportMode::Append {
            None
        } else {
            Some(b.external_id.as_str())
        };
        let inserted = tx.execute(
            &format!(
                "INSERT OR IGNORE INTO body_fat_log
                    (date, body_fat_pct, updated_at,
                     import_source, import_batch_id, import_external_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6){}",
                revive_tombstone(
                    mode,
                    "body_fat_log",
                    &with_provenance(&["body_fat_pct", "note", "updated_at"])
                )
            ),
            params![b.date, b.body_fat_pct, now, src, batch_id, external_id],
        )?;
        if inserted > 0 {
            bf_count += 1;
        }
    }

    // ── activity_entries ──────────────────────────────────────
    let mut act_count = 0;
    for (i, a) in parsed.activity_entries.iter().enumerate() {
        let external_id = if mode == ImportMode::Append {
            None
        } else {
            Some(a.external_id.as_str())
        };
        let inserted = tx.execute(
            &format!(
                "INSERT OR IGNORE INTO activity_entries
                    (date, name, kcal, included, sort_order, created_at, updated_at,
                     import_source, import_batch_id, import_external_id)
                 VALUES (?1, ?2, ?3, 1, ?4, ?5, ?5, ?6, ?7, ?8){}",
                revive_tombstone(
                    mode,
                    "activity_entries",
                    &with_provenance(&[
                        "date",
                        "name",
                        "kcal",
                        "included",
                        "sort_order",
                        "updated_at",
                    ])
                )
            ),
            params![
                a.date,
                a.name,
                a.kcal,
                i as i64,
                now,
                src,
                batch_id,
                external_id
            ],
        )?;
        if inserted > 0 {
            act_count += 1;
        }
    }

    // ── daily_notes ───────────────────────────────────────────
    let mut note_count = 0;
    for n in &parsed.daily_notes {
        let external_id = if mode == ImportMode::Append {
            None
        } else {
            Some(n.external_id.as_str())
        };
        let inserted = tx.execute(
            &format!(
                "INSERT OR IGNORE INTO daily_notes
                    (date, note, updated_at,
                     import_source, import_batch_id, import_external_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6){}",
                revive_tombstone(
                    mode,
                    "daily_notes",
                    &with_provenance(&["note", "updated_at"])
                )
            ),
            params![n.date, n.note, now, src, batch_id, external_id],
        )?;
        if inserted > 0 {
            note_count += 1;
        }
    }

    Ok(PersistCounts {
        custom_foods: food_count,
        diary_entries: diary_count,
        daily_meals: meal_count,
        weight_log: weight_count,
        body_fat_log: bf_count,
        activity_entries: act_count,
        daily_notes: note_count,
    })
}

/// Undo a previous import — soft-delete every row tagged with
/// `batch_id` across all touched tables (foods still in use excepted),
/// then mark the batch deleted.
pub fn undo_import(db: &mut Database, batch_id: &str) -> Result<PersistCounts> {
    let conn = db.conn_mut();
    let tx = conn.transaction()?;
    let now = Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();

    let delete_one = |table: &str| -> Result<usize> {
        let n = tx.execute(
            &format!(
                "UPDATE {t} SET deleted_at = ?2
                  WHERE import_batch_id = ?1 AND deleted_at IS NULL",
                t = table
            ),
            params![batch_id, now],
        )?;
        Ok(n)
    };

    let diary_entries = delete_one("diary_entries")?;
    let custom_foods = tx.execute(
        "UPDATE foods SET deleted_at = ?2
          WHERE deleted_at IS NULL
            AND (import_batch_id = ?1
                 OR EXISTS (SELECT 1 FROM import_batches b
                             WHERE b.id = foods.import_batch_id
                               AND b.deleted_at IS NOT NULL))
            AND NOT EXISTS (
              SELECT 1 FROM diary_entries d
               WHERE d.food_id = foods.id AND d.deleted_at IS NULL
            )",
        params![batch_id, now],
    )?;
    let counts = PersistCounts {
        custom_foods,
        diary_entries,
        daily_meals: delete_one("daily_meals")?,
        weight_log: delete_one("weight_log")?,
        body_fat_log: delete_one("body_fat_log")?,
        activity_entries: delete_one("activity_entries")?,
        daily_notes: delete_one("daily_notes")?,
    };

    // import_batches has no touch trigger, so stamp the change here or
    // the push (updated_at past its watermark) never sends the undo.
    tx.execute(
        "UPDATE import_batches SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1",
        params![batch_id, now],
    )?;
    tx.commit()?;
    Ok(counts)
}
