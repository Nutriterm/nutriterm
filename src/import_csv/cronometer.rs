use std::collections::{BTreeMap, HashMap, HashSet};

use super::nutrients::{cronometer_column_to_nid, lbs_to_kg};
use super::records::{self, Rows};
use super::types::{
    ImportSource, ParsedActivity, ParsedBodyFat, ParsedCustomFood, ParsedDailyMeal,
    ParsedDiaryEntry, ParsedImport, ParsedNote, ParsedWeight,
};

pub const CRONOMETER_IMPORT_MEAL: &str = "Cronometer Import";

fn parse_num(s: &str) -> Option<f64> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn nutrients_from_row(
    row: &HashMap<String, String>,
    map: &HashMap<&'static str, &'static str>,
) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    for (col, nid) in map {
        if let Some(v) = row.get(*col).and_then(|s| parse_num(s)) {
            let amount = if *col == "Vitamin D (IU)" {
                v / 40.0
            } else {
                v
            };
            out.insert(nid.to_string(), amount);
        }
    }
    out
}

fn parse_food_recipe(
    rows: Rows,
) -> (
    Vec<ParsedCustomFood>,
    Vec<ParsedDiaryEntry>,
    Vec<ParsedDailyMeal>,
) {
    let nutrient_map = cronometer_column_to_nid();
    let mut foods: HashMap<String, ParsedCustomFood> = HashMap::new();
    let mut entries: Vec<ParsedDiaryEntry> = Vec::new();
    let mut meal_dates = HashSet::new();
    let mut day_counters: HashMap<String, usize> = HashMap::new();

    for row in rows {
        let date = row.get("Day").map(|s| s.trim()).unwrap_or("").to_string();
        let name = row
            .get("Food Name")
            .map(|s| s.trim())
            .unwrap_or("")
            .to_string();
        let amount = row
            .get("Amount")
            .map(|s| s.trim())
            .unwrap_or("")
            .to_string();
        if date.is_empty() || name.is_empty() || amount.is_empty() {
            continue;
        }
        let meal = ["Group", "Meal Group", "Meal"]
            .iter()
            .find_map(|col| row.get(*col).filter(|name| !name.is_empty()))
            .cloned()
            .unwrap_or_else(|| CRONOMETER_IMPORT_MEAL.into());
        let external_id = records::intern_food(
            &mut foods,
            ParsedCustomFood {
                external_id: format!("diary|{name}|{amount}"),
                name,
                serving_description: amount,
                comments: None,
                category: row.get("Category").filter(|s| !s.is_empty()).cloned(),
                nutrients: nutrients_from_row(&row, &nutrient_map),
            },
        );
        let idx = *day_counters.get(&date).unwrap_or(&0);
        day_counters.insert(date.clone(), idx + 1);
        entries.push(ParsedDiaryEntry {
            external_id: format!("{}|{}", date, idx),
            date: date.clone(),
            meal: meal.clone(),
            food_external_id: external_id,
            qty: 1.0,
            gram_weight: 100.0,
            logged_at: None,
        });
        meal_dates.insert((date, meal));
    }

    let meals = meal_dates
        .into_iter()
        .map(|(date, meal_name)| ParsedDailyMeal {
            external_id: format!("{date}|{meal_name}"),
            date,
            meal_name,
        })
        .collect();

    (foods.into_values().collect(), entries, meals)
}

fn parse_food_export(rows: Rows) -> Vec<ParsedCustomFood> {
    let nutrient_map = cronometer_column_to_nid();
    let mut out = Vec::new();
    for row in rows {
        let id = row
            .get("Food ID")
            .map(|s| s.trim())
            .unwrap_or("")
            .to_string();
        let name = row
            .get("Food Name")
            .map(|s| s.trim())
            .unwrap_or("")
            .to_string();
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let amount = row
            .get("Amount")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("Serving")
            .to_string();
        let comments = row
            .get("Comments")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        out.push(ParsedCustomFood {
            external_id: format!("food_export|{}", id),
            name,
            serving_description: amount,
            comments,
            category: None,
            nutrients: nutrients_from_row(&row, &nutrient_map),
        });
    }
    out
}

fn parse_recipe(rows: Rows) -> Vec<ParsedCustomFood> {
    let nutrient_map = cronometer_column_to_nid();
    let mut out = Vec::new();
    for row in rows {
        let id = row
            .get("Food ID")
            .map(|s| s.trim())
            .unwrap_or("")
            .to_string();
        let name = row
            .get("Food Name")
            .map(|s| s.trim())
            .unwrap_or("")
            .to_string();
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let amount = row
            .get("Amount")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("1 recipe")
            .to_string();
        let comments = row
            .get("Comments")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        out.push(ParsedCustomFood {
            external_id: format!("recipe|{}", id),
            name,
            serving_description: amount,
            comments,
            category: None,
            nutrients: nutrients_from_row(&row, &nutrient_map),
        });
    }
    out
}

