//! Parsed CSV data, with deterministic ordering for repeatable imports.

use super::nutrients::lbs_to_kg;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportSource {
    Cronometer,
    Mfp,
    Loseit,
    OpenNutriTracker,
    SparkyFitness,
    OpenCalory,
    Yazio,
    Csv,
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
    /// UTC time of logging, if the export has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logged_at: Option<String>,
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
    /// The number as written, if its file doesn't name a unit.
    #[serde(skip)]
    pub unlabelled: Option<f64>,
}

impl ParsedWeight {
    /// Read as pounds until [`ParsedImport::read_weights`] says otherwise.
    pub fn unlabelled(date: String, number: f64) -> Self {
        Self {
            external_id: date.clone(),
            date,
            weight_kg: lbs_to_kg(number),
            unlabelled: Some(number),
        }
    }

    /// A number without a unit, in kilograms if it was in pounds, and if it
    /// was in kilograms.
    pub(super) fn readings(&self) -> Option<[f64; 2]> {
        let number = self.unlabelled?;
        Some([lbs_to_kg(number), (number * 100.0).round() / 100.0])
    }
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logged_at: Option<String>,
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
    /// Somebody chose the unit of the weights whose file doesn't name one.
    #[serde(skip)]
    pub unit_chosen: bool,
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
            unit_chosen: false,
            body_fat_log: Vec::new(),
            activity_entries: Vec::new(),
            daily_notes: Vec::new(),
        }
    }

    /// Choose the unit of the weights whose file doesn't name one. Weights that
    /// an earlier import read in the other unit then change with it.
    pub fn read_weights(&mut self, in_kg: bool) {
        self.expect_weights(in_kg);
        self.unit_chosen = true;
    }

    pub(super) fn expect_weights(&mut self, in_kg: bool) {
        for w in &mut self.weight_log {
            if let Some(readings) = w.readings() {
                w.weight_kg = readings[usize::from(in_kg)];
            }
        }
    }

    /// The unit those weights were read in, with the latest one to check.
    pub fn weights_read(&self) -> Option<(&'static str, String)> {
        let weights = self.weight_log.iter().rev();
        let (kg, number) = weights
            .filter_map(|w| Some((w.weight_kg, w.unlabelled?)))
            .next()?;
        Some(if kg == lbs_to_kg(number) {
            let text = format!("Weights read as pounds: {number} lb = {kg:.1} kg");
            ("lb", text)
        } else {
            ("kg", format!("Weights read as kilograms: {number} kg"))
        })
    }

    /// Sort files by name and records by external_id. Header-driven exports
    /// keep meals, foods and activities in the order of their rows. The older
    /// adapters number repeated rows in ID order, so theirs must not change.
    pub fn canonicalise(&mut self) {
        self.files_processed.sort();
        self.files_skipped.sort_by(|a, b| a.file.cmp(&b.file));
        self.unknown_headers.sort_by(|a, b| a.file.cmp(&b.file));
        for u in &mut self.unknown_headers {
            u.headers.sort();
        }
        self.custom_foods
            .sort_by(|a, b| a.external_id.cmp(&b.external_id));
        if matches!(
            self.source,
            ImportSource::Cronometer | ImportSource::Mfp | ImportSource::Loseit
        ) {
            self.diary_entries
                .sort_by(|a, b| a.external_id.cmp(&b.external_id));
            self.daily_meals
                .sort_by(|a, b| a.external_id.cmp(&b.external_id));
            self.activity_entries
                .sort_by(|a, b| a.external_id.cmp(&b.external_id));
        }
        self.weight_log
            .sort_by(|a, b| a.external_id.cmp(&b.external_id));
        self.body_fat_log
            .sort_by(|a, b| a.external_id.cmp(&b.external_id));
        self.daily_notes
            .sort_by(|a, b| a.external_id.cmp(&b.external_id));
    }
}
