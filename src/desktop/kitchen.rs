//! Local food library and reusable meal/day snapshots. Saving an edit creates
//! a new food identity so past diary entries and nested recipes stay accurate.
use super::write::{insert_food, number};
use super::*;
use crate::db::{PER_SERVING, SERVING_QTY};
use crate::numbers::{GRAMS, RECIPE_SERVINGS};
use rusqlite::params;

fn id(data: &Value) -> Result<i64> {
    data["id"].as_i64().context("Missing library ID")
}

fn meal(data: &Value) -> Result<Option<&str>> {
    if data["meal"].is_null() {
        Ok(None)
    } else {
        name(&data["meal"]).map(Some)
    }
}

pub(super) fn dispatch(db: &Database, method: &str, data: &Value) -> Result<Value> {
    match method {
        "kitchenAuto" => {
            // Nobody asked for this, so it never waits for another program's
            // save: having read first, SQLite refuses the write at once.
            let tx = db.conn().unchecked_transaction()?;
            match db.apply_default_for_client_day(date(data)?) {
                Err(error) if can_retry(&error) => Ok(json!(false)),
                count => {
                    let count = count?;
                    tx.commit()?;
                    Ok(json!(count))
                }
            }
        }
        "kitchenIndex" | "kitchenItem" => {
            let tx = db.conn().unchecked_transaction()?;
            let result = if method == "kitchenIndex" {
                index(db, date(data)?)?
            } else {
                item(db, id(data)?)?
            };
            tx.commit()?;
            Ok(result)
        }
        "kitchenSave" => save(db, data),
        "kitchenRetire" => {
            let removed = if data["recipe"].as_bool().context("Choose a food type")? {
                db.delete_recipe(id(data)?)?
            } else {
                db.delete_custom_food(id(data)?)?
            };
            ensure!(removed, "This food has already been removed");
            Ok(json!(true))
        }
        "kitchenTemplate" => Ok(json!(db.save_template(
            date(&data["date"])?,
            name(&data["name"])?,
            meal(data)?
        )?)),
        "kitchenDelete" => {
            db.delete_day_template(id(data)?)?;
            Ok(json!(true))
        }
        "kitchenDefault" => {
            let tx = Transaction::new_unchecked(db.conn(), TransactionBehavior::Immediate)?;
            let selected = if data["id"].is_null() {
                ensure!(data.get("id").is_some(), "Missing selection");
                None
            } else {
                let selected = id(data)?;
                ensure!(
                    db.list_day_templates()?
                        .iter()
                        .any(|t| t.id == selected && t.entry_count > 0),
                    "Select a nonempty template"
                );
                Some(selected)
            };
            db.set_default_day_template(selected)?;
            tx.commit()?;
            Ok(json!(true))
        }
        "kitchenApply" => apply(db, data),
        _ => bail!("Unknown library action"),
    }
}

