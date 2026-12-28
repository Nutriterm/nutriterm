use super::*;
use crate::db::Database;
use chrono::{Duration, Local};

fn populate(db: &Database) -> Result<i64> {
    let day = Local::now().date_naive() - Duration::days(1);
    let grain = db.create_custom_food("Test grain", 100.0, 2.0, 10.0, 1.0)?;
    let food = db.create_recipe("Test bowl", &[(grain, 120.0)], 1.0)?;
    // Two identical servings plus a tied sort_order in another meal.
    for meal in ["Breakfast", "Lunch", "Breakfast"] {
        db.add_diary_entry(day, meal, food, 1.0, Some("bowl"), 120.0)?;
    }
    db.add_activity(day, "Example walk", 50, true)?;
    let template = db.save_day_as_template(day, "Example")?;
    db.set_default_day_template(Some(template))?;
    Ok(template)
}

fn identities(db: &Database) -> Result<Vec<String>> {
    let mut stmt = db
        .conn
        .prepare("SELECT wire FROM sync_entities ORDER BY wire")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[test]
fn offline_backup_preserves_unsynced_rows_before_either_copy_pairs() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let source = Database::open(Some(&folder.path().join("original")))?;
    initialize(&source.conn)?;
    populate(&source)?;
    let original_ids = identities(&source)?;
    assert_eq!(original_ids.len(), 7);
    let path = folder.path().join("backup");
    source.backup(&path)?;
    let copy = Database::open(Some(&path))?;
    assert_eq!(identities(&copy)?, original_ids);
    let original = read(&source.conn)?;
    crate::sync::records::validate(&original)?;
    assert_eq!(read(&copy.conn)?, original);

    // Later logging the same activity intentionally on both copies must
    // still create distinct rows, even if SQLite assigns the same local ID.
    let today = Local::now().date_naive();
    source.add_activity(today, "Another walk", 50, true)?;
    copy.add_activity(today, "Another walk", 50, true)?;
    let mut union = read(&source.conn)?;
    union.extend(read(&copy.conn)?);
    assert_eq!(union.len(), original.len() + 2);
    Ok(())
}

#[test]
fn backup_repairs_legacy_ids_even_without_an_imported_catalog() -> Result<()> {
    let db = Database::open_in_memory()?;
    let today = Local::now().date_naive();
    db.conn.execute(
        "INSERT INTO foods (id,description) VALUES (1,'Legacy catalog row')",
        [],
    )?;
    db.add_diary_entry(today, "Lunch", 1, 1.0, Some("g"), 1.0)?;
    db.add_activity(today, "Example walk", 10, true)?;
    // Simulate an existing diary with IDs for only a subset of its rows.
    db.conn
        .execute("DELETE FROM sync_entities WHERE kind='entry'", [])?;
    let existing = identities(&db)?;
    assert_eq!(existing.len(), 1);
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("offline");
    db.backup(&path)?;
    let copy = Database::open(Some(&path))?;
    let repaired = identities(&db)?;
    assert_eq!(repaired.len(), 2);
    assert!(repaired.contains(&existing[0]));
    assert_eq!(identities(&copy)?, repaired);
    Ok(())
}

#[test]
fn opening_a_legacy_diary_backfills_once_and_respects_existing_keys() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().to_path_buf();
    let db = Database::open(Some(&path))?;
    // A previous client had some IDs from a preview, then logged more.
    db.conn
        .execute("DROP TRIGGER diary_entries_sync_identity", [])?;
    populate(&db)?;
    let before = identities(&db)?;
    assert_eq!(before.len(), 4);
    drop(db);
    let db = Database::open(Some(&path))?;
    let after = identities(&db)?;
    assert_eq!(after.len(), 7);
    assert!(before.iter().all(|key| after.contains(key)));
    drop(db);
    assert_eq!(identities(&Database::open(Some(&path))?)?, after);
    Ok(())
}

#[test]
fn defaults_converge_by_template_slot_while_manual_repeats_are_independent() -> Result<()> {
    let a = Database::open_in_memory()?;
    let b = Database::open_in_memory()?;
    initialize(&a.conn)?;
    initialize(&b.conn)?;
    let today = Local::now().date_naive();
    let template_a = populate(&a)?;
    // Force the receiving device to allocate different local IDs.
    let old = populate(&b)?;
    apply(&b.conn, &read(&b.conn)?, &Records::new())?;
    let base = read(&a.conn)?;
    apply(&b.conn, &Records::new(), &base)?;
    let template_b = b.default_day_template()?.unwrap();
    assert_ne!(template_a, template_b);
    assert_ne!(old, template_b);
    assert_eq!(read(&b.conn)?, base);

    assert_eq!(a.maybe_apply_default_template(today)?, Some(3));
    assert_eq!(b.maybe_apply_default_template(today)?, Some(3));
    let automatic = read(&a.conn)?;
    crate::sync::records::validate(&automatic)?;
    assert_eq!(read(&b.conn)?, automatic);
    assert_eq!(a.maybe_apply_default_template(today)?, None);
    assert_eq!(b.maybe_apply_default_template(today)?, None);

    a.apply_day_template(template_a, today, false)?;
    b.apply_day_template(template_b, today, false)?;
    let local = read(&a.conn)?;
    let mut merged = local.clone();
    merged.extend(read(&b.conn)?);
    crate::sync::records::validate(&merged)?;
    assert_eq!(merged.len(), automatic.len() + 6);
    apply(&a.conn, &local, &merged)?;
    assert_eq!(a.day_counts(today)?.foods, 9);
    assert_eq!(read(&a.conn)?, merged);
    Ok(())
}
