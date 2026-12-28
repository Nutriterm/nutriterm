//! What every command prints, returns and writes, from the table.
use crate::support::{line, Diary};
use crate::table::{args, Case, CASES};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Names and types of a JSON value, so a renamed or retyped field shows up.
fn shape(values: &[&Value]) -> String {
    let mut kinds = BTreeSet::new();
    let mut fields: BTreeMap<&String, Vec<&Value>> = BTreeMap::new();
    let mut objects = 0;
    let mut items = None;
    for value in values {
        let kind = match value {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::String(_) => "text",
            Value::Number(n) if n.is_f64() => "num",
            Value::Number(_) => "int",
            Value::Array(list) => {
                items.get_or_insert_with(Vec::new).extend(list);
                continue;
            }
            Value::Object(map) => {
                objects += 1;
                for (key, value) in map {
                    fields.entry(key).or_default().push(value);
                }
                continue;
            }
        };
        kinds.insert(kind.to_owned());
    }
    if let Some(items) = items {
        kinds.insert(format!("[{}]", shape(&items)));
    }
    if objects > 0 {
        let fields: Vec<String> = fields
            .into_iter()
            .map(|(key, values)| {
                let optional = if values.len() < objects { "?" } else { "" };
                format!("{key}{optional}:{}", shape(&values))
            })
            .collect();
        kinds.insert(format!("{{{}}}", fields.join(",")));
    }
    kinds.into_iter().collect::<Vec<_>>().join("|")
}

/// The commands and options `--help` offers, by path.
fn offered(diary: &Diary, path: &[String], found: &mut BTreeMap<String, BTreeSet<String>>) {
    let mut request = path.to_vec();
    request.push("--help".into());
    let help = diary.ok(&request);
    let commands: Vec<&str> = help
        .lines()
        .skip_while(|line| *line != "Commands:")
        .skip(1)
        .take_while(|line| line.starts_with(' '))
        .filter_map(|line| line.strip_prefix("  ")?.split(' ').next())
        .filter(|name| !name.is_empty() && *name != "help")
        .collect();
    for name in &commands {
        let mut next = path.to_vec();
        next.push((*name).into());
        offered(diary, &next, found);
    }
    if commands.is_empty() {
        // An option starts its line. Descriptions are indented further.
        let options = help
            .lines()
            .skip_while(|line| *line != "Options:")
            .filter_map(|line| {
                let line = line.trim_start();
                let line = line
                    .strip_prefix('-')
                    .filter(|rest| !rest.starts_with('-'))
                    .and_then(|rest| rest.split_once(", "))
                    .map_or(line, |(_, long)| long);
                line.starts_with("--")
                    .then(|| line.split([' ', '=']).next().unwrap().to_owned())
            })
            .collect();
        found.insert(path.join(" "), options);
    }
}

#[test]
fn every_command_has_a_case() {
    let diary = Diary::empty();
    let mut found = BTreeMap::new();
    offered(&diary, &[], &mut found);
    let offered: BTreeSet<&str> = found.keys().map(String::as_str).collect();
    let tested: BTreeSet<&str> = CASES.iter().map(|case| case.path).collect();
    assert_eq!(tested.len(), CASES.len(), "one case per command");
    assert_eq!(
        offered, tested,
        "add the new command to tests/cli_commands/table.rs"
    );

    // The global ones have tests of their own in safety.rs.
    let global = [
        "--config",
        "--json",
        "--upgrade-diary",
        "--help",
        "--theme",
        "--version",
    ];
    for case in CASES {
        // A command that needs a server only has refusals here.
        let refused = if case.fails { case.bad } else { &[] };
        let used: BTreeSet<&str> = case
            .also
            .iter()
            .chain(refused)
            .chain([&case.run])
            .flat_map(|args| args.iter())
            .map(|arg| arg.split('=').next().unwrap())
            .collect();
        for option in &found[case.path] {
            assert!(
                used.contains(option.as_str()) || global.contains(&option.as_str()),
                "no working case for `{} {option}`",
                case.path
            );
        }
    }
    assert!(!diary.path().exists(), "help must not create a diary");
}

