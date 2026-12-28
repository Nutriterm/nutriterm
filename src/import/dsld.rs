use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek};
use std::path::Path;
use std::time::Duration;

use anyhow::{anyhow, ensure, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::de::{Deserializer, Error, SeqAccess, Visitor};
use serde_json::Value;
use zip::ZipArchive;

use super::{begin_import, build_dedup_index, rebuild_fts};
use crate::food::LABEL_SERVING;
use crate::nutrition::*;
use crate::open_files::Locked;

/// The whole database, with one JSON file for each label.
const LABELS_URL: &str = "https://api.ods.od.nih.gov/dsld/s3/data/DSLD-full-database-JSON.zip";
/// In 2026 the file had 584 MB and its largest label 151 KB.
const MAX_DOWNLOAD: u64 = 2_000_000_000;
const MAX_LABEL: u64 = 4_000_000;

/// Map a DSLD row to a USDA nutrient ID. NIH's `ingredientGroup` often adds
/// the form, as in "Vitamin B9 (Folate)" or "Protein (unspecified)". The name
/// is the row's own, as printed on the label.
fn nutrient_id(group: &str, name: &str) -> Option<i64> {
    let (group, name) = (group.to_lowercase(), name.to_lowercase());
    let (base, form) = match group.trim().split_once(" (") {
        Some((base, form)) => (base.trim(), Some(form.trim_end_matches(')'))),
        None => (group.trim(), None),
    };
    let says = |words: &[&str]| words.iter().any(|word| name.contains(word));

    let id = match base {
        // Energy, and the header row that some labels print it on
        "calories" if !says(&["from", "fat"]) => ENERGY_KCAL,
        "header" => match name.trim() {
            "calories" | "total calories" | "energy" => ENERGY_KCAL,
            _ => return None,
        },
        // Fat-soluble vitamins
        "vitamin a" => VITAMIN_A,
        "vitamin c" => VITAMIN_C,
        "vitamin d" => VITAMIN_D,
        "vitamin e" => VITAMIN_E,
        "vitamin k" => VITAMIN_K,
        // B vitamins
        "thiamin" | "thiamine" | "vitamin b-1" | "vitamin b1" => THIAMIN,
        "riboflavin" | "vitamin b-2" | "vitamin b2" => RIBOFLAVIN,
        "niacin" | "vitamin b-3" | "vitamin b3" | "niacinamide" => NIACIN,
        "vitamin b-6" | "vitamin b6" | "pyridoxine" => VITAMIN_B6,
        "vitamin b9" if form == Some("folic acid") => FOLIC_ACID,
        "folate" | "vitamin b-9" | "vitamin b9" => TOTAL_FOLATE,
        "folic acid" => FOLIC_ACID,
        "vitamin b-12" | "vitamin b12" | "cobalamin" | "cyanocobalamin" => VITAMIN_B12,
        "biotin" | "vitamin b-7" | "vitamin b7" | "vitamin h" => 1176,
        "pantothenic acid" | "vitamin b-5" | "vitamin b5" => PANTOTHENIC_ACID,
        "choline" => 1180,
        // Minerals
        "calcium" => CALCIUM,
        "iron" => IRON,
        "phosphorus" => PHOSPHORUS,
        "iodine" => IODINE,
        "magnesium" => MAGNESIUM,
        "zinc" => ZINC,
        "selenium" => SELENIUM,
        "copper" => COPPER,
        "manganese" => MANGANESE,
        "chromium" => 1096,
        "molybdenum" => 1102,
        "sodium" => SODIUM,
        "potassium" => POTASSIUM,
        "chloride" => 1088,
        // Macros
        "protein" => PROTEIN,
        "total fat" | "fat" => TOTAL_FAT,
        "saturated fat" => SATURATED_FAT,
        "trans fat" => TRANS_FAT,
        "monounsaturated fat" => MONOUNSATURATED_FAT,
        "polyunsaturated fat" => POLYUNSATURATED_FAT,
        "cholesterol" => CHOLESTEROL,
        // NIH files some total sugars under carbohydrate.
        "total carbohydrate" | "carbohydrate" | "total sugars" | "sugars" | "sugar"
            if says(&["sugar"]) =>
        {
            if says(&["added"]) {
                return None;
            }
            SUGAR
        }
        "total carbohydrate" | "carbohydrate" if !says(&["other", "net "]) => CARBOHYDRATE,
        // Soluble and insoluble fiber are parts of the total.
        "dietary fiber" | "fiber" if !says(&["solu"]) => FIBER,
        _ => return None,
    };

    // A compound weighs more than the vitamin in it, and only alpha-tocopherol
    // counts as vitamin E. Those rows carry the compound's name.
    let vitamin = says(&[
        "vit",
        "thiamin",
        "riboflavin",
        "niacin",
        "pantothen",
        "pyridoxine",
        "biotin",
        "fol",
        "cobalamin",
    ]);
    let compound = says(&[
        "calcium",
        "phosphate",
        "hydrochloride",
        "hcl",
        "palmitate",
        "gamma",
        "mixed",
        "isomers",
        "tocotri",
    ]);
    let plain = !base.starts_with("vitamin") || matches!(form, None | Some("unspecified"));
    (plain || vitamin && !compound).then_some(id)
}

/// Label rows, then the parts printed under them. Fiber and sugars stand under
/// carbohydrate, for example. A nutrient's own row comes before a part of
/// another row, and parts of a blend stay out.
fn label_rows(label: &Value) -> Vec<&Value> {
    let mut rows: Vec<_> = label["ingredientRows"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    let mut next = 0;
    while let Some(&row) = rows.get(next) {
        next += 1;
        let group = row["ingredientGroup"].as_str().unwrap_or("").to_lowercase();
        let base = group.split(" (").next().unwrap_or("").trim();
        if matches!(
            base.strip_prefix("total ").unwrap_or(base),
            "calories" | "header" | "cholesterol" | "fat" | "carbohydrate"
        ) {
            rows.extend(row["nestedRows"].as_array().into_iter().flatten());
        }
    }
    rows
}

/// A missing conversion is local to this nutrient. Invalid numeric data
/// still fails the transaction, as do catalog read and write errors.
fn convert_quantity(
    amount: f64,
    unit: &str,
    nutrient_id: i64,
    target: &str,
) -> Result<Option<f64>> {
    fn micrograms(unit: &str) -> Option<f64> {
        match unit.trim().to_lowercase().as_str() {
            "g" | "gram" | "grams" | "gram(s)" => Some(1_000_000.0),
            "mg" | "milligram" | "milligrams" | "milligram(s)" => Some(1_000.0),
            "mcg" | "ug" | "µg" | "μg" | "microgram" | "micrograms" | "microgram(s)" => Some(1.0),
            _ => None,
        }
    }
    let factor = match (unit, nutrient_id) {
        ("calorie(s)" | "{calories}" | "calories" | "cal" | "kcal" | "kcal(s)", ENERGY_KCAL) => 1.0,
        ("iu", VITAMIN_A) => 0.3,   // mcg RAE
        ("iu", VITAMIN_D) => 0.025, // mcg
        ("iu", VITAMIN_E) => 0.67,  // mg AT
        ("mcg rae", VITAMIN_A) => 1.0,
        ("mg ne", NIACIN) => 1.0,
        ("mg at" | "mg alpha-te" | "mg {alpha}-te", VITAMIN_E) => 1.0,
        _ => {
            let (Some(from), Some(to)) = (micrograms(unit), micrograms(target)) else {
                return Ok(None);
            };
            from / to
        }
    };
    let converted = amount * factor;
    anyhow::ensure!(
        converted.is_finite() && converted >= 0.0,
        "Invalid nutrient amount"
    );
    Ok(Some(converted))
}

/// The label files in the ZIP, by DSLD ID. Only the first of several labels
/// with the same name is added, so every device has to read them in this order.
fn label_files<R: Read + Seek>(archive: &ZipArchive<R>) -> Result<Vec<(u64, usize)>> {
    let mut files: Vec<_> = (0..archive.len())
        .filter_map(|index| {
            let name = archive.name_for_index(index)?.ok()?;
            let id = name.rsplit('/').next()?.strip_suffix(".json")?;
            Some((id.parse().ok()?, index))
        })
        .collect();
    ensure!(
        !files.is_empty(),
        "This ZIP has no NIH supplement labels. Use DSLD-full-database-JSON.zip."
    );
    files.sort_unstable();
    Ok(files)
}

fn read_label<R: Read + Seek>(archive: &mut ZipArchive<R>, index: usize) -> Result<Value> {
    let mut text = Vec::new();
    archive
        .by_index(index)?
        .take(MAX_LABEL + 1)
        .read_to_end(&mut text)?;
    ensure!(text.len() as u64 <= MAX_LABEL, "The label is too large");
    Ok(serde_json::from_slice(&text)?)
}

fn read_zip(file: impl Read + Seek, add: &mut dyn FnMut(Value) -> Result<()>) -> Result<()> {
    let mut archive = ZipArchive::new(file).context("Failed to open zip archive")?;
    for (id, index) in label_files(&archive)? {
        let label = read_label(&mut archive, index)
            .with_context(|| format!("Failed to read NIH label {id}"))?;
        add(label)?;
    }
    Ok(())
}

/// Reads an array one label at a time, because all of them take gigabytes.
struct Labels<'a>(&'a mut dyn FnMut(Value) -> Result<()>);

impl<'de> Visitor<'de> for Labels<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("an array of labels")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut labels: A) -> Result<(), A::Error> {
        while let Some(label) = labels.next_element()? {
            (self.0)(label).map_err(|e| A::Error::custom(format!("{e:#}")))?;
        }
        Ok(())
    }
}

