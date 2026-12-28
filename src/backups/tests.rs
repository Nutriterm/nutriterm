use super::*;

use crate::db::file_tests::locked::set_locked;

const PLENTY: u64 = 1 << 50;

fn day(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

fn copy(dir: &Path, today: &str) -> Result<bool> {
    copy_day(dir, day(today), |_| Ok(PLENTY), &Stop::default())
}

fn dates(dir: &Path) -> Vec<String> {
    days(dir).iter().map(ToString::to_string).collect()
}

/// A diary that stays open, as in an app, with 250 ml of water.
fn diary() -> Result<(tempfile::TempDir, PathBuf, Database)> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("diary");
    let db = Database::open(Some(&dir))?;
    db.log_water(day("2026-02-01"), 250)?;
    Ok((root, dir, db))
}

#[test]
fn a_changed_diary_gets_one_private_copy_a_day() -> Result<()> {
    let (_root, dir, db) = diary()?;
    let upgraded = dir.join("before-v2-1");
    db.backup(&upgraded)?;
    assert!(copy(&dir, "2026-02-03")?);
    // The latest edits are still in the log beside the diary.
    assert!(size(&dir) > fs::metadata(dir.join(DIARY_FILENAME))?.len());
    let water = |day: &str| -> Result<i64> {
        let found = inspect(&folder(&dir, self::day(day)))?;
        Database::open_reader(&found.file)?.water_on(self::day("2026-02-01"))
    };
    assert_eq!(water("2026-02-03")?, 250);

    // Once a day, whatever happens in it.
    db.log_water(day("2026-02-01"), 100)?;
    assert!(!copy(&dir, "2026-02-03")?);
    assert_eq!(water("2026-02-03")?, 250);
    assert!(copy(&dir, "2026-02-04")?);
    assert_eq!(water("2026-02-04")?, 350);
    // Opening the diary and changing a preference aren't worth a copy.
    drop(db);
    let db = Database::open(Some(&dir))?;
    crate::desktop::initialize(&db)?;
    db.set_setting("weight_unit_kg", "true")?;
    for quiet in ["2026-02-05", "2026-02-09"] {
        assert!(!copy(&dir, quiet)?);
    }
    db.save_note(day("2026-02-08"), "Rest")?;
    assert!(copy(&dir, "2026-02-10")?);
    assert_eq!(dates(&dir), ["2026-02-10", "2026-02-04", "2026-02-03"]);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let one = folder(&dir, day("2026-02-10"));
        for path in [dir.join(FOLDER), one.clone(), one.join(DIARY_FILENAME)] {
            let mode = fs::metadata(&path)?.permissions().mode();
            assert_eq!(mode & 0o077, 0, "{}", path.display());
        }
    }
    assert!(upgraded.join(DIARY_FILENAME).is_file());
    Ok(())
}

#[test]
fn every_kind_of_record_counts_as_a_change() -> Result<()> {
    let (_root, dir, db) = diary()?;
    // A copy also has the tables that syncing adds.
    copy(&dir, "2026-02-03")?;
    let whole = Database::open_reader(&folder(&dir, day("2026-02-03")).join(DIARY_FILENAME))?;
    let known: Vec<&str> = RECORDS
        .into_iter()
        .chain(["foods", "food_nutrients", "food_portions", "food_barcodes"])
        .chain([
            // Built in, installed again from a catalog, or about the program.
            "activity_catalog",
            "app_settings",
            "food_categories",
            "food_sources",
            "meals",
            "nutrients",
            "schema_version",
            // Kept with the records above.
            "csv_import_batches",
            "day_template_applications",
            "import_batch_history",
            "import_batches",
            "sync_diaries",
            "sync_entities",
            "sync_pairings",
            "sync_pending",
            "sync_validators",
        ])
        .collect();
    let mut tables = whole.conn().prepare(
        "SELECT name FROM sqlite_schema WHERE type='table'
         AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'foods_fts%'",
    )?;
    let tables = tables
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for table in &tables {
        assert!(
            known.contains(&table.as_str()),
            "Does {table} hold records?"
        );
    }
    for table in RECORDS {
        assert!(tables.iter().any(|name| name == table), "{table}");
    }

    let mut last = contents(db.conn())?;
    let mut changed = |what: &str| -> Result<()> {
        let now = contents(db.conn())?;
        assert_ne!(now, last, "{what}");
        last = now;
        Ok(())
    };
    let today = day("2026-02-02");
    let food = db.create_custom_food("Rice", 130.0, 3.0, 28.0, 0.0)?;
    changed("a food")?;
    db.add_diary_entry(today, "Lunch", food, 1.0, None, 100.0)?;
    changed("an entry")?;
    db.log_weight(today, 70.5, None)?;
    changed("a weight")?;
    db.conn().execute(
        "UPDATE food_nutrients SET amount=131 WHERE food_id=?1 AND amount=130",
        [food],
    )?;
    changed("a nutrient of an own food")?;
    db.conn().execute(
        "INSERT INTO food_barcodes(food_id,gtin) VALUES(?1,'00000096385074')",
        [food],
    )?;
    changed("a barcode of an own food")?;
    db.save_day_as_template(today, "Weekday")?;
    changed("a template")?;
    // A catalog can be installed again.
    db.conn()
        .execute("INSERT INTO foods(id,description) VALUES(999,'Oats')", [])?;
    assert_eq!(contents(db.conn())?, last);
    Ok(())
}

