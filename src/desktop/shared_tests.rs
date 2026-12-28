//! A desktop window on a diary that another program is using too.

use super::*;
use std::time::Duration;

const DAY: &str = "2043-04-18";
const BEFORE: &str = "2043-04-17";

struct Two {
    desktop: Database,
    other: Database,
    food: i64,
    day: NaiveDate,
    dir: tempfile::TempDir,
}

fn two() -> Result<Two> {
    // Filling the catalog takes seconds, so every test copies one new diary.
    static NEW: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let new = NEW.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        initialize(&Database::open(Some(&dir.path().to_owned())).unwrap()).unwrap();
        std::fs::read(dir.path().join("diary.sqlite3")).unwrap()
    });
    let dir = tempfile::tempdir()?;
    let path = dir.path().to_owned();
    std::fs::write(path.join("diary.sqlite3"), new)?;
    let desktop = Database::open(Some(&path))?;
    let other = Database::open(Some(&path))?;
    let food = other.create_custom_food("Soup", 100., 10., 10., 2.)?;
    Ok(Two {
        desktop,
        other,
        food,
        day: DAY.parse()?,
        dir,
    })
}

impl Two {
    fn log(&self, day: &str, meal: &str, grams: f64) -> Result<i64> {
        self.other
            .add_diary_entry(day.parse()?, meal, self.food, 1., Some("g"), grams)
    }

    fn call(&self, method: &str, args: Value) -> Result<Value> {
        dispatch(&self.desktop, method, args)
    }

    /// What the page shows for the day, without what only marks a version.
    fn shown(&self) -> Result<Value> {
        let day = dispatch(&self.other, "day", json!([DAY, BEFORE]))?;
        Ok(json!({"tables": day["tables"], "settings": day["settings"]}))
    }

    fn rows(&self) -> Result<Vec<(i64, String)>> {
        let rows = self.other.get_diary_entries(self.day)?;
        Ok(rows.into_iter().map(|e| (e.id, e.meal)).collect())
    }

    /// An import that has added one food and one activity.
    fn imported(&self) -> Result<(i64, i64)> {
        let food = self.log(DAY, "Lunch", 100.)?;
        let walk = self.other.add_activity(self.day, "Walk", 100, true)?;
        self.other.conn().execute_batch(
            "INSERT INTO import_batches(id,source,mode,status)
               VALUES ('batch','cronometer','skip','success');
             UPDATE diary_entries SET import_batch_id='batch';
             UPDATE activity_entries SET import_batch_id='batch';",
        )?;
        Ok((food, walk))
    }

    fn still_imported(&self, table: &str) -> Result<i64> {
        let sql = format!("SELECT count(*) FROM {table} WHERE import_batch_id='batch'");
        Ok(self.other.conn().query_row(&sql, [], |r| r.get(0))?)
    }
}

