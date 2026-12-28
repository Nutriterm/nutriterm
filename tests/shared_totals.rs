//! The terminal, the CLI, the desktop and the diary itself give the
//! same totals for one day with a recipe, an unknown nutrient and fractions.

use anyhow::Result;
use nutriterm::{app::App, config::Config, db::Database, desktop};
use serde_json::{json, Value};

fn cli(folder: &std::path::Path, what: &str, day: &str) -> Result<Value> {
    let config = folder.join("probe.toml");
    std::fs::write(&config, format!("data_dir = {:?}\n", folder))?;
    let done = std::process::Command::new(env!("CARGO_BIN_EXE_nutriterm"))
        .arg("-c")
        .arg(&config)
        .args(["--json", what, "--date", day])
        .output()?;
    anyhow::ensure!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    Ok(serde_json::from_slice(&done.stdout)?)
}

#[test]
fn every_interface_gives_the_same_totals() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().to_owned();
    let db = Database::open(Some(&path))?;
    let soup = db.create_custom_food("Soup", 61.7, 3.33, 7.1, 2.05)?;
    let mystery = db.create_custom_food("Mystery", 33.3, 1.25, 4.45, 0.05)?;
    db.conn().execute(
        "DELETE FROM food_nutrients WHERE food_id=?1 AND nutrient_id=1005",
        [mystery],
    )?;
    let bread = db.create_custom_food("Bread", 251.4, 9.07, 48.35, 3.21)?;
    let stew = db.create_recipe("Stew", &[(soup, 250.0), (bread, 133.3)], 3.0)?;
    let app = App::new(Config::default(), Database::open(Some(&path))?);
    let day = app.selected_date;
    drop(app);
    let logged = [
        (soup, 133.7),
        (mystery, 87.65),
        (stew, 127.7666),
        (stew, 0.333),
        (bread, 41.05),
    ];
    for (food, grams) in logged {
        db.add_diary_entry(day, "Lunch", food, 1.0, None, grams)?;
    }
    // By hand: the recipe is the weighted mean of what went into it.
    let mean = |a: f64, b: f64| (a * 250.0 + b * 133.3) / 383.3;
    let by_hand = |soup: f64, mystery: f64, bread: f64| {
        (soup * 133.7 + mystery * 87.65 + mean(soup, bread) * 128.0996 + bread * 41.05) / 100.0
    };
    let expected = [
        ("calories", "1008", by_hand(61.7, 33.3, 251.4), 0.05),
        ("protein", "1003", by_hand(3.33, 1.25, 9.07), 0.005),
        ("carbs", "1005", by_hand(7.1, 0.0, 48.35), 0.005),
        ("fat", "1004", by_hand(2.05, 0.05, 3.21), 0.005),
    ];

    let diary = db.daily_macro_totals(day)?;
    let screen = App::new(Config::default(), Database::open(Some(&path))?).daily_totals;
    let date = day.to_string();
    let summary = cli(&path, "summary", &date)?;
    let list = cli(&path, "list", &date)?;
    let window = Database::open(Some(&path))?;
    desktop::initialize(&window)?;
    let view = desktop::dispatch(&window, "day", json!([date, date]))?;
    let desktop_total = |nutrient: &str| -> f64 {
        let rows = view["tables"]["diary_entries"].as_array().unwrap();
        rows.iter()
            .map(|r| {
                let food = r["food_id"].to_string();
                let per_100 = &view["catalog"][food.trim_matches('"')]["nutrients"][nutrient];
                per_100.as_f64().unwrap_or(0.0) * r["gram_weight"].as_f64().unwrap() / 100.0
            })
            .sum()
    };
    let mut wrong = vec![];
    for (name, nutrient, hand, rounding) in expected {
        let of = |m: [f64; 4]| {
            m[["calories", "protein", "carbs", "fat"]
                .iter()
                .position(|n| *n == name)
                .unwrap()]
        };
        let listed: f64 = list["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e[name].as_f64())
            .sum();
        let shown = [
            (
                "diary",
                of([diary.calories, diary.protein, diary.carbs, diary.fat]),
                1e-3,
            ),
            (
                "terminal",
                of([screen.calories, screen.protein, screen.carbs, screen.fat]),
                1e-3,
            ),
            ("desktop", desktop_total(nutrient), 1e-3),
            (
                "cli summary",
                summary["totals"][name].as_f64().unwrap_or(f64::NAN),
                rounding + 1e-3,
            ),
            ("cli list, added up", listed, 5.0 * rounding + 1e-3),
        ];
        println!("{name}: by hand {hand}, {shown:?}");
        for (who, value, allowed) in shown {
            if (value - hand).abs() > allowed || value.is_nan() {
                wrong.push(format!("{name} by hand {hand}, {who} {value}"));
            }
        }
    }
    let unknown = list["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["carbs"].is_null())
        .count();
    if unknown != 1 {
        wrong.push(format!("{unknown} entries with unknown carbs, not 1"));
    }
    println!("reported: {}", summary["reported_entries"]);
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
    Ok(())
}
