//! How typed numbers are read, and the limits shared with the phone apps.
//! `tests/fixtures/numbers.json` holds the same cases for every client.

/// Why a typed number was not taken. The field keeps its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NumberError {
    /// `1,500` is fifteen hundred to some people and one and a half to others.
    Ambiguous {
        whole: String,
        decimal: String,
    },
    Unreadable,
}

impl std::fmt::Display for NumberError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ambiguous { whole, decimal } => write!(f, "Use {whole} or {decimal}"),
            Self::Unreadable => f.write_str("Enter a number"),
        }
    }
}

impl std::error::Error for NumberError {}

/// Read a plain decimal. One point or comma marks the decimals. Grouped
/// digits, exponents, units and blank text are refused, never guessed.
pub fn parse(text: &str) -> Result<f64, NumberError> {
    let text = text.trim();
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (whole, decimals) = digits.split_once(['.', ',']).unwrap_or((digits, ""));
    let plain = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    if !plain(whole) || !plain(decimals) || whole.len() + decimals.len() == 0 {
        return Err(NumberError::Unreadable);
    }
    let sign = if text.starts_with('-') { "-" } else { "" };
    let nonzero = whole.trim_start_matches('0');
    if digits.contains(',') && decimals.len() == 3 && !nonzero.is_empty() {
        let decimal = format!("{sign}{nonzero}.{decimals}");
        return Err(NumberError::Ambiguous {
            whole: format!("{sign}{nonzero}{decimals}"),
            decimal: decimal.trim_end_matches('0').trim_end_matches('.').into(),
        });
    }
    format!("{sign}{whole}.{decimals}0")
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite())
        .ok_or(NumberError::Unreadable)
}

/// For counts, minutes and milliliters, which have no decimals.
pub fn parse_whole(text: &str) -> Result<i64, NumberError> {
    let value = parse(text)?;
    // Whole numbers above 2^53 can't be told apart as f64.
    if value.fract() != 0.0 || value.abs() > 9_007_199_254_740_992.0 {
        return Err(NumberError::Unreadable);
    }
    Ok(value as i64)
}

/// The values a field takes, ends included.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limit {
    pub min: f64,
    pub max: f64,
    pub unit: &'static str,
}

impl Limit {
    const fn new(min: f64, max: f64, unit: &'static str) -> Self {
        Self { min, max, unit }
    }

    pub fn contains(self, value: f64) -> bool {
        (self.min..=self.max).contains(&value)
    }

    pub fn check(self, value: f64) -> Result<(), OutsideLimit> {
        self.contains(value).then_some(()).ok_or(OutsideLimit(self))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutsideLimit(pub Limit);

impl std::fmt::Display for OutsideLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Limit { min, max, unit } = self.0;
        write!(f, "Choose {} to {}", grouped(min), grouped(max))?;
        if !unit.is_empty() {
            write!(f, " {unit}")?;
        }
        f.write_str(".")
    }
}

impl std::error::Error for OutsideLimit {}

