use std::collections::HashSet;

use super::nutrients::{cronometer_column_to_nid, mfp_column_to_nid};
use super::types::{ParsedImport, SkippedFile, UnknownHeaders, Warning};

pub struct HeaderValidation {
    pub missing_required: Vec<String>,
    pub unrecognized: Vec<String>,
}

/// LoseIt nutrient column headers. Inlined here (also defined in
/// loseit.rs) — keep them in lockstep.
const LOSEIT_NUTRIENT_HEADERS: &[&str] = &[
    "Calories",
    "Fat (g)",
    "Protein (g)",
    "Carbohydrates (g)",
    "Saturated Fat (g)",
    "Sugars",
    "Sugars (g)",
    "Fiber",
    "Fiber (g)",
    "Cholesterol (mg)",
    "Sodium (mg)",
];

/// Required + optional column sets keyed by `<source>:<file_kind>`.
/// Returns `(required_columns, optional_columns)`. None on unknown
/// keys — the validator treats unknown keys as "all unrecognised."
pub(super) fn header_spec(spec_key: &str) -> Option<(Vec<&'static str>, HashSet<&'static str>)> {
    let cron_nutrients = cronometer_column_to_nid();
    let mfp_nutrients = mfp_column_to_nid();
    let with_data =
        |required: &[&'static str], structural: &[&'static str], data: &[&'static str]| {
            let mut optional: HashSet<&'static str> = structural.iter().copied().collect();
            for d in data {
                optional.insert(d);
            }
            (required.to_vec(), optional)
        };
    let cron_data: Vec<&'static str> = cron_nutrients.keys().copied().collect();
    let mfp_data: Vec<&'static str> = mfp_nutrients.keys().copied().collect();
    Some(match spec_key {
        // Cronometer
        "cronometer:food_recipe" => with_data(
            &["Day", "Food Name", "Amount"],
            &["Category", "Group", "Meal", "Meal Group"],
            &cron_data,
        ),
        "cronometer:food_export" => with_data(
            &["Food ID", "Food Name"],
            &["Comments", "Amount"],
            &cron_data,
        ),
        "cronometer:recipe" => with_data(
            &["Food ID", "Food Name"],
            &["Comments", "Amount"],
            &cron_data,
        ),
        "cronometer:biometric" => with_data(&["Day", "Metric", "Unit", "Amount"], &[], &[]),
        "cronometer:exercise" => {
            with_data(&["Day", "Exercise"], &["Minutes", "Calories Burned"], &[])
        }
        "cronometer:notes" => with_data(&["Day", "Note"], &[], &[]),
        "cronometer:daily_nutrition" => with_data(&[], &[], &[]),
        // MFP
        "mfp:nutrition" => with_data(&["Date", "Meal", "Calories"], &["Note"], &mfp_data),
        "mfp:exercise" => with_data(
            &["Date", "Exercise"],
            &[
                "Type",
                "Exercise Calories",
                "Exercise Minutes",
                "Sets",
                "Reps Per Set",
                "Pounds",
                "Steps",
                "Note",
            ],
            &[],
        ),
        "mfp:measurement" => with_data(&["Date", "Weight"], &[], &[]),
        // LoseIt
        "loseit:food_logs" => with_data(
            &["Date", "Name", "Meal", "Quantity", "Units", "Calories"],
            &["Icon", "Deleted"],
            LOSEIT_NUTRIENT_HEADERS,
        ),
        "loseit:custom_foods" => with_data(
            &["Name", "UniqueId"],
            &["Brand", "Image", "Quantity", "Measure"],
            LOSEIT_NUTRIENT_HEADERS,
        ),
        "loseit:recipes" => with_data(
            &["Name", "UniqueId"],
            &["Quantity", "Measure", "Author", "Image Name"],
            LOSEIT_NUTRIENT_HEADERS,
        ),
        "loseit:weights" => with_data(&["Date", "Weight"], &["Last Updated", "Deleted"], &[]),
        "loseit:exercise_logs" => with_data(
            &["Date", "Name", "Type", "Quantity", "Units", "Calories"],
            &["Icon", "Deleted"],
            &[],
        ),
        "loseit:notes" => with_data(&["Date", "Body"], &["Title"], &[]),
        "loseit:daily_summary" => with_data(&[], &[], &[]),
        _ => return None,
    })
}

