//! Match headers once per file. Unit-bearing names are deliberate. In particular,
//! net carbs, calorie goals, IU and percent daily values aren't gram amounts.
use super::*;
use crate::import_csv::nutrients::cronometer_column_to_nid;
use std::sync::LazyLock;

fn key(raw: &str) -> String {
    raw.to_ascii_lowercase()
        .replace([' ', '_', '(', ')', '-'], "")
        .replace(['µ', 'μ'], "u")
        .replace("mcg", "ug")
}

/// SparkyFitness measurements name the unit chosen in its settings. Stones
/// come with pounds in one cell. Its exercise table also has a weight column.
fn sparky_measurements(fields: &HashSet<String>) -> bool {
    ["date", "steps", "bodyfat%"]
        .iter()
        .all(|c| fields.contains(*c))
        && ["weightkg", "weightlbs", "weightstlbs"]
            .iter()
            .any(|c| fields.contains(*c))
}

pub(in crate::import_csv) fn detect(name: &str, input: &str) -> Option<ImportSource> {
    let mut csv = reader(input);
    let fields: HashSet<_> = csv.headers().ok()?.iter().map(key).collect();
    let has = |columns: &[&str]| columns.iter().all(|c| fields.contains(*c));
    if has(&[
        "datetime",
        "mealname",
        "type",
        "amount",
        "unit",
        "kcalper100g",
    ]) || has(&["date", "activitycode", "specificactivity", "burnedkcal"])
        || (name.eq_ignore_ascii_case("tracked_day_boundary.csv")
            && has(&["daystartoffsetminutes"]))
    {
        Some(OpenNutriTracker)
    } else if has(&["date", "meal", "food", "brand", "quantity", "unit"])
        && (has(&["calorieskcal"]) || has(&["calorieskj"]))
        || has(&["date", "exercisename", "durationminutes", "sets", "reps"])
            && (has(&["caloriesburnedkcal"]) || has(&["caloriesburnedkj"]))
        || sparky_measurements(&fields)
    {
        Some(SparkyFitness)
    } else if has(&["date", "recordedat", "id", "source"])
        && (has(&["name", "amount", "unit", "calories", "proteing"])
            || has(&["weightkg", "weightlb"]))
    {
        Some(OpenCalory)
    } else if has(&[
        "date",
        "daytime",
        "productid",
        "productname",
        "amount",
        "serving",
        "energy",
        "carb",
        "protein",
        "fat",
    ]) {
        Some(Yazio)
    } else {
        None
    }
}

static NUTRIENTS: LazyLock<HashMap<String, &'static str>> = LazyLock::new(|| {
    let mut nutrients: HashMap<_, _> = cronometer_column_to_nid()
        .into_iter()
        .filter(|(name, _)| !name.contains("(IU)"))
        .map(|(name, nid)| (key(name), nid))
        .collect();
    for (name, nid) in [
        ("kcal", "1008"),
        ("calories", "1008"),
        ("calorieskcal", "1008"),
        ("calorieskj", "1008"),
        ("dailykcal", "1008"),
        ("energykj", "1008"),
        ("carbohydratesg", "1005"),
        ("dietaryfiberg", "1079"),
        ("fibreg", "1079"),
        ("sugarg", "2000"),
        ("addedsugarg", "1235"),
        ("saturatedfatg", "1258"),
        ("monounsaturatedfatg", "1292"),
        ("polyunsaturatedfatg", "1293"),
        ("transfatg", "1257"),
        ("vitaminb6mg", "1175"),
        ("vitaminb12ug", "1178"),
        ("niacinmg", "1167"),
    ] {
        nutrients.insert(name.into(), nid);
    }
    nutrients
});

/// OpenNutriTracker's per-100g headers omit the nutrient units. Older
/// Open Food Facts rows store micro amounts in grams (see docs/import.md).
fn ont_nutrient(name: &str) -> Option<(&'static str, f64)> {
    let name = name.strip_suffix("per100g")?;
    let (suffix, fix) = match name {
        "kcal" => ("", 1.0),
        "vitamina" | "vitamind" | "vitaminb12" => ("ug", 1_000_000.0),
        "vitaminc" | "vitaminb6" | "niacin" | "cholesterol" | "sodium" | "potassium"
        | "magnesium" | "calcium" | "iron" | "zinc" | "phosphorus" => ("mg", 1_000.0),
        _ => ("g", 1.0),
    };
    Some((*NUTRIENTS.get(&format!("{name}{suffix}"))?, fix))
}

