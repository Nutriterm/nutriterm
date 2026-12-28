use super::*;
use crate::activities::{catalog_by_id, search_catalog, CatalogActivity};
use crate::db::{SERVING_QTY, SERVING_UNIT};
use crate::packaged;
use chrono::{Duration, Local};
use rusqlite::{params, OptionalExtension};
use serde_json::Map;
use std::collections::BTreeMap;

pub(super) fn query(db: &Database, method: &str, args: &Value) -> Result<Value> {
    let data = &args[0];
    match method {
        "day" => day(db, date(data)?, data == &args[1]),
        "dates" => {
            let from = date(data)?;
            let to = date(&args[1])?;
            ensure!(
                (0..=3660).contains(&(to - from).num_days()),
                "Invalid date range"
            );
            let mut stmt = db.conn().prepare(
                "SELECT DISTINCT date FROM diary_entries
                WHERE date BETWEEN ?1 AND ?2 AND deleted_at IS NULL ORDER BY date",
            )?;
            let rows = stmt.query_map([from.to_string(), to.to_string()], |r| {
                r.get::<_, String>(0)
            })?;
            Ok(json!(rows.collect::<rusqlite::Result<Vec<_>>>()?))
        }
        "history" => history(db, date(data)?, date(&args[1])?, Some(&args[2])),
        "measurements" => history(db, date(data)?, date(&args[1])?, None),
        "getSetting" => Ok(json!(db.setting(setting(data)?)?)),
        "details" => {
            let dir = crate::backups::home(db).context("This diary has no folder")?;
            Ok(serde_json::to_value(crate::details::Details::read(&dir))?)
        }
        "automaticBackups" => {
            let status = crate::backups::Status::read(db);
            Ok(json!({"enabled": status.enabled, "days": status.days}))
        }
        "foods" => {
            let ids = data.as_array().context("Expected food IDs")?;
            ensure!(ids.len() <= 500, "Too many foods requested");
            let mut foods = Vec::new();
            for id in ids {
                if let Some(row) = food(db, id.as_i64().context("Invalid food ID")?, false)? {
                    foods.push(row);
                }
            }
            Ok(Value::Array(foods))
        }
        "search" => {
            let query = data.as_str().context("Expected search text")?;
            ensure!(query.len() <= 1024, "Search text too long");
            let limit = args[1].as_u64().unwrap_or(40).min(200) as usize;
            let matches = db.search_foods(query, limit);
            let ids: Vec<_> = matches.iter().map(|row| row.0).collect();
            let previous = last_servings(db, &ids)?;
            let mut hits = Vec::with_capacity(ids.len());
            for ((id, description, brand), details) in
                matches.into_iter().zip(db.search_details(&ids)?)
            {
                let macros = db.search_macros(id)?;
                let source = details.source.as_deref().unwrap_or("custom");
                // The terminal's portion rules reject unusable labels. Keep
                // the familiar 100 g default for unlabelled catalog foods.
                let labelled =
                    details.gtin.is_some() || matches!(source, "custom" | "dsld" | "supplements");
                let portion = details.default_portion_label.filter(|_| labelled).map(
                    |name| json!({"description":name,"gram_weight":details.default_portion_g}),
                );
                hits.push(json!({
                    "leads":packaged::leads(query, id, &description),
                    "id":id, "description":description, "brand":brand, "source":source,
                    "previous":previous.get(&id), "default_portion":portion,
                    "per_serving":macros.per_serving,
                    "kcal":macros.kcal, "protein":macros.protein, "carbs":macros.carbs, "fat":macros.fat,
                }));
            }
            Ok(Value::Array(hits))
        }
        // Which of these barcodes a food here already has
        "heldBarcodes" => {
            let codes = data.as_array().context("Expected barcodes")?;
            ensure!(codes.len() <= 200, "Too many barcodes");
            let codes: Option<Vec<&str>> = codes.iter().map(Value::as_str).collect();
            Ok(json!(
                db.held_barcodes(&codes.context("Expected barcodes")?)?
            ))
        }
        "getFrequentFoodIds" => {
            let days = data.as_i64().unwrap_or(30).clamp(1, 3650);
            let limit = args[1].as_i64().unwrap_or(15).clamp(1, 200);
            let end = if args[2].is_null() {
                Local::now().date_naive()
            } else {
                date(&args[2])?
            };
            let start = end
                .checked_sub_signed(Duration::days(days - 1))
                .context("Invalid date")?;
            if args[3] == "portions" {
                return frequent_servings(db, start, end, limit);
            }
            let mut stmt = db.conn().prepare(
                "SELECT d.food_id FROM diary_entries d JOIN foods f ON f.id=d.food_id
                 WHERE d.date BETWEEN ?1 AND ?2 AND d.deleted_at IS NULL AND f.deleted_at IS NULL
                 GROUP BY d.food_id ORDER BY count(*) DESC, max(d.id) DESC LIMIT ?3",
            )?;
            let rows = stmt
                .query_map(params![start.to_string(), end.to_string(), limit], |row| {
                    row.get::<_, i64>(0)
                })?;
            Ok(json!(rows.collect::<rusqlite::Result<Vec<_>>>()?))
        }
        "searchActivityCatalog" => {
            let matches = search_catalog(
                db.conn(),
                data["query"].as_str(),
                data["category"].as_str(),
                data["limit"].as_i64().unwrap_or(50),
            )?;
            Ok(Value::Array(matches.into_iter().map(activity).collect()))
        }
        "getRecentCatalogActivities" => {
            let mut stmt = db.conn().prepare(
                "SELECT activity_catalog_id FROM activity_entries
                 WHERE deleted_at IS NULL AND activity_catalog_id IS NOT NULL
                 GROUP BY activity_catalog_id ORDER BY max(id) DESC LIMIT 8",
            )?;
            let mut items = Vec::new();
            for id in stmt.query_map([], |r| r.get::<_, i64>(0))? {
                if let Some(record) = catalog_by_id(db.conn(), id?)? {
                    items.push(activity(record));
                }
            }
            Ok(Value::Array(items))
        }
        _ => bail!("Unsupported read"),
    }
}

