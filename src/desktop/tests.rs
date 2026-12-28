use super::*;
use chrono::Local;

const DAY: &str = "2043-04-18";
const NEXT: &str = "2043-04-19";

fn custom(day: &str) -> Value {
    json!([{"date":day, "meal":"Breakfast", "description":"Example test cereal",
            "brand":"Example brand", "serving_name":"bowl", "serving_weight_g":60,
            "serving_qty":2, "nutrients":{"1008":250, "1003":0, "1004":5}}])
}

#[test]
fn concurrent_appends_take_the_next_position_after_a_pending_write() -> Result<()> {
    use std::sync::{mpsc, OnceLock};
    use std::time::Duration;

    // Observe the second writer actually waiting on the first transaction.
    // No assumption about the speed of the test machine is needed.
    static WAITING: OnceLock<mpsc::Sender<()>> = OnceLock::new();
    let (send, receive) = mpsc::channel();
    WAITING.set(send).unwrap();
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().to_path_buf();
    let first = Database::open(Some(&path))?;
    let mut second = Database::open(Some(&path))?;
    let food = first.create_custom_food("Sample", 100., 1., 1., 1.)?;
    let date = DAY.parse()?;
    second.conn.busy_handler(Some(|attempt| {
        if attempt == 0 {
            let _ = WAITING.get().unwrap().send(());
        }
        std::thread::sleep(Duration::from_millis(5));
        attempt < 4000
    }))?;
    let tx = first.conn.unchecked_transaction()?;
    first.add_diary_entry(date, "Dinner", food, 1., None, 100.)?;
    let writer =
        std::thread::spawn(move || second.add_diary_entry(date, "Dinner", food, 2., None, 200.));
    receive.recv_timeout(Duration::from_secs(20))?;
    tx.commit()?;
    writer.join().unwrap()?;
    let positions: i64 = first.conn.query_row(
        "SELECT COUNT(DISTINCT sort_order) FROM diary_entries WHERE date=?1",
        [DAY],
        |row| row.get(0),
    )?;
    assert_eq!(positions, 2);
    Ok(())
}

#[test]
fn first_launch_and_reopening_share_a_real_tui_diary() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().to_path_buf();
    let db = Database::open(Some(&path))?;
    initialize(&db)?;
    let count = db.food_count();
    assert!(count > 13000);
    let hits = dispatch(&db, "search", json!(["apple", 8]))?;
    assert!(hits.as_array().is_some_and(|items| items.len() == 8));
    let food_id = &hits[0]["id"];
    let food = dispatch(&db, "foods", json!([[food_id]]))?;
    assert_eq!(hits[0]["kcal"], food[0]["nutrients"]["1008"]);
    dispatch(
        &db,
        "addDiaryEntry",
        json!([{"date":DAY,"meal":"Lunch","food_id":food_id,
        "serving_qty":80,"serving_unit":"g","gram_weight":80}]),
    )?;
    drop(db);
    let db = Database::open(Some(&path))?;
    initialize(&db)?;
    assert_eq!(db.food_count(), count);
    let day = dispatch(&db, "day", json!([DAY]))?;
    let tui = db.get_diary_entries(DAY.parse()?)?;
    assert_eq!(tui.len(), 1);
    assert_eq!(json!(tui[0].food_id), *food_id);
    assert_eq!(day["tables"]["diary_entries"][0]["food_id"], *food_id);
    assert_eq!(day["catalog"][tui[0].food_id.to_string()], food[0]);
    assert!(day["revision"].is_string());
    assert_eq!(
        day["revision"],
        dispatch(&db, "transferDay", json!([DAY]))?["revision"]
    );
    Ok(())
}

#[test]
fn daily_budget_is_local_to_the_logged_day_and_preserves_gaps() -> Result<()> {
    let db = Database::open_in_memory()?;
    let today = Local::now().date_naive();
    let yesterday = today.pred_opt().unwrap();
    let start = yesterday.pred_opt().unwrap();
    let mut profile = db.get_profile()?;
    profile.activity_level = Some("custom".into());
    profile.calorie_target = Some(2000);
    profile.tef_enabled = true;
    db.save_profile(&profile)?;
    for date in [today, yesterday] {
        dispatch(&db, "createCustomFood", custom(&date.to_string()))?;
        dispatch(&db, "day", json!([date, today]))?;
    }
    let range = || dispatch(&db, "history", json!([start, today]));
    let history = range()?;
    assert_eq!(history[0]["values"], json!({}));
    assert!(history[1]["values"].get("budget").is_none());
    assert_eq!(history[1]["values"]["estimated_budget"], 2001.0);
    assert_eq!(history[2]["values"]["budget"], 2001.0);
    profile.calorie_target = Some(2400);
    db.save_profile(&profile)?;
    dispatch(&db, "day", json!([yesterday, today]))?;
    assert_eq!(range()?[2]["values"]["budget"], 2001.0);
    dispatch(&db, "day", json!([today, today]))?;
    assert_eq!(range()?[2]["values"]["budget"], 2401.0);
    assert_eq!(
        dispatch(&db, "measurements", json!([start, today]))?,
        json!([])
    );
    Ok(())
}