/// Runs a case as text and as JSON. Adds what is wrong to the list, so one
/// run shows every command that needs work.
fn both(diary: impl Fn() -> Diary, case: &Case, rest: &[&str], wrong: &mut String) {
    // A new diary has nothing to copy, clear or reset.
    let sample = diary()
        .records()
        .iter()
        .any(|row| row.starts_with("diary_entries"));
    let mut run = |json: bool| {
        let diary = diary();
        let mut request = args(&diary, case.path, rest);
        if json {
            request.insert(0, "--json".into());
        }
        let before = diary.records();
        let out = diary.run(&request);
        let line = line(&request);
        let mut check = |ok: bool, problem: &str| {
            if !ok {
                *wrong += &format!("\n{line}: {problem}\n  {:?}\n", (out.code, &out.stderr));
            }
        };
        check(out.code == Some(0), "failed");
        check(out.stderr.is_empty(), "wrote to stderr");
        let quiet = case.path == "mcp";
        check(
            quiet || out.stdout.ends_with('\n'),
            "printed no line on stdout",
        );
        let wrote = before != diary.records();
        if !case.writes || rest.contains(&"--dry-run") {
            check(!wrote, "changed the diary");
        } else if sample && rest == case.run {
            check(wrote, "wrote nothing");
        }
        out.stdout
    };
    let text = run(false);
    let json = run(true);
    let expected = rest == case.run && (case.catalog || sample);
    if expected && !text.contains(case.text) {
        *wrong += &format!("\n{}\n want {:?}\n  got {text:?}\n", case.path, case.text);
    }
    if matches!(case.path, "completions" | "mcp") {
        assert_eq!(text, json);
        return;
    }
    let Ok(Value::Object(mut fields)) = serde_json::from_str(&json) else {
        *wrong += &format!("\n--json {}: stdout is not JSON: {json:?}\n", case.path);
        return;
    };
    let version = fields.remove("schema_version");
    assert_eq!(version, Some(1.into()), "{}", case.path);
    let shape = shape(&[&Value::Object(fields)]);
    if expected && shape != case.json {
        *wrong += &format!("\n{}\n want {}\n  got {shape}\n", case.path, case.json);
    }
}

