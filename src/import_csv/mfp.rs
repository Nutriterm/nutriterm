use std::collections::{BTreeMap, HashMap};

use super::headers::validate_and_track;
use super::nutrients::{lbs_to_kg, mfp_column_to_nid};
use super::types::{
    ImportSource, ParsedActivity, ParsedCustomFood, ParsedDailyMeal, ParsedDiaryEntry,
    ParsedImport, ParsedWeight, SkippedFile,
};

#[derive(Default)]
struct Buckets {
    nutrition: Option<String>,
    exercise: Option<String>,
    measurement: Option<String>,
    nutrition_name: Option<String>,
    exercise_name: Option<String>,
    measurement_name: Option<String>,
    unknown: Vec<String>,
}

fn bucket_files(files: HashMap<String, String>) -> Buckets {
    let mut b = Buckets::default();
    for (name, content) in files {
        let lower = name.to_lowercase();
        if lower.contains("nutrition-summary")
            || lower.contains("nutrition_summary")
            || lower.contains("nutrition summary")
        {
            b.nutrition = Some(content);
            b.nutrition_name = Some(name);
        } else if lower.contains("exercise-summary")
            || lower.contains("exercise_summary")
            || lower.contains("exercise summary")
        {
            b.exercise = Some(content);
            b.exercise_name = Some(name);
        } else if lower.contains("measurement-summary")
            || lower.contains("measurement_summary")
            || lower.contains("measurement summary")
        {
            b.measurement = Some(content);
            b.measurement_name = Some(name);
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

fn parse_nutrition(
    csv: &str,
) -> (
    Vec<ParsedCustomFood>,
    Vec<ParsedDiaryEntry>,
    Vec<ParsedDailyMeal>,
) {
    let rows = read_records(csv);
    let nutrient_map = mfp_column_to_nid();
    let mut foods = Vec::new();
    let mut entries = Vec::new();
    let mut meal_keys: Vec<(String, String)> = Vec::new();

    for row in rows {
        let date = row.get("Date").map(|s| s.trim()).unwrap_or("").to_string();
        let meal = row.get("Meal").map(|s| s.trim()).unwrap_or("").to_string();
        if date.is_empty() || meal.is_empty() {
            continue;
        }
        let note = row
            .get("Note")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let external_id = format!("mfp_meal|{}|{}", date, meal);

        let mut nutrients = BTreeMap::new();
        for (col, nid) in &nutrient_map {
            if let Some(v) = row.get(*col).and_then(|s| parse_num(s)) {
                nutrients.insert(nid.to_string(), v);
            }
        }

        foods.push(ParsedCustomFood {
            external_id: external_id.clone(),
            name: format!("MFP {} \u{2014} {}", meal, date),
            serving_description: "1 meal".to_string(),
            comments: note,
            category: None,
            nutrients,
        });
        entries.push(ParsedDiaryEntry {
            external_id: format!("{}|{}", date, meal),
            date: date.clone(),
            meal: meal.clone(),
            food_external_id: external_id,
            qty: 1.0,
            gram_weight: 100.0,
        });
        meal_keys.push((date, meal));
    }

    let meals = meal_keys
        .into_iter()
        .map(|(date, meal_name)| ParsedDailyMeal {
            external_id: format!("{}|{}", date, meal_name),
            date,
            meal_name,
        })
        .collect();

    (foods, entries, meals)
}

fn parse_exercise(csv: &str) -> Vec<ParsedActivity> {
    let rows = read_records(csv);
    let mut out = Vec::new();
    let mut day_counters: HashMap<String, usize> = HashMap::new();
    for row in rows {
        let date = row.get("Date").map(|s| s.trim()).unwrap_or("").to_string();
        let name = row
            .get("Exercise")
            .map(|s| s.trim())
            .unwrap_or("")
            .to_string();
        if date.is_empty() || name.is_empty() {
            continue;
        }
        let kcal = row.get("Exercise Calories").and_then(|s| parse_num(s));
        let minutes = row.get("Exercise Minutes").and_then(|s| parse_num(s));
        let idx = *day_counters.get(&date).unwrap_or(&0);
        day_counters.insert(date.clone(), idx + 1);
        out.push(ParsedActivity {
            external_id: format!("{}|{}", date, idx),
            date,
            name,
            kcal: kcal.map(|k| k.round() as i64).unwrap_or(0),
            duration_min: minutes,
        });
    }
    out
}

fn parse_measurement(csv: &str) -> Vec<ParsedWeight> {
    let rows = read_records(csv);
    let mut out = Vec::new();
    for row in rows {
        let date = row.get("Date").map(|s| s.trim()).unwrap_or("").to_string();
        let lbs = row.get("Weight").and_then(|s| parse_num(s));
        if date.is_empty() || lbs.is_none() {
            continue;
        }
        out.push(ParsedWeight {
            external_id: date.clone(),
            date,
            weight_kg: lbs_to_kg(lbs.unwrap()),
        });
    }
    out
}

pub fn parse(files: HashMap<String, String>) -> ParsedImport {
    let buckets = bucket_files(files);
    let mut result = ParsedImport::empty(ImportSource::Mfp);

    if let (Some(csv), Some(name)) = (&buckets.nutrition, &buckets.nutrition_name) {
        if validate_and_track(&mut result, name, csv, "mfp:nutrition") {
            let (foods, entries, meals) = parse_nutrition(csv);
            result.custom_foods.extend(foods);
            result.diary_entries.extend(entries);
            result.daily_meals.extend(meals);
            result.files_processed.push(name.clone());
        }
    }
    if let (Some(csv), Some(name)) = (&buckets.exercise, &buckets.exercise_name) {
        if validate_and_track(&mut result, name, csv, "mfp:exercise") {
            result.activity_entries.extend(parse_exercise(csv));
            result.files_processed.push(name.clone());
        }
    }
    if let (Some(csv), Some(name)) = (&buckets.measurement, &buckets.measurement_name) {
        if validate_and_track(&mut result, name, csv, "mfp:measurement") {
            result.weight_log.extend(parse_measurement(csv));
            result.files_processed.push(name.clone());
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