pub(super) struct Columns {
    pub fields: HashMap<String, usize>,
    pub nutrients: Vec<(usize, &'static str, f64, f64)>,
}

fn alias(src: ImportSource, field: &str, activity: bool) -> &str {
    match (src, field) {
        (OpenNutriTracker | OpenCalory, "id") => "entryid",
        (OpenNutriTracker, "datetime") => "date",
        (OpenNutriTracker, "type") if !activity => "meal",
        (OpenNutriTracker, "specificactivity") | (SparkyFitness, "exercisename") => "activity",
        (OpenNutriTracker, "duration") | (SparkyFitness, "durationminutes") => "durationmin",
        (SparkyFitness, "caloriesburnedkcal") => "burnedkcal",
        (SparkyFitness, "caloriesburnedkj") => "burnedkj",
        (SparkyFitness, "quantity") => "amount",
        (SparkyFitness, "weightlbs") => "weightlb",
        (SparkyFitness, "bodyfat%") => "bodyfatpct",
        (OpenNutriTracker, "mealname") | (OpenCalory, "name") | (Yazio, "productname") => "food",
        (Yazio, "daytime") => "meal",
        (Yazio, "energy") => "kcal",
        (Yazio, "carb") => "carbsg",
        (Yazio, "fat") => "fatg",
        (Yazio, "protein") => "proteing",
        _ => field,
    }
}

impl Columns {
    pub fn new(
        header: &StringRecord,
        out: &mut ParsedImport,
        file: &str,
        mapping: &mut Mapping,
    ) -> Result<Self> {
        let src = out.source;
        let activity = header.iter().any(|h| key(h) == "specificactivity");
        let body = src != SparkyFitness || sparky_measurements(&header.iter().map(key).collect());
        let mut fields = HashMap::new();
        let mut nutrients = Vec::new();
        let mut unknown = Vec::new();
        let mut headers = HashSet::new();
        let mut nids = HashSet::new();
        for (i, raw) in header.iter().enumerate() {
            ensure!(
                !raw.is_empty() && crate::db::valid_text(raw) && headers.insert(raw),
                "Missing, invalid or duplicate CSV column name"
            );
            let mapped = mapping.get_mut(raw);
            let name = if let Some((target, used)) = mapped {
                *used = true;
                if target == "ignore" {
                    continue;
                }
                target.clone()
            } else if !mapping.is_empty() {
                unknown.push(raw.to_owned());
                continue;
            } else {
                key(raw)
            };
            let col = alias(src, &name, activity);
            // Never mistake exercise weights for body weights.
            if !body && matches!(col, "weightkg" | "weightlb")
                || src == OpenCalory && matches!(col, "note" | "weightlb")
            {
                unknown.push(raw.to_owned());
                continue;
            }
            let nutrient = if src == OpenNutriTracker {
                ont_nutrient(col)
            } else {
                NUTRIENTS.get(col).map(|&nid| (nid, 1.0))
            };
            if let Some((nid, fix)) = nutrient {
                ensure!(nids.insert(nid), "Multiple columns for the same nutrient");
                let scale = if col.ends_with("kj") {
                    1.0 / 4.184
                } else {
                    1.0
                };
                nutrients.push((i, nid, scale, fix));
                // Also retain YAZIO's raw value for the per-gram sanity warning.
                if col != "dailykcal" && !(src == Yazio && col == "kcal") {
                    continue;
                }
            } else if !(matches!(
                col,
                "date"
                    | "entryid"
                    | "meal"
                    | "food"
                    | "brand"
                    | "grams"
                    | "amount"
                    | "unit"
                    | "activity"
                    | "durationmin"
                    | "burnedkcal"
                    | "burnedkj"
                    | "weightkg"
                    | "weightlb"
                    | "bodyfatpct"
                    | "note"
            ) || (src == OpenNutriTracker
                && matches!(
                    col,
                    "mealsource" | "mealservingunit" | "mealunit" | "mealdataversion"
                ))
                || (src == Yazio && col == "serving")
                || (src == SparkyFitness && col == "weightstlbs")
                || (src == OpenCalory && col == "recordedat"))
            {
                ensure!(
                    mapping.is_empty(),
                    "Unknown target field for {raw} in columns.csv"
                );
                unknown.push(raw.to_owned());
                continue;
            }
            ensure!(
                fields.insert(col.into(), i).is_none(),
                "Multiple columns mapped to {col}"
            );
        }
        if !unknown.is_empty() {
            out.unknown_headers.push(UnknownHeaders {
                file: file.into(),
                headers: unknown,
            });
        }
        let has = |s: &str| fields.contains_key(s);
        ensure!(has("date"), "Missing date column");
        let food = has("food") || has("dailykcal");
        let activity = has("activity");
        let vitals = ["weightkg", "weightlb", "weightstlbs", "bodyfatpct", "note"]
            .iter()
            .any(|s| has(s));
        let kinds = [food, activity, vitals].into_iter().filter(|f| *f).count();
        ensure!(
            kinds == 1,
            "Use one table per file. Include food, daily_kcal, activity, weight_kg, body_fat_pct or note"
        );
        ensure!(
            has("food") != has("dailykcal") || !food,
            "Keep daily totals separate from foods"
        );
        ensure!(
            food != nutrients.is_empty(),
            "Include nutrient values only on food or daily total rows"
        );
        ensure!(
            !has("weightkg") || !has("weightlb"),
            "Supply weights in one unit"
        );
        ensure!(
            !activity || has("burnedkcal") != has("burnedkj"),
            "Include burned_kcal or burned_kj"
        );
        ensure!(
            activity || !(has("burnedkcal") || has("burnedkj") || has("durationmin")),
            "Include an activity column for exercise records"
        );
        ensure!(
            !has("grams") || !(has("amount") || has("unit")),
            "Use grams or amount with unit"
        );
        ensure!(
            src == Yazio || has("amount") == has("unit"),
            "Include both amount and unit"
        );
        Ok(Self { fields, nutrients })
    }
}

pub(super) type Mapping = HashMap<String, (String, bool)>;

pub(super) fn read_mapping(input: &str) -> Result<Mapping> {
    let mut csv = reader(input);
    ensure!(
        csv.headers()?.iter().eq(["column", "field"]),
        "Use column,field as the first line of columns.csv"
    );
    let mut map = Mapping::new();
    for row in csv.records() {
        let row = row?;
        ensure!(
            !row[0].is_empty()
                && !row[1].is_empty()
                && map
                    .insert(row[0].to_owned(), (key(&row[1]), false))
                    .is_none(),
            "Include each column once, with its destination field"
        );
    }
    ensure!(!map.is_empty(), "Empty column map");
    Ok(map)
}
