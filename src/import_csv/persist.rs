// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
use anyhow::{Context, Result};
use chrono::Utc;
use rusqlite::{params, OptionalExtension, ToSql, Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

use super::types::{ImportSource, ParsedCustomFood, ParsedImport, ParsedWeight};
use crate::db::{Database, IMPORTED_FOOD_ID_SPAN, IMPORTED_FOOD_ID_TOP};
use crate::food::LABEL_SERVING;
use crate::import::off::parse_serving_grams;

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
    /// Imported rows the user has corrected since, which replacing left alone.
    pub kept: PersistCounts,
    pub legacy: Vec<LegacyBatch>,
    pub differing_skipped: usize,
    /// Some of these rows came from another computer, the only one that can
    /// replace them.
    pub synced: bool,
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
        ImportSource::OpenNutriTracker => "opennutritracker",
        ImportSource::SparkyFitness => "sparkyfitness",
        ImportSource::OpenCalory => "opencalory",
        ImportSource::Yazio => "yazio",
        ImportSource::Csv => "csv",
    }
}

// Schema 2 restricts import_batches.source to three values. Keep that log intact.
// One additive log and a common view let undo and repeat detection see both.
pub(crate) fn install_log(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS csv_import_batches (
            id TEXT PRIMARY KEY,
            source TEXT NOT NULL CHECK (source IN ('opennutritracker', 'sparkyfitness', 'opencalory', 'yazio', 'csv')),
            mode TEXT NOT NULL CHECK (mode IN ('skip', 'replace', 'append')),
            started_at TEXT NOT NULL,
            finished_at TEXT,
            status TEXT NOT NULL CHECK (status IN ('running', 'success', 'failed')),
            file_summary TEXT NOT NULL,
            error_message TEXT,
            updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
            deleted_at TEXT
        );
        CREATE VIEW IF NOT EXISTS import_batch_history AS
            SELECT id, deleted_at, mode FROM import_batches
            UNION ALL
            SELECT id, deleted_at, mode FROM csv_import_batches;",
    )?;
    Ok(())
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
        let stop = if w.message.ends_with(['.', '!', '?']) {
            ""
        } else {
            "."
        };
        anyhow::bail!(
            "{}:{} — {}{stop} No records imported.",
            w.file,
            w.row.max(1),
            w.message
        );
    }
    // Trackers write more reports than the ones read here. With no food or
    // weights, an unknown one may be a misspelled or translated diary.
    let diary = !parsed.diary_entries.is_empty() || !parsed.weight_log.is_empty();
    if let Some(s) = parsed
        .files_skipped
        .iter()
        .find(|s| !diary && !s.is_expected())
    {
        let help = match source {
            ImportSource::Cronometer | ImportSource::Mfp | ImportSource::Loseit => {
                "Put only supported export files in this directory."
            }
            _ => "Use a separate folder per export or map custom CSV columns.",
        };
        anyhow::bail!("{}: {}. {help}", s.file, s.reason);
    }
    anyhow::ensure!(parsed.source == source, "Unexpected import source");
    anyhow::ensure!(
        source != ImportSource::Csv || mode != ImportMode::Replace,
        "Custom CSV files can come from different trackers. Use skip or append."
    );
    let conn = db.conn_mut();
    // One that starts by reading can't always wait for its turn to write.
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .context("begin import transaction")?;
    crate::import::bundled::ensure_nutrient_definitions(&tx)?;
    let input = PersistCounts::input(parsed);
    let now = Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    let prepared = prepare(&tx, parsed, mode, &now)?;
    let parsed = &prepared.parsed;

    let batch_id = Uuid::new_v4().to_string();
    let log = match source {
        ImportSource::Cronometer | ImportSource::Mfp | ImportSource::Loseit => "import_batches",
        _ => "csv_import_batches",
    };
    tx.execute(
        &format!(
            "INSERT INTO {log}
            (id, source, mode, started_at, status, file_summary)
         VALUES (?1, ?2, ?3, ?4, 'running', '{{}}')"
        ),
        params![batch_id, source_str(source), mode.as_db_str(), now],
    )
    .context("open import_batches row")?;

    let (mut replaced, kept) = if mode == ImportMode::Replace {
        delete_existing_imports(&tx, source, parsed)?
    } else {
        Default::default()
    };

    let counts = match write_all(&tx, &batch_id, source, mode, parsed) {
        Ok((counts, reread)) => {
            replaced.weight_log += reread;
            counts
        }
        Err(e) => {
            if dry_run {
                return Err(e);
            }
            // Mark the batch failed before bubbling up. The rollback
            // below would normally undo the batch row too — write the
            // failure status outside the transaction so it persists. If that
            // fails as well, the import's own error is still the one to show.
            let msg = format!("{}", e).chars().take(1000).collect::<String>();
            tx.rollback().ok();
            let conn = db.conn();
            let _ = conn.execute(
                &format!(
                    "INSERT INTO {log}
                    (id, source, mode, started_at, status, file_summary, error_message)
                 VALUES (?1, ?2, ?3, ?4, 'failed', '{{}}', ?5)"
                ),
                params![batch_id, source_str(source), mode.as_db_str(), now, msg],
            );
            return Err(e);
        }
    };

    let summary_json = serde_json::json!({
        "format_version": 2,
        "weight_unit": parsed.weights_read().map(|(unit, _)| unit),
        "parsed": input,
        "replaced": replaced,
        "kept": kept,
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
        &format!(
            "UPDATE {log}
            SET status = 'success',
                finished_at = ?2,
                file_summary = ?3
          WHERE id = ?1"
        ),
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
        kept,
        legacy: prepared.legacy,
        differing_skipped: prepared.differing_skipped,
        synced: prepared.synced,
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

// Import history stays local. Use the same identity on a second client
// without sending the original export or any import ledger over sync.
pub(crate) fn import_key(kind: &str, source: &str, external: &str) -> String {
    derived_key(
        kind,
        &format!("nutriterm/import/v1/{kind}/{source}/{external}"),
    )
}

/// An identity that depends on nothing but this text.
pub(crate) fn derived_key(kind: &str, text: &str) -> String {
    let digest = Sha256::digest(text);
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    let uuid = uuid::Builder::from_custom_bytes(bytes).into_uuid();
    format!("{kind}/{uuid}")
}

fn synced_row(tx: &Transaction, kind: &str, source: &str, external: &str) -> Result<Option<i64>> {
    let key = import_key(kind, source, external);
    Ok(tx
        .prepare_cached("SELECT local_id FROM sync_entities WHERE wire=?1")?
        .query_row([key], |row| row.get(0))
        .optional()?)
}

const ADDED_ELSEWHERE: &str = "Another computer already imported some of this. Import it on that computer instead. No records imported.";

/// Whether a row about to be added is here already from another computer's
/// import. Sync brings the rows but not the history that would match them.
fn added_elsewhere(
    tx: &Transaction,
    kind: &str,
    key: &str,
    (date, column, value): (&str, &str, &dyn ToSql),
    stamp: &str,
    incoming: &HashSet<String>,
) -> Result<bool> {
    let table = match kind {
        "entry" => "diary_entries",
        _ => "activity_entries",
    };
    let live = "d.import_source IS NULL AND d.deleted_at IS NULL";
    let same: bool = tx
        .prepare_cached(&format!(
            "SELECT EXISTS (SELECT 1 FROM sync_entities s JOIN {table} d ON d.id=s.local_id
                             WHERE s.wire=?1 AND {live})"
        ))?
        .query_row([key], |row| row.get(0))?;
    if same {
        return Ok(true);
    }
    // Replace and append give each row a random identity (version 4), but still
    // the time in the export. Before 1.0 a row had the time of its import, and
    // the upgrade gave it a derived identity. Food logged by hand has neither.
    let mut others = tx.prepare_cached(&format!(
        "SELECT s.wire,d.created_at FROM {table} d
         JOIN sync_entities s ON s.kind=?1 AND s.local_id=d.id
         WHERE d.date=?2 AND d.{column}=?3 AND {live}"
    ))?;
    let mut others = others.query(params![kind, date, value])?;
    while let Some(row) = others.next()? {
        let (wire, made): (String, Option<String>) = (row.get(0)?, row.get(1)?);
        let derived = wire.split('-').nth(2).is_some_and(|v| v.starts_with('8'));
        let stamped = made.as_deref() == Some(stamp);
        let imported = if derived {
            kind == "entry" && !stamped
        } else {
            stamped
        };
        if imported && !incoming.contains(&wire) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn identify_import(
    tx: &Transaction,
    kind: &str,
    source: &str,
    external: &str,
    batch: &str,
) -> Result<()> {
    let table = match kind {
        "entry" => "diary_entries",
        "activity" => "activity_entries",
        "food" => "foods",
        _ => unreachable!(),
    };
    // Legacy exports can reserve an occurrence under an older identity.
    // Keep the trigger-generated UUID if the proposed identity is taken.
    tx.prepare_cached(&format!(
        "UPDATE OR IGNORE sync_entities SET wire=?1 WHERE kind=?2 AND local_id=(
             SELECT id FROM {table} WHERE import_source=?3 AND import_external_id=?4
               AND import_batch_id=?5)"
    ))?
    .execute(params![
        import_key(kind, source, external),
        kind,
        source,
        external,
        batch
    ])?;
    Ok(())
}

struct Prepared {
    parsed: ParsedImport,
    legacy: Vec<LegacyBatch>,
    differing_skipped: usize,
    synced: bool,
}

/// Old batches lack source-unit metadata. Compare only what can be
/// inferred from the original export, never rescale stored values.
fn prepare(
    tx: &Transaction,
    parsed: &ParsedImport,
    mode: ImportMode,
    now: &str,
) -> Result<Prepared> {
    let mut out = parsed.clone();
    let mut differing_skipped = 0;
    let mut synced = false;
    let mut incoming = HashSet::new();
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
            let mut stmt = tx.prepare(&format!(
                "SELECT import_batch_id,date FROM {table}
                 WHERE import_source=?1 AND import_batch_id IS NOT NULL AND deleted_at IS NULL"
            ))?;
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
                r.get::<_, Option<String>>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, f64>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
            ))
        })? {
            let (date, name, portion, batch, id, g, meal, key) = row?;
            if batch.as_ref().is_none_or(|b| batches.contains_key(b)) {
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
        "SELECT f.import_external_id,f.id,d.gram_weight FROM diary_entries d JOIN foods f ON f.id=d.food_id
         LEFT JOIN import_batch_history b ON b.id=d.import_batch_id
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
            // A row without its batch was corrected by the user since.
            let corrected = batch.is_none();
            let mut earlier = batch.and_then(|id| batches.get_mut(&id));
            if let Some(b) = &mut earlier {
                b.matching_entries += 1;
            }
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
                if let Some(b) = &mut earlier {
                    b.differing_entries += 1;
                }
                differing_skipped += usize::from(mode == ImportMode::Skip);
            }
            if mode == ImportMode::Skip || (mode == ImportMode::Replace && corrected) {
                unused.insert(id.clone());
                continue;
            }
        }
        e.food_external_id = id.clone();
        // Legacy adapters save each portion as a food. New CSV adapters
        // instead share a 100 g profile and retain the actual weight here.
        let weighed = f.serving_description == "100 g"
            && !matches!(
                parsed.source,
                ImportSource::Cronometer | ImportSource::Mfp | ImportSource::Loseit
            );
        if !weighed {
            e.gram_weight = *grams;
        }
        // Diary identity must survive a changed measurement or added column.
        // Only the food snapshot includes the nutrient values.
        let key = if e.external_id.starts_with("mapped-id:") {
            e.external_id.clone()
        } else if weighed {
            serde_json::to_string(&(&e.date, &e.meal, &f.name, e.gram_weight))?
        } else if parsed.source == ImportSource::Mfp {
            serde_json::to_string(&(&e.date, &e.meal))?
        } else {
            serde_json::to_string(&(&e.date, &e.meal, &f.name, &f.serving_description))?
        };
        e.external_id = occurrence(&mut occurrences, key);
        incoming.insert(import_key("entry", src, &e.external_id));
        if mode == ImportMode::Skip {
            let snapshot = existing
                .query_row(params![src, e.external_id], |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, f64>(2)?,
                    ))
                })
                .optional()?;
            if let Some((previous, food, weight)) = snapshot {
                differing_skipped += usize::from(
                    weight != e.gram_weight
                        || match previous {
                            Some(previous) => previous != *id,
                            None => synced_row(tx, "food", src, id)? != Some(food),
                        },
                );
                unused.insert(id.clone());
                continue;
            }
            if let Some(local) = synced_row(tx, "entry", src, &e.external_id)? {
                let remote_food = tx
                    .prepare_cached(
                        "SELECT food_id,gram_weight,deleted_at IS NULL FROM diary_entries
                         WHERE id=?1 AND import_source IS NULL",
                    )?
                    .query_row([local], |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, f64>(1)?,
                            row.get::<_, bool>(2)?,
                        ))
                    })
                    .optional()?;
                if let Some((food, weight, live)) = remote_food {
                    synced |= live;
                    differing_skipped += usize::from(
                        weight != e.gram_weight || synced_row(tx, "food", src, id)? != Some(food),
                    );
                    unused.insert(id.clone());
                    continue;
                }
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
    if mode != ImportMode::Append && !batches.is_empty() {
        let mut stmt = tx.prepare(
            "SELECT date,name,kcal,import_batch_id FROM activity_entries WHERE import_source=?1
            AND import_external_id IS NOT NULL AND import_external_id NOT LIKE 'v2:%'",
        )?;
        for row in stmt.query_map([src], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })? {
            let (date, name, kcal, batch) = row?;
            if batch.is_none_or(|b| mode == ImportMode::Skip && batches.contains_key(&b)) {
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
            differing_skipped += usize::from(mode == ImportMode::Skip && kcal != a.kcal);
            continue;
        }
        let key = if a.external_id.starts_with("mapped-id:") {
            a.external_id.clone()
        } else {
            serde_json::json!(["activity", a.date, a.name]).to_string()
        };
        a.external_id = occurrence(&mut occurrences, key);
        incoming.insert(import_key("activity", src, &a.external_id));
        if mode == ImportMode::Skip {
            if let Some(local) = synced_row(tx, "activity", src, &a.external_id)? {
                let kcal = tx
                    .prepare_cached(
                        "SELECT kcal,deleted_at IS NULL FROM activity_entries
                         WHERE id=?1 AND import_source IS NULL",
                    )?
                    .query_row([local], |row| {
                        Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(1)?))
                    })
                    .optional()?;
                if let Some((value, live)) = kcal {
                    synced |= live;
                    differing_skipped += usize::from(value != a.kcal);
                    continue;
                }
            }
        }
        new_activities.push(a);
    }
    out.activity_entries = new_activities;
    if mode == ImportMode::Skip && out.unit_chosen {
        // Only the computer that imported a weight can change its unit.
        let mut elsewhere = tx.prepare(
            "SELECT EXISTS (SELECT 1 FROM weight_log
                             WHERE date=?1 AND import_source IS NULL AND deleted_at IS NULL
                               AND ABS(weight-?2)<0.001)
                AND EXISTS (SELECT 1 FROM sqlite_schema WHERE name='sync_pairings')",
        )?;
        for w in &out.weight_log {
            if let Some(other) = other_reading(w) {
                let found: bool = elsewhere.query_row(params![w.date, other], |r| r.get(0))?;
                differing_skipped += usize::from(found);
                synced |= found;
            }
        }
    }
    if mode != ImportMode::Append {
        for e in &out.diary_entries {
            let key = import_key("entry", src, &e.external_id);
            let food = synced_row(tx, "food", src, &e.food_external_id)?;
            let at = logged_at(e.logged_at.as_deref(), &e.date, now);
            let same = (e.date.as_str(), "food_id", &food as &dyn ToSql);
            let added = added_elsewhere(tx, "entry", &key, same, &at, &incoming)?;
            anyhow::ensure!(!added, ADDED_ELSEWHERE);
        }
        for a in &out.activity_entries {
            let key = import_key("activity", src, &a.external_id);
            let at = logged_at(a.logged_at.as_deref(), &a.date, now);
            let same = (a.date.as_str(), "name", &a.name as &dyn ToSql);
            let added = added_elsewhere(tx, "activity", &key, same, &at, &incoming)?;
            anyhow::ensure!(!added, ADDED_ELSEWHERE);
        }
    }
    Ok(Prepared {
        parsed: out,
        legacy: batches.into_values().collect(),
        differing_skipped,
        synced,
    })
}