#[test]
fn barcode_search_includes_both_typed_readings_but_keeps_explicit_codes_exact() -> Result<()> {
    let db = Database::open_in_memory()?;
    for (name, code) in [("UPC cereal", "01234558"), ("EAN cereal", "00000001234558")] {
        let mut food = custom(DAY);
        food[0]["description"] = json!(name);
        food[0]["gtin"] = json!(code);
        dispatch(&db, "createCustomFood", food)?;
    }
    let hits = dispatch(&db, "search", json!(["01234558"]))?;
    assert_eq!(hits.as_array().unwrap().len(), 2);
    for (query, id) in [("012345000058", -1), ("00000001234558", -2)] {
        let hits = dispatch(&db, "search", json!([query]))?;
        assert_eq!(hits.as_array().unwrap().len(), 1);
        assert_eq!(hits[0]["id"], id);
    }
    Ok(())
}

#[test]
fn barcode_is_optional_and_checked_before_custom_food_is_saved() -> Result<()> {
    let db = Database::open_in_memory()?;
    let mut new_food = custom(DAY);
    new_food[0]["gtin"] = json!("036000291453");
    assert!(dispatch(&db, "createCustomFood", new_food.clone()).is_err());
    new_food[0]["gtin"] = json!("036000291452");
    dispatch(&db, "createCustomFood", new_food)?;
    let hits = dispatch(&db, "search", json!(["0036000291452"]))?;
    assert_eq!(hits[0]["id"], -1);
    assert_eq!(hits[0]["brand"], "Example brand");
    assert_eq!(hits[0]["previous"]["serving_qty"], 2.0);
    assert_eq!(hits[0]["previous"]["gram_weight"], 120.0);
    assert_eq!(hits[0]["default_portion"]["description"], "bowl");
    assert_eq!(hits[0]["default_portion"]["gram_weight"], 60.0);
    assert_eq!(db.search_foods("test cereal", 10).len(), 1);
    let mut item = dispatch(&db, "kitchenItem", json!([{"id":-1}]))?;
    assert_eq!(item["gtin"], "00036000291452");
    item.as_object_mut().unwrap().remove("gtin");
    item["description"] = json!("New cereal");
    let id = dispatch(&db, "kitchenSave", json!([item]))?;
    let mut next = dispatch(&db, "kitchenItem", json!([{"id":id}]))?;
    assert_eq!(next["gtin"], "00036000291452");
    assert_eq!(db.search_foods("036000291452", 10)[0].1, "New cereal");
    next["gtin"] = json!("");
    dispatch(&db, "kitchenSave", json!([next]))?;
    assert!(db.search_foods("036000291452", 10).is_empty());
    Ok(())
}

#[test]
fn a_packaged_food_is_saved_once_and_logged_by_any_amount() -> Result<()> {
    let db = Database::open_in_memory()?;
    let log = |change: &dyn Fn(&mut Value)| {
        let mut food = custom(DAY);
        food[0]["gtin"] = json!("00036000291452");
        food[0]["logged"] = json!({"serving_unit":null, "gram_weight":35});
        change(&mut food[0]);
        dispatch(&db, "createCustomFood", food)
    };
    let saved = |sql: &str| -> Result<i64> { Ok(db.conn().query_row(sql, [], |row| row.get(0))?) };
    let foods = || saved("SELECT COUNT(*) FROM foods WHERE is_custom=1");
    // Nothing of a label is kept when its amount is refused.
    for amount in [json!(0), json!(-5), json!("35"), json!(null)] {
        assert!(log(&|food| food["logged"]["gram_weight"] = amount.clone()).is_err());
    }
    assert_eq!(foods()?, 0);

    let first = log(&|_| {})?;
    let again = log(&|food| food["logged"] = json!({"serving_unit":"bowl", "gram_weight":120}))?;
    assert_eq!(first["customFoodId"], again["customFoodId"]);
    assert_eq!(foods()?, 1);
    let day = dispatch(&db, "day", json!([DAY, DAY]))?;
    let logs = day["tables"]["diary_entries"].as_array().unwrap();
    let amounts: Vec<_> = logs.iter().map(|log| &log["gram_weight"]).collect();
    assert_eq!(amounts, [&json!(35.0), &json!(120.0)]);
    // The label's own serving is there the next time.
    let hits = dispatch(&db, "search", json!(["036000291452"]))?;
    assert_eq!(hits[0]["default_portion"]["gram_weight"], 60.0);

    let codes = json!([["00036000291452", "04006381333931"]]);
    let held = dispatch(&db, "heldBarcodes", codes)?;
    assert_eq!(held, json!(["00036000291452"]));

    // A label that changed is another food, and leaves the first as it was.
    let changed = log(&|food| food["nutrients"]["1008"] = json!(260))?;
    assert_ne!(changed["customFoodId"], first["customFoodId"]);
    assert_eq!(foods()?, 2);
    Ok(())
}

