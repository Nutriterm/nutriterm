use nutriterm::db::Database;
use nutriterm::search::FoodSearch;
use rusqlite::params;

const STAPLES: &[(i64, &str, &str)] = &[
    (169018, "APPLEBEE'S, chili", "sr_legacy"),
    (169020, "APPLEBEE'S, coleslaw", "sr_legacy"),
    (171689, "Apples, raw, without skin", "sr_legacy"),
    (171691, "Apples, dried, sulfured, uncooked", "sr_legacy"),
    (179138, "Applesauce, regular", "fndds"),
    (168446, "Potato flour", "sr_legacy"),
    (170092, "Potato pancakes", "sr_legacy"),
    (170032, "Potatoes, raw, skin", "sr_legacy"),
    (170026, "Potatoes, flesh and skin, raw", "sr_legacy"),
    (170461, "Tomato powder", "sr_legacy"),
    (168567, "Tomatoes, sun-dried", "sr_legacy"),
    (170456, "Tomatoes, green, raw", "sr_legacy"),
    (169103, "Orange peel, raw", "sr_legacy"),
    (169918, "Oranges, raw, Florida", "sr_legacy"),
    (169099, "Orange juice, canned, unsweetened", "sr_legacy"),
    (
        174869,
        "Strawberry-flavor beverage mix, powder",
        "sr_legacy",
    ),
    (167762, "Strawberries, raw", "sr_legacy"),
    (168758, "Toppings, strawberry", "sr_legacy"),
    (167807, "Cherry juice, tart", "sr_legacy"),
    (171719, "Cherries, sweet, raw", "sr_legacy"),
    (173240, "Pie, fried pies, cherry", "sr_legacy"),
    (170500, "Carrot, dehydrated", "sr_legacy"),
    (170393, "Carrots, raw", "sr_legacy"),
    (170491, "Carrot juice, canned", "sr_legacy"),
    (171665, "Cereals, WHEATENA, dry", "sr_legacy"),
    (169075, "Cereals ready-to-eat, ALPEN", "sr_legacy"),
    (173900, "Cereals, CREAM OF RICE, dry", "sr_legacy"),
    (173916, "Cereals, farina, unenriched, dry", "sr_legacy"),
    (170882, "Milk, sheep, fluid", "sr_legacy"),
    (171274, "Milk, buttermilk, dried", "sr_legacy"),
    (170884, "Milk shakes, thick vanilla", "sr_legacy"),
    (173428, "Egg, yolk, dried", "sr_legacy"),
    (172188, "Egg, whole, dried", "sr_legacy"),
    (171258, "Eggnog", "sr_legacy"),
    (173429, "Egg substitute, powder", "sr_legacy"),
    (169904, "Eggs, scrambled, frozen mixture", "sr_legacy"),
    (
        169712,
        "Rice, white, steamed, Chinese restaurant",
        "sr_legacy",
    ),
    (169713, "Rice bran, crude", "sr_legacy"),
    (173161, "Rice crackers", "sr_legacy"),
    (173944, "Bananas, raw", "sr_legacy"),
    (173945, "Bananas, dehydrated, or banana powder", "sr_legacy"),
    (169394, "Pepper, banana, raw", "sr_legacy"),
    (179122, "Banana chips", "fndds"),
    (
        171445,
        "Chicken, broiler, rotisserie, BBQ, breast, meat only",
        "sr_legacy",
    ),
    (
        171474,
        "Chicken, broilers or fryers, breast, meat and skin, raw",
        "sr_legacy",
    ),
    (174608, "Chicken breast, roll, oven-roasted", "sr_legacy"),
    (173858, "Chicken spread", "sr_legacy"),
    (169886, "Chicken, meatless", "sr_legacy"),
    (170304, "CHICK-FIL-A, hash browns", "sr_legacy"),
    (174288, "Chickpea flour (besan)", "sr_legacy"),
    (167737, "Oil, corn, peanut, and olive", "sr_legacy"),
    (171413, "Oil, olive, salad or cooking", "sr_legacy"),
    (
        171443,
        "Mayonnaise, reduced fat, with olive oil",
        "sr_legacy",
    ),
    (180108, "Olive oil", "fndds"),
    (
        172095,
        "Pizza, meat topping, thick crust, frozen, cooked",
        "sr_legacy",
    ),
    (
        170373,
        "Pizza, cheese topping, thin crust, frozen, cooked",
        "sr_legacy",
    ),
    (168957, "Pizza rolls, frozen, unprepared", "sr_legacy"),
    (
        172041,
        "PIZZA HUT 12\" Cheese Pizza, Pan Crust",
        "sr_legacy",
    ),
    (171505, "Turkey, Ground, raw", "sr_legacy"),
    (171506, "Turkey, Ground, cooked", "sr_legacy"),
    (
        171103,
        "Turkey sticks, breaded, battered, fried",
        "sr_legacy",
    ),
    (172941, "Turkey breast, sliced, prepackaged", "sr_legacy"),
];