#[test]
fn a_save_over_something_newer_waits_to_be_asked_again() -> Result<()> {
    type Args = fn(Value) -> Value;
    // What the page showed, what another program made of it, and the save.
    let cases: [(&str, Value, Value, Args); 14] = [
        (
            "saveNote",
            json!("Slept badly"),
            json!("Long walk"),
            |s| json!([DAY, "Slept badly!", {"seen":s}]),
        ),
        (
            "logWeight",
            json!(80),
            json!(79),
            |s| json!([{"date":DAY,"weight":81.5,"seen":s}]),
        ),
        (
            "deleteWeight",
            json!(80),
            json!(79),
            |s| json!([DAY, {"seen":s}]),
        ),
        (
            "logBodyFat",
            json!(20),
            json!(21),
            |s| json!([{"date":DAY,"bodyFatPct":22,"seen":s}]),
        ),
        (
            "deleteBodyFat",
            json!(20),
            json!(21),
            |s| json!([DAY, {"seen":s}]),
        ),
        (
            "logSleep",
            json!(7),
            json!(8),
            |s| json!([DAY, 6, {"seen":s}]),
        ),
        (
            "deleteSleep",
            json!(7),
            json!(8),
            |s| json!([DAY, {"seen":s}]),
        ),
        (
            "setSetting",
            json!("2500"),
            json!("3000"),
            |s| json!(["water_target_ml", "2000", {"seen":s}]),
        ),
        (
            "updateNutrientTarget",
            json!(800),
            json!(900),
            |s| json!([{"nutrient_id":1087,"rda":850,"seen":{"rda":s}}]),
        ),
        (
            "updateProfile",
            json!(40),
            json!(41),
            |s| json!([{"age":42,"editedFields":["age"],"seen":{"age":s}}]),
        ),
        ("updateDiaryEntryServing", json!(100), json!(330), |s| {
            json!([{"id":"1","serving_qty":1.5,"serving_unit":"g","gram_weight":150,
                "seen":{"serving_qty":1,"serving_unit":"g","gram_weight":s}}])
        }),
        (
            "moveDiaryEntry",
            json!("Lunch"),
            json!("Snacks"),
            |s| json!(["1", "Dinner", {"seen":{"meal":s}}]),
        ),
        (
            "setDailyMealTime",
            Value::Null,
            json!("12:30"),
            |s| json!([DAY, "Lunch", "13:00", {"seen":s}]),
        ),
        ("updateActivity", json!(100), json!(150), |s| {
            json!([{"id":"1","date":DAY,"name":"Long walk","kcal":200,"included":true,
                "duration_minutes":null,"previous":{"name":"Walk","kcal":s,"included":true}}])
        }),
    ];
    for (method, shown, newer, args) in cases {
        let t = two()?;
        t.other.save_profile(&crate::db::UserProfile {
            height_cm: Some(170.),
            sex: Some("female".into()),
            activity_level: Some("light".into()),
            additional_activity_kcal: Some(0.),
            weight_goal_kg_per_week: Some(0.),
            ..Default::default()
        })?;
        t.log(DAY, "Lunch", 100.)?;
        t.other.add_activity(t.day, "Walk", 100, true)?;
        let set = |value: &Value| -> Result<()> {
            let (db, n) = (&t.other, value.as_f64().unwrap_or(0.));
            match method {
                "saveNote" => db.save_note(t.day, value.as_str().unwrap())?,
                "logWeight" | "deleteWeight" => db.log_weight(t.day, n, None)?,
                "logBodyFat" | "deleteBodyFat" => db.log_body_fat(t.day, n, None)?,
                "logSleep" | "deleteSleep" => db.log_sleep(t.day, n)?,
                "setSetting" => db.set_setting("water_target_ml", value.as_str().unwrap())?,
                "updateNutrientTarget" => {
                    dispatch(db, method, json!([{"nutrient_id":1087,"rda":n}]))?;
                }
                "setDailyMealTime" => {
                    dispatch(db, method, json!([DAY, "Lunch", value]))?;
                }
                "updateProfile" => {
                    db.update_profile(|profile| {
                        profile.age = Some(n as u32);
                        Ok(())
                    })?;
                }
                "updateDiaryEntryServing" => db.set_serving(1, 1., n, Some("g"))?,
                "moveDiaryEntry" => {
                    db.move_diary_entry(1, value.as_str().unwrap())?;
                }
                _ => {
                    db.update_activity(1, "Walk", n as i32, true)?;
                }
            }
            Ok(())
        };
        set(&shown)?;
        let opened = t.shown()?;
        set(&newer)?;
        let before = t.shown()?;
        assert_ne!(opened, before, "{method}: nothing changed elsewhere");
        assert_eq!(
            t.call(method, args(shown))?,
            json!({"ok":false,"changed":true,"error":"Changed elsewhere. Save again to replace."}),
            "{method}"
        );
        assert_eq!(t.shown()?, before, "{method} replaced it");
        // The page asks again without what it showed.
        let mut again = args(Value::Null);
        for part in again.as_array_mut().unwrap() {
            if let Some(part) = part.as_object_mut() {
                part.remove("seen");
                part.remove("previous");
            }
        }
        assert_eq!(t.call(method, again)?["ok"], true, "{method}");
        assert_ne!(t.shown()?, before, "{method} saved nothing");
        // Nor is anything asked when the page is up to date.
        set(&newer)?;
        if method != "moveDiaryEntry" {
            assert_eq!(t.call(method, args(newer))?["ok"], true, "{method}");
        }
    }
    Ok(())
}

