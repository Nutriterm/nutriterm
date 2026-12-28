use std::sync::atomic::{AtomicBool, Ordering};

static QUIET: AtomicBool = AtomicBool::new(false);

/// Print no progress from any import or download in this process. Commands
/// with `--json` print only their result.
pub fn set_quiet(quiet: bool) {
    QUIET.store(quiet, Ordering::Relaxed);
}

// These stand in for the standard macros in every module below, so a new
// message can't forget to be quiet.
macro_rules! eprint {
    ($($text:tt)*) => {
        if !$crate::import::QUIET.load(std::sync::atomic::Ordering::Relaxed) {
            std::eprint!($($text)*);
        }
    };
}
macro_rules! eprintln {
    ($($text:tt)*) => {
        if !$crate::import::QUIET.load(std::sync::atomic::Ordering::Relaxed) {
            std::eprintln!($($text)*);
        }
    };
}

pub mod branded;
pub(crate) mod bundled;
pub mod dsld;
pub mod fndds;
pub mod off;
pub mod sr_legacy;
pub mod supplements;

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek};

use anyhow::{Context, Result};
use rusqlite::{Connection, Transaction, TransactionBehavior};

/// Shared lazy setup for the TUI and food commands. A script may already
/// have created custom foods (negative ids) before the first search.
/// Do not mix a new set of ids into an existing downloaded catalog.
pub fn ensure_bundled(conn: &Connection, quiet: bool) -> Result<()> {
    const HAS_CATALOG: &str = "SELECT EXISTS(SELECT 1 FROM foods WHERE id > 0)";
    if conn.query_row(HAS_CATALOG, [], |row| row.get::<_, bool>(0))? {
        return Ok(());
    }

    let set_up = || -> Result<()> {
        // Recheck after acquiring the writer lock. Two concurrent first
        // commands must never import twice or observe a half-built index.
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        if !tx.query_row(HAS_CATALOG, [], |row| row.get::<_, bool>(0))? {
            if !quiet {
                eprintln!("Setting up bundled USDA foods and supplements...");
            }
            bundled::insert(&tx)?;
            supplements::insert_builtin(&tx)?;
            crate::db::Database::rebuild_fts(&tx)?;
        }
        tx.commit()?;
        Ok(())
    };
    // Checking that the food and nutrient of a million amounts exist took a
    // third of the time. A test does that.
    let keys: i64 = conn.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
    conn.execute_batch("PRAGMA foreign_keys = OFF")?;
    let done = set_up();
    conn.execute_batch(&format!("PRAGMA foreign_keys = {keys}"))?;
    done
}

/// The catalog shares a file with the diary. Keep its normal on-disk
/// journal and commit source registration, foods and search together.
/// Asks for its turn to write first. A transaction that starts by reading
/// may be refused at once when another program is writing.
pub(crate) fn begin_import(conn: &Connection) -> Result<Transaction<'_>> {
    Ok(Transaction::new_unchecked(
        conn,
        TransactionBehavior::Immediate,
    )?)
}

/// Rebuild the FTS5 search index after an import.
pub fn rebuild_fts(conn: &Connection) -> Result<()> {
    eprint!("  Rebuilding search index...");
    crate::db::Database::rebuild_fts(conn)?;
    eprintln!(" done");
    Ok(())
}

/// Unbranded catalog entries only. A user's own food with the same
/// name must not hide a built-in food, even on repeated imports.
fn catalog_names(conn: &Connection) -> Result<HashSet<String>> {
    let mut stmt = conn.prepare(
        "SELECT lower(description) FROM foods WHERE id > 0 AND COALESCE(brand, '') = ''",
    )?;
    let names = stmt.query_map([], |row| row.get::<_, String>(0))?;
    Ok(names.collect::<rusqlite::Result<_>>()?)
}

/// Build a dedup index: (lowercase description, lowercase brand) → existing food ID.
/// Used during import to skip duplicate entries.
pub(crate) fn build_dedup_index(conn: &Connection) -> Result<HashMap<(String, String), i64>> {
    let mut map = HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT id, LOWER(description), LOWER(COALESCE(brand, '')) FROM foods
         WHERE deleted_at IS NULL AND is_custom = 0",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    // A food left out here would be added a second time.
    for row in rows {
        let (id, name, brand) = row?;
        map.entry((name, brand)).or_insert(id);
    }
    Ok(map)
}