/// Read weights without a unit like the ones this tracker's last import had. The
/// first time, read them like a weight already saved for one of their days, or
/// else in the unit the person uses.
pub fn expect_weight_unit(db: &Database, parsed: &mut ParsedImport) -> Result<()> {
    let last: Option<String> = db
        .conn()
        .query_row(
            "SELECT json_extract(file_summary, '$.weight_unit') FROM import_batches
              WHERE source = ?1 AND status = 'success' AND deleted_at IS NULL
                AND json_extract(file_summary, '$.weight_unit') IS NOT NULL
              ORDER BY started_at DESC, rowid DESC LIMIT 1",
            [source_str(parsed.source)],
            |row| row.get(0),
        )
        .optional()?;
    let mut same = [0; 2];
    if last.is_none() {
        for w in &parsed.weight_log {
            let saved = w.date.parse().ok().and_then(|day| db.get_weight(day));
            if let (Some(saved), Some(readings)) = (saved, w.readings()) {
                for (count, kg) in same.iter_mut().zip(readings) {
                    *count += usize::from((saved - kg).abs() < 0.001);
                }
            }
        }
    }
    parsed.expect_weights(match (last.as_deref(), same) {
        (Some(unit), _) => unit == "kg",
        (None, [pounds, 0]) if pounds > 0 => false,
        (None, [0, kilograms]) if kilograms > 0 => true,
        _ => db.get_setting_bool("weight_unit_kg", false),
    });
    Ok(())
}

