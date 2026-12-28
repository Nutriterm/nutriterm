//! Header-driven CSV adapters. Each row describes one logged portion,
//! exercise or daily measurement. Don't infer a recipe or fill absent nutrients.
use super::types::*;
use crate::numbers::{ACTIVITY_KCAL, GRAMS};
use anyhow::{ensure, Context, Result};
use chrono::{Duration, NaiveDate, NaiveDateTime};
use csv::StringRecord;
use std::collections::{BTreeMap, HashMap, HashSet};
use ImportSource::*;

mod columns;
pub(super) use columns::detect;
use columns::{Columns, Mapping};

fn reader(input: &str) -> csv::Reader<&[u8]> {
    csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(input.as_bytes())
}

#[derive(Default)]
struct Batch {
    foods: HashMap<String, ParsedCustomFood>,
    ids: HashSet<String>,
    days: HashMap<String, bool>,
    weighins: HashMap<String, (Option<chrono::DateTime<chrono::FixedOffset>>, usize)>,
    mapping: Mapping,
    offset: i64,
}

pub(super) fn parse(source: ImportSource, files: HashMap<String, String>) -> ParsedImport {
    let mut out = ParsedImport::empty(source);
    let mut batch = Batch::default();
    let mut files: Vec<_> = files.into_iter().collect();
    files.sort_by_key(|(name, _)| name.to_lowercase());
    let mut seen = HashSet::new();
    for (name, input) in &files {
        let fail = |message: String| Warning {
            file: name.clone(),
            row: 1,
            message,
        };
        let lower = name.to_lowercase();
        if !seen.insert(lower.clone()) {
            out.errors.push(fail("Duplicate filename".into()));
            return out;
        }
        let result = match (source, lower.as_str()) {
            (Csv, "columns.csv") => columns::read_mapping(input).map(|map| batch.mapping = map),
            (OpenNutriTracker, "tracked_day_boundary.csv") => {
                boundary(input).map(|n| batch.offset = n)
            }
            _ => continue,
        };
        if let Err(e) = result {
            out.errors.push(fail(e.to_string()));
            return out;
        }
    }
    for (name, input) in files {
        let lower = name.to_lowercase();
        match (source, lower.as_str()) {
            (Csv, "columns.csv") | (OpenNutriTracker, "tracked_day_boundary.csv") => continue,
            (OpenNutriTracker, "user_tracked_day.csv") => {
                out.files_skipped.push(SkippedFile {
                    file: name,
                    reason: "computed_locally".into(),
                });
                continue;
            }
            _ => {}
        }
        let mut line = 1;
        if let Err(e) = batch.file(&mut out, &name, &input, &mut line) {
            out.errors.push(Warning {
                file: name,
                row: line,
                message: e.to_string(),
            });
            return out;
        }
    }
    if batch.mapping.values().any(|(_, used)| !*used) {
        out.errors.push(Warning {
            file: "columns.csv".into(),
            row: 1,
            message:
                "A source column in the map is missing from the export. Check spelling and case."
                    .into(),
        });
    }
    out.custom_foods = batch.foods.into_values().collect();
    out.canonicalise();
    out
}

fn boundary(input: &str) -> Result<i64> {
    let mut csv = reader(input);
    ensure!(
        csv.headers()?.iter().eq(["day_start_offset_minutes"]),
        "Expected day_start_offset_minutes"
    );
    let mut rows = csv.records();
    let value: i64 = rows.next().context("Missing day boundary")??[0]
        .parse()
        .context("Invalid day boundary")?;
    ensure!(
        (0..1440).contains(&value) && rows.next().is_none(),
        "Expected one day boundary from 0 to 1439 minutes"
    );
    Ok(value)
}