#[test]
fn a_question_only_removes_what_it_showed() -> Result<()> {
    type Args = fn(Value) -> Value;
    let cases: [(&str, Args); 5] = [
        ("clearDay", |seen| json!([DAY, {"seen":seen}])),
        ("clonePreviousDay", |seen| json!([DAY, {"seen":seen}])),
        (
            "cloneDayToToday",
            |seen| json!([BEFORE, DAY, {"seen":seen}]),
        ),
        (
            "kitchenApply",
            |seen| json!([{"id":1,"date":DAY,"meal":null,"replace":true,"seen":seen}]),
        ),
        (
            "deleteDailyMeal",
            |seen| json!([DAY, "Lunch", {"cascade":true,"seen":seen}]),
        ),
    ];
    for (method, args) in cases {
        let t = two()?;
        t.log(BEFORE, "Lunch", 50.)?;
        t.log(DAY, "Lunch", 100.)?;
        t.call(
            "kitchenTemplate",
            json!([{"date":BEFORE,"name":"Usual","meal":null}]),
        )?;
        let seen = || -> Result<Value> {
            let day = t.call("day", json!([DAY, BEFORE]))?;
            let meals = day["tables"]["daily_meals"].as_array().unwrap();
            let lunch = meals.iter().find(|m| m["meal_name"] == "Lunch").unwrap();
            let revision = match method {
                "deleteDailyMeal" => &lunch["revision"],
                _ => &day["revision"],
            };
            assert!(revision.is_string());
            Ok(revision.clone())
        };
        let shown = seen()?;
        let unseen = t.log(DAY, "Lunch", 250.)?;
        assert_eq!(
            t.call(method, args(shown))?,
            json!({"ok":false,"changed":true,"error":"Changed elsewhere."}),
            "{method}"
        );
        assert!(t.rows()?.iter().any(|(id, _)| *id == unseen), "{method}");
        t.call(method, args(seen()?))?;
        assert!(t.rows()?.iter().all(|(id, _)| *id != unseen), "{method}");
    }
    Ok(())
}

#[test]
fn water_from_two_programs_adds_up() -> Result<()> {
    let t = two()?;
    t.other.log_water(t.day, 250)?;
    t.call("day", json!([DAY, DAY]))?;
    t.other.log_water(t.day, 500)?;
    t.call("addWater", json!([DAY, 250]))?;
    assert_eq!(t.other.water_on(t.day)?, 1000);
    t.call("addWater", json!([DAY, -300]))?;
    assert_eq!(t.other.water_on(t.day)?, 700);
    assert!(t.call("addWater", json!([DAY, 19_301])).is_err());
    t.call("addWater", json!([DAY, 19_300]))?;
    assert_eq!(t.other.water_on(t.day)?, 20_000);
    for _ in 0..3 {
        t.call("transferUndo", json!([]))?;
    }
    assert_eq!(t.other.water_on(t.day)?, 750);
    Ok(())
}

