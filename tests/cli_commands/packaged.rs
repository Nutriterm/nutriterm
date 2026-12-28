//! Packaged foods from Open Food Facts, which is answered from this process.
use super::support::{Diary, ASKED, DAY};
use serde_json::{json, Value};

/// How often these words were sent, by any test here.
fn asked(words: &str) -> usize {
    let asked = ASKED.lock().unwrap();
    asked.iter().filter(|line| line.contains(words)).count()
}

#[test]
fn a_search_goes_online_only_when_told_to() {
    let diary = Diary::sample();
    let before = diary.records();
    assert!(diary.ok(&["search", "haferdrink"]).contains("No foods"));
    diary.json(&["search", "haferdrink", "--limit", "5"]);
    assert_eq!(asked("haferdrink"), 0);

    let found = diary.ok(&["search", "Haferdrink!", "--online"]);
    assert_eq!(asked("q=haferdrink "), 1);
    for line in [
        "Top 1 result for \"Haferdrink!\":",
        "  04006381333931 Hafer Drink [Sample Oats]  (default 250 ml)",
        "Packaged foods (Open Food Facts): nutriterm log <barcode> --online --grams <weight>",
    ] {
        assert!(found.contains(line), "{line}\n{found}");
    }
    let reply = diary.json(&["search", "haferdrink two", "--online"]);
    assert_eq!(asked("haferdrink"), 2);
    assert_eq!(reply["results"], json!([]));
    assert_eq!(
        reply["packaged"],
        json!([{
            "gtin": "04006381333931", "description": "Hafer Drink", "brand": "Sample Oats",
            "source": "off", "online": true, "calories_per_100g": 46.0,
            "default_portion_g": 250.0, "default_portion_label": "250 ml",
        }])
    );
    assert_eq!(before, diary.records(), "a search saves nothing");

    let busy = diary.fails(&["search", "busy", "--online"]);
    assert!(busy.contains("Open Food Facts limits requests. Try again in a minute."));
    assert_eq!(asked("q=busy"), 1, "it doesn't try again by itself");
}

#[test]
fn a_barcode_is_logged_from_online_and_then_works_offline() {
    let diary = Diary::sample();
    let code = "4006381333931";
    let missing = diary.fails(&["log", code]);
    assert!(missing.contains("add --online"), "{missing}");
    let none = diary.fails(&["log", "036000291452", "--online"]);
    assert!(none.contains("Open Food Facts doesn't have this product."));
    let empty = diary.fails(&["log", "96385074", "--online"]);
    assert!(empty.contains("Open Food Facts has no nutrition facts for this product."));
    diary.fails(&["log", "hafer drink", "--online"]);
    assert_eq!(asked("hafer%20drink") + asked("hafer+drink"), 0);

    let log = [
        "log", code, "--online", "--qty", "2", "--meal", "Lunch", "--date", DAY,
    ];
    let logged = diary.ok(&log);
    assert!(logged.contains("Hafer Drink (Sample Oats)"), "{logged}");
    assert!(logged.contains("230 kcal"), "{logged}");
    let entry = diary.json(&["log", code, "--grams", "100", "--date", DAY]);
    assert_eq!(entry["gram_weight"], 100.0);
    assert_eq!(entry["calories"], 46.0);
    // The saved label serves both, with the serving it came with.
    let found = diary.json(&["search", "hafer"]);
    let found = found["results"].as_array().unwrap();
    assert_eq!(found.len(), 1);
    let serving = |field: &str| found[0][field].clone();
    assert_eq!(serving("default_portion_label"), Value::from("250 ml"));
    assert_eq!(serving("gtin"), Value::from("04006381333931"));
}

#[test]
fn the_library_download_fails_cleanly_and_says_how_to_get_it() {
    let diary = Diary::sample();
    let sources = diary.ok(&["sources"]);
    assert!(sources.contains("nutriterm download off"), "{sources}");
    // The folder it needs can't be made, so nothing is asked for.
    std::fs::write(diary.path().join("barcode-library"), "").unwrap();
    let failed = diary.fails(&["download", "off"]);
    let said = "Failed to download Open Food Facts. Try again.";
    assert!(failed.contains(said), "{failed}");
    let sources = diary.json(&["sources"]);
    let sources = sources["sources"].as_array().unwrap();
    assert!(sources.iter().all(|row| row["code"] != "off-library"));
    diary.ok(&["search", "rice"]);
}
