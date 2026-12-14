use chrono::NaiveDate;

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
    pub calories: Option<f64>,
    pub protein: Option<f64>,
    pub carbs: Option<f64>,
    pub fat: Option<f64>,
    pub sort_order: i32,
}

/// A missing observation has no numeric representation in a CSV file.
pub fn csv_value(value: Option<f64>, decimals: usize) -> String {
    value.map(|v| format!("{v:.decimals$}")).unwrap_or_default()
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
