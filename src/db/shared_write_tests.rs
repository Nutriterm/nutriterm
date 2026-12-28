//! Writes are all or nothing, never replace what the user didn't see, and
//! hold up next to a second program using the same diary.

use super::*;

const DAY: &str = "2026-02-03";

fn day() -> NaiveDate {
    DAY.parse().unwrap()
}

fn memory() -> Result<Database> {
    Database::open_in_memory()
}

/// One diary open in two programs.
fn two_programs() -> Result<(tempfile::TempDir, Database, Database)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().to_owned();
    let first = Database::open(Some(&path))?;
    let second = Database::open(Some(&path))?;
    Ok((dir, first, second))
}

fn soup(db: &Database) -> Result<i64> {
    db.create_custom_food("Soup", 100.0, 10.0, 10.0, 2.0)
}

fn changed_elsewhere<T: std::fmt::Debug>(said: &Result<T>) -> bool {
    said.as_ref().is_err_and(ChangedElsewhere::is_in)
}

/// Make one statement of a longer edit fail, as a full disk would.
fn fail(db: &Database, event: &str, when: &str) -> Result<()> {
    Ok(db.conn.execute_batch(&format!(
        "CREATE TEMP TRIGGER fail BEFORE {event} WHEN {when}
         BEGIN SELECT RAISE(ABORT, 'disk full'); END;"
    ))?)
}

#[test]
fn a_failed_new_meal_leaves_every_default_heading() -> Result<()> {
    let db = memory()?;
    let shown = db.get_daily_meals(day())?;
    fail(&db, "INSERT ON daily_meals", "NEW.meal_name = 'Dinner'")?;
    assert!(db.add_daily_meal(day(), "Tea").is_err());
    assert_eq!(db.get_daily_meals(day())?, shown);
    Ok(())
}

#[test]
fn restoring_entries_is_all_or_nothing() -> Result<()> {
    let db = memory()?;
    let food = soup(&db)?;
    let ids = [100.0, 200.0].map(|grams| {
        let id = db.add_diary_entry(day(), "Lunch", food, 1.0, None, grams);
        db.delete_diary_entry(*id.as_ref().unwrap()).unwrap();
        id.unwrap()
    });
    fail(&db, "UPDATE ON diary_entries", "NEW.gram_weight = 200")?;
    assert!(db.restore_diary_entries(&ids).is_err());
    assert_eq!(db.get_diary_entries(day())?.len(), 0);
    Ok(())
}

#[test]
fn a_failed_part_of_a_longer_write_takes_back_only_itself() -> Result<()> {
    let db = memory()?;
    let food = soup(&db)?;
    let ids = [100.0, 200.0].map(|grams| {
        let id = db.add_diary_entry(day(), "Lunch", food, 1.0, None, grams);
        db.delete_diary_entry(*id.as_ref().unwrap()).unwrap();
        id.unwrap()
    });
    fail(&db, "UPDATE ON diary_entries", "NEW.gram_weight = 200")?;
    let tx = db.write_transaction()?;
    db.save_note(day(), "Rest day")?;
    assert!(db.restore_diary_entries(&ids).is_err());
    tx.commit()?;
    assert_eq!(db.note_on(day())?.as_deref(), Some("Rest day"));
    assert_eq!(db.get_diary_entries(day())?.len(), 0);

    let tx = db.write_transaction()?;
    db.log_water(day(), 250)?;
    db.write_transaction()?.commit()?;
    drop(tx);
    assert_eq!(
        db.water_on(day())?,
        0,
        "the outer write was never committed"
    );
    Ok(())
}

#[test]
fn a_missing_template_does_not_take_the_default_with_it() -> Result<()> {
    let db = memory()?;
    let food = soup(&db)?;
    db.add_diary_entry(day(), "Lunch", food, 1.0, None, 100.0)?;
    let usual = db.save_day_as_template(day(), "Usual")?;
    let gone = db.save_day_as_template(day(), "Gone")?;
    db.set_default_day_template(Some(usual))?;
    db.delete_day_template(gone)?;
    let said = db.set_default_day_template(Some(gone));
    assert_eq!(db.default_day_template()?, Some(usual), "said {said:?}");
    Ok(())
}

