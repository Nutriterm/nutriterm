//! A search gives the same foods in the same order as one plain SQL
//! statement, which is slow and easy to follow.

use super::*;
use std::time::{Duration, Instant};

/// The search as it was before it was made faster. Don't speed this one up.
fn plain_search(db: &Database, query: &str, limit: usize) -> Vec<Hit> {
    const SEARCH_POOL: i64 = 500;
    const NAME_POOL: i64 = 20;
    // Binds: ?3 the first word, ?5 its ies plural or NULL.
    const SEARCH_ORDER: &str = "
        CASE WHEN f.id < 0 THEN 0
             WHEN s.code = 'sr_legacy' THEN 1
             WHEN s.code = 'fndds' THEN 2
             WHEN s.code = 'branded' THEN 3
             ELSE 4 END,
        CASE
          WHEN lower(substr(f.description, 1, instr(f.description || ',', ',') - 1))
               IN (?3, ?3 || 's', ?3 || 'es', ?5) THEN 0
          WHEN lower(f.description) LIKE ?3 || ' %'
            OR lower(f.description) LIKE ?3 || 's %'
            OR lower(f.description) LIKE ?3 || 'es %'
            OR lower(f.description) LIKE ?5 || ' %' THEN 1
          WHEN lower(f.description) LIKE ?3 || '%' THEN 2
          ELSE 3
        END,
        length(f.description)";
    let trimmed = query.trim();
    if trimmed.len() < 2 || limit == 0 {
        return Vec::new();
    }
    if let Some((gtin, other)) = crate::barcode::typed_codes(trimmed) {
        return crate::barcode::matches(&db.conn, &gtin, other.as_deref(), limit)
            .unwrap_or_default();
    }
    let terms: Vec<String> = trimmed
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '‐' | '‑' | '–'))
        .map(|t| {
            t.chars()
                .filter(|c| c.is_alphanumeric() || *c == '\'')
                .collect::<String>()
                .to_ascii_lowercase()
        })
        .filter(|t| t.chars().any(char::is_alphanumeric))
        .collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let first_word = terms[0]
        .split('\'')
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    let ies_plural = first_word.strip_suffix('y').map(|s| format!("{s}ies"));
    let row_to_hit = |row: &rusqlite::Row| -> rusqlite::Result<Hit> {
        let brand: Option<String> = row.get(2)?;
        Ok((row.get(0)?, row.get(1)?, brand.filter(|b| !b.is_empty())))
    };
    if terms.len() > 1 || terms[0].len() >= 3 {
        let fts_query = terms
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
            .join(" AND ");
        let name_query = format!(
            "{{description}} : ({}) AND {fts_query}",
            word_forms(first_word)
                .iter()
                .map(|w| format!("^\"{w}\""))
                .collect::<Vec<_>>()
                .join(" OR ")
        );
        let sql = format!(
            "WITH low AS MATERIALIZED (
               SELECT rowid AS id, rank AS bm25 FROM foods_fts
               WHERE foods_fts MATCH ?1 ORDER BY rowid LIMIT ?4
             ),
             hits AS (
               SELECT id, min(bm25) AS bm25 FROM (
                 SELECT * FROM low
                 UNION ALL
                 SELECT * FROM (
                   SELECT rowid AS id, rank AS bm25 FROM foods_fts
                   WHERE foods_fts MATCH ?1 AND rowid > (SELECT max(id) FROM low)
                   ORDER BY rank LIMIT ?4)
                 UNION ALL
                 SELECT * FROM (
                   SELECT rowid AS id, 0 AS bm25 FROM foods_fts
                   WHERE foods_fts MATCH ?6 AND rowid > (SELECT max(id) FROM low)
                   ORDER BY rowid LIMIT {NAME_POOL}))
               GROUP BY id
             )
             SELECT f.id, f.description, f.brand
             FROM hits
             JOIN foods f ON f.id = hits.id
             LEFT JOIN food_sources s ON s.id = f.source_id
             WHERE f.deleted_at IS NULL
             ORDER BY {SEARCH_ORDER}, hits.bm25, f.id
             LIMIT ?2"
        );
        if let Ok(mut stmt) = db.conn.prepare_cached(&sql) {
            if let Ok(rows) = stmt.query_map(
                params![
                    fts_query,
                    SEARCH_POOL * 2 + NAME_POOL,
                    first_word,
                    SEARCH_POOL,
                    ies_plural,
                    name_query
                ],
                row_to_hit,
            ) {
                let mut results: Vec<_> = rows.filter_map(|r| r.ok()).collect();
                if !results.is_empty() {
                    prioritize_local(&mut results, &terms);
                    results.truncate(limit);
                    return results;
                }
            }
        }
    }
    let sql = format!(
        "SELECT f.id, f.description, f.brand
         FROM (SELECT id FROM foods
               WHERE description LIKE ?1 AND deleted_at IS NULL
               ORDER BY id LIMIT ?4) hits
         JOIN foods f ON f.id = hits.id
         LEFT JOIN food_sources s ON s.id = f.source_id
         ORDER BY {SEARCH_ORDER}, f.id
         LIMIT ?2"
    );
    let mut stmt = db.conn.prepare_cached(&sql).unwrap();
    let rows = stmt.query_map(
        params![
            format!("{trimmed}%"),
            limit as i64,
            first_word,
            SEARCH_POOL,
            ies_plural
        ],
        row_to_hit,
    );
    rows.unwrap().filter_map(|r| r.ok()).collect()
}