fn read_json(file: impl Read, add: &mut dyn FnMut(Value) -> Result<()>) -> Result<()> {
    let mut json = serde_json::Deserializer::from_reader(file);
    json.deserialize_seq(Labels(add))
        .and_then(|()| json.end())
        .map_err(|e| anyhow!("Failed to read DSLD labels: {e}"))
}

pub struct ImportReport {
    pub imported: u64,
    pub skipped_labels: u64,
    pub skipped_nutrients: u64,
}

/// Labels installed by an earlier version have no serving. The newest one
/// tells for all.
pub(crate) const LACKS_SERVINGS: &str = "EXISTS (
    SELECT 1 FROM foods WHERE id = (
        SELECT max(id) FROM foods
        WHERE source_id = (SELECT id FROM food_sources WHERE code = 'dsld'))
      AND NOT EXISTS (SELECT 1 FROM food_portions WHERE food_id = foods.id))";

/// The amounts on a label are for one serving, and few labels say what it
/// weighs. Amounts are stored per 100 g, so a serving counts as 100 g.
pub(crate) fn add_servings(conn: &Connection) -> Result<()> {
    conn.execute(
        "INSERT INTO food_portions (food_id, amount, unit, gram_weight, description)
         SELECT id, 1, ?1, 100, '1 serving' FROM foods
         WHERE source_id = (SELECT id FROM food_sources WHERE code = 'dsld')
           AND NOT EXISTS (SELECT 1 FROM food_portions WHERE food_id = foods.id)
         ORDER BY id",
        [LABEL_SERVING],
    )?;
    Ok(())
}

