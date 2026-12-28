// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
//! Decode each file once. Header validation and value lookup must use
//! the same trimmed names. Preserve file and physical line for errors.
use super::{headers, ImportSource, ParsedImport, SkippedFile, Warning};
use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) type Row = HashMap<String, String>;
pub(super) type Rows = Vec<Row>;

/// Two products can share a display name and serving description.
/// Preserve both sets of measurements while matching rows to foods.
pub(super) fn intern_food(
    foods: &mut HashMap<String, super::ParsedCustomFood>,
    mut food: super::ParsedCustomFood,
) -> String {
    if foods.get(&food.external_id).is_some_and(|old| {
        old.nutrients != food.nutrients
            || old.name != food.name
            || old.serving_description != food.serving_description
    }) {
        food.external_id =
            serde_json::json!([food.name, food.serving_description, food.nutrients]).to_string();
    }
    let key = food.external_id.clone();
    foods.entry(key.clone()).or_insert(food);
    key
}

fn date(value: &str, loseit: bool) -> Option<String> {
    let iso = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok();
    if let Some(day) = iso.filter(|day| day.to_string() == value) {
        return Some(day.to_string());
    }
    // Lose It! explicitly uses month/day/year. Never guess this order
    // for a slash-separated date from another exporter.
    if loseit && value.rsplit('/').next().is_some_and(|y| y.len() == 4) {
        return chrono::NaiveDate::parse_from_str(value, "%m/%d/%Y")
            .ok()
            .map(|day| day.to_string());
    }
    None
}

/// How Lose It! writes an amount it doesn't know.
fn unknown(value: &str) -> bool {
    value.eq_ignore_ascii_case("n/a")
}

fn validate_row(
    row: &mut Row,
    spec: &str,
    required: &[&str],
    numeric: &HashSet<&str>,
) -> Result<(), String> {
    for &key in required {
        if row.get(key).is_none_or(|v| v.is_empty()) {
            return Err(format!("Missing {key}"));
        }
    }
    let loseit = spec.starts_with("loseit:");
    for col in ["Date", "Day"] {
        if let Some(raw) = row.get_mut(col) {
            *raw = date(raw, loseit).ok_or_else(|| {
                format!("Invalid {col}. Use a real calendar date in YYYY-MM-DD format.")
            })?;
        }
    }
    if spec == "cronometer:biometric" {
        let unit = row["Unit"].to_lowercase();
        match row["Metric"].as_str() {
            "Weight" if !matches!(unit.as_str(), "kg" | "lb" | "lbs") => {
                return Err("Unknown weight unit".into())
            }
            "Body Fat" if unit != "%" => return Err("Expected body fat in percent".into()),
            _ => {}
        }
    }
    for (key, raw) in row.iter_mut() {
        if !crate::db::valid_text(raw) {
            return Err(format!("Unsupported control character in {key}"));
        }
        if raw.is_empty()
            || !(numeric.contains(key.as_str())
                || matches!(
                    key.as_str(),
                    "Weight"
                        | "Minutes"
                        | "Calories Burned"
                        | "Exercise Calories"
                        | "Exercise Minutes"
                        | "Calories"
                )
                || (key == "Amount" && spec == "cronometer:biometric")
                || (loseit && key == "Quantity" && raw.contains(',')))
        {
            continue;
        }
        if loseit && numeric.contains(key.as_str()) && unknown(raw) {
            raw.clear();
            continue;
        }
        if loseit && raw.contains(',') {
            let (whole, fraction) = raw.split_once('.').unwrap_or((raw, ""));
            let mut groups = whole.trim_start_matches(['-', '+']).split(',');
            let first = groups.next().unwrap_or_default();
            if !(1..=3).contains(&first.len())
                || !first.chars().all(|c| c.is_ascii_digit())
                || fraction.contains(',')
                || !groups.all(|s| s.len() == 3 && s.chars().all(|c| c.is_ascii_digit()))
            {
                return Err(format!("Ambiguous number in {key}"));
            }
            *raw = raw.replace(',', "");
        }
        let Some(value) = raw.parse::<f64>().ok().filter(|n| n.is_finite()) else {
            return Err(format!("Invalid number in {key}"));
        };
        // Lose It and Cronometer may encode exercise as negative energy.
        // Their parsers take the absolute value. Food amounts are unsigned.
        if numeric.contains(key.as_str()) && !spec.contains(":exercise") && value < 0.0 {
            return Err(format!("Negative nutrient amount in {key}"));
        }
        if (key == "Weight" && value <= 0.0)
            || (key == "Exercise Calories" && value < 0.0)
            || (matches!(key.as_str(), "Exercise Calories" | "Calories Burned")
                || (spec == "loseit:exercise_logs" && key == "Calories"))
                && !crate::numbers::ACTIVITY_KCAL.contains(value.abs().round())
        {
            return Err(format!("Out-of-range value in {key}"));
        }
    }
    if spec == "cronometer:biometric" {
        let amount = row["Amount"].parse::<f64>().map_err(|_| "Invalid amount")?;
        match row["Metric"].as_str() {
            "Weight" if amount <= 0.0 => return Err("Invalid weight".into()),
            "Body Fat" if !(0.0..=100.0).contains(&amount) => return Err("Invalid body fat".into()),
            _ => {}
        }
    }
    if spec == "loseit:food_logs"
        && matches!(row["Units"].to_lowercase().as_str(), "g" | "gram" | "grams")
        && !row["Quantity"]
            .parse::<f64>()
            .is_ok_and(|v| v.is_finite() && v > 0.0)
    {
        return Err("Invalid gram quantity".into());
    }
    if spec == "cronometer:food_recipe" {
        let amount = row["Amount"].to_lowercase();
        if amount.ends_with(" g") && crate::import::off::parse_serving_grams(&amount).is_none() {
            return Err("Invalid gram quantity".into());
        }
    }
    Ok(())
}

