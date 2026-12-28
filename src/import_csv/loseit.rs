use std::collections::{BTreeMap, HashMap, HashSet};

use super::records::{self, Rows};
use super::types::{
    ImportSource, ParsedActivity, ParsedCustomFood, ParsedDailyMeal, ParsedDiaryEntry,
    ParsedImport, ParsedNote, ParsedWeight,
};

/// LoseIt column header → USDA NID. Smaller surface than Cronometer
/// because LoseIt only exports the macros + a handful of micros.
pub(super) fn loseit_column_to_nid() -> HashMap<&'static str, &'static str> {
    let pairs: &[(&str, &str)] = &[
        ("Calories", "1008"),
        ("Fat (g)", "1004"),
        ("Protein (g)", "1003"),
        ("Carbohydrates (g)", "1005"),
        ("Saturated Fat (g)", "1258"),
        ("Sugars", "2000"),
        ("Sugars (g)", "2000"),
        ("Fiber", "1079"),
        ("Fiber (g)", "1079"),
        ("Cholesterol (mg)", "1253"),
        ("Sodium (mg)", "1093"),
    ];
    pairs.iter().copied().collect()
}

fn parse_num(s: &str) -> Option<f64> {
    let trimmed = s.trim().replace(',', "");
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
            out.insert(nid.to_string(), v);
        }
    }
    out
}

