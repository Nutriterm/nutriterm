//! What an assistant can do. Reads come straight from the diary. Every change
//! goes through [`desktop::dispatch`], like a click in the app, so it is
//! validated, saved, synced and undone the same way.
use crate::app::NutrientTargets;
use crate::barcode_library::Library;
use crate::db::{Database, UserProfile};
use crate::desktop::{self, dispatch};
use crate::food::{by_weight, portion_name, DiaryEntry};
use crate::food_facts::Limited;
use crate::nutrition::*;
use crate::search::FoodSearch;
use anyhow::{bail, ensure, Context, Result};
use chrono::{Datelike, Duration, NaiveDate};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};
use std::time::Instant;

/// Finds a barcode the diary doesn't have, by its 14 digits. The product has a
/// `source`, `name`, `brand`, `nutrients` per 100 of `per`, and a `serving`.
pub type Lookup = Box<dyn Fn(&str) -> Result<Option<Value>> + Send>;

/// Looks in the downloaded packaged foods first. `online` answers with nothing
/// unless its program's switch is on.
pub fn packages(
    library: Option<Arc<Library>>,
    online: impl Fn(&str) -> Result<Value> + Send + 'static,
) -> Lookup {
    Box::new(move |code| {
        let here = library.as_ref().map(|library| library.find(code));
        let (source, mut product) = match here.transpose()?.flatten() {
            Some(item) => ("Open Food Facts library", serde_json::to_value(item.food)?),
            None => ("Open Food Facts", online(code)?),
        };
        ensure!(product != "limited", Limited);
        Ok(product.is_object().then(|| {
            product["source"] = json!(source);
            product
        }))
    })
}

type Args = Map<String, Value>;

const MACROS: [i64; 4] = [ENERGY_KCAL, PROTEIN, CARBOHYDRATE, TOTAL_FAT];
/// The rest of what a day shows without being asked for everything.
const MAIN: [i64; 4] = [FIBER, SUGAR, SATURATED_FAT, SODIUM];
/// What packages print.
const LABEL: [i64; 41] = [
    ENERGY_KCAL,
    PROTEIN,
    CARBOHYDRATE,
    TOTAL_FAT,
    SATURATED_FAT,
    TRANS_FAT,
    MONOUNSATURATED_FAT,
    POLYUNSATURATED_FAT,
    CHOLESTEROL,
    SODIUM,
    FIBER,
    SUGAR,
    ADDED_SUGARS,
    POTASSIUM,
    CALCIUM,
    IRON,
    MAGNESIUM,
    PHOSPHORUS,
    ZINC,
    COPPER,
    MANGANESE,
    SELENIUM,
    IODINE,
    VITAMIN_A,
    VITAMIN_C,
    VITAMIN_D,
    VITAMIN_E,
    VITAMIN_K,
    THIAMIN,
    RIBOFLAVIN,
    NIACIN,
    PANTOTHENIC_ACID,
    VITAMIN_B6,
    FOLATE,
    VITAMIN_B12,
    BIOTIN,
    CHOLINE,
    EPA,
    DHA,
    ALCOHOL,
    CAFFEINE,
];
/// The app goes by sodium, and labels outside North America print salt.
const SALT: &str = "salt_g";
const SODIUM_MG_PER_SALT_G: f64 = 400.0;

const MOST_FOODS: f64 = 25.0;
const MOST_PORTIONS: usize = 12;
const MOST_SAVED: usize = 100;
const MOST_DAYS: i64 = 92;

/// The date where the person is, on a host that keeps UTC.
pub fn today_at(utc_offset_minutes: i32) -> NaiveDate {
    let offset = Duration::minutes(utc_offset_minutes.into());
    (chrono::Utc::now() + offset).date_naive()
}

/// `sodium_mg`: the unit is in the name, so a number can't be misread.
fn key(id: i64) -> String {
    let name = nutrient_alias(id).unwrap_or_default();
    match nutrient_unit(id) {
        "kcal" => name.to_owned(),
        unit => format!("{name}_{unit}"),
    }
}

fn round(value: f64, decimals: i32) -> f64 {
    let factor = 10f64.powi(decimals);
    (value * factor).round() / factor
}

fn decimals(id: i64) -> i32 {
    if id == ENERGY_KCAL {
        0
    } else {
        2
    }
}

fn amount(id: i64, value: f64) -> f64 {
    round(value, decimals(id))
}

