//! Runs the compiled program against throwaway diaries.
#![allow(dead_code)]

use nutriterm::db::Database;
use rusqlite::{types::Value as Sql, Connection, OpenFlags};
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use tempfile::TempDir;

/// The day the sample diary is about. Fixed, so nothing depends on the clock.
pub const DAY: &str = "2031-03-10";
pub const NAME: &str = "Sopa \"de ajo\", 日本 🍜";

pub struct Output {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub struct Diary {
    root: TempDir,
}

impl Diary {
    pub fn empty() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
    }

    /// A few foods in place of the bundled catalog, and one day that uses
    /// every kind of record. Building it once keeps a copy per test cheap.
    pub fn sample() -> Self {
        static SAMPLE: OnceLock<Diary> = OnceLock::new();
        let sample = SAMPLE.get_or_init(|| {
            let diary = Self::empty();
            fill(&diary.open());
            diary
        });
        sample.copy()
    }

    /// The diary's file alone, without a backup's waits for the disk.
    pub fn copy(&self) -> Self {
        let file = "diary.sqlite3";
        assert!(!self.path().join("diary.sqlite3-wal").exists());
        let copy = Self::empty();
        std::fs::create_dir(copy.path()).unwrap();
        std::fs::copy(self.path().join(file), copy.path().join(file)).unwrap();
        copy
    }

    pub fn root(&self) -> &Path {
        self.root.path()
    }

    pub fn path(&self) -> PathBuf {
        self.root().join("diary")
    }

    pub fn open(&self) -> Database {
        Database::open(Some(&self.path())).unwrap()
    }

    /// Every setting that could point at a real diary is replaced.
    pub fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_nutriterm"));
        command
            .current_dir(self.root())
            .env("HOME", self.root())
            .env("USERPROFILE", self.root()) // The same for Windows.
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_DATA_HOME")
            .env("NUTRITERM_DATA_DIR", self.path())
            // Nothing listens there, so a food download fails at once
            // instead of going online. Sync doesn't use a proxy.
            .env("ALL_PROXY", "http://127.0.0.1:9")
            .env("NUTRITERM_TEST_FOOD_FACTS", open_food_facts())
            .env_remove("NO_PROXY")
            .env_remove("no_proxy")
            .stdin(Stdio::null());
        command
    }

    pub fn run<S: AsRef<str>>(&self, args: &[S]) -> Output {
        run(self.command().args(args.iter().map(AsRef::as_ref)))
    }

    pub fn ok<S: AsRef<str>>(&self, args: &[S]) -> String {
        let out = self.run(args);
        assert_eq!(out.code, Some(0), "{}: {}", line(args), out.stderr);
        out.stdout
    }

    /// The whole of stdout is one JSON object, and stderr is silent.
    pub fn json<S: AsRef<str>>(&self, args: &[S]) -> Value {
        let mut all = vec!["--json"];
        all.extend(args.iter().map(AsRef::as_ref));
        let out = self.run(&all);
        assert_eq!(out.code, Some(0), "{}: {}", line(args), out.stderr);
        assert_eq!(out.stderr, "", "{}", line(args));
        let value: Value = serde_json::from_str(&out.stdout)
            .unwrap_or_else(|e| panic!("{}: {e}: {}", line(args), out.stdout));
        assert_eq!(value["schema_version"], 1, "{}", line(args));
        value
    }

    /// A failure exits non-zero, explains itself on stderr only and leaves
    /// the diary as it was.
    pub fn fails<S: AsRef<str>>(&self, args: &[S]) -> String {
        let before = self.records();
        let out = self.run(args);
        let line = line(args);
        assert!(
            matches!(out.code, Some(1 | 2)),
            "{line}: {:?} {}{}",
            out.code,
            out.stdout,
            out.stderr
        );
        assert_eq!(out.stdout, "", "{line}");
        assert!(!out.stderr.trim().is_empty(), "{line}");
        assert!(!out.stderr.contains("panicked"), "{line}: {}", out.stderr);
        assert_eq!(before, self.records(), "{line} failed after writing");
        out.stderr
    }

    /// Everything a person entered, including deleted rows. Catalog, search
    /// and sync bookkeeping are left out.
    pub fn records(&self) -> BTreeSet<String> {
        records(&self.path().join("diary.sqlite3"))
    }
}

/// The first line of every request for a barcode or for words.
pub static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Stands in for Open Food Facts on this computer. Returns its address.
fn open_food_facts() -> &'static str {
    static ADDRESS: OnceLock<String> = OnceLock::new();
    ADDRESS.get_or_init(|| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let Some(Ok(asked)) = lines.next() else {
                    continue;
                };
                while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
                let (status, body) = product(&asked);
                let length = body.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                );
                ASKED.lock().unwrap().push(asked);
            }
        });
        address
    })
}