/// A database holding `rows` (id, name, source) as a downloaded
/// catalog does, with the search index built.
fn catalog(rows: &[(i64, &str, &str)]) -> Database {
    let db = Database::open_in_memory().unwrap();
    add_foods(&db, rows);
    db
}

fn add_foods(db: &Database, rows: &[(i64, &str, &str)]) {
    let tx = db.conn().unchecked_transaction().unwrap();
    for (id, description, source) in rows {
        tx.execute(
            "INSERT OR IGNORE INTO food_sources (code, name) VALUES (?1, ?1)",
            params![source],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO foods (id, description, brand, is_custom, is_recipe, source_id)
             VALUES (?1, ?2, ?3, 0, 0, (SELECT id FROM food_sources WHERE code = ?4))",
            params![
                id,
                description,
                (*source == "branded").then_some("BRAND"),
                source
            ],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    db.rebuild_fts_index().unwrap();
}

/// The first `n` names `query` lists, as `nutriterm search` prints them.
fn top(db: &Database, query: &str, n: usize) -> Vec<String> {
    FoodSearch::new()
        .rank(query, db.search_foods(query, 50), n)
        .into_iter()
        .map(|r| r.description)
        .collect()
}

#[test]
fn staples_find_the_food_itself_first() {
    let db = catalog(STAPLES);
    for (query, expected) in [
        ("apple", "Apples, raw, without skin"),
        ("potato", "Potatoes, raw, skin"),
        ("tomato", "Tomatoes, green, raw"),
        ("orange", "Oranges, raw, Florida"),
        ("strawberry", "Strawberries, raw"),
        ("cherry", "Cherries, sweet, raw"),
        ("carrot", "Carrots, raw"),
    ] {
        assert_eq!(top(&db, query, 1), vec![expected], "query {query:?}");
    }
}

#[test]
fn a_word_ending_in_y_matches_its_plural_alongside_other_words() {
    // "cherry" also matches "cherries"; a query with more words must
    // still be valid full-text syntax, not fall back to a LIKE that
    // only matches names starting with the whole query.
    let db = catalog(STAPLES);
    assert_eq!(top(&db, "cherry pie", 1), vec!["Pie, fried pies, cherry"]);
    assert_eq!(
        top(&db, "toppings strawberry", 1),
        vec!["Toppings, strawberry"]
    );
    assert_eq!(top(&db, "cherry sweet", 1), vec!["Cherries, sweet, raw"]);
}

#[test]
fn cereal_lists_the_comma_segment_rows_before_cereals_ready_to_eat() {
    let db = catalog(STAPLES);
    assert_eq!(
        top(&db, "cereal", 4),
        vec![
            "Cereals, WHEATENA, dry",
            "Cereals, CREAM OF RICE, dry",
            "Cereals, farina, unenriched, dry",
            "Cereals ready-to-eat, ALPEN",
        ]
    );
}

#[test]
fn staples_favor_the_named_food_over_related_products() {
    let db = catalog(STAPLES);
    for (query, expected) in [
        ("milk", "Milk, sheep, fluid"),
        ("egg", "Egg, yolk, dried"),
        ("rice", "Rice, white, steamed, Chinese restaurant"),
        ("banana", "Bananas, raw"),
        (
            "chicken breast",
            "Chicken, broilers or fryers, breast, meat and skin, raw",
        ),
        ("pizza", "Pizza, meat topping, thick crust, frozen, cooked"),
        ("turkey", "Turkey, Ground, raw"),
    ] {
        assert_eq!(top(&db, query, 1), vec![expected], "query {query:?}");
    }
}

#[test]
fn olive_oil_comes_before_blends_and_dishes_even_with_a_small_limit() {
    let db = catalog(STAPLES);
    assert_eq!(db.search_foods("Olive Oil", 1)[0].0, 171413);
    assert_eq!(
        top(&db, "olive oil", 4),
        vec![
            "Oil, olive, salad or cooking",
            "Olive oil",
            "Oil, corn, peanut, and olive",
            "Mayonnaise, reduced fat, with olive oil",
        ]
    );
}

#[test]
fn completed_words_do_not_match_unrelated_prefixes() {
    let db = catalog(&[
        (
            1,
            "Babyfood, cereal, oatmeal, prepared with whole milk",
            "sr_legacy",
        ),
        (2, "Oat milk", "branded"),
        (3, "Egg, whole, raw, fresh", "sr_legacy"),
        (4, "Eggs, scrambled, frozen mixture", "sr_legacy"),
    ]);
    assert_eq!(top(&db, "oat milk", 3), vec!["Oat milk"]);
    assert_eq!(top(&db, "oat mi", 3), vec!["Oat milk"]);
    assert_eq!(top(&db, "eggs", 1), vec!["Egg, whole, raw, fresh"]);
}

#[test]
fn a_partial_word_prefers_the_longer_word_over_a_hyphenated_brand() {
    // "chick" is usually "chicken" half typed; CHICK-FIL-A counts as one
    // longer word.
    let db = catalog(STAPLES);
    assert_eq!(
        top(&db, "chick", 2),
        vec!["Chicken spread", "Chicken, meatless"]
    );
}

#[test]
fn egg_lists_the_word_or_plural_then_more_words_then_a_longer_word() {
    let db = catalog(STAPLES);
    assert_eq!(
        top(&db, "egg", 5),
        vec![
            "Egg, yolk, dried",
            "Egg, whole, dried",
            "Eggs, scrambled, frozen mixture",
            "Egg substitute, powder",
            "Eggnog",
        ]
    );
}

#[test]
fn sr_legacy_beats_branded_names_that_repeat_the_word() {
    // Branded names repeat the word ("BLUEBERRY MUFFIN, BLUEBERRY"),
    // which doubles their BM25 score; FNDDS sits between the two.
    let db = catalog(&[
        (167759, "Blueberries, raw", "sr_legacy"),
        (900001, "BLUEBERRY MUFFIN, BLUEBERRY", "branded"),
        (900002, "BLUEBERRY PIE, BLUEBERRY", "branded"),
        (900003, "BLUEBERRY JAM, BLUEBERRY", "branded"),
        (178000, "Pizza, cheese, regular crust", "fndds"),
        (900004, "PIZZA, FROZEN", "branded"),
    ]);
    assert_eq!(top(&db, "blueberry", 1), vec!["Blueberries, raw"]);
    assert_eq!(
        top(&db, "pizza", 2),
        vec!["Pizza, cheese, regular crust", "PIZZA, FROZEN"]
    );
}

#[test]
fn the_ranked_pool_keeps_the_canonical_row_and_the_exact_branded_name() {
    // Thousands of branded matches: BM25 ranks the long SR Legacy row
    // below every snack, so only the low-id half of the pool brings it
    // in; the short branded "BANANA" has the highest id, so only the
    // BM25 half does. Ordering by BM25 with LIMIT kept only snacks and
    // "BANANA".
    let db = Database::open_in_memory().unwrap();
    let snacks: Vec<(i64, String)> = (0..5000)
        .map(|i| (300_000 + i, format!("BANANA SNACK MIX VARIETY {i}")))
        .collect();
    let mut rows: Vec<(i64, &str, &str)> = snacks
        .iter()
        .map(|(id, name)| (*id, name.as_str(), "branded"))
        .collect();
    let canonical =
        "Bananas, overripe, mashed, frozen, unsweetened, for baking, smoothies and breads";
    rows.push((900_000, "BANANA", "branded"));
    rows.push((100_050, canonical, "sr_legacy"));
    add_foods(&db, &rows);

    assert_eq!(top(&db, "banana", 3)[..2], [canonical, "BANANA"]);
}

/// Real SR Legacy rows for the staples the name pool brings in (and
/// "flour", which no SR Legacy or FNDDS name starts with).
const NAMED: &[(i64, &str, &str)] = &[
    (168149, "Fish, mackerel, salted", "sr_legacy"),
    (170543, "Taro, cooked, with salt", "sr_legacy"),
    (173468, "Salt, table", "sr_legacy"),
    (174972, "Cookies, sugar, refrigerated dough", "sr_legacy"),
    (168833, "Sugars, brown", "sr_legacy"),
    (169655, "Sugars, granulated", "sr_legacy"),
    (170931, "Spices, pepper, black", "sr_legacy"),
    (169394, "Pepper, banana, raw", "sr_legacy"),
    (170108, "Peppers, sweet, red, raw", "sr_legacy"),
    (173410, "Butter, salted", "sr_legacy"),
    (173430, "Butter, without salt", "sr_legacy"),
    (173577, "Fish oil, cod liver", "sr_legacy"),
    (171413, "Oil, olive, salad or cooking", "sr_legacy"),
    (173576, "Oil, oat", "sr_legacy"),
    (168446, "Potato flour", "sr_legacy"),
    (
        168894,
        "Wheat flour, white, all-purpose, enriched, bleached",
        "sr_legacy",
    ),
    (173755, "Carob flour", "sr_legacy"),
];

/// `NAMED` behind both halves of the pool, as "Salt, table" is on the
/// real catalog: 500 SR Legacy rows with lower ids mention each word
/// (the lowest ids), and 501 short branded names per word beat the
/// foods on BM25.
fn crowded_catalog() -> Database {
    let db = Database::open_in_memory().unwrap();
    let mut names: Vec<(i64, String, &str)> = (0..500)
        .map(|i| {
            (
                100_000 + i,
                format!("Stew, with salt, sugar, pepper, butter and oil, recipe {i}"),
                "sr_legacy",
            )
        })
        .collect();
    for (k, word) in ["SALT", "SUGAR", "PEPPER", "BUTTER", "OIL"]
        .iter()
        .enumerate()
    {
        for i in 0..=500 {
            names.push((
                300_000 + 1000 * k as i64 + i,
                format!("{word} {word}"),
                "branded",
            ));
        }
    }
    let mut rows: Vec<(i64, &str, &str)> = names
        .iter()
        .map(|(id, n, s)| (*id, n.as_str(), *s))
        .collect();
    rows.extend_from_slice(NAMED);
    add_foods(&db, &rows);
    db
}

#[test]
fn a_name_that_starts_with_the_word_reaches_the_pool() {
    // "salt" listed "Fish, mackerel, salted" first: "Salt, table" was in
    // neither half of the pool.
    let db = crowded_catalog();
    for (query, expected) in [
        ("salt", "Salt, table"),
        ("sugar", "Sugars, brown"),
        ("pepper", "Pepper, banana, raw"),
        ("butter", "Butter, salted"),
        ("oil", "Oil, oat"),
    ] {
        assert_eq!(top(&db, query, 1), vec![expected], "query {query:?}");
    }
    assert_eq!(
        top(&db, "pepper", 2),
        vec!["Pepper, banana, raw", "Peppers, sweet, red, raw"]
    );
    assert_eq!(
        top(&db, "sugar", 2),
        vec!["Sugars, brown", "Sugars, granulated"]
    );
    assert_eq!(
        top(&db, "butter", 2),
        vec!["Butter, salted", "Butter, without salt"]
    );
    // A row both the BM25 and the name pool hold ("SALT SALT") is
    // listed once.
    let ids: Vec<i64> = db.search_foods("salt", 2000).iter().map(|r| r.0).collect();
    assert!(ids.contains(&300_000));
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), ids.len());
}

