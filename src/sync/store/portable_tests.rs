//! Synthetic catalogs only. Each database assigns its own local IDs.
use super::portable::{convert, count, used};
use super::*;
use crate::db::Database;
use crate::sync::{plan, Choices, Report, Resolution};
use chrono::NaiveDate;

const CEREAL: i64 = 40;
const JUICE: i64 = 41;

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2041, 5, 9).unwrap()
}

fn plain() -> Result<Database> {
    let db = Database::open_in_memory()?;
    db.rebuild_fts_index()?;
    initialize(&db.conn)?;
    db.ensure_core_macro_nutrients()?;
    Ok(db)
}

fn product(db: &Database, id: i64, source: &str, external: &str, name: &str) -> Result<()> {
    db.conn.execute(
        "INSERT INTO foods(id,description,brand,source_id,source_food_id)
         VALUES (?1,?2,'Sample Foods',(SELECT id FROM food_sources WHERE code=?3),?4)",
        params![id, name, source, external],
    )?;
    Ok(())
}

fn amounts(db: &Database, food: i64, rows: &[(i64, f64)]) -> Result<()> {
    for (nutrient, amount) in rows {
        db.conn.execute(
            "INSERT INTO food_nutrients(food_id,nutrient_id,amount) VALUES (?1,?2,?3)",
            params![food, nutrient, amount],
        )?;
    }
    Ok(())
}

fn set_amount(db: &Database, food: i64, nutrient: i64, amount: f64) -> Result<()> {
    let changed = db.conn.execute(
        "UPDATE food_nutrients SET amount=?1 WHERE food_id=?2 AND nutrient_id=?3",
        params![amount, food, nutrient],
    )?;
    ensure!(changed == 1, "Missing fixture nutrient");
    Ok(())
}

fn serving(db: &Database, food: i64, unit: &str, grams: f64, name: Option<&str>) -> Result<()> {
    db.conn.execute(
        "INSERT INTO food_portions(food_id,amount,unit,gram_weight,description)
         VALUES (?1,1,?2,?3,?4)",
        params![food, unit, grams, name],
    )?;
    Ok(())
}

// The same two products under different local IDs. Energy in kJ is a
// nutrient that neither the terminal nor the phone has a label for.
fn catalog(offset: i64, reverse: bool) -> Result<Database> {
    let db = plain()?;
    db.conn.execute_batch(
        "INSERT INTO food_sources(code,name) VALUES ('branded','Branded'),
           ('off','Open Food Facts'),('sr_legacy','Bundled');
         INSERT INTO nutrients(id,name,unit)
           VALUES (1062,'Energy','kJ'),(1087,'Calcium, Ca','MG');",
    )?;
    let (cereal, juice, banana) = (CEREAL + offset, JUICE + offset, 90 + offset);
    product(&db, cereal, "branded", "2100001", "Crunchy\u{85}cereal")?;
    crate::barcode::assign(&db.conn, cereal, "00036000291452")?;
    amounts(
        &db,
        cereal,
        &[
            (1008, 371.123_456_789),
            (1003, 0.1 + 0.2),
            (1062, 1552.8),
            (1093, 0.0),
        ],
    )?;
    let mut servings = [(38.5, "1 cup"), (19.25, "half cup")];
    if reverse {
        servings.reverse();
    }
    for (grams, name) in servings {
        serving(&db, cereal, "g", grams, Some(name))?;
    }
    product(&db, juice, "off", "0012345678905", "Pear juice")?;
    amounts(&db, juice, &[(1008, 46.0), (1087, 8.25)])?;
    serving(&db, juice, "ml", 250.0, Some(" "))?;
    product(&db, banana, "sr_legacy", "173944", "Bananas, raw")?;
    amounts(&db, banana, &[(1008, 89.0)])?;
    Ok(db)
}

fn populate(db: &Database, offset: i64) -> Result<()> {
    let (cereal, juice, banana) = (CEREAL + offset, JUICE + offset, 90 + offset);
    db.add_diary_entry(day(), "Breakfast", cereal, 1.5, Some("1 cup"), 57.75)?;
    db.add_diary_entry(day(), "Dinner", banana, 1.0, Some("g"), 118.0)?;
    db.save_day_as_template(day(), "Weekday")?;
    // The juice appears only two recipes deep.
    let base = db.create_recipe("Overnight mix", &[(cereal, 60.0), (juice, 200.0)], 2.0)?;
    let bowl = db.create_recipe("Loaded bowl", &[(base, 130.0), (banana, 50.0)], 1.0)?;
    db.add_diary_entry(day(), "Lunch", bowl, 1.0, Some("serving"), 180.0)?;
    Ok(())
}