#[test]
fn ordinary_results() {
    let mut wrong = String::new();
    for case in CASES.iter().filter(|case| !case.fails && !case.catalog) {
        both(Diary::sample, case, case.run, &mut wrong);
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// The sample diary's day is in the future, where these don't look.
#[test]
fn recent_days_are_listed_with_what_is_unknown() {
    let diary = Diary::sample();
    let yesterday = chrono::Local::now().date_naive() - chrono::Days::new(1);
    let day = yesterday.to_string();
    // A bowl of 300 g at 52 kcal per 100 g.
    diary.ok(&["log", "--id=-1", "--date", &day]);
    let week = diary.ok(&["summary", "--week"]);
    assert_eq!(
        week,
        format!(
            "Weekly Summary (last 7 days):\n  Days logged: 1\n  \
             Avg calories: 156 kcal\n    {day}  156 kcal\n"
        )
    );
    let trend = diary.ok(&["trends", "calories", "--days", "7"]);
    assert_eq!(
        trend,
        format!("Trend: calories (last 7 days)\n  {day}      156.00\n")
    );

    // Nothing is known about this food.
    diary.ok(&["log", "--id=-2", "--date", &day]);
    let week = diary.ok(&["summary", "--week"]);
    assert!(
        week.contains("Avg calories: ? (0/1 days complete)"),
        "{week}"
    );
    assert!(week.contains(&format!("{day}  ? kcal")), "{week}");
    let trend = diary.ok(&["trends", "calories", "--days", "7"]);
    assert!(
        trend.ends_with(&format!("  {day}           ?\n")),
        "{trend}"
    );
}

/// USDA keeps the number of a portion apart from its name: 4 and "oz".
#[test]
fn a_catalog_portion_has_its_number_wherever_it_is_named() {
    let diary = Diary::sample();
    let db = diary.open();
    db.conn()
        .execute_batch(
            "INSERT INTO food_portions (food_id, amount, unit, gram_weight, description) VALUES
                 (100001, 4, 'undetermined', 113, 'oz'),
                 (100001, 0.5, 'undetermined', 72, 'cup'),
                 (100001, 1, 'undetermined', 144, 'cup');",
        )
        .unwrap();
    let food = diary.json(&["food", "100001"]);
    let names: Vec<_> = food["portions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|portion| portion["description"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["4 oz", "0.5 cup", "cup"]);
    let text = diary.ok(&["food", "100001"]);
    assert!(text.contains("    4 oz                 113.0g\n"), "{text}");
    let text = diary.ok(&["search", "strawberries"]);
    assert!(text.contains("(default 4 oz, 113g)"), "{text}");
    let found = diary.json(&["search", "strawberries"]);
    assert_eq!(found["results"][0]["default_portion_label"], "4 oz");

    let day = "2031-03-11";
    let text = diary.ok(&["log", "--id=100001", "--date", day]);
    assert!(
        text.starts_with("Logged: Strawberries, raw (4 oz, 113g) → "),
        "{text}"
    );
    let text = diary.ok(&["log", "--id=100001", "--qty", "4", "--date", day]);
    assert!(text.contains(" (4x 4 oz, 452g) → "), "{text}");
    let text = diary.ok(&["log", "--id=100001", "--grams", "28", "--date", day]);
    assert!(text.contains(" (28g) → "), "{text}");
    let logged = diary.json(&["log", "--id=100001", "--date", day]);
    assert_eq!(logged["serving_unit"], "4 oz");

    // Logged before the number was shown.
    let day = "2031-03-12";
    let entry = db
        .add_diary_entry(
            day.parse().unwrap(),
            "Lunch",
            100001,
            2.0,
            Some("oz"),
            226.0,
        )
        .unwrap();
    let row = |day: &str| diary.json(&["list", "--date", day])["entries"][0].take();
    let before = row(day);
    assert_eq!(before["serving_unit"], "4 oz");
    assert_eq!(before["gram_weight"], 226.0);
    diary.ok(&["edit", &entry.to_string(), "--qty", "3"]);
    let after = row(day);
    assert_eq!(after["serving_unit"], "4 oz");
    assert_eq!(after["gram_weight"], 339.0);
}

/// A label gives the amounts of one serving, and no weight that can be used.
#[test]
fn a_supplement_is_logged_by_the_serving_and_never_by_weight() {
    let diary = Diary::sample();
    let labels = diary.root().join("labels.json");
    std::fs::write(
        &labels,
        r#"[{"id":7,"fullName":"Whey isolate","ingredientRows":[
            {"ingredientGroup":"Calories","quantity":[{"quantity":110,"unit":"Calorie(s)"}]},
            {"ingredientGroup":"Protein","quantity":[{"quantity":24,"unit":"Gram(s)"}]}]}]"#,
    )
    .unwrap();
    diary.ok(&["import", "--source", "dsld", labels.to_str().unwrap()]);
    let found = diary.json(&["search", "whey isolate"])["results"][0].take();
    let id = &found["food_id"].to_string();
    assert_eq!(found["calories_per_serving"], 110.0);
    assert!(found["calories_per_100g"].is_null(), "{found}");
    assert_eq!(found["default_portion_label"], "1 serving");
    assert!(found["default_portion_g"].is_null(), "{found}");
    let berries = diary.json(&["search", "strawberries"])["results"][0].take();
    assert!(berries["calories_per_serving"].is_null(), "{berries}");
    let text = diary.ok(&["search", "whey isolate"]);
    assert!(text.contains("(default 1 serving)\n"), "{text}");

    let food = diary.json(&["food", id]);
    assert!(food["nutrients_per_100g"].is_null(), "{food}");
    assert_eq!(food["nutrients_per_serving"][0]["amount"], 110.0);
    assert_eq!(food["portions"][0]["description"], "1 serving");
    assert!(food["portions"][0]["gram_weight"].is_null(), "{food}");
    let text = diary.ok(&["food", id]);
    assert!(text.contains("  Portions:\n    1 serving\n"), "{text}");
    assert!(text.contains("  Nutrients (per serving):\n"), "{text}");
    let text = diary.ok(&["food", "100001"]);
    assert!(text.contains("  Nutrients (per 100g):\n"), "{text}");

    let day = "2031-03-11";
    let refused =
        "This food is counted in servings and has no weight. Use --qty with the number of servings.";
    let why = diary.fails(&["log", "--id", id, "--grams", "5", "--date", day]);
    assert!(why.contains(refused), "{why}");
    let text = diary.ok(&["log", "--id", id, "--qty", "2", "--date", day]);
    assert!(
        text.starts_with("Logged: Whey isolate (2x 1 serving) → "),
        "{text}"
    );
    assert!(text.contains("\n  220 kcal  48.0g P "), "{text}");
    let logged = diary.json(&["log", "--id", id, "--date", day]);
    assert_eq!(logged["serving_unit"], "1 serving");
    assert_eq!(logged["calories"], 110.0);
    assert!(logged["gram_weight"].is_null(), "{logged}");

    // Logged by weight before, when 100 g had stood for one serving.
    let day = "2031-03-12";
    let db = diary.open();
    let entry = db
        .add_diary_entry(
            day.parse().unwrap(),
            "Lunch",
            id.parse().unwrap(),
            1.0,
            None,
            50.0,
        )
        .unwrap()
        .to_string();
    drop(db);
    let row = || diary.json(&["list", "--date", day])["entries"][0].take();
    let before = row();
    assert_eq!(before["serving_qty"], 0.5);
    assert_eq!(before["serving_unit"], "1 serving");
    assert_eq!(before["calories"], 55.0);
    assert!(before["gram_weight"].is_null(), "{before}");
    let text = diary.ok(&["list", "--date", day]);
    assert!(text.contains("     -     55\n"), "{text}");
    let text = diary.ok(&["summary", "--date", day]);
    assert!(
        text.contains("[Lunch] Whey isolate (0.5x 1 serving) — 55 kcal"),
        "{text}"
    );
    let summary = diary.json(&["summary", "--date", day]);
    assert!(summary["entries"][0]["gram_weight"].is_null(), "{summary}");
    let range = ["--from", day, "--to", day];
    let export = |kind: &str| diary.ok(&[&["export", kind], &range[..]].concat());
    let text = export("--csv");
    assert!(
        text.contains("2031-03-12,Lunch,Whey isolate,,55.0,12.0,,\n"),
        "{text}"
    );
    // The file goes back in whole, and the row keeps its calories.
    let folder = diary.root().join("export");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("diary.csv"), text.replace(day, "2031-03-13")).unwrap();
    diary.ok(&["import-data", folder.to_str().unwrap(), "--source", "csv"]);
    let back = diary.json(&["list", "--date", "2031-03-13"])["entries"][0].take();
    assert_eq!(back["calories"], 55.0, "{back}");
    let text = export("--json");
    let export: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(export["entries"][0]["grams"].is_null(), "{export}");

    let why = diary.fails(&["edit", &entry, "--grams", "200"]);
    assert!(why.contains(refused), "{why}");
    let text = diary.ok(&["edit", &entry, "--qty", "3"]);
    assert!(
        text.contains(": 3x 1 serving (was 0.5x 1 serving)"),
        "{text}"
    );
    assert_eq!(row()["calories"], 330.0);

    // Ingredients are weighed.
    let part = format!("{id}:100");
    let why = diary.fails(&["recipe", "create", "Shake", "--ingredient", &part]);
    assert!(why.contains("this food has no weight"), "{why}");
}

