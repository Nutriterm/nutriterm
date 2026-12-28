//! An index of the names in the downloaded library, made once on this
//! computer. The download has none, and a search without one reads all of it.
//! Phones make the same tables.
use super::{open, NAME, SIZE};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection};
use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::path::Path;
use std::time::UNIX_EPOCH;

const INDEX: &str = "off-19-names.sqlite";
const LIMIT: usize = 200;
/// Foods are numbered by how short their name is, so a search can stop at the
/// closest ones. Each pass sorts names of a similar length and stays small.
const LENGTHS: [i64; 8] = [0, 11, 15, 19, 23, 28, 36, i64::MAX];
const ORDER: &str = "SELECT row_number() OVER (ORDER BY length(name), quality_score DESC, id) + ";
const PASS: &str = " FROM library.foods WHERE length(name) > ?1 AND length(name) <= ?2 ORDER BY 1";
const SEARCH: &str = "SELECT f.barcode,f.name,f.brand,f.kcal_100g,f.protein_100g,f.fat_100g,
        f.carbs_100g,f.fiber_100g,f.sugar_100g,f.sat_fat_100g,f.sodium_100g,f.nutrition_basis,
        f.country,f.id
    FROM names.search s JOIN names.map m ON m.docid=s.docid JOIN foods f ON f.id=m.id
    WHERE s.search MATCH ?1 ORDER BY s.docid LIMIT ?2";

/// Two expressions for what was typed, or `None` when it is too short. The
/// first only matches names. A one-letter last word waits for its next letter,
/// and a short one is only a prefix beside a longer word, since most products
/// have a word that starts with "de".
pub(super) fn matches(typed: &str) -> Option<[String; 2]> {
    let typed = crate::packaged::words(typed);
    let typed: Vec<&str> = typed.split(' ').filter(|word| !word.is_empty()).collect();
    let mut words = &typed[..typed.len().min(8)];
    if let [before @ .., last] = words {
        if !before.is_empty() && last.chars().count() == 1 {
            words = before;
        }
    }
    let longest = words.iter().map(|word| word.chars().count()).max()?;
    if longest < 3 && typed.len() < 2 {
        return None;
    }
    let terms = words.iter().enumerate().map(|(i, word)| {
        let prefix = word.chars().count() > 2 || i + 1 == words.len() && longest > 2;
        let word: String = word.chars().take(48).collect();
        word + if prefix { "*" } else { "" }
    });
    let terms: Vec<String> = terms.collect();
    Some([format!("name:{}", terms.join(" name:")), terms.join(" ")])
}

/// The library's size and time, so another file never gets this index.
fn stamp(directory: &Path) -> Result<(i64, i64)> {
    let file = fs::metadata(directory.join(NAME))?;
    let time = file.modified()?.duration_since(UNIX_EPOCH)?;
    Ok((file.len().try_into()?, time.as_nanos().try_into()?))
}

/// Whether the index was made from the file that is there now. That file was
/// verified then and hasn't been written since.
pub(super) fn current(directory: &Path) -> bool {
    let read = || -> Result<bool> {
        let index = open(&directory.join(INDEX))?;
        let made: (i64, i64) = index.query_row("SELECT bytes,modified FROM made", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        Ok(made.0 == SIZE as i64 && made == stamp(directory)?)
    };
    read().unwrap_or(false)
}

pub(super) fn attach(library: &Connection, directory: &Path) -> Result<()> {
    let index = directory.join(INDEX);
    let index = index.to_str().context("Unusual folder name")?;
    library.execute("ATTACH DATABASE ?1 AS names", [index])?;
    Ok(())
}

pub(super) fn detach(library: &Connection) {
    let _ = library.execute("DETACH DATABASE names", []);
}

/// Make the index, or wait for another program that is making it.
pub(super) fn build(directory: &Path, again: bool) -> Result<()> {
    let guard = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("download.lock"))?;
    guard.lock()?;
    if !again && current(directory) {
        return Ok(());
    }
    let part = directory.join("off-19-names.part");
    if part.try_exists()? {
        fs::remove_file(&part)?;
    }
    let pending = super::Partial(part);
    write(directory, &pending.0)?;
    File::options().write(true).open(&pending.0)?.sync_all()?;
    fs::rename(&pending.0, directory.join(INDEX))?;
    Ok(())
}