#[test]
fn flour_lists_the_shortest_name_holding_it_first_as_before() {
    let db = crowded_catalog();
    assert_eq!(
        top(&db, "flour", 3),
        vec![
            "Carob flour",
            "Potato flour",
            "Wheat flour, white, all-purpose, enriched, bleached"
        ]
    );
}

#[test]
fn custom_foods_come_first_in_ranked_results() {
    let db = catalog(STAPLES);
    db.conn()
        .execute(
            "INSERT INTO foods (id, description, is_custom, is_recipe)
             VALUES (-5, 'Smoothie, cherry, homemade', 1, 0)",
            [],
        )
        .unwrap();
    db.rebuild_fts_index().unwrap();
    assert_eq!(
        top(&db, "cherry", 2),
        vec!["Smoothie, cherry, homemade", "Cherries, sweet, raw"]
    );
}

#[test]
fn a_short_query_ranks_the_same_way() {
    // Words under three letters go through a LIKE scan instead of the
    // index; its matches are ranked like the others, source first.
    let db = catalog(&[
        (
            171103,
            "Turkey sticks, breaded, battered, fried",
            "sr_legacy",
        ),
        (900_010, "TURKEY BACON", "branded"),
    ]);
    assert_eq!(
        top(&db, "tu", 2),
        vec!["Turkey sticks, breaded, battered, fried", "TURKEY BACON"]
    );
}