#[test]
fn a_new_diary_or_one_with_the_switch_off_gets_none() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("diary");
    assert!(!copy(&dir, "2026-02-03")?);
    assert!(!dir.exists(), "looking for a diary doesn't start one");
    let db = Database::open(Some(&dir))?;
    crate::desktop::initialize(&db)?;
    assert!(!copy(&dir, "2026-02-03")?);
    db.log_water(day("2026-02-01"), 250)?;
    db.set_setting(SETTING, "false")?;
    assert!(!copy(&dir, "2026-02-03")?);
    assert!(!dir.join(FOLDER).exists());
    db.set_setting(SETTING, "true")?;
    assert!(copy(&dir, "2026-02-03")?);
    Ok(())
}

#[test]
fn programs_that_share_a_diary_make_one_copy() -> Result<()> {
    let (_root, dir, _db) = diary()?;
    for today in ["2026-02-03", "2026-02-04", "2026-02-05"] {
        Database::open(Some(&dir))?.log_water(day("2026-02-01"), 1)?;
        let made: usize = thread::scope(|scope| {
            let all: Vec<_> = (0..6).map(|_| scope.spawn(|| copy(&dir, today))).collect();
            let made = all.into_iter().map(|one| one.join().unwrap().unwrap());
            made.filter(|made| *made).count()
        });
        assert_eq!(made, 1);
        inspect(&folder(&dir, day(today)))?;
    }
    // One of them is still copying.
    Database::open(Some(&dir))?.log_water(day("2026-02-01"), 1)?;
    let lock = File::open(dir.join(FOLDER).join(".lock"))?;
    let lock = Locked::new(lock).map_err(|_| anyhow::anyhow!("locked"))?;
    assert!(!copy(&dir, "2026-02-06")?);
    drop(lock);
    assert!(copy(&dir, "2026-02-06")?);
    assert_eq!(fs::read_dir(dir.join(FOLDER))?.count(), 5);
    Ok(())
}

#[test]
fn a_copy_holds_whole_edits_while_another_program_saves() -> Result<()> {
    let (_root, dir, db) = diary()?;
    let edit = db.write_transaction()?;
    edit.execute("UPDATE water_log SET amount_ml=1", [])?;
    let made = thread::scope(|scope| {
        let copying = scope.spawn(|| copy(&dir, "2026-02-03"));
        thread::sleep(Duration::from_millis(300));
        edit.execute("UPDATE water_log SET amount_ml=2", [])
            .unwrap();
        edit.commit().unwrap();
        copying.join().unwrap()
    })?;
    assert!(made);
    let found = inspect(&folder(&dir, day("2026-02-03")))?;
    let water = Database::open_reader(&found.file)?.water_on(day("2026-02-01"))?;
    assert!(water == 250 || water == 2, "{water}");
    Ok(())
}