#[test]
fn a_new_reading_keeps_its_note() -> Result<()> {
    let db = memory()?;
    db.log_weight(day(), 80.0, Some("After a run"))?;
    db.log_body_fat(day(), 21.0, Some("DEXA"))?;
    db.log_weight(day(), 79.5, None)?;
    db.log_body_fat(day(), 20.5, None)?;
    let note = |table: &str| -> Result<Option<String>> {
        Ok(db
            .conn
            .query_row(&format!("SELECT note FROM {table}"), [], |r| r.get(0))?)
    };
    assert_eq!(
        (note("weight_log")?, note("body_fat_log")?),
        (Some("After a run".into()), Some("DEXA".into()))
    );
    // A note is given up only on request, or together with its reading.
    db.log_weight(day(), 79.0, Some(""))?;
    db.delete_body_fat(day())?;
    db.log_body_fat(day(), 20.0, None)?;
    assert_eq!((note("weight_log")?, note("body_fat_log")?), (None, None));
    Ok(())
}

#[test]
fn a_reading_typed_over_an_imported_one_belongs_to_the_user() -> Result<()> {
    let db = memory()?;
    db.log_weight(day(), 80.0, None)?;
    db.log_body_fat(day(), 21.0, None)?;
    db.save_note(day(), "Imported")?;
    let tables = ["weight_log", "body_fat_log", "daily_notes"];
    for table in tables {
        db.conn.execute(
            &format!("UPDATE {table} SET import_source='mfp', import_batch_id='b'"),
            [],
        )?;
    }
    db.log_weight(day(), 79.5, None)?;
    db.log_body_fat(day(), 20.5, None)?;
    db.save_note(day(), "Mine now")?;
    for table in tables {
        let batch: Option<String> =
            db.conn
                .query_row(&format!("SELECT import_batch_id FROM {table}"), [], |r| {
                    r.get(0)
                })?;
        assert_eq!(batch, None, "{table}");
    }
    Ok(())
}

#[test]
fn two_programs_never_take_back_the_same_pour() -> Result<()> {
    const POURS: i32 = 300;
    let dir = tempfile::tempdir()?;
    let path = dir.path().to_owned();
    let db = Database::open(Some(&path))?;
    for _ in 0..POURS {
        db.log_water(day(), 1)?;
    }
    let drain = |db: &Database| -> Result<i32> {
        // On a slow disk, one can be ahead of the other for a long time.
        db.conn.busy_timeout(std::time::Duration::from_secs(600))?;
        let mut total = 0;
        while let Some(ml) = db.undo_last_water(day())? {
            total += ml;
        }
        Ok(total)
    };
    let taken = std::thread::scope(|scope| -> Result<i32> {
        let second = scope.spawn(|| drain(&Database::open(Some(&path))?));
        Ok(drain(&db)? + second.join().unwrap()?)
    })?;
    assert_eq!(taken, POURS);
    Ok(())
}

#[test]
fn water_changes_add_up_and_stop_at_zero() -> Result<()> {
    let (_dir, one, two) = two_programs()?;
    one.log_water(day(), 500)?;
    // Both showed 500 ml. One takes away 250, the other adds 250.
    one.change_water(day(), -250)?;
    two.change_water(day(), 250)?;
    assert_eq!(one.water_on(day())?, 500);

    let emptied = two.change_water(day(), -2000)?;
    assert_eq!(two.water_on(day())?, 0);
    assert!(!emptied.is_empty());
    let nothing = one.change_water(day(), -250)?;
    assert!(nothing.is_empty(), "{nothing:?}");
    one.undo_water_change(&emptied)?;
    assert_eq!(one.water_on(day())?, 500);
    Ok(())
}

#[test]
fn water_past_an_i32_is_not_shown_as_none() -> Result<()> {
    let db = memory()?;
    let today = Local::now().date_naive();
    for _ in 0..2 {
        db.conn.execute(
            "INSERT INTO water_log (date, amount_ml, created_at) VALUES (?1, ?2, '')",
            params![today.to_string(), i32::MAX],
        )?;
    }
    assert_eq!(db.water_on(today)?, 2 * i64::from(i32::MAX));
    assert_eq!(db.daily_water(today), i32::MAX);
    assert_eq!(db.daily_water_trend(7)?, [(today, i32::MAX)]);
    Ok(())
}