#[test]
fn quick_calories_are_atomic_reusable_and_undoable() -> Result<()> {
    let db = Database::open_in_memory()?;
    let add = |meal: &str, kcal: f64| {
        dispatch(
            &db,
            "addQuickCalories",
            json!([{"date":DAY,"meal":meal,"kcal":kcal}]),
        )
    };
    assert!(add("Missing meal", 120.).is_err());
    assert!(add("Lunch", 0.).is_err());
    db.conn().execute_batch(
        "CREATE TRIGGER refused BEFORE INSERT ON diary_entries
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )?;
    assert!(add("Lunch", 120.).is_err());
    assert_eq!(db.food_count(), 0);
    db.conn().execute_batch("DROP TRIGGER refused")?;
    add("Lunch", 120.)?;
    add("Dinner", 377.5)?;
    let rows = || db.get_diary_entries(DAY.parse()?);
    let entries = rows()?;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].food_id, entries[1].food_id);
    let second = entries.iter().find(|e| e.meal == "Dinner").unwrap();
    assert_eq!(second.serving_unit.as_deref(), Some("kcal"));
    assert_eq!(second.calories, Some(377.5));
    assert!(second.protein.is_none());
    dispatch(&db, "transferUndo", json!([]))?;
    assert_eq!(rows()?.len(), 1);
    dispatch(&db, "transferRedo", json!([]))?;
    assert_eq!(rows()?.len(), 2);
    Ok(())
}

#[test]
fn search_batches_previous_servings_and_distinguishes_unlogged_labels() -> Result<()> {
    let db = Database::open_in_memory()?;
    let first = db.insert_labelled_food(
        "Cereal box",
        [None; 7],
        Some(("scoop", 40.0)),
        Some("036000291452"),
    )?;
    let second = db.create_custom_food("Cereal flakes", 0.0, 0.0, 0.0, 0.0)?;
    let scan = || dispatch(&db, "search", json!(["036000291452"]));
    let unlogged = scan()?;
    assert!(unlogged[0]["previous"].is_null());
    assert_eq!(unlogged[0]["default_portion"]["gram_weight"], 40.0);
    db.add_diary_entry(NEXT.parse()?, "Lunch", first, 1.0, Some("scoop"), 40.0)?;
    db.add_diary_entry(NEXT.parse()?, "Dinner", first, 1.5, Some("scoop"), 60.0)?;
    db.add_diary_entry(DAY.parse()?, "Breakfast", first, 2.0, Some("scoop"), 80.0)?;
    db.add_diary_entry(DAY.parse()?, "Lunch", second, 22.0, Some("g"), 22.0)?;
    let retired = db.add_diary_entry(NEXT.parse()?, "Dinner", second, 42.0, Some("g"), 42.0)?;
    dispatch(&db, "deleteDiaryEntry", json!([retired]))?;
    let search = dispatch(&db, "search", json!(["cereal"]))?;
    let hits = search.as_array().unwrap();
    assert_eq!(hits.len(), 2);
    let by_id = |id| &hits.iter().find(|row| row["id"] == id).unwrap()["previous"];
    assert_eq!(by_id(first), &scan()?[0]["previous"]);
    assert_eq!(by_id(first)["serving_qty"], 1.5);
    assert_eq!(by_id(first)["serving_unit"], "scoop");
    assert_eq!(by_id(first)["gram_weight"], 60.0);
    assert_eq!(by_id(second)["gram_weight"], 22.0);
    Ok(())
}

/// USDA keeps the number of a portion apart from its name: 4 and "oz".
#[test]
fn a_catalog_portion_has_its_number_wherever_it_is_named() -> Result<()> {
    let db = Database::open_in_memory()?;
    db.conn().execute_batch(
        "INSERT INTO food_sources (id, code, name) VALUES (1, 'sr_legacy', 'USDA SR Legacy');
         INSERT INTO foods (id, description, source_id) VALUES (7, 'Cottage cheese', 1);
         INSERT INTO food_portions (food_id, amount, unit, gram_weight, description) VALUES
             (7, 4, 'undetermined', 113, 'oz'), (7, 1, 'undetermined', 226, 'cup');",
    )?;
    Database::rebuild_fts(db.conn())?;
    let portions = &dispatch(&db, "foods", json!([[7]]))?[0]["portions"];
    assert_eq!(portions[0]["description"], "4 oz");
    assert_eq!(portions[0]["gram_weight"], 113.0);
    assert_eq!(portions[1]["description"], "cup");

    // Logged before the number was shown.
    let entry = db.add_diary_entry(DAY.parse()?, "Lunch", 7, 2.0, Some("oz"), 226.0)?;
    let shown = || -> Result<Value> {
        let mut day = dispatch(&db, "day", json!([DAY]))?;
        Ok(day["tables"]["diary_entries"][0].take())
    };
    let serving = json!({"serving_qty":2.0,"serving_unit":"4 oz","gram_weight":226.0});
    let row = shown()?;
    for field in ["serving_qty", "serving_unit", "gram_weight"] {
        assert_eq!(row[field], serving[field], "{field}");
    }
    assert_eq!(
        dispatch(&db, "search", json!(["cottage"]))?[0]["previous"],
        serving
    );
    let frequent = dispatch(&db, "getFrequentFoodIds", json!([2, 15, DAY, "portions"]))?;
    assert_eq!(frequent[0]["previous"], serving);

    // The page sends back what it showed.
    dispatch(
        &db,
        "updateDiaryEntryServing",
        json!([{"id":entry,"serving_qty":3,"serving_unit":"4 oz","gram_weight":339,"seen":serving}]),
    )?;
    assert_eq!(shown()?["gram_weight"], 339.0);
    Ok(())
}