/// Repeatable random numbers.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.roll() % n as u64) as usize
    }

    fn percent(&mut self, chance: usize) -> bool {
        self.below(100) < chance
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len())]
    }
}

/// The most used words of food labels, roughly by how often they appear. The
/// ones with accents, digits, marks and FTS5 operators are there to be found.
const COMMON: &str = "chocolate organic cheese chicken with cream and sauce milk natural
    butter original bar whole vanilla fruit mix juice beef cookies salt snack rice potato chips
    ice free protein almond red bread sweet black pepper white orange apple honey dark peanut
    garlic low-fat roasted wheat soup oil tomato bean green sugar strawberry yogurt lemon beans
    corn spicy turkey pork flavored cheddar seasoning coffee tea mini crackers sliced pasta berry
    cherry coconut classic smoked dressing onion drink pizza dried candy grain fat sausage water
    raw granola caramel cinnamon salad oats gluten-free breakfast 100% cake crispy light nuts
    italian banana raspberry blueberry hot egg frozen ground lime style mango salsa mixed olive
    syrup fresh sea extra chips crunchy sour 2% bites cereal peach cranberry tortilla ginger ham
    powder spread vegetable boneless soda breast pumpkin noodles chili chopped spinach bacon
    cashew baked jalapeño blend lite shrimp fish cup kids cookie apples steak pie squares pieces
    salmon walnuts mustard blue parmesan maple grape ranch mozzarella stuffed wings pack premium
    waffles kale carrots broccoli vinegar crème açaí purée rosé jalapeños 7up 3.25% l'orange
    children's farmer's baker's for in of no the a de la or not near stir-fry half & chia hummus
    pecan pretzel lentil chickpea chickpeas chick chicks cherries berries strawberries tomatoes
    potatoes eggs breads browns brown bran brie broth brisket brew brewed oat oatmeal glass grass
    asparagus citrus molasses swiss kiwis celery barley cauliflower zucchini kombucha quinoa";

/// `size` foods as a large optional catalog has them: tens of thousands of
/// words, a few of them on every tenth label and most of them on one or two.
fn add_labels(db: &Database, size: usize) -> Result<()> {
    let mut dice = Dice(1);
    let mut words: Vec<String> = COMMON.split_whitespace().map(str::to_owned).collect();
    let heads = "b br bl c ch cr cl d dr f fl fr g gr h j k l m n p ph pl pr qu r s sh sl sp st str t th tr v w y z";
    let heads: Vec<&str> = heads.split(' ').collect();
    let middles = ["a", "e", "i", "o", "u", "ea", "ee", "ai", "oo", "ou", "ie"];
    let ends = [
        "", "n", "r", "s", "t", "l", "ck", "m", "nd", "st", "ll", "x", "p",
    ];
    while words.len() < 36_000 {
        let mut word = String::new();
        for _ in 0..2 + dice.below(3) {
            word += dice.pick(&heads);
            word += dice.pick(&middles);
        }
        word += dice.pick(&ends);
        words.push(word);
    }
    // How often a word is used falls with its place in the list.
    let mut total = 0.0;
    let reach: Vec<f64> = (0..words.len())
        .map(|place| {
            total += 1.0 / (place as f64 + 11.0);
            total
        })
        .collect();
    let brands: Vec<String> = (0..9_000)
        .map(|_| {
            let mut brand = words[200 + dice.below(12_000)].clone();
            for _ in 0..dice.below(3) {
                brand += " ";
                brand += match dice.below(6) {
                    0 => "farms",
                    1 => "foods",
                    2 => "brand",
                    3 => "kitchen's",
                    _ => dice.pick(&words[..4_000]).as_str(),
                };
            }
            brand
        })
        .collect();
    let sources = [
        db.get_or_create_source("branded", "Synthetic labels", None)?,
        db.get_or_create_source("off", "Synthetic scans", None)?,
    ];
    let lengths = [
        1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 6, 7, 7, 8, 9, 11, 14,
    ];
    let tx = db.conn.unchecked_transaction()?;
    let mut insert = tx.prepare(
        "INSERT INTO foods (id, description, brand, source_id, source_food_id, deleted_at)
         VALUES (?1, ?2, ?3, ?4, ?1, ?5)",
    )?;
    let scans = size * 3 / 5;
    for n in 0..size {
        let mut name = String::new();
        for i in 0..*dice.pick(&lengths) {
            let at = (dice.roll() as f64 / u64::MAX as f64) * total;
            let word = &words[reach.partition_point(|r| *r < at).min(words.len() - 1)];
            if i > 0 {
                name += if i < 4 && dice.percent(15) { ", " } else { " " };
            }
            name += word;
        }
        let (a, b) = (dice.below(brands.len()), dice.below(brands.len()));
        let brand = (!dice.percent(4)).then(|| brands[a * b / brands.len()].as_str());
        // USDA prints labels in capitals. Open Food Facts adds the brand.
        if n < scans {
            name = name.to_uppercase();
        } else if let Some(brand) = brand {
            name = format!("{name} ({brand})");
        }
        insert.execute(params![
            3_000_000 + n as i64,
            name,
            brand,
            sources[usize::from(n >= scans)],
            dice.percent(1).then_some("2026-01-01T00:00:00Z"),
        ])?;
    }
    drop(insert);
    tx.commit()?;
    Ok(())
}

