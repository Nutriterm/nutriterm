//! Exact GTIN lookup. A package code is a search key, never a food identity.
use anyhow::Result;
use rusqlite::{params, Connection};

fn digits(value: &str) -> Option<String> {
    if value.len() > 48 {
        return None;
    }
    let code: String = value
        .trim()
        .chars()
        .filter(|c| !matches!(c, ' ' | '-'))
        .collect();
    if !matches!(code.len(), 8 | 12 | 13 | 14)
        || !code.bytes().all(|c| c.is_ascii_digit())
        || code.bytes().all(|c| c == b'0')
    {
        return None;
    }
    Some(code)
}

fn checked_gtin(code: &str) -> Option<String> {
    let sum: u32 = code
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, c)| u32::from(c - b'0') * if i % 2 == 0 { 1 } else { 3 })
        .sum();
    sum.is_multiple_of(10).then(|| format!("{code:0>14}"))
}

// Catalogs and sync already carry GTINs. Never expand their EAN-8 codes.
pub(crate) fn normalize(value: &str) -> Option<String> {
    checked_gtin(&digits(value)?)
}

// A keyboard scanner gives no symbology. The same eight digits can be
// both UPC-E and EAN-8. Check each reading independently, as on mobile.
pub(crate) fn typed_codes(value: &str) -> Option<(String, Option<String>)> {
    let code = digits(value)?;
    let gtin = checked_gtin(&code);
    if code.len() == 8 && matches!(code.as_bytes()[0], b'0' | b'1') {
        let expanded = match code.as_bytes()[6] {
            b'0'..=b'2' => format!(
                "{}{}0000{}{}",
                &code[..3],
                &code[6..7],
                &code[3..6],
                &code[7..]
            ),
            b'3' => format!("{}00000{}{}", &code[..4], &code[4..6], &code[7..]),
            b'4' => format!("{}00000{}{}", &code[..5], &code[5..6], &code[7..]),
            _ => format!("{}0000{}", &code[..6], &code[6..]),
        };
        if let Some(upc) = checked_gtin(&expanded) {
            let other = gtin.filter(|candidate| *candidate != upc);
            return Some((upc, other));
        }
    }
    gtin.map(|gtin| (gtin, None))
}

/// Each barcode that the typed digits can be, or none.
pub fn readings(value: &str) -> Vec<String> {
    let codes = typed_codes(value).into_iter();
    let codes = codes.flat_map(|(code, other)| [Some(code), other]);
    codes.flatten().collect()
}

/// Save the expanded UPC-E when both readings are possible. Enter a
/// zero-padded GTIN-14 to explicitly save the EAN-8 instead.
pub fn normalize_typed(value: &str) -> Option<String> {
    typed_codes(value).map(|(primary, _)| primary)
}

// One code per label. Different formulations can legitimately share a code,
// so let the user choose between hits. Run this inside the open transaction.
pub(crate) fn install(db: &Connection) -> Result<()> {
    if db.table_exists(None, "food_barcodes")? {
        return Ok(());
    }
    db.execute_batch(
        "CREATE TABLE food_barcodes (
        food_id INTEGER PRIMARY KEY REFERENCES foods(id) ON DELETE CASCADE,
        gtin TEXT NOT NULL CHECK(length(gtin)=14 AND gtin NOT GLOB '*[^0-9]*')
    );",
    )?;
    // Prior imports kept OFF codes. USDA Branded stored an FDC id instead.
    let mut rows = db.prepare(
        "SELECT id, source_food_id FROM foods
       WHERE source_id=(SELECT id FROM food_sources WHERE code='off')
       AND source_food_id IS NOT NULL AND is_custom=0",
    )?;
    let mut items = rows.query([])?;
    while let Some(row) = items.next()? {
        if let Some(gtin) = normalize(&row.get::<_, String>(1)?) {
            assign(db, row.get(0)?, &gtin)?;
        }
    }
    db.execute_batch("CREATE INDEX by_gtin ON food_barcodes(gtin);")?;
    Ok(())
}

pub(crate) fn assign(db: &Connection, id: i64, gtin: &str) -> Result<()> {
    db.prepare_cached(
        "INSERT INTO food_barcodes(food_id,gtin) VALUES(?1,?2)
       ON CONFLICT(food_id) DO UPDATE SET gtin=excluded.gtin WHERE gtin<>excluded.gtin",
    )?
    .execute(params![id, gtin])?;
    Ok(())
}