/// A newer program can upgrade the diary while this window is open.
#[test]
fn a_column_added_elsewhere_stops_neither_a_save_nor_undo() -> Result<()> {
    let t = two()?;
    let food = t.log(DAY, "Lunch", 100.)?.to_string();
    let walk = t.other.add_activity(t.day, "Walk", 100, true)?.to_string();
    t.other.log_water(t.day, 250)?;
    t.other.log_weight(t.day, 80., None)?;
    t.other.log_body_fat(t.day, 20., None)?;
    t.other.save_note(t.day, "Note")?;
    t.other.log_sleep(t.day, 7.)?;
    // The window makes its undo copies with its first save.
    t.call("setDailyMealTime", json!([DAY, "Lunch", "12:30"]))?;
    let tables = [
        "diary_entries",
        "daily_meals",
        "activity_entries",
        "water_log",
        "weight_log",
        "body_fat_log",
        "daily_notes",
        "sleep_log",
    ];
    for table in tables {
        t.other.conn().execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN later TEXT; UPDATE {table} SET later='kept';"
        ))?;
    }
    let kept = |deleted: bool| -> Result<Vec<i64>> {
        let mut rows = Vec::new();
        for table in tables {
            let sql = format!(
                "SELECT count(*) FROM {table} WHERE later='kept' AND (?1 OR deleted_at IS NULL)"
            );
            rows.push(t.other.conn().query_row(&sql, [deleted], |r| r.get(0))?);
        }
        Ok(rows)
    };
    let first = kept(false)?;
    assert!(first.iter().all(|rows| *rows > 0), "{first:?}");
    let before = t.shown()?;
    for (method, args) in [
        (
            "updateDiaryEntryServing",
            json!([{"id":food,"serving_qty":2,"gram_weight":200.}]),
        ),
        ("deleteDiaryEntry", json!([food])),
        ("setDailyMealTime", json!([DAY, "Lunch", "13:00"])),
        ("deleteDailyMeal", json!([DAY, "Lunch", {"cascade":true}])),
        (
            "updateActivity",
            json!([{"id":walk,"date":DAY,"name":"Run","kcal":200,"included":true,"duration_minutes":null}]),
        ),
        ("deleteActivity", json!([walk])),
        ("addWater", json!([DAY, 100])),
        ("addWater", json!([DAY, -100])),
        ("logWeight", json!([{"date":DAY,"weight":70}])),
        ("deleteWeight", json!([DAY])),
        ("logBodyFat", json!([{"date":DAY,"bodyFatPct":15}])),
        ("deleteBodyFat", json!([DAY])),
        ("saveNote", json!([DAY, "Other"])),
        ("logSleep", json!([DAY, 5])),
        ("deleteSleep", json!([DAY])),
    ] {
        t.call(method, args).context(method)?;
        let after = t.shown()?;
        assert_ne!(after, before, "{method} did nothing");
        t.call("transferUndo", json!([])).context(method)?;
        assert_eq!(t.shown()?, before, "{method}: undo");
        // A deleted row comes back with what it had there.
        assert_eq!(kept(false)?, first, "{method}: undo");
        t.call("transferRedo", json!([])).context(method)?;
        assert_eq!(t.shown()?, after, "{method}: redo");
        assert_eq!(kept(true)?, first, "{method}: redo");
        t.call("transferUndo", json!([])).context(method)?;
        assert_eq!(t.shown()?, before, "{method}: undo again");
    }
    Ok(())
}

#[test]
fn ordering_foods_keeps_a_move_made_elsewhere() -> Result<()> {
    let t = two()?;
    let [a, b, c] = [1., 2., 3.].map(|grams| t.log(DAY, "Lunch", grams).unwrap());
    let order = |id: i64, from: &str, to: &str, index: usize| {
        let moved = json!({"id":id.to_string(),"from":from,"to":to,"index":index});
        t.call("reorderMealEntries", json!([{"moved":moved}]))
    };
    t.call("day", json!([DAY, DAY]))?;
    t.other.move_diary_entry(c, "Dinner")?;
    order(a, "Lunch", "Lunch", 1)?;
    let at = |id: i64, meal: &str| (id, meal.to_owned());
    assert_eq!(t.rows()?, [at(b, "Lunch"), at(a, "Lunch"), at(c, "Dinner")]);
    assert_eq!(order(c, "Lunch", "Lunch", 0)?["changed"], true);
    assert_eq!(t.rows()?, [at(b, "Lunch"), at(a, "Lunch"), at(c, "Dinner")]);
    order(a, "Lunch", "Dinner", 0)?;
    assert_eq!(
        t.rows()?,
        [at(b, "Lunch"), at(a, "Dinner"), at(c, "Dinner")]
    );
    t.call("transferUndo", json!([]))?;
    assert_eq!(t.rows()?, [at(b, "Lunch"), at(a, "Lunch"), at(c, "Dinner")]);
    Ok(())
}

#[test]
fn a_corrected_activity_leaves_its_import() -> Result<()> {
    let t = two()?;
    let (_, walk) = t.imported()?;
    t.call(
        "updateActivity",
        json!([{"id":walk.to_string(),"date":DAY,"name":"Walk","kcal":80,"included":true,
            "duration_minutes":null,"previous":{"name":"Walk","kcal":100,"included":true,
                "duration_minutes":null,"activity_catalog_id":null}}]),
    )?;
    assert_eq!(t.other.daily_included_activity_kcal(t.day), 80);
    assert_eq!(t.still_imported("activity_entries")?, 0);
    t.call("transferUndo", json!([]))?;
    assert_eq!(t.still_imported("activity_entries")?, 1);
    Ok(())
}

