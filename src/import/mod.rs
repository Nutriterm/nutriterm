pub mod branded;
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

    // Recheck after acquiring the writer lock. Two concurrent first
    // commands must never import twice or observe a half-built index.
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    if !tx.query_row(HAS_CATALOG, [], |row| row.get::<_, bool>(0))? {
        if !quiet {
            eprintln!("Setting up bundled USDA foods and supplements...");
        }
        sr_legacy::insert_embedded(&tx)?;
        fndds::insert_embedded(&tx)?;
        supplements::insert_builtin(&tx)?;
        crate::db::Database::rebuild_fts(&tx)?;
    }
    tx.commit()?;
    Ok(())
}

/// The catalog shares a file with the diary. Keep its normal on-disk
/// journal and commit source registration, foods and search together.
fn begin_import(conn: &Connection) -> Result<Transaction<'_>> {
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
pub(crate) fn build_dedup_index(conn: &Connection) -> HashMap<(String, String), i64> {
    let mut map = HashMap::new();
    let mut stmt = conn
        .prepare("SELECT id, LOWER(description), LOWER(COALESCE(brand, '')) FROM foods WHERE deleted_at IS NULL AND is_custom = 0")
        .unwrap();
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .unwrap();
    for row in rows.flatten() {
        map.entry((row.1, row.2)).or_insert(row.0);
    }
    map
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