/// A supplement label gives the amounts of one serving and no usable weight.
#[test]
fn a_supplement_is_counted_in_servings() -> Result<()> {
    let db = Database::open_in_memory()?;
    crate::import::bundled::ensure_nutrient_definitions(db.conn())?;
    // One from the catalog, one that came with a synced diary, and a food that
    // only has the same portion name.
    db.conn().execute_batch(
        "INSERT INTO food_sources (id, code, name) VALUES (1, 'dsld', 'Labels');
         INSERT INTO foods (id, description, source_id, is_custom) VALUES
             (7, 'Whey isolate', 1, 0), (-7, 'Whey copy', NULL, 1), (-8, 'Whey soup', NULL, 1);
         INSERT INTO food_nutrients (food_id, nutrient_id, amount)
             SELECT id, 1003, 24 FROM foods;
         INSERT INTO food_portions (food_id, amount, unit, gram_weight, description) VALUES
             (7, 1, 'label serving', 100, '1 serving'),
             (-7, 1, 'label serving', 100, '1 serving'),
             (-8, 1, 'serving', 200, '1 serving');",
    )?;
    Database::rebuild_fts(db.conn())?;
    let found = dispatch(&db, "search", json!(["whey"]))?;
    let hit = |id: i64| {
        let mut hits = found.as_array().unwrap().iter();
        hits.find(|hit| hit["id"] == id).unwrap()
    };
    for (id, wanted) in [(7, true), (-7, true), (-8, false)] {
        assert_eq!(hit(id)["per_serving"], wanted);
        assert_eq!(hit(id)["default_portion"]["description"], "1 serving");
    }

    // By weight, before there was a serving.
    let day = DAY.parse()?;
    let entry = db.add_diary_entry(day, "Lunch", 7, 50.0, Some("g"), 50.0)?;
    db.add_diary_entry(day, "Lunch", -8, 1.0, Some("1 serving"), 200.0)?;
    let serving = json!({"serving_qty":0.5,"serving_unit":"1 serving","gram_weight":50.0});
    let shown = || -> Result<Value> {
        let mut day = dispatch(&db, "day", json!([DAY]))?;
        Ok(day["tables"]["diary_entries"][0].take())
    };
    for field in ["serving_qty", "serving_unit", "gram_weight"] {
        assert_eq!(shown()?[field], serving[field], "{field}");
    }
    let foods = dispatch(&db, "foods", json!([[7]]))?;
    assert_eq!(foods[0]["portions"][0]["unit"], "label serving");
    let frequent = dispatch(&db, "getFrequentFoodIds", json!([2, 15, DAY, "portions"]))?;
    let of = |id: i64| {
        let mut foods = frequent.as_array().unwrap().iter();
        foods.find(|food| food["id"] == id).unwrap()
    };
    assert_eq!(of(7)["previous"], serving);
    assert_eq!(of(7)["per_serving"], true);
    assert_eq!(of(-8)["per_serving"], false);
    let copied = dispatch(&db, "transferDay", json!([DAY]))?;
    let lunch = copied["meals"].as_array().unwrap().iter();
    let items = lunch.flat_map(|meal| meal["items"].as_array().unwrap());
    let servings: Vec<_> = items.map(|item| item["servings"].clone()).collect();
    assert_eq!(servings, [json!(0.5), json!(null)]);

    dispatch(
        &db,
        "updateDiaryEntryServing",
        json!([{"id":entry,"serving_qty":2,"serving_unit":"1 serving","gram_weight":200,"seen":serving}]),
    )?;
    assert_eq!(shown()?["gram_weight"], 200.0);
    dispatch(&db, "kitchenTemplate", json!([{"date":DAY,"name":"Shake"}]))?;
    let library = dispatch(&db, "kitchenIndex", json!([DAY]))?;
    let items = &library["templates"][0]["items"];
    assert_eq!(items[0]["servings"], 2.0);
    assert!(items[1]["servings"].is_null());

    // Correcting the copy keeps it a label serving.
    let mut form = dispatch(&db, "kitchenItem", json!([{"id":-7}]))?;
    assert_eq!(form["per_serving"], true);
    form["description"] = json!("Whey, vanilla");
    let id = dispatch(&db, "kitchenSave", json!([form]))?;
    let saved = dispatch(&db, "kitchenItem", json!([{"id":id}]))?;
    assert_eq!(saved["per_serving"], true);
    assert_eq!(saved["description"], "Whey, vanilla");
    assert_eq!(saved["nutrients"]["1003"], 24.0);
    let soup = dispatch(&db, "kitchenItem", json!([{"id":-8}]))?;
    assert_eq!(soup["per_serving"], false);
    Ok(())
}