/// What a weight without a unit would have been in the other unit.
fn other_reading(w: &ParsedWeight) -> Option<f64> {
    let readings = w.readings()?;
    readings.into_iter().find(|kg| *kg != w.weight_kg)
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

/// Stamp a row with the time it was logged, or the start of its day if the
/// export has only a date. Stamping the import instead would list years-old
/// foods as recent, and two computers importing one file would disagree.
/// A planned meal can't have been logged later than this import.
fn logged_at(time: Option<&str>, date: &str, now: &str) -> String {
    let midnight = format!("{date}T00:00:00.000Z");
    time.unwrap_or(&midnight).min(now).to_owned()
}

/// A serving without a weight, such as "1 oz" or "2 medium", counts as 100 g.
fn serving_grams(food: &ParsedCustomFood) -> f64 {
    parse_serving_grams(&food.serving_description).unwrap_or(100.0)
}

/// Version 0.6.1 offered those 100 g as a weight. Count such foods in servings,
/// unless a recipe already weighs one.
pub(crate) fn count_unweighed(tx: &Transaction) -> Result<()> {
    let mut portions = tx.prepare(
        "SELECT p.id, p.description FROM food_portions p JOIN foods f ON f.id = p.food_id
          WHERE f.import_source IS NOT NULL AND p.gram_weight = 100
            AND (SELECT count(*) FROM food_portions WHERE food_id = f.id) = 1
            AND NOT EXISTS (SELECT 1 FROM recipe_ingredients WHERE food_id = f.id)",
    )?;
    let mut update = tx.prepare("UPDATE food_portions SET unit = ?2 WHERE id = ?1")?;
    let mut rows = portions.query([])?;
    while let Some(row) = rows.next()? {
        let (id, serving): (i64, Option<String>) = (row.get(0)?, row.get(1)?);
        if serving.is_some_and(|text| parse_serving_grams(&text).is_none()) {
            update.execute(params![id, LABEL_SERVING])?;
        }
    }
    Ok(())
}

fn delete_existing_imports(
    tx: &Transaction,
    source: ImportSource,
    parsed: &ParsedImport,
) -> Result<(PersistCounts, PersistCounts)> {
    let src = source_str(source);
    let mut counts = PersistCounts::default();
    let mut kept = PersistCounts::default();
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
    // A row outside its batch was corrected by the user since.
    let retire = |table: &str, dates: &str| -> Result<(usize, usize)> {
        let kept: i64 = tx.query_row(
            &format!(
                "SELECT COUNT(*) FROM {table}
                  WHERE import_source = ?1 AND date IN (SELECT value FROM json_each(?2))
                    AND deleted_at IS NULL AND import_batch_id IS NULL"
            ),
            params![src, dates],
            |row| row.get(0),
        )?;
        let retired = tx.execute(
            &format!(
                "UPDATE {table} SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                  WHERE import_source = ?1 AND date IN (SELECT value FROM json_each(?2))
                    AND deleted_at IS NULL AND import_batch_id IS NOT NULL"
            ),
            params![src, dates],
        )?;
        Ok((retired, usize::try_from(kept)?))
    };
    (counts.diary_entries, kept.diary_entries) = retire("diary_entries", &diary)?;
    (counts.weight_log, kept.weight_log) = retire(
        "weight_log",
        &dates(parsed.weight_log.iter().map(|v| &v.date).collect())?,
    )?;
    (counts.body_fat_log, kept.body_fat_log) = retire(
        "body_fat_log",
        &dates(parsed.body_fat_log.iter().map(|v| &v.date).collect())?,
    )?;
    (counts.activity_entries, kept.activity_entries) = retire(
        "activity_entries",
        &dates(parsed.activity_entries.iter().map(|v| &v.date).collect())?,
    )?;
    (counts.daily_notes, kept.daily_notes) = retire(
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
    Ok((counts, kept))
}

fn write_food_details(tx: &Transaction, food_id: i64, food: &ParsedCustomFood) -> Result<()> {
    let grams = serving_grams(food);
    tx.execute(
        "DELETE FROM food_nutrients WHERE food_id = ?1",
        params![food_id],
    )?;
    let mut insert_nutrient = tx.prepare_cached(
        "INSERT OR REPLACE INTO food_nutrients (food_id, nutrient_id, amount)
         VALUES (?1, ?2, ?3)",
    )?;
    for (nid, amount) in &food.nutrients {
        let nid = nid.parse::<i64>().context("Invalid nutrient ID")?;
        let per_100g = amount * (100.0 / grams);
        anyhow::ensure!(per_100g.is_finite(), "Invalid nutrient amount");
        insert_nutrient
            .execute(params![food_id, nid, per_100g])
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
         VALUES (?1, 1, ?2, ?3, ?4)",
        params![
            food_id,
            parse_serving_grams(serving).map_or(LABEL_SERVING, |_| serving),
            grams,
            serving
        ],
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
            " AND EXISTS (SELECT 1 FROM import_batch_history b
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
) -> Result<(PersistCounts, usize)> {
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
        let existing = match existing {
            None => match synced_row(tx, "food", src, &food.external_id)? {
                Some(id) => tx
                    .prepare_cached("SELECT id, deleted_at IS NOT NULL FROM foods WHERE id=?1")?
                    .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
                    .optional()?,
                None => None,
            },
            row => row,
        };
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
                    "UPDATE foods SET deleted_at = NULL, updated_at = ?2, import_batch_id = ?3
                      WHERE id = ?1",
                    params![id, now, batch_id],
                )?;
                // Meals and recipes read their amounts from this row. While
                // any do, it comes back as it was.
                let used: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM diary_entries
                                     WHERE food_id = ?1 AND deleted_at IS NULL)
                         OR EXISTS (SELECT 1 FROM day_template_entries
                                     WHERE food_id = ?1 AND deleted_at IS NULL)
                         OR EXISTS (SELECT 1 FROM recipe_ingredients WHERE food_id = ?1)",
                    [id],
                    |row| row.get(0),
                )?;
                if used {
                    tx.execute(
                        "INSERT INTO foods_fts (rowid, description, brand)
                         SELECT id, description, COALESCE(brand, '') FROM foods WHERE id = ?1
                            AND NOT EXISTS (SELECT 1 FROM foods_fts WHERE rowid = ?1)",
                        [id],
                    )?;
                    food_count += 1;
                    food_id_map.insert(food.external_id.clone(), id);
                    continue;
                }
                tx.execute(
                    "UPDATE foods SET description = ?2 WHERE id = ?1",
                    params![id, food.name],
                )?;
                id
            }
            None => {
                let id = free_imported_food_id(tx, imported_food_id(src, &food.external_id))?;
                // No export says when its foods were created. Leave that
                // unknown, so the same food matches on every computer.
                let inserted = tx.execute(
                    "INSERT OR IGNORE INTO foods
                        (id, description, brand, is_custom, is_recipe,
                         created_at, updated_at,
                         import_source, import_batch_id, import_external_id)
                     VALUES (?1, ?2, ?3, 1, 0,
                             NULL, ?4,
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
        if existing.is_none() {
            identify_import(tx, "food", src, &food.external_id, batch_id)?;
        }
        food_count += 1;
        food_id_map.insert(food.external_id.clone(), synthetic_id);
        write_food_details(tx, synthetic_id, food)?;
    }

    // Give known meals their normal positions, even if an export lists
    // Dinner before Lunch. Leave existing day layouts in place and put
    // additional meal groups after the configured slots.
    let mut insert_meal = tx.prepare(&format!(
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
            &with_provenance(&["sort_order", "updated_at", "meal_time"])
        )
    ))?;
    let mut meal_count = 0;
    for m in &parsed.daily_meals {
        let external_id = if mode == ImportMode::Append {
            None
        } else {
            Some(m.external_id.as_str())
        };
        let inserted = insert_meal.execute(params![
            m.date,
            m.meal_name,
            now,
            src,
            batch_id,
            external_id
        ])?;
        if inserted > 0 {
            meal_count += 1;
        }
    }

    // ── diary_entries ─────────────────────────────────────────
    let labels: HashMap<_, _> = parsed
        .custom_foods
        .iter()
        .filter_map(|food| {
            crate::import::off::parse_serving_grams(&food.serving_description)
                .is_none()
                .then_some((&food.external_id, &food.serving_description))
        })
        .collect();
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
            "created_at",
            "sort_order",
            "updated_at",
        ]),
    );
    let mut insert_entry = tx.prepare(&format!(
        "INSERT OR IGNORE INTO diary_entries
                    (date, meal, food_id, serving_qty, serving_unit, gram_weight,
                     created_at, sort_order, updated_at,
                     import_source, import_batch_id, import_external_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6,
                         ?7, ?8, ?12,
                         ?9, ?10, ?11){revive}"
    ))?;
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
        let inserted = insert_entry.execute(params![
            e.date,
            e.meal,
            food_id,
            e.qty,
            labels.get(&e.food_external_id),
            e.gram_weight,
            logged_at(e.logged_at.as_deref(), &e.date, &now),
            i as i64,
            src,
            batch_id,
            external_id,
            now,
        ])?;
        if inserted > 0 {
            if mode == ImportMode::Skip {
                identify_import(tx, "entry", src, &e.external_id, batch_id)?;
            }
            diary_count += 1;
        }
    }

    // ── weight_log ────────────────────────────────────────────
    let mut weight_count = 0;
    let mut reread = 0;
    for w in &parsed.weight_log {
        // This source's own weight, read in the other unit last time.
        reread += match other_reading(w).filter(|_| parsed.unit_chosen) {
            Some(other) => tx.execute(
                "UPDATE weight_log SET weight = ?2, updated_at = ?3
                  WHERE date = ?1 AND import_source = ?4 AND import_batch_id IS NOT NULL
                    AND deleted_at IS NULL AND ABS(weight - ?5) < 0.001",
                params![w.date, w.weight_kg, now, src, other],
            )?,
            None => 0,
        };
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
        let minutes = a.duration_min.map(f64::round);
        anyhow::ensure!(
            minutes.is_none_or(|v| (0.0..i64::MAX as f64).contains(&v)),
            "Invalid activity duration"
        );
        let external_id = if mode == ImportMode::Append {
            None
        } else {
            Some(a.external_id.as_str())
        };
        let inserted = tx.execute(
            &format!(
                "INSERT OR IGNORE INTO activity_entries
                    (date, name, kcal, included, sort_order, created_at, updated_at,
                     import_source, import_batch_id, import_external_id, duration_minutes)
                 VALUES (?1, ?2, ?3, 1, ?4, ?5, ?10, ?6, ?7, ?8, ?9){}",
                revive_tombstone(
                    mode,
                    "activity_entries",
                    &with_provenance(&[
                        "date",
                        "name",
                        "kcal",
                        "included",
                        "created_at",
                        "sort_order",
                        "duration_minutes",
                        "updated_at",
                    ])
                )
            ),
            params![
                a.date,
                a.name,
                a.kcal,
                i as i64,
                logged_at(a.logged_at.as_deref(), &a.date, &now),
                src,
                batch_id,
                external_id,
                minutes.map(|v| v as i64),
                now
            ],
        )?;
        if inserted > 0 {
            if mode == ImportMode::Skip {
                identify_import(tx, "activity", src, &a.external_id, batch_id)?;
            }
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

    let counts = PersistCounts {
        custom_foods: food_count,
        diary_entries: diary_count,
        daily_meals: meal_count,
        weight_log: weight_count + reread,
        body_fat_log: bf_count,
        activity_entries: act_count,
        daily_notes: note_count,
    };
    Ok((counts, reread))
}

/// Undo a previous import — soft-delete every row tagged with
/// `batch_id` across all touched tables (foods still in use excepted),
/// then mark the batch deleted.
pub fn undo_import(db: &mut Database, batch_id: &str) -> Result<PersistCounts> {
    let conn = db.conn_mut();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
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
                 OR EXISTS (SELECT 1 FROM import_batch_history b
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
    tx.execute(
        "UPDATE csv_import_batches SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1",
        params![batch_id, now],
    )?;
    tx.commit()?;
    Ok(counts)
}
