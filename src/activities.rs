use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use serde::Deserialize;

pub const DEFAULT_WEIGHT_KG: f64 = 73.0;
pub const MIN_DURATION_MINUTES: i64 = 1;
pub const MAX_DURATION_MINUTES: i64 = 24 * 60;

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct CatalogActivity {
    pub id: i64,
    pub name: String,
    pub category: String,
    pub met: f64,
    pub intensity: String,
}

/// Compute the kcal a catalog activity burns. Returns 0 for
/// non-positive MET / duration. Falls back to [`DEFAULT_WEIGHT_KG`]
/// when `weight_kg` is `None` or non-positive.
pub fn kcal_from_met(met: f64, weight_kg: Option<f64>, duration_minutes: i64) -> i64 {
    if !met.is_finite() || met <= 0.0 {
        return 0;
    }
    if duration_minutes < MIN_DURATION_MINUTES {
        return 0;
    }
    let capped = duration_minutes.min(MAX_DURATION_MINUTES);
    let weight = match weight_kg {
        Some(w) if w.is_finite() && w > 0.0 => w,
        _ => DEFAULT_WEIGHT_KG,
    };
    let hours = capped as f64 / 60.0;
    (met * weight * hours).round() as i64
}

/// True when [`kcal_from_met`] would have used the default weight.
pub fn used_default_weight(weight_kg: Option<f64>) -> bool {
    !matches!(weight_kg, Some(w) if w.is_finite() && w > 0.0)
}

pub fn category_label(category: &str) -> &str {
    match category {
        "running" => "Running",
        "walking" => "Walking & hiking",
        "cycling" => "Cycling",
        "swimming" => "Swimming & water",
        "strength" => "Strength training",
        "cardio_machine" => "Cardio machines",
        "mind_body" => "Yoga, Pilates, mind-body",
        "sports" => "Sports",
        "combat" => "Combat sports",
        "climbing" => "Climbing & adventure",
        "winter" => "Winter sports",
        "dance" => "Dance",
        "household" => "Household & yard work",
        "occupation" => "Occupational",
        "conditioning" => "Conditioning & HIIT",
        "misc" => "Other",
        other => other,
    }
}

pub const ACTIVITY_CATEGORIES: &[&str] = &[
    "running",
    "walking",
    "cycling",
    "swimming",
    "strength",
    "cardio_machine",
    "mind_body",
    "sports",
    "combat",
    "climbing",
    "winter",
    "dance",
    "household",
    "occupation",
    "conditioning",
    "misc",
];