fn date(raw: &str, src: ImportSource, offset: i64) -> Result<String> {
    let day = if src == OpenNutriTracker {
        // Preserve the wall clock in the export, even on another continent.
        let stamp = chrono::DateTime::parse_from_rfc3339(raw)
            .map(|v| v.naive_local())
            .or_else(|_| NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S%.f"))
            .context("Expected an ISO date and time")?;
        stamp
            .checked_sub_signed(Duration::minutes(offset))
            .context("Date out of range")?
            .date()
    } else if src == SparkyFitness && raw.contains(',') {
        NaiveDate::parse_from_str(raw, "%b %d, %Y")
            .context("Use an English export or convert dates to YYYY-MM-DD")?
    } else {
        let d = NaiveDate::parse_from_str(raw, "%Y-%m-%d").context("Use YYYY-MM-DD for dates")?;
        ensure!(d.to_string() == raw, "Use YYYY-MM-DD for dates");
        d
    };
    ensure!(day.to_string().len() == 10, "Date out of range");
    Ok(day.to_string())
}

fn number(raw: &str, field: &str) -> Result<f64> {
    let n = raw.parse::<f64>().unwrap_or(f64::NAN);
    ensure!(
        n.is_finite() && n >= 0.0,
        "Expected a nonnegative number in {field}"
    );
    Ok(n)
}

/// SparkyFitness writes stones as "11st 4.5lbs".
fn stones(raw: &str) -> Result<f64> {
    let (st, lb) = raw
        .split_once("st ")
        .context("Expected a weight such as 11st 4.5lbs")?;
    let lb = lb.strip_suffix("lbs").unwrap_or(lb);
    Ok(number(st, "weight")? * 14.0 + number(lb, "weight")?)
}

/// Weighed portions of one food reach the same per-100 g values only up to the
/// last digits of a float. Nine digits hide that and stay far below a label's
/// precision. An export that rounds each portion differs by more than this.
fn nine_digits(value: f64) -> f64 {
    format!("{value:.8e}").parse().unwrap_or(value)
}

struct Row<'a> {
    data: &'a StringRecord,
    columns: &'a Columns,
    source: ImportSource,
}