pub(super) fn read(
    result: &mut ParsedImport,
    files: HashMap<String, String>,
    classify: impl Fn(&str) -> Option<&'static str>,
) -> HashMap<&'static str, Rows> {
    let mut groups = HashMap::<_, Rows>::new();
    let nutrients = match result.source {
        ImportSource::Cronometer => super::nutrients::cronometer_column_to_nid(),
        ImportSource::Mfp => super::nutrients::mfp_column_to_nid(),
        ImportSource::Loseit => super::loseit::loseit_column_to_nid(),
        _ => unreachable!("Header-based exports use mapped::parse"),
    };
    let numeric: HashSet<_> = nutrients.into_keys().collect();
    for (name, csv) in BTreeMap::from_iter(files) {
        let Some(spec) = classify(&name.to_lowercase()) else {
            result.files_skipped.push(SkippedFile {
                file: name,
                reason: "unknown_file".into(),
            });
            continue;
        };
        if matches!(spec, "computed_locally" | "unsupported_category") {
            result.files_skipped.push(SkippedFile {
                file: name,
                reason: spec.into(),
            });
            continue;
        }
        let mut rdr = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_reader(csv.as_bytes());
        let error = |row, message| Warning {
            file: name.clone(),
            row,
            message,
        };
        let names: Vec<_> = match rdr.headers() {
            Ok(h) => h.iter().map(str::to_owned).collect(),
            Err(e) => {
                result.errors.push(error(1, e.to_string()));
                continue;
            }
        };
        if !headers::validate_columns(result, &name, &names, spec) {
            continue;
        }
        if names.iter().collect::<HashSet<_>>().len() != names.len() {
            result.errors.push(error(1, "Duplicate columns".into()));
            continue;
        }
        if result.source == ImportSource::Cronometer {
            if spec == "cronometer:food_recipe"
                && !names.iter().any(|n| numeric.contains(n.as_str()))
            {
                result.warnings.push(error(
                    1,
                    "No nutrient columns. This file can only restore names and portions.".into(),
                ));
            }
            let vitamin_d: Vec<_> = names
                .iter()
                .filter(|n| n.starts_with("Vitamin D ("))
                .collect();
            if vitamin_d.len() > 1 || vitamin_d.iter().any(|n| !numeric.contains(n.as_str())) {
                result
                    .errors
                    .push(error(1, "Ambiguous or unsupported vitamin D units".into()));
                continue;
            }
        }
        let (required, _) = headers::header_spec(spec).expect("known import format");
        let rows = groups.entry(spec).or_default();
        for record in rdr.records() {
            let record = match record {
                Err(e) => {
                    let line = e.position().map_or(0, |p| p.line() as usize);
                    // Lose It! leaves a value out, and nothing says which.
                    if spec == "loseit:recipes"
                        && matches!(e.kind(), csv::ErrorKind::UnequalLengths { .. })
                    {
                        let message = "Skipped recipe with missing values".into();
                        result.warnings.push(error(line, message));
                        continue;
                    }
                    result.errors.push(error(line, e.to_string()));
                    continue;
                }
                Ok(r) => r,
            };
            let line = record.position().map_or(0, |p| p.line() as usize);
            let mut row: Row = names
                .iter()
                .cloned()
                .zip(record.iter().map(str::to_owned))
                .collect();
            if result.source == ImportSource::Loseit
                && row
                    .get("Deleted")
                    .is_some_and(|s| s.eq_ignore_ascii_case("true") || s == "1")
            {
                continue;
            }
            // Blood pressure and other unsupported observations may have
            // non-numeric values or no unit. Don't apply weight rules.
            if spec == "cronometer:biometric"
                && !row["Metric"].is_empty()
                && !matches!(row["Metric"].as_str(), "Weight" | "Body Fat")
            {
                result.warnings.push(error(
                    line,
                    format!("Skipped unsupported metric: {}", row["Metric"]),
                ));
                continue;
            }
            // A waist-only measurement isn't a request to replace a weight.
            if spec == "mfp:measurement" && row["Weight"].is_empty() {
                result
                    .warnings
                    .push(error(line, "Skipped measurement without weight".into()));
                continue;
            }
            // An activity or a weight is nothing without its amount.
            if (spec == "loseit:exercise_logs" && unknown(&row["Calories"]))
                || (spec == "loseit:weights" && unknown(&row["Weight"]))
            {
                result
                    .warnings
                    .push(error(line, "Skipped row without an amount".into()));
                continue;
            }
            if let Err(message) = validate_row(&mut row, spec, &required, &numeric) {
                result.errors.push(error(line, message));
                continue;
            }
            rows.push(row);
        }
        result.files_processed.push(name);
    }
    groups
}

pub(super) fn append_note(notes: &mut BTreeMap<String, String>, date: String, note: String) {
    let text = notes.entry(date).or_default();
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(&note);
}
