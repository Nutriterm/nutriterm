//! Import food-entry exports, never treat their database IDs as portable.
//! A serving snapshot has just the four reported values. Blanks stay unknown.
use super::*;
use rusqlite::{params, Transaction, TransactionBehavior};
use std::collections::{HashMap, HashSet};
use std::io::Read;

const FIELDS: [&str; 8] = [
    "date", "meal", "food", "grams", "calories", "protein", "carbs", "fat",
];
const TUI_FIELDS: [&str; 10] = [
    "date",
    "meal",
    "food",
    "serving_qty",
    "serving_unit",
    "grams",
    "calories_kcal",
    "protein_g",
    "carbs_g",
    "fat_g",
];

pub(super) struct Row {
    day: NaiveDate,
    meal: String,
    food: String,
    /// Supplements are counted in servings and have no weight.
    grams: Option<f64>,
    values: [Option<f64>; 4],
    csv: bool,
}

impl Row {
    fn weight(&self) -> f64 {
        self.grams.unwrap_or(100.)
    }
}

fn label(text: &str, csv: bool) -> Result<String> {
    let text = if csv { food::from_csv_text(text) } else { text };
    ensure!(
        !text.trim().is_empty() && text.len() <= 1024 && !text.chars().any(char::is_control),
        "Invalid meal or food name."
    );
    Ok(text.to_owned())
}

fn row(data: &Value, csv: bool) -> Result<Row> {
    let text = |key: &str| data[key].as_str().context("Expected text.");
    let day = date(&data["date"])?;
    ensure!(
        day.to_string() == text("date")? && text("date")?.len() == 10,
        "Invalid date."
    );
    let number = |key: &str| -> Result<f64> {
        let n = if csv {
            text(key)?.parse()?
        } else {
            data[key].as_f64().context("Expected a number.")?
        };
        ensure!((0.0..=1e9).contains(&n), "Invalid amount.");
        Ok(n)
    };
    let blank = |raw: &Value| raw.is_null() || (csv && raw == "");
    let raw = data.get("grams").context("Missing weight field.")?;
    let grams = (!blank(raw)).then(|| number("grams")).transpose()?;
    ensure!(grams != Some(0.), "Expected a positive weight in grams.");
    let mut values = [None; 4];
    for (slot, field) in values.iter_mut().zip(&FIELDS[4..]) {
        let raw = data.get(*field).context("Missing nutrient field.")?;
        if blank(raw) {
            continue;
        }
        let amount = number(field)?;
        ensure!(
            amount * 100. / grams.unwrap_or(100.) <= 1e9,
            "Invalid nutrient amount."
        );
        *slot = Some(amount);
    }
    Ok(Row {
        day,
        meal: label(text("meal")?, csv)?,
        food: label(text("food")?, csv)?,
        grams,
        values,
        csv,
    })
}

pub(super) fn parse(path: &Path) -> Result<Vec<Row>> {
    ensure!(path.symlink_metadata()?.is_file(), "Choose a regular file.");
    let mut bytes = Vec::new();
    const LIMIT: u64 = 64 * 1024 * 1024;
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= LIMIT as usize,
        "Choose an export up to 64 MB."
    );
    let mut rows = Vec::new();
    let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("csv") {
        let mut reader = csv::Reader::from_reader(bytes.as_slice());
        // The Options menu exports two extra serving columns. Total grams
        // already accounts for quantity, even for older terminal exports.
        let header = reader.headers()?;
        let columns = if header.iter().eq(TUI_FIELDS) {
            [0, 1, 2, 5, 6, 7, 8, 9]
        } else {
            ensure!(
                header.iter().eq(FIELDS),
                "Choose a Nutriterm food-entry CSV."
            );
            [0, 1, 2, 3, 4, 5, 6, 7]
        };
        for (i, rec) in reader.records().enumerate() {
            let rec = rec?;
            let item = Value::Object(
                FIELDS
                    .iter()
                    .zip(columns)
                    .map(|(k, idx)| (k.to_string(), json!(&rec[idx])))
                    .collect(),
            );
            rows.push(
                row(&item, true)
                    .with_context(|| format!("Invalid food entry on CSV row {}.", i + 2))?,
            );
        }
    } else {
        ensure!(
            ext.eq_ignore_ascii_case("json"),
            "Choose a CSV or JSON file."
        );
        let doc: Value =
            serde_json::from_slice(&bytes).context("Unable to read this JSON file.")?;
        ensure!(
            doc["schema_version"] == 1,
            "Unsupported Nutriterm export version."
        );
        let from = date(&doc["from"])?;
        let to = date(&doc["to"])?;
        let entries = doc["entries"]
            .as_array()
            .context("Choose a Nutriterm food-entry JSON file.")?;
        for (i, entry) in entries.iter().enumerate() {
            let value = row(entry, false)
                .with_context(|| format!("Invalid food entry at position {}.", i + 1))?;
            ensure!(
                (from..=to).contains(&value.day),
                "Food outside the export dates."
            );
            rows.push(value);
        }
    }
    ensure!(!rows.is_empty(), "No food entries to import.");
    Ok(rows)
}