static TOOLS: LazyLock<Vec<Value>> = LazyLock::new(|| {
    let date = json!({"type": "string", "format": "date", "description": "YYYY-MM-DD. Today if left out."});
    let meal =
        json!({"type": "string", "description": "One of the day's meals, such as Breakfast."});
    let grams =
        json!({"type": "number", "exclusiveMinimum": 0, "description": "Total weight eaten."});
    let entry = json!({"type": "integer", "description": "From get_day."});
    let nutrients: Map<String, Value> = LABEL
        .iter()
        .map(|id| key(*id))
        .chain([SALT.to_owned()])
        .map(|name| (name, json!({"type": "number", "minimum": 0})))
        .collect();
    let names: Vec<_> = LABEL.iter().map(|id| key(*id)).collect();
    // Reads, then additions, then what replaces or removes something.
    let read = json!({"readOnlyHint": true, "openWorldHint": false});
    let add = json!({"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false});
    let replace = json!({"readOnlyHint": false, "destructiveHint": true, "openWorldHint": false});
    let tool = |name: &str,
                title: &str,
                text: &str,
                hints: &Value,
                required: &[&str],
                properties: Value| {
        json!({
            "name": name, "title": title, "description": text, "annotations": hints,
            "inputSchema": {
                "type": "object", "properties": properties, "required": required,
                "additionalProperties": false,
            },
        })
    };
    vec![
        tool(
            "search_foods",
            "Search foods",
            "Find foods by name, brand or barcode, with their portions and nutrients. \
             Search before logging. A barcode can also find a product that isn't in the diary yet, \
             which log_new_food can log.",
            &json!({"readOnlyHint": true, "openWorldHint": true}),
            &["query"],
            json!({
                "query": {"type": "string", "description": "A name, or the digits of a barcode."},
                "limit": {"type": "integer", "minimum": 1, "maximum": MOST_FOODS, "default": 10},
            }),
        ),
        tool(
            "get_day",
            "Read a day",
            "One day of the diary: meals and foods with their entry IDs, totals against goals, \
             water, weight, sleep, activities and the note.",
            &read,
            &[],
            json!({
                "date": date,
                "all_nutrients": {"type": "boolean", "description": "Also vitamins, minerals and the rest."},
            }),
        ),
        tool(
            "get_range",
            "Read a range",
            "Calories, macros, the calorie goal, water, weight, body fat and sleep over several days, \
             with averages. Weeks and months show the average of the days that have a value.",
            &read,
            &["from"],
            json!({
                "from": {"type": "string", "format": "date", "description": "YYYY-MM-DD."},
                "to": date,
                "by": {
                    "type": "string", "enum": ["day", "week", "month"], "default": "day",
                    "description": format!("Days cover up to {MOST_DAYS} days."),
                },
                "nutrients": {
                    "type": "array", "maxItems": 10, "items": {"type": "string", "enum": names},
                    "description": "More nutrients to include.",
                },
            }),
        ),
        tool(
            "list_saved",
            "List recipes and templates",
            "Saved recipes, which log_food can log, and saved meals and days, which log_template can log.",
            &read,
            &[],
            json!({"query": {"type": "string", "description": "Only names with this text."}}),
        ),
        tool(
            "log_food",
            "Log a food",
            "Log a food from search_foods or a recipe from list_saved. \
             Give grams, or servings of one of its portions.",
            &add,
            &["food_id", "meal"],
            json!({
                "food_id": {"type": "integer"},
                "meal": meal, "date": date, "grams": grams,
                "servings": {"type": "number", "exclusiveMinimum": 0, "description": "How many of the portion."},
                "portion": {"type": "string", "description": "A portion's name. The food's first one if left out."},
            }),
        ),
        tool(
            "log_new_food",
            "Log a new food",
            "Log a food that search_foods doesn't have, from its label or the person's own numbers. \
             It is also saved for next time. Leave out nutrients you don't know, and give 0 only for a stated 0.",
            &add,
            &["name", "meal", "nutrients", "per"],
            json!({
                "name": {"type": "string"},
                "brand": {"type": "string"},
                "barcode": {"type": "string", "description": "The digits on the package."},
                "meal": meal, "date": date,
                "nutrients": {
                    "type": "object", "properties": nutrients, "additionalProperties": false,
                    "minProperties": 1,
                },
                "per": {
                    "type": "string", "enum": ["serving", "100g", "100ml"],
                    "description": "What the nutrients are for. 100 ml counts as 100 g.",
                },
                "serving_name": {"type": "string", "description": "Such as 2 cookies. With per 100g or 100ml it needs serving_grams."},
                "serving_grams": {
                    "type": "number", "exclusiveMinimum": 0,
                    "description": "Weight of one serving. Leave it out if the label has none.",
                },
                "servings": {"type": "number", "exclusiveMinimum": 0, "description": "How many were eaten. 1 if left out."},
                "grams": {"type": "number", "exclusiveMinimum": 0, "description": "Total weight eaten, instead of servings."},
            }),
        ),
        tool(
            "log_template",
            "Log a saved meal or day",
            "Log every food of a template from list_saved.",
            &add,
            &["template_id"],
            json!({
                "template_id": {"type": "integer"},
                "date": date,
                "meal": {"type": "string", "description": "Where a saved meal goes, if not its own meal."},
            }),
        ),
        tool(
            "edit_entry",
            "Edit an entry",
            "Change the amount of a diary entry, its meal, or both.",
            &replace,
            &["entry_id"],
            json!({
                "entry_id": entry, "grams": grams, "meal": meal,
                "servings": {"type": "number", "exclusiveMinimum": 0, "description": "The new count of the same portion. Only for an entry that shows servings."},
            }),
        ),
        tool(
            "delete_entry",
            "Delete an entry",
            "Remove one food from the diary.",
            &replace,
            &["entry_id"],
            json!({"entry_id": entry}),
        ),
        tool(
            "log_weight",
            "Log weight",
            "Save the person's weight for a day. It replaces that day's weight.",
            &replace,
            &["weight", "unit"],
            json!({
                "weight": {"type": "number", "exclusiveMinimum": 0},
                "unit": {"type": "string", "enum": ["kg", "lb"]},
                "date": date,
            }),
        ),
        tool(
            "log_water",
            "Log water",
            "Add water to a day. A negative amount takes some away.",
            &add,
            &["amount_ml"],
            json!({"amount_ml": {"type": "integer"}, "date": date}),
        ),
        tool(
            "undo_change",
            "Undo a change",
            "Undo a change you made, by the change_id it returned. Start with the latest one.",
            &replace,
            &["change_id"],
            json!({"change_id": {"type": "string"}}),
        ),
    ]
});

fn writes(tool: &Value) -> bool {
    tool["annotations"]["readOnlyHint"] != true
}

/// The tools, always in the same order. A read-only assistant isn't told
/// about the others.
pub(super) fn list(write: bool) -> Vec<Value> {
    let offered = TOOLS.iter().filter(|tool| write || !writes(tool));
    offered.cloned().collect()
}

pub(super) fn offered(name: &str, write: bool) -> bool {
    TOOLS
        .iter()
        .any(|tool| tool["name"] == name && (write || !writes(tool)))
}

/// Sixty calls at once, then two a second. A model caught in a loop stops here.
struct Pace {
    left: f64,
    at: Instant,
}

impl Pace {
    const MOST: f64 = 60.0;

    fn new() -> Self {
        Self {
            left: Self::MOST,
            at: Instant::now(),
        }
    }

    fn take(&mut self) -> bool {
        let now = Instant::now();
        let earned = now.duration_since(self.at).as_secs_f64() * 2.0;
        self.left = (self.left + earned).min(Self::MOST);
        self.at = now;
        let taken = self.left >= 1.0;
        if taken {
            self.left -= 1.0;
        }
        taken
    }
}

/// A change this assistant made and can still undo.
struct Change {
    id: String,
    step: i64,
    day: NaiveDate,
}

/// One assistant's connection to the diary. Undo belongs to a connection, so
/// it never reaches what the person or another assistant did.
pub struct Tools {
    db: Database,
    write: bool,
    today: Box<dyn Fn() -> NaiveDate + Send>,
    lookup: Lookup,
    pace: Pace,
    /// Tells this connection's changes from those of an earlier one.
    name: String,
    made: usize,
    changes: Vec<Change>,
}

impl Tools {
    /// Without `write`, SQLite itself refuses every change as well.
    pub fn new(
        db: Database,
        write: bool,
        today: impl Fn() -> NaiveDate + Send + 'static,
        lookup: Lookup,
    ) -> Result<Self> {
        desktop::initialize(&db)?;
        if !write {
            db.conn().execute_batch("PRAGMA query_only=ON")?;
        }
        let mut name = uuid::Uuid::new_v4().simple().to_string();
        name.truncate(8);
        Ok(Self {
            db,
            write,
            today: Box::new(today),
            lookup,
            pace: Pace::new(),
            name,
            made: 0,
            changes: Vec::new(),
        })
    }

    pub fn writes(&self) -> bool {
        self.write
    }

    /// Run one tool. The error is for the assistant, so it can correct itself.
    pub fn call(&mut self, name: &str, args: &Args) -> Result<Value, String> {
        if !self.pace.take() {
            return Err("Too many requests. Wait a few seconds.".into());
        }
        self.run(name, args).map_err(|error| plain(&error))
    }

    fn run(&mut self, name: &str, args: &Args) -> Result<Value> {
        let tool = TOOLS
            .iter()
            .find(|tool| tool["name"] == name && (self.write || !writes(tool)));
        check(tool.context("Unknown tool.")?, args)?;
        match name {
            "search_foods" => self.search(args),
            "get_day" => self.day(args),
            "get_range" => self.range(args),
            "list_saved" => self.saved(args),
            "log_food" => self.log_food(args),
            "log_new_food" => self.log_new_food(args),
            "log_template" => self.log_template(args),
            "edit_entry" => self.edit(args),
            "delete_entry" => self.delete(args),
            "log_weight" => self.weight(args),
            "log_water" => self.water(args),
            "undo_change" => self.undo(args),
            _ => bail!("Unknown tool."),
        }
    }

    fn date(&self, args: &Args, name: &str) -> Result<NaiveDate> {
        text(args, name)?.map_or_else(|| Ok((self.today)()), date)
    }

    fn meal(&self, args: &Args, day: NaiveDate) -> Result<Option<String>> {
        let Some(asked) = text(args, "meal")? else {
            return Ok(None);
        };
        let meals = self.db.get_daily_meals(day)?;
        if let Some(meal) = desktop::find_meal(&meals, asked) {
            return Ok(Some(meal.clone()));
        }
        bail!(
            "{day} has no meal with that name. Choose one of: {}.",
            meals.join(", ")
        )
    }

    // ── Reading ──────────────────────────────────────────

    fn search(&self, args: &Args) -> Result<Value> {
        let query = text(args, "query")?.unwrap_or_default();
        ensure!(query.len() <= 1024, "Search text too long.");
        let limit = number(args, "limit")?.unwrap_or(10.0);
        ensure!(
            (1.0..=MOST_FOODS).contains(&limit) && limit.fract() == 0.0,
            "Choose a limit from 1 to {MOST_FOODS}."
        );
        let limit = limit as usize;
        let found = self.db.search_foods(query, limit.max(50));
        let found = FoodSearch::from_db(&self.db).rank(query, found, limit);
        let mut foods = Vec::new();
        for hit in found {
            let details = self.db.search_details(&[hit.food_id])?.remove(0);
            let macros = self.db.search_macros(hit.food_id)?;
            let mut food = json!({
                "food_id": hit.food_id, "name": hit.description, "brand": hit.brand,
                "source": details.source.as_deref().unwrap_or("custom"),
                "barcode": details.gtin,
                "nutrients_per": if details.per_serving { "serving" } else { "100 g" },
                "portions": self.portions(hit.food_id)?.into_iter().map(|(name, grams)| {
                    if details.per_serving { json!({"name": name}) } else { json!({"name": name, "grams": grams}) }
                }).collect::<Vec<_>>(),
            });
            put_macros(
                &mut food,
                [macros.kcal, macros.protein, macros.carbs, macros.fat],
            );
            if let Some((servings, portion, grams)) = self.db.last_serving_for_food(hit.food_id)? {
                food["last_logged"] = serving(
                    servings,
                    portion.as_deref(),
                    (!details.per_serving).then_some(grams),
                );
            }
            foods.push(without_nulls(food));
        }
        let mut answer = json!({"foods": foods});
        let code = crate::normalize_barcode(query);
        if let Some(code) = code.filter(|_| foods.is_empty()) {
            match (self.lookup)(&code) {
                Ok(None) => {}
                Ok(Some(product)) => {
                    answer["product"] = found_product(&product, query);
                    answer["next"] = json!("Not in the diary yet. Check it against the package, then use log_new_food.");
                }
                Err(error) => answer["lookup"] = json!(plain(&error)),
            }
        }
        Ok(answer)
    }

    /// Named portions and what one of each weighs. The first is the default.
    fn portions(&self, food: i64) -> Result<Vec<(String, f64)>> {
        let mut portions: Vec<(String, f64)> = Vec::new();
        for portion in self.db.get_food_portions(food)? {
            let name = portion.description.unwrap_or(portion.unit);
            let name = name.trim();
            let named = !name.is_empty() && !name.eq_ignore_ascii_case("undetermined");
            let weighed = portion.gram_weight.is_finite() && portion.gram_weight > 0.0;
            if named && weighed && portions.iter().all(|(other, _)| other != name) {
                portions.push((name.to_owned(), portion.gram_weight));
            }
        }
        portions.truncate(MOST_PORTIONS);
        Ok(portions)
    }

    fn goals(&self, day: NaiveDate) -> Result<Goals> {
        let profile = self.db.get_profile()?;
        let mut extra = self.db.included_kcal_on(day)? as f64;
        if profile.tef_enabled {
            let eaten = self.db.daily_macro_totals(day)?;
            extra += tef_kcal(eaten.protein, eaten.carbs, eaten.fat);
        }
        let weight = self.db.last_weight(day)?.map(|(_, kg, _)| kg);
        Ok(Goals {
            budget: daily_calorie_budget(&profile, weight, extra),
            targets: NutrientTargets::read(&self.db)?,
            profile,
        })
    }

    /// Each nutrient's amount next to its goal, as the diary shows them.
    fn totals(&self, day: NaiveDate, ids: &[i64], every: bool) -> Result<Value> {
        let report = self.db.nutrient_report(day)?;
        let goals = self.goals(day)?;
        let mut totals = Map::new();
        for id in ids {
            let known = report.reported(*id);
            if known == 0 && every && !MACROS.contains(id) {
                continue;
            }
            let mut total = json!({
                "amount": if report.entries == 0 { Some(0.0) } else { report.amount(*id).map(|n| amount(*id, n)) },
            });
            goals.put(*id, &mut total);
            if known < report.entries {
                // The real total is higher.
                total["foods_without_a_value"] = json!(report.entries - known);
            }
            totals.insert(key(*id), without_nulls(total));
        }
        Ok(Value::Object(totals))
    }

    fn day(&self, args: &Args) -> Result<Value> {
        let day = self.date(args, "date")?;
        let every = match args.get("all_nutrients") {
            None | Some(Value::Null) => false,
            Some(value) => value.as_bool().context("all_nutrients is true or false.")?,
        };
        // Everything in the answer describes the same moment.
        let tx = self.db.conn().unchecked_transaction()?;
        let entries = self.db.get_diary_entries(day)?;
        let mut meals = self.db.get_daily_meals(day)?;
        for entry in &entries {
            if !meals.contains(&entry.meal) {
                meals.push(entry.meal.clone());
            }
        }
        let meals: Vec<_> = meals
            .into_iter()
            .map(|meal| {
                let foods = entries.iter().filter(|entry| entry.meal == meal);
                json!({"meal": meal, "foods": foods.map(saved_entry).collect::<Vec<_>>()})
            })
            .collect();
        let shown: Vec<i64> = if every {
            let named = |id: &i64| nutrient_alias(*id).is_some();
            ALL_TRACKED_NUTRIENTS
                .iter()
                .copied()
                .filter(named)
                .collect()
        } else {
            [MACROS, MAIN].concat()
        };
        let activities: Vec<_> = self
            .db
            .activities_on(day)?
            .into_iter()
            .map(|a| json!({"name": a.name, "calories": a.kcal, "added_to_goal": a.included}))
            .collect();
        let answer = json!({
            "date": day, "meals": meals, "totals": self.totals(day, &shown, every)?,
            "water_ml": self.db.water_on(day)?, "water_goal_ml": water_target_ml(&self.db),
            "weight_kg": self.db.weight_on(day)?.map(|kg| round(kg, 2)),
            "body_fat_percent": self.db.body_fat_on(day)?.map(|n| round(n, 1)),
            "sleep_hours": self.db.sleep_on(day)?.map(|n| round(n, 2)),
            "activities": activities, "note": self.db.note_on(day)?.filter(|note| !note.is_empty()),
        });
        tx.commit()?;
        Ok(without_nulls(answer))
    }

    fn range(&self, args: &Args) -> Result<Value> {
        let from = date(text(args, "from")?.unwrap_or_default())?;
        let to = self.date(args, "to")?;
        ensure!(from <= to, "The range ends before it starts.");
        let by = text(args, "by")?.unwrap_or("day");
        ensure!(
            matches!(by, "day" | "week" | "month"),
            "by is day, week or month."
        );
        let days = (to - from).num_days() + 1;
        ensure!(
            by != "day" || days <= MOST_DAYS,
            "For more than {MOST_DAYS} days, use by week or month."
        );
        ensure!(days <= 3660, "Choose at most ten years.");
        let mut ids = MACROS.to_vec();
        match args.get("nutrients") {
            None | Some(Value::Null) => {}
            Some(names) => {
                for name in names.as_array().context("nutrients is a list of names.")? {
                    let id = LABEL.iter().find(|id| *name == key(**id));
                    let id = *id.context("Unknown nutrient. Use the names in this tool's list.")?;
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            }
        }
        let wanted: Vec<_> = ids.iter().map(i64::to_string).collect();
        let history = dispatch(&self.db, "history", json!([from, to, wanted]))?;
        let mut whole = Averages::default();
        let mut parts: BTreeMap<NaiveDate, Averages> = BTreeMap::new();
        for row in history.as_array().into_iter().flatten() {
            let day: NaiveDate = date(row["date"].as_str().unwrap_or_default())?;
            let first = match by {
                "week" => day - Duration::days(day.weekday().num_days_from_monday().into()),
                "month" => day.with_day(1).unwrap_or(day),
                _ => day,
            };
            let mut values = Vec::new();
            for id in &ids {
                if let Some(n) = row["values"][id.to_string()].as_f64() {
                    values.push((key(*id), n, decimals(*id)));
                }
            }
            let logged = !values.is_empty();
            let body = &row["values"];
            let goal = body["budget"]
                .as_f64()
                .or(body["estimated_budget"].as_f64());
            for (name, value, decimals) in [
                ("calorie_goal", goal, 0),
                ("water_ml", body["water"].as_f64(), 0),
                ("weight_kg", body["weight"].as_f64(), 2),
                ("body_fat_percent", body["body_fat"].as_f64(), 1),
                ("sleep_hours", body["sleep"].as_f64(), 2),
            ] {
                values.extend(value.map(|value| (name.to_owned(), value, decimals)));
            }
            if values.is_empty() {
                continue;
            }
            whole.add(&values, logged);
            parts
                .entry(first.max(from))
                .or_default()
                .add(&values, logged);
        }
        let rows: Vec<_> = parts
            .iter()
            .map(|(first, part)| {
                let mut row = part.read();
                if by == "day" {
                    row.insert("date".into(), json!(first));
                } else {
                    row.insert("from".into(), json!(first));
                    row.insert("days_with_food".into(), json!(part.logged));
                }
                Value::Object(row)
            })
            .collect();
        Ok(json!({
            "from": from, "to": to, "by": by, "days_with_food": whole.logged,
            "average": whole.read(), "rows": rows,
        }))
    }

    fn saved(&self, args: &Args) -> Result<Value> {
        let wanted = text(args, "query")?.unwrap_or_default().to_lowercase();
        let index = dispatch(&self.db, "kitchenIndex", json!([(self.today)()]))?;
        let matches = |name: &Value| {
            let name = name.as_str().unwrap_or_default().to_lowercase();
            name.contains(&wanted)
        };
        let rows = |name: &str| index[name].as_array().cloned().unwrap_or_default();
        let mut recipes: Vec<_> = rows("foods")
            .into_iter()
            .filter(|food| food["recipe"] == true && matches(&food["description"]))
            .collect();
        let mut templates: Vec<_> = rows("templates")
            .into_iter()
            .filter(|template| matches(&template["name"]))
            .collect();
        let hidden =
            recipes.len().saturating_sub(MOST_SAVED) + templates.len().saturating_sub(MOST_SAVED);
        recipes.truncate(MOST_SAVED);
        templates.truncate(MOST_SAVED);
        let mut answer = json!({"recipes": [], "templates": []});
        for recipe in recipes {
            let id = recipe["id"].as_i64().context("Missing ID")?;
            let macros = self.db.search_macros(id)?;
            let portion = self.portions(id)?.into_iter().next();
            let grams = portion.as_ref().map_or(100.0, |(_, grams)| *grams);
            let mut row = json!({
                "food_id": id, "name": recipe["description"],
                "serving": portion.as_ref().map(|(name, _)| name), "serving_grams": round(grams, 1),
            });
            let part = |n: Option<f64>| n.map(|n| n * grams / 100.0);
            put_macros(
                &mut row,
                [
                    part(macros.kcal),
                    part(macros.protein),
                    part(macros.carbs),
                    part(macros.fat),
                ],
            );
            answer["recipes"]
                .as_array_mut()
                .context("Expected a list")?
                .push(without_nulls(row));
        }
        for template in templates {
            let foods: Vec<_> = template["items"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|item| {
                    let grams = item["grams"]
                        .as_f64()
                        .filter(|_| item["servings"].is_null());
                    without_nulls(json!({
                        "meal": item["meal"], "name": item["description"],
                        "grams": grams.map(|n| round(n, 1)), "servings": item["servings"],
                    }))
                })
                .collect();
            answer["templates"].as_array_mut().context("Expected a list")?.push(json!({
                "template_id": template["id"], "name": template["name"], "covers": template["kind"], "foods": foods,
            }));
        }
        if hidden > 0 {
            answer["not_shown"] = json!(hidden);
        }
        Ok(answer)
    }

    // ── Changing ─────────────────────────────────────────

    /// Make one change as the app would. Returns its reply and undo handle.
    fn change(&mut self, method: &str, args: Value, day: NaiveDate) -> Result<(Value, Value)> {
        let before = desktop::last_change(&self.db).ok().flatten();
        let reply = dispatch(&self.db, method, args)?;
        ensure!(
            reply["changed"] != true,
            "The diary changed just now. Read the day again first."
        );
        // It is saved. Without a step, it just can't be undone from here.
        let step = desktop::last_change(&self.db).ok().flatten();
        let Some(step) = step.filter(|step| before != Some(*step)) else {
            return Ok((reply, Value::Null));
        };
        // A step can be counted again once the older ones are gone.
        self.changes.retain(|change| change.step < step);
        self.made += 1;
        let id = format!("{}-{}", self.name, self.made);
        self.changes.push(Change {
            id: id.clone(),
            step,
            day,
        });
        Ok((reply, json!(id)))
    }

    /// What every change answers: what was done, how to undo it, and the day.
    fn done(&self, what: &str, undo: Value, day: NaiveDate, more: Value) -> Result<Value> {
        let mut answer = json!({"done": what, "date": day});
        if undo.is_null() {
            answer["undo"] = json!("Not available. Use edit_entry or delete_entry.");
        } else {
            answer["change_id"] = undo;
            answer["undo"] = json!("Call undo_change with this change_id.");
        }
        for (name, value) in more.as_object().into_iter().flatten() {
            answer[name] = value.clone();
        }
        answer["day_totals"] = self.totals(day, &MACROS, false)?;
        Ok(without_nulls(answer))
    }

    fn log_food(&mut self, args: &Args) -> Result<Value> {
        let day = self.date(args, "date")?;
        let meal = self.meal(args, day)?.context("Choose a meal.")?;
        let food = whole(args, "food_id")?.context("Choose a food.")?;
        ensure!(
            self.db.get_food(food)?.is_some(),
            "There is no food with that ID. Use search_foods."
        );
        let (count, portion, grams) = self.serving(food, args)?;
        let (reply, undo) = self.change(
            "addDiaryEntry",
            json!([{
                "date": day, "meal": meal, "food_id": food, "serving_qty": count,
                "serving_unit": portion, "gram_weight": grams,
            }]),
            day,
        )?;
        let entry = self.entry(&reply["id"])?;
        self.done("Logged.", undo, day, json!({"entry": entry}))
    }

    /// The count, the portion and the total weight. Never a guess: a food
    /// without a portion of its own needs grams.
    fn serving(&self, food: i64, args: &Args) -> Result<(f64, Option<String>, f64)> {
        let details = self.db.search_details(&[food])?.remove(0);
        let count = number(args, "servings")?;
        let asked = text(args, "portion")?;
        if let Some(grams) = number(args, "grams")? {
            ensure!(!details.per_serving, NO_WEIGHT);
            ensure!(
                count.is_none() && asked.is_none(),
                "Give grams or servings, not both."
            );
            return Ok((1.0, None, grams));
        }
        let portions = self.portions(food)?;
        let names = || {
            portions
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join("; ")
        };
        let (name, weight) = match (
            asked,
            details.default_portion_label,
            details.default_portion_g,
        ) {
            (Some(asked), _, _) => {
                let same = |name: &str| name.to_lowercase() == asked.to_lowercase();
                let portion = portions.iter().find(|(name, _)| same(name)).cloned();
                portion.with_context(|| match portions.is_empty() {
                    true => "This food has no portions. Use grams.".to_owned(),
                    false => format!("Use grams or one of these portions: {}.", names()),
                })?
            }
            (None, Some(name), Some(grams)) if count.is_some() => (name, grams),
            _ if portions.is_empty() => bail!("Say how much in grams."),
            _ => bail!(
                "Say how much: grams, or servings of a portion: {}.",
                names()
            ),
        };
        let count = count.unwrap_or(1.0);
        Ok((count, Some(name), weight * count))
    }

    fn log_new_food(&mut self, args: &Args) -> Result<Value> {
        let day = self.date(args, "date")?;
        let meal = self.meal(args, day)?.context("Choose a meal.")?;
        let per = text(args, "per")?.unwrap_or_default();
        ensure!(
            matches!(per, "serving" | "100g" | "100ml"),
            "per is serving, 100g or 100ml."
        );
        let weight = number(args, "serving_grams")?;
        let eaten = number(args, "grams")?;
        let count = number(args, "servings")?;
        ensure!(
            eaten.is_none() || count.is_none(),
            "Give grams or servings, not both."
        );
        let named = text(args, "serving_name")?.unwrap_or("serving");
        let (weight, name) = match (weight, per) {
            (Some(weight), _) => (Some(weight), named),
            (None, "serving") => {
                ensure!(eaten.is_none(), "To log grams, also give serving_grams.");
                (None, named)
            }
            _ => {
                ensure!(
                    eaten.is_some(),
                    "Say how much was eaten: grams, or serving_grams and servings."
                );
                // The numbers are for 100 g, whatever a spoon of it weighs.
                (Some(100.0), "100 g")
            }
        };
        let count = match (eaten, weight) {
            (Some(eaten), Some(weight)) => eaten / weight,
            _ => count.unwrap_or(1.0),
        };
        // The diary keeps nutrients per 100 g.
        let factor = match weight {
            Some(weight) if per == "serving" => 100.0 / weight,
            _ => 1.0,
        };
        let mut nutrients = Map::new();
        let given = args.get("nutrients").and_then(Value::as_object);
        let given = given.context("nutrients is a set of named amounts.")?;
        for name in given.keys() {
            let Some(value) = number(given, name)? else {
                continue;
            };
            ensure!(value >= 0.0, "{name} can't be negative.");
            let (id, value) = if name == SALT {
                (SODIUM, value * SODIUM_MG_PER_SALT_G)
            } else {
                let id = LABEL.iter().find(|id| key(**id) == *name);
                (
                    *id.with_context(|| format!("Unknown nutrient: {name}."))?,
                    value,
                )
            };
            // A label that states both means the same thing twice.
            if id != SODIUM || name != SALT || !nutrients.contains_key(&id.to_string()) {
                nutrients.insert(id.to_string(), json!(value * factor));
            }
        }
        ensure!(
            !nutrients.is_empty(),
            "Give at least one nutrient, such as calories."
        );
        let (reply, undo) = self.change(
            "createCustomFood",
            json!([{
                "date": day, "meal": meal, "description": args.get("name"),
                "brand": args.get("brand"), "gtin": args.get("barcode"),
                "serving_name": name,
                "serving_weight_g": weight, "no_weight": weight.is_none(),
                "serving_qty": count, "nutrients": nutrients,
            }]),
            day,
        )?;
        let entry = self.entry(&reply["id"])?;
        let done = "Logged, and saved the food for next time.";
        let mut answer = self.done(done, undo, day, json!({"entry": entry}))?;
        if answer.get("change_id").is_some() {
            // As in the app, undo is about the day.
            answer["undo"] =
                json!("Call undo_change with this change_id. The food itself stays saved.");
        }
        Ok(answer)
    }

    fn log_template(&mut self, args: &Args) -> Result<Value> {
        let day = self.date(args, "date")?;
        let id = whole(args, "template_id")?.context("Choose a template.")?;
        let templates = self.db.list_day_templates()?;
        let template = templates
            .iter()
            .find(|template| template.id == id)
            .context("There is no template with that ID. Use list_saved.")?;
        let meal = self.meal(args, day)?;
        ensure!(
            meal.is_none() || template.kind != "day",
            "This template covers a whole day. Leave out the meal."
        );
        let old: Vec<_> = self
            .db
            .get_diary_entries(day)?
            .iter()
            .map(|entry| entry.id)
            .collect();
        let (_, undo) = self.change(
            "kitchenApply",
            json!([{"id": id, "date": day, "meal": meal, "replace": false}]),
            day,
        )?;
        let added: Vec<_> = self
            .db
            .get_diary_entries(day)?
            .iter()
            .filter(|entry| !old.contains(&entry.id))
            .map(placed_entry)
            .collect();
        self.done("Logged.", undo, day, json!({"entries": added}))
    }

    fn entry(&self, id: &Value) -> Result<Value> {
        let id = id
            .as_str()
            .and_then(|id| id.parse().ok())
            .context("Missing entry")?;
        Ok(placed_entry(&self.db.diary_entry(id)?))
    }

    fn known_entry(&self, args: &Args) -> Result<DiaryEntry> {
        let id = whole(args, "entry_id")?.context("Choose an entry.")?;
        self.db
            .diary_entry(id)
            .ok()
            .context("There is no entry with that ID. Use get_day.")
    }

    fn edit(&mut self, args: &Args) -> Result<Value> {
        let entry = self.known_entry(args)?;
        let day = entry.date;
        let meal = self.meal(args, day)?.filter(|meal| *meal != entry.meal);
        let grams = number(args, "grams")?;
        let count = number(args, "servings")?;
        ensure!(
            grams.is_none() || count.is_none(),
            "Give grams or servings, not both."
        );
        ensure!(grams.is_none() || !entry.per_serving, NO_WEIGHT);
        ensure!(
            count.is_none() || !entry.by_weight(),
            "This was logged by weight. Give grams."
        );
        let mut data = json!({
            "id": entry.id,
            // Only over what was read here. The person may be editing it too.
            "seen": {
                "meal": entry.meal, "serving_qty": entry.serving_qty,
                "serving_unit": entry.serving_unit, "gram_weight": entry.gram_weight,
            },
        });
        if grams.is_some() || count.is_some() {
            let count = count.unwrap_or(1.0);
            let unit = entry.serving_unit.as_deref().map(portion_name);
            data["serving_qty"] = json!(count);
            data["serving_unit"] = json!(unit.filter(|_| grams.is_none()));
            data["gram_weight"] =
                json!(grams.unwrap_or(entry.gram_weight / entry.serving_qty * count));
        } else {
            ensure!(
                meal.is_some(),
                "Nothing to change. Give grams, servings or another meal."
            );
        }
        let (_, undo) = match meal {
            Some(meal) => self.change("moveDiaryEntry", json!([entry.id, meal, data]), day)?,
            None => self.change("updateDiaryEntryServing", json!([data]), day)?,
        };
        let now = placed_entry(&self.db.diary_entry(entry.id)?);
        self.done(
            "Changed.",
            undo,
            day,
            json!({"entry": now, "before": placed_entry(&entry)}),
        )
    }

    fn delete(&mut self, args: &Args) -> Result<Value> {
        let entry = self.known_entry(args)?;
        let day = entry.date;
        let (_, undo) = self.change("deleteDiaryEntry", json!([entry.id]), day)?;
        self.done(
            "Deleted.",
            undo,
            day,
            json!({"entry": placed_entry(&entry)}),
        )
    }

    fn weight(&mut self, args: &Args) -> Result<Value> {
        let day = self.date(args, "date")?;
        let weight = number(args, "weight")?.context("Give a weight.")?;
        let kg = match text(args, "unit")? {
            Some("kg") => weight,
            Some("lb") => {
                crate::numbers::WEIGHT_LB.check(weight)?;
                weight * crate::import_csv::nutrients::LBS_TO_KG
            }
            _ => bail!("unit is kg or lb."),
        };
        let before = self.db.weight_on(day)?;
        let (_, undo) = self.change(
            "logWeight",
            json!([{"date": day, "weight": kg, "seen": before}]),
            day,
        )?;
        let kg = |kg: f64| round(kg, 2);
        self.done(
            "Saved.",
            undo,
            day,
            json!({
                "weight_kg": self.db.weight_on(day)?.map(kg), "before_kg": before.map(kg),
            }),
        )
    }

    fn water(&mut self, args: &Args) -> Result<Value> {
        let day = self.date(args, "date")?;
        let ml = whole(args, "amount_ml")?.context("Give an amount in ml.")?;
        ensure!(ml != 0, "Give an amount in ml.");
        let before = self.db.water_on(day)?;
        let (_, undo) = self.change("addWater", json!([day, ml]), day)?;
        self.done("Saved.", undo, day, json!({
            "water_ml": self.db.water_on(day)?, "before_ml": before, "goal_ml": water_target_ml(&self.db),
        }))
    }

    fn undo(&mut self, args: &Args) -> Result<Value> {
        let id = text(args, "change_id")?.unwrap_or_default();
        let at = self.changes.iter().position(|change| change.id == id);
        let at = at.context(desktop::UNDO_GONE)?;
        desktop::undo_change(&self.db, self.changes[at].step)?;
        let day = self.changes.remove(at).day;
        Ok(json!({"done": "Undone.", "date": day, "day_totals": self.totals(day, &MACROS, false)?}))
    }
}

#[cfg(test)]
impl Tools {
    pub(super) fn write_anyway(&self) -> String {
        let done = self.db.conn().execute("DELETE FROM diary_entries", []);
        done.map_or_else(|error| error.to_string(), |_| "wrote".into())
    }

    pub(super) fn wait_less(&self) -> Result<()> {
        Ok(self.db.conn().busy_timeout(std::time::Duration::ZERO)?)
    }
}

const NO_WEIGHT: &str = "This food is counted in servings and has no weight. Use servings.";

struct Goals {
    profile: UserProfile,
    targets: NutrientTargets,
    budget: Option<f64>,
}

impl Goals {
    fn put(&self, id: i64, total: &mut Value) {
        let Some(goal) = self.targets.goal(id, &self.profile, self.budget) else {
            return;
        };
        // Some have one number, and it is a limit.
        let limit = match id {
            CHOLESTEROL => goal.ul.or(goal.rda),
            _ => goal.ul,
        };
        if goal.rda != limit {
            total["goal"] = json!(goal.rda.map(|n| amount(id, n)));
        }
        total["limit"] = json!(limit.map(|n| amount(id, n)));
    }
}

/// Averages per name, over the days that have a value.
#[derive(Default)]
struct Averages {
    logged: usize,
    sums: BTreeMap<String, (f64, usize, i32)>,
}

impl Averages {
    fn add(&mut self, values: &[(String, f64, i32)], logged: bool) {
        self.logged += usize::from(logged);
        for (name, value, decimals) in values {
            let sum = self.sums.entry(name.clone()).or_insert((0.0, 0, *decimals));
            sum.0 += value;
            sum.1 += 1;
        }
    }

    fn read(&self) -> Map<String, Value> {
        let average =
            |(sum, count, decimals): &(f64, usize, i32)| round(sum / *count as f64, *decimals);
        self.sums
            .iter()
            .map(|(name, sum)| (name.clone(), json!(average(sum))))
            .collect()
    }
}

fn put_macros(row: &mut Value, values: [Option<f64>; 4]) {
    for (id, value) in MACROS.into_iter().zip(values) {
        row[key(id)] = json!(value.map(|n| amount(id, n)));
    }
}

fn serving(count: f64, portion: Option<&str>, grams: Option<f64>) -> Value {
    let portion = portion.filter(|_| !grams.is_some_and(|grams| by_weight(count, portion, grams)));
    let count = portion.is_some().then(|| round(count, 2));
    without_nulls(
        json!({"servings": count, "portion": portion, "grams": grams.map(|n| round(n, 1))}),
    )
}

fn saved_entry(entry: &DiaryEntry) -> Value {
    let portion = entry.serving_unit.as_deref();
    let mut row = serving(entry.serving_qty, portion, entry.grams());
    if entry.per_serving {
        row["servings"] = json!(round(entry.serving_qty, 2));
    }
    row["entry_id"] = json!(entry.id);
    row["food_id"] = json!(entry.food_id);
    row["name"] = json!(entry.food_name);
    put_macros(
        &mut row,
        [entry.calories, entry.protein, entry.carbs, entry.fat],
    );
    without_nulls(row)
}

fn placed_entry(entry: &DiaryEntry) -> Value {
    let mut row = saved_entry(entry);
    row["meal"] = json!(entry.meal);
    row
}

/// A product from outside the diary, in the words log_new_food takes.
fn found_product(product: &Value, code: &str) -> Value {
    let named = |name: &str| product[name].as_str().filter(|text| !text.is_empty());
    let nutrients: Map<String, Value> = LABEL
        .iter()
        .filter_map(|id| Some((*id, product["nutrients"][id.to_string()].as_f64()?)))
        .map(|(id, value)| (key(id), json!(round(value, 2))))
        .collect();
    without_nulls(json!({
        "source": product["source"], "name": named("name"), "brand": named("brand"), "barcode": code,
        "per": if product["per"] == "ml" { "100ml" } else { "100g" },
        "nutrients": nutrients, "serving_grams": product["serving"],
    }))
}

fn without_nulls(mut value: Value) -> Value {
    if let Value::Object(fields) = &mut value {
        fields.retain(|_, value| !value.is_null());
    }
    value
}

/// The names, and what has to be there. Each tool checks the values it reads.
fn check(tool: &Value, args: &Args) -> Result<()> {
    let schema = &tool["inputSchema"];
    for name in args.keys() {
        ensure!(
            schema["properties"].get(name).is_some(),
            "Unknown argument: {name}."
        );
    }
    for name in schema["required"].as_array().into_iter().flatten() {
        let name = name.as_str().unwrap_or_default();
        ensure!(
            args.get(name).is_some_and(|value| !value.is_null()),
            "Missing argument: {name}."
        );
    }
    Ok(())
}

fn text<'a>(args: &'a Args, name: &str) -> Result<Option<&'a str>> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.trim()).filter(|text| !text.is_empty())),
        Some(_) => bail!("{name} is text."),
    }
}