#[test]
fn a_copy_that_cannot_read_an_entry_says_so() -> Result<()> {
    let db = memory()?;
    let food = soup(&db)?;
    for grams in [100.0, 200.0] {
        db.add_diary_entry(day(), "Lunch", food, 1.0, None, grams)?;
    }
    db.conn.execute(
        "UPDATE diary_entries SET gram_weight = 'unreadable' WHERE gram_weight = 200",
        [],
    )?;
    let next = day().succ_opt().unwrap();
    let said = db.copy_day(day(), next);
    assert!(said.is_err(), "copied {said:?} of 2");
    Ok(())
}

#[test]
fn deletes_and_edits_of_a_missing_row_say_so() -> Result<()> {
    let db = memory()?;
    let food = soup(&db)?;
    let entry = db.add_diary_entry(day(), "Lunch", food, 1.0, None, 100.0)?;
    let walk = db.add_activity(day(), "Walk", 90, true)?;
    db.log_weight(day(), 80.0, None)?;
    db.log_body_fat(day(), 20.0, None)?;
    db.log_sleep(day(), 8.0)?;
    db.set_setting("theme", "dark")?;
    db.save_target(1003, Some(90.0), None)?;
    let delete = || -> Result<[bool; 7]> {
        Ok([
            db.delete_diary_entry(entry)?,
            db.delete_activity(walk)?,
            db.delete_weight(day())?,
            db.delete_body_fat(day())?,
            db.delete_sleep(day())?,
            db.delete_setting("theme")?,
            db.clear_target(1003)?,
        ])
    };
    assert_eq!(delete()?, [true; 7]);
    assert_eq!(delete()?, [false; 7], "deleted a second time");

    let mut wrong = vec![];
    for id in [entry, 4242] {
        if db.move_diary_entry(id, "Dinner").is_ok() {
            wrong.push("move_diary_entry");
        }
        if db.set_serving(id, 1.0, 10.0, None).is_ok() {
            wrong.push("set_serving");
        }
    }
    for id in [walk, 4242] {
        if db.update_activity(id, "Walk", 10, true).is_ok() {
            wrong.push("update_activity");
        }
        if db.set_activity_included(id, false).is_ok() {
            wrong.push("set_activity_included");
        }
    }
    assert!(wrong.is_empty(), "reported success: {wrong:?}");
    Ok(())
}

/// Read a value in one program, change it in another, and save over it in
/// the first: refused once, then replaced on request.
fn refused_then_replaced<T: PartialEq + std::fmt::Debug>(
    what: &str,
    read: impl Fn(&Database) -> Result<T>,
    elsewhere: impl Fn(&Database) -> Result<()>,
    save: impl Fn(&Database) -> Result<()>,
) -> Result<()> {
    let (_dir, one, two) = two_programs()?;
    let food = soup(&one)?;
    one.add_diary_entry(day(), "Lunch", food, 1.0, None, 100.0)?;
    let walk = one.add_activity(day(), "Walk", 90, true)?;
    assert_eq!(walk, 1, "the activity these tests edit");
    one.log_weight(day(), 80.0, None)?;
    one.log_body_fat(day(), 20.0, None)?;

    let shown = read(&one)?;
    elsewhere(&two)?;
    let theirs = read(&one)?;
    assert_ne!(shown, theirs, "{what}: the other change must be visible");
    let said = one.save_over(Some(&shown), &read, &save);
    assert!(changed_elsewhere(&said), "{what}: {said:?}");
    assert_eq!(read(&two)?, theirs, "{what}: the refused save changed it");

    one.save_over(None, &read, &save)?;
    let mine = read(&two)?;
    assert_ne!(mine, theirs, "{what}: replacing it did nothing");
    // What is on screen now can be saved over without a second question.
    one.save_over(Some(&mine), &read, &save)?;
    Ok(())
}