/// Find the subdirectory prefix inside a zip archive that contains the CSV files.
pub(crate) fn find_csv_prefix<R: Read + Seek>(archive: &zip::ZipArchive<R>) -> Result<String> {
    for i in 0..archive.len() {
        let name = archive
            .name_for_index(i)
            .and_then(Result::ok)
            .unwrap_or_default()
            .to_string();
        // Match exactly "food.csv" at a path boundary (after '/')
        if name.ends_with("/food.csv") {
            return Ok(name.trim_end_matches("food.csv").to_string());
        }
    }
    // Fallback: try without path separator (flat zip)
    for i in 0..archive.len() {
        let name = archive
            .name_for_index(i)
            .and_then(Result::ok)
            .unwrap_or_default()
            .to_string();
        if name == "food.csv" {
            return Ok(String::new());
        }
    }
    anyhow::bail!("Could not find food.csv in zip archive")
}

/// Read a file from a zip archive into a String.
pub(crate) fn read_zip_file<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
) -> Result<String> {
    let mut file = archive
        .by_name(name)
        .with_context(|| format!("File not found in archive: {}", name))?;

    let mut contents = String::new();
    file.read_to_string(&mut contents)
        .with_context(|| format!("Failed to read {} from archive", name))?;

    Ok(contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreadable_food_stops_an_import_instead_of_being_added_again() -> Result<()> {
        let db = crate::db::Database::open_in_memory()?;
        let conn = db.conn();
        conn.execute_batch("INSERT INTO foods (id, description, is_custom) VALUES (1, 'Oats', 0)")?;
        let known = build_dedup_index(conn)?;
        assert_eq!(known[&("oats".to_owned(), String::new())], 1);
        conn.execute_batch("UPDATE foods SET description = CAST(x'ff' AS TEXT) WHERE id = 1")?;
        assert!(build_dedup_index(conn).is_err());
        Ok(())
    }

    /// An index on `is_custom` or on the source matches the whole catalog. A
    /// large one then takes hours to days, and a small file hides it.
    #[test]
    fn an_installed_label_is_found_by_its_own_identifier() -> Result<()> {
        let db = crate::db::Database::open_in_memory()?;
        let conn = db.conn();
        let dir = tempfile::tempdir()?;
        for (name, text) in [
            ("nutrient.csv", "id,name,unit_name,nutrient_nbr,rank\n1008,Energy,KCAL,208,1\n"),
            (
                "food.csv",
                "fdc_id,data_type,description,food_category_id,publication_date\n7,branded_food,Oats,,2024-01-01\n",
            ),
            ("food_nutrient.csv", "id,fdc_id,nutrient_id,amount\n1,7,1008,370\n"),
            ("branded_food.csv", "fdc_id,gtin_upc,brand_name\n7,036000291452,Mill\n"),
            (
                "products.tsv",
                "code\tproduct_name\tenergy-kcal_100g\n4006381333931\tRusks\t400\n",
            ),
        ] {
            std::fs::write(dir.path().join(name), text)?;
        }
        branded::import_from_dir(conn, dir.path())?;
        off::import_from_file(conn, &dir.path().join("products.tsv"))?;
        for (sql, values, wanted) in [
            (
                branded::INSTALLED,
                ["3", "7"],
                &["foods USING INDEX idx_food_origin (source_id=? AND source_food_id=?)"][..],
            ),
            (
                off::INSTALLED,
                ["04006381333931", "3"],
                &[
                    "b USING COVERING INDEX by_gtin (gtin=?)",
                    "f USING INTEGER PRIMARY KEY (rowid=?)",
                ],
            ),
        ] {
            let steps = conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
                .query_map(values, |row| row.get::<_, String>(3))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let searches: Vec<_> = steps
                .iter()
                .filter_map(|step| step.strip_prefix("SEARCH "))
                .collect();
            assert_eq!(searches, wanted, "{steps:?}");
            assert!(
                !steps.iter().any(|step| step.starts_with("SCAN f")),
                "{steps:?}"
            );
        }
        Ok(())
    }
}
