//! In-process desktop actions. The desktop shell selects the database, never
//! the webview. All operations use the terminal's catalog and diary schema.

use crate::db::{can_retry, ChangedElsewhere, Database};
use crate::food::DiaryEntry;
use anyhow::{bail, ensure, Context, Result};
use chrono::NaiveDate;
use rusqlite::{Transaction, TransactionBehavior};
use serde_json::{json, Value};

mod kitchen;
mod read;
mod session;
#[cfg(test)]
mod shared_tests;
#[cfg(test)]
mod tests;
mod transfers;
pub mod updates;
mod write;
pub use write::log_packaged;

pub use session::{only_reads, Session};
pub(crate) use transfers::GONE as UNDO_GONE;

/// Sync uses another connection. Uploading advances SQLite's data_version
/// without changing the diary. Preserve this session's undo/redo steps in
/// that case. Replay still compares every affected row before restoring it.
pub fn with_sync_history(
    session: &std::sync::Mutex<Option<Database>>,
    exchange: impl FnOnce() -> Result<Value>,
) -> Result<Value> {
    // Don't hold the UI connection lock across the network request.
    let tracking = session
        .lock()
        .ok()
        .and_then(|state| state.as_ref().map(transfers::begin_sync))
        .is_some_and(|started| started.is_ok());
    let report = exchange();
    if tracking {
        let downloaded = report
            .as_ref()
            .is_ok_and(|r| r["applied"] == true && r["downloaded"] != 0);
        // The recovery journal commits before the upload, even when its
        // reply is lost or a concurrent edit requires another exchange.
        if let Ok(state) = session.lock() {
            if let Some(db) = state.as_ref() {
                // A history failure mustn't turn a committed sync into an error.
                let _ = transfers::end_sync(db, downloaded);
            }
        }
    }
    report
}

/// The step that undoes the latest edit on this connection, while it can be.
pub(crate) fn last_change(db: &Database) -> Result<Option<i64>> {
    transfers::last_step(db)
}

/// Undo that step and no other.
pub(crate) fn undo_change(db: &Database, step: i64) -> Result<()> {
    transfers::undo(db, step)
}

/// Idempotent, offline first launch. Run once when opening the local store.
pub fn initialize(db: &Database) -> Result<()> {
    crate::import::ensure_bundled(db.conn(), true)?;
    crate::activities::seed_bundled_catalog_if_empty(db.conn())?;
    Ok(())
}

/// Arguments are positional, mirroring the shared UI's server actions.
/// Errors reject the invocation. Writes only resolve after commit. One that
/// would replace what the page hasn't shown saves nothing and answers
/// `changed`, so the page can ask for it again without `seen`.
pub fn dispatch(db: &Database, method: &str, args: Value) -> Result<Value> {
    ensure!(args.is_array(), "Expected a list of arguments");
    let result = transfers::record(db, method, &args, || execute(db, method, &args));
    match result {
        Err(error) if ChangedElsewhere::is_in(&error) => {
            // A question or a drag starts over from what is there now.
            let error = match method {
                "deleteDailyMeal" | "clearDay" | "clonePreviousDay" | "cloneDayToToday"
                | "kitchenApply" | "reorderMealEntries" | "transferApply" => "Changed elsewhere.",
                _ => "Changed elsewhere. Save again to replace.",
            };
            Ok(json!({"ok":false,"changed":true,"error":error}))
        }
        result => result,
    }
}

