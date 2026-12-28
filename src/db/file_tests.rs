//! Opening a diary next to other programs, on a disk that takes no more
//! writes, or from a file that isn't a complete diary. And copying one.

use super::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[path = "../../tests/cli_commands/locked.rs"]
pub mod locked;
use locked::set_locked;

fn day() -> NaiveDate {
    "2026-02-03".parse().unwrap()
}

/// A diary with 250 ml of water, closed again.
fn diary(dir: &Path) -> Result<PathBuf> {
    let dir = dir.join("diary");
    let db = Database::open(Some(&dir))?;
    db.log_water(day(), 250)?;
    Ok(dir)
}

fn refused(dir: &PathBuf) -> String {
    let said = Database::open(Some(dir)).map(|_| ());
    said.expect_err("opened").to_string()
}

#[test]
fn opening_and_reading_never_wait_for_another_programs_write() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = diary(root.path())?;
    let writer = Database::open(Some(&dir))?;
    let today = Local::now().date_naive();
    let food = writer.create_custom_food("Rice", 130.0, 3.0, 28.0, 0.0)?;
    writer.add_diary_entry(today, "Lunch", food, 1.0, None, 100.0)?;
    let template = writer.save_day_as_template(today, "Weekday")?;
    writer.set_default_day_template(Some(template))?;

    let held = writer.write_transaction()?;
    let started = Instant::now();
    let reader = Database::open(Some(&dir))?;
    assert_eq!(reader.daily_water(day()), 250);
    // Starting and changing the day ask for this.
    assert_eq!(reader.maybe_apply_default_template(today)?, None);
    let waited = started.elapsed();
    assert!(waited < Duration::from_secs(5), "{waited:?}");
    drop(held);
    Ok(())
}

#[test]
fn a_reader_holds_up_no_save_and_makes_none() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = diary(root.path())?;
    let db = Database::open(Some(&dir))?;
    db.conn.busy_timeout(Duration::ZERO)?;
    let reader = Database::open_reader(&dir.join(DIARY_FILENAME))?;
    let reading = reader.conn.unchecked_transaction()?;
    assert!(reader.search_foods("rice", 5).is_empty());
    let rice = db.create_custom_food("Rice", 130.0, 3.0, 28.0, 0.0)?;
    drop(reading);
    assert_eq!(reader.search_foods("rice", 5)[0].0, rice);
    let refused = reader.create_custom_food("Beans", 1.0, 1.0, 1.0, 0.0);
    assert!(refused.is_err());
    Ok(())
}

#[test]
fn the_first_commands_on_a_restored_backup_wait_for_each_other() -> Result<()> {
    let root = tempfile::tempdir()?;
    let copy = root.path().join("copy");
    Database::open(Some(&diary(root.path())?))?.backup(&copy)?;
    let first = Connection::open(copy.join(DIARY_FILENAME))?;
    first.execute_batch("BEGIN IMMEDIATE")?;
    std::thread::scope(|scope| -> Result<()> {
        let second = scope.spawn(|| Database::open(Some(&copy)).map(|db| db.daily_water(day())));
        std::thread::sleep(Duration::from_millis(300));
        first.execute_batch("COMMIT")?;
        assert_eq!(second.join().unwrap()?, 250);
        Ok(())
    })
}

#[test]
fn an_empty_or_cut_off_file_is_not_a_new_diary() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("diary");
    std::fs::create_dir(&dir)?;
    let file = dir.join(DIARY_FILENAME);
    std::fs::write(&file, "")?;
    let said = refused(&dir);
    assert!(said.contains("Empty diary file"), "{said}");
    assert_eq!(std::fs::metadata(&file)?.len(), 0);

    // What SQLite leaves of a copy that was cut off: pages, but no table.
    Connection::open(&file)?.execute_batch(
        "CREATE TABLE half (copy BLOB); INSERT INTO half VALUES (zeroblob(20000));
         DROP TABLE half;",
    )?;
    let before = std::fs::read(&file)?;
    let said = refused(&dir);
    assert!(said.contains("Empty diary file"), "{said}");
    assert!(std::fs::read(&file)? == before, "changed the file");
    Ok(())
}

#[test]
fn a_new_diary_whose_program_was_killed_at_once_still_opens() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("diary");
    std::fs::create_dir(&dir)?;
    let file = dir.join(DIARY_FILENAME);
    // What the first program had done by then.
    std::fs::write(dir.join("diary.sqlite3-new"), "")?;
    std::fs::write(&file, "")?;

    let started = Instant::now();
    Database::open(Some(&root.path().join("usual")))?;
    let usual = started.elapsed();
    let started = Instant::now();
    let db = Database::open(Some(&dir))?;
    let limit = usual * 2 + Duration::from_secs(1);
    assert!(started.elapsed() < limit, "waited");
    db.log_water(day(), 250)?;
    drop(db);
    let left: Vec<_> = std::fs::read_dir(&dir)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<std::io::Result<_>>()?;
    assert_eq!(left, [DIARY_FILENAME]);
    // From here on an empty file is one that lost its contents.
    std::fs::write(&file, "")?;
    assert!(refused(&dir).contains("Empty diary file"));
    Ok(())
}

