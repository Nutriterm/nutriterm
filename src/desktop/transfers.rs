//! Private, per-connection diary undo and redo. No backups, credentials or
//! long-lived history are exposed to the renderer. Changes from another
//! connection invalidate the stack except during upload, when replay
//! still verifies every affected day inside the write transaction.
use super::*;
use rusqlite::{params, OptionalExtension};
use std::collections::{HashMap, HashSet};

const STALE: &str = "The diary changed. Refresh it and select the items again.";
pub(crate) const GONE: &str = "This can't be undone any more. Edit or delete the entry instead.";

// Each row is identified by date plus the optional extra key. Restore just
// editable values, never an old sync timestamp or row id.
const TABLES: &[(&str, &str, &str)] = &[
    (
        "diary_entries",
        "id",
        "meal,food_id,serving_qty,serving_unit,gram_weight,sort_order,import_batch_id",
    ),
    ("daily_meals", "meal_name", "meal_time,sort_order"),
    (
        "activity_entries",
        "id",
        "name,kcal,included,activity_catalog_id,duration_minutes,sort_order,import_batch_id",
    ),
    ("water_log", "id", "amount_ml"),
    (
        "weight_log",
        "",
        "weight,note,import_source,import_batch_id,import_external_id",
    ),
    (
        "body_fat_log",
        "",
        "body_fat_pct,note,import_source,import_batch_id,import_external_id",
    ),
    ("daily_notes", "", "note,import_batch_id"),
    ("sleep_log", "", "hours"),
];

fn keys(key: &str) -> String {
    if key.is_empty() {
        "date".into()
    } else {
        format!("date,{key}")
    }
}

fn scope(
    db: &Database,
    method: &str,
    args: &Value,
) -> Result<Option<(&'static str, Vec<NaiveDate>)>> {
    let item = &args[0];
    let by_id = |table: &str, value: &Value| -> Result<NaiveDate> {
        let id = value
            .as_i64()
            .or_else(|| value.as_str()?.parse().ok())
            .context("Invalid ID")?;
        let raw: String = db
            .conn()
            .query_row(
                &format!("SELECT date FROM {table} WHERE id=?1"),
                [id],
                |row| row.get(0),
            )
            .context("Entry missing")?;
        Ok(raw.parse()?)
    };
    let (label, day) = match method {
        "transferApply" => {
            let mut days = vec![date(&item["to"])?];
            if item["cut"] == true && item["source"]["date"] != item["to"] {
                days.push(date(&item["source"]["date"])?);
            }
            return Ok(Some(("transfer", days)));
        }
        "kitchenApply" => ("template", date(&item["date"])?),
        "copyPreviousDay" | "clonePreviousDay" => ("day copy", date(item)?),
        "copyDayToToday" | "cloneDayToToday" => ("day copy", date(&args[1])?),
        "clearDay" => ("clear day", date(item)?),
        "addDiaryEntry" | "createCustomFood" | "addQuickCalories" => {
            ("add food", date(&item["date"])?)
        }
        "updateDiaryEntryServing" => ("serving", by_id("diary_entries", &item["id"])?),
        "deleteDiaryEntry" => ("delete food", by_id("diary_entries", item)?),
        "moveDiaryEntry" => ("move food", by_id("diary_entries", item)?),
        "reorderMealEntries" => ("move food", by_id("diary_entries", &item["moved"]["id"])?),
        "addDailyMeal" => ("add meal", date(item)?),
        "deleteDailyMeal" => ("remove meal", date(item)?),
        "setDailyMealTime" => ("meal time", date(item)?),
        "renameDailyMeal" | "reorderDailyMeals" => ("meal change", date(&item["date"])?),
        "addWater" => ("water", date(item)?),
        "addActivity" | "addActivityFromCatalog" => ("add activity", date(&item["date"])?),
        "updateActivity" => ("edit activity", by_id("activity_entries", &item["id"])?),
        "deleteActivity" => ("remove activity", by_id("activity_entries", item)?),
        "logWeight" | "logBodyFat" => ("measurement", date(&item["date"])?),
        "deleteWeight" | "deleteBodyFat" => ("measurement", date(item)?),
        "logSleep" | "deleteSleep" => ("sleep", date(item)?),
        "saveNote" => ("note", date(item)?),
        _ => return Ok(None),
    };
    Ok(Some((label, vec![day])))
}