#[test]
fn a_food_dragged_to_another_meal_leaves_its_import() -> Result<()> {
    let id = |t: &Two| t.imported().map(|(food, _)| food.to_string());
    let t = two()?;
    let food = id(&t)?;
    let moved = json!({"id":food,"from":"Lunch","to":"Dinner","index":0});
    t.call("reorderMealEntries", json!([{"moved":moved}]))?;
    assert_eq!(t.rows()?[0].1, "Dinner");
    assert_eq!(t.still_imported("diary_entries")?, 0);
    for (method, args) in [
        ("moveDiaryEntry", json!(["1", "Dinner"])),
        (
            "updateDiaryEntryServing",
            json!([{"id":"1","serving_qty":2,"serving_unit":"g","gram_weight":200}]),
        ),
    ] {
        let t = two()?;
        assert_eq!(id(&t)?, "1");
        t.call(method, args)?;
        assert_eq!(t.still_imported("diary_entries")?, 0, "{method}");
    }
    Ok(())
}

#[test]
fn a_meal_is_copied_into_the_one_with_the_same_name() -> Result<()> {
    for name in ["lunch", "LUNCH "] {
        let t = two()?;
        let id = t.log(BEFORE, "Lunch", 100.)?;
        // As an older version or an import could name it.
        t.other.ensure_daily_meals(BEFORE.parse()?)?;
        for sql in [
            "UPDATE daily_meals SET meal_name=?1 WHERE meal_name='Lunch'",
            "UPDATE diary_entries SET meal=?1",
        ] {
            t.other.conn().execute(sql, [name])?;
        }
        let source = t.call("transferDay", json!([BEFORE]))?;
        t.call(
            "transferApply",
            json!([{"source":source,"to":DAY,"cut":false,"slot":null,
                "meals":[name],"entries":[id.to_string()],"activities":[]}]),
        )?;
        assert_eq!(t.other.get_daily_meals(t.day)?, crate::food::DEFAULT_MEALS);
        assert_eq!(t.rows()?[0].1, "Lunch");
    }
    Ok(())
}

/// A day that can't be written can still be read.
#[test]
fn today_opens_whatever_the_disk_or_another_program_is_doing() -> Result<()> {
    for case in ["full", "read-only", "locked", "fine"] {
        let t = two()?;
        let today = chrono::Local::now().date_naive();
        t.other.save_profile(&crate::db::UserProfile {
            age: Some(40),
            sex: Some("female".into()),
            height_cm: Some(170.),
            ..Default::default()
        })?;
        t.other.log_weight(today, 70., None)?;
        t.log(&today.to_string(), "Lunch", 100.)?;
        match case {
            "full" => t.desktop.conn().execute_batch(
                "CREATE TEMP TRIGGER full BEFORE INSERT ON app_settings
                 BEGIN SELECT RAISE(ABORT, 'database or disk is full'); END;",
            )?,
            "read-only" => t.desktop.conn().execute_batch("PRAGMA query_only=ON")?,
            "locked" => t.other.conn().execute_batch("BEGIN IMMEDIATE")?,
            _ => (),
        }
        let started = std::time::Instant::now();
        let day = t.call("day", json!([today, today])).context(case)?;
        assert!(started.elapsed() < Duration::from_secs(10), "{case} waited");
        assert!(day["budget"].is_f64(), "{case}");
        let kept = t.desktop.setting(&format!("budget_snapshot/{today}"))?;
        let budget = day["budget"].as_f64().map(|n| n.to_string());
        assert_eq!(kept, budget.filter(|_| case == "fine"), "{case}");
    }
    Ok(())
}

#[test]
fn a_value_that_cannot_be_read_is_an_error() -> Result<()> {
    for (table, column) in [("weight_log", "weight"), ("sleep_log", "hours")] {
        let t = two()?;
        t.other.log_weight(t.day, 70., None)?;
        t.other.log_sleep(t.day, 7.)?;
        t.call("day", json!([DAY, BEFORE]))?;
        let sql = format!("UPDATE {table} SET {column}=x'00'");
        t.other.conn().execute(&sql, [])?;
        assert!(t.call("day", json!([DAY, BEFORE])).is_err(), "{table}");
    }
    Ok(())
}

