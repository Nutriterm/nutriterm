use std::collections::{BTreeMap, HashMap, HashSet};

use super::headers::validate_and_track;
use super::nutrients::lbs_to_kg;
use super::types::{
    ImportSource, ParsedActivity, ParsedCustomFood, ParsedDailyMeal, ParsedDiaryEntry,
    ParsedImport, ParsedNote, ParsedWeight, SkippedFile,
};

/// LoseIt column header → USDA NID. Smaller surface than Cronometer
/// because LoseIt only exports the macros + a handful of micros.
fn loseit_column_to_nid() -> HashMap<&'static str, &'static str> {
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

#[derive(Default)]
struct Buckets {
    food_logs: Option<String>,
    custom_foods: Option<String>,
    recipes: Option<String>,
    weights: Option<String>,
    exercise_logs: Option<String>,
    notes: Option<String>,
    daily_summary: Option<String>,
    food_logs_name: Option<String>,
    custom_foods_name: Option<String>,
    recipes_name: Option<String>,
    weights_name: Option<String>,
    exercise_logs_name: Option<String>,
    notes_name: Option<String>,
    daily_summary_name: Option<String>,
}

fn bucket_files(files: HashMap<String, String>) -> Buckets {
    let mut b = Buckets::default();
    for (name, content) in files {
        match name.to_lowercase().as_str() {
            "food-logs.csv" => {
                b.food_logs = Some(content);
                b.food_logs_name = Some(name);
            }
            "custom-foods.csv" => {
                b.custom_foods = Some(content);
                b.custom_foods_name = Some(name);
            }
            "recipes.csv" => {
                b.recipes = Some(content);
                b.recipes_name = Some(name);
            }
            "weights.csv" => {
                b.weights = Some(content);
                b.weights_name = Some(name);
            }
            "exercise-logs.csv" => {
                b.exercise_logs = Some(content);
                b.exercise_logs_name = Some(name);
            }
            "notes.csv" => {
                b.notes = Some(content);
                b.notes_name = Some(name);
            }
            "daily-calorie-summary.csv" => {
                b.daily_summary = Some(content);
                b.daily_summary_name = Some(name);
            }
            // Other LoseIt CSVs (achievements, fasting, course-progress,
            // meds, etc.) have no Nutriterm equivalent — drop silently
            // so files_skipped doesn't fill with N "unknown" rows.
            _ => {}
        }
    }
    b
}

fn parse_num(s: &str) -> Option<f64> {
    let trimmed = s.trim().replace(',', "");
    if trimmed.is_empty() {
        return None;
    }
    trimmed.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn is_deleted(s: Option<&str>) -> bool {
    match s.map(|s| s.trim().to_lowercase()) {
        Some(t) => t == "1" || t == "true",
        None => false,
    }
}

/// MM/DD/YYYY → YYYY-MM-DD. Returns None on malformed.
fn iso_date(s: &str) -> Option<String> {
    let trimmed = s.trim();
    // Already ISO? `get` rather than `[..10]`: the 10th byte can fall
    // inside a multi-byte character, and slicing there panics.
    if let Some(head) = trimmed.get(..10) {
        let bytes = head.as_bytes();
        if bytes[4] == b'-' && bytes[7] == b'-' {
            return Some(head.to_string());
        }
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.len() < 3 {
        return None;
    }
    let mm = parts[0];
    let dd = parts[1];
    let yyyy = parts[2].split_whitespace().next().unwrap_or("");
    if yyyy.len() != 4 {
        return None;
    }
    let mm = mm.parse::<u32>().ok()?;
    let dd = dd.parse::<u32>().ok()?;
    Some(format!("{}-{:02}-{:02}", yyyy, mm, dd))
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
    csv: &str,
) -> (
    Vec<ParsedCustomFood>,
    Vec<ParsedDiaryEntry>,
    Vec<ParsedDailyMeal>,
) {
    let rows = read_records(csv);
    let nutrient_map = loseit_column_to_nid();
    let mut foods: HashMap<String, ParsedCustomFood> = HashMap::new();
    let mut entries: Vec<ParsedDiaryEntry> = Vec::new();
    let mut meal_keys: HashSet<String> = HashSet::new();
    let mut day_counters: HashMap<String, usize> = HashMap::new();

    for row in rows {
        if is_deleted(row.get("Deleted").map(|s| s.as_str())) {
            continue;
        }
        let date = match row.get("Date").and_then(|s| iso_date(s)) {
            Some(d) => d,
            None => continue,
        };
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

        let external_id = format!("diary|{}|{}|{}", name, quantity, units);
        if !foods.contains_key(&external_id) {
            foods.insert(
                external_id.clone(),
                ParsedCustomFood {
                    external_id: external_id.clone(),
                    name: name.clone(),
                    serving_description: format!("{} {}", quantity, units),
                    comments: None,
                    category: None,
                    nutrients: nutrients_from_row(&row, &nutrient_map),
                },
            );
        }
        let idx = *day_counters.get(&date).unwrap_or(&0);
        day_counters.insert(date.clone(), idx + 1);
        entries.push(ParsedDiaryEntry {
            external_id: format!("{}|{}", date, idx),
            date: date.clone(),
            meal: meal.clone(),
            food_external_id: external_id,
            qty: 1.0,
            gram_weight: 100.0,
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

fn parse_custom_foods(csv: &str) -> Vec<ParsedCustomFood> {
    let rows = read_records(csv);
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

fn parse_recipes(csv: &str) -> Vec<ParsedCustomFood> {
    let rows = read_records(csv);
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

fn parse_weights(csv: &str) -> Vec<ParsedWeight> {
    let rows = read_records(csv);
    let mut out = Vec::new();
    for row in rows {
        if is_deleted(row.get("Deleted").map(|s| s.as_str())) {
            continue;
        }
        let date = match row.get("Date").and_then(|s| iso_date(s)) {
            Some(d) => d,
            None => continue,
        };
        let lbs = row.get("Weight").and_then(|s| parse_num(s));
        let Some(lbs) = lbs else { continue };
        out.push(ParsedWeight {
            external_id: date.clone(),
            date,
            weight_kg: lbs_to_kg(lbs),
        });
    }
    out
}

fn parse_exercise(csv: &str) -> Vec<ParsedActivity> {
    let rows = read_records(csv);
    let mut out = Vec::new();
    let mut day_counters: HashMap<String, usize> = HashMap::new();
    for row in rows {
        if is_deleted(row.get("Deleted").map(|s| s.as_str())) {
            continue;
        }
        let date = match row.get("Date").and_then(|s| iso_date(s)) {
            Some(d) => d,
            None => continue,
        };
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
        });
    }
    out
}

fn parse_notes(csv: &str) -> Vec<ParsedNote> {
    let rows = read_records(csv);
    let mut by_date: BTreeMap<String, String> = BTreeMap::new();
    for row in rows {
        let date = match row.get("Date").and_then(|s| iso_date(s)) {
            Some(d) => d,
            None => continue,
        };
        let body = row.get("Body").map(|s| s.trim()).unwrap_or("").to_string();
        if body.is_empty() {
            continue;
        }
        by_date.insert(date, body);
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
    let mut result = ParsedImport::empty(ImportSource::Loseit);

    if let (Some(csv), Some(name)) = (&buckets.food_logs, &buckets.food_logs_name) {
        if validate_and_track(&mut result, name, csv, "loseit:food_logs") {
            let (foods, entries, meals) = parse_food_logs(csv);
            result.custom_foods.extend(foods);
            result.diary_entries.extend(entries);
            result.daily_meals.extend(meals);
            result.files_processed.push(name.clone());
        }
    }
    if let (Some(csv), Some(name)) = (&buckets.custom_foods, &buckets.custom_foods_name) {
        if validate_and_track(&mut result, name, csv, "loseit:custom_foods") {
            result.custom_foods.extend(parse_custom_foods(csv));
            result.files_processed.push(name.clone());
        }
    }
    if let (Some(csv), Some(name)) = (&buckets.recipes, &buckets.recipes_name) {
        if validate_and_track(&mut result, name, csv, "loseit:recipes") {
            result.custom_foods.extend(parse_recipes(csv));
            result.files_processed.push(name.clone());
        }
    }
    if let (Some(csv), Some(name)) = (&buckets.weights, &buckets.weights_name) {
        if validate_and_track(&mut result, name, csv, "loseit:weights") {
            result.weight_log.extend(parse_weights(csv));
            result.files_processed.push(name.clone());
        }
    }
    if let (Some(csv), Some(name)) = (&buckets.exercise_logs, &buckets.exercise_logs_name) {
        if validate_and_track(&mut result, name, csv, "loseit:exercise_logs") {
            result.activity_entries.extend(parse_exercise(csv));
            result.files_processed.push(name.clone());
        }
    }
    if let (Some(csv), Some(name)) = (&buckets.notes, &buckets.notes_name) {
        if validate_and_track(&mut result, name, csv, "loseit:notes") {
            result.daily_notes.extend(parse_notes(csv));
            result.files_processed.push(name.clone());
        }
    }
    if buckets.daily_summary.is_some() {
        if let Some(name) = buckets.daily_summary_name {
            result.files_skipped.push(SkippedFile {
                file: name,
                reason: "computed_locally".to_string(),
            });
        }
    }

    result.canonicalise();
    result
}
