use std::collections::{BTreeMap, HashMap, HashSet};

use super::headers::validate_and_track;
use super::nutrients::{cronometer_column_to_nid, lbs_to_kg};
use super::types::{
    ImportSource, ParsedActivity, ParsedBodyFat, ParsedCustomFood, ParsedDailyMeal,
    ParsedDiaryEntry, ParsedImport, ParsedNote, ParsedWeight, SkippedFile, Warning,
};

pub const CRONOMETER_IMPORT_MEAL: &str = "Cronometer Import";

#[derive(Default)]
struct Buckets {
    food_recipe: Option<String>,
    food_export: Option<String>,
    recipe: Option<String>,
    biometric: Option<String>,
    exercise: Option<String>,
    notes: Option<String>,
    daily_nutrition: Option<String>,
    food_recipe_name: Option<String>,
    food_export_name: Option<String>,
    recipe_name: Option<String>,
    biometric_name: Option<String>,
    exercise_name: Option<String>,
    notes_name: Option<String>,
    daily_nutrition_name: Option<String>,
    unknown: Vec<String>,
}

fn lower_contains(s: &str, needle: &str) -> bool {
    s.to_lowercase().contains(&needle.to_lowercase())
}

fn bucket_files(files: HashMap<String, String>) -> Buckets {
    let mut b = Buckets::default();
    for (name, content) in files {
        if lower_contains(&name, "Food_Recipe_Export") {
            b.food_recipe = Some(content);
            b.food_recipe_name = Some(name);
        } else if lower_contains(&name, "Food_Export") {
            b.food_export = Some(content);
            b.food_export_name = Some(name);
        } else if lower_contains(&name, "Recipe_Export") {
            b.recipe = Some(content);
            b.recipe_name = Some(name);
        } else if lower_contains(&name, "Biometric") {
            b.biometric = Some(content);
            b.biometric_name = Some(name);
        } else if lower_contains(&name, "Exercise") {
            b.exercise = Some(content);
            b.exercise_name = Some(name);
        } else if lower_contains(&name, "Notes") {
            b.notes = Some(content);
            b.notes_name = Some(name);
        } else if lower_contains(&name, "Daily_Nutrition") {
            b.daily_nutrition = Some(content);
            b.daily_nutrition_name = Some(name);
        } else {
            b.unknown.push(name);
        }
    }
    b
}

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
            out.insert(nid.to_string(), v);
        }
    }
    out
}

/// Read a CSV string into Vec<HashMap<header, value>>. Blank cells
/// become empty strings.
fn read_records(csv: &str) -> Vec<HashMap<String, String>> {
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .from_reader(csv.as_bytes());
    let headers = match rdr.headers() {
        Ok(h) => h.clone(),
        Err(_) => return Vec::new(),
    };
    let mut out: Vec<HashMap<String, String>> = Vec::new();
    for record in rdr.records().flatten() {
        let mut map = HashMap::new();
        for (i, header) in headers.iter().enumerate() {
            let v = record.get(i).unwrap_or("").to_string();
            map.insert(header.to_string(), v);
        }
        out.push(map);
    }
    out
}

fn parse_food_recipe(
    csv: &str,
) -> (
    Vec<ParsedCustomFood>,
    Vec<ParsedDiaryEntry>,
    Vec<ParsedDailyMeal>,
) {
    let rows = read_records(csv);
    let nutrient_map = cronometer_column_to_nid();
    let mut foods: HashMap<String, ParsedCustomFood> = HashMap::new();
    let mut entries: Vec<ParsedDiaryEntry> = Vec::new();
    let mut meal_dates: HashSet<String> = HashSet::new();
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
        let external_id = format!("diary|{}|{}", name, amount);
        if !foods.contains_key(&external_id) {
            let category = row
                .get("Category")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            foods.insert(
                external_id.clone(),
                ParsedCustomFood {
                    external_id: external_id.clone(),
                    name: name.clone(),
                    serving_description: amount.clone(),
                    comments: None,
                    category,
                    nutrients: nutrients_from_row(&row, &nutrient_map),
                },
            );
        }
        let idx = *day_counters.get(&date).unwrap_or(&0);
        day_counters.insert(date.clone(), idx + 1);
        entries.push(ParsedDiaryEntry {
            external_id: format!("{}|{}", date, idx),
            date: date.clone(),
            meal: CRONOMETER_IMPORT_MEAL.to_string(),
            food_external_id: external_id,
            qty: 1.0,
            gram_weight: 100.0,
        });
        meal_dates.insert(date);
    }

    let meals = meal_dates
        .into_iter()
        .map(|d| ParsedDailyMeal {
            external_id: format!("{}|{}", d, CRONOMETER_IMPORT_MEAL),
            date: d,
            meal_name: CRONOMETER_IMPORT_MEAL.to_string(),
        })
        .collect();

    (foods.into_values().collect(), entries, meals)
}