/// Import DSLD supplements from the NIH's ZIP or from a JSON array of labels.
pub fn import_from_file(conn: &Connection, path: &Path) -> Result<ImportReport> {
    eprintln!("Importing DSLD supplements from {}...", path.display());

    let mut file = BufReader::new(File::open(path).context("Failed to open DSLD file")?);
    let zip = file.fill_buf()?.starts_with(b"PK");

    let tx = begin_import(conn)?;

    // Register source
    let now = chrono::Local::now().to_rfc3339();
    tx.execute(
        "INSERT OR IGNORE INTO food_sources (code, name, version, imported_at) VALUES (?1, ?2, ?3, ?4)",
        params!["dsld", "NIH DSLD Supplements", "2024-units-v2", now],
    )?;
    let (source_id, version): (i64, String) = tx.query_row(
        "SELECT id, version FROM food_sources WHERE code = 'dsld'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if version == "2024" {
        eprintln!("Earlier DSLD imports may have incorrect nutrient units. Compare each original label before using a previously imported supplement. Existing values have been preserved.");
    }

    let mut dedup = build_dedup_index(&tx)?;
    // Sync finds a food by its label ID, so a renamed label must not be
    // added a second time.
    let mut known: HashSet<i64> = tx
        .prepare("SELECT CAST(source_food_id AS INTEGER) FROM foods WHERE source_id = ?1 AND source_food_id IS NOT NULL")?
        .query_map([source_id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;

    let mut food_stmt = tx.prepare(
        "INSERT INTO foods (description, brand, is_custom, is_recipe, source_id, source_food_id)
         VALUES (?1, ?2, 0, 0, ?3, ?4)",
    )?;
    let mut nutrient_stmt = tx.prepare(
        "INSERT OR IGNORE INTO food_nutrients (food_id, nutrient_id, amount) VALUES (?1, ?2, ?3)",
    )?;

    let mut count: u64 = 0;
    let mut skipped: u64 = 0;
    let mut skipped_nutrients = 0;

    let mut units = tx.prepare("SELECT unit FROM nutrients WHERE id = ?1")?;
    let mut add = |label: Value| -> Result<()> {
        let name = label["fullName"].as_str().unwrap_or("").trim();
        let (Some(dsld_id), false) = (label["id"].as_i64(), name.is_empty()) else {
            skipped += 1;
            return Ok(());
        };

        let brand = label["brandName"]
            .as_str()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty());

        // Build description, including brand if not already in the name
        let description = if let Some(b) = brand {
            if name.to_lowercase().contains(&b.to_lowercase()) {
                name.to_string()
            } else {
                format!("{} ({})", name, b)
            }
        } else {
            name.to_string()
        };

        // Dedup check
        let key = (
            description.to_lowercase(),
            brand.unwrap_or("").to_lowercase(),
        );
        if known.contains(&dsld_id) || dedup.contains_key(&key) {
            skipped += 1;
            return Ok(());
        }

        // Parse ingredient rows and map to USDA nutrient IDs
        let mut nutrients: Vec<(i64, f64)> = Vec::new();

        for row in label_rows(&label) {
            let group = row["ingredientGroup"].as_str().unwrap_or("");
            let Some(id) = nutrient_id(group, row["name"].as_str().unwrap_or(group)) else {
                continue;
            };
            let qty = &row["quantity"][0];
            let Some(amount) = qty["quantity"].as_f64() else {
                skipped_nutrients += 1;
                continue;
            };
            let unit = qty["unit"].as_str().unwrap_or("").trim().to_lowercase();
            // DFE has its own catalog ID. Never fall back to total folate
            // or folic acid when that ID is unavailable.
            let (id, unit) = match (id, unit.as_str()) {
                (TOTAL_FOLATE | FOLIC_ACID, "mcg dfe" | "ug dfe" | "µg dfe" | "μg dfe") => {
                    (FOLATE, "mcg")
                }
                other => other,
            };
            let target: Option<String> = units.query_row([id], |r| r.get(0)).optional()?;
            let Some(target) = target else {
                skipped_nutrients += 1;
                continue;
            };
            let converted = convert_quantity(amount, unit, id, &target)
                .with_context(|| format!("{} label {dsld_id}, {group}", path.display()))?;
            if let Some(value) = converted {
                nutrients.push((id, value));
            } else {
                skipped_nutrients += 1;
            }
        }

        // Skip products with no nutrients we can map
        if nutrients.is_empty() {
            skipped += 1;
            return Ok(());
        }

        // Insert the food
        food_stmt.execute(params![description, brand, source_id, dsld_id.to_string()])?;
        let food_id = tx.last_insert_rowid();
        dedup.insert(key, food_id);
        known.insert(dsld_id);

        // Insert mapped nutrients
        for (nutrient_id, amount) in &nutrients {
            nutrient_stmt.execute(params![food_id, nutrient_id, amount])?;
        }

        count += 1;
        if count.is_multiple_of(5000) {
            eprint!(
                "\r  Imported {} supplements ({} skipped)...",
                count, skipped
            );
        }
        Ok(())
    };
    if zip {
        read_zip(file, &mut add)?;
    } else {
        read_json(file, &mut add)?;
    }
    ensure!(
        !known.is_empty(),
        "No supplements found in {}",
        path.display()
    );

    drop(food_stmt);
    drop(nutrient_stmt);
    drop(units);
    add_servings(&tx)?;
    rebuild_fts(&tx)?;
    tx.commit()?;

    Ok(ImportReport {
        imported: count,
        skipped_labels: skipped,
        skipped_nutrients,
    })
}

/// Download the NIH's labels and import them.
pub fn download_and_import(conn: &Connection) -> Result<ImportReport> {
    let cache_dir = dirs::cache_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
        .join("nutriterm");
    let old = cache_dir.join("dsld_labels.json");
    if old.exists() {
        eprintln!(
            "{} comes from an earlier version, may be incomplete and is no longer used. You can delete it.",
            old.display()
        );
    }
    install(conn, LABELS_URL, &cache_dir)
}

fn install(conn: &Connection, url: &str, dir: &Path) -> Result<ImportReport> {
    fs::create_dir_all(dir)?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("dsld.lock"))?;
    let _lock =
        Locked::new(lock).context("The NIH supplement labels are already being installed.")?;

    let path = dir.join("dsld_labels.zip");
    if path.exists() {
        eprintln!("Using the labels downloaded earlier.");
    } else {
        download(url, &path).map_err(|e| {
            eprintln!();
            anyhow!("Failed to download the NIH supplement labels: {e:#}")
        })?;
    }

    let report = import_from_file(conn, &path);
    // Keep the file only if the diary couldn't be written, on a full disk
    // say. The next download then replaces a damaged file or an older one.
    if !matches!(&report, Err(e) if e.is::<rusqlite::Error>()) {
        let _ = fs::remove_file(&path);
    }
    report
}

