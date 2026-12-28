use super::*;
use crate::{
    activities,
    db::{next_local_food_id, UserProfile},
    numbers::{self, Limit},
    packaged::Packaged,
};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use std::collections::{BTreeMap, HashSet};

pub(super) fn number(value: &Value, limit: Limit) -> Result<f64> {
    let n = value.as_f64().context("Invalid amount")?;
    limit.check(n)?;
    Ok(n)
}

fn whole(n: f64) -> Result<i32> {
    ensure!(
        n.fract() == 0.0 && n.abs() <= i32::MAX.into(),
        "Enter a whole number"
    );
    Ok(n as i32)
}

fn integer(value: &Value, limit: Limit) -> Result<i32> {
    whole(number(value, limit)?)
}

// The page writes 70.0 as 70.
fn same(a: &Value, b: &Value) -> bool {
    a == b || a.as_f64().zip(b.as_f64()).is_some_and(|(a, b)| a == b)
}

/// Refuse to replace what the page didn't show. It leaves `seen` out to
/// save over that anyway, once the user has been told. A form sends one
/// value for each field it would replace.
fn check_seen(seen: Option<&Value>, now: &Value) -> Result<()> {
    let unchanged = match (seen, now) {
        (None, _) => true,
        (Some(Value::Object(seen)), Value::Object(now)) => now
            .iter()
            .all(|(field, now)| seen.get(field).is_none_or(|seen| same(seen, now))),
        (Some(seen), now) => same(seen, now),
    };
    ensure!(unchanged, ChangedElsewhere);
    Ok(())
}

fn id(value: &Value) -> Result<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str()?.parse().ok())
        .context("Invalid ID")
}

// A quantity counts any unit. The weight it comes to has the limit.
fn quantity(value: &Value) -> Result<f64> {
    value
        .as_f64()
        .filter(|n| *n > 0.0)
        .context("Serving must be positive")
}

fn optional_name(value: &Value) -> Result<Option<&str>> {
    match value.as_str() {
        None if value.is_null() => Ok(None),
        Some(s) if s.trim().is_empty() => Ok(None),
        _ => name(value).map(Some),
    }
}

fn note(value: &Value) -> Result<&str> {
    let s = value.as_str().context("Expected a note")?;
    ensure!(
        s.len() <= 65536 && !s.chars().any(|c| c.is_control() && !c.is_whitespace()),
        "Invalid note"
    );
    Ok(s)
}