// Scan the diary at most once per query, even for many search hits.
// Match the repeat menu's date and same-day tie break.
fn last_servings(db: &Database, ids: &[i64]) -> Result<BTreeMap<i64, Value>> {
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut stmt = db.conn().prepare_cached(&format!(
        "WITH ranked AS (
            SELECT food_id, serving_qty, serving_unit, gram_weight,
                   row_number() OVER (PARTITION BY food_id ORDER BY date DESC, id DESC) AS pos
            FROM diary_entries
            WHERE deleted_at IS NULL AND food_id IN (SELECT value FROM json_each(?1))
         )
         SELECT food_id, {SERVING_QTY}, {SERVING_UNIT}, gram_weight FROM ranked de WHERE pos=1",
    ))?;
    let rows = stmt.query_map([serde_json::to_string(ids)?], |row| {
        Ok((row.get(0)?, serving(row)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn serving(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "serving_qty":row.get::<_, f64>(1)?,
        "serving_unit":row.get::<_, Option<String>>(2)?,
        "gram_weight":row.get::<_, f64>(3)?,
    }))
}

// One bridge call for the whole repeat menu. Rank by frequency, but
// take the quantity, unit and grams from the same most recent entry.
// Use the diary date first so backfilling a week doesn't replace today's portion.
fn frequent_servings(db: &Database, start: NaiveDate, end: NaiveDate, limit: i64) -> Result<Value> {
    let mut stmt = db.conn().prepare(&format!(
        "WITH ranked AS (
            SELECT food_id, serving_qty, serving_unit, gram_weight, date, id,
                   row_number() OVER (PARTITION BY food_id ORDER BY date DESC, id DESC) AS pos,
                   count(*) OVER (PARTITION BY food_id) AS uses
            FROM diary_entries
            WHERE date BETWEEN ?1 AND ?2 AND deleted_at IS NULL
         )
         SELECT de.food_id, {SERVING_QTY}, {SERVING_UNIT}, de.gram_weight,
                f.description, f.brand, coalesce(s.code, 'custom')
         FROM ranked de JOIN foods f ON f.id=de.food_id
         LEFT JOIN food_sources s ON f.source_id=s.id
         WHERE de.pos=1 AND f.deleted_at IS NULL
         ORDER BY de.uses DESC, de.date DESC, de.id DESC LIMIT ?3",
    ))?;
    let mut rows = stmt.query(params![start.to_string(), end.to_string(), limit])?;
    let mut foods = Vec::new();
    while let Some(row) = rows.next()? {
        let id = row.get::<_, i64>(0)?;
        let macros = db.search_macros(id)?;
        foods.push(json!({
            "id":id, "description":row.get::<_, String>(4)?,
            "brand":row.get::<_, Option<String>>(5)?, "source":row.get::<_, String>(6)?,
            "kcal":macros.kcal, "protein":macros.protein, "carbs":macros.carbs, "fat":macros.fat,
            "previous":serving(row)?, "per_serving":macros.per_serving,
        }));
    }
    Ok(Value::Array(foods))
}

