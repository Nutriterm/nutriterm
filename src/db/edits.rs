//! Changing a diary that another program may be changing too: one write
//! transaction, saves that never replace something unseen, and exact undo.

use anyhow::Result;
use chrono::NaiveDate;
use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};

use super::{Database, UserProfile, SERVING_QTY, SERVING_UNIT};
use crate::food::DiaryEntry;

/// The diary no longer holds what the user was looking at. Nothing was
/// saved. Ask for it with [`ChangedElsewhere::is_in`], since most
/// functions add their own words to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangedElsewhere;

impl ChangedElsewhere {
    pub fn is_in(error: &anyhow::Error) -> bool {
        error.is::<Self>()
    }

    pub(super) fn because(message: &'static str) -> anyhow::Error {
        anyhow::Error::new(Self).context(message)
    }
}

impl std::fmt::Display for ChangedElsewhere {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Changed elsewhere")
    }
}

impl std::error::Error for ChangedElsewhere {}

/// Whether the disk or another program's write got in the way, so the same
/// action can succeed later. Keep an undo step then. Any other error is
/// about the diary's contents, and repeating the action can't help.
pub fn can_retry(error: &anyhow::Error) -> bool {
    matches!(
        error_code(error),
        Some(
            ErrorCode::DatabaseBusy
                | ErrorCode::DatabaseLocked
                | ErrorCode::FileLockingProtocolFailed
                | ErrorCode::OperationInterrupted
                | ErrorCode::DiskFull
                | ErrorCode::ReadOnly
                | ErrorCode::SystemIoFailure
                | ErrorCode::CannotOpen
                | ErrorCode::OutOfMemory
        )
    )
}

pub(super) fn error_code(error: &anyhow::Error) -> Option<ErrorCode> {
    error.chain().find_map(|cause| {
        cause
            .downcast_ref::<rusqlite::Error>()
            .and_then(rusqlite::Error::sqlite_error_code)
    })
}

/// All of a change or none of it. Inside another write it becomes a part
/// of that one, which can still take everything back. Dropped without
/// [`Self::commit`], it undoes only its own statements.
pub struct WriteTransaction<'a> {
    conn: &'a Connection,
    outermost: Option<Transaction<'a>>,
    done: bool,
}

impl WriteTransaction<'_> {
    pub fn commit(mut self) -> rusqlite::Result<()> {
        self.done = true;
        match self.outermost.take() {
            Some(tx) => tx.commit(),
            None => self.conn.execute_batch("RELEASE edit"),
        }
    }
}

impl std::ops::Deref for WriteTransaction<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Drop for WriteTransaction<'_> {
    fn drop(&mut self) {
        if !self.done && self.outermost.is_none() {
            let _ = self.conn.execute_batch("ROLLBACK TO edit; RELEASE edit");
        }
    }
}

/// The rows one move changed. Undo puts back their exact positions, so a
/// food deleted before the move still fits where it was.
#[derive(Debug, Clone)]
pub struct EntryMove {
    pub old_index: usize,
    entry: i64,
    rows: Vec<MovedRow>,
}

#[derive(Debug, Clone)]
struct MovedRow {
    id: i64,
    was: (String, i64),
    now: (String, i64),
}

impl EntryMove {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

/// The meal order before and after one change, with the exact positions.
#[derive(Debug, Clone)]
pub struct MealOrder {
    date: NaiveDate,
    was: Vec<(String, i64)>,
    now: Vec<String>,
}

impl Database {
    /// Reserve the writer before reading any rows. In WAL mode an existing
    /// read snapshot cannot wait its turn to upgrade after a concurrent PUT.
    pub fn write_transaction(&self) -> rusqlite::Result<WriteTransaction<'_>> {
        let outermost = if self.conn.is_autocommit() {
            Some(Transaction::new_unchecked(
                &self.conn,
                rusqlite::TransactionBehavior::Immediate,
            )?)
        } else {
            self.conn.execute_batch("SAVEPOINT edit")?;
            None
        };
        Ok(WriteTransaction {
            conn: &self.conn,
            outermost,
            done: false,
        })
    }