/// `size` foods made of only 24 words, so that every word is on a sixth of
/// them, with a brand that starts like one of the words.
fn add_repeating_labels(db: &Database, size: usize) -> Result<()> {
    let words = "chicken milk organic roasted salted dark chocolate yogurt vanilla bread wheat \
        cheddar cheese rice beans sauce tomato crunchy honey almond protein bar soup breast";
    let words: Vec<&str> = words.split(' ').collect();
    let source = db.get_or_create_source("branded", "Repeating labels", None)?;
    let tx = db.conn.unchecked_transaction()?;
    let mut insert = tx.prepare(
        "INSERT INTO foods (id, description, brand, source_id, source_food_id)
         VALUES (?1, ?2, ?3, ?4, ?1)",
    )?;
    for n in 0..size {
        let word = |step: usize| words[(n / step + n * step) % words.len()];
        insert.execute(params![
            10_000_000 + n as i64,
            format!("{} {} {} {}", word(1), word(7), word(31), word(131)),
            format!("Brand {}", n % 4000),
            source
        ])?;
    }
    drop(insert);
    tx.commit()?;
    Ok(())
}

/// The user's own foods, some of them removed again, after the index was
/// built: one by the user, one by another device's sync.
fn add_own_foods(db: &Database) -> Result<()> {
    let names = "Chicken soup|Milk|My chocolate bar|Mum's crème brûlée|Oat milk latte|Bread, brown\
        |Chicken|NEAR beer|Rice AND beans|50% dark_chocolate|Chocolate milk|Ch|Bar|Dried cherries";
    for name in names.split('|') {
        db.create_custom_food(name, 100.0, 1.0, 2.0, 3.0)?;
    }
    let removed = db.create_custom_food("Removed chicken", 1.0, 1.0, 1.0, 0.0)?;
    db.delete_custom_food(removed)?;
    let hidden = db.create_custom_food("Hidden milk chocolate", 1.0, 1.0, 1.0, 0.0)?;
    db.conn.execute(
        "UPDATE foods SET deleted_at = '2026-01-01T00:00:00Z' WHERE id = ?1",
        [hidden],
    )?;
    let labelled = db.create_custom_food("Scanned milk", 1.0, 1.0, 1.0, 0.0)?;
    crate::barcode::assign(&db.conn, labelled, "00036000291452")
}

/// Searches between bars: common and unfinished words, marks that mean
/// something to FTS5, LIKE or SQL, barcodes, and nonsense.
const TYPED: &str = r#"| |a|ch|CH|Mi|mi|zz|é|cr|crè|crème|creme|CRÈME|açaí|acai|jalapeno|jalapeño p|purée
chicken|chickens|chick|chi|milk|milk c|chicken b|chicken br|chicken bre|chicken breast|s b|a a|b|a b c
dark chocolate|chocolate dark|chocolate chocolate|oat milk|whole milk 3.25%|2%|100% whole|100 %|%|%%|_
__|c%|c_i|%mi|50%|50% dark_|"|""|"chicken"|"chicken|chicken"|'|''|children's|childrens|farmer's c
kitchen's|'s|o'|l'orange|AND|and|NOT|not chicken|OR|near|NEAR(chicken milk)|NEAR/2|chicken AND milk
chicken OR milk|chicken NOT milk|chicken*|*|chi*|^chicken|(chicken|chicken)|description:chicken
{brand}: x|-chicken|chicken - milk|chicken-|low-fat|low–fat milk|stir-fry|low fat|+|chicken + milk|a+b
;|--|'; DROP TABLE foods; --|036000291452|0036000291452|4006381333931|96385074|7up|7|77|brand|brand 1
brand 12|b 1|farms|foods|rice and beans|beans and rice c|zzzz|zzzz milk|milk zzzz|zz milk|chicken zz
ß|ßß|中文|中|🍎|🍎🍎|chicken 🍎|  milk  |milk, whole|Chocolate, dark|berries|berry|cherries|cherry
swiss|glass|glasses|asparagus|bus|eggs|egg|tomatoes|tomatoe|potato|ies|ys|sss|oil, olive|olive oil|in
in oil|the|with cheese|with cheese and c|yellow chicken|beef raw|raw beef|broccoli raw|nfs|ns as to fat
Includes foods for USDA|vitamin c|vitamin d3|u|us|usda|chicken chicken chicken chicken|m&m's|mm's"#;