/// The file gets its name only once it is complete. After an interruption the
/// next download starts again.
fn download(url: &str, path: &Path) -> Result<()> {
    eprintln!("Downloading NIH DSLD supplement labels (~584 MB)...");

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_recv_body(Some(Duration::from_secs(3600)))
        .build()
        .into();
    let response = agent
        .get(url)
        .header("Accept-Encoding", "identity")
        .call()?;
    let size = response
        .body()
        .content_length()
        .filter(|size| *size <= MAX_DOWNLOAD)
        .context("Unexpected file size")?;
    let mut input = response.into_body().into_reader();

    let part = tempfile::TempPath::try_from_path(path.with_extension("part"))?;
    let mut output = File::create(&part)?;
    let mut done = 0;
    while done < size {
        let read = io::copy(&mut input.by_ref().take(10_000_000), &mut output)?;
        ensure!(read > 0, "The connection closed early");
        done += read;
        eprint!("\r  {} of {} MB", done / 1_000_000, size / 1_000_000);
    }
    eprintln!();
    output.sync_all()?;
    drop(output);

    label_files(&ZipArchive::new(BufReader::new(File::open(&part)?))?)?;
    part.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use std::net::TcpListener;

    fn labels(files: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn one_label() -> Vec<u8> {
        labels(&[(
            "DSLD/7.json",
            r#"{"id":7,"fullName":"Zinc","ingredientRows":[
                {"ingredientGroup":"Zinc","quantity":[{"quantity":15,"unit":"mg"}]}]}"#,
        )])
    }

    /// Answers each request with a stated length and these bytes, then hangs up.
    fn serve(answers: Vec<(usize, Vec<u8>)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/labels.zip", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for (length, body) in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = BufReader::new(&stream).lines();
                while request.next().is_some_and(|line| line.unwrap() != "") {}
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {length}\r\n\r\n"
                )
                .unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        url
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn an_incomplete_or_damaged_download_is_dropped_and_the_next_one_works() -> Result<()> {
        let whole = one_label();
        let size = whole.len();
        let mut damaged = whole.clone();
        // Inside the only label, after its file header and name.
        damaged[60] ^= 0xff;
        let url = serve(vec![
            (size, whole[..size / 2].to_vec()),
            (size / 2, whole[..size / 2].to_vec()),
            (size, damaged),
            (5, b"Sorry".to_vec()),
            (MAX_DOWNLOAD as usize + 1, Vec::new()),
            (size, whole),
        ]);
        let db = crate::db::Database::open_in_memory()?;
        crate::import::bundled::ensure_nutrient_definitions(db.conn())?;
        let dir = tempfile::tempdir()?;
        // What a stopped program leaves behind.
        fs::write(dir.path().join("dsld_labels.part"), b"PK")?;
        for case in ["cut off", "short", "damaged", "not a ZIP", "too large"] {
            assert!(install(db.conn(), &url, dir.path()).is_err(), "{case}");
            assert_eq!(files(dir.path()), ["dsld.lock"], "{case}");
            assert!(!db.has_source("dsld"), "{case}");
        }
        assert_eq!(install(db.conn(), &url, dir.path())?.imported, 1);
        assert_eq!(files(dir.path()), ["dsld.lock"]);
        Ok(())
    }

    #[test]
    fn a_good_download_is_used_again_when_the_diary_could_not_be_written() -> Result<()> {
        let whole = one_label();
        let url = serve(vec![(whole.len(), whole)]);
        let db = crate::db::Database::open_in_memory()?;
        crate::import::bundled::ensure_nutrient_definitions(db.conn())?;
        let dir = tempfile::tempdir()?;
        db.conn().pragma_update(None, "query_only", true)?;
        assert!(install(db.conn(), &url, dir.path()).is_err());
        assert_eq!(files(dir.path()), ["dsld.lock", "dsld_labels.zip"]);
        db.conn().pragma_update(None, "query_only", false)?;
        // The server has nothing more to say.
        assert_eq!(install(db.conn(), &url, dir.path())?.imported, 1);
        Ok(())
    }

    #[test]
    fn only_one_program_downloads_at_a_time() -> Result<()> {
        let db = crate::db::Database::open_in_memory()?;
        let dir = tempfile::tempdir()?;
        let _other = Locked::new(File::create(dir.path().join("dsld.lock"))?)?;
        let error = install(db.conn(), "http://127.0.0.1:9", dir.path())
            .err()
            .context("Expected an error")?;
        assert!(error.to_string().contains("already being installed"));
        Ok(())
    }

    /// The rows of a protein powder as NIH writes them.
    #[test]
    fn a_label_keeps_its_calories_macros_and_named_vitamins() -> Result<()> {
        let row = |group: &str, name: &str, amount: f64, unit: &str, parts: Value| {
            serde_json::json!({"ingredientGroup": group, "name": name, "nestedRows": parts,
                "quantity": [{"quantity": amount, "unit": unit}]})
        };
        let none = Value::Null;
        let label = serde_json::json!([{"id": 1, "fullName": "Whey", "ingredientRows": [
            row("Calories", "Calories", 130.0, "Calorie(s)",
                serde_json::json!([row("Calories", "Calories from Fat", 20.0, "Calorie(s)", none.clone())])),
            row("Fat (unspecified)", "Total Fat", 2.0, "Gram(s)", serde_json::json!([
                row("Saturated Fat", "Saturated Fat", 1.0, "Gram(s)", none.clone()),
                row("Trans Fat", "Trans Fat", 0.0, "Gram(s)", none.clone())])),
            row("Carbohydrate", "Total Carbohydrates", 5.0, "Gram(s)", serde_json::json!([
                row("Calcium", "Calcium", 0.15, "mg", none.clone()),
                row("Fiber (unspecified)", "Soluble Fiber", 1.0, "Gram(s)", none.clone()),
                row("Fiber (unspecified)", "Dietary Fiber", 3.0, "Gram(s)", none.clone()),
                row("Sugar", "Added Sugars", 0.5, "Gram(s)", none.clone()),
                row("Carbohydrate (unspecified)", "Total Sugars", 1.5, "Gram(s)", none.clone())])),
            row("Calcium", "Calcium", 300.0, "mg", none.clone()),
            row("Protein (unspecified)", "Protein", 24.0, "Gram(s)", none.clone()),
            row("Pantothenic Acid (Vitamin B5)", "Pantothenic Acid", 5.0, "mg", none.clone()),
            row("Vitamin B9 (Folate)", "Folate", 400.0, "mcg DFE", none.clone()),
            row("Vitamin B3 (Niacinamide)", "Niacin", 16.0, "mg NE", none.clone()),
            row("Vitamin E (gamma tocopherol)", "d-Gamma Tocopherol", 90.0, "mg", none.clone()),
            row("Vitamin C (calcium ascorbate)", "Calcium Ascorbate", 500.0, "mg", none.clone()),
            row("Blend", "Mineral Blend", 900.0, "mg",
                serde_json::json!([row("Zinc", "Zinc", 7.0, "mg", none.clone())])),
        ]}, {"id": 2, "fullName": "Gummies", "ingredientRows": [
            row("Header", "Energy", 84.0, "kJ", none.clone()),
            row("Header", "Energy", 20.0, "kcal", none.clone()),
        ]}]);
        let db = crate::db::Database::open_in_memory()?;
        crate::import::bundled::ensure_nutrient_definitions(db.conn())?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("labels.json");
        fs::write(&path, label.to_string())?;
        assert_eq!(import_from_file(db.conn(), &path)?.imported, 2);
        let read = |id: &str| -> Result<Vec<(i64, f64)>> {
            Ok(db
                .conn()
                .prepare(
                    "SELECT nutrient_id, amount FROM food_nutrients JOIN foods ON id = food_id
                     WHERE source_food_id = ?1 ORDER BY nutrient_id",
                )?
                .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?)
        };
        let mut expected = vec![
            (ENERGY_KCAL, 130.0),
            (TOTAL_FAT, 2.0),
            (SATURATED_FAT, 1.0),
            (TRANS_FAT, 0.0),
            (CARBOHYDRATE, 5.0),
            (FIBER, 3.0),
            (SUGAR, 1.5),
            (PROTEIN, 24.0),
            (CALCIUM, 300.0),
            (PANTOTHENIC_ACID, 5.0),
            (FOLATE, 400.0),
            (NIACIN, 16.0),
        ];
        expected.sort_by_key(|(id, _)| *id);
        assert_eq!(read("1")?, expected);
        assert_eq!(read("2")?, [(ENERGY_KCAL, 20.0)]);
        Ok(())
    }

    /// The amounts on a label are for one serving, not for 100 g.
    #[test]
    fn a_serving_has_the_amounts_on_its_label() -> Result<()> {
        let db = crate::db::Database::open_in_memory()?;
        crate::import::bundled::ensure_nutrient_definitions(db.conn())?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("labels.zip");
        fs::write(&path, one_label())?;
        import_from_file(db.conn(), &path)?;
        import_from_file(db.conn(), &path)?;
        let food = db.search_foods("zinc", 5)[0].0;
        let portions = db.get_food_portions(food)?;
        assert_eq!(portions.len(), 1);
        assert_eq!(portions[0].description.as_deref(), Some("1 serving"));
        let day = "2031-05-01".parse()?;
        let grams = 2.0 * portions[0].gram_weight;
        db.add_diary_entry(day, "Lunch", food, 2.0, Some("1 serving"), grams)?;
        assert_eq!(db.daily_nutrient_totals(day)?[0].amount, 30.0);
        Ok(())
    }

    /// Catalogs from before the serving was saved with each label.
    #[test]
    fn labels_installed_earlier_get_their_serving_when_the_diary_opens() -> Result<()> {
        use crate::db::Database;
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join("diary");
        let path = temp.path().join("labels.zip");
        fs::write(&path, one_label())?;
        let day = "2031-05-01".parse()?;
        let facts = |db: &Database| -> Result<Vec<(i64, i64, f64)>> {
            Ok(db
                .conn()
                .prepare("SELECT food_id, nutrient_id, amount FROM food_nutrients ORDER BY 1, 2")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?)
        };
        for version in [1, 2] {
            let db = Database::open(Some(&dir))?;
            crate::import::bundled::ensure_nutrient_definitions(db.conn())?;
            import_from_file(db.conn(), &path)?;
            let food = db.search_foods("zinc", 5)[0].0;
            // By weight, as the pickers offered it.
            db.add_diary_entry(day, "Lunch", food, 1.0, Some("100g"), 100.0)?;
            db.add_diary_entry(day, "Dinner", food, 5.0, Some("g"), 5.0)?;
            db.conn().execute_batch(&format!(
                "DELETE FROM food_portions; UPDATE schema_version SET version = {version};"
            ))?;
            let (before, total) = (facts(&db)?, db.daily_nutrient_totals(day)?[0].amount);
            drop(db);

            if version == 1 {
                Database::upgrade_diary(&dir)?;
            }
            let db = Database::open(Some(&dir))?;
            let portions = db.get_food_portions(food)?;
            assert_eq!(portions.len(), 1);
            assert_eq!(portions[0].description.as_deref(), Some("1 serving"));
            assert_eq!(facts(&db)?, before);
            assert_eq!(db.daily_nutrient_totals(day)?[0].amount, total);
            let shown: Vec<_> = db
                .get_diary_entries(day)?
                .into_iter()
                .map(|e| (e.serving_qty, e.serving_unit, e.gram_weight))
                .collect();
            let serving = Some("1 serving".to_owned());
            assert_eq!(shown, [(1.0, serving.clone(), 100.0), (0.05, serving, 5.0)]);
            // What is saved and synced stays as it was.
            let saved: String = db.conn().query_row(
                "SELECT group_concat(serving_qty || ' ' || serving_unit) FROM diary_entries",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(saved, "1.0 100g,5.0 g");

            // The next start finds nothing to do, so it doesn't wait for a save.
            let _saving = db.write_transaction()?;
            let started = std::time::Instant::now();
            Database::open(Some(&dir))?;
            assert!(
                started.elapsed().as_secs() < 5,
                "waited for another program"
            );
            drop(_saving);
            drop(db);
            fs::remove_dir_all(&dir)?;
        }
        Ok(())
    }

    #[test]
    fn an_oversized_label_is_refused() -> Result<()> {
        let text = " ".repeat(MAX_LABEL as usize) + "{}";
        let mut archive = ZipArchive::new(Cursor::new(labels(&[("1.json", &text)])))?;
        assert!(read_label(&mut archive, 0).is_err());
        Ok(())
    }
}
