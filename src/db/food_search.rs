//! Finding foods by name and brand.
//!
//! A search ranks a pool of the foods that hold every typed word: the ones
//! with the lowest ids (the user's own, then SR Legacy and FNDDS), the ones
//! the words describe best, and a few that start with the first word.

use anyhow::Result;
use rusqlite::types::Value;
use rusqlite::{params, Connection};

use super::Database;
use crate::search::{prioritize_local, word_forms};

type Hit = (i64, String, Option<String>);

/// A food in the pool and its FTS5 bm25, which is lower for a better match.
type Match = (i64, f64);

const SEARCH_POOL: usize = 500;
const NAME_POOL: usize = 20;
/// With more names than this, going through the foods by id soon fills a pool.
const MANY_NAMES: usize = 2_000;

impl Database {
    pub fn search_foods(&self, query: &str, limit: usize) -> Vec<Hit> {
        let trimmed = query.trim();
        if trimmed.len() < 2 || limit == 0 {
            return Vec::new();
        }
        if let Some((gtin, other)) = crate::barcode::typed_codes(trimmed) {
            return crate::barcode::matches(&self.conn, &gtin, other.as_deref(), limit)
                .unwrap_or_default();
        }
        let terms = typed_words(trimmed);
        let Some(first) = terms.first() else {
            return Vec::new();
        };
        let first_word = first.split('\'').find(|s| !s.is_empty()).unwrap_or(first);
        let ranked = |pool: Vec<Match>| ranked(&self.conn, first_word, &pool);
        // A lone short prefix is only looked for at the start of a name.
        // Multi-word queries need the index to match words in any order.
        if terms.len() > 1 || first.len() >= 3 {
            let found = matching_pool(&self.conn, &terms, first_word).and_then(ranked);
            if let Ok(mut hits) = found {
                if !hits.is_empty() {
                    prioritize_local(&mut hits, &terms);
                    hits.truncate(limit);
                    return hits;
                }
            }
        }
        let mut hits = starting_pool(&self.conn, trimmed)
            .and_then(ranked)
            .unwrap_or_default();
        hits.truncate(limit);
        hits
    }
}

impl Database {
    /// Those of these barcodes that a food here already has.
    pub fn held_barcodes(&self, codes: &[&str]) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT DISTINCT b.gtin FROM json_each(?1) asked
             JOIN food_barcodes b ON b.gtin=asked.value
             JOIN foods f ON f.id=b.food_id WHERE f.deleted_at IS NULL",
        )?;
        let held = stmt.query_map([serde_json::to_string(codes)?], |row| row.get(0))?;
        Ok(held.collect::<rusqlite::Result<_>>()?)
    }
}

fn typed_words(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '-' | '‐' | '‑' | '–'))
        .map(|t| {
            t.chars()
                .filter(|c| c.is_alphanumeric() || *c == '\'')
                .collect::<String>()
                .to_ascii_lowercase()
        })
        .filter(|t| t.chars().any(char::is_alphanumeric))
        .collect()
}