/// Smaller models often put a number in quotes. Read it as the app would.
fn number(args: &Args, name: &str) -> Result<Option<f64>> {
    let value = match args.get(name) {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(text)) => crate::numbers::parse(text).ok(),
        Some(value) => value.as_f64(),
    };
    let value = value.filter(|n| n.is_finite());
    value
        .map(Some)
        .with_context(|| format!("{name} is a number."))
}

fn whole(args: &Args, name: &str) -> Result<Option<i64>> {
    let Some(value) = number(args, name)? else {
        return Ok(None);
    };
    ensure!(
        value.fract() == 0.0 && value.abs() < 9e15,
        "{name} is a whole number."
    );
    Ok(Some(value as i64))
}

fn date(text: &str) -> Result<NaiveDate> {
    let day = text.parse::<NaiveDate>().ok();
    day.filter(|day| day.to_string() == text)
        .context("Write dates as YYYY-MM-DD.")
}

/// What an assistant can act on, without a path or SQL in it.
fn plain(error: &anyhow::Error) -> String {
    use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
    let database = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<rusqlite::Error>());
    let storage = error.chain().any(|cause| cause.is::<std::io::Error>());
    match database {
        Some(cause)
            if matches!(
                cause.sqlite_error_code(),
                Some(DatabaseBusy | DatabaseLocked)
            ) =>
        {
            "Diary in use by another program. Try again.".into()
        }
        Some(_) => "The diary couldn’t be read or saved.".into(),
        None if storage => "The diary couldn’t be read or saved.".into(),
        None => error.to_string(),
    }
}
