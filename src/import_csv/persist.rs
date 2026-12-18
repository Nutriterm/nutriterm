use anyhow::{Context, Result};
use chrono::Utc;
use rusqlite::{params, OptionalExtension, Transaction};
use std::collections::{HashMap, HashSet};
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

#[derive(Debug, Clone, Default, serde::Serialize)]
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
    pub parsed: PersistCounts,
    pub replaced: PersistCounts,
    pub legacy: Vec<LegacyBatch>,
    pub differing_skipped: usize,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct LegacyBatch {
    pub id: String,
    pub malformed_dates: usize,
    pub matching_entries: usize,
    pub differing_entries: usize,
}

impl PersistCounts {
    fn input(p: &ParsedImport) -> Self {
        Self {
            custom_foods: p.custom_foods.len(),
            diary_entries: p.diary_entries.len(),
            daily_meals: p.daily_meals.len(),
            weight_log: p.weight_log.len(),
            body_fat_log: p.body_fat_log.len(),
            activity_entries: p.activity_entries.len(),
            daily_notes: p.daily_notes.len(),
        }
    }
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
    run_import(db, source, mode, parsed, false)
}

pub fn run_import(
    db: &mut Database,
    source: ImportSource,
    mode: ImportMode,
    parsed: &ParsedImport,
    dry_run: bool,
) -> Result<PersistResult> {
    if let Some(w) = parsed
        .errors
        .first()
        .or_else(|| parsed.warnings.iter().find(|w| w.row == 0))
    {
        anyhow::bail!(
            "{}:{} — {} No records imported.",
            w.file,
            w.row.max(1),
            w.message
        );
    }
    if let Some(s) = parsed.files_skipped.iter().find(|s| !s.is_expected()) {
        anyhow::bail!(
            "{}: {}. Put only supported export files in this directory.",
            s.file,
            s.reason
        );
    }
    anyhow::ensure!(parsed.source == source, "Unexpected import source");
    let conn = db.conn_mut();
    let tx = conn.transaction().context("begin import transaction")?;
    crate::import::sr_legacy::ensure_nutrient_definitions(&tx)?;
    let input = PersistCounts::input(parsed);
    let (prepared, legacy, differing_skipped) = prepare(&tx, parsed, mode)?;
    let parsed = &prepared;

    let batch_id = Uuid::new_v4().to_string();
    let now = Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    tx.execute(
        "INSERT INTO import_batches
            (id, source, mode, started_at, status, file_summary)
         VALUES (?1, ?2, ?3, ?4, 'running', '{}')",
        params![batch_id, source_str(source), mode.as_db_str(), now],
    )
    .context("open import_batches row")?;

    let replaced = if mode == ImportMode::Replace {
        delete_existing_imports(&tx, source, parsed)?
    } else {
        PersistCounts::default()
    };

    let counts = match write_all(&tx, &batch_id, source, mode, parsed) {
        Ok(c) => c,
        Err(e) => {
            if dry_run {
                return Err(e);
            }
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
        "format_version": 2,
        "parsed": input,
        "replaced": replaced,
        "unknown_headers": parsed.unknown_headers,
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

    if dry_run {
        tx.rollback()?;
    } else {
        tx.commit().context("commit import transaction")?;
    }
    Ok(PersistResult {
        batch_id,
        counts,
        parsed: input,
        replaced,
        legacy,
        differing_skipped,
    })
}

/// Earlier exports used row numbers as IDs. Reserve exact matches across
/// the entire input before pairing edits, so an extra breakfast or walk
/// cannot consume the match for a later, unchanged row.
fn match_earlier<K: Eq + std::hash::Hash, T, U>(
    mut saved: HashMap<K, Vec<T>>,
    incoming: &[U],
    key: impl Fn(&U) -> K,
    exact: impl Fn(&U, &T) -> bool,
) -> HashMap<usize, T> {
    let mut matches = HashMap::new();
    if saved.is_empty() {
        return matches;
    }
    let mut pending = Vec::new();
    for (i, entry) in incoming.iter().enumerate() {
        let k = key(entry);
        if let Some(rows) = saved.get_mut(&k) {
            if let Some(index) = rows.iter().rposition(|old| exact(entry, old)) {
                matches.insert(i, rows.swap_remove(index));
            } else {
                pending.push((i, k));
            }
        }
    }
    for (i, k) in pending {
        if let Some(row) = saved.get_mut(&k).and_then(Vec::pop) {
            matches.insert(i, row);
        }
    }
    matches
}

/// Old batches lack source-unit metadata. Compare only what can be
/// inferred from the original export, never rescale stored values.
fn prepare(
    tx: &Transaction,
    parsed: &ParsedImport,
    mode: ImportMode,
) -> Result<(ParsedImport, Vec<LegacyBatch>, usize)> {
    let mut out = parsed.clone();
    let mut differing_skipped = 0;
    let src = source_str(parsed.source);
    let mut batches = std::collections::BTreeMap::new();
    let mut stmt = tx.prepare(
        "SELECT id FROM import_batches WHERE source=?1 AND status='success'
        AND deleted_at IS NULL AND json_extract(file_summary,'$.format_version') IS NULL",
    )?;
    for row in stmt.query_map([src], |r| r.get::<_, String>(0))? {
        let id = row?;
        batches.insert(
            id.clone(),
            LegacyBatch {
                id,
                malformed_dates: 0,
                matching_entries: 0,
                differing_entries: 0,
            },
        );
    }
    if !batches.is_empty() {
        for table in [
            "diary_entries",
            "activity_entries",
            "weight_log",
            "body_fat_log",
            "daily_notes",
            "daily_meals",
        ] {
            let mut stmt = tx.prepare(&format!("SELECT import_batch_id,date FROM {table} WHERE import_source=?1 AND deleted_at IS NULL"))?;
            for row in stmt.query_map([src], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                let (batch, date) = row?;
                if let Some(b) = batches.get_mut(&batch) {
                    if !valid_date(&date) {
                        b.malformed_dates += 1;
                    }
                }
            }
        }
    }
    // A diary label records the measurements at the time of logging.
    // A custom-food or recipe export already has a stable source ID.
    let mut snapshots = HashMap::new();
    for f in &mut out.custom_foods {
        let grams = serving_grams(f);
        let id =
            if f.external_id.starts_with("food_export|") || f.external_id.starts_with("recipe|") {
                f.external_id.clone()
            } else {
                format!(
                    "v2:{}",
                    serde_json::to_string(&(&f.name, &f.serving_description, &f.nutrients))?
                )
            };
        let old = std::mem::replace(&mut f.external_id, id.clone());
        if let Some(existing) = snapshots.insert(old, (id, grams)) {
            anyhow::ensure!(
                existing.0 == f.external_id,
                "Conflicting versions of the same custom food in this export"
            );
        }
    }

    // A MyFitnessPal summary has a durable date|meal key, even when a
    // user later moves the row or renames its meal. Other v1 exports only
    // had row numbers, so match by date, food and portion, preferring the
    // original meal when the same food occurs more than once.
    let legacy_key = |date: &str, name: &str, portion: &str, key: &str| {
        if parsed.source == ImportSource::Mfp {
            (date.to_owned(), key.to_owned(), String::new())
        } else if parsed.source == ImportSource::Loseit {
            // Older rows kept thousands separators in the quantity.
            let (qty, unit) = portion.split_once(' ').unwrap_or((portion, ""));
            (
                date.to_owned(),
                name.to_owned(),
                format!("{} {unit}", qty.replace(',', "")),
            )
        } else {
            (date.to_owned(), name.to_owned(), portion.to_owned())
        }
    };
    // Preserve manually deleted entries. An undone batch can be reimported.
    let mut old = HashMap::<_, Vec<_>>::new();
    if !batches.is_empty() {
        let mut stmt = tx.prepare(
            "SELECT d.date, f.description, p.description, d.import_batch_id, d.food_id, d.gram_weight, d.meal, d.import_external_id
            FROM diary_entries d JOIN foods f ON f.id=d.food_id
            JOIN food_portions p ON p.food_id=f.id
            WHERE d.import_source=?1 AND d.import_external_id IS NOT NULL AND d.import_external_id NOT LIKE 'v2:%'
            ORDER BY d.id DESC",
        )?;
        for row in stmt.query_map([src], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, f64>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
            ))
        })? {
            let (date, name, portion, batch, id, g, meal, key) = row?;
            if batches.contains_key(&batch) {
                old.entry(legacy_key(&date, &name, &portion, &key))
                    .or_default()
                    .push((batch, id, g, meal));
            }
        }
    }
    let foods: HashMap<_, _> = parsed
        .custom_foods
        .iter()
        .map(|f| (&f.external_id, f))
        .collect();
    let mut occurrences = HashMap::new();
    let mut unused = HashSet::new();
    let mut used = HashSet::new();
    let mut entries = Vec::new();
    let mut read_nutrients =
        tx.prepare("SELECT nutrient_id,amount FROM food_nutrients WHERE food_id=?1")?;
    let mut existing = tx.prepare(
        "SELECT f.import_external_id FROM diary_entries d JOIN foods f ON f.id=d.food_id
         JOIN import_batches b ON b.id=d.import_batch_id
         WHERE d.import_source=?1 AND d.import_external_id=?2 AND b.deleted_at IS NULL",
    )?;
    let mut previous_foods = match_earlier(
        old,
        &out.diary_entries,
        |e| {
            foods
                .get(&e.food_external_id)
                .map(|f| legacy_key(&e.date, &f.name, &f.serving_description, &e.external_id))
                .unwrap_or_default()
        },
        |e, row| e.meal == row.3,
    );
    for (index, mut e) in out.diary_entries.drain(..).enumerate() {
        let f = foods
            .get(&e.food_external_id)
            .context("Missing diary food")?;
        let (id, grams) = &snapshots[&e.food_external_id];
        if let Some((batch, food_id, g, _)) = previous_foods.remove(&index) {
            let b = batches.get_mut(&batch).unwrap();
            b.matching_entries += 1;
            let values = read_nutrients
                .query_map([food_id], |r| {
                    Ok((
                        r.get::<_, i64>(0)?.to_string(),
                        r.get::<_, f64>(1)? * g / 100.0,
                    ))
                })?
                .collect::<rusqlite::Result<HashMap<_, _>>>()?;
            if (g - grams).abs() > 1e-8
                || values.len() != f.nutrients.len()
                || f.nutrients
                    .iter()
                    .any(|(k, v)| values.get(k).is_none_or(|stored| (stored - v).abs() > 1e-8))
            {
                b.differing_entries += 1;
                differing_skipped += usize::from(mode == ImportMode::Skip);
            }
            if mode == ImportMode::Skip {
                unused.insert(id.clone());
                continue;
            }
        }
        e.food_external_id = id.clone();
        e.gram_weight = *grams;
        // Diary identity must survive a changed measurement or added column.
        // Only the food snapshot includes the nutrient values.
        let key = if parsed.source == ImportSource::Mfp {
            serde_json::to_string(&(&e.date, &e.meal))?
        } else {
            serde_json::to_string(&(&e.date, &e.meal, &f.name, &f.serving_description))?
        };
        e.external_id = occurrence(&mut occurrences, key);
        if mode == ImportMode::Skip {
            let snapshot = existing
                .query_row(params![src, e.external_id], |row| row.get::<_, String>(0))
                .optional()?;
            if let Some(previous) = snapshot {
                differing_skipped += usize::from(previous != *id);
                unused.insert(id.clone());
                continue;
            }
        }
        used.insert(id.clone());
        entries.push(e);
    }
    out.diary_entries = entries;
    out.custom_foods
        .retain(|f| !unused.contains(&f.external_id) || used.contains(&f.external_id));
    if !unused.is_empty() {
        let active: HashSet<_> = out
            .diary_entries
            .iter()
            .map(|e| (&e.date, &e.meal))
            .collect();
        out.daily_meals
            .retain(|m| active.contains(&(&m.date, &m.meal_name)));
    }
    let mut activities = HashMap::new();
    if mode == ImportMode::Skip && !batches.is_empty() {
        let mut stmt = tx.prepare(
            "SELECT date,name,kcal,import_batch_id FROM activity_entries WHERE import_source=?1
            AND import_external_id IS NOT NULL AND import_external_id NOT LIKE 'v2:%'",
        )?;
        for row in stmt.query_map([src], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        })? {
            let (date, name, kcal, batch) = row?;
            if batches.contains_key(&batch) {
                activities
                    .entry((date, name))
                    .or_insert_with(Vec::new)
                    .push(kcal);
            }
        }
    }
    let mut previous_activities = match_earlier(
        activities,
        &out.activity_entries,
        |a| (a.date.clone(), a.name.clone()),
        |a, kcal| a.kcal == *kcal,
    );
    let mut new_activities = Vec::new();
    for (i, mut a) in out.activity_entries.drain(..).enumerate() {
        if let Some(kcal) = previous_activities.remove(&i) {
            differing_skipped += usize::from(kcal != a.kcal);
            continue;
        }
        a.external_id = occurrence(
            &mut occurrences,
            serde_json::json!(["activity", a.date, a.name]).to_string(),
        );
        new_activities.push(a);
    }
    out.activity_entries = new_activities;
    Ok((out, batches.into_values().collect(), differing_skipped))
}