#[test]
fn food_portions_unknown_vs_zero_and_edited_history() -> Result<()> {
    let db = Database::open_in_memory()?;
    let reply = dispatch(&db, "createCustomFood", custom(DAY))?;
    let id = reply["customFoodId"].as_str().unwrap();
    let rows = dispatch(&db, "search", json!(["test cereal"]))?;
    assert_eq!(rows[0]["id"].as_i64(), Some(-1));
    assert_eq!(rows[0]["brand"], "Example brand");
    assert_eq!(rows[0]["protein"], 0.0);
    assert!(rows[0]["carbs"].is_null());
    let snapshot = dispatch(&db, "day", json!([DAY]))?;
    assert_eq!(snapshot["catalog"][id]["portions"][0]["gram_weight"], 60.0);
    assert_eq!(snapshot["tables"]["diary_entries"][0]["gram_weight"], 120.0);
    let entry = &snapshot["tables"]["diary_entries"][0]["id"];
    dispatch(
        &db,
        "updateDiaryEntryServing",
        json!([{"id":entry,"serving_qty":0.5,"gram_weight":30}]),
    )?;
    assert_eq!(db.diary_entry(1)?.serving_unit.as_deref(), Some("bowl"));
    let history = dispatch(&db, "history", json!([DAY, NEXT]))?;
    assert_eq!(history[0]["values"]["1008"], 75.0);
    assert_eq!(history[0]["values"]["1003"], 0.0);
    assert!(history[0]["values"].get("1005").is_none());
    assert_eq!(history[1], json!({"date":NEXT, "values":{}}));
    dispatch(&db, "deleteDiaryEntry", json!([entry]))?;
    assert_eq!(dispatch(&db, "dates", json!([DAY, NEXT]))?, json!([]));
    assert_eq!(
        dispatch(&db, "history", json!([DAY, NEXT]))?[0]["values"],
        json!({})
    );
    let today = Local::now().date_naive();
    dispatch(
        &db,
        "addDiaryEntry",
        json!([{"date":today, "meal":"Breakfast",
        "food_id":-1,"serving_qty":1, "gram_weight":60}]),
    )?;
    assert_eq!(dispatch(&db, "getFrequentFoodIds", json!([]))?, json!([-1]));
    db.delete_custom_food(-1)?;
    assert!(dispatch(&db, "day", json!([today]))?["catalog"][id].is_object());
    assert_eq!(dispatch(&db, "foods", json!([[-1]]))?, json!([]));
    Ok(())
}

#[test]
fn frequent_servings_use_latest_live_portion_within_local_dates() -> Result<()> {
    let db = Database::open_in_memory()?;
    dispatch(&db, "createCustomFood", custom(DAY))?;
    let day = DAY.parse()?;
    let next = NEXT.parse()?;
    db.add_diary_entry(next, "Lunch", -1, 1.0, None, 20.0)?;
    db.add_diary_entry(next, "Dinner", -1, 0.25, Some("cup"), 42.5)?;
    db.add_diary_entry(day, "Lunch", -1, 2.0, None, 22.0)?;
    let frequent = || dispatch(&db, "getFrequentFoodIds", json!([2, 15, NEXT, "portions"]));
    let items = frequent()?;
    assert_eq!(items.as_array().unwrap().len(), 1);
    assert_eq!(items[0]["brand"], "Example brand");
    assert_eq!(items[0]["id"], -1);
    assert_eq!(items[0]["kcal"], 250.0);
    assert!(items[0]["carbs"].is_null());
    assert_eq!(
        items[0]["previous"],
        json!({"serving_qty":0.25,"serving_unit":"cup","gram_weight":42.5})
    );
    dispatch(&db, "deleteDiaryEntry", json!(["3"]))?;
    assert_eq!(frequent()?[0]["previous"]["gram_weight"], 20.0);
    let prior = dispatch(&db, "getFrequentFoodIds", json!([1, 15, DAY, "portions"]))?;
    assert_eq!(prior[0]["previous"]["gram_weight"], 22.0);
    db.delete_custom_food(-1)?;
    assert_eq!(frequent()?, json!([]));
    Ok(())
}

#[test]
fn invalid_food_rolls_back_and_settings_are_scoped() -> Result<()> {
    let db = Database::open_in_memory()?;
    let mut invalid = custom(DAY);
    invalid[0]["nutrients"]["999999"] = json!(23);
    assert!(dispatch(&db, "createCustomFood", invalid).is_err());
    assert_eq!(db.food_count(), 0);
    assert!(db.get_diary_entries(DAY.parse()?)?.is_empty());
    db.set_setting("other_local_pref", "private")?;
    assert!(dispatch(&db, "getSetting", json!(["other_local_pref"])).is_err());
    assert!(dispatch(&db, "setSetting", json!(["other_local_pref", "changed"])).is_err());
    assert_eq!(dispatch(&db, "day", json!([DAY]))?["settings"], json!({}));
    for (method, args) in [
        ("day", json!(["2026-02-29"])),
        ("measurements", json!([NEXT, DAY])),
        ("history", json!(["1900-01-01", NEXT])),
        ("saveNote", json!([DAY, 123])),
        ("logSleep", json!([DAY, -1])),
        ("logWeight", json!([{"date":DAY, "weight":-1}])),
        ("logBodyFat", json!([{"date":DAY, "bodyFatPct":101}])),
        ("addWater", json!([DAY, 0.5])),
        ("setSetting", json!(["water_target_ml", "NaN"])),
        ("unknown", json!([])),
    ] {
        assert!(dispatch(&db, method, args).is_err(), "{method}");
    }
    Ok(())
}