#[test]
fn a_chart_gets_only_the_nutrients_it_shows() -> Result<()> {
    let t = two()?;
    let full = |ids: Value| t.call("history", json!([BEFORE, DAY, ids]));
    dispatch(
        &t.other,
        "createCustomFood",
        json!([{"date":DAY,"meal":"Lunch","description":"Beans","serving_name":"cup",
            "serving_weight_g":100,"serving_qty":1,
            "nutrients":{"1008":120,"1003":8,"1004":1,"1005":20,"1087":40,"1162":3}}]),
    )?;
    t.other.log_water(t.day, 300)?;
    let all = full(Value::Null)?;
    let some = full(json!(["1087"]))?;
    let (all, some) = (&all[1]["values"], &some[1]["values"]);
    assert_eq!(all["1162"], 3.0);
    let mut expected = all.clone();
    expected.as_object_mut().unwrap().remove("1162");
    assert_eq!(*some, expected);
    assert_eq!((&some["1087"], &some["water"]), (&json!(40.), &json!(300.)));
    Ok(())
}

#[test]
fn reading_never_waits_for_a_save_or_another_program() -> Result<()> {
    let t = two()?;
    t.log(DAY, "Lunch", 100.)?;
    let template = t.call(
        "kitchenTemplate",
        json!([{"date":DAY,"name":"Usual","meal":null}]),
    )?;
    t.call("kitchenDefault", json!([{"id":template}]))?;
    let session = Session::new(t.dir.path().to_owned());
    session.call("dataVersion", json!([]))?;
    let reads = [
        ("day", json!([DAY, DAY])),
        ("history", json!([BEFORE, DAY, ["1008"]])),
        ("search", json!(["soup"])),
        ("heldBarcodes", json!([["00036000291452"]])),
        ("transferDay", json!([DAY])),
        ("kitchenIndex", json!([DAY])),
    ];
    assert!(reads.iter().all(|(method, _)| only_reads(method)));
    t.other.conn().execute_batch("BEGIN IMMEDIATE")?;
    std::thread::scope(|scope| -> Result<()> {
        // Another program is writing, and this window's own save waits for it.
        let held = session.edits().lock().unwrap();
        let (send, done) = std::sync::mpsc::channel();
        let (session, reads) = (&session, &reads);
        scope.spawn(move || {
            for (method, args) in reads {
                let _ = send.send((*method, session.call(method, args.clone())));
            }
        });
        for (method, _) in reads {
            let (answered, answer) = done.recv_timeout(Duration::from_secs(15))?;
            assert_eq!(answered, *method);
            answer.context(answered)?;
        }
        drop(held);
        Ok(())
    })?;
    // Filling a blank day isn't worth a wait either.
    let started = std::time::Instant::now();
    let today = chrono::Local::now().date_naive();
    assert_eq!(session.call("kitchenAuto", json!([today]))?, false);
    assert!(started.elapsed() < Duration::from_secs(10));
    t.other.conn().execute_batch("ROLLBACK")?;
    assert_eq!(session.call("kitchenAuto", json!([today]))?, 1);
    assert_eq!(t.other.day_counts(today)?.foods, 1);
    Ok(())
}

#[test]
fn a_target_that_cannot_be_read_keeps_its_other_bound() -> Result<()> {
    let t = two()?;
    let calcium = crate::nutrition::CALCIUM;
    t.other.set_custom_target(calcium, Some(800.), Some(2000.));
    let conn = t.other.conn();
    conn.execute("UPDATE nutrient_targets SET rda='unreadable'", [])?;
    let saved = t.call(
        "updateNutrientTarget",
        json!([{"nutrient_id":calcium,"rda":850.}]),
    );
    let limit: Option<f64> = conn.query_row("SELECT ul FROM nutrient_targets", [], |r| r.get(0))?;
    assert_eq!(limit, Some(2000.), "{saved:?}");
    Ok(())
}