pub(super) fn apply(db: &Database, method: &str, args: &Value) -> Result<Value> {
    let data = &args[0];
    match method {
        "addQuickCalories" => {
            let day = date(&data["date"])?;
            let meal = day_meal(db, day, name(&data["meal"])?)?;
            let kcal = data["kcal"].as_f64().context("Enter calories")?;
            db.add_quick_calories_in_transaction(day, &meal, kcal)?;
        }
        "addDiaryEntry" | "createCustomFood" => {
            let day = date(&data["date"])?;
            let meal = day_meal(db, day, name(&data["meal"])?)?;
            let qty = quantity(&data["serving_qty"])?;
            if method == "createCustomFood" {
                let unit = optional_name(&data["serving_name"])?.unwrap_or("serving");
                // A label can state a serving without its weight. Then 100 g
                // stands for one, so its nutrients are those of a serving.
                let weightless = data["no_weight"] == true;
                let grams = match weightless {
                    true => 100.0,
                    false => number(&data["serving_weight_g"], numbers::GRAMS)?,
                };
                // A packaged food can be logged by another amount than its
                // serving, and its label is only saved the first time.
                let amount = &data["logged"];
                let (food, unit, grams) = if amount.is_null() {
                    numbers::GRAMS.check(grams * qty)?;
                    let food = insert_food(db, data, unit, grams)?;
                    if weightless {
                        db.conn().execute(
                            "UPDATE food_portions SET unit=?2 WHERE food_id=?1",
                            params![food, crate::food::LABEL_SERVING],
                        )?;
                    }
                    (food, Some(unit), grams * qty)
                } else {
                    let food = match saved_label(db, data)? {
                        Some(food) => food,
                        None => insert_food(db, data, unit, grams)?,
                    };
                    let unit = optional_name(&amount["serving_unit"])?;
                    (food, unit, number(&amount["gram_weight"], numbers::GRAMS)?)
                };
                let entry = db.add_diary_entry(day, &meal, food, qty, unit, grams)?;
                return Ok(json!({
                    "ok":true, "id":entry.to_string(), "customFoodId":food.to_string(),
                }));
            }
            let food = id(&data["food_id"])?;
            ensure!(db.get_food(food)?.is_some(), "Food no longer available");
            let entry = db.add_diary_entry(
                day,
                &meal,
                food,
                qty,
                optional_name(&data["serving_unit"])?,
                number(&data["gram_weight"], numbers::GRAMS)?,
            )?;
            return Ok(json!({"ok":true, "id":entry.to_string()}));
        }
        "updateDiaryEntryServing" => {
            set_serving(db, &db.diary_entry(id(&data["id"])?)?, data)?;
        }
        "deleteDiaryEntry" => {
            db.delete_diary_entry(id(data)?)?;
        }
        "addDailyMeal" => {
            ensure!(
                db.add_daily_meal(date(data)?, name(&args[1])?)?,
                "Meal already exists"
            );
        }
        "setDailyMealTime" => {
            let day = date(data)?;
            let time = match args.get(2) {
                Some(Value::Null) => None,
                Some(Value::String(s)) if crate::db::valid_meal_time(s) => Some(s),
                _ => bail!("Enter a time between 00:00 and 23:59."),
            };
            let meal = day_meal(db, day, name(&args[1])?)?;
            db.ensure_daily_meals(day)?;
            let now: Option<String> = db
                .conn()
                .query_row(
                    "SELECT meal_time FROM daily_meals
                     WHERE date=?1 AND meal_name=?2 AND deleted_at IS NULL",
                    params![day.to_string(), meal],
                    |row| row.get(0),
                )
                .optional()?
                .context("Meal changed. Refresh the diary.")?;
            check_seen(args[3].get("seen"), &json!(now))?;
            db.conn().execute(
                "UPDATE daily_meals SET meal_time=?3
                 WHERE date=?1 AND meal_name=?2 AND deleted_at IS NULL",
                params![day.to_string(), meal, time],
            )?;
        }
        "deleteDailyMeal" => {
            let day = date(data)?;
            let meal = day_meal(db, day, name(&args[1])?)?;
            let now = db.meal_revision(day, &meal)?;
            check_seen(args[2].get("seen"), &json!(now))?;
            delete_meal(db, day, &meal, args[2]["cascade"] == true)?
        }
        "reorderDailyMeals" => reorder_meals(db, date(&data["date"])?, &data["orderedMealNames"])?,
        "moveDiaryEntry" => {
            let entry = db.diary_entry(id(data)?)?;
            let meal = day_meal(db, entry.date, name(&args[1])?)?;
            let edit = &args[2];
            check_seen(edit.get("seen"), &json!({"meal":entry.meal}))?;
            // A move alone keeps an amount that changed elsewhere.
            if edit.get("serving_qty").is_some() {
                set_serving(db, &entry, edit)?;
            }
            db.move_diary_entry(entry.id, &meal)?;
        }
        "reorderMealEntries" => {
            // Only the food that moved. The rest of the order on the page may
            // be older than the diary's.
            let moved = &data["moved"];
            let entry = db.diary_entry(id(&moved["id"])?)?;
            let index = moved["index"].as_u64().context("Expected a position")?;
            db.position_entry(
                entry.id,
                name(&moved["from"])?,
                &day_meal(db, entry.date, name(&moved["to"])?)?,
                index.try_into()?,
            )?;
        }
        "addWater" => {
            // The difference, so a pour made elsewhere since stays.
            let day = date(data)?;
            let amount = whole(args[1].as_f64().context("Invalid amount")?)?;
            if amount > 0 {
                numbers::WATER_DAY_ML.check((db.water_on(day)? + i64::from(amount)) as f64)?;
            }
            db.change_water(day, amount)?;
        }
        "addActivity" => {
            db.add_activity(
                date(&data["date"])?,
                name(&data["name"])?,
                integer(&data["kcal"], numbers::ACTIVITY_KCAL)?,
                data["included"]
                    .as_bool()
                    .context("Missing activity status")?,
            )?;
        }
        "addActivityFromCatalog" => return catalog_activity(db, data),
        "updateActivity" => {
            let day = date(&data["date"])?;
            let entry = db
                .activity(id(&data["id"])?)?
                .filter(|a| a.date == day)
                .context("Activity no longer available. Reopen the diary.")?;
            check_seen(
                data.get("previous"),
                &json!({
                    "name":entry.name, "kcal":entry.kcal, "included":entry.included,
                    "duration_minutes":entry.duration_minutes,
                    "activity_catalog_id":entry.activity_catalog_id,
                }),
            )?;
            let minutes = if data["duration_minutes"].is_null() {
                ensure!(entry.duration_minutes.is_none(), "Enter a duration");
                None
            } else {
                let n = id(&data["duration_minutes"])?;
                ensure!(
                    entry.duration_minutes == Some(n)
                        || ((entry.activity_catalog_id.is_some()
                            || entry.duration_minutes.is_some())
                            && (activities::MIN_DURATION_MINUTES
                                ..=activities::MAX_DURATION_MINUTES)
                                .contains(&n)),
                    "Invalid duration"
                );
                Some(n)
            };
            let included = data["included"]
                .as_bool()
                .context("Missing activity status")?;
            let kcal = integer(&data["kcal"], numbers::ACTIVITY_KCAL)?;
            // Out of its import batch, a corrected row is the user's own.
            db.conn().execute(
                "UPDATE activity_entries SET name=?1,kcal=?2,included=?3,duration_minutes=?4,
                     import_batch_id=NULL
                 WHERE id=?5",
                params![name(&data["name"])?, kcal, included, minutes, entry.id],
            )?;
        }
        "deleteActivity" => {
            db.delete_activity(id(data)?)?;
        }
        "logWeight" => {
            let day = date(&data["date"])?;
            let kg = number(&data["weight"], numbers::WEIGHT_KG)?;
            check_seen(data.get("seen"), &json!(db.weight_on(day)?))?;
            db.log_weight(day, kg, data.get("note").map(note).transpose()?)?;
        }
        "deleteWeight" => {
            let day = date(data)?;
            check_seen(args[1].get("seen"), &json!(db.weight_on(day)?))?;
            db.delete_weight(day)?;
        }
        "logBodyFat" => {
            let day = date(&data["date"])?;
            let pct = number(&data["bodyFatPct"], numbers::BODY_FAT)?;
            ensure!(pct > 0.0, "Enter a positive percentage");
            check_seen(data.get("seen"), &json!(db.body_fat_on(day)?))?;
            db.log_body_fat(day, pct, data.get("note").map(note).transpose()?)?;
        }
        "deleteBodyFat" => {
            let day = date(data)?;
            check_seen(args[1].get("seen"), &json!(db.body_fat_on(day)?))?;
            db.delete_body_fat(day)?;
        }
        "logSleep" => {
            let day = date(data)?;
            let hours = number(&args[1], numbers::SLEEP_HOURS)?;
            check_seen(args[2].get("seen"), &json!(db.sleep_on(day)?))?;
            db.log_sleep(day, hours)?;
        }
        "deleteSleep" => {
            let day = date(data)?;
            check_seen(args[1].get("seen"), &json!(db.sleep_on(day)?))?;
            db.delete_sleep(day)?;
        }
        "saveNote" => {
            let day = date(data)?;
            let text = note(&args[1])?;
            check_seen(args[2].get("seen"), &json!(db.note_on(day)?))?;
            db.save_note(day, text)?;
        }
        "updateNutrientTarget" => update_target(db, data)?,
        "updateProfile" => profile(db, data)?,
        "setSetting" => {
            let key = setting(data)?;
            let value = args[1].as_str().context("Expected a preference value")?;
            ensure!(value.len() <= 65536, "Preference too large");
            if key == "water_target_ml" {
                // With nothing stored, the page showed the default.
                if let Some(now) = db.setting(key)? {
                    check_seen(args[2].get("seen"), &json!(now))?;
                }
            } else if key == crate::backups::SETTING {
                ensure!(matches!(value, "true" | "false"), "Invalid preference");
            } else {
                ensure!(
                    serde_json::from_str::<Value>(value)?.is_object(),
                    "Invalid appearance"
                );
            }
            db.set_setting(key, value)?;
        }
        _ => bail!("Unsupported desktop action"),
    }
    Ok(json!({"ok":true}))
}