#[test]
fn an_import_names_what_it_left_out() {
    let diary = Diary::sample();
    let import = |name: &str, files: &[(&str, &str)]| {
        let folder = diary.root().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        for (file, text) in files {
            std::fs::write(folder.join(file), text).unwrap();
        }
        diary.ok(&["import-data", folder.to_str().unwrap()])
    };
    let meals = "Date,Name,Meal,Quantity,Units,Calories\n04/01/2031,Milk,Lunch,250,g,100\n";
    let text = import(
        "loseit",
        &[
            ("food-logs.csv", meals),
            ("achievements.csv", "Badge\nGold\n"),
        ],
    );
    assert!(
        text.contains("  ! 1 file skipped: achievements.csv\n"),
        "{text}"
    );
    let changed = meals.replace("100\n", "120\n");
    let text = import("loseit", &[("food-logs.csv", &changed)]);
    assert!(
        text.contains("  ! 1 previously imported entries differ."),
        "{text}"
    );
    let text = import(
        "cronometer",
        &[(
            "Cronometer_Biometric_Export.csv",
            "Day,Metric,Unit,Amount\n2031-04-01,Blood Pressure,mmHg,120/80\n2031-04-01,Weight,kg,70\n",
        )],
    );
    assert!(text.contains("\n1 warning(s):\n"), "{text}");
    assert!(
        text.contains("  ! Cronometer_Biometric_Export.csv:2 — "),
        "{text}"
    );
}

