//! The first food command on a new diary sets up the built-in foods. It can
//! be stopped at any moment, and several programs can start together.
use std::process::{Child, Command, Stdio};
use std::time::Instant;

use rusqlite::{Connection, OpenFlags};
use tempfile::TempDir;

const FOODS: i64 = 13_324;

fn search(home: &TempDir) -> Command {
    program(home, &["--json", "search", "banana", "--limit", "1"])
}

fn program(home: &TempDir, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_nutriterm"));
    command
        .args(args)
        .current_dir(home.path())
        .env("HOME", home.path())
        .env("USERPROFILE", home.path()) // The same for Windows.
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_DATA_HOME")
        .env("NUTRITERM_DATA_DIR", home.path().join("diary"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn read(home: &TempDir) -> rusqlite::Result<Connection> {
    let file = home.path().join("diary/diary.sqlite3");
    let conn = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.busy_timeout(std::time::Duration::from_secs(20))?;
    Ok(conn)
}

/// Rows in every table the setup fills. One statement sees one moment.
fn filled(conn: &Connection) -> rusqlite::Result<[i64; 7]> {
    conn.query_row(
        "SELECT (SELECT COUNT(*) FROM foods), (SELECT COUNT(*) FROM food_nutrients),
                (SELECT COUNT(*) FROM food_portions), (SELECT COUNT(*) FROM nutrients),
                (SELECT COUNT(*) FROM food_categories), (SELECT COUNT(*) FROM food_sources),
                (SELECT COUNT(*) FROM foods_fts)",
        [],
        |row| {
            let mut counts = [0; 7];
            for (column, count) in counts.iter_mut().enumerate() {
                *count = row.get(column)?;
            }
            Ok(counts)
        },
    )
}

fn assert_whole(home: &TempDir, whole: [i64; 7]) {
    let conn = read(home).unwrap();
    assert_eq!(filled(&conn).unwrap(), whole);
    let check: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(check, "ok");
}

fn found_banana(out: &std::process::Output) {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let found: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(found["results"][0]["food_id"], 173_944);
}

/// A finished setup: how long it took, and what is in it.
fn finished() -> (std::time::Duration, [i64; 7]) {
    let home = tempfile::tempdir().unwrap();
    let started = Instant::now();
    found_banana(&search(&home).output().unwrap());
    let took = started.elapsed();
    let whole = filled(&read(&home).unwrap()).unwrap();
    assert_eq!((whole[0], whole[6]), (FOODS, FOODS));
    (took, whole)
}

/// Whether the foods are on their way to the disk. A new diary without them
/// is far smaller.
fn writing(home: &TempDir) -> bool {
    let log = home.path().join("diary/diary.sqlite3-wal");
    std::fs::metadata(log).is_ok_and(|file| file.len() > 4 << 20)
}

/// Kills a setup, checks what is left and lets the next command finish it.
/// Says whether it was stopped partway through writing the foods.
fn kill(whole: [i64; 7], wait: impl Fn(&TempDir, &mut Child)) -> bool {
    let home = tempfile::tempdir().unwrap();
    let mut child = search(&home).spawn().unwrap();
    wait(&home, &mut child);
    child.kill().unwrap();
    child.wait().unwrap();
    let mut partway = writing(&home);
    // Killed before its first table, a diary has nothing to count.
    if let Ok(found) = read(&home).and_then(|conn| filled(&conn)) {
        assert!(found == [0; 7] || found == whole, "{found:?}");
        partway &= found == [0; 7];
    }
    found_banana(&search(&home).output().unwrap());
    assert_whole(&home, whole);
    partway
}

#[test]
fn a_setup_killed_at_any_moment_leaves_nothing_and_the_next_one_finishes() {
    let (took, whole) = finished();
    for part in 1..=6 {
        kill(whole, |_, _| std::thread::sleep(took * part / 6));
    }
    // None of those is sure to hit the moment the foods are written.
    let partway = (0..20).any(|_| {
        kill(whole, |home, child| {
            while !writing(home) && child.try_wait().unwrap().is_none() {
                std::thread::yield_now();
            }
        })
    });
    assert!(partway, "never stopped while writing");
}

/// A new diary is empty for a moment, which must not look like a lost one.
#[test]
fn a_program_killed_in_its_first_moments_leaves_a_diary_that_opens() {
    let settings = |home: &TempDir| program(home, &["settings", "list"]);
    // The first start of a new program can take far longer than the next ones.
    let took = (0..3).map(|_| {
        let home = tempfile::tempdir().unwrap();
        let started = Instant::now();
        assert!(settings(&home).status().unwrap().success());
        started.elapsed()
    });
    let took = took.min().unwrap();
    let mut empty = 0;
    for turn in 0..400 {
        if turn >= 60 && empty > 0 {
            break;
        }
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("diary/diary.sqlite3");
        let mut child = settings(&home).spawn().unwrap();
        if turn < 60 {
            std::thread::sleep(took * turn / 60);
        } else {
            // None of those is sure to hit the moment before the first write.
            while !file.exists() && child.try_wait().unwrap().is_none() {
                std::thread::yield_now();
            }
        }
        child.kill().unwrap();
        child.wait().unwrap();
        empty += usize::from(std::fs::metadata(file).is_ok_and(|file| file.len() == 0));
        let out = settings(&home).output().unwrap();
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{error}");
    }
    assert!(empty > 0, "never stopped before its first write");
}

#[test]
fn programs_starting_together_set_up_once_and_never_show_half() {
    let (_, whole) = finished();
    let home = tempfile::tempdir().unwrap();
    let mut children: Vec<_> = (0..6).map(|_| search(&home).spawn().unwrap()).collect();
    let mut looks = [0, 0];
    while children
        .iter_mut()
        .any(|child| child.try_wait().unwrap().is_none())
    {
        if let Ok(found) = read(&home).and_then(|conn| filled(&conn)) {
            assert!(found == [0; 7] || found == whole, "{found:?}");
            looks[usize::from(found == whole)] += 1;
        }
    }
    assert!(looks[0] > 0, "never looked before it was finished");
    for child in children {
        found_banana(&child.wait_with_output().unwrap());
    }
    assert_whole(&home, whole);
}