impl Row<'_> {
    fn get(&self, field: &str) -> &str {
        self.columns
            .fields
            .get(field)
            .map(|&i| &self.data[i])
            .unwrap_or("")
    }

    fn optional(&self, field: &str) -> Result<Option<f64>> {
        let value = self.get(field);
        (!value.is_empty())
            .then(|| number(value, field))
            .transpose()
    }

    /// Times without an offset stay as written. Every computer then derives
    /// the same value from the same file, whatever its own time zone.
    fn logged_at(&self) -> Option<String> {
        let raw = match self.source {
            OpenNutriTracker => self.get("date"),
            OpenCalory => self.get("recordedat"),
            _ => return None,
        };
        chrono::DateTime::parse_from_rfc3339(raw)
            .map(|time| time.naive_utc())
            .or_else(|_| NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S%.f"))
            .ok()
            .map(|time| time.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
    }

    fn portion(&self) -> Result<(String, Option<f64>)> {
        if self.columns.fields.contains_key("dailykcal") {
            return Ok(("1 day".into(), None));
        }
        if self.source == OpenNutriTracker {
            // IntakeEntity.amount is already the base amount, even if the
            // picker said "serving" or "oz". Never apply a second factor.
            let n = number(self.get("amount"), "amount")?;
            ensure!(n > 0.0, "Missing or nonpositive intake amount");
            let base = match self.get("unit") {
                "oz" | "g" => "g",
                "fl.oz" | "fl oz" | "ml" => "ml",
                "serving" if !self.get("mealservingunit").is_empty() => self.get("mealservingunit"),
                _ => self.get("mealunit"),
            };
            return Ok(match base {
                "g" => (format!("{n} g"), Some(n)),
                "ml" => (format!("{n} ml"), None),
                _ => (format!("{n} units"), None),
            });
        }
        // A blank weight is a supplement's in Nutriterm's own exports.
        let grams = if let Some(grams) = self.optional("grams")? {
            grams
        } else if let Some(n) = self.optional("amount")? {
            ensure!(n > 0.0, "Expected a positive amount");
            let unit = if self.source == Yazio {
                self.get("serving")
            } else {
                self.get("unit")
            };
            match unit.to_ascii_lowercase().as_str() {
                "g" | "gram" | "grams" => n,
                "kg" => n * 1000.0,
                "oz" => n * 28.349523125,
                _ if self.source == Yazio => {
                    // The exporter may record a drink or recipe instead of a mass.
                    let unit = match unit {
                        "portion" if n == 1.0 => "portion",
                        "portion" => "portions",
                        "ml" | "milliliter" | "millilitre" => "ml",
                        _ => "units",
                    };
                    return Ok((format!("{n} {unit}"), None));
                }
                _ => {
                    ensure!(!unit.is_empty(), "Missing portion unit");
                    ensure!(
                        crate::import::off::parse_serving_grams(unit).is_none(),
                        "Use the grams column for weights embedded in serving labels"
                    );
                    return Ok((format!("{n} {unit}"), None));
                }
            }
        } else {
            ensure!(self.get("unit").is_empty(), "Missing amount");
            return Ok(("1 serving".into(), None));
        };
        ensure!(grams.is_finite() && grams > 0.0, "Expected positive grams");
        Ok((format!("{grams} g"), Some(grams)))
    }
}

impl Batch {
    fn file(
        &mut self,
        out: &mut ParsedImport,
        name: &str,
        input: &str,
        line: &mut usize,
    ) -> Result<()> {
        let mut csv = reader(input);
        let header = csv.headers()?;
        if out.source == OpenCalory
            && header.iter().any(|h| h == "logsCount")
            && header.iter().any(|h| h == "caloriesTarget")
        {
            out.files_skipped.push(SkippedFile {
                file: name.into(),
                reason: "computed_locally".into(),
            });
            return Ok(());
        }
        // Trackers write more reports than the ones read here.
        if out.source != Csv && detect(name, input) != Some(out.source) {
            out.files_skipped.push(SkippedFile {
                file: name.into(),
                reason: "unknown_file".into(),
            });
            return Ok(());
        }
        let columns = Columns::new(header, out, name, &mut self.mapping)?;
        let mut record = StringRecord::new();
        let mut warned = false;
        let mut zero_warning = false;
        if out.source == Yazio {
            out.warnings.push(Warning {
                file: name.into(),
                row: 1,
                message: "Experimental YAZIO Exporter support. Compare energy with the app before importing. The export may understate calories by a factor of 100. Nutriterm keeps the reported kcal.".into(),
            });
        }
        while csv.read_record(&mut record)? {
            *line = record.position().map(|p| p.line() as usize).unwrap_or(1);
            ensure!(
                record.iter().all(crate::db::valid_text),
                "Unsupported control character"
            );
            let row = Row {
                data: &record,
                columns: &columns,
                source: out.source,
            };
            if out.source == SparkyFitness
                && row.get("meal") == "Total"
                && ["food", "amount", "unit", "brand"]
                    .iter()
                    .all(|key| row.get(key).is_empty())
            {
                continue;
            }
            let day = date(row.get("date"), out.source, self.offset)?;
            let warning = |message: &str| Warning {
                file: name.into(),
                row: *line,
                message: message.into(),
            };
            if columns.fields.contains_key("activity") {
                self.activity(out, &row, day)?;
            } else if !columns.nutrients.is_empty() {
                if !zero_warning
                    && matches!(out.source, SparkyFitness | OpenCalory)
                    && columns.nutrients.iter().any(|&(i, nid, _, _)| {
                        let ambiguous = match out.source {
                            SparkyFitness => nid != "1235",
                            OpenCalory => matches!(nid, "1008" | "1003" | "1004" | "1005" | "1079"),
                            _ => false,
                        };
                        ambiguous && record[i].parse::<f64>() == Ok(0.0)
                    })
                {
                    zero_warning = true;
                    out.warnings.push(warning("This tracker can write unknown nutrients as zero. All zeros are kept as supplied. Clear any known placeholders in a copy before importing."));
                }
                if out.source != Csv
                    && columns
                        .nutrients
                        .iter()
                        .all(|&(i, ..)| record[i].is_empty())
                {
                    if row.get("food").is_empty() {
                        row.portion()?;
                        out.warnings.push(warning(
                            "Skipped a row without a food name or nutrient values.",
                        ));
                        continue;
                    }
                    out.warnings.push(warning("No nutrient values for this portion. Kept the food with unknown nutrients."));
                }
                if out.source == Yazio && matches!(row.get("serving"), "gram" | "g" | "grams") {
                    if let (Some(energy), Some(grams)) =
                        (row.optional("kcal")?, row.optional("amount")?)
                    {
                        if energy > 0.0 && energy < grams * 0.1 {
                            out.warnings.push(warning(
                                "Very low energy per gram. Verify this portion's kcal in YAZIO.",
                            ));
                        }
                    }
                }
                if self.food(out, &row, day)? && !warned {
                    warned = true;
                    out.warnings.push(Warning {
                        file: name.into(),
                        row: *line,
                        message: "Some portions lack a gram weight. Nutriterm keeps the serving label and uses 100 g as an internal reference.".into(),
                    });
                }
            } else if out.source == SparkyFitness
                && ["weightkg", "weightlb", "weightstlbs", "bodyfatpct"]
                    .iter()
                    .all(|key| row.get(key).is_empty())
            {
                // A day with only steps or a waist measurement.
                continue;
            } else if self.measurement(out, &row, day)? {
                out.warnings.push(warning(
                    "Multiple weights on this date. Kept the latest by recordedAt.",
                ));
            }
        }
        out.files_processed.push(name.into());
        Ok(())
    }

    fn entry(&mut self, row: &Row, kind: &str, ordinal: usize) -> Result<String> {
        let id = row.get("entryid");
        if id.is_empty() {
            ensure!(
                !row.columns.fields.contains_key("entryid"),
                "Missing entry ID"
            );
            return Ok(format!("{ordinal:09}"));
        }
        let key = format!("mapped-id:{kind}:{id}");
        ensure!(
            self.ids.insert(key.clone()),
            "Repeated entry ID. Include each export only once."
        );
        Ok(key)
    }

    fn activity(&mut self, out: &mut ParsedImport, row: &Row, date: String) -> Result<()> {
        let name = row.get("activity");
        ensure!(!name.is_empty(), "Missing activity");
        let kcal = if row.columns.fields.contains_key("burnedkj") {
            number(row.get("burnedkj"), "burned_kj")? / 4.184
        } else {
            number(row.get("burnedkcal"), "burned_kcal")?
        };
        ensure!(
            ACTIVITY_KCAL.contains(kcal.round()),
            "Activity energy out of range"
        );
        out.activity_entries.push(ParsedActivity {
            external_id: self.entry(row, "activity", out.activity_entries.len())?,
            date,
            name: name.into(),
            kcal: kcal.round() as i64,
            duration_min: row.optional("durationmin")?,
            logged_at: row.logged_at(),
        });
        Ok(())
    }

    fn measurement(&mut self, out: &mut ParsedImport, row: &Row, date: String) -> Result<bool> {
        let weight = match row.optional("weightkg")? {
            Some(n) => Some(n),
            None => match row.get("weightstlbs") {
                "" => row.optional("weightlb")?,
                value => Some(stones(value)?),
            }
            .map(super::nutrients::lbs_to_kg),
        };
        let fat = row.optional("bodyfatpct")?;
        let note = row.get("note");
        ensure!(
            weight.is_some() || fat.is_some() || !note.is_empty(),
            "Missing daily measurement or note"
        );
        if let Some(weight_kg) = weight {
            ensure!(
                weight_kg.is_finite() && weight_kg > 0.0,
                "Weight must be positive"
            );
            let stamp = match row.get("recordedat") {
                "" => None,
                value => Some(
                    chrono::DateTime::parse_from_rfc3339(value)
                        .context("Invalid recordedAt time")?,
                ),
            };
            if let Some((previous, index)) = self.weighins.get_mut(&date) {
                let (a, b) = previous.zip(stamp).context(
                    "Keep one weight per day or include recordedAt times in the openCalory file",
                )?;
                let saved = &mut out.weight_log[*index];
                ensure!(
                    a != b || saved.weight_kg == weight_kg,
                    "Conflicting weights at the same recordedAt time"
                );
                if b > a {
                    saved.weight_kg = weight_kg;
                    *previous = stamp;
                }
                return Ok(true);
            }
            self.weighins
                .insert(date.clone(), (stamp, out.weight_log.len()));
            out.weight_log.push(ParsedWeight {
                external_id: date.clone(),
                date: date.clone(),
                weight_kg,
                unlabelled: None,
            });
        }
        if let Some(body_fat_pct) = fat {
            ensure!(
                body_fat_pct <= 100.0,
                "Body fat must be a percentage from 0 to 100"
            );
            ensure!(
                self.ids.insert(format!("fat:{date}")),
                "Keep one body fat entry per day"
            );
            out.body_fat_log.push(ParsedBodyFat {
                external_id: date.clone(),
                date: date.clone(),
                body_fat_pct,
            });
        }
        if !note.is_empty() {
            ensure!(
                self.ids.insert(format!("note:{date}")),
                "Keep one note per day"
            );
            out.daily_notes.push(ParsedNote {
                external_id: date.clone(),
                date,
                note: note.into(),
            });
        }
        Ok(false)
    }

    fn food(&mut self, out: &mut ParsedImport, row: &Row, date: String) -> Result<bool> {
        let total = row.columns.fields.contains_key("dailykcal");
        ensure!(
            !self
                .days
                .insert(date.clone(), total)
                .is_some_and(|previous| total || previous),
            "Keep one total per day and omit totals for days with food rows"
        );
        let (mut name, meal) = if total {
            ensure!(!row.get("dailykcal").is_empty(), "Missing daily calories");
            ("Daily summary".to_string(), "Daily total".to_string())
        } else {
            let text = |field| match out.source {
                Csv => crate::food::from_csv_text(row.get(field)),
                _ => row.get(field),
            };
            let name = text("food");
            ensure!(!name.is_empty(), "Missing food name");
            let meal = match text("meal") {
                "" => "Imported",
                "breakfast" => "Breakfast",
                "lunch" => "Lunch",
                "dinner" => "Dinner",
                "snack" | "snacks" => "Snacks",
                other => other,
            };
            (name.to_string(), meal.to_string())
        };
        let brand = row.get("brand");
        if !brand.is_empty() {
            name = format!("{name} ({brand})");
        }
        let (mut serving_description, grams) = row.portion()?;
        // One food per composition. Preserve each weighed portion on the entry.
        let scale = if let Some(g) = grams {
            GRAMS.check(g)?;
            serving_description = "100 g".into();
            if out.source == OpenNutriTracker {
                1.0
            } else {
                100.0 / g
            }
        } else if out.source == OpenNutriTracker {
            number(row.get("amount"), "amount")? / 100.0
        } else {
            1.0
        };
        let legacy = out.source == OpenNutriTracker
            && row.get("mealsource") == "off"
            && row.optional("mealdataversion")?.unwrap_or(0.0) < 1.0;
        let mut nutrients = BTreeMap::new();
        for &(i, nid, unit, fix) in &row.columns.nutrients {
            let raw = &row.data[i];
            if raw.is_empty() {
                continue;
            }
            let mut amount =
                number(raw, "nutrient column")? * scale * unit * if legacy { fix } else { 1.0 };
            if grams.is_some() {
                amount = nine_digits(amount);
            }
            ensure!(amount.is_finite(), "Nutrient amount out of range");
            nutrients.insert(nid.into(), amount);
        }
        ensure!(
            out.source != Csv || !nutrients.is_empty(),
            "No recognized nutrient amounts for this portion. Check units and missing values."
        );
        let key = serde_json::to_string(&(&name, &serving_description, &nutrients))?;
        let index = self.foods.len();
        let food = self.foods.entry(key).or_insert_with(|| ParsedCustomFood {
            external_id: format!("snapshot:{index}"),
            name,
            serving_description,
            comments: None,
            category: None,
            nutrients,
        });
        let food_external_id = food.external_id.clone();
        let meal_key = serde_json::to_string(&(&date, &meal))?;
        if self.ids.insert(meal_key.clone()) {
            out.daily_meals.push(ParsedDailyMeal {
                external_id: meal_key,
                date: date.clone(),
                meal_name: meal.clone(),
            });
        }
        out.diary_entries.push(ParsedDiaryEntry {
            external_id: self.entry(row, "food", out.diary_entries.len())?,
            date,
            meal,
            food_external_id,
            qty: 1.0,
            gram_weight: grams.unwrap_or(100.0),
            logged_at: row.logged_at(),
        });
        Ok(grams.is_none())
    }
}