#[test]
fn another_programs_file_is_refused_unchanged() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("diary");
    std::fs::create_dir(&dir)?;
    let file = dir.join(DIARY_FILENAME);
    Connection::open(&file)?
        .execute_batch("CREATE TABLE theirs (a); INSERT INTO theirs VALUES (1)")?;
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644))?;
        || std::fs::metadata(&file).unwrap().permissions().mode() & 0o777
    };
    let before = std::fs::read(&file)?;
    let said = refused(&dir);
    assert!(said.contains("Not a Nutriterm diary"), "{said}");
    assert!(std::fs::read(&file)? == before, "changed the file");
    #[cfg(unix)]
    assert_eq!(mode(), 0o644);
    Ok(())
}

#[test]
fn a_diary_that_cannot_be_written_can_still_be_read_and_copied() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut wrong = vec![];
    // A read-only file, a full disk (no room for a new file), and both. On
    // Windows the last name begins with `\\?\`.
    for (name, file_locked, folder_locked) in [
        ("file", true, false),
        ("folder", false, true),
        ("both", true, true),
        ("resolved", true, true),
    ] {
        let parent = root.path().join(format!("Zoë's 50% #1 {name}"));
        std::fs::create_dir(&parent)?;
        let mut dir = diary(&parent)?;
        let file = dir.join(DIARY_FILENAME);
        if name == "resolved" {
            dir = dir.canonicalize()?;
        }
        let permissions = || Ok::<_, std::io::Error>(std::fs::metadata(&file)?.permissions());
        set_locked(&file, file_locked);
        set_locked(file.parent().unwrap(), folder_locked);
        assert!(
            !folder_locked || std::fs::write(dir.join("new"), "").is_err(),
            "this account ignores permissions, so the test proves nothing"
        );
        let before = permissions()?;
        let copy = root.path().join(format!("copy-{name}"));
        let said = (|| -> Result<()> {
            let db = Database::open(Some(&dir))?;
            anyhow::ensure!(db.water_on(day())? == 250, "water not read");
            anyhow::ensure!(!Database::needs_upgrade(&dir)?, "asks to upgrade");
            anyhow::ensure!(db.log_water(day(), 1).is_err(), "said it saved");
            db.backup(&copy)?;
            drop(db);
            anyhow::ensure!(permissions()? == before, "changed the file's permissions");
            Ok(())
        })();
        set_locked(file.parent().unwrap(), false);
        set_locked(&file, false);
        if let Err(error) = said {
            wrong.push(format!("{name}: {error:#}"));
        } else {
            let copied = Database::open(Some(&copy))?;
            copied.log_water(day(), 1)?;
            assert_eq!(copied.water_on(day())?, 251);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

#[test]
fn a_failed_backup_leaves_no_folder_that_looks_like_one() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Database::open(Some(&dir.path().join("diary")))?;
    db.log_water(day(), 250)?;
    let copy = dir.path().join("copy");
    // SQLite refuses to copy during a read, after the folder was made.
    let mut read = db.conn.prepare("SELECT name FROM meals")?;
    let mut rows = read.query([])?;
    assert!(rows.next()?.is_some());
    let failed = db.backup(&copy).unwrap_err().to_string();
    assert!(failed.contains("SQL statements in progress"), "{failed}");
    drop(rows);
    let left = std::fs::read_dir(dir.path())?.count() - 1;
    let retry = db.backup(&copy).map(|_| ());
    assert!(
        left == 0 && retry.is_ok(),
        "{left} folders left, retry {retry:?}"
    );
    assert_eq!(Database::open(Some(&copy))?.water_on(day())?, 250);
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 2);

    // One that was killed leaves no diary, and isn't in the way.
    let killed = dir.path().join("unfinished-second");
    std::fs::create_dir(&killed)?;
    std::fs::write(killed.join("unfinished.sqlite3"), "half")?;
    std::fs::write(killed.join("unfinished.sqlite3-journal"), "")?;
    let second = dir.path().join("second");
    let saved = db.backup(&second)?;
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 3);
    // People read this name.
    assert_eq!(saved.to_str(), second.join(DIARY_FILENAME).to_str());
    Ok(())
}