#[test]
fn every_amount_has_the_limits_all_clients_share() -> Result<()> {
    let t = two()?;
    let food = t.food;
    let form = json!({"age":40,"sex":"female","height_cm":170,"activity_level":"custom",
        "calorie_target":2000,"nutrition_mode":"macros","protein_pct":30,"carbs_pct":40,
        "fat_pct":30,"additional_activity_kcal":0,"weight_goal_kg_per_week":0,"tef_enabled":false});
    let save = |name: &str, n: f64| {
        let profile = |field: &str| {
            let mut form = form.clone();
            form[field] = json!(n);
            t.call("updateProfile", json!([form]))
        };
        match name {
            "grams" => t.call(
                "addDiaryEntry",
                json!([{"date":DAY,"meal":"Lunch","food_id":food,"serving_qty":1,"gram_weight":n}]),
            ),
            "foodNutrient" => t.call(
                "createCustomFood",
                json!([{"date":DAY,"meal":"Lunch","description":"Label","serving_name":"cup",
                    "serving_weight_g":100,"serving_qty":1,"nutrients":{"1093":n}}]),
            ),
            "age" => profile("age"),
            "heightCm" => profile("height_cm"),
            "calorieTarget" => profile("calorie_target"),
            "extraActivity" => profile("additional_activity_kcal"),
            "weeklyGoalKg" => profile("weight_goal_kg_per_week"),
            "nutrientTarget" => t.call(
                "updateNutrientTarget",
                json!([{"nutrient_id":1087,"rda":n}]),
            ),
            "weightKg" => t.call("logWeight", json!([{"date":DAY,"weight":n}])),
            "bodyFat" => t.call("logBodyFat", json!([{"date":DAY,"bodyFatPct":n}])),
            "sleepHours" => t.call("logSleep", json!([DAY, n])),
            "waterTargetMl" => t.call("setSetting", json!(["water_target_ml", n.to_string()])),
            "activityKcal" => t.call(
                "addActivity",
                json!([{"date":DAY,"name":"Walk","kcal":n,"included":true}]),
            ),
            _ => unreachable!(),
        }
    };
    let shared: Value = serde_json::from_str(include_str!("../../tests/fixtures/numbers.json"))?;
    for name in [
        "grams",
        "foodNutrient",
        "age",
        "heightCm",
        "calorieTarget",
        "extraActivity",
        "weeklyGoalKg",
        "nutrientTarget",
        "weightKg",
        "bodyFat",
        "sleepHours",
        "waterTargetMl",
        "activityKcal",
    ] {
        let [mut least, most] = [0, 1].map(|i| shared["limits"][name][i].as_f64().unwrap());
        if name == "bodyFat" {
            least = 0.1; // Nobody measures 0.
        }
        for n in [least, most] {
            save(name, n).with_context(|| format!("{name} {n}"))?;
        }
        let before = t.shown()?;
        for n in [least - 0.5, most + 1.] {
            assert!(save(name, n).is_err(), "{name} {n}");
        }
        assert_eq!(t.shown()?, before, "{name}");
    }

    // What is stored already stays, whatever it is, until it is changed.
    let conn = t.other.conn();
    conn.execute("UPDATE user_profile SET height_cm=30", [])?;
    let mut form = form;
    form["editedFields"] = json!(["age"]);
    form["height_cm"] = json!(30);
    t.call("updateProfile", json!([form]))?;
    assert_eq!(t.other.get_profile()?.height_cm, Some(30.));
    form["editedFields"] = json!(["height_cm"]);
    form["height_cm"] = json!(31);
    assert!(t.call("updateProfile", json!([form])).is_err());
    Ok(())
}