fn valid_date(date: &str) -> bool {
    date.parse::<chrono::NaiveDate>()
        .is_ok_and(|d| d.to_string() == date)
}

fn occurrence(counters: &mut HashMap<String, usize>, key: String) -> String {
    let n = counters.entry(key.clone()).or_default();
    *n += 1;
    format!("v2:{key}:{n}")
}

fn serving_grams(food: &ParsedCustomFood) -> f64 {
    crate::import::off::parse_serving_grams(&food.serving_description).unwrap_or(100.0)
}

fn delete_existing_imports(
    tx: &Transaction,
    source: ImportSource,
    parsed: &ParsedImport,
) -> Result<PersistCounts> {
    let src = source_str(source);
    let mut counts = PersistCounts::default();
    // Only replace categories and dates explicitly present. A gap in
    // two separate exports is not a request to remove intervening days.
    let dates = |dates: Vec<&String>| serde_json::to_string(&dates);
    let diary = dates(parsed.diary_entries.iter().map(|v| &v.date).collect())?;
    let swept_foods: Vec<i64> = {
        let mut stmt = tx.prepare(
            "SELECT DISTINCT food_id FROM diary_entries
              WHERE import_source = ?1 AND date IN (SELECT value FROM json_each(?2))
                AND deleted_at IS NULL",
        )?;
        let ids = stmt
            .query_map(params![src, diary], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        ids
    };
    let retire = |table: &str, dates: &str| {
        tx.execute(
            &format!(
                "UPDATE {table} SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                  WHERE import_source = ?1 AND date IN (SELECT value FROM json_each(?2))
                    AND deleted_at IS NULL"
            ),
            params![src, dates],
        )
    };
    counts.diary_entries = retire("diary_entries", &diary)?;
    counts.weight_log = retire(
        "weight_log",
        &dates(parsed.weight_log.iter().map(|v| &v.date).collect())?,
    )?;
    counts.body_fat_log = retire(
        "body_fat_log",
        &dates(parsed.body_fat_log.iter().map(|v| &v.date).collect())?,
    )?;
    counts.activity_entries = retire(
        "activity_entries",
        &dates(parsed.activity_entries.iter().map(|v| &v.date).collect())?,
    )?;
    counts.daily_notes = retire(
        "daily_notes",
        &dates(parsed.daily_notes.iter().map(|v| &v.date).collect())?,
    )?;
    counts.daily_meals = tx.execute(
        "UPDATE daily_meals SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
          WHERE import_source = ?1 AND date IN (SELECT value FROM json_each(?2))
            AND deleted_at IS NULL
            AND NOT EXISTS (
              SELECT 1 FROM diary_entries d
               WHERE d.date = daily_meals.date AND d.meal = daily_meals.meal_name
                 AND d.deleted_at IS NULL
            )",
        params![src, diary],
    )?;
    for food_id in swept_foods {
        counts.custom_foods += tx.execute(
            "UPDATE foods SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
              WHERE id = ?1 AND import_source = ?2 AND deleted_at IS NULL
                AND NOT EXISTS (
                  SELECT 1 FROM diary_entries d
                   WHERE d.food_id = foods.id AND d.deleted_at IS NULL
                )",
            params![food_id, src],
        )?;
    }
    Ok(counts)
}

fn write_food_details(tx: &Transaction, food_id: i64, food: &ParsedCustomFood) -> Result<()> {
    let grams = serving_grams(food);
    tx.execute(
        "DELETE FROM food_nutrients WHERE food_id = ?1",
        params![food_id],
    )?;
    for (nid, amount) in &food.nutrients {
        let nid = nid.parse::<i64>().context("Invalid nutrient ID")?;
        let per_100g = amount * (100.0 / grams);
        anyhow::ensure!(per_100g.is_finite(), "Invalid nutrient amount");
        tx.execute(
            "INSERT OR REPLACE INTO food_nutrients (food_id, nutrient_id, amount)
             VALUES (?1, ?2, ?3)",
            params![food_id, nid, per_100g],
        )
        .with_context(|| format!("Could not store nutrient {nid}"))?;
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
         VALUES (?1, 1, ?2, ?3, ?2)",
        params![food_id, serving, grams],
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

    // Give known meals their normal positions, even if an export lists
    // Dinner before Lunch. Leave existing day layouts in place and put
    // additional meal groups after the configured slots.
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
                 VALUES (?1, ?2, COALESCE(
                     (SELECT sort_order FROM meals WHERE name=?2 COLLATE NOCASE),
                     (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM (
                         SELECT sort_order FROM meals UNION ALL
                         SELECT sort_order FROM daily_meals WHERE date=?1 AND deleted_at IS NULL
                     ))
                 ), ?3, ?4, ?5, ?6){}",
                revive_tombstone(
                    mode,
                    "daily_meals",
                    &with_provenance(&["sort_order", "updated_at"])
                )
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