/// Read the header line of a CSV without parsing every row.
/// Tolerant of CRLF and BOM; supports quoted fields with commas.
pub fn extract_headers(csv: &str) -> Vec<String> {
    let cleaned = csv.strip_prefix('\u{feff}').unwrap_or(csv);
    let header_line = match cleaned.find('\n') {
        Some(i) => {
            let line = &cleaned[..i];
            line.strip_suffix('\r').unwrap_or(line)
        }
        None => cleaned,
    };
    let mut out: Vec<String> = Vec::new();
    let mut buf = String::new();
    let mut in_quotes = false;
    for ch in header_line.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                out.push(buf.trim().to_string());
                buf.clear();
            }
            other => buf.push(other),
        }
    }
    out.push(buf.trim().to_string());
    out
}

pub fn validate_headers(spec_key: &str, headers: &[String]) -> HeaderValidation {
    let header_set: HashSet<&str> = headers.iter().map(|s| s.as_str()).collect();
    let Some((required, optional)) = header_spec(spec_key) else {
        // Unknown spec → everything we see is unrecognised.
        return HeaderValidation {
            missing_required: Vec::new(),
            unrecognized: headers.to_vec(),
        };
    };
    let missing_required: Vec<String> = required
        .iter()
        .filter(|c| !header_set.contains(*c))
        .map(|c| c.to_string())
        .collect();
    let known: HashSet<&str> = required
        .iter()
        .copied()
        .chain(optional.iter().copied())
        .collect();
    let unrecognized: Vec<String> = headers
        .iter()
        .filter(|h| !h.is_empty() && !known.contains(h.as_str()))
        .cloned()
        .collect();
    HeaderValidation {
        missing_required,
        unrecognized,
    }
}

/// Side-effecting orchestration helper: validates a file's headers,
/// records a `schema_mismatch` skip + warning if required columns
/// are missing, records `unknown_headers` if extra columns appear.
/// Returns `true` when the caller should proceed to parse the body.
pub fn validate_and_track(
    result: &mut ParsedImport,
    filename: &str,
    csv: &str,
    spec_key: &str,
) -> bool {
    let headers = extract_headers(csv);
    validate_columns(result, filename, &headers, spec_key)
}