// Match an occurrence, not just its name. Two identical entries in a day
// remain two after a round trip. Compare at the source format's precision.
fn signature(grams: Option<f64>, values: [Option<f64>; 4], csv: bool) -> [Option<i64>; 5] {
    let mut out = [None; 5];
    out[0] = grams.map(|grams| {
        if csv {
            grams.to_bits() as i64
        } else {
            (grams * 10.).round() as i64
        }
    });
    for (i, v) in values.into_iter().enumerate() {
        out[i + 1] = v.map(|n| {
            if csv {
                food::csv_value(Some(n), 1)
                    .replace('.', "")
                    .parse()
                    .unwrap_or(i64::MAX)
            } else {
                (n * if i == 0 { 10. } else { 100. }).round() as i64
            }
        });
    }
    out
}

fn snapshot(db: &Database, row: &Row) -> Result<i64> {
    let conn = db.conn();
    let id = nutriterm::db::next_local_food_id(conn);
    // An exported serving tells us when it was eaten, not when its food was made.
    conn.execute(
        "INSERT INTO foods (id,description,is_custom,created_at) VALUES (?1,?2,1,NULL)",
        params![id, row.food],
    )?;
    for (nid, value) in [1008, 1003, 1005, 1004].into_iter().zip(row.values) {
        if let Some(amount) = value {
            conn.execute(
                "INSERT INTO food_nutrients (food_id,nutrient_id,amount) VALUES (?1,?2,?3)",
                params![id, nid, amount * 100. / row.weight()],
            )?;
        }
    }
    let (unit, name) = match row.grams {
        Some(_) => ("serving", "Imported serving"),
        None => (food::LABEL_SERVING, "1 serving"),
    };
    conn.execute(
        "INSERT INTO food_portions (food_id,amount,unit,gram_weight,description) VALUES (?1,1,?2,?3,?4)",
        params![id, unit, row.weight(), name])?;
    conn.execute(
        "INSERT INTO foods_fts(rowid,description,brand) VALUES (?1,?2,'')",
        params![id, row.food],
    )?;
    Ok(id)
}

pub(super) fn apply(
    db: &Database,
    rows: &[Row],
    mode: ImportMode,
    expected: Option<&Value>,
) -> Result<Value> {
    let tx = Transaction::new_unchecked(db.conn(), TransactionBehavior::Immediate)?;
    let mut existing = HashMap::new();
    let csv = rows.first().context("Select an export.")?.csv;
    if mode == ImportMode::Skip {
        for e in db.all_diary_entries()? {
            let key = signature(e.grams(), [e.calories, e.protein, e.carbs, e.fat], csv);
            *existing
                .entry((e.date, e.meal, e.food_name, key))
                .or_insert(0usize) += 1;
        }
    }
    let mut meals = HashSet::new();
    let mut foods = HashMap::new();
    let mut added = 0usize;
    let now = chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    for r in rows {
        // Older exports gave the 100 g that stand for a serving without a weight.
        let there = [r.grams, None].into_iter().any(|grams| {
            let key = signature(grams, r.values, csv);
            let count = existing.get_mut(&(r.day, r.meal.clone(), r.food.clone(), key));
            count
                .filter(|count| **count > 0)
                .map(|count| *count -= 1)
                .is_some()
        });
        if there {
            continue;
        }
        if meals.insert((r.day, &r.meal)) {
            db.add_daily_meal(r.day, &r.meal)?;
        }
        let food_key = (
            &r.food,
            r.grams.map(f64::to_bits),
            r.values.map(|v| v.map(f64::to_bits)),
        );
        let id = match foods.get(&food_key) {
            Some(&id) => id,
            None => {
                let id = snapshot(db, r)?;
                foods.insert(food_key, id);
                id
            }
        };
        let entry = db.add_diary_entry(r.day, &r.meal, id, 1., Some("serving"), r.weight())?;
        // As in import_csv, date-only exports use UTC midnight. A planned
        // meal cannot have been logged later than the import itself.
        tx.prepare_cached(
            "UPDATE diary_entries SET created_at=min(date || 'T00:00:00.000Z', ?1) WHERE id=?2",
        )?
        .execute(params![now, entry])?;
        added += 1;
    }
    let result = json!({"source":"nutriterm","mode":if mode==ImportMode::Skip {"skip"} else {"append"},
        "counts":{"diary_entries":added,"custom_foods":foods.len()},"skipped":rows.len()-added});
    if let Some(preview) = expected {
        ensure!(
            preview == &result,
            "Your diary changed. Preview the export again."
        );
        tx.commit()?;
    }
    Ok(result)
}
