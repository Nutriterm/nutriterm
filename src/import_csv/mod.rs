use std::collections::HashMap;

pub mod cronometer;
pub mod headers;
pub mod loseit;
pub mod mfp;
pub mod nutrients;
pub mod persist;
mod records;
pub mod types;

pub use types::{
    ImportSource, ParsedActivity, ParsedBodyFat, ParsedCustomFood, ParsedDailyMeal,
    ParsedDiaryEntry, ParsedImport, ParsedNote, ParsedWeight, SkippedFile, Warning,
};

/// Top-level entry point. Picks the right parser based on `source`.
pub fn parse_import(source: ImportSource, files: HashMap<String, String>) -> ParsedImport {
    match source {
        ImportSource::Cronometer => cronometer::parse(files),
        ImportSource::Mfp => mfp::parse(files),
        ImportSource::Loseit => loseit::parse(files),
    }
}

/// Best-effort source detection from filenames alone. Picks the
/// source with the most filename matches; ties go to whichever
/// branch checks first (cronometer → loseit → mfp).
pub fn detect_source(filenames: &[String]) -> Option<ImportSource> {
    let cron_hits = filenames
        .iter()
        .filter(|n| n.starts_with("Cronometer_") || n.starts_with("cronometer_"))
        .count();
    let loseit_hits = filenames
        .iter()
        .filter(|n| {
            matches!(
                n.to_lowercase().as_str(),
                "food-logs.csv"
                    | "custom-foods.csv"
                    | "recipes.csv"
                    | "weights.csv"
                    | "exercise-logs.csv"
                    | "notes.csv"
                    | "daily-calorie-summary.csv"
            )
        })
        .count();
    let mfp_hits = filenames
        .iter()
        .filter(|n| {
            let lower = n.to_lowercase().replace(['_', ' '], "-");
            lower.contains("nutrition-summary")
                || lower.contains("exercise-summary")
                || lower.contains("measurement-summary")
        })
        .count();
    if cron_hits > 0 && cron_hits >= loseit_hits && cron_hits >= mfp_hits {
        Some(ImportSource::Cronometer)
    } else if loseit_hits > 0 && loseit_hits >= mfp_hits {
        Some(ImportSource::Loseit)
    } else if mfp_hits > 0 {
        Some(ImportSource::Mfp)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_cronometer_by_filename_prefix() {
        let names = vec![
            "Cronometer_Food_Recipe_Export.csv".to_string(),
            "Cronometer_Biometric_Export.csv".to_string(),
        ];
        assert_eq!(detect_source(&names), Some(ImportSource::Cronometer));
    }

    #[test]
    fn detect_mfp_by_summary_suffix() {
        let names = vec![
            "Nutrition-Summary-2026-04-12-to-2026-05-06.csv".to_string(),
            "Exercise-Summary-2026-04-12-to-2026-05-06.csv".to_string(),
        ];
        assert_eq!(detect_source(&names), Some(ImportSource::Mfp));
    }

    #[test]
    fn detect_returns_none_when_nothing_matches() {
        let names = vec!["random.csv".to_string()];
        assert_eq!(detect_source(&names), None);
    }

    #[test]
    fn detect_loseit_by_kebab_filenames() {
        let names = vec![
            "food-logs.csv".to_string(),
            "weights.csv".to_string(),
            "exercise-logs.csv".to_string(),
        ];
        assert_eq!(detect_source(&names), Some(ImportSource::Loseit));
    }
}