fn parse_biometric(rows: Rows) -> (Vec<ParsedWeight>, Vec<ParsedBodyFat>) {
    let mut weights = Vec::new();
    let mut body_fat = Vec::new();
    for row in rows {
        let date = row.get("Day").map(|s| s.trim()).unwrap_or("").to_string();
        let metric = row
            .get("Metric")
            .map(|s| s.trim())
            .unwrap_or("")
            .to_string();
        let unit = row
            .get("Unit")
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();
        let amount = row.get("Amount").and_then(|s| parse_num(s));
        if date.is_empty() || metric.is_empty() || amount.is_none() {
            continue;
        }
        let amount = amount.unwrap();
        match metric.as_str() {
            "Weight" => {
                let kg = if unit == "lbs" || unit == "lb" {
                    lbs_to_kg(amount)
                } else {
                    (amount * 100.0).round() / 100.0
                };
                weights.push(ParsedWeight {
                    external_id: date.clone(),
                    date,
                    weight_kg: kg,
                    unlabelled: None,
                });
            }
            "Body Fat" => {
                body_fat.push(ParsedBodyFat {
                    external_id: date.clone(),
                    date,
                    body_fat_pct: amount,
                });
            }
            _ => continue,
        }
    }
    (weights, body_fat)
}

fn parse_exercise(rows: Rows) -> Vec<ParsedActivity> {
    let mut out = Vec::new();
    let mut day_counters: HashMap<String, usize> = HashMap::new();
    for row in rows {
        let date = row.get("Day").map(|s| s.trim()).unwrap_or("").to_string();
        let name = row
            .get("Exercise")
            .map(|s| s.trim())
            .unwrap_or("")
            .to_string();
        if date.is_empty() || name.is_empty() {
            continue;
        }
        let minutes = row.get("Minutes").and_then(|s| parse_num(s));
        let kcal_raw = row.get("Calories Burned").and_then(|s| parse_num(s));
        let idx = *day_counters.get(&date).unwrap_or(&0);
        day_counters.insert(date.clone(), idx + 1);
        let kcal = kcal_raw.map(|k| k.abs().round() as i64).unwrap_or(0);
        out.push(ParsedActivity {
            external_id: format!("{}|{}", date, idx),
            date,
            name,
            kcal,
            duration_min: minutes,
            logged_at: None,
        });
    }
    out
}

fn parse_notes(rows: Rows) -> Vec<ParsedNote> {
    let mut by_date: BTreeMap<String, String> = BTreeMap::new();
    for row in rows {
        let date = row.get("Day").map(|s| s.trim()).unwrap_or("").to_string();
        let note = row.get("Note").map(|s| s.trim()).unwrap_or("").to_string();
        if date.is_empty() || note.is_empty() {
            continue;
        }
        records::append_note(&mut by_date, date, note);
    }
    by_date
        .into_iter()
        .map(|(date, note)| ParsedNote {
            external_id: date.clone(),
            date,
            note,
        })
        .collect()
}

pub fn parse(files: HashMap<String, String>) -> ParsedImport {
    let mut out = ParsedImport::empty(ImportSource::Cronometer);
    let mut rows = records::read(&mut out, files, |name| {
        match name {
            "servings.csv" => return Some("cronometer:food_recipe"),
            "dailysummary.csv" => return Some("computed_locally"),
            _ => {}
        }
        [
            ("food_recipe_export", "cronometer:food_recipe"),
            ("food_export", "cronometer:food_export"),
            ("recipe_export", "cronometer:recipe"),
            ("biometric", "cronometer:biometric"),
            ("exercise", "cronometer:exercise"),
            ("notes", "cronometer:notes"),
            ("daily_nutrition", "computed_locally"),
        ]
        .into_iter()
        .find_map(|(part, spec)| name.contains(part).then_some(spec))
    });
    if let Some(food) = rows.remove("cronometer:food_recipe") {
        (out.custom_foods, out.diary_entries, out.daily_meals) = parse_food_recipe(food);
    }
    if let Some(foods) = rows.remove("cronometer:food_export") {
        out.custom_foods.extend(parse_food_export(foods));
    }
    if let Some(recipes) = rows.remove("cronometer:recipe") {
        out.custom_foods.extend(parse_recipe(recipes));
    }
    if let Some(metrics) = rows.remove("cronometer:biometric") {
        (out.weight_log, out.body_fat_log) = parse_biometric(metrics);
    }
    if let Some(exercise) = rows.remove("cronometer:exercise") {
        out.activity_entries = parse_exercise(exercise);
    }
    if let Some(notes) = rows.remove("cronometer:notes") {
        out.daily_notes = parse_notes(notes);
    }
    out.canonicalise();
    out
}