fn product(asked: &str) -> (&'static str, String) {
    let label = serde_json::json!({
        "code": "4006381333931", "product_name": "Hafer Drink", "brands": ["en:sample-oats"],
        "nutrition_data_per": "100ml", "serving_quantity": 250, "serving_quantity_unit": "ml",
        "nutriments": {"energy-kcal_100g": 46, "proteins_100g": 1},
    });
    let mut unknown = label.clone();
    unknown["code"] = "96385074".into();
    unknown["nutriments"] = serde_json::json!({});
    if asked.contains("busy") {
        ("429 Too Many Requests", String::new())
    } else if asked.contains("/search?") {
        let hits = [unknown, label];
        ("200 OK", serde_json::json!({"hits": hits}).to_string())
    } else if asked.contains("04006381333931") {
        let reply = serde_json::json!({"status": 1, "code": label["code"], "product": label});
        ("200 OK", reply.to_string())
    } else if asked.contains("00000096385074") {
        let reply = serde_json::json!({"status": 1, "code": "96385074", "product": unknown});
        ("200 OK", reply.to_string())
    } else {
        ("404 Not Found", r#"{"status": 0}"#.into())
    }
}

pub fn run(command: &mut Command) -> Output {
    let out = command.output().unwrap();
    Output {
        code: out.status.code(),
        stdout: String::from_utf8(out.stdout).unwrap(),
        stderr: String::from_utf8(out.stderr).unwrap(),
    }
}

pub fn line<S: AsRef<str>>(args: &[S]) -> String {
    args.iter().map(AsRef::as_ref).collect::<Vec<_>>().join(" ")
}

pub fn records(file: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    if !file.exists() {
        return found;
    }
    let conn = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    for table in tables {
        let own = match table.as_str() {
            "foods" => "id < 0",
            "food_nutrients" | "food_portions" => "food_id < 0",
            "nutrients" | "food_categories" | "food_sources" | "activity_catalog" => continue,
            name if name.starts_with("sync_") || name.starts_with("sqlite_") => continue,
            name if name.starts_with("foods_fts") || name.starts_with("food_barcode") => continue,
            _ => "1",
        };
        let mut rows = conn
            .prepare(&format!("SELECT * FROM {table} WHERE {own}"))
            .unwrap();
        let width = rows.column_count();
        let mut rows = rows.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let cells: Vec<Sql> = (0..width).map(|i| row.get(i).unwrap()).collect();
            found.insert(format!("{table} {cells:?}"));
        }
    }
    found
}

fn fill(db: &Database) {
    use nutriterm::nutrition as n;
    let source = db
        .get_or_create_source("sr_legacy", "USDA SR Legacy", None)
        .unwrap();
    // Adding a food also writes the core nutrient names used below.
    let soup = db
        .insert_custom_food(
            NAME,
            [
                Some(52.0),
                Some(1.5),
                Some(6.0),
                Some(2.0),
                None,
                None,
                Some(0.0),
            ],
            Some(("bowl", 300.0)),
        )
        .unwrap();
    assert_eq!(soup, -1);
    for (id, name, kcal) in [
        (100_001, "Strawberries, raw", 32.0),
        (100_002, "Rice, white, raw", 365.0),
        (100_003, "Rice, white, cooked", 130.0),
    ] {
        db.conn()
            .execute(
                "INSERT INTO foods (id, description, source_id, source_food_id)
                 VALUES (?1, ?2, ?3, ?1)",
                rusqlite::params![id, name, source],
            )
            .unwrap();
        for (nutrient, amount) in [
            (n::ENERGY_KCAL, kcal),
            (n::PROTEIN, 0.7),
            (n::CARBOHYDRATE, 7.7),
            (n::TOTAL_FAT, 0.3),
        ] {
            db.conn()
                .execute(
                    "INSERT INTO food_nutrients (food_id, nutrient_id, amount) VALUES (?1, ?2, ?3)",
                    rusqlite::params![id, nutrient, amount],
                )
                .unwrap();
        }
    }
    db.rebuild_fts_index().unwrap();
    // Nothing is known about this one, so its amounts are null.
    let mystery = db.insert_custom_food("Mystery", [None; 7], None).unwrap();
    let recipe = db
        .create_recipe("Rice bowl", &[(100_003, 200.0), (soup, 100.0)], 2.0)
        .unwrap();
    assert_eq!((mystery, recipe), (-2, -3));

    let day = DAY.parse().unwrap();
    db.add_diary_entry(day, "Breakfast", soup, 1.0, Some("bowl"), 300.0)
        .unwrap();
    db.add_diary_entry(day, "Breakfast", mystery, 1.0, None, 40.0)
        .unwrap();
    db.add_diary_entry(day, "Lunch", 100_001, 1.5, Some("cup"), 228.0)
        .unwrap();
    db.add_activity(day, "Rad fahren, schnell 🚲", 310, true)
        .unwrap();
    db.log_water(day, 250).unwrap();
    db.log_water(day, 500).unwrap();
    db.log_weight(day, 81.25, Some("nach dem Frühstück"))
        .unwrap();
    db.log_body_fat(day, 20.5, None).unwrap();
    db.log_sleep(day, 7.25).unwrap();
    db.save_note(day, "Zeile 1\nZeile 2, \"zitiert\"").unwrap();
    db.add_daily_meal(day, "Second supper").unwrap();
    assert_eq!(db.save_day_as_template(day, "Übliche Woche").unwrap(), 1);
    db.set_setting("water_target_ml", "2250").unwrap();
    assert!(db.set_custom_target(n::PROTEIN, Some(90.0), None));
}