    /// Save only over what the user was shown. `now` reads the same thing
    /// again inside the write, and a difference is [`ChangedElsewhere`].
    /// `None` replaces whatever is there, once the user has been told.
    ///
    /// ```no_run
    /// # fn main() -> anyhow::Result<()> {
    /// # let db = nutriterm::db::Database::open(None)?;
    /// # let day = "2026-12-23".parse()?;
    /// let shown = db.note_on(day)?;
    /// db.save_over(Some(&shown), |db| db.note_on(day), |db| db.save_note(day, "Rest day"))?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn save_over<T: PartialEq, R>(
        &self,
        shown: Option<&T>,
        now: impl FnOnce(&Self) -> Result<T>,
        save: impl FnOnce(&Self) -> Result<R>,
    ) -> Result<R> {
        let tx = self.write_transaction()?;
        if let Some(shown) = shown {
            anyhow::ensure!(now(self)? == *shown, ChangedElsewhere);
        }
        let saved = save(self)?;
        tx.commit()?;
        Ok(saved)
    }

    /// Changes with anything a question about the whole day covers: its
    /// foods, activities and meals. Take it when asking, and pass it to
    /// [`Self::save_over`] with the answer.
    pub fn day_revision(&self, date: NaiveDate) -> Result<String> {
        self.revision(date, None)
    }

    /// The same for one meal and the foods in it.
    pub fn meal_revision(&self, date: NaiveDate, meal: &str) -> Result<String> {
        self.revision(date, Some(meal))
    }

    fn revision(&self, date: NaiveDate, meal: Option<&str>) -> Result<String> {
        let contents: String = self.conn.query_row(
            "SELECT json_array(
                (SELECT json_group_array(json_array(id, meal, food_id, serving_qty, serving_unit,
                                                    gram_weight) ORDER BY id)
                 FROM diary_entries
                 WHERE date = ?1 AND deleted_at IS NULL AND (?2 IS NULL OR meal = ?2)),
                (SELECT json_group_array(json_array(id, name, kcal, included, duration_minutes)
                                         ORDER BY id)
                 FROM activity_entries WHERE date = ?1 AND deleted_at IS NULL AND ?2 IS NULL),
                (SELECT json_group_array(json_array(meal_name, meal_time) ORDER BY meal_name)
                 FROM daily_meals
                 WHERE date = ?1 AND deleted_at IS NULL AND (?2 IS NULL OR meal_name = ?2)))",
            params![date.to_string(), meal],
            |row| row.get(0),
        )?;
        Ok(format!("{:x}", Sha256::digest(contents)))
    }

    /// Change part of the profile. It is read and written in one
    /// transaction, so another program's change to other fields stays.
    pub fn update_profile(
        &self,
        change: impl FnOnce(&mut UserProfile) -> Result<()>,
    ) -> Result<UserProfile> {
        let tx = self.write_transaction()?;
        let mut profile = self.get_profile()?;
        change(&mut profile)?;
        self.save_profile(&profile)?;
        tx.commit()?;
        Ok(profile)
    }

    // A sync may have changed the serving or moved the entry while a form or
    // a question was open. A deleted entry can't be saved over at all.
    fn ensure_seen(&self, seen: &DiaryEntry, message: &'static str) -> Result<()> {
        let same: Option<bool> = self
            .conn
            .query_row(
                &format!(
                    "SELECT date = ?2 AND food_id = ?3 AND meal = ?4 AND {SERVING_QTY} = ?5
                            AND gram_weight = ?6 AND {SERVING_UNIT} IS ?7
                     FROM diary_entries de WHERE id = ?1 AND deleted_at IS NULL"
                ),
                params![
                    seen.id,
                    seen.date.to_string(),
                    seen.food_id,
                    seen.meal,
                    seen.serving_qty,
                    seen.gram_weight,
                    seen.serving_unit
                ],
                |row| row.get(0),
            )
            .optional()?;
        match same {
            Some(true) => Ok(()),
            Some(false) => Err(ChangedElsewhere::because(message)),
            None => Err(anyhow::Error::msg(message)),
        }
    }

    /// Edit an entry the user has already seen. To replace a newer value,
    /// use [`Self::set_serving_and_meal`].
    pub fn edit_current_serving(
        &self,
        seen: &DiaryEntry,
        qty: f64,
        grams: f64,
        unit: Option<&str>,
        meal: &str,
    ) -> Result<()> {
        let tx = self.write_transaction()?;
        self.ensure_seen(seen, "Entry changed. Reopen the diary.")?;
        self.set_serving_and_meal(seen.id, qty, grams, unit, Some(meal))?;
        tx.commit()?;
        Ok(())
    }

    /// Delete an entry only while it is still what the question showed, or
    /// what adding it left behind. [`Self::delete_diary_entry`] always deletes.
    pub fn delete_seen_entry(&self, seen: &DiaryEntry) -> Result<()> {
        let tx = self.write_transaction()?;
        self.ensure_seen(seen, "Entry changed. Nothing deleted.")?;
        self.delete_diary_entry(seen.id)?;
        tx.commit()?;
        Ok(())
    }

    /// Insert at a visible row index. Imports can leave gaps or ties in the
    /// stored order, so every row the move renumbers is kept for undo.
    pub fn position_entry(
        &self,
        id: i64,
        source: &str,
        destination: &str,
        index: usize,
    ) -> Result<EntryMove> {
        anyhow::ensure!(!destination.trim().is_empty(), "Choose a meal");
        let tx = self.write_transaction()?;
        let rows = |meal: &str| -> Result<Vec<(i64, String, i64)>> {
            Ok(tx
                .prepare(
                    "SELECT id, meal, sort_order FROM diary_entries d
                     LEFT JOIN sync_entities s ON s.kind='entry' AND s.local_id=d.id
                     WHERE deleted_at IS NULL
                     AND date=(SELECT date FROM diary_entries WHERE id=?1) AND meal=?2
                     ORDER BY sort_order, s.wire, id",
                )?
                .query_map(params![id, meal], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?
                .collect::<rusqlite::Result<_>>()?)
        };
        let mut order = rows(source)?;
        let old_index = order
            .iter()
            .position(|row| row.0 == id)
            .ok_or_else(|| ChangedElsewhere::because("Entry is no longer in this meal"))?;
        let entry = order.remove(old_index);
        if source != destination {
            order = rows(destination)?;
        }
        order.insert(index.min(order.len()), entry);
        let mut moved = Vec::new();
        for (position, (row, meal, sort_order)) in order.into_iter().enumerate() {
            let now = (destination.to_owned(), i64::try_from(position)?);
            let was = (meal, sort_order);
            if was == now {
                continue;
            }
            // In another meal it is no longer as it was imported.
            tx.execute(
                "UPDATE diary_entries SET meal=?1, sort_order=?2,
                     import_batch_id=CASE WHEN meal=?1 THEN import_batch_id END
                 WHERE id=?3",
                params![now.0, now.1, row],
            )?;
            moved.push(MovedRow { id: row, was, now });
        }
        tx.commit()?;
        Ok(EntryMove {
            old_index,
            entry: id,
            rows: moved,
        })
    }

    /// Put a moved entry and its neighbours back, unless one of them has
    /// been moved again since.
    pub fn undo_entry_move(&self, change: &EntryMove) -> Result<()> {
        let tx = self.write_transaction()?;
        for row in &change.rows {
            let changed = tx.execute(
                "UPDATE diary_entries SET meal=?1, sort_order=?2
                 WHERE id=?3 AND meal=?4 AND sort_order=?5 AND (deleted_at IS NULL OR id<>?6)",
                params![
                    row.was.0,
                    row.was.1,
                    row.id,
                    row.now.0,
                    row.now.1,
                    change.entry
                ],
            )?;
            if changed != 1 {
                return Err(ChangedElsewhere::because("Entry moved elsewhere"));
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Update sort_order for all daily meals on a date from a given order.
    pub fn set_daily_meal_order(&self, date: NaiveDate, meals: &[String]) -> Result<MealOrder> {
        let tx = self.write_transaction()?;
        self.ensure_daily_meals(date)?;
        let before = self.daily_meal_layout(date)?;
        let day = date.to_string();
        for (position, name) in meals.iter().enumerate() {
            tx.execute(
                "UPDATE daily_meals SET sort_order = ?1 WHERE date = ?2 AND meal_name = ?3",
                params![i64::try_from(position)?, day, name],
            )?;
        }
        let now = self.get_daily_meals(date)?;
        tx.commit()?;
        Ok(MealOrder {
            date,
            was: before.names.into_iter().zip(before.positions).collect(),
            now,
        })
    }

    /// Put the meals back in their old order, unless the order or the meals
    /// have changed since.
    pub fn undo_meal_order(&self, change: &MealOrder) -> Result<()> {
        let tx = self.write_transaction()?;
        anyhow::ensure!(
            self.get_daily_meals(change.date)? == change.now,
            ChangedElsewhere::because("Meals changed. Cannot undo.")
        );
        let day = change.date.to_string();
        for (name, position) in &change.was {
            tx.execute(
                "UPDATE daily_meals SET sort_order = ?1
                 WHERE date = ?2 AND meal_name = ?3 AND sort_order <> ?1",
                params![position, day, name],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}