fn activity(item: CatalogActivity) -> Value {
    json!({"id":item.id,"name":item.name,"category":item.category,
        "met":item.met,"intensity":item.intensity})
}

// A retired custom food is hidden in search but still counts in the diary.
fn food(db: &Database, id: i64, historical: bool) -> Result<Option<Value>> {
    let row = db
        .conn()
        .query_row(
            "SELECT f.description, f.brand, coalesce(s.code, 'custom'), c.name
         FROM foods f LEFT JOIN food_sources s ON f.source_id=s.id
         LEFT JOIN food_categories c ON f.category_id=c.id
         WHERE f.id=?1 AND (?2 OR f.deleted_at IS NULL)",
            params![id, historical],
            |r| {
                Ok(json!({"id":id, "description":r.get::<_,String>(0)?,
                    "brand":r.get::<_,Option<String>>(1)?, "source":r.get::<_,String>(2)?,
                    "category":r.get::<_,Option<String>>(3)?}))
            },
        )
        .optional()?;
    let Some(mut row) = row else { return Ok(None) };
    let nutrients = db
        .get_food_nutrients(id)?
        .into_iter()
        .map(|n| (n.nutrient_id.to_string(), json!(n.amount)))
        .collect();
    row["nutrients"] = Value::Object(nutrients);
    row["portions"] = Value::Array(
        db.get_food_portions(id)?
            .into_iter()
            .map(|p| {
                json!({"amount":p.amount, "unit":p.unit, "gram_weight":p.gram_weight,
                 "description":p.description.as_ref().unwrap_or(&p.unit)})
            })
            .collect(),
    );
    Ok(Some(row))
}

