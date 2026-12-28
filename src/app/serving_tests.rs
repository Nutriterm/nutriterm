//! What the serving popup offers for catalog foods, and what it saves.

use super::test_support::*;
use super::*;

const CHEESE: i64 = 7;

/// USDA keeps the number of a portion apart from its name: 4 and "oz".
fn cheese(s: &Shared) -> Result<()> {
    s.other.conn().execute_batch(
        "INSERT INTO foods (id, description, is_custom) VALUES (7, 'Cottage cheese', 0);
         INSERT OR IGNORE INTO nutrients (id, name, unit) VALUES (1008, 'Energy', 'KCAL');
         INSERT INTO food_nutrients (food_id, nutrient_id, amount) VALUES (7, 1008, 100);
         INSERT INTO food_portions (food_id, amount, unit, gram_weight, description) VALUES
             (7, 4, 'undetermined', 113, 'oz'),
             (7, 1, 'undetermined', 226, 'cup'),
             (7, 0.5, 'undetermined', 113, 'cup');",
    )?;
    Database::rebuild_fts(s.other.conn())
}

fn choose(s: &mut Shared, name: &str) {
    s.app.open_search_for_meal("Lunch");
    s.text(name);
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::ConfirmServing);
}

/// The unit that is chosen, and its weight.
fn unit(s: &Shared) -> (String, String) {
    let screen = s.screen();
    let row = screen.lines().find_map(|line| line.split_once("● "));
    let (_, row) = row.unwrap_or_else(|| panic!("no unit is chosen:\n{screen}"));
    let row = row.split('│').next().unwrap();
    let (unit, weight) = row.trim_end().split_once("  ").unwrap();
    (unit.into(), weight.trim_start().into())
}

fn saved(s: &Shared) -> Result<Vec<(f64, Option<String>, f64)>> {
    let rows = s.other.get_diary_entries(s.day)?;
    Ok(rows
        .into_iter()
        .map(|e| (e.serving_qty, e.serving_unit, e.gram_weight))
        .collect())
}

#[test]
fn a_catalog_portion_is_picked_and_saved_with_its_number() -> Result<()> {
    let mut s = shared()?;
    cheese(&s)?;
    choose(&mut s, "cottage");
    let popup = s.screen();
    let row = |name: &str| popup.lines().find(|line| line.contains(name));
    for (name, weight) in [
        ("● 4 oz ", " 113 g each"),
        ("○ Cup ", " 226 g each"),
        ("○ 0.5 cup ", " 113 g each"),
        ("○ Custom weight ", " grams"),
    ] {
        assert!(row(name).is_some_and(|row| row.contains(weight)), "{popup}");
    }
    assert!(popup.contains(" 1  × 4 oz "), "{popup}");
    s.press(KeyCode::Down);
    assert!(s.screen().contains(" 1  cup "), "{}", s.screen());
    s.press(KeyCode::Up);
    s.press(KeyCode::Enter);
    choose(&mut s, "cottage");
    s.retype("2");
    s.press(KeyCode::Enter);
    let four = Some("4 oz".to_owned());
    assert_eq!(saved(&s)?, [(1.0, four.clone(), 113.0), (2.0, four, 226.0)]);
    let diary = s.screen();
    assert!(
        diary.contains(" 4 oz ") && diary.contains("2x 4 oz"),
        "{diary}"
    );
    Ok(())
}

/// Saved as "oz" of 113 g each before the number was shown.
#[test]
fn an_older_entry_is_named_after_its_portion_and_keeps_its_weight() -> Result<()> {
    let mut s = shared()?;
    cheese(&s)?;
    let entry = s
        .other
        .add_diary_entry(s.day, "Lunch", CHEESE, 2.0, Some("oz"), 226.0)?;
    s.app.refresh_diary();
    assert!(s.screen().contains("2x 4 oz"), "{}", s.screen());
    let open = |s: &mut Shared| {
        s.row(|r| matches!(r, DiaryRow::FoodEntry { .. }));
        s.press(KeyCode::Char('e'));
        assert_eq!(s.app.input_mode, InputMode::ConfirmServing);
    };
    let four = || ("4 oz".to_owned(), "113 g each".to_owned());
    open(&mut s);
    assert_eq!(unit(&s), four());
    assert_eq!(s.app.search_qty_buffer, "2");
    let writes = s.writes();
    s.press(KeyCode::Enter);
    assert_eq!(s.writes(), writes, "nothing was changed");
    let kept = s.other.diary_entry(entry)?;
    assert_eq!(kept.gram_weight, 226.0);
    assert!((kept.calories.unwrap() - 226.0).abs() < 1e-9);

    open(&mut s);
    s.retype("3");
    s.press(KeyCode::Enter);
    let name = Some("4 oz".to_owned());
    assert_eq!(saved(&s)?, [(3.0, name.clone(), 339.0)]);
    s.undo();
    assert_eq!(saved(&s)?, [(2.0, name, 226.0)]);

    // The same serving is offered the next time.
    choose(&mut s, "cottage");
    assert_eq!(unit(&s), four());
    assert_eq!(s.app.search_qty_buffer, "2");
    Ok(())
}