fn day_meal(db: &Database, day: NaiveDate, meal: &str) -> Result<String> {
    find_meal(&db.get_daily_meals(day)?, meal)
        .cloned()
        .context("Meal changed. Refresh the diary.")
}

/// Save an amount over the one the page showed.
fn set_serving(db: &Database, entry: &DiaryEntry, data: &Value) -> Result<()> {
    check_seen(
        data.get("seen"),
        &json!({
            "serving_qty":entry.serving_qty, "serving_unit":entry.serving_unit,
            "gram_weight":entry.gram_weight,
        }),
    )?;
    let unit = match data.get("serving_unit") {
        Some(unit) => optional_name(unit)?,
        None => entry.serving_unit.as_deref(),
    };
    db.set_serving(
        entry.id,
        quantity(&data["serving_qty"])?,
        number(&data["gram_weight"], numbers::GRAMS)?,
        unit,
    )
}

/// The user's copy of this very label, by its barcode, names and nutrients.
fn saved_label(db: &Database, data: &Value) -> Result<Option<i64>> {
    let nutrients = data["nutrients"].as_object().context("Missing nutrients")?;
    let nutrients: BTreeMap<i64, f64> = nutrients
        .iter()
        .map(|(id, amount)| Ok((id.parse()?, number(amount, numbers::FOOD_NUTRIENT)?)))
        .collect::<Result<_>>()?;
    let mut copies = db.conn().prepare_cached(
        "SELECT f.id FROM food_barcodes b JOIN foods f ON f.id=b.food_id
         WHERE b.gtin=?1 AND f.description=?2 AND IFNULL(f.brand,'')=?3
           AND f.is_custom=1 AND f.deleted_at IS NULL ORDER BY f.id DESC",
    )?;
    let mut amounts = db
        .conn()
        .prepare_cached("SELECT nutrient_id,amount FROM food_nutrients WHERE food_id=?1")?;
    let label = params![
        name(&data["gtin"])?,
        name(&data["description"])?,
        optional_name(&data["brand"])?.unwrap_or_default(),
    ];
    for food in copies.query_map(label, |row| row.get(0))? {
        let food: i64 = food?;
        let saved = amounts.query_map([food], |row| Ok((row.get(0)?, row.get(1)?)))?;
        if saved.collect::<rusqlite::Result<BTreeMap<_, _>>>()? == nutrients {
            return Ok(Some(food));
        }
    }
    Ok(None)
}