#[test]
fn only_the_oldest_copies_go_and_nothing_else() -> Result<()> {
    let (_root, dir, db) = diary()?;
    let copies = dir.join(FOLDER);
    let theirs = ["2026-1-5", "2026-01-05 mine", "notes", "unfinished-mine"];
    for name in theirs {
        fs::create_dir_all(copies.join(name))?;
        fs::write(copies.join(name).join(DIARY_FILENAME), "mine")?;
    }
    fs::write(copies.join("2026-01-06"), "a file")?;
    // Killed in the middle, last week.
    let killed = copies.join("unfinished-2026-01-30");
    fs::create_dir(&killed)?;
    fs::write(killed.join(UNFINISHED), "half")?;
    fs::write(killed.join(format!("{UNFINISHED}-journal")), "")?;
    for today in 3..=9 {
        db.log_water(day("2026-02-01"), 1)?;
        assert!(copy(&dir, &format!("2026-02-0{today}"))?);
        assert!(!killed.exists());
        if today == 4 {
            // Opened in place, so it can hold entries of its own.
            Database::open(Some(&folder(&dir, day("2026-02-04"))))?;
            fs::write(folder(&dir, day("2026-02-04")).join("config.json"), "")?;
        }
    }
    let kept = ["2026-02-09", "2026-02-08", "2026-02-07", "2026-02-06"];
    assert_eq!(dates(&dir)[..4], kept);
    assert_eq!(dates(&dir)[4..], ["2026-02-05", "2026-02-04"]);
    for name in theirs {
        let text = fs::read_to_string(copies.join(name).join(DIARY_FILENAME))?;
        assert_eq!(text, "mine");
    }
    assert!(copies.join("2026-01-06").is_file());
    Ok(())
}

#[test]
fn a_wrong_clock_never_costs_the_good_copies() -> Result<()> {
    let (_root, dir, db) = diary()?;
    let on = |today: &str| -> Result<Vec<String>> {
        db.log_water(day("2026-02-01"), 1)?;
        copy(&dir, today)?;
        Ok(dates(&dir))
    };
    for today in 3..=7 {
        on(&format!("2026-02-0{today}"))?;
    }
    // A small computer without a battery for its clock.
    assert_eq!(on("1970-01-01")?.len(), 6);
    assert_eq!(on("2026-02-08")?.len(), 5);
    assert_eq!(on("2026-02-09")?.last().unwrap(), "2026-02-05");
    // One day ahead by mistake isn't kept for ever.
    on("2031-01-01")?;
    for today in 10..=15 {
        on(&format!("2026-02-{today}"))?;
    }
    let left = dates(&dir);
    assert_eq!(left.len(), 5, "{left:?}");
    assert_eq!(left[0], "2026-02-15");
    assert_eq!(left[4], "2026-02-11");
    Ok(())
}

#[test]
fn copies_never_fill_a_disk() -> Result<()> {
    const MB: u64 = 1 << 20;
    const GB: u64 = 1 << 30;
    for (size, copies, free, keep) in [
        (60 * MB, 0, 200 * GB, 5),
        (60 * MB, 300 * MB, GB, 2),
        (60 * MB, 0, 610 * MB, 1),
        (60 * MB, 0, 555 * MB, 0),
        (MB, 0, 100 * MB, 0),
        // The largest catalogs.
        (900 * MB, 0, 500 * GB, 2),
        (3 * GB, 0, 500 * GB, 1),
        (3 * GB, 0, 20 * GB, 0),
        (0, 0, GB, 0),
        (MB, 0, u64::MAX, 5),
    ] {
        assert_eq!(room(size, copies, free), keep, "{size} {copies} {free}");
    }
    let (_root, dir, db) = diary()?;
    for today in 3..=6 {
        db.log_water(day("2026-02-01"), 1)?;
        assert!(copy(&dir, &format!("2026-02-0{today}"))?);
    }
    db.log_water(day("2026-02-01"), 1)?;
    let full = |free: u64| copy_day(&dir, day("2026-02-07"), |_| Ok(free), &Stop::default());
    assert!(!full(SPARE)?);
    assert_eq!(dates(&dir).len(), 4, "the copies stay");
    assert!(free_space(&dir)? > 0);
    assert!(free_space(&dir.join("missing")).is_err());
    Ok(())
}