fn index(db: &Database, day: NaiveDate) -> Result<Value> {
    let mut stmt = db.conn().prepare(
        "SELECT id, description, brand, is_recipe FROM foods
         WHERE id<0 AND deleted_at IS NULL AND (is_custom=1 OR is_recipe=1)
         ORDER BY created_at DESC,id",
    )?;
    let foods = stmt
        .query_map([], |r| {
            Ok(json!({
                "id":r.get::<_,i64>(0)?, "description":r.get::<_,String>(1)?,
                "brand":r.get::<_,Option<String>>(2)?, "recipe":r.get::<_,bool>(3)?
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut stmt = db.conn().prepare(&format!(
        "SELECT de.meal, f.description, de.gram_weight,
                CASE WHEN {PER_SERVING} THEN {SERVING_QTY} END
         FROM day_template_entries de JOIN foods f ON f.id=de.food_id
         WHERE de.template_id=?1 AND de.deleted_at IS NULL ORDER BY de.meal,de.sort_order,de.id",
    ))?;
    let mut templates = vec![];
    for t in db.list_day_templates()? {
        let items = stmt.query_map([t.id], |r| Ok(json!({
            "meal":r.get::<_,String>(0)?, "description":r.get::<_,String>(1)?, "grams":r.get::<_,f64>(2)?,
            "servings":r.get::<_,Option<f64>>(3)?
        })))?.collect::<rusqlite::Result<Vec<_>>>()?;
        templates.push(
            json!({"id":t.id,"name":t.name,"kind":t.kind,"isDefault":t.is_default,"items":items}),
        );
    }
    let entries = db.get_diary_entries(day)?;
    let meals: Vec<_> = db
        .get_daily_meals(day)?
        .iter()
        .map(|m| json!({"name":m,"count":entries.iter().filter(|e| e.meal==*m).count()}))
        .collect();
    Ok(json!({"foods":foods,"templates":templates,"meals":meals}))
}

fn item(db: &Database, food_id: i64) -> Result<Value> {
    let f = db
        .get_food(food_id)?
        .context("This food is no longer available")?;
    ensure!(f.is_custom || f.is_recipe, "Select a saved food");
    let (brand, gtin): (Option<String>, Option<String>) = db.conn().query_row(
        "SELECT f.brand,b.gtin FROM foods f LEFT JOIN food_barcodes b ON b.food_id=f.id WHERE f.id=?1",
        [food_id], |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut stmt = db.conn().prepare(
        "SELECT i.food_id, f.description, i.gram_weight, f.deleted_at IS NOT NULL
         FROM recipe_ingredients i JOIN foods f ON f.id=i.food_id
         WHERE i.recipe_id=?1 ORDER BY i.sort_order",
    )?;
    let mut ingredients = vec![];
    let mut rows = stmt.query([food_id])?;
    while let Some(row) = rows.next()? {
        let id = row.get::<_, i64>(0)?;
        ingredients.push(json!({"id":id,"description":row.get::<_,String>(1)?,
            "grams":row.get::<_,f64>(2)?,"kcal":db.search_macros(id)?.kcal,
            "retired":row.get::<_,bool>(3)?}));
    }
    let mut nutrients = serde_json::Map::new();
    for n in db.get_food_nutrients(food_id)? {
        nutrients.insert(n.nutrient_id.to_string(), json!(n.amount));
    }
    let portions = db.get_food_portions(food_id)?;
    let per_serving = crate::food::per_serving(&portions);
    let (unit, grams) = match portions.into_iter().next() {
        Some(p) => (p.description.unwrap_or(p.unit), p.gram_weight),
        None => ("serving".to_string(), 100.0),
    };
    // A fixed weight can equal an even fraction of the batch, so never
    // infer the editing mode from the weight of an imported recipe.
    let servings = db
        .setting(&format!("recipe_servings/{food_id}"))?
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|n| {
            let total: f64 = ingredients.iter().filter_map(|i| i["grams"].as_f64()).sum();
            (grams * n - total).abs() <= total * 1e-10 && *n > 0.
        });
    Ok(
        json!({"id":food_id,"description":f.description,"brand":brand,"recipe":f.is_recipe,"servings":servings,
        "yield_grams":db.finished_weight(food_id)?, "gtin":gtin,
        "unit":unit,"grams":grams,"per_serving":per_serving,"ingredients":ingredients,"nutrients":nutrients}),
    )
}

fn save(db: &Database, data: &Value) -> Result<Value> {
    let recipe = data["recipe"].as_bool().context("Choose a food type")?;
    let original = data.get("id").map(|_| id(data)).transpose()?;
    let title = name(&data["description"])?;
    let unit = name(&data["unit"])?;
    let tx = Transaction::new_unchecked(db.conn(), TransactionBehavior::Immediate)?;
    let new_id = if recipe {
        let rows = data["ingredients"]
            .as_array()
            .context("Select ingredients")?;
        ensure!(
            !rows.is_empty() && rows.len() <= 500,
            "Choose 1 to 500 ingredients"
        );
        let mut ingredients = vec![];
        for row in rows {
            let ingredient = id(row)?;
            ensure!(
                Some(ingredient) != original,
                "A recipe cannot contain itself"
            );
            // Permit an unchanged, retired ingredient only in a recipe that already had it.
            ensure!(db.get_food(ingredient)?.is_some() || tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM recipe_ingredients WHERE recipe_id=?1 AND food_id=?2)",
                params![original,ingredient], |r| r.get::<_,bool>(0))?,
                "An ingredient is no longer available");
            ingredients.push((ingredient, number(&row["grams"], GRAMS)?));
        }
        let servings = number(&data["servings"], RECIPE_SERVINGS)?;
        let grams = if data["grams"].is_null() {
            GRAMS.check(ingredients.iter().map(|(_, g)| g).sum::<f64>() / servings)?;
            None
        } else {
            Some(number(&data["grams"], GRAMS)?)
        };
        db.insert_recipe_rows(title, &ingredients, servings, Some(unit), grams, original)?
    } else {
        insert_food(db, data, unit, number(&data["grams"], GRAMS)?)?
    };
    if let Some(old) = original {
        // Older clients omit the field. Only an explicit clear retires a
        // saved barcode. Keep the original food intact for past entries.
        if !recipe && data.get("gtin").is_none() {
            tx.execute(
                "INSERT INTO food_barcodes(food_id,gtin)
                 SELECT ?1,gtin FROM food_barcodes WHERE food_id=?2",
                params![new_id, old],
            )?;
        }
        // Keep a serving without a weight as one.
        tx.execute(
            "UPDATE food_portions SET unit='label serving' WHERE food_id=?1 AND EXISTS(
                 SELECT 1 FROM food_portions WHERE food_id=?2 AND unit='label serving')",
            params![new_id, old],
        )?;
        // Only the first portion is editable in this form.
        tx.execute(
            "INSERT INTO food_portions(food_id,amount,unit,gram_weight,description)
             SELECT ?1,amount,unit,gram_weight,description FROM food_portions
             WHERE food_id=?2 ORDER BY id LIMIT -1 OFFSET 1",
            params![new_id, old],
        )?;
        ensure!(
            old != new_id && db.retire_food_rows(old, recipe)?,
            "This item changed. Reopen the library."
        );
    }
    tx.commit()?;
    Ok(json!(new_id))
}

fn apply(db: &Database, data: &Value) -> Result<Value> {
    let template = id(data)?;
    let day = date(&data["date"])?;
    let replace = data["replace"]
        .as_bool()
        .context("Choose how to apply the template")?;
    // The shared whole-day action also supports a single meal in its original slot.
    let Some(target) = meal(data)? else {
        let count = replace_day(db, day, data, |db| {
            db.apply_day_template(template, day, replace)
        })?;
        return Ok(json!(count));
    };
    ensure!(!replace, "Only a full day can replace diary entries");
    let tx = Transaction::new_unchecked(db.conn(), TransactionBehavior::Immediate)?;
    let meals = db.get_daily_meals(day)?;
    let target = find_meal(&meals, target).context("This meal changed")?;
    let mut stmt = tx.prepare(
        "SELECT e.meal, e.food_id, e.serving_qty, e.serving_unit, e.gram_weight
         FROM day_template_entries e JOIN day_templates t ON t.id=e.template_id
         WHERE t.id=?1 AND e.deleted_at IS NULL AND t.deleted_at IS NULL ORDER BY e.sort_order,e.id")?;
    let mut rows = stmt.query([template])?;
    let mut source = None;
    let mut count = 0;
    while let Some(row) = rows.next()? {
        let slot: String = row.get(0)?;
        ensure!(
            source.get_or_insert(slot.clone()) == &slot,
            "Choose a single meal template"
        );
        db.add_diary_entry(
            day,
            target,
            row.get(1)?,
            row.get(2)?,
            row.get::<_, Option<String>>(3)?.as_deref(),
            row.get(4)?,
        )?;
        count += 1;
    }
    ensure!(count > 0, "No foods in this template");
    drop(rows);
    drop(stmt);
    tx.commit()?;
    Ok(json!(count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::dispatch as request;

    #[test]
    fn finished_or_legacy_recipe_edits_keep_the_original_nutrition_basis() -> Result<()> {
        for known in [false, true] {
            let db = Database::open_in_memory()?;
            let ingredient = db.create_custom_food("Grain", 100., 4., 18., 1.)?;
            let cooked = db.create_recipe_with_portion(
                "Rice",
                &[(ingredient, 1000.)],
                4.,
                Some("bowl"),
                Some(200.),
            )?;
            // The phone weighed 800 g after cooking. Earlier snapshots
            // preserve the resulting nutrient values but omit that weight.
            db.conn().execute(
                "UPDATE food_nutrients SET amount=amount*1.25 WHERE food_id=?1",
                [cooked],
            )?;
            if known {
                db.set_setting(&format!("recipe_yield/{cooked}"), "800")?;
            }
            let mut form = json!({"id":cooked,"description":"Rice bowls","recipe":true,
                "servings":1,"unit":"bowl","grams":200,
                "ingredients":[{"id":ingredient,"grams":1000}]});
            let save = |payload: &Value| -> Result<Value> {
                let id = request(&db, "kitchenSave", json!([payload]))?;
                request(&db, "kitchenItem", json!([{"id":id}]))
            };
            let renamed = save(&form)?;
            assert_eq!(renamed["nutrients"]["1008"], 125.);
            assert_eq!(renamed["nutrients"]["1003"], 5.);
            assert_eq!(renamed["grams"], 200.);
            assert_eq!(renamed["yield_grams"], json!(known.then_some(800.0)));
            form["id"] = renamed["id"].clone();
            form["ingredients"][0]["grams"] = json!(1200.);
            let changed = save(&form)?;
            assert_eq!(
                changed["nutrients"]["1008"],
                if known { 150. } else { 100. }
            );
            assert_eq!(changed["grams"], 200.);
            assert_eq!(changed["yield_grams"], renamed["yield_grams"]);
            form["id"] = changed["id"].clone();
            form["grams"] = Value::Null;
            form["servings"] = json!(4);
            let automatic = save(&form)?;
            assert_eq!(automatic["nutrients"]["1008"], 100.);
            assert_eq!(automatic["grams"], 300.);
            assert_eq!(automatic["servings"], 4.);
            assert!(automatic["yield_grams"].is_null());
        }
        Ok(())
    }

    #[test]
    fn library_revisions_and_retirement_keep_recipes_and_past_entries() -> Result<()> {
        let db = Database::open_in_memory()?;
        let date = "2031-09-11";
        let mut food = json!({"description":"Oat base", "recipe":false, "grams":40, "unit":"cup",
                              "nutrients":{"1008":125,"1003":0}});
        let id = request(&db, "kitchenSave", json!([food]))?;
        request(
            &db,
            "addDiaryEntry",
            json!([{"date":date,"meal":"Lunch","food_id":id,
                   "serving_qty":1,"serving_unit":"cup","gram_weight":40}]),
        )?;
        let mut recipe = json!({"description":"Three cups", "recipe":true, "servings":2, "unit":"portion",
            "ingredients":[{"id":id,"grams":120}]});
        let original = request(&db, "kitchenSave", json!([recipe]))?;
        let info = request(&db, "kitchenItem", json!([{"id":original}]))?;
        assert_eq!(info["grams"], 60.0);
        assert_eq!(info["servings"], 2.0);
        assert_eq!(info["nutrients"]["1008"], 125.0);
        assert_eq!(info["nutrients"]["1003"], 0.0);
        assert!(info["nutrients"]["1004"].is_null());
        food["id"] = id.clone();
        db.conn().execute(
            "INSERT INTO food_portions(food_id,amount,unit,gram_weight) VALUES (?1,1,'tbsp',5)",
            [id.as_i64().unwrap()],
        )?;
        food["nutrients"]["1008"] = json!(250);
        let revised = request(&db, "kitchenSave", json!([food]))?;
        assert_ne!(id, revised);
        let portions = db.get_food_portions(revised.as_i64().unwrap())?;
        assert_eq!(portions.len(), 2);
        assert_eq!(portions[1].gram_weight, 5.0);
        assert!(request(&db, "kitchenSave", json!([food])).is_err());
        assert_eq!(
            request(&db, "search", json!(["Oat base"]))?
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let snapshot = request(&db, "day", json!([date]))?;
        assert_eq!(
            snapshot["catalog"][id.to_string()]["nutrients"]["1008"],
            125.0
        );
        recipe["id"] = original.clone();
        recipe["grams"] = json!(25);
        let new = request(&db, "kitchenSave", json!([recipe]))?;
        assert!(request(&db, "kitchenItem", json!([{"id":new}]))?["servings"].is_null());
        assert_eq!(
            request(&db, "kitchenItem", json!([{"id":new}]))?["grams"],
            25.0
        );
        request(&db, "kitchenRetire", json!([{"id":new,"recipe":true}]))?;
        let index = request(&db, "kitchenIndex", json!([date]))?;
        assert_eq!(index["foods"].as_array().unwrap().len(), 1);
        Ok(())
    }

    #[test]
    fn meal_template_can_move_and_day_default_only_applies_once() -> Result<()> {
        let db = Database::open_in_memory()?;
        let now = chrono::Local::now().date_naive();
        let day = now.pred_opt().unwrap();
        let food = db.create_custom_food("Berries", 30.0, 0.0, 7.0, 0.0)?;
        for meal in ["Breakfast", "Lunch"] {
            db.add_diary_entry(day, meal, food, 2.0, Some("small"), 50.0)?;
        }
        let save = |meal: Option<&str>| {
            request(
                &db,
                "kitchenTemplate",
                json!([{"date":day,"name":"Favorites","meal":meal}]),
            )
        };
        let lunch = save(Some("Lunch"))?;
        let full = save(None)?;
        assert!(save(Some("Dinner")).is_err());
        let tomorrow = now.succ_opt().unwrap();
        let target = tomorrow.succ_opt().unwrap();
        let apply = |id: Value| {
            request(
                &db,
                "kitchenApply",
                json!([{"date":target,"meal":"Snacks","id":id,"replace":false}]),
            )
        };
        assert_eq!(apply(lunch)?, 1);
        assert!(apply(full.clone()).is_err());
        let entries = db.get_diary_entries(target)?;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].meal, "Snacks");
        request(&db, "kitchenDefault", json!([{"id":full}]))?;
        assert!(request(&db, "kitchenDefault", json!([{"id":-1}])).is_err());
        assert_eq!(request(&db, "kitchenAuto", json!([now]))?, 2);
        assert!(request(&db, "kitchenAuto", json!([now]))?.is_null());
        assert!(db.maybe_apply_default_template(tomorrow)?.is_none());
        assert_eq!(request(&db, "kitchenAuto", json!([tomorrow]))?, 2);
        let later = target.succ_opt().unwrap();
        assert!(request(&db, "kitchenAuto", json!([later]))?.is_null());
        let frequent = |end| request(&db, "getFrequentFoodIds", json!([1, 15, end]));
        assert_eq!(frequent(tomorrow)?, json!([food]));
        assert_eq!(frequent(later)?, json!([]));
        request(&db, "kitchenDelete", json!([{"id":full}]))?;
        assert_eq!(db.default_day_template()?, None);
        assert_eq!(db.get_diary_entries(now)?.len(), 2);
        Ok(())
    }
}