/// Log a packaged food, which is saved with the diary the first time. Returns
/// its id and the entry's.
pub fn log_packaged(
    db: &Database,
    item: &Packaged,
    (day, meal): (NaiveDate, &str),
    (qty, unit, grams): (f64, Option<&str>, f64),
) -> Result<(i64, i64)> {
    let tx = db.write_transaction()?;
    let food = save_packaged(db, item)?;
    let entry = db.add_diary_entry(day, meal, food, qty, unit, grams)?;
    tx.commit()?;
    Ok((food, entry))
}

fn save_packaged(db: &Database, item: &Packaged) -> Result<i64> {
    let food = &item.food;
    let data = json!({
        "gtin":item.gtin, "description":food.name, "brand":food.brand, "nutrients":food.nutrients,
    });
    let (serving, grams) = item.portion();
    match saved_label(db, &data)? {
        Some(saved) => Ok(saved),
        None => insert_food(db, &data, &serving, grams),
    }
}

// The desktop form accepts any catalog nutrient and a brand, while the quick
// TUI form accepts seven nutrients. Both write amounts per 100 grams. Keep
// the food, its portion, search index and diary entry in one transaction.
pub(super) fn insert_food(db: &Database, data: &Value, unit: &str, grams: f64) -> Result<i64> {
    let description = name(&data["description"])?;
    let brand = optional_name(&data["brand"])?;
    let gtin = optional_name(&data["gtin"])?
        .map(|code| crate::barcode::normalize_typed(code).context("Check the barcode digits."))
        .transpose()?;
    crate::db::limit(description, crate::db::MAX_FOOD_CHARS, "Food name")?;
    crate::db::limit(
        brand.unwrap_or_default(),
        crate::db::MAX_BRAND_CHARS,
        "Brand",
    )?;
    crate::db::limit(unit, crate::db::MAX_SERVING_CHARS, "Serving label")?;
    let nutrients = data["nutrients"].as_object().context("Missing nutrients")?;
    ensure!(
        !nutrients.is_empty() && nutrients.len() <= 512,
        "Invalid nutrient list"
    );
    db.ensure_core_macro_nutrients()?;
    let conn = db.conn();
    let food = next_local_food_id(conn);
    conn.execute(
        "INSERT INTO foods (id, description, brand, is_custom, created_at) VALUES (?1,?2,?3,1,?4)",
        params![food, description, brand, Utc::now().to_rfc3339()],
    )?;
    if let Some(code) = gtin {
        crate::barcode::assign(conn, food, &code)?;
    }
    let mut stmt = conn.prepare(
        "INSERT INTO food_nutrients (food_id,nutrient_id,amount)
        SELECT ?1,id,?3 FROM nutrients WHERE id=?2",
    )?;
    for (key, value) in nutrients {
        let nutrient = key.parse::<i64>().context("Invalid nutrient ID")?;
        let amount = number(value, numbers::FOOD_NUTRIENT)?;
        ensure!(
            stmt.execute(params![food, nutrient, amount])? == 1,
            "Unknown nutrient"
        );
    }
    conn.execute(
        "INSERT INTO food_portions (food_id,amount,unit,gram_weight,description)
        VALUES (?1,1,?2,?3,?2)",
        params![food, unit, grams],
    )?;
    conn.execute(
        "INSERT INTO foods_fts(rowid,description,brand) VALUES (?1,?2,?3)",
        params![food, description, brand.unwrap_or("")],
    )?;
    Ok(food)
}