fn init(conn: &rusqlite::Connection) -> Result<()> {
    if conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_temp_schema WHERE name='diary_history')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(());
    }
    conn.execute_batch(
        "CREATE TEMP TABLE diary_history(step INTEGER PRIMARY KEY, version INTEGER, label TEXT,
                                         applied INTEGER NOT NULL DEFAULT 1);
        CREATE TEMP TABLE diary_sync(version INTEGER NOT NULL);
        CREATE TEMP TABLE undo_days(step INTEGER, date TEXT, PRIMARY KEY(step,date));",
    )?;
    // By name, here and in `snapshot`: another program may upgrade the diary
    // while this one is open, and undo leaves the columns it adds alone.
    for (table, key, fields) in TABLES {
        let keys = keys(key);
        conn.execute_batch(&format!("CREATE TEMP TABLE undo_{table} AS SELECT {keys},{fields}, 0 AS step, 0 AS phase FROM main.{table} WHERE 0;
            CREATE INDEX temp.undo_{table}_step ON undo_{table}(step,phase,date);"))?;
    }
    Ok(())
}

// While the recovery journal and sync baseline are being written, use
// one history version across all intermediate commits. Overlapping
// exchanges on this connection share that version until the last exits.
fn history_version(db: &Database, current: i64) -> Result<i64> {
    ensure!(current > 0, "Cannot verify diary revision");
    Ok(db.conn().query_row(
        "SELECT COALESCE((SELECT version FROM temp.diary_sync LIMIT 1),?1)",
        [current],
        |row| row.get(0),
    )?)
}

pub(super) fn begin_sync(db: &Database) -> Result<()> {
    let tx = db.conn().unchecked_transaction()?;
    init(&tx)?;
    let version = history_version(db, db.data_version())?;
    tx.execute("INSERT INTO temp.diary_sync VALUES (?1)", [version])?;
    tx.commit()?;
    Ok(())
}

pub(super) fn end_sync(db: &Database, downloaded: bool) -> Result<()> {
    let tx = db.conn().unchecked_transaction()?;
    let previous: i64 = tx.query_row(
        "DELETE FROM temp.diary_sync WHERE rowid=(SELECT MAX(rowid) FROM temp.diary_sync)
         RETURNING version",
        [],
        |row| row.get(0),
    )?;
    if downloaded {
        tx.execute("DELETE FROM temp.diary_history WHERE step>0", [])?;
    } else {
        let current = db.data_version();
        if current > previous {
            tx.execute(
                "UPDATE temp.diary_history SET version=?1
                 WHERE version=?2 AND NOT EXISTS(SELECT 1 FROM temp.diary_sync)",
                params![current, previous],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Drop undo and redo after a change that spans the whole diary.
pub(super) fn forget(db: &Database) -> Result<()> {
    init(db.conn())?;
    db.conn()
        .execute("DELETE FROM temp.diary_history WHERE step>0", [])?;
    Ok(())
}

fn snapshot(conn: &rusqlite::Connection, step: i64, phase: i64) -> Result<()> {
    for (table, key, fields) in TABLES {
        let keys = keys(key);
        conn.execute(
            &format!(
                "INSERT INTO temp.undo_{table} SELECT {keys},{fields}, ?1, ?2 FROM main.{table}
            WHERE date IN (SELECT date FROM temp.undo_days WHERE step=?1) AND deleted_at IS NULL"
            ),
            params![step, phase],
        )?;
    }
    Ok(())
}

// This also discards the staged 'before' images after failed commands.
fn prune(conn: &rusqlite::Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM temp.diary_history WHERE step IN
            (SELECT step FROM temp.diary_history ORDER BY step DESC LIMIT -1 OFFSET 20)",
        [],
    )?;
    for table in TABLES
        .iter()
        .map(|(t, _, _)| format!("undo_{t}"))
        .chain(["undo_days".into()])
    {
        conn.execute(
            &format!(
                "DELETE FROM temp.{table} WHERE step NOT IN (SELECT step FROM temp.diary_history)"
            ),
            [],
        )?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Direction {
    Undo,
    Redo,
}

fn top(db: &Database, direction: Direction) -> Result<Option<(i64, String)>> {
    let version = history_version(db, db.data_version())?;
    let query = match direction {
        Direction::Undo => {
            "SELECT step,label FROM temp.diary_history
             WHERE version=?1 AND applied=1 ORDER BY step DESC LIMIT 1"
        }
        Direction::Redo => {
            "SELECT step,label FROM temp.diary_history
             WHERE version=?1 AND applied=0 ORDER BY step ASC LIMIT 1"
        }
    };
    Ok(db
        .conn()
        .query_row(query, [version], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?)
}

pub(super) fn record(
    db: &Database,
    method: &str,
    args: &Value,
    change: impl FnOnce() -> Result<Value>,
) -> Result<Value> {
    let Some((label, days)) = scope(db, method, args)? else {
        return change();
    };
    // Several existing diary helpers start their own transactions. Capture
    // only these one or two dates on either side, then verify data_version
    // again at undo time in an immediate transaction.
    let tx = db.conn().unchecked_transaction()?;
    init(&tx)?;
    // Never overwrite a pending redo while staging a new action. A failed
    // command or a read-only no-op must leave both directions available.
    let next: i64 = tx.query_row(
        "SELECT COALESCE(MAX(step),0)+1 FROM temp.undo_days",
        [],
        |row| row.get(0),
    )?;
    let current = db.data_version();
    let version = history_version(db, current)?;
    for day in days {
        tx.execute(
            "INSERT INTO temp.undo_days VALUES (?1,?2)",
            params![next, day.to_string()],
        )?;
    }
    snapshot(&tx, next, 0)?;
    tx.commit()?;
    let before = db.total_changes();
    let result = change();
    // History is best effort once the edit has committed. Never report a
    // failed edit that a user might retry and inadvertently log twice.
    let finish = || -> Result<()> {
        let tx = db.conn().unchecked_transaction()?;
        if result.is_ok() && db.total_changes() != before {
            snapshot(&tx, next, 1)?;
            // Never include another writer's changes in an undo step.
            // Such a snapshot could pass replay's live-row check while
            // undoing both writers. Keep the edit and drop unsafe history.
            ensure!(db.data_version() == current, STALE);
            tx.execute(
                "DELETE FROM temp.diary_history WHERE applied=0 OR version<>?1",
                [version],
            )?;
            tx.execute(
                "INSERT INTO temp.diary_history(step,version,label) VALUES (?1,?2,?3)",
                params![next, version, label],
            )?;
        }
        prune(&tx)?;
        tx.commit()?;
        Ok(())
    };
    if finish().is_err() {
        let _ = db
            .conn()
            .execute("DELETE FROM temp.diary_history WHERE step>0", []);
    }
    result
}

pub(super) fn last_step(db: &Database) -> Result<Option<i64>> {
    init(db.conn())?;
    Ok(top(db, Direction::Undo)?.map(|(step, _)| step))
}

/// For a caller that names its own change. What another program saved since
/// doesn't matter unless it touched the same day, which replay compares.
pub(super) fn undo(db: &Database, step: i64) -> Result<()> {
    init(db.conn())?;
    let (last, known): (Option<i64>, bool) = db.conn().query_row(
        "SELECT MAX(step), COALESCE(MAX(step=?1),0) FROM temp.diary_history WHERE applied=1",
        [step],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    ensure!(known, GONE);
    ensure!(last == Some(step), "Undo your later changes first.");
    match replay_step(db, Direction::Undo, Some(step)) {
        Err(error) if error.to_string() == STALE => bail!(GONE),
        result => result.map(|_| ()),
    }
}

fn replay(db: &Database, direction: Direction) -> Result<Value> {
    replay_step(db, direction, None)
}

fn replay_step(db: &Database, direction: Direction, named: Option<i64>) -> Result<Value> {
    let tx = Transaction::new_unchecked(db.conn(), TransactionBehavior::Immediate)?;
    init(&tx)?;
    // The two phases are the live rows before and after the original edit.
    // Switch between snapshots without repeating an insert, transfer or
    // template application, so a redo reuses the original sync identities.
    let (from, to, verb) = match direction {
        Direction::Undo => (1, 0, "undo"),
        Direction::Redo => (0, 1, "redo"),
    };
    let step = match named {
        Some(step) => step,
        None => {
            let (step, _) = top(db, direction)?.with_context(|| {
                format!("No recent change to {verb}. Another client may have updated the diary.")
            })?;
            step
        }
    };
    for &(table, key, fields) in TABLES {
        // Verify the complete live set, including additions made through
        // non-diary tools on this same connection. Ignore updated_at so
        // successive undos can walk back through the same day.
        let keys = keys(key);
        let cols = format!("{keys},{fields}");
        let live = format!("SELECT {cols} FROM main.{table} WHERE deleted_at IS NULL AND date IN (SELECT date FROM temp.undo_days WHERE step=?1)");
        let verify = |phase: i32| -> Result<()> {
            let expected =
                format!("SELECT {cols} FROM temp.undo_{table} WHERE step=?1 AND phase=?2");
            let changed = format!(
                "SELECT EXISTS({live} EXCEPT {expected}) OR EXISTS({expected} EXCEPT {live})"
            );
            ensure!(
                !tx.query_row(&changed, params![step, phase], |r| r.get::<_, bool>(0))?,
                STALE
            );
            Ok(())
        };
        verify(from)?;
        let matches = keys
            .split(',')
            .map(|k| format!("s.{k}=t.{k}"))
            .collect::<Vec<_>>()
            .join(" AND ");
        let restore = fields
            .split(',')
            .map(|f| format!("{f}=s.{f}"))
            .collect::<Vec<_>>()
            .join(",");
        let diff = fields
            .split(',')
            .map(|f| format!("t.{f} IS NOT s.{f}"))
            .collect::<Vec<_>>()
            .join(" OR ");
        // Soft deletes keep stable identities for sync. The local touch
        // triggers record this as a new change.
        tx.execute(&format!("UPDATE main.{table} AS t SET deleted_at=CURRENT_TIMESTAMP
            WHERE deleted_at IS NULL AND date IN (SELECT date FROM temp.undo_days WHERE step=?1)
            AND NOT EXISTS(SELECT 1 FROM temp.undo_{table} s WHERE step=?1 AND phase=?2 AND {matches})"), params![step, to])?;
        tx.execute(
            &format!(
                "UPDATE main.{table} AS t SET deleted_at=NULL,{restore}
            FROM temp.undo_{table} s WHERE s.step=?1 AND s.phase=?2 AND {matches}
            AND (t.deleted_at IS NOT NULL OR {diff})"
            ),
            params![step, to],
        )?;
        verify(to)?;
    }
    tx.execute(
        "UPDATE temp.diary_history SET applied=?2 WHERE step=?1",
        params![step, to],
    )?;
    tx.commit()?;
    Ok(json!({"ok":true}))
}

pub(super) fn day(db: &Database, date: NaiveDate) -> Result<Value> {
    let entries = db.get_diary_entries(date)?;
    let meals = db
        .clipboard_meals(date, &db.get_daily_meals(date)?)?
        .into_iter()
        .map(|meal| {
            let items = entries
                .iter()
                .filter(|e| e.meal == meal.name)
                .map(|e| {
                    json!({
                        "id":e.id.to_string(),"food":e.food_id.to_string(),"name":e.food_name,
                        "grams":e.gram_weight,"unit":e.serving_unit,"qty":e.serving_qty,
                        "servings":e.per_serving.then_some(e.serving_qty),
                    })
                })
                .collect::<Vec<_>>();
            json!({"name":meal.name,"time":meal.time,"items":items})
        })
        .collect::<Vec<_>>();
    let activities = db
        .activities_on(date)?
        .iter()
        .map(|a| {
            json!({
                "id":a.id.to_string(),"name":a.name,"kcal":a.kcal,"included":a.included,
                "catalog":a.activity_catalog_id,"minutes":a.duration_minutes,
            })
        })
        .collect::<Vec<_>>();
    // Match the revision, not round-tripped JS numbers (1.0 becomes 1).
    use sha2::{Digest, Sha256};
    let mut result = json!({"date":date.to_string(),"meals":meals,"activities":activities});
    result["revision"] = json!(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&result)?)
    ));
    Ok(result)
}

fn strings(value: &Value) -> Result<HashSet<String>> {
    Ok(serde_json::from_value(value.clone())?)
}

fn transfer(db: &Database, data: &Value) -> Result<Value> {
    let from = date(&data["source"]["date"])?;
    let to = date(&data["to"])?;
    let cut = data["cut"].as_bool().context("Choose Copy or Cut")?;
    let mut ids = strings(&data["entries"])?;
    let mut activities = strings(&data["activities"])?;
    let mut selected = strings(&data["meals"])?;
    let slot = data["slot"].as_str();
    ensure!(
        !ids.is_empty() || !selected.is_empty() || !activities.is_empty(),
        "Select a meal, food or activity."
    );
    let tx = Transaction::new_unchecked(db.conn(), TransactionBehavior::Immediate)?;
    ensure!(
        data["source"]["revision"] == day(db, from)?["revision"],
        STALE
    );
    let mut layout = db.get_daily_meals(to)?;
    let slot = match slot {
        Some(name) => Some(find_meal(&layout, name).context(STALE)?.clone()),
        None => None,
    };
    let meals = db.clipboard_meals(from, &db.get_daily_meals(from)?)?;
    let entries = db.get_diary_entries(from)?;
    let mut targets = HashMap::new();
    let mut removed = HashSet::new();
    for meal in &meals {
        let whole = selected.remove(&meal.name);
        if !whole
            && !entries
                .iter()
                .any(|e| e.meal == meal.name && ids.contains(&e.id.to_string()))
        {
            continue;
        }
        // "lunch" goes to the "Lunch" that the other day already has.
        let known = slot.as_ref().or_else(|| find_meal(&layout, &meal.name));
        let mut target = known.unwrap_or(&meal.name).clone();
        ensure!(
            !(cut && from == to && target == meal.name),
            "Choose another date or meal to move these foods."
        );
        // Keep both clocks if two whole meals have conflicting times.
        // Never silently discard the source timestamp during a cut.
        let conflict = whole
            && slot.is_none()
            && meal.time.is_some()
            && tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM daily_meals WHERE date=?1 AND meal_name=?2
                   AND deleted_at IS NULL AND meal_time IS NOT NULL AND meal_time!=?3)",
                params![to.to_string(), target, meal.time],
                |r| r.get::<_, bool>(0),
            )?;
        if slot.is_none() && (from == to || conflict) && whole {
            let mut suffix = 2;
            while layout.iter().any(|name| same_meal(name, &target)) {
                target = format!("{} {suffix}", meal.name);
                suffix += 1;
            }
        }
        if !layout.contains(&target) {
            ensure!(db.add_daily_meal(to, &target)?, STALE);
            layout.push(target.clone());
        }
        if whole && slot.is_none() && meal.time.is_some() {
            db.ensure_daily_meals(to)?;
            tx.execute("UPDATE daily_meals SET meal_time=?3 WHERE date=?1 AND meal_name=?2 AND meal_time IS NULL",
                params![to.to_string(),target,meal.time])?;
        }
        targets.insert(meal.name.clone(), target);
        if whole && cut && slot.is_none() {
            removed.insert(meal.name.as_str());
        }
    }
    ensure!(selected.is_empty(), STALE);
    let mut foods = 0;
    for e in entries {
        if !ids.remove(&e.id.to_string()) {
            ensure!(
                !removed.contains(e.meal.as_str()),
                "Choose every food in a meal before cutting its heading."
            );
            continue;
        }
        let target = targets.get(&e.meal).context(STALE)?;
        db.add_diary_entry(
            to,
            target,
            e.food_id,
            e.serving_qty,
            e.serving_unit.as_deref(),
            e.gram_weight,
        )?;
        if cut {
            db.delete_confirmed(from, e.id, false)?;
        }
        foods += 1;
    }
    ensure!(ids.is_empty(), STALE);
    if !removed.is_empty() {
        db.ensure_daily_meals(from)?;
        for name in removed {
            ensure!(tx.execute("UPDATE daily_meals SET deleted_at=CURRENT_TIMESTAMP
                WHERE date=?1 AND meal_name=?2 AND deleted_at IS NULL
                AND NOT EXISTS(SELECT 1 FROM diary_entries WHERE date=?1 AND meal=?2 AND deleted_at IS NULL)",
                params![from.to_string(),name])?==1,STALE);
        }
    }
    let mut count = 0;
    for a in db.activities_on(from)? {
        if !activities.remove(&a.id.to_string()) {
            continue;
        }
        ensure!(
            !cut || from != to,
            "Choose another date to move activities."
        );
        db.add_activity_full(
            to,
            &a.name,
            a.kcal,
            a.included,
            a.activity_catalog_id,
            a.duration_minutes,
        )?;
        if cut {
            db.delete_confirmed(from, a.id, true)?;
        }
        count += 1;
    }
    ensure!(activities.is_empty(), STALE);
    tx.commit()?;
    Ok(json!({"foods":foods,"activities":count}))
}

pub(super) fn request(db: &Database, method: &str, data: &Value) -> Result<Value> {
    match method {
        "transferDay" => {
            let tx = db.conn().unchecked_transaction()?;
            let result = day(db, date(data)?)?;
            tx.commit()?;
            Ok(result)
        }
        "transferApply" => transfer(db, data),
        "transferUndo" => replay(db, Direction::Undo),
        "transferRedo" => replay(db, Direction::Redo),
        "transferUndoStatus" => {
            let tx = db.conn().unchecked_transaction()?;
            init(&tx)?;
            let label = top(db, Direction::Undo)?.map(|(_, label)| label);
            let redo_label = top(db, Direction::Redo)?.map(|(_, label)| label);
            tx.commit()?;
            Ok(json!({"label":label,"redoLabel":redo_label}))
        }
        _ => bail!("Unknown transfer action"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FROM: &str = "2040-03-01";
    const TO: &str = "2040-04-12";

    fn sample(db: &Database) -> Result<Value> {
        let from = FROM.parse()?;
        db.add_daily_meal(from, "Brunch")?;
        db.add_diary_entry(from, "Brunch", 123, 2., Some("slices"), 130.)?;
        db.add_activity_full(from, "Hike", 104, false, Some(28), Some(23))?;
        dispatch(db, "setDailyMealTime", json!([FROM, "Brunch", "11:48"]))?;
        Ok(
            json!({"source":day(db,from)?,"to":TO,"cut":true,"meals":["Brunch"],
            "entries":["1"],"activities":["1"]}),
        )
    }

    #[test]
    fn cut_meal_and_activity_then_walk_back_two_actions() -> Result<()> {
        let db = Database::open_in_memory()?;
        let data = sample(&db)?;
        let before = day(&db, TO.parse()?)?;
        dispatch(&db, "transferApply", json!([data]))?;
        assert_eq!(
            db.daily_activities(TO.parse()?)[0].duration_minutes,
            Some(23)
        );
        assert_eq!(db.get_diary_entries(FROM.parse()?)?.len(), 0);
        assert_eq!(
            db.clipboard_meals(TO.parse()?, &["Brunch".into()])?[0]
                .time
                .as_deref(),
            Some("11:48")
        );
        dispatch(&db, "transferUndo", json!([]))?;
        assert_eq!(day(&db, FROM.parse()?)?, data["source"]);
        assert_eq!(day(&db, TO.parse()?)?, before);
        dispatch(&db, "transferUndo", json!([]))?;
        assert!(db.clipboard_meals(FROM.parse()?, &["Brunch".into()])?[0]
            .time
            .is_none());
        Ok(())
    }

    #[test]
    fn duplicate_and_move_entries_with_rollback_for_bad_selection() -> Result<()> {
        let db = Database::open_in_memory()?;
        let mut data = sample(&db)?;
        data["to"] = json!(FROM);
        data["meals"] = json!([]);
        data["cut"] = json!(false);
        data["activities"] = json!(["invalid"]);
        assert!(dispatch(&db, "transferApply", json!([data])).is_err());
        assert_eq!(day(&db, FROM.parse()?)?, data["source"]);
        data["activities"] = json!([]);
        dispatch(&db, "transferApply", json!([data]))?;
        assert_eq!(db.get_diary_entries(FROM.parse()?)?.len(), 2);
        assert!(dispatch(&db, "transferApply", json!([data])).is_err());
        data["source"] = day(&db, FROM.parse()?)?;
        data["slot"] = json!("Lunch");
        data["cut"] = json!(true);
        dispatch(&db, "transferApply", json!([data]))?;
        assert_eq!(
            db.get_diary_entries(FROM.parse()?)?
                .iter()
                .filter(|e| e.meal == "Lunch")
                .count(),
            1
        );
        dispatch(&db, "transferUndo", json!([]))?;
        assert_eq!(day(&db, FROM.parse()?)?, data["source"]);
        Ok(())
    }

    #[test]
    fn cutting_a_timed_meal_preserves_both_clocks() -> Result<()> {
        let db = Database::open_in_memory()?;
        let data = sample(&db)?;
        let to = TO.parse()?;
        db.add_daily_meal(to, "Brunch")?;
        dispatch(&db, "setDailyMealTime", json!([TO, "Brunch", "10:00"]))?;
        dispatch(&db, "transferApply", json!([data]))?;
        let saved = db.clipboard_meals(to, &["Brunch".into(), "Brunch 2".into()])?;
        assert_eq!(saved[0].time.as_deref(), Some("10:00"));
        assert_eq!(saved[1].time.as_deref(), Some("11:48"));
        assert_eq!(db.get_diary_entries(to)?[0].meal, "Brunch 2");
        Ok(())
    }

    #[test]
    fn redoing_transfers_restores_the_exact_rows_and_undo_order() -> Result<()> {
        let db = Database::open_in_memory()?;
        let data = sample(&db)?;
        let from = FROM.parse()?;
        let to = TO.parse()?;
        let status = || dispatch(&db, "transferUndoStatus", json!([]));
        dispatch(&db, "transferApply", json!([data]))?;
        let moved = (day(&db, from)?, day(&db, to)?);
        let identities = || -> Result<Vec<String>> {
            Ok(db
                .conn()
                .prepare("SELECT wire FROM sync_entities ORDER BY wire")?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        };
        let wires = identities()?;
        assert!(!wires.is_empty());
        for _ in 0..2 {
            assert_eq!(status()?, json!({"label":"transfer","redoLabel":null}));
            dispatch(&db, "transferUndo", json!([]))?;
            assert_eq!(
                status()?,
                json!({"label":"meal time","redoLabel":"transfer"})
            );
            dispatch(&db, "transferUndo", json!([]))?;
            assert_eq!(status()?, json!({"label":null,"redoLabel":"meal time"}));
            dispatch(&db, "transferRedo", json!([]))?;
            assert_eq!(day(&db, from)?, data["source"]);
            dispatch(&db, "transferRedo", json!([]))?;
            assert_eq!((day(&db, from)?, day(&db, to)?), moved);
            assert_eq!(identities()?, wires);
            assert!(dispatch(&db, "transferRedo", json!([])).is_err());
        }
        Ok(())
    }

    #[test]
    fn only_committed_edits_replace_the_redo_branch() -> Result<()> {
        let db = Database::open_in_memory()?;
        dispatch(&db, "saveNote", json!([FROM, "first"]))?;
        dispatch(&db, "addWater", json!([FROM, 200]))?;
        dispatch(&db, "logSleep", json!([FROM, 8]))?;
        dispatch(&db, "transferUndo", json!([]))?;
        dispatch(&db, "transferUndo", json!([]))?;
        assert!(dispatch(&db, "addWater", json!([FROM, 20_001])).is_err());
        dispatch(&db, "addWater", json!([FROM, -1]))?; // Nothing to take.
        dispatch(&db, "transferRedo", json!([]))?;
        assert_eq!(db.daily_water(FROM.parse()?), 200);
        dispatch(&db, "addWater", json!([FROM, 30]))?;
        assert!(dispatch(&db, "transferRedo", json!([])).is_err());
        assert_eq!(db.daily_water(FROM.parse()?), 230);
        for _ in 0..3 {
            dispatch(&db, "transferUndo", json!([]))?;
        }
        assert_eq!(db.daily_water(FROM.parse()?), 0);
        assert!(db.get_note(FROM.parse()?).is_none());
        Ok(())
    }

    #[test]
    fn twenty_edits_can_be_undone_and_redone() -> Result<()> {
        let db = Database::open_in_memory()?;
        let date = FROM.parse()?;
        for _ in 0..22 {
            dispatch(&db, "addWater", json!([FROM, 10]))?;
        }
        for n in (2..22).rev() {
            dispatch(&db, "transferUndo", json!([]))?;
            assert_eq!(db.daily_water(date), n * 10);
        }
        assert!(dispatch(&db, "transferUndo", json!([])).is_err());
        for n in 3..=22 {
            dispatch(&db, "transferRedo", json!([]))?;
            assert_eq!(db.daily_water(date), n * 10);
        }
        assert!(dispatch(&db, "transferRedo", json!([])).is_err());
        Ok(())
    }

    #[test]
    fn uploading_preserves_history_but_never_overwrites_a_concurrent_edit() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().to_path_buf();
        let db = Database::open(Some(&path))?;
        let other = Database::open(Some(&path))?;
        dispatch(&db, "addWater", json!([FROM, 150]))?;
        let ui = std::sync::Mutex::new(Some(db));
        let exchange = |day: &str, note: &str, downloaded: usize| {
            crate::desktop::with_sync_history(&ui, || {
                assert!(ui.try_lock().is_ok());
                other.save_note(day.parse()?, note)?;
                Ok(json!({"applied": true, "uploaded": 1, "downloaded": downloaded}))
            })
        };
        let action = |method, args| {
            let state = ui.lock().unwrap();
            dispatch(state.as_ref().unwrap(), method, args)
        };
        exchange(TO, "upload", 0)?;
        action("transferUndo", json!([]))?;
        exchange(TO, "second upload", 0)?;
        action("transferRedo", json!([]))?;
        exchange(FROM, "another client", 0)?;
        assert!(action("transferUndo", json!([])).is_err());
        action("addWater", json!([FROM, 80]))?;
        exchange(TO, "download", 1)?;
        assert!(action("transferUndo", json!([])).is_err());
        Ok(())
    }

    #[test]
    fn journal_commits_and_edits_during_upload_keep_both_undo_steps() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().to_path_buf();
        let db = Database::open(Some(&path))?;
        let other = Database::open(Some(&path))?;
        dispatch(&db, "saveNote", json!([FROM, "first"]))?;
        let ui = std::sync::Mutex::new(Some(db));
        let action = |method, args| {
            let state = ui.lock().unwrap();
            dispatch(state.as_ref().unwrap(), method, args)
        };
        let race = with_sync_history(&ui, || {
            other.set_setting("journal", "pending")?;
            assert_eq!(action("transferUndoStatus", json!([]))?["label"], "note");
            action("addWater", json!([FROM, 250]))?;
            other.set_setting("journal", "rejected")?;
            bail!("The diary changed during sync. Preview again.")
        });
        assert!(race.is_err());
        action("transferUndo", json!([]))?;
        assert_eq!(other.daily_water(FROM.parse()?), 0);
        action("transferUndo", json!([]))?;
        // The immediate retry may overlap another exchange. Finalizing
        // the inner one must not lose the outer one's active version.
        with_sync_history(&ui, || {
            other.set_setting("journal", "retry")?;
            with_sync_history(&ui, || {
                action("transferRedo", json!([]))?;
                Ok(json!({"applied":true, "downloaded":0}))
            })?;
            other.set_setting("journal", "confirmed")?;
            Ok(json!({"applied":true, "downloaded":0}))
        })?;
        action("transferRedo", json!([]))?;
        assert_eq!(other.daily_water(FROM.parse()?), 250);
        // Don't reactivate steps already stale before this exchange.
        other.save_note(FROM.parse()?, "external")?;
        with_sync_history(&ui, || {
            other.set_setting("journal", "next")?;
            Ok(json!({"applied":true, "downloaded":0}))
        })?;
        assert!(action("transferUndoStatus", json!([]))?["label"].is_null());
        assert!(action("transferUndo", json!([])).is_err());
        Ok(())
    }

    #[test]
    fn never_record_an_external_write_as_part_of_a_local_undo() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().to_path_buf();
        let db = Database::open(Some(&path))?;
        let other = Database::open(Some(&path))?;
        let ui = std::sync::Mutex::new(Some(db));
        with_sync_history(&ui, || {
            let state = ui.lock().unwrap();
            let db = state.as_ref().unwrap();
            record(db, "addWater", &json!([FROM, 250]), || {
                other.save_note(FROM.parse()?, "external")?;
                db.log_water(FROM.parse()?, 250)?;
                Ok(Value::Null)
            })?;
            Ok(json!({"applied":true, "downloaded":0}))
        })?;
        let state = ui.lock().unwrap();
        let db = state.as_ref().unwrap();
        assert!(dispatch(db, "transferUndo", json!([])).is_err());
        assert_eq!(db.get_note(FROM.parse()?).as_deref(), Some("external"));
        assert_eq!(db.daily_water(FROM.parse()?), 250);
        Ok(())
    }

    #[test]
    fn stale_redo_does_not_overwrite_a_newer_diary() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().to_path_buf();
        let db = Database::open(Some(&path))?;
        let other = Database::open(Some(&path))?;
        dispatch(&db, "saveNote", json!([FROM, "first"]))?;
        dispatch(&db, "addWater", json!([FROM, 150]))?;
        dispatch(&db, "transferUndo", json!([]))?;
        other.save_note(FROM.parse()?, "elsewhere")?;
        assert_eq!(
            dispatch(&db, "transferUndoStatus", json!([]))?,
            json!({"label":null,"redoLabel":null})
        );
        assert!(dispatch(&db, "transferRedo", json!([])).is_err());
        dispatch(&db, "addWater", json!([FROM, 300]))?;
        dispatch(&db, "transferUndo", json!([]))?;
        // A same-connection write outside dispatch also invalidates the
        // snapshot. Even changes to earlier tables must then roll back.
        db.save_note(FROM.parse()?, "later")?;
        assert!(dispatch(&db, "transferRedo", json!([])).is_err());
        assert_eq!(db.daily_water(FROM.parse()?), 0);
        assert_eq!(db.get_note(FROM.parse()?).as_deref(), Some("later"));
        Ok(())
    }

    #[test]
    fn newer_edits_invalidate_undo() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().to_path_buf();
        let db = Database::open(Some(&path))?;
        let other = Database::open(Some(&path))?;
        dispatch(&db, "saveNote", json!([FROM, "first"]))?;
        assert_eq!(
            dispatch(&db, "transferUndoStatus", json!([]))?["label"],
            "note"
        );
        other.save_note(FROM.parse()?, "second")?;
        assert!(dispatch(&db, "transferUndo", json!([])).is_err());
        dispatch(&db, "saveNote", json!([FROM, "third"]))?;
        db.save_note(FROM.parse()?, "fourth")?;
        assert!(dispatch(&db, "transferUndo", json!([])).is_err());
        Ok(())
    }

    #[test]
    fn copying_optional_foods_clears_undo_only_once_saved() -> Result<()> {
        let db = Database::open_in_memory()?;
        db.rebuild_fts_index()?;
        db.conn().execute_batch(
            "INSERT INTO food_sources(id,code,name) VALUES (98,'branded','Branded');
             INSERT INTO foods(id,description,source_id,source_food_id)
               VALUES (99,'Example oats',98,'2100001');",
        )?;
        let request = |method: &str, args: Value| dispatch(&db, method, args);
        assert_eq!(request("optionalFoods", json!([]))?, json!([]));
        request(
            "addDiaryEntry",
            json!([{"date":FROM,"meal":"Lunch","food_id":99,
                "serving_qty":1,"serving_unit":"g","gram_weight":40}]),
        )?;
        let undo =
            || Ok::<_, anyhow::Error>(request("transferUndoStatus", json!([]))?["label"].clone());
        let foods = json!([{"source":"branded","id":"2100001","name":"Example oats"}]);
        assert_eq!(request("optionalFoods", json!([]))?, foods);
        assert!(request("portableFoods", json!([])).is_err());
        let review = request("portableFoods", json!([false]))?;
        assert_eq!((&review["foods"], &review["entries"]), (&foods, &json!(1)));
        assert_eq!(undo()?, "add food");
        assert_eq!(request("portableFoods", json!([true]))?["applied"], true);
        assert!(undo()?.is_null());
        assert_eq!(request("optionalFoods", json!([]))?, json!([]));
        let entries = db.get_diary_entries(FROM.parse()?)?;
        assert!(entries[0].food_id < 0 && entries[0].gram_weight == 40.0);
        Ok(())
    }
}