fn parse_food_export(csv: &str) -> Vec<ParsedCustomFood> {
    let rows = read_records(csv);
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

fn parse_recipe(csv: &str) -> Vec<ParsedCustomFood> {
    let rows = read_records(csv);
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

fn parse_biometric(csv: &str) -> (Vec<ParsedWeight>, Vec<ParsedBodyFat>, Vec<(usize, String)>) {
    let rows = read_records(csv);
    let mut weights = Vec::new();
    let mut body_fat = Vec::new();
    let mut warnings = Vec::new();
    for (i, row) in rows.iter().enumerate() {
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
                });
            }
            "Body Fat" => {
                body_fat.push(ParsedBodyFat {
                    external_id: date.clone(),
                    date,
                    body_fat_pct: amount,
                });
            }
            other => {
                // Row index is 1-based + header → i + 2.
                warnings.push((i + 2, format!("Skipped unsupported metric: {}", other)));
            }
        }
    }
    (weights, body_fat, warnings)
}

fn parse_exercise(csv: &str) -> Vec<ParsedActivity> {
    let rows = read_records(csv);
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
        });
    }
    out
}

fn parse_notes(csv: &str) -> Vec<ParsedNote> {
    let rows = read_records(csv);
    let mut by_date: BTreeMap<String, String> = BTreeMap::new();
    for row in rows {
        let date = row.get("Day").map(|s| s.trim()).unwrap_or("").to_string();
        let note = row.get("Note").map(|s| s.trim()).unwrap_or("").to_string();
        if date.is_empty() || note.is_empty() {
            continue;
        }
        by_date.insert(date, note);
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
    let buckets = bucket_files(files);
    let mut result = ParsedImport::empty(ImportSource::Cronometer);

    if let (Some(csv), Some(name)) = (&buckets.food_recipe, &buckets.food_recipe_name) {
        if validate_and_track(&mut result, name, csv, "cronometer:food_recipe") {
            let (foods, entries, meals) = parse_food_recipe(csv);
            result.custom_foods.extend(foods);
            result.diary_entries.extend(entries);
            result.daily_meals.extend(meals);
            result.files_processed.push(name.clone());
        }
    }
    if let (Some(csv), Some(name)) = (&buckets.food_export, &buckets.food_export_name) {
        if validate_and_track(&mut result, name, csv, "cronometer:food_export") {
            result.custom_foods.extend(parse_food_export(csv));
            result.files_processed.push(name.clone());
        }
    }
    if let (Some(csv), Some(name)) = (&buckets.recipe, &buckets.recipe_name) {
        if validate_and_track(&mut result, name, csv, "cronometer:recipe") {
            result.custom_foods.extend(parse_recipe(csv));
            result.files_processed.push(name.clone());
        }
    }
    if let (Some(csv), Some(name)) = (&buckets.biometric, &buckets.biometric_name) {
        if validate_and_track(&mut result, name, csv, "cronometer:biometric") {
            let (weights, body_fat, warnings) = parse_biometric(csv);
            result.weight_log.extend(weights);
            result.body_fat_log.extend(body_fat);
            for (row, message) in warnings {
                result.warnings.push(Warning {
                    file: name.clone(),
                    row,
                    message,
                });
            }
            result.files_processed.push(name.clone());
        }
    }
    if let (Some(csv), Some(name)) = (&buckets.exercise, &buckets.exercise_name) {
        if validate_and_track(&mut result, name, csv, "cronometer:exercise") {
            result.activity_entries.extend(parse_exercise(csv));
            result.files_processed.push(name.clone());
        }
    }
    if let (Some(csv), Some(name)) = (&buckets.notes, &buckets.notes_name) {
        if validate_and_track(&mut result, name, csv, "cronometer:notes") {
            result.daily_notes.extend(parse_notes(csv));
            result.files_processed.push(name.clone());
        }
    }
    if buckets.daily_nutrition.is_some() {
        if let Some(name) = buckets.daily_nutrition_name {
            result.files_skipped.push(SkippedFile {
                file: name,
                reason: "computed_locally".to_string(),
            });
        }
    }
    for u in buckets.unknown {
        result.files_skipped.push(SkippedFile {
            file: u,
            reason: "unknown_file".to_string(),
        });
    }

    result.canonicalise();
    result
}