#[test]
fn meal_time_is_optional_and_follows_the_meal_not_the_position() -> Result<()> {
    let db = Database::open_in_memory()?;
    let day = |date| dispatch(&db, "day", json!([date]));
    let meals = |date| -> Result<Value> { Ok(day(date)?["tables"]["daily_meals"].take()) };
    let set_time = |args| dispatch(&db, "setDailyMealTime", args);
    let before = meals(DAY)?;
    assert!(before[0]["meal_time"].is_null());
    for bad in [
        json!([DAY, "Breakfast", "24:00"]),
        json!([DAY, "Breakfast", "12:60"]),
        json!([DAY, "Breakfast", "9:30"]),
        json!([DAY, "Breakfast", 930]),
        json!([DAY, "Breakfast"]),
        json!([DAY, "Missing", "12:00"]),
    ] {
        assert!(set_time(bad).is_err());
    }
    assert_eq!(db.day_counts(DAY.parse()?)?.meals, 0);
    set_time(json!([DAY, "Breakfast", "00:00"]))?;
    assert_eq!(meals(DAY)?[0]["meal_time"], "00:00");
    assert!(meals(NEXT)?[0]["meal_time"].is_null());
    set_time(json!([DAY, "Breakfast", "23:59"]))?;
    set_time(json!([DAY, "Lunch", "12:30"]))?;
    assert_eq!(meals(DAY)?[0]["meal_time"], "23:59");
    dispatch(
        &db,
        "reorderDailyMeals",
        json!([{"date":DAY, "orderedMealNames":["Lunch","Breakfast","Dinner","Snacks"]}]),
    )?;
    dispatch(
        &db,
        "renameDailyMeal",
        json!([{"date":DAY, "oldName":"Breakfast", "newName":"Brunch"}]),
    )?;
    let after = meals(DAY)?;
    assert_eq!(after[0]["meal_time"], "12:30");
    assert_eq!(after[1]["meal_name"], "Brunch");
    assert_eq!(after[1]["meal_time"], "23:59");
    set_time(json!([DAY, "Brunch", null]))?;
    assert!(meals(DAY)?[1]["meal_time"].is_null());
    dispatch(&db, "deleteDailyMeal", json!([DAY, "Lunch"]))?;
    dispatch(&db, "addDailyMeal", json!([DAY, "Lunch"]))?;
    assert_eq!(meals(DAY)?[3]["meal_name"], "Lunch");
    assert!(meals(DAY)?[3]["meal_time"].is_null());
    Ok(())
}

#[test]
fn drag_reorders_and_meal_changes_are_atomic_and_day_scoped() -> Result<()> {
    let db = Database::open_in_memory()?;
    for day in [DAY, DAY, NEXT] {
        dispatch(&db, "createCustomFood", custom(day))?;
    }
    dispatch(&db, "addDailyMeal", json!([DAY, "Picnic"]))?;
    dispatch(
        &db,
        "renameDailyMeal",
        json!([{"date":DAY,"oldName":"Picnic","newName":"Brunch"}]),
    )?;
    let meals = ["Brunch", "Breakfast", "Lunch", "Dinner", "Snacks"];
    dispatch(
        &db,
        "reorderDailyMeals",
        json!([{"date":DAY,"orderedMealNames":meals}]),
    )?;
    assert_eq!(db.get_daily_meals(DAY.parse()?)?, meals);
    assert!(dispatch(
        &db,
        "reorderDailyMeals",
        json!([{"date":DAY,"orderedMealNames":["Dinner","Dinner"]}])
    )
    .is_err());
    assert_eq!(db.get_daily_meals(DAY.parse()?)?, meals);
    let drag = |id: &str, from: &str, to: &str, index: Value| {
        let moved = json!({"id":id,"from":from,"to":to,"index":index});
        dispatch(&db, "reorderMealEntries", json!([{"moved":moved}]))
    };
    // The next day has no such meal.
    assert!(drag("3", "Breakfast", "Brunch", json!(0)).is_err());
    assert!(drag("1", "Breakfast", "Brunch", json!(-1)).is_err());
    assert_eq!(db.diary_entry(1)?.meal, "Breakfast");
    assert_eq!(db.diary_entry(3)?.meal, "Breakfast");
    drag("2", "Breakfast", "Brunch", json!(0))?;
    drag("1", "Breakfast", "Brunch", json!(1))?;
    assert!(db.diary_entry(2)?.sort_order < db.diary_entry(1)?.sort_order);
    drag("1", "Brunch", "Brunch", json!(0))?;
    assert!(db.diary_entry(1)?.sort_order < db.diary_entry(2)?.sort_order);
    let serving = json!({"serving_qty":1.5, "gram_weight":87.5, "serving_unit":"cup"});
    dispatch(&db, "moveDiaryEntry", json!(["1", "Dinner", serving]))?;
    assert_eq!(db.diary_entry(1)?.gram_weight, 87.5);
    dispatch(&db, "transferUndo", json!([]))?;
    assert_ne!(db.diary_entry(1)?.meal, "Dinner");
    assert_ne!(db.diary_entry(1)?.gram_weight, 87.5);
    dispatch(&db, "transferRedo", json!([]))?;
    assert!(dispatch(&db, "deleteDailyMeal", json!([DAY, "Brunch"])).is_err());
    dispatch(
        &db,
        "deleteDailyMeal",
        json!([DAY,"Brunch",{"cascade":true}]),
    )?;
    assert!(db.diary_entry(2).is_err());
    assert_eq!(db.diary_entry(1)?.meal, "Dinner");
    assert_eq!(db.diary_entry(3)?.meal, "Breakfast");
    Ok(())
}

