//! A browser sends a save again when its reply got lost. The repeat has to get
//! the first answer instead of saving twice. While this host runs, answers are
//! kept in memory. A mark committed with each save covers a restart.
use anyhow::{Error, Result};
use nutriterm::db::Database;
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

const KEPT: Duration = Duration::from_secs(60 * 60);
/// Marks live in app_settings, which sync leaves on this device.
const MARK: &str = "web_request/";

type Answer = Arc<OnceLock<Result<Value, String>>>;

#[derive(Default)]
pub struct Repeats(Mutex<HashMap<String, (Instant, Answer)>>);

/// The same id with other contents is another save, never a repeat.
pub fn key(id: &str, method: &str, args: &Value) -> String {
    let form = json!([id, method, args]).to_string();
    format!("{:x}", Sha256::digest(form))
}

impl Repeats {
    /// Save once for all tabs. A repeat that arrives early waits for the first.
    pub fn once(&self, key: &str, save: impl FnOnce() -> Result<Value>) -> Result<Value> {
        let answers = || self.0.lock().unwrap_or_else(|e| e.into_inner());
        let answer = {
            let mut answers = answers();
            answers.retain(|_, (since, _)| since.elapsed() < KEPT);
            let new = || (Instant::now(), Answer::default());
            answers.entry(key.to_owned()).or_insert_with(new).1.clone()
        };
        let result = answer.get_or_init(|| save().map_err(|error| error.to_string()));
        if result.is_err() {
            // Nothing was saved, so the next try is a new attempt.
            let mut answers = answers();
            let known = answers.get(key);
            if known.is_some_and(|(_, known)| Arc::ptr_eq(known, &answer)) {
                answers.remove(key);
            }
        }
        result.clone().map_err(Error::msg)
    }
}

/// Let this connection mark its saves. The shared diary code opens its own
/// transactions, so TEMP triggers write the mark inside them. A mark exists
/// exactly when the save's first change was committed.
pub fn track(db: &Database) -> Result<()> {
    let tables = db
        .conn()
        .prepare(
            "SELECT name FROM pragma_table_list WHERE schema='main' AND type='table'
             AND name NOT LIKE 'sqlite!_%' ESCAPE '!'",
        )?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut sql = String::from("BEGIN; CREATE TEMP TABLE web_request(key TEXT NOT NULL);");
    let hours = KEPT.as_secs() / 3600;
    // Clear old marks on the way, but look only at those that share the first
    // digit. After a busy hour each save would read hundreds otherwise.
    let near = format!("SELECT substr(key,1,{}) FROM web_request", MARK.len() + 1);
    for table in tables {
        for (event, row) in [("INSERT", "NEW"), ("UPDATE", "NEW"), ("DELETE", "OLD")] {
            // Writing the mark must not count as another change to mark.
            let other = match table.as_str() {
                "app_settings" => format!("AND {row}.key NOT GLOB '{MARK}*'"),
                _ => String::new(),
            };
            sql += &format!(
                "CREATE TEMP TRIGGER \"web_{event}_{table}\" AFTER {event} ON main.\"{table}\"
                 WHEN EXISTS(SELECT 1 FROM web_request) {other} BEGIN
                   DELETE FROM app_settings WHERE key > ({near}) AND key < ({near}) || '~'
                     AND updated_at < strftime('%Y-%m-%dT%H:%M:%fZ','now','-{hours} hours');
                   INSERT INTO app_settings(key,value,updated_at)
                     SELECT key,'',strftime('%Y-%m-%dT%H:%M:%fZ','now') FROM web_request;
                   DELETE FROM web_request;
                 END;"
            );
        }
    }
    db.conn().execute_batch(&(sql + "COMMIT;"))?;
    Ok(())
}