fn execute(db: &Database, method: &str, args: &Value) -> Result<Value> {
    let data = &args[0];
    match method {
        method if method.starts_with("kitchen") => kitchen::dispatch(db, method, data),
        command if command.starts_with("transfer") => transfers::request(db, command, data),
        "day"
        | "dates"
        | "history"
        | "measurements"
        | "foods"
        | "search"
        | "heldBarcodes"
        | "getFrequentFoodIds"
        | "searchActivityCatalog"
        | "getRecentCatalogActivities"
        | "automaticBackups"
        | "details"
        | "getSetting" => {
            // All tables, target values and food details in a response must
            // describe the same snapshot, even during edits in the TUI.
            let tx = db.conn().unchecked_transaction()?;
            let result = read::query(db, method, args)?;
            tx.commit()?;
            if method == "day" {
                keep_budget(db, data, &result);
            }
            Ok(result)
        }
        "optionalFoods" => Ok(json!(crate::sync::optional_foods(db)?)),
        "portableFoods" => {
            let apply = data.as_bool().context("Review the foods first")?;
            let copies = crate::sync::make_portable(db, apply)?;
            if copies.applied {
                // Undo compares a day with its old references, so it would
                // refuse anyway. The copies are already saved at this point.
                let _ = transfers::forget(db);
            }
            Ok(serde_json::to_value(copies)?)
        }
        // These database helpers already own their transactions.
        "copyPreviousDay" | "clonePreviousDay" | "copyDayToToday" | "cloneDayToToday"
        | "clearDay" => {
            let day = date(data)?;
            let before = || day.pred_opt().context("Invalid date");
            let counts = match method {
                "clearDay" => replace_day(db, day, &args[1], |db| {
                    db.clear_day(day, Some(db.day_counts(day)?))
                })?,
                "copyPreviousDay" => db.copy_day_report(before()?, day)?,
                "clonePreviousDay" => {
                    let from = before()?;
                    replace_day(db, day, &args[1], |db| db.clone_day_report(from, day, true))?
                }
                "copyDayToToday" => db.copy_day_report(day, date(&args[1])?)?,
                _ => {
                    let to = date(&args[1])?;
                    replace_day(db, to, &args[2], |db| db.clone_day_report(day, to, true))?
                }
            };
            Ok(
                json!({"ok":true, "count":counts.foods, "activityCount":counts.activities, "mealCount":counts.meals}),
            )
        }
        "renameDailyMeal" => {
            let day = date(&data["date"])?;
            let old = name(&data["oldName"])?;
            let new = name(&data["newName"])?;
            ensure!(
                old == new || db.rename_daily_meal(day, old, new)?,
                "Meal missing"
            );
            Ok(json!({"ok":true}))
        }
        "resetAllNutrientTargets" => {
            ensure!(db.delete_all_custom_targets(), "Unable to reset targets");
            Ok(json!({"ok":true}))
        }
        _ => {
            // Serialize read-modify-write actions with any concurrent TUI
            // writer. Dropping the transaction rolls back partially logged meals.
            let tx = Transaction::new_unchecked(db.conn(), TransactionBehavior::Immediate)?;
            let result = write::apply(db, method, args)?;
            tx.commit()?;
            Ok(result)
        }
    }
}

/// Replace a whole day, but only as the question about it showed it.
fn replace_day<R>(
    db: &Database,
    day: NaiveDate,
    options: &Value,
    replace: impl FnOnce(&Database) -> Result<R>,
) -> Result<R> {
    db.save_over(
        options.get("seen"),
        |db| Ok(transfers::day(db, day)?["revision"].clone()),
        replace,
    )
}

/// Keep today's calorie budget, so a later change to the profile leaves past
/// days as they were. Nobody asked for it: when another program is saving or
/// the disk is full, the next read tries again.
fn keep_budget(db: &Database, day: &Value, answer: &Value) {
    let keep = || -> Result<()> {
        let Some(budget) = answer["budget"].as_f64() else {
            return Ok(());
        };
        let key = format!("budget_snapshot/{}", date(day)?);
        let budget = budget.to_string();
        // Having read first, SQLite refuses the write instead of waiting.
        let tx = db.conn().unchecked_transaction()?;
        if db.setting(&key)?.as_ref() != Some(&budget) {
            db.set_setting(&key, &budget)?;
        }
        tx.commit()?;
        Ok(())
    };
    let _ = keep();
}

// Case and outer spaces don't make another meal.
fn same_meal(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The day's own name for a meal. An older day can have two alike.
pub(crate) fn find_meal<'a>(meals: &'a [String], name: &str) -> Option<&'a String> {
    let exact = meals.iter().find(|meal| *meal == name);
    exact.or_else(|| meals.iter().find(|meal| same_meal(meal, name)))
}

fn date(value: &Value) -> Result<NaiveDate> {
    let raw = value.as_str().context("Expected date")?;
    let parsed: NaiveDate = raw.parse().context("Invalid date")?;
    ensure!(
        raw.len() == 10 && raw == parsed.to_string(),
        "Expected YYYY-MM-DD"
    );
    Ok(parsed)
}

fn name(value: &Value) -> Result<&str> {
    let value = value.as_str().context("Expected name")?.trim();
    ensure!(
        !value.is_empty() && value.len() <= 1024 && !value.chars().any(char::is_control),
        "Enter a name without control characters"
    );
    Ok(value)
}

fn setting(value: &Value) -> Result<&str> {
    match value.as_str() {
        Some(key @ ("web_appearance" | "water_target_ml" | crate::backups::SETTING)) => Ok(key),
        _ => bail!("Unsupported desktop preference"),
    }
}