fn write(directory: &Path, part: &Path) -> Result<()> {
    let stamp = stamp(directory)?;
    let library = directory.join(NAME);
    let index = Connection::open(part)?;
    // A copy that isn't finished is thrown away, so it needs no journal.
    index.execute_batch(
        "PRAGMA auto_vacuum=FULL; PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;",
    )?;
    index.execute(
        "ATTACH DATABASE ?1 AS library",
        [library.to_str().context("Unusual folder name")?],
    )?;
    index.execute_batch(
        "BEGIN;
         CREATE VIRTUAL TABLE search USING
             fts4(content=\"\", name, brand, matchinfo=fts3, tokenize=unicode61);
         CREATE TABLE map(docid INTEGER PRIMARY KEY, id INTEGER NOT NULL);
         CREATE TABLE made(bytes INTEGER NOT NULL, modified INTEGER NOT NULL);",
    )?;
    let mut before = 0;
    for range in LENGTHS.windows(2) {
        let range = params![range[0], range[1]];
        let sql = format!("INSERT INTO map {ORDER}{before}, id{PASS}");
        let added = index.execute(&sql, range)?;
        let sql =
            format!("INSERT INTO search(docid, name, brand) {ORDER}{before}, name, brand{PASS}");
        index.execute(&sql, range)?;
        before += added;
    }
    ensure!(before > 0, "No names");
    index.execute("INSERT INTO made VALUES (?1,?2)", [stamp.0, stamp.1])?;
    index.execute_batch("COMMIT; INSERT INTO search(search) VALUES ('optimize');")?;
    Ok(())
}

/// Matches in the name come first, then those that need the brand as well.
/// The second value says whether there may be more.
pub(super) fn search(
    library: &Connection,
    typed: &str,
) -> Result<(Vec<crate::packaged::Packaged>, bool)> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let Some(matches) = matches(typed) else {
        return Ok((found, false));
    };
    let mut stmt = library.prepare_cached(SEARCH)?;
    for text in matches {
        let mut rows = stmt.query(params![text, LIMIT as i64])?;
        while seen.len() < LIMIT {
            let Some(row) = rows.next()? else { break };
            if !seen.insert(row.get::<_, i64>(13)?) {
                continue;
            }
            let code: Option<String> = row.get(0)?;
            let code = code.and_then(|code| crate::barcode::normalize(&code));
            if let (Some(gtin), Some(food)) = (code, super::label(row)) {
                let country = row.get(12)?;
                found.push(crate::packaged::Packaged {
                    gtin,
                    food,
                    country,
                });
            }
        }
    }
    Ok((found, seen.len() == LIMIT))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A small file with the real one's columns.
    pub fn library(directory: &Path) -> Result<()> {
        fs::create_dir_all(directory)?;
        let db = Connection::open(directory.join(NAME))?;
        db.execute_batch(
            "CREATE TABLE foods(id INTEGER PRIMARY KEY,name TEXT,brand TEXT,barcode TEXT,
                 kcal_100g REAL,protein_100g REAL,fat_100g REAL,carbs_100g REAL,fiber_100g REAL,
                 sugar_100g REAL,sat_fat_100g REAL,sodium_100g REAL,
                 nutrition_basis TEXT DEFAULT 'g',quality_score INTEGER DEFAULT 1,country TEXT);
             CREATE TABLE food_barcodes(barcode TEXT PRIMARY KEY,food_id INTEGER);",
        )?;
        let mut add = db.prepare(
            "INSERT INTO foods(id,name,brand,barcode,kcal_100g,protein_100g,fat_100g,carbs_100g,country)
             VALUES (?1,?2,?3,?4,?5,1,2,3,?6)",
        )?;
        for (id, name, brand, code, kcal, country) in [
            (1, "Oat bar", "Example", "4006381333931", 400, "CA"),
            (2, "Oat milk", "Example", "036000291452", 45, "FR"),
            (3, "Crème brûlée", "Oatly & Co", "96385074", 300, "FR"),
            (4, "Skyr", "Dairy", "0067000104022", 60, "DE"),
            (
                5,
                "A very long name that only ends in skyr",
                "Dairy",
                "0055000001311",
                61,
                "DE",
            ),
            // Unusable: an impossible amount
            (6, "Oat sugar", "Example", "0041570054161", 9000, "US"),
        ] {
            add.execute(params![id, name, brand, code, kcal, country])?;
        }
        db.execute_batch(
            "INSERT INTO food_barcodes SELECT barcode,id FROM foods;
             PRAGMA journal_mode=DELETE;",
        )?;
        Ok(())
    }

    fn found(library: &Connection, typed: &str) -> Vec<String> {
        let found = search(library, typed).unwrap().0;
        found.into_iter().map(|item| item.food.name).collect()
    }

    #[test]
    fn words_become_prefixes_only_when_that_stays_quick() {
        let terms = |typed: &str| matches(typed).map(|[_, terms]| terms);
        for (typed, expected) in [
            ("skyr", Some("skyr*")),
            ("  Coca-Cola ", Some("coca* cola*")),
            ("ben & je", Some("ben* je*")),
            // A short word that isn't the last is whole.
            ("de luxe", Some("de luxe*")),
            // The next letter of the last word is on its way.
            ("oat m", Some("oat*")),
            ("no", None),
            ("a", None),
            ("", None),
            ("% ?", None),
            ("co co", Some("co co")),
            // Nothing typed is an operator.
            ("oat OR near*", Some("oat* or near*")),
            ("a b c d e f g h i", Some("a b c d e f g")),
        ] {
            assert_eq!(terms(typed).as_deref(), expected, "{typed}");
        }
        let [names, _] = matches("oat milk").unwrap();
        assert_eq!(names, "name:oat* name:milk*");
        assert_eq!(terms(&"x".repeat(60)), Some("x".repeat(48) + "*"));
    }

    #[test]
    fn names_are_found_by_word_and_shortest_first() -> Result<()> {
        let dir = tempfile::tempdir()?;
        library(dir.path())?;
        assert!(!current(dir.path()));
        build(dir.path(), false)?;
        let library = open(&dir.path().join(NAME))?;
        attach(&library, dir.path())?;
        // A match in the name is ahead of one in the brand, and a label that
        // can't be right is left out.
        assert_eq!(
            found(&library, "oat"),
            ["Oat bar", "Oat milk", "Crème brûlée"]
        );
        assert_eq!(found(&library, "milk example"), ["Oat milk"]);
        assert_eq!(found(&library, "CREME brul"), ["Crème brûlée"]);
        let long = "A very long name that only ends in skyr";
        assert_eq!(found(&library, "skyr"), ["Skyr", long]);
        assert!(found(&library, "cheese").is_empty());
        let item = &search(&library, "skyr")?.0[0];
        assert_eq!(item.gtin, "00067000104022");
        assert_eq!(item.country.as_deref(), Some("DE"));
        assert_eq!(item.food.nutrients[&1008], 60.0);
        assert!(!dir.path().join("off-19-names.part").exists());
        Ok(())
    }

    #[test]
    fn an_index_belongs_to_one_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        library(dir.path())?;
        let made = stamp(dir.path())?;
        build(dir.path(), false)?;
        // `current` also needs the size of the release, which this one isn't.
        assert!(!current(dir.path()));
        let kept: (i64, i64) = open(&dir.path().join(INDEX))?.query_row(
            "SELECT bytes,modified FROM made",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(kept, made);
        File::options()
            .append(true)
            .open(dir.path().join(NAME))?
            .set_modified(UNIX_EPOCH)?;
        assert_ne!(stamp(dir.path())?, made);
        fs::write(dir.path().join(INDEX), b"cut short")?;
        assert!(!current(dir.path()));
        Ok(())
    }

    /// `NUTRITERM_LIBRARY` is a copy of the release to measure with.
    #[test]
    #[ignore = "needs the 112 MB release"]
    fn times_with_the_release() -> Result<()> {
        let from = std::env::var("NUTRITERM_LIBRARY")?;
        let dir = tempfile::tempdir()?;
        fs::copy(from, dir.path().join(NAME))?;
        let start = std::time::Instant::now();
        build(dir.path(), false)?;
        let bytes = fs::metadata(dir.path().join(INDEX))?.len();
        println!("index {bytes} bytes in {:?}", start.elapsed());
        assert!(current(dir.path()));
        let library = open(&dir.path().join(NAME))?;
        attach(&library, dir.path())?;
        for typed in [
            "skyr",
            "nutella",
            "coca cola",
            "chocolate",
            "cho",
            "de luxe",
            "oat m",
            "peanut butter",
            "yaourt nature",
            "the the",
            "a b c",
            "s s",
        ] {
            let start = std::time::Instant::now();
            let (foods, more) = search(&library, typed)?;
            println!("{typed}: {} {more} {:?}", foods.len(), start.elapsed());
            let start = std::time::Instant::now();
            let first: Vec<_> = crate::packaged::rank(typed, Some("CA"), foods)
                .into_iter()
                .take(4)
                .map(|item| format!("{} ({})", item.food.name, item.food.brand))
                .collect();
            println!("  ranked in {:?}: {}", start.elapsed(), first.join(" | "));
        }
        Ok(())
    }
}