/// The searches above, and more with words from the catalog itself.
fn searches(db: &Database, count: usize) -> Result<Vec<String>> {
    let mut searches: Vec<String> = TYPED.split(['|', '\n']).map(str::to_owned).collect();
    searches.push("milk\tchocolate".into());
    searches.push("\u{10ffff}".into());
    searches.push("milk ".repeat(120));
    searches.push("m".repeat(300));
    let names: Vec<String> = db
        .conn
        .prepare("SELECT description || ' ' || COALESCE(brand, '') FROM foods ORDER BY id")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut dice = Dice(2);
    while searches.len() < count {
        let mut words: Vec<&str> = Vec::new();
        let mut name = dice.pick(&names);
        for _ in 0..*dice.pick(&[1, 1, 1, 2, 2, 2, 3, 3, 4]) {
            // Usually from one label, so that something is found.
            if dice.percent(15) {
                name = dice.pick(&names);
            }
            let all: Vec<&str> = name.split_whitespace().collect();
            words.push(dice.pick(&all));
        }
        let mut search = words.join(" ");
        if dice.percent(60) {
            // Still typing the last word.
            let start = search.rfind(' ').map_or(0, |space| space + 1);
            let letters = search[start..].chars().count();
            let typed = 1 + dice.below(letters);
            let end = search[start..].char_indices().nth(typed);
            search.truncate(end.map_or(search.len(), |(at, _)| start + at));
        }
        if dice.percent(10) {
            search = search.to_lowercase();
        }
        searches.push(search);
    }
    Ok(searches)
}

fn check_same(name: &str, db: &Database, count: usize) -> Result<()> {
    let (mut found, mut long) = (0, 0);
    for (i, query) in searches(db, count)?.iter().enumerate() {
        let limit = [50, 20, 200, 1, 2_000][i % 5];
        let plain = plain_search(db, query, limit);
        assert_eq!(
            db.search_foods(query, limit),
            plain,
            "{name}: {query:?}, first {limit}"
        );
        found += usize::from(!plain.is_empty());
        long += usize::from(plain.len() > SEARCH_POOL);
    }
    // The comparison means nothing when most searches find nothing, or when
    // none has more matches than fit in the pool.
    assert!(found > count / 2, "{name}: only {found} searches found any");
    assert!(long > 0, "{name}: no search filled the pool");
    Ok(())
}

fn with_catalog(size: usize, add: fn(&Database, usize) -> Result<()>) -> Result<Database> {
    let db = Database::open_in_memory()?;
    crate::import::ensure_bundled(&db.conn, true)?;
    add(&db, size)?;
    db.rebuild_fts_index()?;
    add_own_foods(&db)?;
    Ok(db)
}

#[test]
fn a_search_finds_the_same_foods_in_the_same_order() -> Result<()> {
    check_same("built-in", &with_catalog(0, |_, _| Ok(()))?, 700)?;
    check_same("labels", &with_catalog(12_000, add_labels)?, 700)?;
    let repeating = with_catalog(6_000, add_repeating_labels)?;
    check_same("24 words", &repeating, 300)
}

/// The plain search reads all the foods when no name starts with the text, and
/// each word of a longer text five times. The best of many turns, as other
/// programs only ever make one slower.
#[test]
fn a_search_does_not_read_everything_again() -> Result<()> {
    let db = with_catalog(6_000, add_repeating_labels)?;
    for (query, times) in [("zz", 3), ("zzzz", 3), ("chicken b", 1)] {
        let mut best = [Duration::MAX; 2];
        for _ in 0..20 {
            let start = Instant::now();
            plain_search(&db, query, 50);
            best[0] = best[0].min(start.elapsed());
            let start = Instant::now();
            db.search_foods(query, 50);
            best[1] = best[1].min(start.elapsed());
        }
        let [plain, fast] = best;
        assert!(fast * times < plain, "{query}: {fast:?} against {plain:?}");
    }
    Ok(())
}