#[test]
fn a_folder_that_takes_no_writes_costs_nothing_but_the_copy() -> Result<()> {
    let (_root, dir, db) = diary()?;
    fs::create_dir(dir.join(FOLDER))?;
    set_locked(&dir.join(FOLDER), true);
    let refused = copy(&dir, "2026-02-03");
    set_locked(&dir.join(FOLDER), false);
    assert!(refused.is_err());
    db.log_water(day("2026-02-01"), 1)?;
    assert!(copy(&dir, "2026-02-03")?);
    Ok(())
}

#[test]
fn damage_reaches_no_good_copy() -> Result<()> {
    let (_root, dir, db) = diary()?;
    copy(&dir, "2026-02-03")?;
    // Damage in the latest copy: another one, even without a change.
    let latest = folder(&dir, day("2026-02-03")).join(DIARY_FILENAME);
    fs::write(&latest, "not a diary")?;
    assert!(copy(&dir, "2026-02-04")?);
    assert!(inspect(latest.parent().unwrap()).is_err());
    db.log_water(day("2026-02-01"), 1)?;
    drop(db);
    // Damage in the diary: the copies stay as they are.
    let file = dir.join(DIARY_FILENAME);
    let mut bytes = fs::read(&file)?;
    let half = bytes.len() / 2;
    bytes[half..].fill(0xff);
    fs::write(&file, bytes)?;
    assert!(copy(&dir, "2026-02-05").is_err());
    assert_eq!(dates(&dir), ["2026-02-04", "2026-02-03"]);
    assert_eq!(fs::read_dir(dir.join(FOLDER))?.count(), 3);
    Ok(())
}

#[test]
fn a_copy_restores_beside_the_diary() -> Result<()> {
    let (root, dir, db) = diary()?;
    copy(&dir, "2026-02-03")?;
    db.undo_last_water(day("2026-02-01"))?;
    let found = inspect(&folder(&dir, day("2026-02-03")))?;
    assert!(restore_to(&found, &dir).is_err(), "never over a diary");
    let restored = restore_to(&found, &root.path().join("January"))?;
    let copy = Database::open(Some(&restored))?;
    assert_eq!(copy.water_on(day("2026-02-01"))?, 250);
    assert_eq!(db.water_on(day("2026-02-01"))?, 0);
    let config = crate::config::load_config(Some(restored.join("restore.toml")))?;
    assert_eq!(config.data_dir.as_deref(), Some(&*restored));
    assert!(restored.join(RESTORED).is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(restored.metadata()?.permissions().mode() & 0o077, 0);
    }
    assert!(restore_to(&found, &restored).is_err());
    // Nothing half done stays behind.
    assert_eq!(fs::read_dir(root.path())?.count(), 2);
    Ok(())
}

#[test]
fn quitting_never_waits_for_a_copy() -> Result<()> {
    let (_root, dir, db) = diary()?;
    // Large enough that a copy takes a moment.
    db.conn().execute_batch(
        "CREATE TABLE filler(x);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<60000)
         INSERT INTO filler SELECT randomblob(1000) FROM n;",
    )?;
    for wait in [0, 1, 5, 20, 60] {
        let keeper = Keeper::start(dir.clone(), Duration::ZERO);
        thread::sleep(Duration::from_millis(wait));
        let started = Instant::now();
        drop(keeper);
        let took = started.elapsed();
        assert!(took < Duration::from_secs(2), "{took:?}");
        // A whole copy or none.
        for day in days(&dir) {
            inspect(&folder(&dir, day))?;
        }
        let copies = fs::read_dir(dir.join(FOLDER)).into_iter().flatten();
        for one in copies.flatten() {
            let name = one.file_name().into_string().unwrap();
            assert!(!name.starts_with("unfinished"), "{name}");
        }
    }
    // Nothing else has the diary open now, so closing it leaves one file.
    drop(db);
    assert!(!dir.join("diary.sqlite3-wal").exists());
    // Left alone, it makes the copy.
    let keeper = Keeper::start(dir.clone(), Duration::from_millis(10));
    let started = Instant::now();
    while days(&dir).is_empty() && started.elapsed() < Duration::from_secs(30) {
        thread::sleep(Duration::from_millis(20));
    }
    drop(keeper);
    assert_eq!(days(&dir).len(), 1);
    Ok(())
}