#[test]
fn copy_clone_clear_preserve_journal_and_empty_clone_is_safe() -> Result<()> {
    let db = Database::open_in_memory()?;
    dispatch(&db, "createCustomFood", custom(DAY))?;
    dispatch(
        &db,
        "addActivity",
        json!([{"date":DAY,"name":"Test walk","kcal":55,"included":false}]),
    )?;
    dispatch(&db, "saveNote", json!([NEXT, "Synthetic journal"]))?;
    dispatch(&db, "addWater", json!([NEXT, 450]))?;
    let result = dispatch(&db, "copyPreviousDay", json!([NEXT]))?;
    assert_eq!(result["count"], 1);
    assert_eq!(result["activityCount"], 1);
    dispatch(&db, "copyDayToToday", json!([DAY, NEXT]))?;
    assert_eq!(db.day_counts(NEXT.parse()?)?.foods, 2);
    dispatch(&db, "cloneDayToToday", json!([DAY, NEXT]))?;
    assert_eq!(db.day_counts(NEXT.parse()?)?.foods, 1);
    dispatch(&db, "clonePreviousDay", json!([DAY]))?;
    assert_eq!(db.day_counts(DAY.parse()?)?.foods, 1);
    assert_eq!(
        dispatch(&db, "dates", json!([DAY, NEXT]))?,
        json!([DAY, NEXT])
    );
    dispatch(&db, "clearDay", json!([NEXT]))?;
    assert_eq!(db.day_counts(NEXT.parse()?)?, Default::default());
    assert_eq!(
        db.get_note(NEXT.parse()?).as_deref(),
        Some("Synthetic journal")
    );
    assert_eq!(db.daily_water(NEXT.parse()?), 450);
    Ok(())
}

#[test]
fn taking_water_back_preserves_earlier_tui_pours() -> Result<()> {
    let db = Database::open_in_memory()?;
    let day = DAY.parse()?;
    db.log_water(day, 180)?;
    dispatch(&db, "addWater", json!([DAY, 270]))?;
    dispatch(&db, "addWater", json!([DAY, -230]))?;
    assert_eq!(db.undo_last_water(day)?, Some(40));
    assert_eq!(db.daily_water(day), 180);
    dispatch(&db, "addWater", json!([DAY, -250]))?;
    assert_eq!(db.daily_water(day), 0);
    Ok(())
}

#[test]
fn edit_daily_activity_preserves_links_and_rejects_stale_writes() -> Result<()> {
    let db = Database::open_in_memory()?;
    let rows = dispatch(
        &db,
        "searchActivityCatalog",
        json!([{"category":"walking","limit":1}]),
    )?;
    dispatch(
        &db,
        "addActivityFromCatalog",
        json!([{"date":NEXT,"catalogId":rows[0]["id"],"durationMinutes":30}]),
    )?;
    let original = dispatch(&db, "day", json!([NEXT]))?["tables"]["activity_entries"][0].clone();
    let mut edit = json!([{"id":original["id"],"date":NEXT,"previous":original,
        "name":"Evening stroll","kcal":105,"duration_minutes":42,"included":false}]);
    edit[0]["date"] = json!(DAY);
    assert!(dispatch(&db, "updateActivity", edit.clone()).is_err());
    edit[0]["date"] = json!(NEXT);
    dispatch(&db, "updateActivity", edit.clone())?;
    assert_eq!(dispatch(&db, "updateActivity", edit)?["changed"], true);
    let updated = &dispatch(&db, "day", json!([NEXT]))?["tables"]["activity_entries"][0];
    assert_eq!(
        updated["activity_catalog_id"],
        original["activity_catalog_id"]
    );
    assert_eq!(updated["duration_minutes"], 42);
    assert_eq!(updated["kcal"], 105);
    assert_eq!(updated["name"], "Evening stroll");
    assert_eq!(db.daily_included_activity_kcal(NEXT.parse()?), 0);
    Ok(())
}