fn grouped(value: f64) -> String {
    let text = value.to_string();
    let whole = text.find('.').unwrap_or(text.len());
    let first = usize::from(text.starts_with('-'));
    let mut out = String::new();
    for (i, c) in text.char_indices() {
        if i > first && i < whole && (whole - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A logged food, one ingredient, or the weight of a serving or a batch.
pub const GRAMS: Limit = Limit::new(0.001, 100_000.0, "g");
/// Servings of a food that has no weight.
pub const SERVINGS: Limit = Limit::new(0.001, 1_000.0, "servings");
pub const RECIPE_SERVINGS: Limit = Limit::new(0.01, 10_000.0, "servings");
/// A nutrient in one serving of a custom food.
pub const FOOD_NUTRIENT: Limit = Limit::new(0.0, 1_000_000_000.0, "");
pub const QUICK_MACRO: Limit = Limit::new(0.0, 100_000.0, "g");

pub const AGE: Limit = Limit::new(1.0, 150.0, "years");
pub const HEIGHT_CM: Limit = Limit::new(40.0, 300.0, "cm");
pub const CALORIE_TARGET: Limit = Limit::new(0.0, 1_000_000.0, "kcal");
pub const EXTRA_ACTIVITY: Limit = Limit::new(-10_000.0, 30_000.0, "kcal");
/// A phone refuses a profile past this, whatever set it.
pub const EXTRA_ACTIVITY_STORED: Limit = Limit::new(-1_000_000.0, 1_000_000.0, "kcal");
pub const WEEKLY_GOAL_KG: Limit = Limit::new(-2.0, 2.0, "kg");
pub const MACRO_PERCENT: Limit = Limit::new(0.0, 100.0, "%");
pub const MACRO_GRAMS: Limit = Limit::new(0.0, 9_999.0, "g");
/// A daily target or an upper limit, in the nutrient's own unit.
pub const NUTRIENT_TARGET: Limit = Limit::new(0.0, 100_000.0, "");

pub const WEIGHT_KG: Limit = Limit::new(1.0, 500.0, "kg");
pub const WEIGHT_LB: Limit = Limit::new(1.0, 1_102.0, "lb");
pub const BODY_FAT: Limit = Limit::new(0.0, 100.0, "%");
pub const SLEEP_HOURS: Limit = Limit::new(0.0, 24.0, "h");
pub const WATER_TARGET_ML: Limit = Limit::new(1.0, 1_000_000.0, "ml");
/// A day's water. A total already above this stays, and can only go down.
pub const WATER_DAY_ML: Limit = Limit::new(0.0, 20_000.0, "ml");
pub const ACTIVITY_MINUTES: Limit = Limit::new(1.0, 1_440.0, "min");
pub const ACTIVITY_KCAL: Limit = Limit::new(0.0, 10_000_000.0, "kcal");

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn cases() -> Value {
        serde_json::from_str(include_str!("../tests/fixtures/numbers.json")).unwrap()
    }

    #[test]
    fn typed_numbers_follow_the_shared_cases() {
        let cases = cases();
        let numbers = cases["numbers"].as_array().unwrap();
        let (mut read, mut ambiguous, mut refused) = (0, 0, 0);
        for case in numbers {
            let text = case["text"].as_str().unwrap();
            let got = parse(text);
            if let Some(value) = case.get("value") {
                assert_eq!(got, Ok(value.as_f64().unwrap()), "{text:?}");
                read += 1;
            } else if let Some(message) = case.get("message") {
                let message = message.as_str().unwrap();
                assert_eq!(got.unwrap_err().to_string(), message, "{text:?}");
                ambiguous += 1;
            } else {
                assert_eq!(got, Err(NumberError::Unreadable), "{text:?}");
                refused += 1;
            }
        }
        assert!(read > 10 && ambiguous > 5 && refused > 10);
    }

    #[test]
    fn whole_numbers_have_no_decimals() {
        assert_eq!(parse_whole("250"), Ok(250));
        assert_eq!(parse_whole("-30"), Ok(-30));
        assert_eq!(parse_whole("250.0"), Ok(250));
        for text in ["2.5", "2,5", "99999999999999999999", ""] {
            assert_eq!(parse_whole(text), Err(NumberError::Unreadable), "{text:?}");
        }
        assert!(matches!(
            parse_whole("1,500"),
            Err(NumberError::Ambiguous { .. })
        ));
    }

    #[test]
    fn limits_match_the_shared_table() {
        let cases = cases();
        let table = cases["limits"].as_object().unwrap();
        let ours = [
            ("grams", GRAMS),
            ("servings", SERVINGS),
            ("recipeServings", RECIPE_SERVINGS),
            ("foodNutrient", FOOD_NUTRIENT),
            ("quickMacro", QUICK_MACRO),
            ("age", AGE),
            ("heightCm", HEIGHT_CM),
            ("calorieTarget", CALORIE_TARGET),
            ("extraActivity", EXTRA_ACTIVITY),
            ("weeklyGoalKg", WEEKLY_GOAL_KG),
            ("macroPercent", MACRO_PERCENT),
            ("macroGrams", MACRO_GRAMS),
            ("nutrientTarget", NUTRIENT_TARGET),
            ("weightKg", WEIGHT_KG),
            ("weightLb", WEIGHT_LB),
            ("bodyFat", BODY_FAT),
            ("sleepHours", SLEEP_HOURS),
            ("waterTargetMl", WATER_TARGET_ML),
            ("waterDayMl", WATER_DAY_ML),
            ("activityMinutes", ACTIVITY_MINUTES),
            ("activityKcal", ACTIVITY_KCAL),
        ];
        assert_eq!(table.len(), ours.len());
        for (name, limit) in ours {
            assert_eq!(table[name][0].as_f64(), Some(limit.min), "{name}");
            assert_eq!(table[name][1].as_f64(), Some(limit.max), "{name}");
        }
    }

    #[test]
    fn a_limit_takes_its_ends_and_names_them() {
        assert!(GRAMS.contains(0.001) && GRAMS.contains(100_000.0));
        assert!(!GRAMS.contains(0.0009) && !GRAMS.contains(100_000.1));
        assert!(!GRAMS.contains(f64::NAN) && !GRAMS.contains(f64::INFINITY));
        let message = |limit: Limit| limit.check(f64::MAX).unwrap_err().to_string();
        assert_eq!(message(GRAMS), "Choose 0.001 to 100,000 g.");
        assert_eq!(message(EXTRA_ACTIVITY), "Choose -10,000 to 30,000 kcal.");
        assert_eq!(message(NUTRIENT_TARGET), "Choose 0 to 100,000.");
        assert_eq!(message(WEIGHT_KG), "Choose 1 to 500 kg.");
    }
}