fn catalog_activity(db: &Database, data: &Value) -> Result<Value> {
    let day = date(&data["date"])?;
    let item = activities::catalog_by_id(db.conn(), id(&data["catalogId"])?)?
        .context("Activity not found")?;
    let minutes = id(&data["durationMinutes"])?;
    ensure!(
        (activities::MIN_DURATION_MINUTES..=activities::MAX_DURATION_MINUTES).contains(&minutes),
        "Invalid duration"
    );
    let weight = db
        .conn()
        .query_row(
            "SELECT weight FROM weight_log WHERE date<=?1 AND deleted_at IS NULL
        ORDER BY date DESC LIMIT 1",
            [day.to_string()],
            |r| r.get::<_, f64>(0),
        )
        .optional()?;
    let kcal = activities::kcal_from_met(item.met, weight, minutes);
    db.add_activity_full(
        day,
        &item.name,
        kcal.try_into()?,
        data["included"].as_bool().unwrap_or(true),
        Some(item.id),
        Some(minutes),
    )?;
    Ok(json!({"ok":true, "kcal":kcal, "usedDefaultWeight":activities::used_default_weight(weight)}))
}

fn delete_meal(db: &Database, day: NaiveDate, meal: &str, cascade: bool) -> Result<()> {
    db.ensure_daily_meals(day)?;
    let day = day.to_string();
    if cascade {
        db.conn().execute(
            "UPDATE diary_entries SET deleted_at=CURRENT_TIMESTAMP
            WHERE date=?1 AND meal=?2 AND deleted_at IS NULL",
            params![day, meal],
        )?;
    }
    let changed = db.conn().execute(
        "UPDATE daily_meals SET deleted_at=CURRENT_TIMESTAMP
         WHERE date=?1 AND meal_name=?2 AND deleted_at IS NULL AND NOT EXISTS
         (SELECT 1 FROM diary_entries WHERE date=?1 AND meal=?2 AND deleted_at IS NULL)",
        params![day, meal],
    )?;
    ensure!(changed == 1, "Meal missing or still contains food");
    Ok(())
}

fn reorder_meals(db: &Database, day: NaiveDate, order: &Value) -> Result<()> {
    let mut remaining: HashSet<_> = db.get_daily_meals(day)?.into_iter().collect();
    db.ensure_daily_meals(day)?;
    let mut stmt = db.conn().prepare(
        "UPDATE daily_meals SET sort_order=?3
        WHERE date=?1 AND meal_name=?2 AND deleted_at IS NULL",
    )?;
    for (i, meal) in order
        .as_array()
        .context("Expected meal order")?
        .iter()
        .enumerate()
    {
        let meal = name(meal)?;
        ensure!(remaining.remove(meal), "Meal missing or repeated");
        stmt.execute(params![day.to_string(), meal, i as i64])?;
    }
    ensure!(remaining.is_empty(), "Meals changed. Refresh the diary.");
    Ok(())
}