/// A label gives the protein of one serving, and no weight that can be used.
fn whey(s: &Shared) -> Result<i64> {
    s.other.ensure_core_macro_nutrients()?;
    let labels = s.path().join("labels.json");
    std::fs::write(
        &labels,
        r#"[{"id":7,"fullName":"Whey isolate","ingredientRows":[
            {"ingredientGroup":"Protein","quantity":[{"quantity":24,"unit":"Gram(s)"}]}]}]"#,
    )?;
    crate::import::dsld::import_from_file(s.other.conn(), &labels)?;
    Ok(s.other.search_foods("whey", 1)[0].0)
}

#[test]
fn a_supplement_is_logged_by_the_serving_and_never_by_weight() -> Result<()> {
    let mut s = shared()?;
    whey(&s)?;
    s.other
        .create_custom_food("Whey bread", 250., 9., 48., 3.)?;
    s.app.open_search_for_meal("Lunch");
    s.text("whey");
    s.app.force_flush_pending_search();
    let list = s.screen();
    let row = |name: &str| list.lines().find(|line| line.contains(name)).unwrap();
    assert!(row("Whey isolate").contains(" per serving "), "{list}");
    assert!(!row("Whey bread").contains("per serving"), "{list}");
    s.press(KeyCode::Esc);

    choose(&mut s, "whey isolate");
    let popup = s.screen();
    let one = || ("Serving".to_owned(), "No weight given".to_owned());
    assert_eq!(unit(&s), one());
    assert!(popup.contains(" 1  serving "), "{popup}");
    assert!(popup.contains(" 24 g "), "{popup}");
    for hidden in ["100", "Custom weight", "g each", "Total weight", "↑↓ Unit"] {
        assert!(!popup.contains(hidden), "{hidden}: {popup}");
    }
    // There is nothing else to choose, with keys, the wheel or a click.
    let (x, y) = s.find("● Serving");
    for step in 0..4 {
        match step {
            0 => s.press(KeyCode::Down),
            1 => s.press(KeyCode::Up),
            2 => s.mouse(MouseEventKind::ScrollDown, x, y),
            _ => s.click(x, y + 1),
        }
        assert_eq!(unit(&s), one());
    }
    s.retype("2");
    assert!(s.screen().contains(" 48 g "), "{}", s.screen());
    s.press(KeyCode::Enter);
    let serving = Some("1 serving".to_owned());
    assert_eq!(saved(&s)?, [(2.0, serving, 200.0)]);
    assert_eq!(s.app.diary_entries[0].protein, Some(48.0));
    assert!(s.screen().contains(" 2x 1 s"), "{}", s.screen());

    let csv = std::fs::read_to_string(s.app.export_diary_csv_in(&s.path())?)?;
    assert!(
        csv.contains(",Whey isolate,2,1 serving,,,48.00,"),
        "no weight: {csv}"
    );
    Ok(())
}

/// The popup used to ask for the grams.
#[test]
fn a_supplement_logged_by_weight_opens_as_servings_and_stays_as_it_was() -> Result<()> {
    let mut s = shared()?;
    let food = whey(&s)?;
    let entry = s
        .other
        .add_diary_entry(s.day, "Lunch", food, 0.5, Some("50g"), 50.0)?;
    s.app.refresh_diary();
    assert!(s.screen().contains(" 0.5x 1 "), "{}", s.screen());
    s.row(|r| matches!(r, DiaryRow::FoodEntry { .. }));
    s.press(KeyCode::Char('e'));
    let popup = s.screen();
    assert_eq!(unit(&s).0, "Serving");
    assert!(popup.contains(" 0.5  serving "), "{popup}");
    let writes = s.writes();
    s.press(KeyCode::Enter);
    assert_eq!(s.writes(), writes, "nothing was changed");
    let kept = s.other.diary_entry(entry)?;
    assert_eq!((kept.gram_weight, kept.protein), (50.0, Some(12.0)));
    Ok(())
}

/// Ingredients are weighed.
#[test]
fn a_supplement_is_not_offered_as_an_ingredient() -> Result<()> {
    let mut s = shared()?;
    whey(&s)?;
    let bread = s
        .other
        .create_custom_food("Whey bread", 250., 9., 48., 3.)?;
    s.app.input_mode = InputMode::RecipeSearch;
    s.text("whey");
    s.press(KeyCode::Enter);
    let found: Vec<_> = s
        .app
        .recipe_search_results
        .iter()
        .map(|r| r.food_id)
        .collect();
    assert_eq!(found, [bread]);
    assert_eq!(s.app.recipe_ingredients.len(), 1);
    assert_eq!(s.app.recipe_ingredients[0].food_id, bread);
    Ok(())
}

/// The name fits, the weight doesn't. Then the weight counts.
#[test]
fn an_older_entry_of_another_weight_is_left_as_it_was() -> Result<()> {
    let mut s = shared()?;
    cheese(&s)?;
    s.other
        .add_diary_entry(s.day, "Lunch", CHEESE, 1.0, Some("oz"), 28.0)?;
    assert_eq!(saved(&s)?, [(1.0, Some("oz".into()), 28.0)]);
    s.app.refresh_diary();
    s.row(|r| matches!(r, DiaryRow::FoodEntry { .. }));
    s.press(KeyCode::Char('e'));
    assert_eq!(unit(&s), ("Custom weight".into(), "grams".into()));
    assert_eq!(s.app.search_qty_buffer, "28");
    Ok(())
}