pub(super) fn validate_columns(
    result: &mut ParsedImport,
    filename: &str,
    headers: &[String],
    spec_key: &str,
) -> bool {
    let v = validate_headers(spec_key, headers);
    if !v.missing_required.is_empty() {
        result.files_skipped.push(SkippedFile {
            file: filename.to_string(),
            reason: "schema_mismatch".to_string(),
        });
        result.warnings.push(Warning {
            file: filename.to_string(),
            row: 0,
            message: format!(
                "Missing required columns: {}. The export format may have changed.",
                v.missing_required.join(", "),
            ),
        });
        return false;
    }
    if !v.unrecognized.is_empty() {
        let mut sorted = v.unrecognized;
        sorted.sort();
        result.unknown_headers.push(UnknownHeaders {
            file: filename.to_string(),
            headers: sorted,
        });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── extract_headers ───────────────────────────────────────────

    #[test]
    fn extract_plain_csv_header() {
        let csv = "Day,Food Name,Amount\n2026-01-01,Apple,1\n";
        assert_eq!(extract_headers(csv), vec!["Day", "Food Name", "Amount"]);
    }

    #[test]
    fn extract_strips_utf8_bom() {
        // Cronometer's exports include a UTF-8 BOM on the first byte
        // of the file; without stripping it, the first column name
        // would be "\u{feff}Day" and would silently fail to match
        // the spec.
        let csv = "\u{feff}Day,Food Name,Amount\n";
        assert_eq!(extract_headers(csv), vec!["Day", "Food Name", "Amount"]);
    }

    #[test]
    fn extract_handles_crlf_line_endings() {
        // MyFitnessPal exports come from Windows clients; CR is in
        // play. The header line must not include a trailing \r.
        let csv = "Date,Meal,Calories\r\n2026-01-01,Breakfast,420\r\n";
        assert_eq!(extract_headers(csv), vec!["Date", "Meal", "Calories"]);
    }

    #[test]
    fn extract_handles_lf_only_line_endings() {
        let csv = "Date,Meal,Calories\n2026-01-01,Breakfast,420\n";
        assert_eq!(extract_headers(csv), vec!["Date", "Meal", "Calories"]);
    }

    #[test]
    fn extract_handles_single_line_with_no_newline() {
        // A file that contains only a header line (no data rows) should
        // still produce the right header list. Edge case for very short
        // exports the user creates by accident.
        let csv = "Day,Food Name";
        assert_eq!(extract_headers(csv), vec!["Day", "Food Name"]);
    }

    #[test]
    fn extract_handles_empty_input() {
        let csv = "";
        // One empty string element — that's how the parser models
        // "no columns." The validator downstream treats empty
        // strings as not-present, so this is benign.
        assert_eq!(extract_headers(csv), vec![""]);
    }

    #[test]
    fn extract_handles_single_column() {
        let csv = "Day\n2026-01-01\n";
        assert_eq!(extract_headers(csv), vec!["Day"]);
    }

    #[test]
    fn extract_respects_quoted_commas() {
        // LoseIt is the worst offender — "Calories, kcal" style
        // headers exist in some exports. The parser must not split
        // inside the quotes.
        let csv = "\"Calories, kcal\",Date,Meal\n";
        assert_eq!(extract_headers(csv), vec!["Calories, kcal", "Date", "Meal"]);
    }

    #[test]
    fn extract_trims_per_column_whitespace() {
        // Some exports add spaces around commas. We trim each column
        // independently so the spec match works.
        let csv = "Day , Food Name , Amount\n";
        assert_eq!(extract_headers(csv), vec!["Day", "Food Name", "Amount"]);
    }

    #[test]
    fn extract_keeps_trailing_empty_column() {
        // "a,b," produces three columns: a, b, and an empty trailer.
        // validate_headers filters empties out, so this is harmless
        // — but the extractor must not silently drop the trailer.
        let csv = "a,b,\n";
        assert_eq!(extract_headers(csv), vec!["a", "b", ""]);
    }

    #[test]
    fn extract_strips_bom_combined_with_crlf() {
        // Cronometer + Windows is real. Both transformations must
        // compose.
        let csv = "\u{feff}Day,Food Name\r\n";
        assert_eq!(extract_headers(csv), vec!["Day", "Food Name"]);
    }

    // ── validate_headers ──────────────────────────────────────────

    fn headers(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn validate_unknown_spec_treats_everything_as_unrecognized() {
        let v = validate_headers(
            "nobody:made_this_up",
            &headers(&["Day", "Food Name", "Amount"]),
        );
        assert!(v.missing_required.is_empty());
        assert_eq!(v.unrecognized, vec!["Day", "Food Name", "Amount"]);
    }

    #[test]
    fn validate_cronometer_food_recipe_minimum_required() {
        let v = validate_headers(
            "cronometer:food_recipe",
            &headers(&["Day", "Food Name", "Amount"]),
        );
        assert!(v.missing_required.is_empty());
        assert!(v.unrecognized.is_empty());
    }

    #[test]
    fn validate_reports_missing_required_columns() {
        // Drop "Amount" — it's required per the spec.
        let v = validate_headers("cronometer:food_recipe", &headers(&["Day", "Food Name"]));
        assert_eq!(v.missing_required, vec!["Amount"]);
        assert!(v.unrecognized.is_empty());
    }

    #[test]
    fn validate_reports_all_missing_required_at_once() {
        // Spec wants Day, Food Name, Amount. We only supply Calories.
        // Caller surfaces the full list in one warning rather than
        // playing whack-a-mole.
        let v = validate_headers("cronometer:food_recipe", &headers(&["Calories"]));
        assert_eq!(v.missing_required.len(), 3);
        assert!(v.missing_required.contains(&"Day".to_string()));
        assert!(v.missing_required.contains(&"Food Name".to_string()));
        assert!(v.missing_required.contains(&"Amount".to_string()));
    }

    #[test]
    fn validate_reports_unrecognized_columns() {
        // Required present, plus a column the spec doesn't know about.
        let v = validate_headers(
            "cronometer:food_recipe",
            &headers(&["Day", "Food Name", "Amount", "MysteriousNewField"]),
        );
        assert!(v.missing_required.is_empty());
        assert_eq!(v.unrecognized, vec!["MysteriousNewField"]);
    }

    #[test]
    fn validate_ignores_empty_string_headers() {
        // The extractor preserves trailing empties; the validator
        // treats empty strings as a non-issue.
        let v = validate_headers(
            "cronometer:food_recipe",
            &headers(&["Day", "Food Name", "Amount", ""]),
        );
        assert!(v.missing_required.is_empty());
        assert!(v.unrecognized.is_empty());
    }

    #[test]
    fn validate_mfp_nutrition_with_known_nutrient_columns() {
        // MFP's nutrition export ships at least Calories alongside
        // the required Date/Meal triplet. Calories is a data column
        // (optional), so it shouldn't be flagged unrecognized.
        let v = validate_headers(
            "mfp:nutrition",
            &headers(&["Date", "Meal", "Calories", "Note"]),
        );
        assert!(v.missing_required.is_empty());
        assert!(v.unrecognized.is_empty());
    }

    #[test]
    fn validate_loseit_food_logs_full_header() {
        let v = validate_headers(
            "loseit:food_logs",
            &headers(&[
                "Date", "Name", "Meal", "Quantity", "Units", "Calories", "Icon", "Deleted",
            ]),
        );
        assert!(v.missing_required.is_empty());
        assert!(v.unrecognized.is_empty());
    }

    #[test]
    fn validate_loseit_food_logs_with_nutrient_columns() {
        // LoseIt nutrient column variants — sugars with and without
        // units, both should be accepted.
        let v = validate_headers(
            "loseit:food_logs",
            &headers(&[
                "Date",
                "Name",
                "Meal",
                "Quantity",
                "Units",
                "Calories",
                "Sugars",
                "Sugars (g)",
                "Fiber (g)",
                "Cholesterol (mg)",
            ]),
        );
        assert!(v.missing_required.is_empty());
        assert!(v.unrecognized.is_empty());
    }

    #[test]
    fn validate_empty_spec_accepts_any_headers() {
        let v = validate_headers("loseit:daily_summary", &headers(&["Calories", "Goal"]));
        assert!(v.missing_required.is_empty());
        assert_eq!(v.unrecognized, vec!["Calories", "Goal"]);
    }

    #[test]
    fn validate_does_not_double_count_required_in_unrecognized() {
        // Required columns must never appear in unrecognized — the
        // "known" set is the union of required + optional.
        let v = validate_headers(
            "cronometer:food_recipe",
            &headers(&["Day", "Food Name", "Amount", "Category"]),
        );
        assert!(v.missing_required.is_empty());
        assert!(
            v.unrecognized.is_empty(),
            "required + optional shouldn't surface as unrecognized, got {:?}",
            v.unrecognized
        );
    }
}
