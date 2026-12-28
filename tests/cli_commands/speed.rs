//! How long a person or a script waits for a command. Prints and never fails,
//! since build machines differ. Run on an idle one with an optimized build:
//! cargo test --release --test cli_commands speed -- --ignored --nocapture
#![cfg(target_os = "linux")]
use crate::support::Diary;
use chrono::{Duration, Local};
use nutriterm::db::Database;
use rusqlite::params;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

const DAYS: i64 = 5 * 365;
const FOODS_A_DAY: i64 = 12;

/// Five years of meals from the bundled foods and 600 custom ones, about
/// 22,000 entries, with water, weight and a note each day.
fn five_years(db: &Database) {
    let conn = db.conn();
    let foods: Vec<i64> = conn
        .prepare("SELECT id FROM foods WHERE id > 0 ORDER BY id LIMIT 900")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let today = Local::now().date_naive();
    let tx = conn.unchecked_transaction().unwrap();
    let mut custom = Vec::new();
    for n in 0..600 {
        let nutrients = [
            Some(180.0),
            Some(9.0),
            Some(22.0),
            Some(5.0),
            None,
            None,
            None,
        ];
        conn.execute(
            "INSERT INTO foods (id, description, is_custom, created_at) VALUES (?1, ?2, 1, '2026-01-01T00:00:00Z')",
            params![-(n + 1), format!("Synthetic lunch {n}")],
        )
        .unwrap();
        for (id, amount) in [1008, 1003, 1005, 1004].into_iter().zip(nutrients) {
            conn.execute(
                "INSERT INTO food_nutrients (food_id, nutrient_id, amount) VALUES (?1, ?2, ?3)",
                params![-(n + 1), id, amount],
            )
            .unwrap();
        }
        custom.push(-(n + 1));
    }
    for back in 0..DAYS {
        let day = (today - Duration::days(back)).to_string();
        for slot in 0..FOODS_A_DAY {
            let n = (back * 7 + slot * 13) as usize;
            let food = if slot % 4 == 0 {
                custom[n % custom.len()]
            } else {
                foods[n % foods.len()]
            };
            let meal = ["Breakfast", "Lunch", "Dinner", "Snacks"][(slot / 3) as usize];
            conn.execute(
                "INSERT INTO diary_entries (date, meal, food_id, serving_qty, serving_unit, gram_weight, created_at, sort_order)
                 VALUES (?1, ?2, ?3, 1, 'serving', ?4, ?5, ?6)",
                params![day, meal, food, 80.0 + slot as f64, format!("{day}T12:{slot:02}:00Z"), slot],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO water_log (date, amount_ml, created_at) VALUES (?1, 750, ?1)",
            [&day],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO weight_log (date, weight) VALUES (?1, ?2)",
            params![day, 70.0 + (back % 30) as f64 / 10.0],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO daily_notes (date, note, updated_at) VALUES (?1, 'A synthetic note', ?1)",
            [&day],
        )
        .unwrap();
    }
    tx.commit().unwrap();
}

fn report(name: &str, mut took: Vec<f64>) {
    took.sort_by(f64::total_cmp);
    println!(
        "{name:<58} median {:>8.1} ms  fastest {:>8.1}  slowest {:>8.1}",
        took[took.len() / 2],
        took[0],
        took[took.len() - 1]
    );
}

fn time<T>(name: &str, runs: usize, mut work: impl FnMut() -> T) {
    let took = (0..runs)
        .map(|_| {
            let start = Instant::now();
            std::hint::black_box(work());
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    report(name, took);
}

/// Drops a file from the page cache, as after a restart. Needs no root.
fn forget(file: &Path) {
    if file.exists() {
        let status = Command::new("dd")
            .arg(format!("if={}", file.display()))
            .args(["iflag=nocache", "count=0", "status=none"])
            .status()
            .unwrap();
        assert!(status.success());
    }
}

fn commands(diary: &Diary, label: &str) {
    let program = Path::new(env!("CARGO_BIN_EXE_nutriterm"));
    let first = (Local::now().date_naive() - Duration::days(DAYS)).to_string();
    let year = (Local::now().date_naive() - Duration::days(365)).to_string();
    let sets: &[&[&str]] = &[
        &["--version"],
        &["--help"],
        &["summary"],
        &["--json", "summary"],
        &["list"],
        &["nutrients"],
        &["search", "chicken"],
        &["search", "milk"],
        &["search", "zzzz"],
        &["log", "--id=-1", "--grams", "50"],
        &["log", "strawberries raw", "--grams", "50"],
        &["water", "10"],
        &["trends", "calories", "--days", "90"],
        &["summary", "--month"],
        &["export"],
        &["export", "--from", &year],
        &["export", "--from", &first],
        &["--json", "export", "--from", &first],
        &["export", "--from", "1900-01-01"],
        &["sync", "status"],
        &["settings", "list"],
        &["info"],
        &["schema"],
    ];
    for args in sets {
        let name = format!("{label}: {}", args.join(" "));
        let once = || {
            let status = diary
                .command()
                .args(*args)
                .stdout(Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "{args:?}");
        };
        once();
        time(&name, 21, once);
        let cold = (0..5)
            .map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(150));
                forget(program);
                forget(&diary.path().join("diary.sqlite3"));
                let start = Instant::now();
                once();
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        report(&format!("{name}  (files not cached)"), cold);
    }
}

#[test]
#[ignore = "prints timings"]
fn waiting_for_a_command() {
    let diary = Diary::empty();
    time("first command ever, built-in foods included", 1, || {
        diary.ok(&["search", "strawberries"])
    });
    diary.ok(&[
        "custom-food",
        "create",
        "Synthetic soup",
        "--kcal",
        "50",
        "--protein",
        "1",
        "--carbs",
        "2",
        "--fat",
        "3",
    ]);
    commands(&diary, "empty");

    let diary = Diary::empty();
    diary.ok(&["search", "strawberries"]);
    five_years(&diary.open());
    let dir = diary.path();
    println!(
        "five years: {} entries, {} MB",
        diary
            .open()
            .conn()
            .query_row("SELECT COUNT(*) FROM diary_entries", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        std::fs::metadata(dir.join("diary.sqlite3")).unwrap().len() / 1_000_000
    );
    commands(&diary, "five years");

    // The parts of a command, inside one process.
    let db = diary.open();
    let today = Local::now().date_naive();
    time("inside: connect, no checks", 30, || {
        rusqlite::Connection::open(dir.join("diary.sqlite3")).unwrap()
    });
    time("inside: open the diary", 30, || diary.open());
    time("inside: nutrient report for one day", 30, || {
        db.nutrient_report(today).unwrap()
    });
    time("inside: entries of one day", 30, || {
        db.get_diary_entries(today).unwrap()
    });
    time("inside: entries of five years, a day at a time", 5, || {
        (0..DAYS)
            .map(|back| {
                let day = today - Duration::days(back);
                db.get_diary_entries(day).unwrap().len()
            })
            .sum::<usize>()
    });
    for query in ["chicken", "milk", "strawberries raw"] {
        time(&format!("inside: find {query:?} (query)"), 30, || {
            db.search_foods(query, 50)
        });
        time(
            &format!("inside: find {query:?} (query, history, rank)"),
            30,
            || {
                let found = db.search_foods(query, 50);
                nutriterm::search::FoodSearch::from_db(&db).rank(query, found, 10)
            },
        );
    }
    time("inside: add one entry", 30, || {
        db.add_diary_entry(today, "Lunch", -1, 1.0, None, 50.0)
            .unwrap()
    });
}
