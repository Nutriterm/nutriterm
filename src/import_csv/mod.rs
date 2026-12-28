use anyhow::{ensure, Context, Result};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

pub mod cronometer;
pub mod headers;
pub mod loseit;
mod mapped;
pub mod mfp;
pub mod nutrients;
pub mod persist;
mod records;
pub mod types;

pub use types::{
    ImportSource, ParsedActivity, ParsedBodyFat, ParsedCustomFood, ParsedDailyMeal,
    ParsedDiaryEntry, ParsedImport, ParsedNote, ParsedWeight, SkippedFile, Warning,
};

/// Keep desktop and terminal file handling and limits identical.
pub fn read_folder(path: &Path) -> Result<HashMap<String, String>> {
    let mut files = HashMap::new();
    let mut left = 64 * 1024 * 1024u64;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let file = entry.path();
        if !file
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
        {
            continue;
        }
        ensure!(entry.file_type()?.is_file(), "Use regular CSV files only.");
        let mut text = String::new();
        File::open(&file)?
            .take(left + 1)
            .read_to_string(&mut text)
            .context("Check that the CSV files are UTF-8.")?;
        left = left
            .checked_sub(text.len() as u64)
            .context("Import up to 64 MB of CSV files at a time.")?;
        files.insert(
            entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("Rename the CSV files using UTF-8."))?,
            text,
        );
    }
    ensure!(!files.is_empty(), "Choose a folder with CSV files.");
    Ok(files)
}

/// Top-level entry point. Picks the right parser based on `source`.
pub fn parse_import(source: ImportSource, files: HashMap<String, String>) -> ParsedImport {
    match source {
        ImportSource::Cronometer => cronometer::parse(files),
        ImportSource::Mfp => mfp::parse(files),
        ImportSource::Loseit => loseit::parse(files),
        _ => mapped::parse(source, files),
    }
}

/// Distinctive headers allow the same export to be renamed on either platform.
/// Generic mappings must be requested or supplied with a columns.csv file.
pub fn detect_export(files: &HashMap<String, String>) -> Option<ImportSource> {
    let names: Vec<_> = files.keys().cloned().collect();
    if names.iter().any(|n| n.eq_ignore_ascii_case("columns.csv")) {
        return Some(ImportSource::Csv);
    }
    let mut found = None;
    for (name, input) in files {
        if let Some(src) = mapped::detect(name, input) {
            if found.is_some_and(|other| other != src) {
                return None;
            }
            found = Some(src);
        }
    }
    found.or_else(|| detect_source(&names))
}

/// Best-effort source detection from filenames alone. Picks the
/// source with the most filename matches; ties go to whichever
/// branch checks first (cronometer → loseit → mfp).
pub fn detect_source(filenames: &[String]) -> Option<ImportSource> {
    let cron_hits = filenames
        .iter()
        .filter(|n| {
            n.to_lowercase().starts_with("cronometer_")
                || matches!(
                    n.to_lowercase().as_str(),
                    "servings.csv" | "biometrics.csv" | "exercises.csv" | "dailysummary.csv"
                )
        })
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
