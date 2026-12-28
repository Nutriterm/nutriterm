use chrono::NaiveDate;
use std::borrow::Cow;

pub const DEFAULT_MEALS: &[&str] = &["Breakfast", "Lunch", "Dinner", "Snacks"];

#[derive(Debug, Clone)]
pub struct Food {
    pub id: i64,
    pub description: String,
    pub category: Option<String>,
    pub is_custom: bool,
    pub is_recipe: bool,
}

#[derive(Debug, Clone)]
pub struct Nutrient {
    pub id: i64,
    pub name: String,
    pub unit: String,
    pub nutrient_nbr: Option<String>,
    pub display_order: i32,
}

#[derive(Debug, Clone)]
pub struct NutrientValue {
    pub nutrient_id: i64,
    pub nutrient_name: String,
    pub unit: String,
    pub amount: f64,
}

#[derive(Debug, Clone)]
pub struct FoodPortion {
    pub id: i64,
    pub food_id: i64,
    pub amount: f64,
    pub unit: String,
    pub gram_weight: f64,
    pub description: Option<String>,
}

/// Unit of a portion whose weight only stands for one serving. A supplement
/// label gives the amounts of a serving and seldom what it weighs.
pub const LABEL_SERVING: &str = "label serving";

pub fn per_serving(portions: &[FoodPortion]) -> bool {
    portions.iter().any(|p| p.unit == LABEL_SERVING)
}

/// The first catalog row may describe a whole pan or pot. Keep named
/// measures available in the picker even when we start at 100 g.
pub fn use_first_portion(
    source: Option<&str>,
    grams: f64,
    unit: &str,
    label: Option<&str>,
) -> bool {
    if !grams.is_finite() || grams <= 0.0 {
        return false;
    }
    if matches!(source, Some("supplements" | "dsld")) {
        return true;
    }
    let name = label.unwrap_or(unit).trim();
    grams <= 500.0
        && !name.is_empty()
        && !name.eq_ignore_ascii_case("undetermined")
        && !name.to_ascii_lowercase().starts_with("guideline amount")
        && !name.to_ascii_lowercase().contains("not specified")
}

/// The terminal keeps a plain weight as a count of 100 g, with the rounded total
/// as its label. A real "30g" portion has a count of its own.
pub fn terminal_weight(unit: &str, count: f64, grams: f64) -> bool {
    unit.strip_suffix('g')
        .and_then(|number| number.trim().parse::<f64>().ok())
        .is_some_and(|number| {
            (number - grams).abs() <= 0.5 && (count * 100.0 - grams).abs() <= 1e-9 * grams
        })
}

/// Whether an amount was given as a weight. A count of it would be misread: the
/// terminal keeps 40 g as 0.4 and the desktop as 40.
pub fn by_weight(count: f64, portion: Option<&str>, grams: f64) -> bool {
    portion.is_none_or(|unit| {
        matches!(unit.trim(), "g" | "100 g" | "100g") || terminal_weight(unit, count, grams)
    })
}

/// Old diary entries can contain a multiplier as part of the label.
pub fn portion_name(label: &str) -> &str {
    match label.split_once("x ") {
        Some((n, name)) if n.parse::<f64>().is_ok() => name,
        _ => label,
    }
}

#[derive(Debug, Clone)]
pub struct DiaryEntry {
    pub id: i64,
    pub date: NaiveDate,
    pub meal: String,
    pub food_id: i64,
    pub food_name: String,
    pub serving_qty: f64,
    pub serving_unit: Option<String>,
    pub gram_weight: f64,
    /// The food is counted in label servings, so its weight means nothing.
    pub per_serving: bool,
    pub calories: Option<f64>,
    pub protein: Option<f64>,
    pub carbs: Option<f64>,
    pub fat: Option<f64>,
    pub sort_order: i32,
}

impl DiaryEntry {
    pub fn grams(&self) -> Option<f64> {
        (!self.per_serving).then_some(self.gram_weight)
    }

    pub fn by_weight(&self) -> bool {
        self.grams()
            .is_some_and(|grams| by_weight(self.serving_qty, self.serving_unit.as_deref(), grams))
    }
}

/// A missing observation has no numeric representation in a CSV file.
pub fn csv_value(value: Option<f64>, decimals: usize) -> String {
    value.map(|v| format!("{v:.decimals$}")).unwrap_or_default()
}

/// Marks in front don't count, or a name with its own would lose it.
fn is_formula(text: &str) -> bool {
    let text = text.trim_start_matches('\'').trim_start();
    text.starts_with(['=', '+', '-', '@'])
}

/// Text for a CSV file, marked if a spreadsheet would run it as a formula.
pub fn csv_text(text: &str) -> Cow<'_, str> {
    if is_formula(text) {
        format!("'{text}").into()
    } else {
        text.into()
    }
}

/// The text [`csv_text`] was given.
pub fn from_csv_text(text: &str) -> &str {
    text.strip_prefix('\'')
        .filter(|rest| is_formula(rest))
        .unwrap_or(text)
}

pub fn display_value(value: Option<f64>, decimals: usize) -> String {
    value.map_or_else(|| "?".into(), |v| format!("{v:.decimals$}"))
}

pub fn subtotal(amount: f64, reported: usize, entries: usize) -> String {
    if reported == entries {
        format!("{amount:.0}")
    } else if reported == 0 {
        "?".into()
    } else {
        format!("{amount:.0}+")
    }
}

/// A copied diary entry for clipboard operations.
#[derive(Debug, Clone)]
pub struct ClipboardEntry {
    pub meal: String,
    pub food_id: i64,
    pub serving_qty: f64,
    pub serving_unit: Option<String>,
    pub gram_weight: f64,
}

/// Summary of macronutrients for display.
#[derive(Debug, Clone, Default)]
pub struct MacroSummary {
    pub calories: f64,
    pub protein: f64,
    pub carbs: f64,
    pub fat: f64,
    pub fiber: f64,
    pub sugar: f64,
    pub saturated_fat: f64,
}