/// Save once in this diary, also when another host process saved it before.
pub fn once_in_diary(
    db: &Database,
    key: &str,
    save: impl FnOnce() -> Result<Value>,
) -> Result<Value> {
    let conn = db.conn();
    let mark = format!("{MARK}{key}");
    let done = json!({"ok": true});
    let saved: Option<String> = conn
        .prepare("SELECT value FROM app_settings WHERE key=?1")?
        .query_row([&mark], |row| row.get(0))
        .optional()?;
    if let Some(answer) = saved {
        return Ok(serde_json::from_str(&answer).unwrap_or(done));
    }
    conn.execute("INSERT INTO temp.web_request VALUES (?1)", [&mark])?;
    let result = save();
    let marked = conn.execute("DELETE FROM temp.web_request", [])? == 0;
    // The save is committed by now, so nothing below may turn it into an error.
    let _ = match &result {
        Ok(answer) if marked && *answer != done => conn.execute(
            "UPDATE app_settings SET value=?2 WHERE key=?1",
            [&mark, &answer.to_string()],
        ),
        Err(_) if marked => conn.execute("DELETE FROM app_settings WHERE key=?1", [&mark]),
        _ => Ok(0),
    };
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use nutriterm::desktop;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };

    #[test]
    fn a_repeat_waits_for_the_first_and_an_error_can_be_tried_again() -> Result<()> {
        let repeats = Repeats::default();
        let count = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            let (started, waiting) = mpsc::channel();
            let (finish, hold) = mpsc::channel::<()>();
            let (repeats, count) = (&repeats, &count);
            let first = scope.spawn(move || {
                repeats.once("a", || {
                    count.fetch_add(1, Ordering::SeqCst);
                    started.send(()).unwrap();
                    hold.recv().unwrap();
                    Ok(json!(7))
                })
            });
            waiting.recv().unwrap();
            let (answered, answer) = mpsc::channel();
            scope.spawn(move || {
                let again = repeats.once("a", || {
                    count.fetch_add(1, Ordering::SeqCst);
                    Ok(json!(8))
                });
                answered.send(again.unwrap()).unwrap();
            });
            let early = answer.recv_timeout(Duration::from_millis(200));
            finish.send(()).unwrap();
            assert!(early.is_err(), "the repeat waits");
            assert_eq!(first.join().unwrap().unwrap(), 7);
            assert_eq!(answer.recv().unwrap(), 7);
        });
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(repeats.once("b", || anyhow::bail!("Diary busy")).is_err());
        assert_eq!(repeats.once("b", || Ok(json!(9)))?, 9);
        Ok(())
    }

    fn diary(dir: &std::path::Path) -> Result<Database> {
        let db = Database::open(Some(&dir.to_path_buf()))?;
        track(&db)?;
        Ok(db)
    }

    fn marks(db: &Database) -> i64 {
        db.conn()
            .query_row(
                "SELECT COUNT(*) FROM app_settings WHERE key GLOB 'web_request/*'",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }

    #[test]
    fn a_repeat_after_a_restart_gets_the_first_answer() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let db = diary(temp.path())?;
        desktop::initialize(&db)?;
        let day = "2031-04-22";
        let food = json!([{ "date": day, "meal": "Lunch", "name": "Soup", "kcal": 210 }]);
        let send = |db: &Database, id: &str, method: &str, args: &Value| {
            once_in_diary(db, &key(id, method, args), || {
                desktop::dispatch(db, method, args.clone())
            })
        };
        let entries = |db: &Database| -> i64 {
            db.conn()
                .query_row(
                    "SELECT COUNT(*) FROM diary_entries WHERE deleted_at IS NULL",
                    [],
                    |row| row.get(0),
                )
                .unwrap()
        };
        let first = send(&db, "one", "addQuickCalories", &food)?;
        let copy = json!([day, "2031-04-23"]);
        let copied = send(&db, "two", "copyDayToToday", &copy)?;
        assert_eq!(copied["count"], 1);
        assert_eq!((entries(&db), marks(&db)), (2, 2));
        drop(db);

        let db = diary(temp.path())?;
        assert_eq!(send(&db, "one", "addQuickCalories", &food)?, first);
        assert_eq!(send(&db, "two", "copyDayToToday", &copy)?, copied);
        assert_eq!(entries(&db), 2);
        // A second helping of the same soup is a save of its own.
        send(&db, "three", "addQuickCalories", &food)?;
        assert_eq!(entries(&db), 3);

        // Settings live in the same table as the marks.
        let water = json!(["water_target_ml", "2500"]);
        send(&db, "four", "setSetting", &water)?;
        assert_eq!(marks(&db), 4);
        assert_eq!(db.get_setting("water_target_ml").as_deref(), Some("2500"));

        // A refused save leaves nothing behind and can be sent again.
        let missing = json!(["999999"]);
        assert!(send(&db, "five", "deleteDiaryEntry", &missing).is_err());
        assert_eq!(marks(&db), 4);

        // Marks older than an hour go with the next saves.
        db.conn().execute(
            "UPDATE app_settings SET updated_at='2020-01-01T00:00:00Z' WHERE key GLOB 'web_request/*'",
            [],
        )?;
        let mut saves = 0;
        while db.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM app_settings WHERE updated_at='2020-01-01T00:00:00Z')",
            [],
            |row| row.get(0),
        )? {
            saves += 1;
            assert!(saves < 200, "old marks stay");
            send(&db, &saves.to_string(), "setSetting", &water)?;
        }
        assert_eq!(marks(&db), saves);
        assert_eq!(db.get_setting("water_target_ml").as_deref(), Some("2500"));
        Ok(())
    }

    fn pour(db: &Database, id: &str) -> Result<Value> {
        let args = json!(["2031-04-22", 250]);
        once_in_diary(db, &key(id, "addWater", &args), || {
            desktop::dispatch(db, "addWater", args.clone())
        })
    }

    fn water(db: &Database) -> i64 {
        db.conn()
            .query_row("SELECT SUM(amount_ml) FROM water_log", [], |row| row.get(0))
            .unwrap()
    }

    /// Another program can bring a newer version of the diary while a tab is
    /// open. The triggers know only the tables from before.
    #[test]
    fn tables_changed_by_another_program_never_stop_a_save() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let db = diary(temp.path())?;
        db.conn().execute_batch("CREATE TABLE gone(x)")?;
        let tab = diary(temp.path())?;
        pour(&tab, "one")?;
        db.conn().execute_batch(
            "CREATE TABLE later(x);
             DROP TABLE gone;
             ALTER TABLE app_settings ADD COLUMN later TEXT;
             ALTER TABLE water_log ADD COLUMN later TEXT;
             PRAGMA foreign_keys=OFF;
             CREATE TABLE copy AS SELECT * FROM daily_notes;
             DROP TABLE daily_notes;
             ALTER TABLE copy RENAME TO daily_notes;",
        )?;
        for _ in 0..2 {
            pour(&tab, "two")?;
        }
        assert_eq!((water(&tab), marks(&tab)), (500, 2));
        // The rebuilt table is marked under its old name.
        let write = |id: &str, sql: &str| {
            once_in_diary(&tab, id, || {
                tab.conn().execute(sql, [])?;
                Ok(json!({"ok": true}))
            })
        };
        let note = "INSERT INTO daily_notes(date,note) VALUES ('2031-04-22','x')";
        write("note", note)?;
        assert_eq!(marks(&tab), 3);
        // A save that touches nothing but the new table is only unmarked. The
        // next one doesn't inherit its name.
        write("later", "INSERT INTO later VALUES (1)")?;
        assert_eq!(marks(&tab), 3);
        pour(&tab, "three")?;
        assert_eq!((water(&tab), marks(&tab)), (750, 4));
        // From its next start the host marks the new table as well.
        let tab = diary(temp.path())?;
        once_in_diary(&tab, "again", || {
            tab.conn().execute("INSERT INTO later VALUES (2)", [])?;
            Ok(json!({"ok": true}))
        })?;
        assert_eq!(marks(&tab), 5);
        Ok(())
    }

    /// A mark and its save are in a backup together or not at all.
    #[test]
    fn a_restored_backup_skips_only_the_saves_it_holds() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let db = diary(temp.path())?;
        pour(&db, "one")?;
        let backup = temp.path().join("backup");
        db.backup(&backup)?;
        pour(&db, "two")?;
        assert_eq!(water(&db), 500);

        let restored = diary(&backup)?;
        assert_eq!((water(&restored), marks(&restored)), (250, 1));
        pour(&restored, "one")?;
        assert_eq!(water(&restored), 250);
        pour(&restored, "two")?;
        assert_eq!(water(&restored), 500);
        // The same amount poured anew has a new name.
        pour(&restored, "three")?;
        assert_eq!(water(&restored), 750);
        Ok(())
    }

    #[test]
    fn a_save_cut_off_before_its_commit_leaves_no_mark() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let db = diary(temp.path())?;
        let cut = once_in_diary(&db, "cut", || {
            let tx = db.conn().unchecked_transaction()?;
            let note = "INSERT INTO daily_notes(date,note) VALUES ('2031-04-22','x')";
            tx.execute(note, [])?;
            assert_eq!(marks(&db), 1);
            anyhow::bail!("Disk full")
        });
        assert!(cut.is_err());
        assert_eq!(marks(&db), 0);
        Ok(())
    }
}