fn over_the_wire(records: &Records) -> Result<Records> {
    Ok(serde_json::from_slice(&serde_json::to_vec(records)?)?)
}

fn totals(db: &Database) -> Result<Vec<(i64, u64)>> {
    let mut rows: Vec<_> = db
        .daily_nutrient_totals(day())?
        .iter()
        .map(|n| (n.nutrient_id, n.amount.to_bits()))
        .collect();
    rows.sort_unstable();
    Ok(rows)
}

fn merge(base: &Records, local: &Records, remote: &Records) -> Result<(Records, Report)> {
    crate::sync::tests::choose_records(base, local, remote, None)
}

fn entry<'a>(records: &'a Records, meal: &str) -> &'a Entry {
    records
        .values()
        .find_map(|r| match r {
            Record::Entry(e) if e.item.meal == meal => Some(e),
            _ => None,
        })
        .unwrap()
}

#[test]
fn copies_reach_a_client_without_the_catalog_and_keep_the_diary_exact() -> Result<()> {
    let a = catalog(0, false)?;
    populate(&a, 0)?;
    let before = read(&a.conn)?;
    let nutrition = totals(&a)?;
    assert_eq!(count([&before]), 2);
    // A client with only the bundled food, like a phone.
    let b = plain()?;
    b.conn.execute_batch(
        "INSERT INTO food_sources(code,name) VALUES ('sr_legacy','Bundled');
         INSERT INTO foods(id,description,source_id,source_food_id)
           VALUES (7,'Bananas, raw',1,'173944');
         INSERT INTO food_nutrients(food_id,nutrient_id,amount) VALUES (7,1008,89);",
    )?;
    let tx = b.conn.unchecked_transaction()?;
    let refused = apply(&tx, &Records::new(), &before).unwrap_err();
    assert!(import_error(refused)
        .to_string()
        .contains("matching catalog"));
    tx.rollback()?;

    let rehearsal = convert(&a, false)?;
    assert!(!rehearsal.applied);
    assert_eq!(rehearsal.entries, 1);
    assert_eq!(rehearsal.template_items, 1);
    assert_eq!(rehearsal.ingredients, 2);
    let names: Vec<_> = rehearsal.foods.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["Crunchy cereal", "Pear juice"]);
    assert_eq!(read(&a.conn)?, before);
    assert_eq!(used(&a.conn)?.len(), 2);

    assert!(convert(&a, true)?.applied);
    let copies = a.search_foods("036000291452", 5);
    assert_eq!(copies.len(), 1);
    assert!(copies[0].0 < 0);
    let after = read(&a.conn)?;
    crate::sync::records::validate(&after)?;
    assert_eq!(count([&after]), 0);
    assert_eq!(after.len(), before.len() + 2);
    assert_eq!(totals(&a)?, nutrition);
    // Everything except the reference stays the same.
    let (old, new) = (entry(&before, "Breakfast"), entry(&after, "Breakfast"));
    let mut same = new.clone();
    assert!(matches!(same.item.food, FoodRef::Custom(_)));
    same.item.food = old.item.food.clone();
    assert_eq!(&same, old);

    let received = over_the_wire(&after)?;
    apply(&b.conn, &Records::new(), &received)?;
    assert_eq!(read(&b.conn)?, after);
    assert_eq!(totals(&b)?, nutrition);
    let found = b.search_foods("crunchy cereal", 5);
    assert_eq!(found.len(), 1);
    assert_eq!(b.search_foods("036000291452", 5)[0].0, found[0].0);
    let weights: Vec<_> = b
        .get_food_portions(found[0].0)?
        .iter()
        .map(|p| p.gram_weight)
        .collect();
    assert_eq!(weights, [19.25, 38.5]);
    let juice = b.search_foods("pear juice", 1)[0].0;
    let portion = &b.get_food_portions(juice)?[0];
    assert_eq!((portion.unit.as_str(), &portion.description), ("ml", &None));
    assert!(convert(&b, true)?.foods.is_empty());
    Ok(())
}

