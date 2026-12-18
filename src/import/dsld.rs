use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex,
};

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};

use super::{begin_import, build_dedup_index, rebuild_fts};
use crate::nutrition::{FOLATE, FOLIC_ACID, TOTAL_FOLATE};

const API_BASE: &str = "https://api.ods.od.nih.gov/dsld";
const CONCURRENT_WORKERS: usize = 3;

/// Map DSLD `ingredientGroup` names to USDA nutrient IDs.
fn ingredient_group_to_nutrient_id(group: &str) -> Option<i64> {
    match group.to_lowercase().trim() {
        // Fat-soluble vitamins
        "vitamin a" => Some(1106),
        "vitamin c" => Some(1162),
        "vitamin d" => Some(1114),
        "vitamin e" => Some(1109),
        "vitamin k" => Some(1185),
        // B vitamins
        "thiamin" | "thiamine" | "vitamin b-1" | "vitamin b1" => Some(1165),
        "riboflavin" | "vitamin b-2" | "vitamin b2" => Some(1166),
        "niacin" | "vitamin b-3" | "vitamin b3" | "niacinamide" => Some(1167),
        "vitamin b-6" | "vitamin b6" | "pyridoxine" => Some(1175),
        "folate" | "vitamin b-9" | "vitamin b9" => Some(TOTAL_FOLATE),
        "folic acid" => Some(FOLIC_ACID),
        "vitamin b-12" | "vitamin b12" | "cobalamin" | "cyanocobalamin" => Some(1178),
        "biotin" | "vitamin b-7" | "vitamin b7" | "vitamin h" => Some(1176),
        "pantothenic acid" | "vitamin b-5" | "vitamin b5" => Some(1170),
        "choline" => Some(1180),
        // Minerals
        "calcium" => Some(1087),
        "iron" => Some(1089),
        "phosphorus" => Some(1091),
        "iodine" => Some(1100),
        "magnesium" => Some(1090),
        "zinc" => Some(1095),
        "selenium" => Some(1103),
        "copper" => Some(1098),
        "manganese" => Some(1101),
        "chromium" => Some(1096),
        "molybdenum" => Some(1102),
        "sodium" => Some(1093),
        "potassium" => Some(1092),
        "chloride" => Some(1088),
        // Macros (rare on supplements but possible)
        "protein" => Some(1003),
        "total fat" | "fat" => Some(1004),
        "total carbohydrate" | "carbohydrate" => Some(1005),
        "dietary fiber" | "fiber" => Some(1079),
        "total sugars" | "sugars" => Some(2000),
        "saturated fat" => Some(1258),
        "cholesterol" => Some(1253),
        _ => None,
    }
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
        ("iu", 1106) => 0.3,   // Vitamin A, mcg RAE
        ("iu", 1114) => 0.025, // Vitamin D, mcg
        ("iu", 1109) => 0.67,  // Vitamin E, mg AT
        ("mcg rae", 1106) => 1.0,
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

/// Parse a JSON string into a `serde_json::Value`.
fn parse_json(text: &str) -> Result<serde_json::Value> {
    serde_json::from_str(text).context("Failed to parse JSON response")
}

/// Make an HTTP GET request and return the response body as a string.
fn api_get(url: &str) -> Result<String> {
    let response = ureq::get(url)
        .call()
        .with_context(|| format!("HTTP request failed: {}", url))?;
    let mut body = String::new();
    response
        .into_body()
        .as_reader()
        .read_to_string(&mut body)
        .context("Failed to read HTTP response body")?;
    Ok(body)
}

const SEARCH_TERMS: &[&str] = &[
    "*",
    "vitamin",
    "supplement",
    "mineral",
    "protein",
    "calcium",
    "iron",
    "omega",
    "probiotic",
    "fiber",
    "herb",
    "extract",
    "capsule",
    "tablet",
    "powder",
    "liquid",
    "gummy",
    "organic",
    "natural",
    "blend",
    "complex",
    "formula",
    "daily",
    "health",
    "energy",
    "support",
    "immune",
    "oil",
    "acid",
    "zinc",
    "magnesium",
    "potassium",
    "selenium",
    "collagen",
    "biotin",
    "folate",
    "niacin",
    "riboflavin",
    "thiamin",
    "manganese",
    "chromium",
    "copper",
    "iodine",
    "phosphorus",
    "chloride",
    "molybdenum",
    "choline",
    "fish",
    "green",
    "berry",
    "fruit",
    "root",
    "seed",
    "leaf",
    "flower",
    "mushroom",
    "turmeric",
    "garlic",
    "ginger",
    "tea",
    "coffee",
    "cranberry",
    "elderberry",
    "echinacea",
    "ginseng",
    "ashwagandha",
    "melatonin",
    "glucosamine",
    "coq10",
    "lutein",
    "food",
    "weight",
    "bone",
    "heart",
    "brain",
    "joint",
    "skin",
    "hair",
    "eye",
    "sleep",
    "stress",
    "mood",
    "digest",
    "liver",
    "kidney",
    "women",
    "men",
    "children",
    "prenatal",
    "softgel",
    "chew",
    "drop",
    "spray",
    "lozenge",
    "serving",
    "mg",
    "mcg",
    "iu",
    "billion",
    "gluten",
    "soy",
    "dairy",
    "vegan",
    "non-gmo",
    "kosher",
    "life",
    "nature",
    "now",
    "pure",
    "source",
    "one",
    "two",
    "three",
    "plus",
    "advanced",
    "premium",
    "super",
    "ultra",
    "max",
    "mega",
    "multi",
];

/// Make an HTTP GET request with retry and backoff.
fn api_get_retry(url: &str, max_retries: u32) -> Result<String> {
    for attempt in 0..=max_retries {
        match api_get(url) {
            Ok(body) => {
                // Check for rate limit error in JSON response
                if body.contains("OVER_RATE_LIMIT") {
                    if attempt < max_retries {
                        let delay = std::time::Duration::from_secs(2u64.pow(attempt) * 5);
                        std::thread::sleep(delay);
                        continue;
                    }
                    anyhow::bail!("Rate limited after {} retries", max_retries);
                }
                return Ok(body);
            }
            Err(e) => {
                if attempt < max_retries {
                    let delay = std::time::Duration::from_secs(2u64.pow(attempt));
                    std::thread::sleep(delay);
                    continue;
                }
                return Err(e);
            }
        }
    }
    anyhow::bail!("Unreachable")
}

pub fn download_to_cache(cache_path: &Path) -> Result<()> {
    eprintln!("Downloading NIH DSLD supplement database...");

    let mut all_ids = std::collections::HashSet::<i64>::new();

    for (i, term) in SEARCH_TERMS.iter().enumerate() {
        let url = format!("{}/v9/search-filter?q={}&from=0&size=10000", API_BASE, term);
        let body = match api_get_retry(&url, 3) {
            Ok(b) => b,
            Err(_) => continue,
        };
        let parsed = match parse_json(&body) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if let Some(hits) = parsed["hits"].as_array() {
            let before = all_ids.len();
            for hit in hits {
                if let Some(id_str) = hit["_id"].as_str() {
                    if let Ok(id) = id_str.parse::<i64>() {
                        all_ids.insert(id);
                    }
                }
            }
            let new = all_ids.len() - before;
            if new > 0 {
                eprint!(
                    "\r  Collecting IDs [{}/{}] {} +{} → {}    ",
                    i + 1,
                    SEARCH_TERMS.len(),
                    term,
                    new,
                    all_ids.len()
                );
            }
        }
        // Small delay between search queries to avoid rate limiting
        std::thread::sleep(std::time::Duration::from_millis(500));
    }

    let mut all_ids: Vec<i64> = all_ids.into_iter().collect();
    all_ids.sort();
    eprintln!(
        "\r  Found {} products (from {} search queries)           ",
        all_ids.len(),
        SEARCH_TERMS.len()
    );

    // Fetch full labels concurrently and write to cache file as a JSON array
    let file = std::fs::File::create(cache_path)
        .with_context(|| format!("Failed to create cache file: {}", cache_path.display()))?;
    let mut writer = BufWriter::new(file);
    writeln!(writer, "[")?;

    let total = all_ids.len();
    let progress = Arc::new(AtomicUsize::new(0));
    let error_count = Arc::new(AtomicUsize::new(0));

    let id_queue: Arc<Mutex<std::vec::IntoIter<i64>>> = Arc::new(Mutex::new(all_ids.into_iter()));

    let (tx, rx) = std::sync::mpsc::channel::<String>();

    let workers: Vec<_> = (0..CONCURRENT_WORKERS)
        .map(|_| {
            let queue = Arc::clone(&id_queue);
            let tx = tx.clone();
            let progress = Arc::clone(&progress);
            let error_count = Arc::clone(&error_count);
            std::thread::spawn(move || {
                loop {
                    let id = {
                        let mut iter = queue.lock().unwrap();
                        iter.next()
                    };
                    let id = match id {
                        Some(id) => id,
                        None => break,
                    };
                    let url = format!("{}/v9/label/{}", API_BASE, id);
                    match api_get_retry(&url, 3) {
                        Ok(body) => {
                            let _ = tx.send(body);
                        }
                        Err(_) => {
                            error_count.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    // Throttle to stay under API rate limit
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    let done = progress.fetch_add(1, Ordering::Relaxed) + 1;
                    if done.is_multiple_of(500) || done == total {
                        let errs = error_count.load(Ordering::Relaxed);
                        eprint!(
                            "\r  Fetching labels... {}/{} ({} errors)    ",
                            done, total, errs
                        );
                    }
                }
            })
        })
        .collect();

    drop(tx);

    let mut fetched: usize = 0;
    for body in rx {
        if fetched > 0 {
            write!(writer, ",")?;
        }
        write!(writer, "{}", body)?;
        fetched += 1;
    }

    for w in workers {
        let _ = w.join();
    }

    let errors = error_count.load(Ordering::Relaxed);

    writeln!(writer, "\n]")?;
    writer.flush()?;
    eprintln!(
        "\r  Done! Fetched {} labels ({} errors), cached to {}    ",
        fetched,
        errors,
        cache_path.display()
    );

    Ok(())
}

pub struct ImportReport {
    pub imported: u64,
    pub skipped_labels: u64,
    pub skipped_nutrients: u64,
}

/// Import DSLD supplements from a JSON cache file into the database.
pub fn import_from_cache(conn: &Connection, cache_path: &Path) -> Result<ImportReport> {
    eprintln!(
        "Importing DSLD supplements from {}...",
        cache_path.display()
    );

    let data = std::fs::read_to_string(cache_path).context("Failed to read DSLD cache file")?;
    let labels: Vec<serde_json::Value> =
        serde_json::from_str(&data).context("Failed to parse DSLD JSON cache")?;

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

    let mut dedup = build_dedup_index(&tx);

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
    for (index, label) in labels.iter().enumerate() {
        let name = label["fullName"].as_str().unwrap_or("").trim();
        if name.is_empty() {
            skipped += 1;
            continue;
        }

        let brand = label["brandName"]
            .as_str()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty());
        let dsld_id = label["id"].as_i64().unwrap_or(0);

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
        if dedup.contains_key(&key) {
            skipped += 1;
            continue;
        }

        // Parse ingredient rows and map to USDA nutrient IDs
        let mut nutrients: Vec<(i64, f64)> = Vec::new();

        if let Some(rows) = label["ingredientRows"].as_array() {
            for row in rows {
                let group = row["ingredientGroup"].as_str().unwrap_or("");
                let Some(id) = ingredient_group_to_nutrient_id(group) else {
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
                let converted = convert_quantity(amount, unit, id, &target).with_context(|| {
                    format!(
                        "{} label {} ({dsld_id}), {group}",
                        cache_path.display(),
                        index + 1
                    )
                })?;
                if let Some(value) = converted {
                    nutrients.push((id, value));
                } else {
                    skipped_nutrients += 1;
                }
            }
        }

        // Skip products with no nutrients we can map
        if nutrients.is_empty() {
            skipped += 1;
            continue;
        }

        // Insert the food
        food_stmt.execute(params![description, brand, source_id, dsld_id.to_string()])?;
        let food_id = tx.last_insert_rowid();
        dedup.insert(key, food_id);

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
    }

    drop(food_stmt);
    drop(nutrient_stmt);
    drop(units);
    rebuild_fts(&tx)?;
    tx.commit()?;

    Ok(ImportReport {
        imported: count,
        skipped_labels: skipped,
        skipped_nutrients,
    })
}

/// Download DSLD data from the NIH API and import into the database.
///
/// Uses a local cache file to avoid re-downloading on subsequent runs.
/// Delete the cache file to force a fresh download.
pub fn download_and_import(conn: &Connection) -> Result<ImportReport> {
    let cache_dir = dirs::cache_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
        .join("nutriterm");
    std::fs::create_dir_all(&cache_dir)?;
    let cache_path = cache_dir.join("dsld_labels.json");

    if cache_path.exists() {
        eprintln!("Using cached DSLD data from {}", cache_path.display());
        eprintln!("Delete this file to force re-download.");
    } else {
        download_to_cache(&cache_path)?;
    }

    import_from_cache(conn, &cache_path)
}