#[test]
fn other_options_work() {
    let mut wrong = String::new();
    for case in CASES {
        for rest in case.also {
            both(Diary::sample, case, rest, &mut wrong);
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// Text says why. JSON puts one object on stderr.
fn fails_both_ways(diary: &Diary, request: &[String], wrong: &mut String) {
    diary.fails(request);
    let mut json = request.to_vec();
    json.insert(0, "--json".into());
    let out = diary.run(&json);
    if out.code == Some(0) {
        // Scripts read null for a key that isn't set. See safety.rs.
        let answers_null = line(request).starts_with("settings get ")
            && serde_json::from_str::<Value>(&out.stdout).is_ok_and(|v| v["value"].is_null());
        if !answers_null {
            *wrong += &format!("\n{}: succeeded: {}\n", line(&json), out.stdout);
        }
        return;
    }
    let error = diary.fails(&json);
    let Ok(error) = serde_json::from_str::<Value>(&error) else {
        *wrong += &format!("\n{}: stderr is not JSON: {error}\n", line(&json));
        return;
    };
    assert_eq!(error["ok"], false);
    assert_eq!(error["schema_version"], 1);
    let error = error["error"].as_str().unwrap();
    assert!(!error.is_empty() && !error.starts_with("error:"), "{error}");
}

#[test]
fn bad_input_fails_and_writes_nothing() {
    let diary = Diary::sample();
    let mut wrong = String::new();
    for case in CASES {
        if case.fails {
            let error = diary.fails(&args(&diary, case.path, case.run));
            assert!(error.contains(case.text), "{}: {error}", case.path);
        }
        for rest in case.bad {
            let request = args(&diary, case.path, rest);
            let before = diary.records();
            // Report every one at once: a pass that should fail, first.
            let out = diary.run(&request);
            if out.code == Some(0) || out.code.is_none_or(|code| code > 2) {
                wrong += &format!(
                    "\n{}: {:?} {}{}",
                    line(&request),
                    out.code,
                    out.stdout,
                    out.stderr
                );
                if before != diary.records() {
                    wrong += "  (and wrote)";
                }
                continue;
            }
            fails_both_ways(&diary, &request, &mut wrong);
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn a_new_diary_works_or_explains() {
    // The bundled catalog takes a while to load. Do it once.
    let first = Diary::empty();
    first.ok(&["search", "strawberries"]);
    let new = || first.copy();
    let failing = new();
    let mut wrong = String::new();
    for case in CASES {
        let request = args(&failing, case.path, case.run);
        if case.empty && !case.fails {
            both(new, case, case.run, &mut wrong);
        } else {
            let out = failing.run(&request);
            if out.code == Some(0) {
                wrong += &format!("\n{} succeeded: {}", line(&request), out.stdout);
                continue;
            }
            fails_both_ways(&failing, &request, &mut wrong);
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}