#[test]
fn every_failed_save_is_reported_and_changes_nothing() -> Result<()> {
    let prepare = |t: &Two| -> Result<()> {
        let day = t.day;
        t.log(DAY, "Lunch", 100.)?;
        t.log(BEFORE, "Lunch", 50.)?;
        t.other.add_activity(day, "Walk", 100, true)?;
        t.other.log_weight(day, 80., None)?;
        t.other.log_body_fat(day, 20., None)?;
        t.other.log_sleep(day, 7.)?;
        t.other.save_note(day, "Note")?;
        t.other.log_water(day, 250)?;
        t.other.set_custom_target(1087, Some(800.), None);
        Ok(())
    };
    let t = two()?;
    prepare(&t)?;
    let food = t.food;
    let calls = [
        (
            "addDiaryEntry",
            json!([{"date":DAY,"meal":"Lunch","food_id":food,"serving_qty":1,"serving_unit":"g","gram_weight":1.}]),
        ),
        (
            "addQuickCalories",
            json!([{"date":DAY,"meal":"Lunch","kcal":100}]),
        ),
        (
            "createCustomFood",
            json!([{"date":DAY,"meal":"Lunch","description":"New","serving_name":"cup","serving_weight_g":10.,"serving_qty":1,"nutrients":{"1008":10}}]),
        ),
        (
            "updateDiaryEntryServing",
            json!([{"id":"1","serving_qty":2,"gram_weight":200.}]),
        ),
        ("deleteDiaryEntry", json!(["1"])),
        ("moveDiaryEntry", json!(["1", "Dinner"])),
        (
            "reorderMealEntries",
            json!([{"moved":{"id":"1","from":"Lunch","to":"Dinner","index":0}}]),
        ),
        ("addDailyMeal", json!([DAY, "Tea"])),
        (
            "renameDailyMeal",
            json!([{"date":DAY,"oldName":"Lunch","newName":"Noon"}]),
        ),
        ("deleteDailyMeal", json!([DAY, "Lunch", {"cascade":true}])),
        ("setDailyMealTime", json!([DAY, "Lunch", "12:30"])),
        ("addWater", json!([DAY, 250])),
        ("addWater", json!([DAY, -250])),
        (
            "addActivity",
            json!([{"date":DAY,"name":"Run","kcal":10,"included":true}]),
        ),
        ("deleteActivity", json!(["1"])),
        ("logWeight", json!([{"date":DAY,"weight":70}])),
        ("deleteWeight", json!([DAY])),
        ("logBodyFat", json!([{"date":DAY,"bodyFatPct":15}])),
        ("deleteBodyFat", json!([DAY])),
        ("logSleep", json!([DAY, 5])),
        ("deleteSleep", json!([DAY])),
        ("saveNote", json!([DAY, "Other"])),
        ("copyPreviousDay", json!([DAY])),
        ("clonePreviousDay", json!([DAY])),
        ("clearDay", json!([DAY])),
        (
            "updateNutrientTarget",
            json!([{"nutrient_id":1087,"rda":900}]),
        ),
        ("resetAllNutrientTargets", json!([])),
        ("setSetting", json!(["water_target_ml", "2000"])),
        (
            "kitchenTemplate",
            json!([{"date":DAY,"name":"Usual","meal":null}]),
        ),
    ];
    let before = t.shown()?;
    for kind in ["locked", "read-only"] {
        t.desktop.conn().busy_timeout(Duration::ZERO)?;
        if kind == "locked" {
            t.other.conn().execute_batch("BEGIN IMMEDIATE")?;
        } else {
            t.desktop.conn().execute_batch("PRAGMA query_only=ON")?;
        }
        for (method, args) in &calls {
            let said = t.call(method, args.clone());
            assert!(said.is_err(), "{kind} {method}: {said:?}");
        }
        if kind == "locked" {
            t.other.conn().execute_batch("ROLLBACK")?;
        }
        t.desktop.conn().execute_batch("PRAGMA query_only=OFF")?;
        assert_eq!(t.shown()?, before, "{kind} changed the day");
    }
    // The same calls all work once the cause is gone, so none was invalid.
    for (method, args) in calls {
        let t = two()?;
        prepare(&t)?;
        assert_eq!(t.food, food);
        t.call(method, args).context(method)?;
        if method != "kitchenTemplate" {
            assert_ne!(t.shown()?, before, "{method} did nothing");
        }
    }
    Ok(())
}

/// Unknown stays unknown and totals agree with the terminal's.
#[test]
fn desktop_and_terminal_agree_on_a_mixed_day() -> Result<()> {
    let t = two()?;
    let day = t.day;
    let mystery = t
        .other
        .create_custom_food("Mystery", 33.3, 1.25, 4.45, 0.05)?;
    t.other.conn().execute(
        "DELETE FROM food_nutrients WHERE food_id=?1 AND nutrient_id=1005",
        [mystery],
    )?;
    for (food, grams) in [(t.food, 133.7), (mystery, 87.65), (t.food, 0.333)] {
        t.other
            .add_diary_entry(day, "Lunch", food, 1., None, grams)?;
    }
    let totals = t.other.daily_macro_totals(day)?;
    let view = t.call("day", json!([DAY, BEFORE]))?;
    let rows = view["tables"]["diary_entries"].as_array().unwrap();
    let amount = |nutrient: &str| -> f64 {
        rows.iter()
            .map(|r| {
                let per_100 = &view["catalog"][r["food_id"].to_string()]["nutrients"][nutrient];
                per_100.as_f64().unwrap_or(0.) * r["gram_weight"].as_f64().unwrap() / 100.
            })
            .sum()
    };
    for (nutrient, terminal) in [
        ("1008", totals.calories),
        ("1003", totals.protein),
        ("1005", totals.carbs),
        ("1004", totals.fat),
    ] {
        assert!(terminal > 0. && (terminal - amount(nutrient)).abs() < 1e-9);
    }
    Ok(())
}