fn day(db: &Database, date: NaiveDate, today: bool) -> Result<Value> {
    let mut catalog = Map::new();
    let mut diary = Vec::new();
    for entry in db.get_diary_entries(date)? {
        let key = entry.food_id.to_string();
        if !catalog.contains_key(&key) {
            if let Some(item) = food(db, entry.food_id, true)? {
                catalog.insert(key, item);
            }
        }
        diary.push(json!({
            "id":entry.id.to_string(), "date":date, "meal":entry.meal,
            "food_id":entry.food_id, "food_remote_id":null, "serving_qty":entry.serving_qty,
            "serving_unit":entry.serving_unit, "gram_weight":entry.gram_weight, "sort_order":entry.sort_order,
        }));
    }
    let mut stmt = db.conn().prepare(
        "SELECT meal_name, meal_time FROM daily_meals
         WHERE date=?1 AND deleted_at IS NULL AND meal_time IS NOT NULL",
    )?;
    let times = stmt
        .query_map([date.to_string()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
    let mut meals = Vec::new();
    for (i, meal) in db.get_daily_meals(date)?.into_iter().enumerate() {
        meals.push(json!({
            "date":date, "meal_name":meal, "sort_order":i, "meal_time":times.get(&meal),
            "revision":db.meal_revision(date, &meal)?,
        }));
    }
    let mut activities = Vec::new();
    for a in db.activities_on(date)? {
        let item = match a.activity_catalog_id {
            Some(id) => catalog_by_id(db.conn(), id)?,
            None => None,
        };
        activities.push(json!({
            "id":a.id.to_string(), "date":date, "name":a.name, "kcal":a.kcal, "included":a.included,
            "activity_catalog_id":a.activity_catalog_id, "duration_minutes":a.duration_minutes,
            "sort_order":a.sort_order, "met":item.map(|item| item.met),
        }));
    }
    let targets: Vec<_> = db
        .all_custom_targets()?
        .into_iter()
        .filter(|(id, _, _)| *id != crate::nutrition::WATER_METRIC_ID)
        .map(|(id, rda, ul)| json!({"nutrient_id":id,"rda":rda,"ul":ul}))
        .collect();
    let weight = db.last_weight(date)?;
    let mut profiles = Vec::new();
    let mut references = Map::new();
    let mut tef = 0.0;
    let mut budget = None;
    if db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM user_profile WHERE id=1 AND deleted_at IS NULL)",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        let mut p = db.get_profile()?;
        // Send the same profile-specific reference values the terminal uses.
        // Custom goals and the day's calorie split are applied by the view.
        if let (Some(sex), Some(age)) = (p.sex.as_deref(), p.age) {
            for &id in crate::nutrition::ALL_TRACKED_NUTRIENTS {
                if let Some(target) = crate::nutrition::get_rda(id, sex, age) {
                    references.insert(id.to_string(), json!({"rda": target.rda, "ul": target.ul}));
                }
            }
        }
        p.calorie_target = p.calorie_target.filter(|v| *v > 0);
        if p.tef_enabled {
            let totals = db.daily_macro_totals(date)?;
            tef = crate::nutrition::tef_kcal(totals.protein, totals.carbs, totals.fat);
        }
        // The browser and its host may be on different civil dates. Record
        // only the day identified as today by the renderer, never a date
        // opened retrospectively. Snapshots stay local and outside sync.
        if today && !diary.is_empty() && (date - Local::now().date_naive()).num_days().abs() <= 1 {
            let extra = db.included_kcal_on(date)? as f64 + tef;
            let weight = weight.map(|(_, kg, _)| kg);
            budget = crate::nutrition::daily_calorie_budget(&p, weight, extra).map(f64::round);
        }
        profiles.push(json!({
            "age":p.age, "sex":p.sex, "height_cm":p.height_cm, "weight_kg":p.weight_kg,
            "activity_level":p.activity_level, "calorie_target":p.calorie_target,
            "protein_pct":p.protein_pct, "carbs_pct":p.carbs_pct, "fat_pct":p.fat_pct,
            "nutrition_mode":p.nutrition_mode, "additional_activity_kcal":p.additional_activity_kcal,
            "weight_goal_kg_per_week":p.weight_goal_kg_per_week, "tef_enabled":p.tef_enabled,
        }));
    }
    let mut settings = Map::new();
    for key in ["web_appearance", "water_target_ml"] {
        if let Some(value) = db.setting(key)? {
            settings.insert(key.to_owned(), Value::String(value));
        }
    }
    let one = |v: Option<Value>| Value::Array(v.into_iter().collect());
    let weights = one(weight.map(|(day, weight, _)| json!({"date":day, "weight":weight})));
    let body_fat = one(db
        .last_body_fat(date)?
        .map(|(day, pct, _)| json!({"date":day, "body_fat_pct":pct})));
    let sleep = one(db
        .sleep_on(date)?
        .map(|hours| json!({"date":date,"hours":hours})));
    let notes = one(db
        .note_on(date)?
        .map(|note| json!({"date":date,"note":note})));
    Ok(json!({
        "catalog":catalog, "settings":settings, "tefKcal":tef,
        "references":references, "budget":budget,
        // Stamp the exact day the user sees in this read transaction.
        "revision": super::transfers::day(db, date)?["revision"],
        "tables":{
            "diary_entries":diary, "daily_meals":meals, "activity_entries":activities,
            "daily_notes":notes, "weight_log":weights, "body_fat_log":body_fat, "sleep_log":sleep,
            "water_log":[{"date":date, "amount_ml":db.water_on(date)?}],
            "user_profiles":profiles, "nutrient_targets":targets,
        }
    }))
}

