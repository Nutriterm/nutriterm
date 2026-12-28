//! Typed numbers: decimals, and the limits every Nutriterm app shares.
use crate::support::{line, Diary, DAY};
use serde_json::{json, Value};

const NEXT: &str = "2031-03-11";

const FOOD: [&str; 9] = [
    "custom-food",
    "create",
    "Bread",
    "--protein=9",
    "--carbs=49",
    "--fat=3",
    "--fiber=0",
    "--sugar=0",
    "--sodium=0",
];

fn with<'a>(start: &[&'a str], rest: &[&'a str]) -> Vec<&'a str> {
    [start, rest].concat()
}

/// One value a command returns on a fresh copy of the sample diary.
fn field(args: &[&str], field: &str) -> Value {
    Diary::sample().json(args)[field].clone()
}

#[test]
fn a_comma_marks_decimals_like_a_point() {
    let bread = with(&FOOD, &["--kcal", "250,5"]);
    let rice = [
        "recipe",
        "create",
        "Rice",
        "--servings",
        "2,5",
        "--ingredient",
        "100003:150,5",
    ];
    for (args, name, value) in [
        (
            &["log", "--id=-1", "--grams", "72,5"][..],
            "gram_weight",
            72.5,
        ),
        (&["log", "--id=-1", "--qty", "0,125"], "gram_weight", 37.5),
        (&["edit", "3", "--grams", "0,5"], "gram_weight", 0.5),
        (&["edit", "3", "--qty", "4,5"], "gram_weight", 684.0),
        (&["weight", "72,5"], "weight_kg", 72.5),
        (&["bodyfat", "19,25"], "body_fat_pct", 19.25),
        (&["sleep", "7,5"], "hours", 7.5),
        (&["targets", "set", "1093", "--rda", "1,5"], "rda", 1.5),
        (&["targets", "set", "1093", "--ul", "2,5"], "ul", 2.5),
        (&bread, "kcal", 250.5),
        (&rice, "servings", 2.5),
        (
            &["profile", "set", "--height-cm", "170,5"],
            "height_cm",
            170.5,
        ),
        (
            &["profile", "set", "--weight-goal", "-0,5"],
            "weight_goal_kg_per_week",
            -0.5,
        ),
        (
            &["profile", "set", "--additional-activity-kcal", "-120,5"],
            "additional_activity_kcal",
            -120.5,
        ),
    ] {
        assert_eq!(field(args, name), json!(value), "{}", line(args));
        // The same value as before, however a script writes it.
        let point = args.iter().map(|arg| arg.replace(',', "."));
        let point: Vec<String> = point.collect();
        let point: Vec<&str> = point.iter().map(String::as_str).collect();
        assert_eq!(field(&point, name), json!(value), "{}", line(&point));
    }
    assert_eq!(field(&rice, "ingredients")[0]["gram_weight"], 150.5);
    let scientific = ["targets", "set", "1093", "--rda", "5e-05"];
    assert_eq!(field(&scientific, "rda"), json!(0.00005));
}

#[test]
fn a_number_with_two_readings_is_refused() {
    let diary = Diary::sample();
    for args in [
        &["log", "--id=-1", "--grams", "1,500"][..],
        &["edit", "3", "--grams", "1,500"],
        &["weight", "1,500"],
        &["water", "1,500", "--date", NEXT],
        &["activity", "Run", "--kcal", "1,500"],
        &["activity-edit", "1", "--kcal", "1,500"],
        &["profile", "set", "--calorie-target", "1,500"],
        &["targets", "set", "1093", "--rda", "1,500"],
        &["recipe", "create", "Rice", "--ingredient", "100003:1,500"],
    ] {
        let error = diary.fails(args);
        assert!(
            error.contains("Use 1500 or 1.5\n"),
            "{}: {error}",
            line(args)
        );
    }
    for amount in ["1.500,5", "1 500", "12g", "--1", "0x10", "٣"] {
        let error = diary.fails(&["log", "--id=-1", &format!("--grams={amount}")]);
        assert!(error.contains("Enter a number"), "{amount}: {error}");
    }
    let error = diary.fails(&["water", "250,5"]);
    assert!(error.contains("Enter a whole number"), "{error}");
}

#[test]
fn values_no_phone_accepts_are_refused_here_too() {
    let weight = "Choose 1 to 500 kg.";
    let grams = "Choose 0.001 to 100,000 g.";
    let kcal = "Choose 0 to 10,000,000 kcal.";
    let nutrient = "Choose 0 to 1,000,000,000.";
    let diary = Diary::sample();
    for (args, message) in [
        (&["log", "--id=-1", "--grams", "100000.1"][..], grams),
        (&["log", "--id=-1", "--grams", "0.0009"], grams),
        // A bowl is 300 g.
        (&["log", "--id=-1", "--qty", "334"], grams),
        (&["edit", "3", "--grams", "100001"], grams),
        (&["edit", "3", "--qty", "1000"], grams),
        (&["weight", "0.9"], weight),
        (&["weight", "501"], weight),
        (&["weight", "9999"], weight),
        (&["bodyfat", "100.1"], "between 0 and 100"),
        (&["sleep", "24.1"], "between 0 and 24"),
        (&["activity", "Run", "--kcal", "10000001"], kcal),
        (&["activity-edit", "1", "--kcal", "2147483647"], kcal),
        (&["activity-edit", "1", "--kcal=-1"], kcal),
        (&with(&FOOD, &["--kcal", "1000000001"]), nutrient),
        (
            &with(&FOOD, &["--kcal", "1", "--serving-grams", "100001"]),
            grams,
        ),
        (
            &["recipe", "create", "Rice", "--ingredient", "100003:100001"],
            "'100003:100001': Choose 0.001 to 100,000 g.",
        ),
        (
            &[
                "recipe",
                "create",
                "Rice",
                "--ingredient=100003:60000",
                "--ingredient=100002:60000",
            ],
            "Recipe: Choose 0.001 to 100,000 g.",
        ),
        (
            &[
                "recipe",
                "create",
                "Rice",
                "--ingredient=100003:60000",
                "--servings=0.5",
            ],
            "One serving: Choose 0.001 to 100,000 g.",
        ),
        (
            &[
                "recipe",
                "create",
                "Rice",
                "--ingredient=100003:6",
                "--servings=10001",
            ],
            "Choose 0.01 to 10,000 servings.",
        ),
        (
            &["profile", "set", "--age", "151"],
            "Choose 1 to 150 years.",
        ),
        (
            &["profile", "set", "--height-cm", "39"],
            "between 40 and 300",
        ),
        (
            &["profile", "set", "--calorie-target", "1000001"],
            "Choose 0 to 1,000,000 kcal.",
        ),
        (
            &["profile", "set", "--additional-activity-kcal", "30001"],
            "Choose -10,000 to 30,000 kcal.",
        ),
        (
            &["targets", "set", "1093", "--rda", "100001"],
            "Choose 0 to 100,000.",
        ),
        (
            &["targets", "set", "1093", "--ul", "100001"],
            "Choose 0 to 100,000.",
        ),
        (
            &["targets", "set", "-2", "--rda", "1000001"],
            "Choose 1 to 1,000,000 ml.",
        ),
    ] {
        let error = diary.fails(args);
        assert!(error.contains(message), "{}: {error}", line(args));
    }
    // Both ends themselves are fine.
    for args in [
        &["log", "--id=-1", "--grams", "100000"][..],
        &["log", "--id=-1", "--grams", "0.001"],
        &["weight", "1"],
        &["weight", "500"],
        &["activity", "Run", "--kcal", "10000000"],
        &["profile", "set", "--height-cm", "40"],
        &["targets", "set", "1093", "--rda", "100000"],
        &["targets", "set", "-2", "--rda", "1000000"],
    ] {
        diary.ok(args);
    }
}

#[test]
fn a_day_of_water_has_a_limit_and_a_true_total() {
    let diary = Diary::sample();
    // DAY has 750 ml.
    let error = diary.fails(&["water", "19251", "--date", DAY]);
    assert_eq!(
        error,
        "Error: Choose 0 to 20,000 ml. Already logged: 750ml.\n"
    );
    let full = diary.json(&["water", "19250", "--date", DAY]);
    assert_eq!(full["total_ml"], 20_000);

    // An older version had no limit, and showed these two as 0 ml.
    let db = diary.open();
    for _ in 0..2 {
        db.conn()
            .execute(
                "INSERT INTO water_log (date, amount_ml, created_at) VALUES (?1, ?2, ?1)",
                rusqlite::params![NEXT, 2_000_000_000],
            )
            .unwrap();
    }
    drop(db);
    diary.fails(&["water", "1", "--date", NEXT]);
    let total = |args: &[&str], field: &str| diary.json(args)[field].clone();
    assert_eq!(
        total(&["summary", "--date", NEXT], "water_ml"),
        4_000_000_000_i64
    );
    let undone = total(&["water", "--undo", "--date", NEXT], "total_ml");
    assert_eq!(undone, 2_000_000_000);
}