/// Only the last word is still being typed. Expanding every word as a prefix
/// made "oat milk" find oatmeal baby cereal. Bare, FTS5 reads an apostrophe,
/// or an upper-case AND, OR or NOT, as query syntax. It only reads whitespace
/// as AND between plain phrases, not next to a bracketed group, so the AND is
/// spelled out.
fn fts_query(terms: &[String]) -> String {
    terms
        .iter()
        .enumerate()
        .map(|(i, term)| {
            let prefix = i + 1 == terms.len();
            let mut phrases = Vec::new();
            for word in word_forms(term) {
                if prefix && word == *term {
                    phrases.push(format!("\"{word}\"*"));
                } else if !prefix || !word.starts_with(term) {
                    phrases.push(format!("\"{word}\""));
                }
            }
            format!("({})", phrases.join(" OR "))
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// The index scores every match in one pass. Asking it for the best ones, or
/// for the names among the matches, would make it read all of them again.
fn matching_pool(conn: &Connection, terms: &[String], first_word: &str) -> Result<Vec<Match>> {
    let mut stmt = conn.prepare_cached(
        "SELECT rowid, bm25(foods_fts) FROM foods_fts
         WHERE foods_fts MATCH ?1 ORDER BY rowid",
    )?;
    let mut pool: Vec<Match> = stmt
        .query_map([fts_query(terms)], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut rest = pool.split_off(pool.len().min(SEARCH_POOL));
    let Some((first, _)) = rest.first() else {
        return Ok(pool);
    };
    let names: Vec<_> = word_forms(first_word)
        .iter()
        .map(|w| format!("^\"{w}\""))
        .collect();
    let mut stmt = conn.prepare_cached(
        "SELECT rowid FROM foods_fts
         WHERE foods_fts MATCH ?1 AND rowid >= ?2 ORDER BY rowid",
    )?;
    let names = format!("{{description}} : ({})", names.join(" OR "));
    let names: Vec<i64> = stmt
        .query_map(params![names, first], |row| row.get(0))?
        .filter(|id| match id {
            Ok(id) => rest.binary_search_by_key(id, |found| found.0).is_ok(),
            Err(_) => true,
        })
        .take(NAME_POOL)
        .collect::<rusqlite::Result<_>>()?;
    if rest.len() > SEARCH_POOL {
        rest.select_nth_unstable_by(SEARCH_POOL, |a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        rest.truncate(SEARCH_POOL);
    }
    for id in names {
        if !rest.iter().any(|found| found.0 == id) {
            rest.push((id, 0.0));
        }
    }
    pool.append(&mut rest);
    Ok(pool)
}

/// The foods whose name starts with the typed text, for a search too short
/// for the index or one it has no answer to.
fn starting_pool(conn: &Connection, text: &str) -> Result<Vec<Match>> {
    // LIKE can't use the index on names, which tells capitals apart.
    let pattern = format!("{text}%");
    let mut stmt = conn.prepare_cached(
        "SELECT id FROM foods
         WHERE description >= ?1 AND description < ?2 AND description LIKE ?3",
    )?;
    let mut ids: Vec<i64> = Vec::new();
    for start in spellings(text) {
        let mut end = start.clone();
        let next = end.pop().and_then(|last| (last..=char::MAX).nth(1));
        // Every text comes before a blob.
        let end = next.map_or(Value::Blob(Vec::new()), |c| {
            Value::Text(end + &c.to_string())
        });
        let found = stmt.query_map(params![start, end, pattern], |row| row.get(0))?;
        for id in found.take(MANY_NAMES + 1 - ids.len()) {
            ids.push(id?);
        }
    }
    // Both find the lowest ids. SQLite never reorders a CROSS JOIN, so the
    // second stops at the last food of the pool.
    let (sql, names) = if ids.len() > MANY_NAMES {
        let sql = "SELECT id FROM foods
                   WHERE description LIKE ?1 AND deleted_at IS NULL ORDER BY id LIMIT ?2";
        (sql, pattern)
    } else {
        ids.sort_unstable();
        let sql = "SELECT f.id FROM json_each(?1) typed CROSS JOIN foods f ON f.id = typed.value
                   WHERE f.deleted_at IS NULL LIMIT ?2";
        (sql, serde_json::to_string(&ids)?)
    };
    let mut stmt = conn.prepare_cached(sql)?;
    let pool = stmt.query_map(params![names, SEARCH_POOL as i64], |row| {
        Ok((row.get(0)?, 0.0))
    })?;
    Ok(pool.collect::<rusqlite::Result<_>>()?)
}

/// The first letters of a search in small and capital letters, up to a
/// character that stands for others in LIKE.
fn spellings(text: &str) -> Vec<String> {
    let mut starts = vec![String::new()];
    for c in text.chars().take(3).take_while(|c| !matches!(c, '%' | '_')) {
        let mut cases = vec![c.to_ascii_lowercase(), c.to_ascii_uppercase()];
        cases.dedup();
        starts = starts
            .iter()
            .flat_map(|start| cases.iter().map(move |c| format!("{start}{c}")))
            .collect();
    }
    starts
}

/// The pool's foods by source, by how the name relates to the first word, by
/// length, and then by how well the words describe them.
fn ranked(conn: &Connection, first_word: &str, pool: &[Match]) -> Result<Vec<Hit>> {
    let ids: Vec<i64> = pool.iter().map(|found| found.0).collect();
    let ies_plural = first_word.strip_suffix('y').map(|s| format!("{s}ies"));
    let mut stmt = conn.prepare_cached(
        "SELECT f.id, f.description, f.brand, pool.key,
            CASE WHEN f.id < 0 THEN 0
                 WHEN s.code = 'sr_legacy' THEN 1
                 WHEN s.code = 'fndds' THEN 2
                 WHEN s.code = 'branded' THEN 3
                 ELSE 4 END,
            CASE
              WHEN lower(substr(f.description, 1, instr(f.description || ',', ',') - 1))
                   IN (?2, ?2 || 's', ?2 || 'es', ?3) THEN 0
              WHEN f.description LIKE ?2 || ' %'
                OR f.description LIKE ?2 || 's %'
                OR f.description LIKE ?2 || 'es %'
                OR f.description LIKE ?3 || ' %' THEN 1
              WHEN f.description LIKE ?2 || '%' THEN 2
              ELSE 3
            END,
            length(f.description)
         FROM json_each(?1) pool
         JOIN foods f ON f.id = pool.value
         LEFT JOIN food_sources s ON s.id = f.source_id
         WHERE f.deleted_at IS NULL",
    )?;
    let ids = serde_json::to_string(&ids)?;
    let rows = stmt.query_map(params![ids, first_word, ies_plural], |row| {
        let order: (i64, i64, i64) = (row.get(4)?, row.get(5)?, row.get(6)?);
        let brand: Option<String> = row.get(2)?;
        let hit: Hit = (row.get(0)?, row.get(1)?, brand.filter(|b| !b.is_empty()));
        Ok((order, pool[row.get::<_, i64>(3)? as usize].1, hit))
    })?;
    let mut hits: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
    hits.sort_unstable_by(|a, b| {
        (a.0.cmp(&b.0))
            .then(a.1.total_cmp(&b.1))
            .then(a.2 .0.cmp(&b.2 .0))
    });
    Ok(hits.into_iter().map(|(_, _, hit)| hit).collect())
}

#[cfg(test)]
mod tests;
