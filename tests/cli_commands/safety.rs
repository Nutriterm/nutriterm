//! Nothing a person saved may change unless the command says so.
use crate::locked::set_locked;
use crate::support::{run, Diary, DAY};
use nutriterm::db::Database;
use serde_json::json;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

const NEXT: &str = "2031-03-11";

fn all(diary: &Diary, commands: &[Vec<String>]) {
    let running: Vec<_> = commands
        .iter()
        .map(|args| {
            diary
                .command()
                .args(args)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for (args, child) in commands.iter().zip(running) {
        let out = child.wait_with_output().unwrap();
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {error}");
    }
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

// ── What each write keeps ────────────────────────────────────────────

#[test]
fn a_new_measurement_keeps_the_days_note() {
    let diary = Diary::sample();
    diary.ok(&["weight", "80.9", "--date", DAY]);
    let kept = diary.json(&["weight", "80.7", "--date", DAY]);
    assert_eq!(kept["note"], "nach dem Frühstück");
    diary.ok(&["bodyfat", "21", "--date", DAY, "--note", "caliper"]);
    let kept = diary.json(&["bodyfat", "20.8", "--date", DAY]);
    assert_eq!(kept["note"], "caliper");

    let stored = |table: &str, value: &str| -> (f64, Option<String>) {
        diary
            .open()
            .conn()
            .query_row(
                &format!(
                    "SELECT {value}, note FROM {table} WHERE date = ?1 AND deleted_at IS NULL"
                ),
                [DAY],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
    };
    assert_eq!(
        stored("weight_log", "weight"),
        (80.7, Some("nach dem Frühstück".into()))
    );
    assert_eq!(
        stored("body_fat_log", "body_fat_pct"),
        (20.8, Some("caliper".into()))
    );
    // An explicit note replaces it, and an empty one removes it.
    diary.ok(&["weight", "80", "--date", DAY, "--note", "abends"]);
    assert_eq!(stored("weight_log", "weight").1.as_deref(), Some("abends"));
    let cleared = diary.json(&["weight", "80", "--date", DAY, "--note", ""]);
    assert_eq!(cleared["note"], json!(null));
    assert_eq!(stored("weight_log", "weight").1, None);
}

#[test]
fn delete_names_only_what_it_deleted() {
    let diary = Diary::sample();
    // Entry 2 exists. Activity 2 doesn't.
    let error = diary.fails(&["delete", "2", "--activity"]);
    assert!(
        error.contains("activity #2") || error.contains("#2"),
        "{error}"
    );
    diary.ok(&["delete", "2"]);
    // A second delete must not claim success or move the deletion time.
    diary.fails(&["delete", "2"]);
    diary.fails(&["--json", "delete", "2"]);
    diary.ok(&["delete", "1", "--activity"]);
    diary.fails(&["delete", "1", "--activity"]);
    let left = diary.json(&["list", "--date", DAY]);
    let ids: Vec<_> = left["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [1, 3]);
    assert_eq!(left["activities"], json!([]));
}

#[test]
fn day_commands_touch_only_the_named_day() {
    let diary = Diary::sample();
    diary.ok(&["day", "copy", DAY, NEXT]);
    let original = diary.json(&["list", "--date", DAY]);
    let cleared = diary.json(&["day", "clear", "--date", NEXT]);
    assert_eq!(cleared["cleared_entries"], 3);
    assert_eq!(cleared["cleared_activities"], 1);
    assert_eq!(diary.json(&["list", "--date", DAY]), original);
    // Clearing keeps what `day clear` doesn't mention.
    diary.ok(&["day", "clear", "--date", DAY]);
    let day = diary.json(&["summary", "--date", DAY]);
    assert_eq!(day["entries"], json!([]));
    assert_eq!(day["water_ml"], 750);
    assert_eq!(day["weight_kg"], 81.25);
    assert_eq!(day["note"], "Zeile 1\nZeile 2, \"zitiert\"");
}

#[test]
fn undoing_water_takes_back_the_last_glass_of_that_day() {
    let diary = Diary::sample();
    diary.ok(&["water", "300", "--date", NEXT]);
    let undone = diary.json(&["water", "--undo", "--date", DAY]);
    assert_eq!(
        (&undone["undone_ml"], &undone["total_ml"]),
        (&json!(500), &json!(250))
    );
    diary.ok(&["water", "--undo", "--date", DAY]);
    diary.fails(&["water", "--undo", "--date", DAY]);
    assert_eq!(diary.json(&["summary", "--date", NEXT])["water_ml"], 300);
}

#[test]
fn clone_previous_explains_only_an_occupied_day() {
    let diary = Diary::sample();
    diary.ok(&["day", "clone-previous", "--date", NEXT]);
    let error = diary.fails(&["day", "clone-previous", "--date", NEXT]);
    assert!(error.contains("--replace"), "{error}");
    diary.ok(&["day", "clone-previous", "--date", NEXT, "--replace"]);
    assert_eq!(
        diary.json(&["list", "--date", NEXT])["entries"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn log_names_other_foods_the_name_could_mean() {
    let diary = Diary::sample();
    for name in [
        "Lentils",
        "Lentils, red",
        "Lentils, green, canned with salt",
    ] {
        diary.ok(&[
            "custom-food",
            "create",
            name,
            "--kcal",
            "100",
            "--protein",
            "9",
            "--carbs",
            "15",
            "--fat",
            "1",
        ]);
    }
    // The food's own name, however it is written, needs no second look.
    for name in ["Lentils", "lentils", "lentils red"] {
        let text = diary.ok(&["log", name]);
        assert_eq!(text.lines().count(), 2, "{text}");
        let logged = diary.json(&["log", name]);
        assert_eq!(logged["other_matches"], json!([]), "{name}");
    }
    let logged = diary.json(&["log", "canned green lentils"]);
    assert_eq!(logged["food_name"], "Lentils, green, canned with salt");
    diary.ok(&["custom-food", "delete", "--", "-4"]);
    let text = diary.ok(&["log", "lentil"]);
    let logged = diary.json(&["log", "lentil"]);
    let others = logged["other_matches"].as_array().unwrap();
    assert_eq!(others.len(), 1, "{logged}");
    assert_ne!(others[0]["food_id"], logged["food_id"]);
    let line = format!(
        "  Other matches: #{} {}",
        others[0]["food_id"],
        others[0]["food_name"].as_str().unwrap()
    );
    assert_eq!(text.lines().nth(2), Some(&line[..]), "{text}");
}

#[test]
fn other_foods_stay_on_one_line() {
    use unicode_width::UnicodeWidthStr;
    for (ending, shown) in [
        ("", 3),
        (", cooked", 2),
        (", cooked in salted water and drained", 1),
        (" 日本日本日本日本日本日本日本日本日本日本", 1),
    ] {
        let diary = Diary::sample();
        for kind in ["Lentils, A", "Lentils, B", "Lentils, C", "Lentils, D"] {
            let name = format!("{kind}{ending}");
            let food = ["custom-food", "create", &name, "--kcal=100"];
            diary.ok(&[&food[..], &["--protein=9", "--carbs=15", "--fat=1"]].concat());
        }
        let text = diary.ok(&["log", "lentils"]);
        let line = text.lines().nth(2).unwrap();
        assert!(line.width() <= 80, "{} columns: {line}", line.width());
        assert_eq!(line.matches('#').count(), shown, "{line}");
        assert_eq!(line.contains('…'), ending.width() > 30, "{line}");

        let logged = diary.json(&["log", "lentils"]);
        let others = logged["other_matches"].as_array().unwrap();
        assert_eq!(others.len(), 3, "{logged}");
        for other in others {
            assert!(other["food_name"].as_str().unwrap().ends_with(ending));
        }
        let first = format!("  Other matches: #{} Lentils, ", others[0]["food_id"]);
        assert!(line.starts_with(&first), "{line}");
    }
}

#[test]
fn delete_says_which_record_went() {
    let diary = Diary::sample();
    let name = "Rad fahren, schnell 🚲";
    let text = diary.ok(&["delete", "1", "--activity"]);
    assert_eq!(text, format!("Deleted activity #1: {name} on {DAY}.\n"));
    let diary = Diary::sample();
    let gone = diary.json(&["delete", "1", "--activity"]);
    assert_eq!((&gone["name"], &gone["date"]), (&json!(name), &json!(DAY)));
}

#[test]
fn a_meal_with_a_comma_can_be_reordered() {
    let diary = Diary::sample();
    let name = "Fish, chips";
    diary.ok(&["meals", "add", name, "--date", NEXT]);
    let meals = |diary: &Diary| -> Vec<String> {
        serde_json::from_value(diary.json(&["meals", "list", "--date", NEXT])["meals"].clone())
            .unwrap()
    };
    let mut order = meals(&diary);
    order.reverse();
    assert_eq!(order[0], name);
    let mut args = strings(&["meals", "reorder", "--date", NEXT]);
    for meal in &order {
        args.extend(strings(&["--meal", meal]));
    }
    diary.ok(&args);
    assert_eq!(meals(&diary), order);
}

#[test]
fn adding_a_meal_twice_is_not_a_failure() {
    let diary = Diary::sample();
    for added in [true, false] {
        let result = diary.json(&["meals", "add", "Tea", "--date", NEXT]);
        assert_eq!(
            (&result["ok"], &result["added"]),
            (&json!(true), &json!(added))
        );
    }
}

#[test]
fn a_meal_is_found_whatever_the_case_or_spaces() {
    let diary = Diary::sample();
    let meals = || diary.json(&["meals", "list", "--date", DAY])["meals"].clone();
    let before = meals();
    for name in ["lunch", " Lunch ", "LUNCH"] {
        let result = diary.json(&["meals", "add", name, "--date", DAY]);
        assert_eq!(
            (&result["added"], &result["name"]),
            (&json!(false), &json!(name.trim()))
        );
    }
    diary.ok(&["meals", "rename", "Lunch", "Lunch", "--date", DAY]);
    assert_eq!(meals(), before);
    diary.fails(&["meals", "rename", "Lunch", "dinner", "--date", DAY]);

    let renamed = diary.ok(&["meals", "rename", "lunch", " Mittag ", "--date", DAY]);
    assert_eq!(renamed, "Renamed \"lunch\" to \"Mittag\" on 2031-03-10.\n");
    assert_eq!(
        meals(),
        json!(["Breakfast", "Mittag", "Dinner", "Snacks", "Second supper"])
    );
    let logged = diary.json(&["log", "--id=-1", "--meal", "MITTAG", "--date", DAY]);
    assert_eq!(logged["meal"], "Mittag");
    diary.ok(&["meals", "remove", "second SUPPER", "--date", DAY]);
    assert_eq!(meals().as_array().unwrap().len(), 4);
}

/// Neither tracker's files name the unit of a weight.
#[test]
fn imported_weights_say_their_unit_and_can_be_corrected() {
    let days = ["2031-04-01", "2031-04-02", "2031-04-03"];
    for (file, rows) in [
        (
            "weights.csv",
            "Date,Weight\n04/01/2031,75.2\n04/02/2031,75\n04/03/2031,74.8\n",
        ),
        (
            "Measurement-Summary-2031.csv",
            "Date,Weight\n2031-04-01,75.2\n2031-04-02,75\n2031-04-03,74.8\n",
        ),
    ] {
        let diary = Diary::sample();
        let folder = diary.root().join("export");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join(file), rows).unwrap();
        let folder = folder.to_str().unwrap();
        let import = |rest: &[&str]| strings(&[&["import-data", folder], rest].concat());
        let weights = || {
            let db = diary.open();
            days.map(|day| db.get_weight(day.parse().unwrap()))
        };
        // The person's own weight stays, even one the other unit would give.
        diary.ok(&["weight", "75", "--date", days[1]]);

        let pounds = "Weights read as pounds: 74.8 lb = 33.9 kg";
        let text = diary.ok(&import(&["--dry-run", "--weight-unit", "lb"]));
        assert!(text.contains(pounds), "{text}");
        assert_eq!(weights(), [None, Some(75.0), None]);
        let text = diary.ok(&import(&["--weight-unit", "lb"]));
        assert!(text.contains(pounds), "{text}");
        assert_eq!(weights(), [Some(34.11), Some(75.0), Some(33.93)]);

        let kilograms = "Weights read as kilograms: 74.8 kg";
        for mode in ["skip", "append"] {
            let text = diary.ok(&import(&["--weight-unit", "kg", "--mode", mode]));
            assert!(text.contains(kilograms), "{text}");
            assert_eq!(weights(), [Some(75.2), Some(75.0), Some(74.8)], "{mode}");
            let text = diary.ok(&import(&["--weight-unit", "lb"]));
            assert!(text.contains(pounds), "{text}");
            assert_eq!(weights(), [Some(34.11), Some(75.0), Some(33.93)]);
        }

        // A weight corrected by hand stays too.
        diary.ok(&["weight", "75.2", "--date", days[0]]);
        diary.ok(&import(&["--weight-unit", "kg"]));
        diary.ok(&import(&["--weight-unit", "lb"]));
        assert_eq!(weights(), [Some(75.2), Some(75.0), Some(33.93)]);

        // The next file is read like the last one, whatever the weight log shows.
        diary.ok(&["settings", "set", "weight_unit_kg", "true"]);
        let again = diary.json(&import(&[]));
        assert_eq!(again["weight_unit"], "lb");
        assert_eq!(again["counts"]["weight_log"], 0);
        assert_eq!(weights(), [Some(75.2), Some(75.0), Some(33.93)]);
        fs::write(Path::new(folder).join(file), LATER).unwrap();
        assert_eq!(diary.json(&import(&["--dry-run"]))["weight_unit"], "lb");
        fs::write(Path::new(folder).join(file), rows).unwrap();

        // Weights that change with the unit are counted before they do.
        let kilograms = import(&["--weight-unit", "kg", "--dry-run"]);
        assert_eq!(diary.json(&kilograms)["replaced"]["weight_log"], 1);
        let kilograms = import(&["--weight-unit", "kg"]);
        assert_eq!(diary.json(&kilograms)["replaced"]["weight_log"], 1);
        assert_eq!(weights(), [Some(75.2), Some(75.0), Some(74.8)]);
        assert_eq!(diary.json(&import(&[]))["weight_unit"], "kg");
        diary.fails(&import(&["--weight-unit", "stone"]));
    }
}

const LATER: &str = "Date,Weight\n2031-05-01,75.2\n";

/// The first file of a tracker has no earlier one to go by.
#[test]
fn a_first_weight_file_is_read_in_the_unit_of_the_diary() {
    for (kilograms, saved, unit) in [
        (false, None, "lb"),
        (true, None, "kg"),
        // A weight that is there already says more.
        (true, Some("34.11"), "lb"),
        (false, Some("75.2"), "kg"),
    ] {
        let diary = Diary::sample();
        let folder = diary.root().join("export");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("weights.csv"), LATER).unwrap();
        if kilograms {
            diary.ok(&["settings", "set", "weight_unit_kg", "true"]);
        }
        if let Some(kg) = saved {
            diary.ok(&["weight", kg, "--date", "2031-05-01"]);
        }
        let read = diary.json(&["import-data", folder.to_str().unwrap()]);
        assert_eq!(read["weight_unit"], unit, "{kilograms} {saved:?}");
    }
}

/// Nobody knows what "1 oz" of a Lose It! export weighs without its grams.
#[test]
fn an_imported_serving_without_a_weight_is_counted_and_never_weighed() {
    let diary = Diary::sample();
    let folder = diary.root().join("export");
    fs::create_dir(&folder).unwrap();
    let rows = "Date,Name,Meal,Quantity,Units,Calories\n\
        2031-04-01,Test walnuts,Breakfast,1,oz,185\n2031-04-01,Test bread,Breakfast,50,g,130\n";
    fs::write(folder.join("food-logs.csv"), rows).unwrap();
    let import = ["import-data", folder.to_str().unwrap()];
    diary.ok(&import);
    let entries = |day: &str| diary.json(&["list", "--date", day])["entries"].take();
    let first = entries("2031-04-01");
    let (walnuts, bread) = (&first[0], &first[1]);
    assert_eq!(
        (&walnuts["serving_unit"], &walnuts["calories"]),
        (&json!("1 oz"), &json!(185.0))
    );
    assert!(walnuts["gram_weight"].is_null(), "{walnuts}");
    assert_eq!(bread["gram_weight"], 50.0);

    let day = "2031-04-02";
    let why = diary.fails(&["log", "Test walnuts", "--grams", "56.7", "--date", day]);
    assert!(why.contains("has no weight. Use --qty"), "{why}");
    let logged = diary.json(&["log", "Test walnuts", "--qty", "2", "--date", day]);
    assert_eq!(logged["calories"], 370.0);
    let id = walnuts["id"].to_string();
    diary.fails(&["edit", &id, "--grams", "56.7"]);
    diary.ok(&["edit", &id, "--qty", "1.5"]);
    assert_eq!(entries("2031-04-01")[0]["calories"], 277.5);
    let food = logged["food_id"].to_string();
    let part = format!("{food}:100");
    let why = diary.fails(&["recipe", "create", "Test mix", "--ingredient", &part]);
    assert!(why.contains("has no weight"), "{why}");
    let weighed = diary.json(&["log", "Test bread", "--grams", "100", "--date", day]);
    assert_eq!(weighed["calories"], 260.0);

    let again = diary.json(&import);
    assert_eq!(again["counts"]["diary_entries"], 0);
    assert_eq!(again["counts"]["custom_foods"], 0);
}

/// The desktop keeps 40 g as a count of 40, and the terminal as 0.4 with a label.
#[test]
fn a_count_never_changes_what_the_apps_logged_by_weight() {
    let diary = Diary::sample();
    let day = "2031-04-03";
    let add = |count: f64, unit: Option<&str>| {
        let db = diary.open();
        let day = day.parse().unwrap();
        db.add_diary_entry(day, "Lunch", 100001, count, unit, 40.0)
            .unwrap()
            .to_string()
    };
    for (count, unit) in [(40.0, "g"), (0.4, "40g")] {
        let id = add(count, Some(unit));
        let why = diary.fails(&["edit", &id, "--qty", "2"]);
        assert!(why.contains("was logged by weight. Use --grams"), "{why}");
        assert_eq!(
            diary.json(&["edit", &id, "--grams", "80"])["gram_weight"],
            80.0
        );
    }
    for (count, unit, grams) in [
        (1.0, None, 80.0),
        (2.0, Some("bar"), 40.0),
        (0.4, Some("100 g"), 200.0),
    ] {
        let id = add(count, unit);
        assert_eq!(
            diary.json(&["edit", &id, "--qty", "2"])["gram_weight"],
            grams
        );
    }
}

#[test]
fn a_dry_or_cooked_food_is_never_chosen_by_itself() {
    let diary = Diary::empty();
    diary.ok(&["search", "couscous"]);
    let log = |name: &str| strings(&["log", name, "--grams", "200", "--date", "2031-04-04"]);
    for name in ["couscous", "pasta", "rice"] {
        let why = diary.fails(&log(name));
        assert!(
            why.contains("Both uncooked and cooked foods match"),
            "{why}"
        );
    }
    let named = |name: &str| diary.json(&log(name))["food_name"].take();
    assert_eq!(named("couscous dry"), "Couscous, dry");
    assert_eq!(named("couscous cooked"), "Couscous, cooked");
}

/// Lose It! leaves amounts out, and includes files with no place in a diary.
#[test]
fn a_whole_lose_it_export_imports() {
    let foods =
        "Date,Name,Icon,Meal,Quantity,Units,Calories,Deleted,Fat (g),Protein (g),Fiber (g)\n\
        04/01/2031,\"Toast, white\",Bread,Breakfast,2.0,Slices,\"1,050\",0,2,6,n/a\n\
        04/01/2031,Walnuts,Nuts,Snacks,5.0,Each,130,0,n/a,N/A,0\n\
        04/01/2031,Soup,Soup,Dinner,1.5,Cups,n/a,0,3,9,5\n";
    let weights =
        "Date,Weight,Last Updated,Deleted\n04/01/2031,75.2,2031-04-01T19:17:48+0300,false\n";
    let files = [
        ("food-logs.csv", foods),
        ("weights.csv", weights),
        (
            "custom-foods.csv",
            "Name,UniqueId,Brand,Image,Quantity,Measure,Calories,Fat (g),Fiber (g)\n\
             My bar,abc1,Home,Bar,1.0,Each,200,8,n/a\n",
        ),
        // One value fewer than the headings, with nothing to say which.
        (
            "recipes.csv",
            "Name,UniqueId,Quantity,Measure,Author,Image Name,Calories,Fat (g)\n\
             My stew,def1,4.0,Serving,,Recipe,12\nMy pie,def2,1.0,Serving,,Recipe,30\n",
        ),
        (
            "exercise-logs.csv",
            "Date,Name,Icon,Type,Quantity,Units,Calories,Deleted\n\
             04/01/2031,Walk,Walk,Exercise,30,Minutes,-200.0,0\n\
             04/01/2031,Stretching,Walk,Exercise,5,Minutes,n/a,0\n",
        ),
        (
            "daily-calorie-summary.csv",
            "Date,Food cals\n04/01/2031,1390\n",
        ),
        (
            "steps.csv",
            "Date,Value,Secondary Value\n04/01/2031,8000,0\n",
        ),
        ("Water-Intake.csv", "Date,Value\n04/01/2031,1999.99\n"),
        ("profile.csv", ""),
    ];
    let diary = Diary::sample();
    let folder = diary.root().join("export");
    fs::create_dir(&folder).unwrap();
    let write = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
    for (name, text) in files {
        write(name, text);
    }
    let import = strings(&["import-data", folder.to_str().unwrap()]);
    let preview = strings(&["import-data", folder.to_str().unwrap(), "--dry-run"]);
    let report = diary.json(&preview);
    assert_eq!(report["files_skipped"].as_array().unwrap().len(), 4);
    assert_eq!(report["warnings"].as_array().unwrap().len(), 3);

    // Every file that matters still has to be whole.
    for (name, text) in [
        ("food-logs.csv", foods.replace(",0,2,6,n/a", ",0,2,6")),
        ("food-logs.csv", foods.replace("Calories", "Energy")),
        ("food-logs.csv", foods.replace("n/a", "none")),
        (
            "custom-foods.csv",
            "Name,UniqueId,Calories\nBar,abc1\n".into(),
        ),
        ("weights.csv", weights.replace("75.2", "heavy")),
    ] {
        let (_, whole) = files.iter().find(|file| file.0 == name).unwrap();
        write(name, &text);
        let error = diary.fails(&import);
        assert!(error.contains(name), "{error}");
        write(name, whole);
    }

    for args in [&preview, &import] {
        let text = diary.ok(args);
        let skipped = "4 files skipped: Water-Intake.csv, daily-calorie-summary.csv, profile.csv, steps.csv\n";
        assert!(text.contains(skipped), "{text}");
        assert!(text.contains("3 warning(s):"), "{text}");
        assert!(text.contains("recipes.csv:3 — Skipped recipe"), "{text}");
    }
    let db = diary.open();
    let day = "2031-04-01".parse().unwrap();
    let mut eaten: Vec<_> = db
        .get_diary_entries(day)
        .unwrap()
        .into_iter()
        .map(|e| (e.food_name, e.calories, e.protein, e.fat))
        .collect();
    eaten.sort_by(|a, b| a.0.cmp(&b.0));
    let eat = |name: &str, calories, protein, fat| (name.to_owned(), calories, protein, fat);
    assert_eq!(
        eaten,
        [
            eat("Soup", None, Some(9.0), Some(3.0)),
            eat("Toast, white", Some(1050.0), Some(6.0), Some(2.0)),
            eat("Walnuts", Some(130.0), None, None),
        ]
    );
    let walks = db.daily_activities(day);
    let walks: Vec<_> = walks.iter().map(|a| (a.name.as_str(), a.kcal)).collect();
    assert_eq!(walks, [("Walk", 200)]);
    assert_eq!(db.get_weight(day), Some(34.11));

    // With no food or weights, an unknown name may be a misspelled one.
    fs::remove_file(folder.join("weights.csv")).unwrap();
    fs::rename(folder.join("food-logs.csv"), folder.join("food-log.csv")).unwrap();
    let error = diary.fails(&import);
    assert!(error.contains("unknown_file"), "{error}");
}

#[test]
fn importing_again_keeps_what_was_corrected() {
    let diary = Diary::sample();
    let folder = diary.root().join("export");
    fs::create_dir(&folder).unwrap();
    fs::write(
        folder.join("food-logs.csv"),
        "Date,Name,Meal,Quantity,Units,Calories\n\
         04/01/2031,Milk,Lunch,250,g,100\n\
         04/01/2031,Bread,Lunch,50,g,120\n",
    )
    .unwrap();
    let folder = folder.to_str().unwrap();
    let import = |rest: &[&str]| strings(&[&["import-data", folder], rest].concat());
    let first = diary.json(&import(&[]));
    assert_eq!(first["kept"]["diary_entries"], 0);
    let list = |field: &str| -> Vec<serde_json::Value> {
        let day = diary.json(&["list", "--date", "2031-04-01"]);
        let entries = day["entries"].as_array().unwrap().iter();
        entries.map(|entry| entry[field].clone()).collect()
    };
    assert_eq!(list("gram_weight"), [250.0, 50.0]);
    let again = ["--mode", "replace"];
    let text = diary.ok(&import(&again));
    assert!(!text.contains("kept"), "{text}");

    let milk = list("id")[0].to_string();
    diary.ok(&["edit", &milk, "--grams", "300"]);
    for preview in [true, false] {
        let mut args = import(&again);
        if preview {
            args.push("--dry-run".into());
        }
        let text = diary.ok(&args);
        assert!(text.contains("kept 1 corrected row\n"), "{text}");
        assert_eq!(text.matches("kept").count(), 1, "{text}");
    }
    let result = diary.json(&import(&again));
    assert_eq!(result["kept"]["diary_entries"], 1);
    assert_eq!(result["kept"]["weight_log"], 0);
    let mut grams = list("gram_weight");
    grams.sort_by(|a, b| a.as_f64().partial_cmp(&b.as_f64()).unwrap());
    assert_eq!(grams, [50.0, 300.0]);

    for id in list("id") {
        diary.ok(&["edit", &id.to_string(), "--grams", "75"]);
    }
    let text = diary.ok(&import(&again));
    assert!(text.contains("  kept 2 corrected rows\n"), "{text}");
    assert_eq!(list("gram_weight"), [75.0, 75.0]);
}

/// Earlier versions wrote each label straight into this file, so an
/// interrupted download looked like a finished one.
#[test]
fn a_partial_label_file_is_never_installed_as_the_whole_catalog() {
    let diary = Diary::sample();
    // macOS always uses this folder in the home folder, and Linux as told.
    let cache = diary.root().join("Library").join("Caches");
    let old = cache.join("nutriterm").join("dsld_labels.json");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    for left in [
        r#"[{"id":1,"fullName":"Zinc","ingredientRows":[]}]"#,
        r#"[{"id":1,"fullName":"Zi"#,
    ] {
        fs::write(&old, left).unwrap();
        let mut command = diary.command();
        command.env("XDG_CACHE_HOME", &cache);
        let out = run(command.args(["download", "dsld"]));
        assert_eq!(out.code, Some(1), "{}", out.stderr);
        assert!(out.stderr.contains("Failed to download"), "{}", out.stderr);
        assert!(!diary.open().has_source("dsld"));
        assert_eq!(fs::read_to_string(&old).unwrap(), left);
    }
}

#[test]
fn resetting_a_target_says_whether_there_was_one() {
    let diary = Diary::sample();
    for reset in [true, false] {
        let result = diary.json(&["targets", "reset", "1003"]);
        assert_eq!(
            (&result["ok"], &result["reset"]),
            (&json!(true), &json!(reset))
        );
    }
    let before = diary.records();
    let text = diary.ok(&["targets", "reset", "1003"]);
    assert!(!text.contains("Reset"), "{text}");
    assert_eq!(before, diary.records());
}

// ── Dates ────────────────────────────────────────────────────────────

#[test]
fn a_two_digit_year_is_not_the_first_century() {
    let diary = Diary::sample();
    for date in [
        "26-12-23",
        "+12026-01-01",
        "-2026-01-01",
        "0026-12-23x",
        "2026-12-23 08:00",
    ] {
        for command in [
            &["log", "--id=-1"][..],
            &["water", "250"],
            &["list"],
            &["day", "clear"],
            &["meals", "add", "Tea"],
        ] {
            let mut args = strings(command);
            args.push(format!("--date={date}"));
            let error = diary.fails(&args);
            assert!(
                error.contains(date) && error.contains("YYYY-MM-DD"),
                "{error}"
            );
        }
        diary.fails(&[
            "day".into(),
            "copy".into(),
            "--".into(),
            date.to_owned(),
            DAY.to_owned(),
        ]);
        diary.fails(&[
            "day".into(),
            "copy".into(),
            "--".into(),
            DAY.to_owned(),
            date.to_owned(),
        ]);
        diary.fails(&["export".into(), format!("--from={date}")]);
        diary.fails(&["export".into(), format!("--to={date}")]);
    }
    // Still one day, however it is padded.
    diary.ok(&["water", "5", "--date", "2031-3-9"]);
    assert_eq!(
        diary.json(&["summary", "--date", "2031-03-09"])["water_ml"],
        5
    );
}

#[test]
fn today_is_the_local_day() {
    let diary = Diary::sample();
    #[cfg(not(windows))]
    let zones = [("<+14>-14", 14 * 60), ("<-12>12", -12 * 60)];
    // Windows asks its settings, not the environment.
    #[cfg(windows)]
    let zones = {
        let asked = "[int][DateTimeOffset]::Now.Offset.TotalMinutes";
        let said = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", asked])
            .output()
            .unwrap();
        let minutes = String::from_utf8(said.stdout).unwrap();
        [("", minutes.trim().parse().unwrap())]
    };
    for (zone, minutes) in zones {
        let today = || {
            (chrono::Utc::now() + chrono::Duration::minutes(minutes))
                .date_naive()
                .to_string()
        };
        let before = today();
        let out = run(diary
            .command()
            .env("TZ", zone)
            .args(["--json", "log", "--id=-1"]));
        assert_eq!(out.code, Some(0), "{}", out.stderr);
        let saved: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
        let date = saved["date"].as_str().unwrap();
        assert!(
            [before, today()].iter().any(|day| day == date),
            "{zone}: {date}"
        );
    }
}

#[test]
fn a_date_with_a_range_is_refused() {
    let diary = Diary::sample();
    for args in [
        &["summary", "--week", "--date", DAY][..],
        &["summary", "--month", "--date", DAY],
        &["summary", "--week", "--month"],
        &["summary", "--today", "--week"],
        &["summary", "--today", "--month"],
    ] {
        diary.fails(args);
    }
    // The help says which of these two wins.
    let day = diary.json(&["summary", "--today", "--date", DAY]);
    assert_eq!(day["date"], DAY);
}

// ── Two commands at once ─────────────────────────────────────────────

#[test]
fn commands_at_the_same_time_all_count() {
    let diary = Diary::sample();
    let mut commands = Vec::new();
    for n in 0..6 {
        commands.push(strings(&["log", "--id=-1", "--date", NEXT]));
        commands.push(strings(&["water", "100", "--date", NEXT]));
        commands.push(strings(&[
            "activity",
            &format!("Run {n}"),
            "--kcal",
            "10",
            "--date",
            NEXT,
        ]));
    }
    all(&diary, &commands);
    let day = diary.json(&["summary", "--date", NEXT]);
    assert_eq!(day["food_entries"], 6);
    assert_eq!(day["water_ml"], 600);
    assert_eq!(day["activities"].as_array().unwrap().len(), 6);
    let list = diary.json(&["list", "--date", NEXT]);
    let mut order: Vec<_> = list["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["sort_order"].as_i64().unwrap())
        .collect();
    order.dedup();
    assert_eq!(order.len(), 6, "each entry has a place of its own");
}

/// A new diary, or a restored backup, turns on its write-ahead log at the
/// first command. Two commands arriving then must wait like any others.
#[test]
fn the_first_commands_at_the_same_time_all_count() {
    let sample = Diary::sample();
    for _ in 0..12 {
        let diary = Diary::empty();
        sample.open().backup(&diary.path()).unwrap();
        let commands: Vec<_> = (0..4)
            .map(|_| strings(&["water", "100", "--date", NEXT]))
            .collect();
        all(&diary, &commands);
        let day = diary.json(&["summary", "--date", NEXT]);
        assert_eq!(day["water_ml"], 400);
    }
}

#[test]
fn profile_changes_at_the_same_time_all_stay() {
    for round in 0..12 {
        let diary = Diary::sample();
        let age = (30 + round).to_string();
        all(
            &diary,
            &[
                strings(&["profile", "set", "--age", &age]),
                strings(&["profile", "set", "--height-cm", "171"]),
                strings(&["profile", "set", "--weight-goal", "-0.25"]),
                strings(&["profile", "set", "--nutrition-mode", "targets"]),
                strings(&["profile", "set", "--sex", "male"]),
                strings(&["profile", "set", "--tef"]),
            ],
        );
        let profile = diary.json(&["profile", "show"]);
        let kept = json!([
            profile["age"],
            profile["height_cm"],
            profile["weight_goal_kg_per_week"],
            profile["nutrition_mode"],
            profile["sex"],
            profile["tef_enabled"],
        ]);
        let set = json!([30 + round, 171.0, -0.25, "targets", "male", true]);
        assert_eq!(kept, set, "round {round}");
    }
}

#[test]
fn activity_changes_at_the_same_time_all_stay() {
    for round in 0..12 {
        let diary = Diary::sample();
        all(
            &diary,
            &[
                strings(&["activity-edit", "1", "--kcal", "111"]),
                strings(&["activity-edit", "1", "--name", "Bike"]),
                strings(&["activity-edit", "1", "--exclude"]),
            ],
        );
        let activity = &diary.json(&["list", "--date", DAY])["activities"][0];
        let kept = json!([activity["kcal"], activity["name"], activity["included"]]);
        assert_eq!(kept, json!([111, "Bike", false]), "round {round}");
    }
}

#[test]
fn targets_set_at_the_same_time_all_stay() {
    for _ in 0..12 {
        let diary = Diary::sample();
        all(
            &diary,
            &[
                strings(&["targets", "set", "1003", "--ul", "150"]),
                strings(&["targets", "set", "1093", "--ul", "2300"]),
                strings(&["targets", "set", "1079", "--rda", "30"]),
            ],
        );
        // Protein has one already, and water's is listed with them.
        let targets = diary.json(&["targets", "show"]);
        assert_eq!(targets["targets"].as_array().unwrap().len(), 4);
    }
}

#[test]
fn two_undos_take_back_two_glasses() {
    for _ in 0..12 {
        let diary = Diary::sample();
        all(
            &diary,
            &[
                strings(&["water", "--undo", "--date", DAY]),
                strings(&["water", "--undo", "--date", DAY]),
            ],
        );
        assert_eq!(diary.json(&["summary", "--date", DAY])["water_ml"], 0);
    }
}

#[test]
fn only_one_of_two_deletes_says_deleted() {
    for (id, kind) in [("2", &[][..]), ("1", &["--activity"])] {
        for _ in 0..8 {
            let diary = Diary::sample();
            let running: Vec<_> = (0..3)
                .map(|_| {
                    let mut delete = diary.command();
                    delete.args(["delete", id]).args(kind);
                    delete.stdout(Stdio::piped()).stderr(Stdio::piped());
                    delete.spawn().unwrap()
                })
                .collect();
            let mut codes: Vec<_> = running
                .into_iter()
                .map(|child| child.wait_with_output().unwrap().status.code())
                .collect();
            codes.sort();
            assert_eq!(codes, [Some(0), Some(1), Some(1)], "delete {id} {kind:?}");
        }
    }
}

/// Runs a command while another program is saving `change`. Holding the writer
/// gives the command time to read first, if it reads before its turn.
fn while_saving(diary: &Diary, args: &[&str], change: impl FnOnce(&Database)) -> Output {
    // A new build can take more than a second to start the first time.
    diary.ok(&["--version"]);
    let holder = diary.open();
    holder.conn().execute_batch("BEGIN IMMEDIATE").unwrap();
    change(&holder);
    let waiting = diary
        .command()
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_secs(1));
    holder.conn().execute_batch("COMMIT").unwrap();
    waiting.wait_with_output().unwrap()
}

#[test]
fn an_edit_scales_the_serving_that_is_there_when_it_saves() {
    let diary = Diary::sample();
    let out = while_saving(&diary, &["edit", "3", "--qty", "1"], |db| {
        db.set_serving(3, 2.0, 400.0, None).unwrap();
    });
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{error}");
    assert_eq!(diary.open().diary_entry(3).unwrap().gram_weight, 200.0);
}

#[test]
fn a_move_names_the_meal_that_is_there_when_it_saves() {
    let diary = Diary::sample();
    let args = ["--json", "move", "3", "--meal", "Breakfast"];
    let out = while_saving(&diary, &args, |db| {
        assert!(db.move_diary_entry(3, "Dinner").unwrap());
    });
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{error}");
    let moved: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(moved["previous_meal"], "Dinner");
    assert_eq!(moved["meal"], "Breakfast");
}

#[test]
fn an_entry_passes_the_neighbor_that_is_there_when_it_saves() {
    let diary = Diary::sample();
    let day: chrono::NaiveDate = DAY.parse().unwrap();
    let db = diary.open();
    let [a, b, c] = [10.0, 20.0, 30.0].map(|grams| {
        db.add_diary_entry(day, "Dinner", 100_001, 1.0, None, grams)
            .unwrap()
    });
    let out = while_saving(&diary, &["reorder", &a.to_string(), "--down"], |db| {
        db.swap_diary_sort_order(b, c).unwrap();
    });
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{error}");
    let mut dinner = db.get_diary_entries(day).unwrap();
    dinner.retain(|entry| entry.meal == "Dinner");
    dinner.sort_by_key(|entry| entry.sort_order);
    let order: Vec<_> = dinner.iter().map(|entry| entry.id).collect();
    assert_eq!(order, [c, a, b]);
}

#[test]
fn an_order_of_meals_needs_those_that_are_there_when_it_saves() {
    let diary = Diary::sample();
    let day = NEXT.parse().unwrap();
    let mut meals = diary.open().get_daily_meals(day).unwrap();
    meals.reverse();
    let args = ["meals", "reorder", &meals.join(","), "--date", NEXT];
    let out = while_saving(&diary, &args, |db| {
        assert!(db.add_daily_meal(day, "Tea").unwrap());
    });
    let error = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{error}");
    assert!(error.contains("Include each of the day's meals"), "{error}");
}

#[test]
fn a_command_waits_for_the_diary_then_gives_up_whole() {
    let diary = Diary::sample();
    let holder = diary.open();
    holder.conn().execute_batch("BEGIN IMMEDIATE").unwrap();
    let waiting = diary
        .command()
        .args(["water", "333", "--date", NEXT])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_secs(2));
    holder.conn().execute_batch("COMMIT").unwrap();
    let out = waiting.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(diary.json(&["summary", "--date", NEXT])["water_ml"], 333);

    // Held for longer than any client waits.
    holder.conn().execute_batch("BEGIN IMMEDIATE").unwrap();
    let started = Instant::now();
    let script = diary
        .command()
        .args(["--json", "targets", "set", "1093", "--rda", "1500"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let error = diary.fails(&["day", "clone-previous", "--date", NEXT]);
    assert!(started.elapsed() > Duration::from_secs(10));
    assert_eq!(error, "Error: Diary in use by another program.\n");
    let out = script.wait_with_output().unwrap();
    assert_eq!((out.status.code(), out.stdout.len()), (Some(1), 0));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(
        error,
        json!({"schema_version": 1, "ok": false, "error": "Diary in use by another program."})
    );
    holder.conn().execute_batch("ROLLBACK").unwrap();
}

#[test]
fn reading_does_not_wait_for_a_program_that_saves() {
    let diary = Diary::sample();
    let holder = diary.open();
    holder.conn().execute_batch("BEGIN IMMEDIATE").unwrap();
    holder.log_water(DAY.parse().unwrap(), 5000).unwrap();
    let copy = diary.root().join("copy");
    for args in [
        &["list", "--date", DAY][..],
        &["summary", "--date", DAY],
        &["summary", "--week"],
        &["trends", "weight", "--days", "7"],
        &["search", "rice"],
        &["export", "--from", DAY, "--to", DAY],
        &["profile", "show"],
        &["targets", "show"],
        &["meals", "list", "--date", DAY],
        &["info"],
        &["backup", copy.to_str().unwrap()],
    ] {
        let started = Instant::now();
        diary.ok(args);
        let took = started.elapsed();
        assert!(took < Duration::from_secs(5), "{args:?} took {took:?}");
    }
    // What isn't saved yet doesn't show.
    let day = diary.json(&["summary", "--date", DAY]);
    assert_eq!(day["water_ml"], 750);
    holder.conn().execute_batch("ROLLBACK").unwrap();
}

#[test]
fn an_interrupted_import_saves_everything_or_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let mut csv = String::from("date,meal,food,grams,calories\n");
    for n in 0..20_000 {
        csv += &format!(
            "2030-{:02}-{:02},Lunch,Soup {n},100,50\n",
            n % 12 + 1,
            n % 28 + 1
        );
    }
    fs::write(folder.path().join("diary.csv"), csv).unwrap();
    let import = |diary: &Diary| {
        let mut command = diary.command();
        command
            .arg("import-data")
            .arg(folder.path())
            .args(["--source", "csv"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    };
    let rows = |diary: &Diary| -> i64 {
        diary
            .open()
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM diary_entries WHERE date LIKE '2030-%'",
                [],
                |row| row.get(0),
            )
            .unwrap()
    };
    let whole = Diary::sample();
    let started = Instant::now();
    assert!(import(&whole).status().unwrap().success());
    let whole_time = started.elapsed();
    assert_eq!(rows(&whole), 20_000);

    // Rows reach the log beside the diary before they are committed.
    let mut stopped_while_writing = 0;
    for part in 1..10 {
        let diary = Diary::sample();
        let before = diary.records();
        let mut child = import(&diary).spawn().unwrap();
        std::thread::sleep(whole_time * part / 10);
        child.kill().unwrap();
        child.wait().unwrap();
        let log = fs::metadata(diary.path().join("diary.sqlite3-wal")).map_or(0, |f| f.len());
        let saved = rows(&diary);
        assert!(saved == 0 || saved == 20_000, "{saved} rows");
        if saved == 0 {
            assert_eq!(before, diary.records());
            stopped_while_writing += usize::from(log > 1 << 20);
        }
    }
    assert!(stopped_while_writing > 0, "never stopped while writing");
}

// ── A closed or full output ──────────────────────────────────────────

#[test]
fn a_closed_pipe_is_not_an_error() {
    let diary = Diary::sample();
    for args in [
        &["list", "--date", DAY][..],
        &["--json", "schema"],
        &["export", "--from", DAY, "--to", DAY],
        &["--json", "export", "--from", DAY, "--to", DAY],
        &["completions", "zsh"],
        &["legal"],
        &["water", "20", "--date", NEXT],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let out = run(diary.command().args(args).stdout(writer));
        assert_eq!((out.code, out.stderr.as_str()), (Some(0), ""), "{args:?}");
    }
    assert_eq!(diary.json(&["summary", "--date", NEXT])["water_ml"], 20);

    // What `| head -1` does to a long export.
    let db = diary.open();
    db.conn().execute_batch("BEGIN").unwrap();
    for _ in 0..5000 {
        db.add_diary_entry(NEXT.parse().unwrap(), "Lunch", -1, 1.0, None, 100.0)
            .unwrap();
    }
    db.conn().execute_batch("COMMIT").unwrap();
    let mut child = diary
        .command()
        .args(["export", "--from", NEXT, "--to", NEXT])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line, "date,meal,food,grams,calories,protein,carbs,fat\n");
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        (out.status.code(), out.stderr.len()),
        (Some(0), 0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_full_disk_is_an_error() {
    let diary = Diary::sample();
    for args in [
        &["list", "--date", DAY][..],
        &["--json", "schema"],
        &["export", "--from", DAY, "--to", DAY],
        &["completions", "bash"],
        &["legal"],
    ] {
        let full = fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let out = run(diary.command().args(args).stdout(full));
        assert_eq!(out.code, Some(1), "{args:?}: {}", out.stderr);
        assert!(
            out.stderr.contains("No space left"),
            "{args:?}: {}",
            out.stderr
        );
        assert!(!out.stderr.contains("panicked"), "{args:?}: {}", out.stderr);
    }
}

/// Nowhere to explain an error is no reason to crash.
#[cfg(target_os = "linux")]
#[test]
fn a_full_stderr_changes_nothing_else() {
    let diary = Diary::sample();
    let config = diary.root().join("config.toml");
    fs::write(&config, "colour = 1\n").unwrap();
    let config = config.to_str().unwrap();
    for (args, code) in [
        (&["water", "20", "--date", NEXT][..], 0),
        (&["water", "0"], 1),
        (&["--json", "water", "0"], 1),
        (&["--json", "water", "lots"], 2),
    ] {
        let full = fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let out = diary
            .command()
            .args(["--config", config])
            .args(args)
            .stderr(full)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{args:?}");
    }
    assert_eq!(diary.json(&["summary", "--date", NEXT])["water_ml"], 20);
}

// ── Exports ──────────────────────────────────────────────────────────

#[test]
fn an_export_keeps_every_character() {
    let diary = Diary::sample();
    let names = [
        "=1+2",
        "+cmd|' /C calc'!A0",
        "@SUM(A1)",
        "-3",
        "'=already marked",
        "a,b;c\td",
        "line\u{2028}two",
        "e\u{301}ß 日本",
    ];
    let db = diary.open();
    for name in names {
        let food = db.insert_custom_food(name, [Some(1.0); 7], None).unwrap();
        db.add_diary_entry(NEXT.parse().unwrap(), "Lunch", food, 1.0, None, 33.3)
            .unwrap();
    }
    let range = ["--from", NEXT, "--to", NEXT];
    let text = diary.ok(&[&["export"][..], &range].concat());
    let mut reader = csv::Reader::from_reader(text.as_bytes());
    let read: Vec<String> = reader
        .records()
        .map(|row| row.unwrap()[2].to_owned())
        .collect();
    // A spreadsheet would run the first four, and the fifth has to differ.
    let marked: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(i, name)| format!("{}{name}", if i < 5 { "'" } else { "" }))
        .collect();
    assert_eq!(read, marked);

    // Importing the file gives every name back.
    let folder = diary.root().join("export");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("diary.csv"), &text).unwrap();
    let other = Diary::empty();
    other.ok(&["import-data", folder.to_str().unwrap(), "--source", "csv"]);
    let list = other.json(&["list", "--date", NEXT]);
    let mut read: Vec<&str> = list["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["food_name"].as_str().unwrap())
        .collect();
    read.sort_unstable();
    let mut sorted = names;
    sorted.sort_unstable();
    assert_eq!(read, sorted);

    let json = diary.json(&[&["export"][..], &range].concat());
    let read: Vec<&str> = json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["food"].as_str().unwrap())
        .collect();
    assert_eq!(read, names);
}

#[test]
fn an_export_can_cover_every_date() {
    let diary = Diary::sample();
    let mut export = diary
        .command()
        .args(["export", "--from", "0001-01-01", "--to", "9999-12-31"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(20) {
        if let Some(status) = export.try_wait().unwrap() {
            assert!(status.success());
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    export.kill().unwrap();
    export.wait().unwrap();
    panic!("three entries took more than 20 seconds");
}

// ── Settings and diaries that can't be used ──────────────────────────

#[test]
fn an_unset_setting_is_null_in_json_and_a_failure_in_text() {
    let diary = Diary::sample();
    let unset = diary.json(&["settings", "get", "nonesuch"]);
    assert_eq!(
        unset,
        json!({"schema_version": 1, "key": "nonesuch", "value": null})
    );
    assert_eq!(diary.fails(&["settings", "get", "nonesuch"]), "(unset)\n");
}

/// The terminal app keeps the text of an unsaved note among the settings, and
/// the browser version a mark for each save.
#[test]
fn what_the_apps_keep_for_themselves_is_not_listed_as_a_setting() {
    let diary = Diary::sample();
    let list = || {
        let args = ["settings", "list"];
        (diary.json(&args)["settings"].clone(), diary.ok(&args))
    };
    let before = list();
    assert_eq!(before.0["water_target_ml"], "2250");
    assert!(before.1.contains("water_target_ml"), "{}", before.1);

    let own = [
        (format!("note_draft/{DAY}"), "Private words"),
        ("web_request/5f2d".to_owned(), "1"),
    ];
    for (key, value) in &own {
        diary.open().set_setting(key, value).unwrap();
        let kept = diary.json(&["settings", "get", key]);
        assert_eq!(kept["value"], *value);
    }
    assert_eq!(list(), before);

    // With nothing else to list, there are no settings.
    for name in before.0.as_object().unwrap().keys() {
        diary.ok(&["settings", "delete", name]);
    }
    assert_eq!(list(), (json!({}), "(no settings)\n".to_owned()));
}

#[test]
fn deleting_an_unset_setting_says_so() {
    let diary = Diary::sample();
    let absent = diary.json(&["settings", "delete", "nonesuch"]);
    assert_eq!(
        (&absent["ok"], &absent["deleted"]),
        (&json!(true), &json!(false))
    );
    assert!(!diary
        .ok(&["settings", "delete", "nonesuch"])
        .contains("Deleted"));
    assert_eq!(
        diary.json(&["settings", "delete", "water_target_ml"])["deleted"],
        true
    );
    assert_eq!(
        diary.json(&["settings", "delete", "water_target_ml"])["deleted"],
        false
    );
}

#[test]
fn a_missing_config_file_stops_a_command_that_no_diary_was_chosen_for() {
    let diary = Diary::sample();
    let missing = diary.root().join("nutriterm.tmol");
    let water = |folder: Option<&str>| {
        let mut command = diary.command();
        match folder {
            Some(folder) => command.env("NUTRITERM_DATA_DIR", folder),
            None => command.env_remove("NUTRITERM_DATA_DIR"),
        };
        run(command
            .arg("--config")
            .arg(&missing)
            .args(["water", "5", "--date", NEXT]))
    };
    let before = fs::read_dir(diary.root()).unwrap().count();
    // The defaults would mean the usual diary. An empty variable counts as
    // none.
    for folder in [None, Some(""), Some(" ")] {
        let out = water(folder);
        assert_eq!((out.code, out.stdout.as_str()), (Some(1), ""));
        assert!(
            out.stderr.contains("Config file not found") && out.stderr.contains("nutriterm.tmol"),
            "{}",
            out.stderr
        );
    }
    let after = fs::read_dir(diary.root()).unwrap().count();
    assert_eq!(before, after, "another diary was started");
    // The guides try a fresh diary this way.
    let out = water(diary.path().to_str());
    assert_eq!((out.code, out.stderr.as_str()), (Some(0), ""));
    assert_eq!(diary.json(&["summary", "--date", NEXT])["water_ml"], 5);
    // Without --config the usual file may be missing.
    let out = run(diary
        .command()
        .env_remove("NUTRITERM_DATA_DIR")
        .args(["water", "5"]));
    assert_eq!((out.code, out.stderr.as_str()), (Some(0), ""));
}

#[test]
fn unknown_config_keys_are_named() {
    let diary = Diary::sample();
    let config = diary.root().join("config.toml");
    fs::write(&config, "data_dri = \"/tmp/x\"\n[display]\nunit = 1\n").unwrap();
    let config = config.to_str().unwrap();
    let note = format!("Ignored in {config}: data_dri, display.unit\n");

    let out = diary.run(&["--config", config, "water", "5", "--date", NEXT]);
    assert_eq!((out.code, &out.stderr), (Some(0), &note));
    let out = diary.run(&["--json", "--config", config, "water", "5", "--date", NEXT]);
    assert_eq!((out.code, &out.stderr), (Some(0), &note));
    serde_json::from_str::<serde_json::Value>(&out.stdout).unwrap();
    // A failure keeps stderr readable as JSON.
    let error = diary.fails(&["--json", "--config", config, "water", "0"]);
    serde_json::from_str::<serde_json::Value>(&error).unwrap();
}

/// A file system that accepts any name.
#[cfg(target_os = "linux")]
#[test]
fn the_data_folder_in_the_environment_is_used_or_refused() {
    use std::os::unix::ffi::OsStrExt;
    let diary = Diary::sample();
    let water = ["water", "77", "--date", NEXT];
    // Any name a folder can have, and not one that depends on the folder the
    // command happens to run in.
    let folder = diary.root().join(std::ffi::OsStr::from_bytes(b"di\xffary"));
    let out = run(diary
        .command()
        .env("NUTRITERM_DATA_DIR", &folder)
        .args(water));
    assert_eq!((out.code, out.stderr.as_str()), (Some(0), ""));
    assert!(folder.join("diary.sqlite3").exists());

    let out = run(diary
        .command()
        .env("NUTRITERM_DATA_DIR", "diary")
        .args(water));
    assert_eq!((out.code, out.stdout.as_str()), (Some(1), ""));
    assert!(out.stderr.contains("NUTRITERM_DATA_DIR"), "{}", out.stderr);
    assert_eq!(diary.json(&["summary", "--date", NEXT])["water_ml"], 0);
}

#[test]
fn a_broken_config_is_named_and_stops_diary_commands_only() {
    let diary = Diary::sample();
    let config = diary.root().join("config.toml");
    let config = config.to_str().unwrap();
    for text in ["data_dir = [1\n", "data_dir = 5\n", "[theme]\npreset = 7\n"] {
        fs::write(config, text).unwrap();
        for json in [&[][..], &["--json"]] {
            let error = diary.fails(&[json, &["--config", config, "water", "5"]].concat());
            assert!(error.contains("config.toml"), "{error}");
        }
        diary.ok(&["--config", config, "legal"]);
        diary.ok(&["--config", config, "completions", "bash"]);
        diary.ok(&["--config", config, "--help"]);
        diary.ok(&["--config", config, "--version"]);
    }
    // A folder in place of the file.
    diary.fails(&["--config", diary.root().to_str().unwrap(), "water", "5"]);
}

#[test]
fn the_config_file_beats_the_environment() {
    let diary = Diary::sample();
    let other = diary.root().join("other");
    let config = diary.root().join("config.toml");
    fs::write(
        &config,
        format!("data_dir = {:?}\n", other.to_str().unwrap()),
    )
    .unwrap();
    let before = diary.records();
    diary.ok(&[
        "--config",
        config.to_str().unwrap(),
        "water",
        "123",
        "--date",
        NEXT,
    ]);
    assert_eq!(before, diary.records());
    let written = crate::support::records(&other.join("diary.sqlite3"));
    assert!(written
        .iter()
        .any(|row| row.starts_with("water_log") && row.contains("123")));
}

fn bytes(diary: &Diary) -> Vec<u8> {
    fs::read(diary.path().join("diary.sqlite3")).unwrap()
}

#[test]
fn a_diary_from_another_version_is_left_alone() {
    for (version, hint) in [(1, "--upgrade-diary"), (3, "Unsupported diary version 3")] {
        let diary = Diary::sample();
        diary
            .open()
            .conn()
            .execute("UPDATE schema_version SET version = ?1", [version])
            .unwrap();
        let before = bytes(&diary);
        for args in [
            &["water", "250"][..],
            &["log", "--id=-1"],
            &["list"],
            &["export"],
            &["info"],
            &["day", "clear"],
            &["sync", "portable", "--apply"],
            &["backup", diary.root().join("copy").to_str().unwrap()],
            &["import-data", diary.root().to_str().unwrap()],
            &["download", "supplements"],
        ] {
            let error = diary.fails(args);
            assert!(error.contains(hint), "{args:?}: {error}");
        }
        assert_eq!(before, bytes(&diary));
    }
    // Consent upgrades it once, beside a copy the older version can open.
    let diary = Diary::sample();
    diary
        .open()
        .conn()
        .execute("UPDATE schema_version SET version = 1", [])
        .unwrap();
    let before = diary.records();
    diary.ok(&["--upgrade-diary", "water", "250", "--date", NEXT]);
    let copies: Vec<_> = fs::read_dir(diary.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(
        crate::support::records(&copies[0].join("diary.sqlite3")),
        before
    );
    assert_eq!(diary.json(&["summary", "--date", NEXT])["water_ml"], 250);
}

#[test]
fn a_file_that_is_not_a_diary_is_left_alone() {
    let other = Diary::empty();
    fs::create_dir(other.path()).unwrap();
    let file = other.path().join("diary.sqlite3");
    fs::write(&file, "This is a letter, not a diary. ".repeat(200)).unwrap();
    let before = fs::read(&file).unwrap();
    for args in [&["water", "5"][..], &["list"], &["--upgrade-diary", "info"]] {
        let out = other.run(args);
        assert_eq!((out.code, out.stdout.as_str()), (Some(1), ""), "{args:?}");
        assert!(!out.stderr.contains("panicked"), "{}", out.stderr);
    }
    assert_eq!(before, fs::read(&file).unwrap());

    // Another program's database.
    let other = Diary::empty();
    fs::create_dir(other.path()).unwrap();
    let conn = rusqlite::Connection::open(other.path().join("diary.sqlite3")).unwrap();
    conn.execute_batch("CREATE TABLE letters (body TEXT); INSERT INTO letters VALUES ('hi')")
        .unwrap();
    for args in [&["water", "5"][..], &["list"], &["info"]] {
        let error = other.fails(args);
        assert!(error.contains("Not a Nutriterm diary: "), "{error}");
    }
    let tables: i64 = conn
        .query_row("SELECT COUNT(*) FROM sqlite_schema", [], |row| row.get(0))
        .unwrap();
    assert_eq!(tables, 1);
}

#[test]
fn folders_that_cannot_be_used_are_errors() {
    let diary = Diary::sample();
    let file = diary.root().join("file");
    fs::write(&file, "x").unwrap();
    for dir in [file.clone(), file.join("below")] {
        let out = run(diary
            .command()
            .env("NUTRITERM_DATA_DIR", dir)
            .args(["water", "5"]));
        assert_eq!((out.code, out.stdout.as_str()), (Some(1), ""));
        assert!(
            !out.stderr.is_empty() && !out.stderr.contains("panicked"),
            "{}",
            out.stderr
        );
    }
    let locked = diary.root().join("locked");
    fs::create_dir(&locked).unwrap();
    set_locked(&locked, true);
    // Root ignores permissions, and so may a Windows administrator, but only
    // for new folders.
    let file = fs::write(locked.join("probe"), "");
    let folder = fs::create_dir(locked.join("probe-folder"));
    for (dir, probe) in [(locked.clone(), file), (locked.join("new"), folder)] {
        if probe.is_err() {
            let out = run(diary
                .command()
                .env("NUTRITERM_DATA_DIR", dir)
                .args(["water", "5"]));
            assert_eq!(
                (out.code, out.stdout.as_str()),
                (Some(1), ""),
                "{}",
                out.stderr
            );
        }
    }
    set_locked(&locked, false);
}

#[test]
fn a_backup_never_replaces_anything() {
    let diary = Diary::sample();
    let copy = diary.root().join("copy");
    let saved = diary.json(&["backup", copy.to_str().unwrap()]);
    assert!(saved["path"].as_str().unwrap().ends_with("diary.sqlite3"));
    assert_eq!(
        crate::support::records(&copy.join("diary.sqlite3")),
        diary.records()
    );
    let before = fs::read(copy.join("diary.sqlite3")).unwrap();
    diary.ok(&["water", "9", "--date", NEXT]);
    diary.fails(&["backup", copy.to_str().unwrap()]);
    assert_eq!(before, fs::read(copy.join("diary.sqlite3")).unwrap());
}

/// The diary that needs a backup may be the one that no longer opens.
#[test]
fn an_automatic_backup_restores_beside_a_damaged_diary() {
    let diary = Diary::sample();
    let days = diary.path().join("automatic-backups");
    let saved = diary.records();
    fs::create_dir(&days).unwrap();
    diary.ok(&["backup", days.join("2031-03-11").to_str().unwrap()]);
    fs::create_dir(days.join("2031-03-12")).unwrap();
    let file = diary.path().join("diary.sqlite3");
    fs::write(&file, "not a diary").unwrap();
    fs::write(days.join("2031-03-12/diary.sqlite3"), "neither").unwrap();

    let found = diary.json(&["restore"]);
    let found = found["backups"].as_array().unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0]["date"], "2031-03-12");
    assert!(found[0]["entries"].is_null());
    assert!(found[1]["entries"].as_u64() > Some(0), "{found:?}");
    let list = diary.ok(&["restore"]);
    assert!(
        list.starts_with("  2031-03-12  can't be read\n  2031-03-11  "),
        "{list}"
    );

    let new = diary.root().join("restored");
    let new = new.to_str().unwrap();
    assert!(diary.run(&["restore", "2031-03-12", new]).code != Some(0));
    assert!(!Path::new(new).exists());
    let done = diary.json(&["restore", "2031-03-11", new]);
    let config = done["config"].as_str().unwrap();
    assert_eq!(
        saved,
        crate::support::records(&Path::new(new).join("diary.sqlite3"))
    );
    // The printed command opens the copy, whatever the environment says.
    let info = diary.ok(&["--config", config, "info"]);
    assert!(info.contains(new), "{info}");
    assert_eq!(fs::read(&file).unwrap(), b"not a diary");
    // The same name is never used twice.
    assert!(diary.run(&["restore", "2031-03-11", new]).code != Some(0));
}

/// A limit on the size of a file stands in for a disk that fills up.
#[cfg(unix)]
#[test]
fn a_backup_that_fails_leaves_nothing_behind() {
    let diary = Diary::sample();
    // The first backup also numbers older records, in the diary itself.
    diary.ok(&["backup", diary.root().join("first").to_str().unwrap()]);
    let names = || {
        let mut names: Vec<_> = fs::read_dir(diary.root())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let size = fs::metadata(diary.path().join("diary.sqlite3")).unwrap();
    // 512 or 1024 bytes each, depending on the shell.
    assert!(size.len() > 128 * 1024, "{} bytes", size.len());
    let before = names();
    let copy = diary.root().join("copy");
    let mut limited = std::process::Command::new("sh");
    limited
        .args([
            "-c",
            "trap '' XFSZ; ulimit -f 128; exec \"$0\" backup \"$1\"",
        ])
        .arg(env!("CARGO_BIN_EXE_nutriterm"))
        .arg(&copy)
        .env("NUTRITERM_DATA_DIR", diary.path());
    let out = run(&mut limited);
    assert_eq!((out.code, out.stdout.as_str()), (Some(1), ""));
    assert!(out.stderr.starts_with("Error: "), "{}", out.stderr);
    assert_eq!(names(), before);
    // The same name works once there is room.
    diary.ok(&["backup", copy.to_str().unwrap()]);
    assert_eq!(
        crate::support::records(&copy.join("diary.sqlite3")),
        diary.records()
    );
}

#[test]
fn a_read_only_diary_can_be_read_and_stays_read_only() {
    let diary = Diary::sample();
    let file = diary.path().join("diary.sqlite3");
    let list = diary.ok(&["list", "--date", DAY]);
    let before = bytes(&diary);
    set_locked(&file, true);
    let permissions = fs::metadata(&file).unwrap().permissions();
    assert_eq!(diary.ok(&["list", "--date", DAY]), list);
    diary.ok(&["export", "--from", DAY, "--to", DAY]);
    // Root ignores permissions.
    if fs::OpenOptions::new().append(true).open(&file).is_err() {
        diary.fails(&["water", "5", "--date", NEXT]);
    }
    let copy = diary.root().join("copy");
    diary.ok(&["backup", copy.to_str().unwrap()]);
    assert_eq!(fs::metadata(&file).unwrap().permissions(), permissions);
    assert_eq!(before, bytes(&diary));
}
