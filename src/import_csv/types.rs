//! Parsed CSV data, with deterministic ordering for repeatable imports.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportSource {
    Cronometer,
    Mfp,
    Loseit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkippedFile {
    pub file: String,
    pub reason: String,
}

impl SkippedFile {
    pub fn is_expected(&self) -> bool {
        matches!(
            self.reason.as_str(),
            "computed_locally" | "unsupported_category"
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Warning {
    pub file: String,
    pub row: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedCustomFood {
    pub external_id: String,
    pub name: String,
    pub serving_description: String,
    pub comments: Option<String>,
    pub category: Option<String>,
    /// USDA nutrient ID to amount, sorted by ID for stable serialization.
    pub nutrients: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedDiaryEntry {
    pub external_id: String,
    pub date: String,
    pub meal: String,
    pub food_external_id: String,
    pub qty: f64,
    pub gram_weight: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedDailyMeal {
    pub external_id: String,
    pub date: String,
    pub meal_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedWeight {
    pub external_id: String,
    pub date: String,
    pub weight_kg: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedBodyFat {
    pub external_id: String,
    pub date: String,
    pub body_fat_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedActivity {
    pub external_id: String,
    pub date: String,
    pub name: String,
    pub kcal: i64,
    pub duration_min: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedNote {
    pub external_id: String,
    pub date: String,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnknownHeaders {
    pub file: String,
    pub headers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedImport {
    pub source: ImportSource,
    pub files_processed: Vec<String>,
    pub files_skipped: Vec<SkippedFile>,
    pub warnings: Vec<Warning>,
    /// Invalid input can be inspected by a preview, but must never be written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<Warning>,
    pub unknown_headers: Vec<UnknownHeaders>,
    pub custom_foods: Vec<ParsedCustomFood>,
    pub diary_entries: Vec<ParsedDiaryEntry>,
    pub daily_meals: Vec<ParsedDailyMeal>,
    pub weight_log: Vec<ParsedWeight>,
    pub body_fat_log: Vec<ParsedBodyFat>,
    pub activity_entries: Vec<ParsedActivity>,
    pub daily_notes: Vec<ParsedNote>,
}

impl ParsedImport {
    pub fn empty(source: ImportSource) -> Self {
        Self {
            source,
            files_processed: Vec::new(),
            files_skipped: Vec::new(),
            warnings: Vec::new(),
            errors: Vec::new(),
            unknown_headers: Vec::new(),
            custom_foods: Vec::new(),
            diary_entries: Vec::new(),
            daily_meals: Vec::new(),
            weight_log: Vec::new(),
            body_fat_log: Vec::new(),
            activity_entries: Vec::new(),
            daily_notes: Vec::new(),
        }
    }

    /// Sort every array in-place by external_id (or filename for
    /// files_processed / files_skipped).
    pub fn canonicalise(&mut self) {
        self.files_processed.sort();
        self.files_skipped.sort_by(|a, b| a.file.cmp(&b.file));
        self.unknown_headers.sort_by(|a, b| a.file.cmp(&b.file));
        for u in &mut self.unknown_headers {
            u.headers.sort();
        }
        self.custom_foods
            .sort_by(|a, b| a.external_id.cmp(&b.external_id));
        self.diary_entries
            .sort_by(|a, b| a.external_id.cmp(&b.external_id));
        self.daily_meals
            .sort_by(|a, b| a.external_id.cmp(&b.external_id));
        self.weight_log
            .sort_by(|a, b| a.external_id.cmp(&b.external_id));
        self.body_fat_log
            .sort_by(|a, b| a.external_id.cmp(&b.external_id));
        self.activity_entries
            .sort_by(|a, b| a.external_id.cmp(&b.external_id));
        self.daily_notes
            .sort_by(|a, b| a.external_id.cmp(&b.external_id));
    }
}