#[test]
fn separate_conversions_agree_and_combine_with_edits_made_elsewhere() -> Result<()> {
    let a = catalog(0, false)?;
    let b = catalog(300, true)?;
    populate(&a, 0)?;
    let base = read(&a.conn)?;
    apply(&b.conn, &Records::new(), &base)?;
    assert_eq!(read(&b.conn)?, base);

    // Both devices convert offline.
    convert(&a, true)?;
    convert(&b, true)?;
    let converted = read(&a.conn)?;
    assert_eq!(read(&b.conn)?, converted);
    let (merged, report) = merge(&base, &converted, &converted)?;
    assert!(report.conflicts.is_empty());
    assert_eq!(merged, converted);

    // A third device keeps its catalog. Meanwhile it changes one amount and
    // logs the cereal again.
    let c = catalog(600, false)?;
    apply(&c.conn, &Records::new(), &base)?;
    let row = c
        .get_diary_entries(day())?
        .iter()
        .find(|e| e.meal == "Breakfast")
        .unwrap()
        .id;
    c.set_serving(row, 2.0, 77.0, Some("1 cup"))?;
    c.add_diary_entry(day(), "Snacks", CEREAL + 600, 1.0, Some("g"), 30.0)?;
    let edited = read(&c.conn)?;
    for (local, remote) in [(&edited, &converted), (&converted, &edited)] {
        let (merged, report) = merge(&base, local, remote)?;
        assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
        crate::sync::records::validate(&merged)?;
        assert_eq!(count([&merged]), 0);
        assert_eq!(entry(&merged, "Breakfast").item.grams, 77.0);
        assert_eq!(entry(&merged, "Snacks").item.grams, 30.0);
        let copy = &entry(&merged, "Breakfast").item.food;
        assert_eq!(&entry(&merged, "Snacks").item.food, copy);
        assert_eq!(copy, &entry(&converted, "Breakfast").item.food);
        for (db, now) in [(&a, &converted), (&c, &edited)] {
            let tx = db.conn.unchecked_transaction()?;
            apply(&tx, now, &merged)?;
            assert_eq!(read(&tx)?, merged);
            tx.rollback()?;
        }
    }

    // Without a copy on either side, catalog references stay as they are.
    let (merged, _) = merge(&base, &edited, &base)?;
    assert_eq!(merged, edited);
    assert_eq!(count([&merged]), 2);
    Ok(())
}

#[test]
fn a_revised_label_never_uses_the_earlier_copy() -> Result<()> {
    let a = catalog(0, false)?;
    a.add_diary_entry(day(), "Breakfast", CEREAL, 1.0, None, 40.0)?;
    convert(&a, true)?;
    let first = read(&a.conn)?;
    set_amount(&a, CEREAL, 1008, 299.0)?;
    let variants = a.search_foods("036000291452", 5);
    assert_eq!(variants.len(), 2);
    assert_eq!(variants[1].0, CEREAL);
    a.add_diary_entry(day(), "Dinner", CEREAL, 1.0, None, 40.0)?;
    let logged = read(&a.conn)?;
    let (merged, _) = merge(&first, &logged, &first)?;
    assert_eq!(count([&merged]), 1);
    assert_eq!(convert(&a, true)?.entries, 1);
    let second = read(&a.conn)?;
    let (breakfast, dinner) = (entry(&second, "Breakfast"), entry(&second, "Dinner"));
    assert_eq!(a.search_foods("036000291452", 5).len(), 2);
    assert_ne!(breakfast.item.food, dinner.item.food);
    for (meal, per_100g) in [("Breakfast", 371.123_456_789), ("Dinner", 299.0)] {
        let rows = a.get_diary_entries(day())?;
        let food = rows.iter().find(|e| e.meal == meal).unwrap().food_id;
        let energy = a.search_macros(food)?.kcal.unwrap();
        assert_eq!(energy, per_100g, "{meal}");
    }

    // A copy with altered facts is not evidence of a match.
    let FoodRef::Custom(key) = &dinner.item.food else {
        panic!("not converted");
    };
    set_amount(&a, local_id(&a.conn, key)?.unwrap(), 1008, 1.0)?;
    a.add_diary_entry(day(), "Snacks", CEREAL, 1.0, None, 40.0)?;
    let altered = read(&a.conn)?;
    let error = convert(&a, true).unwrap_err().to_string();
    assert!(error.contains("different nutrition"), "{error}");
    assert_eq!(read(&a.conn)?, altered);
    let (merged, _) = merge(&second, &altered, &second)?;
    assert_eq!(count([&merged]), 1);
    Ok(())
}