#[test]
fn a_save_never_replaces_what_the_user_did_not_see() -> Result<()> {
    refused_then_replaced(
        "note",
        |db| db.note_on(day()),
        |db| db.save_note(day(), "From the phone"),
        |db| db.save_note(day(), "Typed here"),
    )?;
    refused_then_replaced(
        "weight",
        |db| db.weight_on(day()),
        |db| db.log_weight(day(), 81.0, None),
        |db| db.log_weight(day(), 79.0, None),
    )?;
    refused_then_replaced(
        "cleared weight",
        |db| db.weight_on(day()),
        |db| db.log_weight(day(), 81.0, None),
        |db| db.delete_weight(day()).map(|_| ()),
    )?;
    refused_then_replaced(
        "body fat",
        |db| db.body_fat_on(day()),
        |db| db.log_body_fat(day(), 21.0, None),
        |db| db.log_body_fat(day(), 19.0, None),
    )?;
    refused_then_replaced(
        "sleep",
        |db| db.sleep_on(day()),
        |db| db.log_sleep(day(), 7.0),
        |db| db.log_sleep(day(), 8.0),
    )?;
    refused_then_replaced(
        "target",
        |db| db.custom_target(1003),
        |db| db.save_target(1003, Some(90.0), Some(120.0)),
        |db| db.save_target(1003, Some(100.0), None),
    )?;
    refused_then_replaced(
        "activity",
        |db| db.activities_on(day()),
        |db| db.update_activity(1, "Walk", 100, true),
        |db| db.update_activity(1, "Long walk", 90, true),
    )?;
    refused_then_replaced(
        "meal",
        |db| db.meal_revision(day(), "Lunch"),
        |db| {
            let food = db.get_diary_entries(day())?[0].food_id;
            db.add_diary_entry(day(), "Lunch", food, 1.0, None, 50.0)?;
            Ok(())
        },
        |db| db.soft_delete_meal(day(), "Lunch").map(|_| ()),
    )?;
    refused_then_replaced(
        "day",
        |db| db.day_revision(day()),
        |db| db.update_activity(1, "Walk", 100, true),
        |db| db.add_daily_meal(day(), "Tea").map(|_| ()),
    )
}

#[test]
fn a_question_about_one_meal_ignores_the_others() -> Result<()> {
    let db = memory()?;
    let food = soup(&db)?;
    db.add_diary_entry(day(), "Lunch", food, 1.0, None, 100.0)?;
    let (lunch, whole) = (db.meal_revision(day(), "Lunch")?, db.day_revision(day())?);
    db.add_diary_entry(day(), "Dinner", food, 1.0, None, 100.0)?;
    assert_eq!(db.meal_revision(day(), "Lunch")?, lunch);
    assert_ne!(db.day_revision(day())?, whole);
    // Water and notes stay when a day is cleared, so they don't count.
    let whole = db.day_revision(day())?;
    db.log_water(day(), 250)?;
    db.save_note(day(), "Rest day")?;
    assert_eq!(db.day_revision(day())?, whole);
    Ok(())
}

#[test]
fn an_entry_changed_elsewhere_is_edited_only_on_request() -> Result<()> {
    let (_dir, one, two) = two_programs()?;
    let food = soup(&one)?;
    let id = one.add_diary_entry(day(), "Lunch", food, 1.0, None, 100.0)?;
    let seen = one.diary_entry(id)?;
    two.set_serving(id, 2.0, 200.0, None)?;

    let edit = one.edit_current_serving(&seen, 3.0, 300.0, None, "Lunch");
    assert!(changed_elsewhere(&edit), "{edit:?}");
    let delete = one.delete_seen_entry(&seen);
    assert!(changed_elsewhere(&delete), "{delete:?}");
    assert_eq!(one.diary_entry(id)?.gram_weight, 200.0);

    one.set_serving_and_meal(id, 3.0, 300.0, None, Some("Dinner"))?;
    let seen = one.diary_entry(id)?;
    assert_eq!((seen.gram_weight, seen.meal.as_str()), (300.0, "Dinner"));

    // Once it is gone, asking again can't help.
    two.delete_diary_entry(id)?;
    let gone = one.edit_current_serving(&seen, 1.0, 100.0, None, "Lunch");
    assert!(gone.is_err() && !changed_elsewhere(&gone), "{gone:?}");
    Ok(())
}

#[test]
fn two_programs_can_change_different_profile_fields() -> Result<()> {
    let (_dir, one, two) = two_programs()?;
    one.update_profile(|profile| {
        profile.age = Some(40);
        Ok(())
    })?;
    two.update_profile(|profile| {
        profile.height_cm = Some(181.0);
        Ok(())
    })?;
    let saved = one.get_profile()?;
    assert_eq!((saved.age, saved.height_cm), (Some(40), Some(181.0)));

    let refused = one.update_profile(|profile| {
        profile.age = Some(41);
        anyhow::bail!("Enter a number")
    });
    assert!(refused.is_err());
    assert_eq!(one.get_profile()?.age, Some(40));
    Ok(())
}