/// Search the local catalog mirror. Empty query + no category
/// returns the alphabetical first `limit` rows. Case-insensitive
/// substring match on `name`.
pub fn search_catalog(
    conn: &Connection,
    query: Option<&str>,
    category: Option<&str>,
    limit: i64,
) -> Result<Vec<CatalogActivity>> {
    let trimmed_query = query.map(|q| q.trim()).filter(|q| !q.is_empty());
    let trimmed_cat = category.filter(|c| !c.is_empty());
    let mut sql =
        String::from("SELECT id, name, category, met, intensity FROM activity_catalog WHERE 1=1");
    let mut bound: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(q) = trimmed_query {
        sql.push_str(" AND lower(name) LIKE ?");
        bound.push(format!("%{}%", q.to_lowercase()).into());
    }
    if let Some(c) = trimmed_cat {
        sql.push_str(" AND category = ?");
        bound.push(c.to_string().into());
    }
    sql.push_str(" ORDER BY name LIMIT ?");
    bound.push((limit.clamp(1, 1000)).into());

    let mut stmt = conn.prepare(&sql).context("prepare search")?;
    let params_slice: Vec<&dyn rusqlite::ToSql> =
        bound.iter().map(|v| v as &dyn rusqlite::ToSql).collect();
    let rows = stmt
        .query_map(params_slice.as_slice(), |row| {
            Ok(CatalogActivity {
                id: row.get(0)?,
                name: row.get(1)?,
                category: row.get(2)?,
                met: row.get(3)?,
                intensity: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Single catalog row by id.
pub fn catalog_by_id(conn: &Connection, id: i64) -> Result<Option<CatalogActivity>> {
    if id <= 0 {
        return Ok(None);
    }
    let mut stmt = conn.prepare(
        "SELECT id, name, category, met, intensity
           FROM activity_catalog WHERE id = ?",
    )?;
    let row = stmt
        .query_row(params![id], |row| {
            Ok(CatalogActivity {
                id: row.get(0)?,
                name: row.get(1)?,
                category: row.get(2)?,
                met: row.get(3)?,
                intensity: row.get(4)?,
            })
        })
        .ok();
    Ok(row)
}

pub const BUNDLED_CATALOG_JSON: &str = include_str!("../data/activity_catalog.json");

/// Decode the bundle. Panics at startup if the JSON is malformed
/// (better than a silent empty list — a malformed bundle is a build
/// bug, not a runtime condition).
pub fn bundled_catalog() -> Vec<CatalogActivity> {
    serde_json::from_str(BUNDLED_CATALOG_JSON).expect("bundled activity_catalog.json is malformed")
}

pub fn seed_bundled_catalog_if_empty(conn: &Connection) -> Result<usize> {
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM activity_catalog", [], |row| {
            row.get(0)
        })
        .unwrap_or(0);
    if count > 0 {
        return Ok(0);
    }
    let rows = bundled_catalog();
    upsert_catalog(conn, &rows, "1970-01-01T00:00:00Z")
}

pub fn upsert_catalog(
    conn: &Connection,
    rows: &[CatalogActivity],
    fetched_at: &str,
) -> Result<usize> {
    let tx = crate::import::begin_import(conn)?;
    let n = upsert_catalog_rows(&tx, rows, fetched_at)?;
    tx.commit()?;
    Ok(n)
}

pub fn upsert_catalog_rows(
    conn: &Connection,
    rows: &[CatalogActivity],
    fetched_at: &str,
) -> Result<usize> {
    let mut stmt = conn.prepare_cached(
        "INSERT INTO activity_catalog (id, name, category, met, intensity, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name,
            category = excluded.category,
            met = excluded.met,
            intensity = excluded.intensity,
            updated_at = excluded.updated_at",
    )?;
    let mut n = 0usize;
    for row in rows {
        stmt.execute(params![
            row.id,
            row.name,
            row.category,
            row.met,
            row.intensity,
            fetched_at,
        ])?;
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_canonical_formula_for_70kg_adult() {
        // 9.8 × 70 × 0.5 = 343
        assert_eq!(343, kcal_from_met(9.8, Some(70.0), 30));
    }

    #[test]
    fn rounds_to_nearest_integer() {
        // 3.5 × 65 × (37/60) = 140.291… → 140
        assert_eq!(140, kcal_from_met(3.5, Some(65.0), 37));
    }

    #[test]
    fn scales_with_duration() {
        assert_eq!(640, kcal_from_met(8.0, Some(80.0), 60));
        // 8 × 80 × (1/60) ≈ 10.67 → 11
        assert_eq!(11, kcal_from_met(8.0, Some(80.0), 1));
    }

    #[test]
    fn scales_with_weight() {
        assert_eq!(500, kcal_from_met(5.0, Some(100.0), 60));
        assert_eq!(250, kcal_from_met(5.0, Some(50.0), 60));
    }

    #[test]
    fn missing_weight_uses_default() {
        // 6 × 73 × 1 = 438
        assert_eq!(438, kcal_from_met(6.0, None, 60));
    }

    #[test]
    fn zero_or_negative_weight_uses_default() {
        assert_eq!(438, kcal_from_met(6.0, Some(0.0), 60));
        assert_eq!(438, kcal_from_met(6.0, Some(-50.0), 60));
    }

    #[test]
    fn nan_weight_uses_default() {
        assert_eq!(438, kcal_from_met(6.0, Some(f64::NAN), 60));
    }

    #[test]
    fn zero_or_negative_duration_returns_zero() {
        assert_eq!(0, kcal_from_met(8.0, Some(70.0), 0));
        assert_eq!(0, kcal_from_met(8.0, Some(70.0), -5));
    }

    #[test]
    fn zero_or_negative_met_returns_zero() {
        assert_eq!(0, kcal_from_met(0.0, Some(70.0), 30));
        assert_eq!(0, kcal_from_met(-2.0, Some(70.0), 30));
    }

    #[test]
    fn caps_duration_at_24h() {
        let cap = MAX_DURATION_MINUTES;
        let expected = (8.0 * 70.0 * (cap as f64 / 60.0)).round() as i64;
        assert_eq!(expected, kcal_from_met(8.0, Some(70.0), cap + 1000));
        assert_eq!(expected, kcal_from_met(8.0, Some(70.0), 99_999_999));
    }

    #[test]
    fn handles_low_met_like_sleeping() {
        // 0.95 × 70 × 8 = 532
        assert_eq!(532, kcal_from_met(0.95, Some(70.0), 480));
    }

    #[test]
    fn used_default_weight_flag() {
        assert!(used_default_weight(None));
        assert!(used_default_weight(Some(0.0)));
        assert!(used_default_weight(Some(-10.0)));
        assert!(used_default_weight(Some(f64::NAN)));
        assert!(!used_default_weight(Some(50.0)));
        assert!(!used_default_weight(Some(73.0)));
    }

    #[test]
    fn category_label_known_and_unknown() {
        assert_eq!("Running", category_label("running"));
        assert_eq!("Cardio machines", category_label("cardio_machine"));
        assert_eq!("Yoga, Pilates, mind-body", category_label("mind_body"));
        // Forward-compat: unknown slugs return as-is.
        assert_eq!("aquatics", category_label("aquatics"));
    }

    #[test]
    fn activity_categories_constant_matches_seed() {
        assert_eq!(
            &[
                "running",
                "walking",
                "cycling",
                "swimming",
                "strength",
                "cardio_machine",
                "mind_body",
                "sports",
                "combat",
                "climbing",
                "winter",
                "dance",
                "household",
                "occupation",
                "conditioning",
                "misc",
            ][..],
            ACTIVITY_CATEGORIES,
        );
    }

    fn make_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE activity_catalog (
                id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE,
                category TEXT NOT NULL, met REAL NOT NULL,
                intensity TEXT NOT NULL,
                updated_at TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z'
            );",
        )
        .unwrap();
        conn
    }

    fn sample(id: i64, name: &str, category: &str, met: f64) -> CatalogActivity {
        CatalogActivity {
            id,
            name: name.to_string(),
            category: category.to_string(),
            met,
            intensity: "moderate".to_string(),
        }
    }

    #[test]
    fn upsert_catalog_inserts_then_updates_on_conflict() {
        let conn = make_db();
        let rows = vec![
            sample(1, "Running, 6 mph", "running", 9.8),
            sample(2, "Cycling", "cycling", 8.0),
        ];
        let n = upsert_catalog(&conn, &rows, "2026-05-07T00:00:00Z").unwrap();
        assert_eq!(2, n);

        let mut updated = rows.clone();
        updated[0].met = 10.0; // pretend the curator bumped the MET
        upsert_catalog(&conn, &updated, "2026-05-08T00:00:00Z").unwrap();

        let r = catalog_by_id(&conn, 1).unwrap().unwrap();
        assert_eq!(10.0, r.met);
    }

    #[test]
    fn search_catalog_filters_by_name_and_category() {
        let conn = make_db();
        upsert_catalog(
            &conn,
            &[
                sample(1, "Running, 6 mph", "running", 9.8),
                sample(2, "Cycling, leisure", "cycling", 4.0),
                sample(3, "Running, 10 mph", "running", 14.5),
            ],
            "now",
        )
        .unwrap();

        let all = search_catalog(&conn, None, None, 50).unwrap();
        assert_eq!(3, all.len());
        // Sorted alphabetically: Cycling first.
        assert_eq!("Cycling, leisure", all[0].name);

        let running = search_catalog(&conn, Some("running"), None, 50).unwrap();
        assert_eq!(2, running.len());

        let by_cat = search_catalog(&conn, None, Some("cycling"), 50).unwrap();
        assert_eq!(1, by_cat.len());

        let combined = search_catalog(&conn, Some("6 mph"), Some("running"), 50).unwrap();
        assert_eq!(1, combined.len());
        assert_eq!("Running, 6 mph", combined[0].name);
    }

    #[test]
    fn search_catalog_clamps_limit() {
        let conn = make_db();
        let rows: Vec<CatalogActivity> = (1..=10)
            .map(|i| sample(i, &format!("X{:02}", i), "misc", 1.0))
            .collect();
        upsert_catalog(&conn, &rows, "now").unwrap();
        // 0/-1 clamp to 1.
        let r = search_catalog(&conn, None, None, 0).unwrap();
        assert_eq!(1, r.len());
        // Above ceiling: still works (just returns all rows).
        let r = search_catalog(&conn, None, None, 9999).unwrap();
        assert_eq!(10, r.len());
    }

    #[test]
    fn search_catalog_can_return_all_of_the_bundled_activities() {
        let conn = make_db();
        let bundled = bundled_catalog();
        upsert_catalog(&conn, &bundled, "now").unwrap();
        let r = search_catalog(&conn, None, None, 1000).unwrap();
        assert_eq!(bundled.len(), r.len());
    }

    #[test]
    fn catalog_by_id_returns_none_for_missing_or_invalid_id() {
        let conn = make_db();
        upsert_catalog(&conn, &[sample(1, "X", "misc", 1.0)], "now").unwrap();
        assert_eq!(Some(1), catalog_by_id(&conn, 1).unwrap().map(|r| r.id));
        assert!(catalog_by_id(&conn, 999).unwrap().is_none());
        assert!(catalog_by_id(&conn, 0).unwrap().is_none());
        assert!(catalog_by_id(&conn, -3).unwrap().is_none());
    }
}

#[cfg(test)]
mod bundle_tests {
    use super::*;

    /// The bundle is loaded with `expect()` at runtime, so a malformed
    /// JSON would crash the binary at first use. Lock the parse down
    /// in test so a build with a broken bundle never leaves the
    /// developer's machine.
    #[test]
    fn bundled_catalog_parses_and_has_expected_size() {
        let rows = bundled_catalog();
        // Keep this lower bound generous so cosmetic edits (renames,
        // category re-shuffles) don't trip the test, but tight enough
        // to catch a truncated copy.
        assert!(
            rows.len() >= 250,
            "bundled catalog should have ≥250 rows, has {}",
            rows.len()
        );
    }

    #[test]
    fn bundled_catalog_categories_are_in_the_known_set() {
        let known: std::collections::HashSet<&str> = ACTIVITY_CATEGORIES.iter().copied().collect();
        for row in bundled_catalog() {
            assert!(
                known.contains(row.category.as_str()),
                "bundle row id={} has unknown category '{}'",
                row.id,
                row.category,
            );
        }
    }

    #[test]
    fn bundled_catalog_met_values_are_in_compendium_range() {
        for row in bundled_catalog() {
            assert!(
                row.met > 0.0 && row.met <= 25.0,
                "bundle row id={} '{}' has out-of-range met={}",
                row.id,
                row.name,
                row.met,
            );
        }
    }

    #[test]
    fn bundle_seed_into_empty_db_inserts_all_rows() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE activity_catalog (
                id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE,
                category TEXT NOT NULL, met REAL NOT NULL,
                intensity TEXT NOT NULL,
                updated_at TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z'
            );",
        )
        .unwrap();
        let n = seed_bundled_catalog_if_empty(&conn).unwrap();
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM activity_catalog", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n as i64, rows);
        assert!(rows >= 250);
    }

    #[test]
    fn bundle_seed_is_a_no_op_when_table_already_populated() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE activity_catalog (
                id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE,
                category TEXT NOT NULL, met REAL NOT NULL,
                intensity TEXT NOT NULL,
                updated_at TEXT NOT NULL DEFAULT '1970-01-01T00:00:00Z'
            );
            INSERT INTO activity_catalog (id, name, category, met, intensity)
                VALUES (1, 'Existing row', 'misc', 1.5, 'light');",
        )
        .unwrap();
        let n = seed_bundled_catalog_if_empty(&conn).unwrap();
        assert_eq!(0, n);
        let preserved: f64 = conn
            .query_row("SELECT met FROM activity_catalog WHERE id = 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(1.5, preserved);
    }
}

#[cfg(test)]
mod postgrest_shape_tests {
    use super::*;

    #[test]
    fn deserializes_postgrest_shape_with_extra_fields() {
        let s = r#"[{"id":1,"name":"R","category":"running","met":6.00,"intensity":"moderate","created_at":"2026-05-07T16:41:14.431842+00:00","updated_at":"2026-05-07T16:41:14.431842+00:00"}]"#;
        let rows: Vec<CatalogActivity> = serde_json::from_str(s).unwrap();
        assert_eq!(1, rows.len());
        assert_eq!(6.0, rows[0].met);
    }
}