#[test]
fn products_without_a_usable_barcode_keep_their_own_names() -> Result<()> {
    let db = catalog(0, false)?;
    for (id, code, name) in [
        (60, "", "Mint tea"),
        (61, "", "Ginger tea"),
        (62, "0", "Red tea"),
        (63, "0", "Green tea"),
    ] {
        product(&db, id, "off", code, name)?;
        amounts(&db, id, &[(1008, 1.0)])?;
        db.add_diary_entry(day(), "Snacks", id, 1.0, None, 200.0)?;
    }
    let names = |db: &Database| -> Result<Vec<String>> {
        Ok(db
            .get_diary_entries(day())?
            .into_iter()
            .map(|e| e.food_name)
            .collect())
    };
    let before = names(&db)?;
    assert_eq!(before.len(), 4);
    // A blank barcode can't sync at all. A copy resolves that too.
    assert!(crate::sync::records::validate(&read(&db.conn)?).is_err());
    assert_eq!(convert(&db, true)?.foods.len(), 4);
    assert_eq!(names(&db)?, before);
    let records = read(&db.conn)?;
    crate::sync::records::validate(&records)?;
    let other = plain()?;
    apply(&other.conn, &Records::new(), &over_the_wire(&records)?)?;
    assert_eq!(names(&other)?, before);
    Ok(())
}