fn parse_food_logs(
    rows: Rows,
) -> (
    Vec<ParsedCustomFood>,
    Vec<ParsedDiaryEntry>,
    Vec<ParsedDailyMeal>,
) {
    let nutrient_map = loseit_column_to_nid();
    let mut foods: HashMap<String, ParsedCustomFood> = HashMap::new();
    let mut entries: Vec<ParsedDiaryEntry> = Vec::new();
    let mut meal_keys: HashSet<String> = HashSet::new();
    let mut day_counters: HashMap<String, usize> = HashMap::new();

    for row in rows {
        let date = row["Date"].clone();
        let name = row.get("Name").map(|s| s.trim()).unwrap_or("").to_string();
        let meal = match row.get("Meal").map(|s| s.trim()) {
            Some(m) if !m.is_empty() => m.to_string(),
            _ => "Snacks".to_string(),
        };
        let quantity = row
            .get("Quantity")
            .map(|s| s.trim())
            .unwrap_or("")
            .to_string();
        let units = row.get("Units").map(|s| s.trim()).unwrap_or("").to_string();
        if name.is_empty() || quantity.is_empty() || units.is_empty() {
            continue;
        }

        let external_id = records::intern_food(
            &mut foods,
            ParsedCustomFood {
                external_id: format!("diary|{name}|{quantity}|{units}"),
                name,
                serving_description: format!("{quantity} {units}"),
                comments: None,
                category: None,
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
        meal_keys.insert(format!("{}|{}", date, meal));
    }

    let meals = meal_keys
        .into_iter()
        .map(|k| {
            let mut split = k.splitn(2, '|');
            let date = split.next().unwrap_or("").to_string();
            let meal_name = split.next().unwrap_or("").to_string();
            ParsedDailyMeal {
                external_id: k.clone(),
                date,
                meal_name,
            }
        })
        .collect();

    (foods.into_values().collect(), entries, meals)
}

fn parse_custom_foods(rows: Rows) -> Vec<ParsedCustomFood> {
    let nutrient_map = loseit_column_to_nid();
    let mut out = Vec::new();
    for row in rows {
        let id = row
            .get("UniqueId")
            .map(|s| s.trim())
            .unwrap_or("")
            .to_string();
        let name = row.get("Name").map(|s| s.trim()).unwrap_or("").to_string();
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let quantity = row
            .get("Quantity")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("1")
            .to_string();
        let measure = row
            .get("Measure")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("Serving")
            .to_string();
        out.push(ParsedCustomFood {
            external_id: format!("food_export|{}", id),
            name,
            serving_description: format!("{} {}", quantity, measure),
            comments: None,
            category: None,
            nutrients: nutrients_from_row(&row, &nutrient_map),
        });
    }
    out
}

fn parse_recipes(rows: Rows) -> Vec<ParsedCustomFood> {
    let nutrient_map = loseit_column_to_nid();
    let mut out = Vec::new();
    for row in rows {
        let id = row
            .get("UniqueId")
            .map(|s| s.trim())
            .unwrap_or("")
            .to_string();
        let name = row.get("Name").map(|s| s.trim()).unwrap_or("").to_string();
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let quantity = row
            .get("Quantity")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("1")
            .to_string();
        let measure = row
            .get("Measure")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or("Serving")
            .to_string();
        out.push(ParsedCustomFood {
            external_id: format!("recipe|{}", id),
            name,
            serving_description: format!("{} {}", quantity, measure),
            comments: None,
            category: None,
            nutrients: nutrients_from_row(&row, &nutrient_map),
        });
    }
    out
}

fn parse_weights(rows: Rows) -> Vec<ParsedWeight> {
    let mut out = Vec::new();
    for row in rows {
        let date = row["Date"].clone();
        let weight = row.get("Weight").and_then(|s| parse_num(s));
        let Some(weight) = weight else { continue };
        out.push(ParsedWeight::unlabelled(date, weight));
    }
    out
}

fn parse_exercise(rows: Rows) -> Vec<ParsedActivity> {
    let mut out = Vec::new();
    let mut day_counters: HashMap<String, usize> = HashMap::new();
    for row in rows {
        let date = row["Date"].clone();
        let name = row.get("Name").map(|s| s.trim()).unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let cal_raw = row.get("Calories").and_then(|s| parse_num(s));
        let qty = row.get("Quantity").and_then(|s| parse_num(s));
        let units = row
            .get("Units")
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();
        let minutes = if units == "minutes" { qty } else { None };
        let idx = *day_counters.get(&date).unwrap_or(&0);
        day_counters.insert(date.clone(), idx + 1);
        out.push(ParsedActivity {
            external_id: format!("{}|{}", date, idx),
            date,
            name,
            kcal: cal_raw.map(|c| c.abs().round() as i64).unwrap_or(0),
            duration_min: minutes,
            logged_at: None,
        });
    }
    out
}

fn parse_notes(rows: Rows) -> Vec<ParsedNote> {
    let mut by_date: BTreeMap<String, String> = BTreeMap::new();
    for row in rows {
        let date = row["Date"].clone();
        let body = row.get("Body").map(|s| s.trim()).unwrap_or("").to_string();
        if body.is_empty() {
            continue;
        }
        records::append_note(&mut by_date, date, body);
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
    let mut out = ParsedImport::empty(ImportSource::Loseit);
    // An export has many files with no diary equivalent. Without food or
    // weights, an unknown one may be a misspelled name, which stops the import.
    let diary = files.keys().any(|name| {
        name.eq_ignore_ascii_case("food-logs.csv") || name.eq_ignore_ascii_case("weights.csv")
    });
    let mut rows = records::read(&mut out, files, |name| match name {
        "food-logs.csv" => Some("loseit:food_logs"),
        "custom-foods.csv" => Some("loseit:custom_foods"),
        "recipes.csv" => Some("loseit:recipes"),
        "weights.csv" => Some("loseit:weights"),
        "exercise-logs.csv" => Some("loseit:exercise_logs"),
        "notes.csv" => Some("loseit:notes"),
        "daily-calorie-summary.csv" => Some("computed_locally"),
        "achievements.csv"
        | "fasting-logs.csv"
        | "fasting.csv"
        | "course-progress.csv"
        | "meds.csv" => Some("unsupported_category"),
        _ => diary.then_some("unsupported_category"),
    });
    if let Some(food) = rows.remove("loseit:food_logs") {
        (out.custom_foods, out.diary_entries, out.daily_meals) = parse_food_logs(food);
    }
    if let Some(foods) = rows.remove("loseit:custom_foods") {
        out.custom_foods.extend(parse_custom_foods(foods));
    }
    if let Some(recipes) = rows.remove("loseit:recipes") {
        out.custom_foods.extend(parse_recipes(recipes));
    }
    if let Some(weight) = rows.remove("loseit:weights") {
        out.weight_log = parse_weights(weight);
    }
    if let Some(exercise) = rows.remove("loseit:exercise_logs") {
        out.activity_entries = parse_exercise(exercise);
    }
    if let Some(notes) = rows.remove("loseit:notes") {
        out.daily_notes = parse_notes(notes);
    }
    out.canonicalise();
    out
}