pub(crate) fn matches(
    db: &Connection,
    gtin: &str,
    other: Option<&str>,
    limit: usize,
) -> rusqlite::Result<Vec<(i64, String, Option<String>)>> {
    // A portable diary carries its own copy of a branded label. Prefer
    // that copy so the next entry can sync, but keep reformulations.
    let mut stmt = db.prepare_cached(
        "SELECT f.id,f.description,f.brand
       FROM food_barcodes b JOIN foods f ON f.id=b.food_id
       WHERE b.gtin IN (?1,?2) AND f.deleted_at IS NULL
         AND (f.is_custom=1 OR NOT EXISTS (
           SELECT 1 FROM food_barcodes saved JOIN foods c ON c.id=saved.food_id
           WHERE saved.gtin=b.gtin AND c.is_custom=1 AND c.deleted_at IS NULL
             AND NOT EXISTS (
               SELECT nutrient_id,amount FROM food_nutrients WHERE food_id=f.id
               EXCEPT SELECT nutrient_id,amount FROM food_nutrients WHERE food_id=c.id)
             AND NOT EXISTS (
               SELECT nutrient_id,amount FROM food_nutrients WHERE food_id=c.id
               EXCEPT SELECT nutrient_id,amount FROM food_nutrients WHERE food_id=f.id)))
       ORDER BY f.is_custom DESC,CAST(f.source_food_id AS INTEGER) DESC,f.id LIMIT ?3",
    )?;
    let rows = stmt.query_map(
        params![gtin, other, i64::try_from(limit).unwrap_or(i64::MAX)],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    #[test]
    fn preserves_zeroes_and_checks_all_lengths() {
        for code in [
            "96385074",
            "036000291452",
            "4006381333931",
            "10012345000017",
        ] {
            assert_eq!(normalize(code), Some(format!("{code:0>14}")));
        }
        assert_eq!(normalize("0 36000-29145 2"), normalize("00036000291452"));
        for invalid in [
            "",
            "00000000",
            "a036000291452",
            "036000291453",
            "0360002914520",
            "000036000291452",
        ] {
            assert_eq!(normalize(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn typed_barcode_checks_each_upce_expansion_and_keeps_ean8() {
        for (printed, expanded) in [
            ("04252614", "042100005264"),
            ("01234523", "012200003453"),
            ("01234531", "012300000451"),
            ("01234543", "012340000053"),
            ("01234558", "012345000058"),
            ("1 123459 3", "112345000093"),
            ("04963406", "049000006346"),
        ] {
            assert_eq!(normalize_typed(printed), Some(format!("00{expanded}")));
        }
        assert_eq!(
            typed_codes("01234558"),
            Some(("00012345000058".into(), Some("00000001234558".into())))
        );
        assert_eq!(normalize("01234558").as_deref(), Some("00000001234558"));
        assert_eq!(
            typed_codes("00000001234558"),
            Some(("00000001234558".into(), None))
        );
        assert_eq!(
            typed_codes("96385074"),
            Some(("00000096385074".into(), None))
        );
        for invalid in ["04963407", "00000000", "1234567", "milk"] {
            assert!(typed_codes(invalid).is_none());
        }
    }

    #[test]
    fn exact_lookup_handles_multiple_labels_hidden_rows_and_repeat_opens() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().to_path_buf();
        let db = Database::open(Some(&path))?;
        let a = db.create_custom_food("Yogurt", 100., 2., 1., 4.)?;
        let b = db.create_custom_food("Yogurt new label", 80., 2., 1., 4.)?;
        for id in [a, b] {
            assign(db.conn(), id, "00036000291452")?;
        }
        assert_eq!(db.search_foods("036000291452", 1).len(), 1);
        drop(db);
        let db = Database::open(Some(&path))?;
        assert_eq!(db.search_foods("0036000291452", 20).len(), 2);
        db.conn().execute(
            "UPDATE foods SET deleted_at=CURRENT_TIMESTAMP WHERE id=?1",
            [a],
        )?;
        assert_eq!(db.search_foods("00036000291452", 20)[0].0, b);
        assert!(db.search_foods("4006381333931", 20).is_empty());
        Ok(())
    }
}