#[test]
fn a_recipe_with_the_copy_and_the_original_keeps_their_total_weight() -> Result<()> {
    let db = catalog(0, false)?;
    db.add_diary_entry(day(), "Breakfast", CEREAL, 1.0, None, 40.0)?;
    convert(&db, true)?;
    let copy = db.get_diary_entries(day())?[0].food_id;
    let parts = [(CEREAL, 30.0), (90, 10.0), (copy, 12.5)];
    let recipe = db.create_recipe("Two bags", &parts, 1.0)?;
    let energy = db.search_macros(recipe)?.kcal;
    // An unused, removed recipe follows without counting as synced data.
    let retired = db.create_recipe("Old mix", &[(CEREAL, 5.0)], 1.0)?;
    db.delete_recipe(retired)?;
    assert_eq!(convert(&db, true)?.ingredients, 2);
    let rows: Vec<(i64, f64, i64)> = db
        .conn
        .prepare(
            "SELECT food_id,gram_weight,sort_order FROM recipe_ingredients
             WHERE recipe_id=?1 ORDER BY sort_order",
        )?
        .query_map([recipe], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    assert_eq!(rows, [(copy, 42.5, 0), (90, 10.0, 1)]);
    assert_eq!(db.search_macros(recipe)?.kcal, energy);
    Ok(())
}

#[test]
fn invalid_catalog_amounts_refuse_the_whole_conversion() -> Result<()> {
    for amount in [-1.0, 2e12] {
        let db = catalog(0, false)?;
        populate(&db, 0)?;
        set_amount(&db, JUICE, 1087, amount)?;
        let before = read(&db.conn)?;
        for apply in [false, true] {
            let error = convert(&db, apply).unwrap_err().to_string();
            assert!(error.contains("Pear juice"), "{error}");
        }
        assert_eq!(read(&db.conn)?, before);
        // The copy made before the refusal is gone from the search index too.
        let hits = |db: &Database| db.search_foods("crunchy cereal", 9).len();
        assert_eq!(hits(&db), 0);
        set_amount(&db, JUICE, 1087, 4.0)?;
        convert(&db, true)?;
        assert_eq!(hits(&db), 1);
    }
    Ok(())
}

/// The index on `is_custom` matches the whole catalog. A big first download
/// that looks up each entry through it takes a minute.
#[test]
fn a_catalog_food_is_found_by_its_identifier() -> Result<()> {
    let db = catalog(0, false)?;
    for select in ["f.id", "COUNT(*)", "f.description"] {
        let steps = db
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN SELECT {select} {CATALOG}"))?
            .query_map(["fndds", "1"], |row| row.get::<_, String>(3))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let foods = steps.iter().find(|step| step.contains(" f "));
        assert!(
            foods.is_some_and(|step| step.contains("(source_id=? AND source_food_id=?)")),
            "{steps:?}"
        );
    }
    Ok(())
}

#[test]
fn a_removed_copy_stays_removed_when_its_original_is_logged_again() -> Result<()> {
    let db = catalog(0, false)?;
    db.add_diary_entry(day(), "Breakfast", CEREAL, 1.0, None, 40.0)?;
    convert(&db, true)?;
    let base = read(&db.conn)?;
    let copy = db.get_diary_entries(day())?[0].food_id;
    db.delete_custom_food(copy)?;
    db.add_diary_entry(day(), "Dinner", CEREAL, 1.0, None, 25.0)?;
    let local = read(&db.conn)?;
    let (mut merged, report) = merge(&base, &local, &base)?;
    assert!(report.conflicts.is_empty());
    crate::sync::records::preserve_history(&[&local, &base], &base, &mut merged)?;
    convert(&db, true)?;
    let after = read(&db.conn)?;
    assert_eq!(after, merged);
    let retired = |r: &Record| matches!(r, Record::Food(f) if f.retired);
    assert_eq!(after.values().filter(|r| retired(r)).count(), 1);
    let hits = db.search_foods("crunchy cereal", 5);
    assert!(hits.iter().all(|hit| hit.0 != copy));
    Ok(())
}

#[test]
fn copies_with_different_names_need_a_choice() -> Result<()> {
    let a = catalog(0, false)?;
    let b = catalog(300, false)?;
    b.conn.execute(
        "UPDATE foods SET description='Céréales croquantes' WHERE id=?1",
        [CEREAL + 300],
    )?;
    let empty = Records::new();
    let mut sides = vec![];
    for (db, id, meal) in [(&a, CEREAL, "Breakfast"), (&b, CEREAL + 300, "Dinner")] {
        db.add_diary_entry(day(), meal, id, 1.0, None, 40.0)?;
        convert(db, true)?;
        sides.push(read(&db.conn)?);
    }
    let (_, mut report) = merge(&empty, &sides[0], &sides[1])?;
    assert_eq!(report.conflicts.len(), 1);
    assert!(report.conflicts[0].starts_with("food/"));
    report.conflicts.clear();
    let merged = plan(
        &empty,
        &sides[0],
        &sides[1],
        &Default::default(),
        Some(&Choices::All(Resolution::Local)),
        &mut report,
    )?;
    crate::sync::records::validate(&merged)?;
    let food = |meal| &entry(&merged, meal).item.food;
    assert_eq!(food("Breakfast"), food("Dinner"));
    Ok(())
}

/// One computer installed the labels before each came with its serving.
#[test]
fn a_supplement_is_one_serving_wherever_its_copy_goes() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let labels = temp.path().join("labels.json");
    std::fs::write(
        &labels,
        r#"[{"id":7,"fullName":"Whey","ingredientRows":[
            {"ingredientGroup":"Protein","quantity":[{"quantity":24,"unit":"Gram(s)"}]}]}]"#,
    )?;
    let mut sides = Vec::new();
    for earlier in [true, false] {
        let dir = temp.path().join(format!("{earlier}"));
        let mut db = Database::open(Some(&dir))?;
        db.ensure_core_macro_nutrients()?;
        crate::import::dsld::import_from_file(&db.conn, &labels)?;
        if earlier {
            db.conn.execute("DELETE FROM food_portions", [])?;
            drop(db);
            db = Database::open(Some(&dir))?;
        }
        let food = db.search_foods("whey", 1)[0].0;
        db.add_diary_entry(day(), "Lunch", food, 2.0, Some("1 serving"), 200.0)?;
        convert(&db, true)?;
        sides.push(read(&db.conn)?);
    }
    let foods = |records: &Records| -> Records {
        let foods = records.iter().filter(|(key, _)| key.starts_with("food/"));
        foods.map(|(k, r)| (k.clone(), r.clone())).collect()
    };
    assert_eq!(foods(&sides[0]).len(), 1);
    assert_eq!(foods(&sides[0]), foods(&sides[1]));

    // A client without the catalog, like a phone.
    let other = plain()?;
    apply(&other.conn, &Records::new(), &over_the_wire(&sides[0])?)?;
    let entry = &other.get_diary_entries(day())?[0];
    assert_eq!(entry.serving_unit.as_deref(), Some("1 serving"));
    assert_eq!((entry.serving_qty, entry.protein), (2.0, Some(48.0)));
    let portions = other.get_food_portions(entry.food_id)?;
    assert_eq!(portions.len(), 1);
    assert_eq!(portions[0].description.as_deref(), Some("1 serving"));
    Ok(())
}