fn stored_order(db: &Database) -> Result<Vec<(i64, String, i64)>> {
    let mut stmt = db
        .conn
        .prepare("SELECT id, meal, sort_order FROM diary_entries ORDER BY id")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[test]
fn undoing_a_move_puts_back_the_exact_positions() -> Result<()> {
    let (_dir, one, two) = two_programs()?;
    let food = soup(&one)?;
    let ids: Vec<i64> = ["Lunch", "Lunch", "Lunch", "Dinner"]
        .iter()
        .map(|meal| one.add_diary_entry(day(), meal, food, 1.0, None, 100.0))
        .collect::<Result<_>>()?;
    // Deleting the first leaves a gap, which its own undo still needs.
    one.delete_diary_entry(ids[0])?;
    let before = stored_order(&one)?;
    let moved = one.position_entry(ids[2], "Lunch", "Lunch", 0)?;
    assert_eq!((moved.old_index, moved.is_empty()), (1, false));
    one.undo_entry_move(&moved)?;
    assert_eq!(stored_order(&one)?, before);

    let moved = one.position_entry(ids[1], "Lunch", "Dinner", 0)?;
    two.move_diary_entry(ids[1], "Lunch")?;
    let theirs = stored_order(&one)?;
    let said = one.undo_entry_move(&moved);
    assert!(changed_elsewhere(&said), "{said:?}");
    assert_eq!(stored_order(&one)?, theirs);
    Ok(())
}

#[test]
fn undoing_a_meal_order_leaves_a_newer_one_alone() -> Result<()> {
    let (_dir, one, two) = two_programs()?;
    let shown = one.get_daily_meals(day())?;
    let mut reversed = shown.clone();
    reversed.reverse();
    let change = one.set_daily_meal_order(day(), &reversed)?;
    assert_eq!(one.get_daily_meals(day())?, reversed);
    one.undo_meal_order(&change)?;
    assert_eq!(one.get_daily_meals(day())?, shown);

    let change = one.set_daily_meal_order(day(), &reversed)?;
    two.add_daily_meal(day(), "Tea")?;
    let theirs = one.get_daily_meals(day())?;
    let said = one.undo_meal_order(&change);
    assert!(changed_elsewhere(&said), "{said:?}");
    assert_eq!(one.get_daily_meals(day())?, theirs);
    Ok(())
}

#[test]
fn a_busy_diary_can_be_tried_again_and_a_changed_one_cannot() -> Result<()> {
    let (_dir, one, two) = two_programs()?;
    let pour = one.change_water(day(), 250)?;
    one.conn.busy_timeout(std::time::Duration::from_millis(1))?;
    let writing = two.write_transaction()?;
    let busy = one.undo_water_change(&pour).unwrap_err();
    assert!(can_retry(&busy), "{busy:#}");
    assert!(!ChangedElsewhere::is_in(&busy));
    // The words a caller adds don't hide the reason.
    assert!(can_retry(&busy.context("Could not undo")));
    drop(writing);

    two.undo_last_water(day())?;
    let gone = one.undo_water_change(&pour).unwrap_err();
    assert!(!can_retry(&gone), "{gone:#}");
    assert!(ChangedElsewhere::is_in(&gone.context("Could not undo")));
    Ok(())
}

#[test]
fn an_unreadable_value_is_an_error_not_an_empty_one() -> Result<()> {
    let db = memory()?;
    let food = soup(&db)?;
    let today = Local::now().date_naive();
    db.add_diary_entry(today, "Lunch", food, 1.0, None, 100.0)?;
    db.add_activity(today, "Walk", 90, true)?;
    db.log_weight(today, 80.0, None)?;
    db.log_body_fat(today, 20.0, None)?;
    db.log_sleep(today, 8.0)?;
    db.save_note(today, "Rest day")?;
    db.log_water(today, 250)?;
    db.save_target(1003, Some(90.0), Some(120.0))?;
    db.conn.execute_batch(
        "UPDATE weight_log SET weight = 'bad';
         UPDATE body_fat_log SET body_fat_pct = 'bad';
         UPDATE sleep_log SET hours = 'bad';
         UPDATE daily_notes SET note = x'ff';
         UPDATE activity_entries SET kcal = 'bad';
         UPDATE nutrient_targets SET ul = 'bad';",
    )?;
    let mut hidden = vec![];
    let mut check = |what, failed: bool| {
        if !failed {
            hidden.push(what);
        }
    };
    check("weight", db.weight_on(today).is_err());
    check("last weight", db.last_weight(today).is_err());
    check("weight trend", db.weight_entries(7).is_err());
    check("body fat", db.body_fat_on(today).is_err());
    check("last body fat", db.last_body_fat(today).is_err());
    check("body fat trend", db.body_fat_entries(7).is_err());
    check("sleep", db.sleep_on(today).is_err());
    check("sleep trend", db.sleep_entries(7).is_err());
    check("note", db.note_on(today).is_err());
    check("activities", db.activities_on(today).is_err());
    check("target", db.custom_target(1003).is_err());
    db.conn
        .execute_batch("UPDATE diary_entries SET date = substr(date, 1, 8) || '99'")?;
    let month = today - chrono::Duration::days(31);
    let end = NaiveDate::from_ymd_opt(9999, 12, 31).unwrap();
    check("calendar", db.dates_with_entries(month, end).is_err());
    db.conn.execute_batch(
        "DROP TABLE water_log; DROP TABLE activity_entries; DROP TABLE app_settings;",
    )?;
    check("water", db.water_on(today).is_err());
    check("activity total", db.included_kcal_on(today).is_err());
    check("setting", db.setting("theme").is_err());
    assert!(hidden.is_empty(), "read as nothing: {hidden:?}");
    Ok(())
}

#[test]
fn a_value_that_stops_a_phones_sync_is_never_saved() -> Result<()> {
    let db = memory()?;
    let food = soup(&db)?;
    let add = |grams| db.add_diary_entry(day(), "Lunch", food, 1.0, None, grams);
    let entry = add(100_000.0)?;
    let run = db.add_activity(day(), "Run", 10_000_000, true)?;
    db.update_profile(|p| {
        p.age = Some(150);
        p.additional_activity_kcal = Some(1e6);
        Ok(())
    })?;

    let set = |change: fn(&mut UserProfile)| {
        db.update_profile(|p| {
            change(p);
            Ok(())
        })
    };
    let edited = db.set_serving(entry, 1.0, 150_000.0, None);
    let rowed = db.add_activity(day(), "Row", 20_000_000, true);
    let ran = db.update_activity(run, "Run", 20_000_000, true);
    for (value, said) in [
        ("150,000 g", add(150_000.0).err()),
        ("0.0005 g", add(0.0005).err()),
        ("edited to 150,000 g", edited.err()),
        ("20,000,000 kcal", rowed.err()),
        ("edited to 20,000,000 kcal", ran.err()),
        ("age 0", set(|p| p.age = Some(0)).err()),
        (
            "extra activity",
            set(|p| p.additional_activity_kcal = Some(2e6)).err(),
        ),
    ] {
        let said = said.map(|error| error.to_string()).unwrap_or_default();
        assert!(said.starts_with("Choose "), "{value}: {said:?}");
    }

    // One saved by an older version doesn't block the other fields.
    db.conn.execute_batch("UPDATE user_profile SET age = 0")?;
    set(|p| p.height_cm = Some(170.0))?;
    assert_eq!(db.get_profile()?.age, Some(0));
    Ok(())
}

#[test]
fn a_range_reads_the_same_rows_as_its_days() -> Result<()> {
    let db = memory()?;
    let food = soup(&db)?;
    let last = day().succ_opt().unwrap();
    let years = [1, 9999].map(|year| NaiveDate::from_ymd_opt(year, 1, 1).unwrap());
    for (date, meal, grams) in [
        (last, "Dinner", 1.0),
        (last, "Breakfast", 2.0),
        (day(), "Lunch", 3.0),
        (last, "Breakfast", 4.0),
        (years[0], "Lunch", 5.0),
        (years[1], "Lunch", 6.0),
    ] {
        db.add_diary_entry(date, meal, food, 1.0, None, grams)?;
    }
    let grams = |rows: Vec<DiaryEntry>| rows.iter().map(|e| e.gram_weight).collect::<Vec<_>>();
    let mut daily = grams(db.get_diary_entries(day())?);
    daily.extend(grams(db.get_diary_entries(last)?));
    assert_eq!(daily.len(), 4);
    assert_eq!(grams(db.diary_entries_between(day(), last)?), daily);
    let all = grams(db.diary_entries_between(years[0], years[1])?);
    assert_eq!((all.len(), all[0], all[5]), (6, 5.0, 6.0));
    assert!(db.diary_entries_between(last, day())?.is_empty());
    Ok(())
}