#[test]
fn dated_measurements_activity_estimates_and_deletions() -> Result<()> {
    let db = Database::open_in_memory()?;
    let rows = dispatch(
        &db,
        "searchActivityCatalog",
        json!([{"category":"walking","limit":1}]),
    )?;
    let activity = json!([{"date":NEXT,"catalogId":rows[0]["id"],"durationMinutes":30}]);
    assert_eq!(
        dispatch(&db, "addActivityFromCatalog", activity.clone())?["usedDefaultWeight"],
        true
    );
    dispatch(&db, "deleteActivity", json!(["1"]))?;
    dispatch(&db, "logWeight", json!([{"date":DAY,"weight":65.5}]))?;
    dispatch(&db, "logBodyFat", json!([{"date":DAY,"bodyFatPct":20.5}]))?;
    dispatch(&db, "logSleep", json!([DAY, 8.25]))?;
    dispatch(&db, "addWater", json!([DAY, 500]))?;
    dispatch(&db, "addWater", json!([DAY, 250]))?;
    let result = dispatch(&db, "addActivityFromCatalog", activity)?;
    assert_eq!(result["usedDefaultWeight"], false);
    assert_eq!(
        result["kcal"],
        (rows[0]["met"].as_f64().unwrap() * 65.5 / 2.0).round() as i64
    );
    assert_eq!(
        dispatch(&db, "getRecentCatalogActivities", json!([]))?[0],
        rows[0]
    );
    let snapshot = dispatch(&db, "day", json!([NEXT]))?;
    assert_eq!(
        snapshot["tables"]["activity_entries"][0]["duration_minutes"],
        30
    );
    assert_eq!(snapshot["tables"]["weight_log"][0]["date"], DAY);
    assert_eq!(snapshot["tables"]["body_fat_log"][0]["body_fat_pct"], 20.5);
    assert_eq!(snapshot["tables"]["sleep_log"], json!([]));
    assert_eq!(
        dispatch(&db, "measurements", json!([DAY, NEXT]))?,
        json!([{"date":DAY, "values":{"weight":65.5,"body_fat":20.5,"sleep":8.25}}])
    );
    assert_eq!(
        dispatch(&db, "history", json!([DAY, NEXT]))?[0]["values"]["water"],
        750.0
    );
    for method in ["deleteWeight", "deleteBodyFat", "deleteSleep"] {
        dispatch(&db, method, json!([DAY]))?;
    }
    assert_eq!(
        dispatch(&db, "measurements", json!([DAY, NEXT]))?,
        json!([])
    );
    Ok(())
}

#[test]
fn profile_targets_and_theme_round_trip() -> Result<()> {
    let db = Database::open_in_memory()?;
    let profile = json!([{"age":39,"sex":"female","height_cm":170.5,"activity_level":"moderate",
        "nutrition_mode":"recommended","protein_pct":25,"carbs_pct":50,"fat_pct":25,
        "weight_goal_kg_per_week":-0.25,"tef_enabled":true,"additional_activity_kcal":0,
        "calorie_target":null}]);
    dispatch(&db, "updateProfile", profile.clone())?;
    let mut edited = profile.clone();
    edited[0]["editedFields"] = json!(["age"]);
    edited[0]["age"] = json!(44);
    edited[0]["calorie_target"] = json!(2000);
    dispatch(&db, "updateProfile", edited)?;
    assert_eq!(db.get_profile()?.age, Some(44));
    assert_eq!(db.get_profile()?.calorie_target, None);
    let mut wrong = profile;
    wrong[0]["protein_pct"] = json!(33);
    assert!(dispatch(&db, "updateProfile", wrong).is_err());
    dispatch(
        &db,
        "updateNutrientTarget",
        json!([{"nutrient_id":"1003","rda":70,"ul":110}]),
    )?;
    dispatch(
        &db,
        "updateNutrientTarget",
        json!([{"nutrient_id":"1003","ul":null}]),
    )?;
    let appearance = json!({"theme":"sakura"}).to_string();
    dispatch(&db, "setSetting", json!(["web_appearance", appearance]))?;
    dispatch(&db, "setSetting", json!(["water_target_ml", "2800"]))?;
    let snapshot = dispatch(&db, "day", json!([DAY]))?;
    assert_eq!(snapshot["tables"]["user_profiles"][0]["protein_pct"], 25);
    assert_eq!(snapshot["references"]["1003"]["rda"], 46.0);
    assert_eq!(snapshot["references"]["1089"]["rda"], 18.0);
    assert_eq!(
        snapshot["tables"]["nutrient_targets"],
        json!([{"nutrient_id":1003,"rda":70.0,"ul":null}])
    );
    assert_eq!(snapshot["settings"]["water_target_ml"], "2800");
    dispatch(&db, "resetAllNutrientTargets", json!([]))?;
    assert!(db.all_custom_targets()?.is_empty());
    assert_eq!(
        dispatch(&db, "getSetting", json!(["web_appearance"]))?,
        appearance
    );
    Ok(())
}