fn update_target(db: &Database, data: &Value) -> Result<()> {
    let nutrient = id(&data["nutrient_id"])?;
    ensure!(nutrient > 0, "Invalid nutrient");
    let (rda, ul) = db.custom_target(nutrient)?.unwrap_or_default();
    let mut now = serde_json::Map::new();
    for (field, value) in [("rda", rda), ("ul", ul)] {
        // With nothing stored, the page showed the default.
        if let Some(value) = value {
            now.insert(field.into(), json!(value));
        }
    }
    check_seen(data.get("seen"), &Value::Object(now))?;
    let change = |key: &str, current| -> Result<Option<f64>> {
        match data.get(key) {
            None => Ok(current),
            Some(Value::Null) => Ok(None),
            Some(value) => number(value, numbers::NUTRIENT_TARGET).map(Some),
        }
    };
    db.save_target(nutrient, change("rda", rda)?, change("ul", ul)?)
}

fn profile(db: &Database, data: &Value) -> Result<()> {
    let existing = db.get_profile()?;
    let stored = serde_json::to_value(&existing)?;
    let mut merged;
    let data = if let Some(fields) = data.get("editedFields") {
        let fields = fields.as_array().context("Missing profile fields")?;
        merged = data.clone();
        if db.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM user_profile WHERE id=1 AND deleted_at IS NULL)",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            let current = stored.as_object().context("Could not read profile")?;
            let mut now = current.clone();
            // The form shows a default for an empty field, except that no
            // calorie target, or zero, is shown as empty.
            now.retain(|key, value| !value.is_null() || key == "calorie_target");
            if now["calorie_target"] == 0 {
                now["calorie_target"] = Value::Null;
            }
            check_seen(data.get("seen"), &Value::Object(now))?;
            // A second device may have edited the profile since this form
            // was loaded. Merge only submitted fields inside the write lock.
            for (key, value) in current {
                let changed = fields.iter().any(|field| field.as_str() == Some(key));
                if !changed && (!value.is_null() || key == "calorie_target") {
                    merged[key] = value.clone();
                }
            }
        }
        &merged
    } else {
        data
    };
    let sex = name(&data["sex"])?;
    ensure!(matches!(sex, "male" | "female"), "Invalid sex");
    let activity = name(&data["activity_level"])?;
    ensure!(
        matches!(
            activity,
            "sedentary" | "light" | "moderate" | "active" | "very_active" | "custom"
        ),
        "Invalid activity level"
    );
    let mode = name(&data["nutrition_mode"])?;
    ensure!(
        matches!(mode, "recommended" | "targets" | "macros" | "custom"),
        "Invalid nutrition mode"
    );
    // A stored value outside a limit stays until it is changed.
    let field = |key: &str, limit| {
        if same(&stored[key], &data[key]) {
            return data[key].as_f64().context("Invalid amount");
        }
        number(&data[key], limit)
    };
    let profile = UserProfile {
        age: Some(whole(field("age", numbers::AGE)?)?.try_into()?),
        sex: Some(sex.into()),
        height_cm: Some(field("height_cm", numbers::HEIGHT_CM)?),
        weight_kg: existing.weight_kg,
        activity_level: Some(activity.into()),
        calorie_target: match data.get("calorie_target") {
            Some(Value::Null) => None,
            Some(_) => Some(whole(field("calorie_target", numbers::CALORIE_TARGET)?)?),
            None => bail!("Missing calorie target"),
        },
        protein_pct: whole(field("protein_pct", numbers::MACRO_PERCENT)?)?,
        carbs_pct: whole(field("carbs_pct", numbers::MACRO_PERCENT)?)?,
        fat_pct: whole(field("fat_pct", numbers::MACRO_PERCENT)?)?,
        nutrition_mode: mode.into(),
        additional_activity_kcal: Some(field("additional_activity_kcal", numbers::EXTRA_ACTIVITY)?),
        weight_goal_kg_per_week: Some(field("weight_goal_kg_per_week", numbers::WEEKLY_GOAL_KG)?),
        tef_enabled: data["tef_enabled"]
            .as_bool()
            .context("Missing thermic effect preference")?,
    };
    ensure!(
        profile.protein_pct + profile.carbs_pct + profile.fat_pct == 100,
        "Macro percentages must sum to 100"
    );
    db.save_profile(&profile)
}