// The body's measurements, and with `nutrients` also what was logged. A list
// of IDs leaves the rest out: summing every nutrient of a long range is slow.
fn history(
    db: &Database,
    from: NaiveDate,
    to: NaiveDate,
    nutrients: Option<&Value>,
) -> Result<Value> {
    ensure!(
        (0..=3660).contains(&(to - from).num_days()),
        "Invalid history range"
    );
    let mut days: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    const BODY: &str = "
        SELECT date, 'weight', weight FROM weight_log WHERE date BETWEEN ?1 AND ?2 AND deleted_at IS NULL
        UNION ALL SELECT date, 'body_fat', body_fat_pct FROM body_fat_log WHERE date BETWEEN ?1 AND ?2 AND deleted_at IS NULL
        UNION ALL SELECT date, 'sleep', hours FROM sleep_log WHERE date BETWEEN ?1 AND ?2 AND deleted_at IS NULL";
    let mut queries = vec![BODY.to_owned()];
    if let Some(nutrients) = nutrients {
        for offset in 0..=(to - from).num_days() {
            days.insert((from + Duration::days(offset)).to_string(), Map::new());
        }
        let mut only = String::new();
        if let Some(ids) = nutrients.as_array() {
            // Estimated budgets need the calories and macros.
            let mut wanted = vec![1008, 1003, 1004, 1005];
            wanted.extend(ids.iter().filter_map(|id| id.as_str()?.parse::<i64>().ok()));
            let wanted: Vec<_> = wanted.iter().map(i64::to_string).collect();
            only = format!("AND n.nutrient_id IN ({})", wanted.join(","));
        }
        queries.push(format!(
            "SELECT d.date, cast(n.nutrient_id AS TEXT), sum(d.gram_weight*n.amount/100.0)
            FROM diary_entries d JOIN food_nutrients n ON d.food_id=n.food_id
            WHERE d.date BETWEEN ?1 AND ?2 AND d.deleted_at IS NULL {only}
            GROUP BY d.date, n.nutrient_id
            UNION ALL SELECT date, 'water', sum(amount_ml) FROM water_log
            WHERE date BETWEEN ?1 AND ?2 AND deleted_at IS NULL GROUP BY date"
        ));
    }
    for query in queries {
        let mut stmt = db.conn().prepare(&query)?;
        let mut rows = stmt.query([from.to_string(), to.to_string()])?;
        while let Some(row) = rows.next()? {
            let values = days.entry(row.get(0)?).or_default();
            values.insert(row.get(1)?, json!(row.get::<_, f64>(2)?));
        }
    }
    if nutrients.is_some() {
        budgets(db, from, to, &mut days)?;
    }
    Ok(Value::Array(
        days.into_iter()
            .map(|(date, values)| json!({"date":date,"values":values}))
            .collect(),
    ))
}

// A single pass over the range, including carried-forward weights. Keep
// estimates separate so they can never fill holes in the recorded curve.
fn budgets(
    db: &Database,
    from: NaiveDate,
    to: NaiveDate,
    days: &mut BTreeMap<String, Map<String, Value>>,
) -> Result<()> {
    let mut profile = db.get_profile()?;
    profile.calorie_target = profile.calorie_target.filter(|v| *v > 0);
    let mut weight = db.last_weight(from)?.map(|(_, w, _)| w);
    let mut query = db.conn().prepare(
        "SELECT date, SUM(kcal) FROM activity_entries
         WHERE date BETWEEN ?1 AND ?2 AND included=1 AND deleted_at IS NULL GROUP BY date",
    )?;
    let activity = query
        .query_map([from.to_string(), to.to_string()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, f64>(1)?))
        })?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    let mut query = db.conn().prepare(
        "SELECT key, value FROM app_settings WHERE key BETWEEN ?1 AND ?2 AND deleted_at IS NULL",
    )?;
    let mut rows = query.query([
        format!("budget_snapshot/{from}"),
        format!("budget_snapshot/{to}"),
    ])?;
    while let Some(row) = rows.next()? {
        let (key, value): (String, String) = (row.get(0)?, row.get(1)?);
        if let (Some(day), Ok(n)) = (
            days.get_mut(key.trim_start_matches("budget_snapshot/")),
            value.parse::<f64>(),
        ) {
            if day.contains_key("1008") && n.is_finite() {
                day.insert("budget".into(), json!(n));
            }
        }
    }
    for (date, values) in days {
        weight = values.get("weight").and_then(Value::as_f64).or(weight);
        if !values.contains_key("1008") || values.contains_key("budget") {
            continue;
        }
        let mut extra = activity.get(date).copied().unwrap_or_default();
        if profile.tef_enabled {
            let grams = |id: &str| values.get(id).and_then(Value::as_f64).unwrap_or_default();
            extra += crate::nutrition::tef_kcal(grams("1003"), grams("1005"), grams("1004"));
        }
        if let Some(value) = crate::nutrition::daily_calorie_budget(&profile, weight, extra) {
            values.insert("estimated_budget".into(), json!(value.round()));
        }
    }
    Ok(())
}
