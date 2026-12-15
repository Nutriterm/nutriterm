//! End-to-end tests that exercise complete application workflows through the
//! database and search layers, simulating what the TUI app does without
//! requiring a terminal.

use chrono::{Local, NaiveDate};
use rusqlite::params;

use nutriterm::db::{Database, UserProfile};
use nutriterm::nutrition;
use nutriterm::search::FoodSearch;

// ---------------------------------------------------------------------------
// Shared test helpers
// ---------------------------------------------------------------------------

/// Seed core nutrients used throughout the tests.
fn seed_nutrients(db: &Database) {
    let conn = db.conn();
    let nutrients = [
        (1008, "Energy", "KCAL", 1),
        (1003, "Protein", "G", 2),
        (1004, "Total lipid (fat)", "G", 3),
        (1005, "Carbohydrate, by difference", "G", 4),
        (1079, "Fiber, total dietary", "G", 5),
    ];
    for (id, name, unit, order) in &nutrients {
        conn.execute(
            "INSERT INTO nutrients (id, name, unit, display_order) VALUES (?1, ?2, ?3, ?4)",
            params![id, name, unit, order],
        )
        .unwrap();
    }
}

/// Insert a food with its macronutrients per 100 g and a default 100 g portion.
fn insert_food(
    db: &Database,
    id: i64,
    description: &str,
    cal: f64,
    protein: f64,
    fat: f64,
    carbs: f64,
) {
    let conn = db.conn();
    conn.execute(
        "INSERT INTO foods (id, description, is_custom, is_recipe) VALUES (?1, ?2, 0, 0)",
        params![id, description],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO food_nutrients VALUES (?1, 1008, ?2)",
        params![id, cal],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO food_nutrients VALUES (?1, 1003, ?2)",
        params![id, protein],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO food_nutrients VALUES (?1, 1004, ?2)",
        params![id, fat],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO food_nutrients VALUES (?1, 1005, ?2)",
        params![id, carbs],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO food_portions (food_id, amount, unit, gram_weight, description) \
         VALUES (?1, 100, 'g', 100, '100g')",
        params![id],
    )
    .unwrap();
}

/// Create an in-memory DB pre-populated with nutrients and three test foods:
///   1 — Chicken breast, raw  (165 kcal, 31 P, 3.6 F, 0 C per 100 g)
///   2 — Rice, white, cooked  (130 kcal, 2.7 P, 0.3 F, 28 C per 100 g)
///   3 — Banana, raw          ( 89 kcal, 1.1 P, 0.3 F, 23 C per 100 g)
fn setup_test_db() -> Database {
    let db = Database::open_in_memory().unwrap();
    seed_nutrients(&db);
    insert_food(&db, 1, "Chicken breast, raw", 165.0, 31.0, 3.6, 0.0);
    insert_food(&db, 2, "Rice, white, cooked", 130.0, 2.7, 0.3, 28.0);
    insert_food(&db, 3, "Banana, raw", 89.0, 1.1, 0.3, 23.0);
    db
}

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn approx(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

// ---------------------------------------------------------------------------
// 1. Full food-logging workflow
// ---------------------------------------------------------------------------

#[test]
fn test_full_food_logging_workflow() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    // Search for food
    db.rebuild_fts_index().unwrap();
    let search = FoodSearch::new();
    let results = search.rank("chicken", db.search_foods("chicken", 50), 10);
    assert!(!results.is_empty());
    assert_eq!(results[0].food_id, 1);

    // Add chicken (200 g) to Breakfast
    let entry_id = db
        .add_diary_entry(today, "Breakfast", 1, 200.0, Some("g"), 200.0)
        .unwrap();
    assert!(entry_id > 0);

    // Add rice (150 g) to Lunch
    db.add_diary_entry(today, "Lunch", 2, 150.0, Some("g"), 150.0)
        .unwrap();

    // Add banana (120 g) to Snacks
    db.add_diary_entry(today, "Snacks", 3, 120.0, Some("g"), 120.0)
        .unwrap();

    // Verify diary entries
    let entries = db.get_diary_entries(today).unwrap();
    assert_eq!(entries.len(), 3);

    // Chicken entry: 200 g => 165 * 2 = 330 kcal, 31 * 2 = 62 protein
    let chicken = entries.iter().find(|e| e.food_id == 1).unwrap();
    assert!(approx(chicken.calories.unwrap(), 330.0));
    assert!(approx(chicken.protein.unwrap(), 62.0));
    assert!(approx(chicken.fat.unwrap(), 7.2));
    assert!(approx(chicken.carbs.unwrap(), 0.0));

    // Daily totals
    let totals = db.daily_macro_totals(today).unwrap();
    // Calories: 330 (chicken) + 195 (rice) + 106.8 (banana) = 631.8
    assert!(approx(totals.calories, 631.8));
    // Protein: 62 + 4.05 + 1.32 = 67.37
    assert!(approx(totals.protein, 67.37));

    // Nutrient totals (check Energy shows up)
    let nut_totals = db.daily_nutrient_totals(today).unwrap();
    let energy = nut_totals.iter().find(|n| n.nutrient_id == 1008).unwrap();
    assert!(approx(energy.amount, 631.8));
}

// ---------------------------------------------------------------------------
// 2. Edit serving workflow
// ---------------------------------------------------------------------------

#[test]
fn test_edit_serving_workflow() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    // Add 100 g chicken
    let entry_id = db
        .add_diary_entry(today, "Lunch", 1, 100.0, Some("g"), 100.0)
        .unwrap();

    // Verify initial totals
    let totals = db.daily_macro_totals(today).unwrap();
    assert!(approx(totals.calories, 165.0));

    // Update serving to 250 g
    db.update_diary_entry_serving(entry_id, 250.0, 250.0)
        .unwrap();

    // Verify new totals: 165 * 2.5 = 412.5 kcal
    let totals = db.daily_macro_totals(today).unwrap();
    assert!(approx(totals.calories, 412.5));
    assert!(approx(totals.protein, 77.5)); // 31 * 2.5
    assert!(approx(totals.fat, 9.0)); // 3.6 * 2.5

    // Verify the entry itself reflects the change
    let entries = db.get_diary_entries(today).unwrap();
    assert_eq!(entries.len(), 1);
    assert!(approx(entries[0].gram_weight, 250.0));
    assert!(approx(entries[0].serving_qty, 250.0));
}

// ---------------------------------------------------------------------------
// 3. Delete and undo pattern
// ---------------------------------------------------------------------------

#[test]
fn test_delete_and_undo_pattern() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    // Add banana
    let entry_id = db
        .add_diary_entry(today, "Snacks", 3, 120.0, Some("g"), 120.0)
        .unwrap();

    let entries = db.get_diary_entries(today).unwrap();
    assert_eq!(entries.len(), 1);

    // Capture entry details before delete (simulating what the app does for undo)
    let saved_food_id = entries[0].food_id;
    let saved_qty = entries[0].serving_qty;
    let saved_grams = entries[0].gram_weight;
    let saved_meal = entries[0].meal.clone();

    // Delete the entry
    db.delete_diary_entry(entry_id).unwrap();

    // Verify it is gone
    let entries = db.get_diary_entries(today).unwrap();
    assert!(entries.is_empty());
    let totals = db.daily_macro_totals(today).unwrap();
    assert!(approx(totals.calories, 0.0));

    // Undo: re-add with the same parameters
    let restored_id = db
        .add_diary_entry(
            today,
            &saved_meal,
            saved_food_id,
            saved_qty,
            Some("g"),
            saved_grams,
        )
        .unwrap();
    assert!(restored_id > 0);

    // Verify it is restored
    let entries = db.get_diary_entries(today).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].food_id, 3);
    let totals = db.daily_macro_totals(today).unwrap();
    // 89 * 1.2 = 106.8
    assert!(approx(totals.calories, 106.8));
}

// ---------------------------------------------------------------------------
// 4. Meal management workflow
// ---------------------------------------------------------------------------

#[test]
fn test_meal_management_workflow() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    // Default meals should be seeded
    let meals = db.get_meals().unwrap();
    assert_eq!(meals.len(), 4);
    assert_eq!(meals, vec!["Breakfast", "Lunch", "Dinner", "Snacks"]);

    // Add a new meal
    let added = db.add_meal("Pre-Workout").unwrap();
    assert!(added);
    let meals = db.get_meals().unwrap();
    assert_eq!(meals.len(), 5);
    assert!(meals.contains(&"Pre-Workout".to_string()));

    // Duplicate add should fail
    let dup = db.add_meal("Pre-Workout").unwrap();
    assert!(!dup);

    // Add a diary entry under "Pre-Workout"
    db.add_diary_entry(today, "Pre-Workout", 3, 120.0, Some("g"), 120.0)
        .unwrap();

    // Rename "Pre-Workout" to "Post-Workout"
    let renamed = db.rename_meal("Pre-Workout", "Post-Workout").unwrap();
    assert!(renamed);

    // Verify diary entry meal name was updated
    let entries = db.get_diary_entries(today).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].meal, "Post-Workout");

    // Verify meals list updated
    let meals = db.get_meals().unwrap();
    assert!(meals.contains(&"Post-Workout".to_string()));
    assert!(!meals.contains(&"Pre-Workout".to_string()));

    // Reorder: move "Post-Workout" before "Lunch"
    db.reorder_meal_before("Post-Workout", "Lunch").unwrap();
    let meals = db.get_meals().unwrap();
    let pw_idx = meals.iter().position(|m| m == "Post-Workout").unwrap();
    let lunch_idx = meals.iter().position(|m| m == "Lunch").unwrap();
    assert!(
        pw_idx < lunch_idx,
        "Post-Workout ({}) should be before Lunch ({})",
        pw_idx,
        lunch_idx
    );

    // Remove an empty meal (Dinner has no entries)
    let removed = db.remove_meal("Dinner").unwrap();
    assert!(removed);
    let meals = db.get_meals().unwrap();
    assert!(!meals.contains(&"Dinner".to_string()));

    // Cannot remove a meal that has diary entries
    let remove_fail = db.remove_meal("Post-Workout").unwrap();
    assert!(!remove_fail);
}

// ---------------------------------------------------------------------------
// 5. Custom food workflow
// ---------------------------------------------------------------------------

#[test]
fn test_custom_food_workflow() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    // Create a custom food: "Homemade granola" — 450 kcal, 10 P, 15 F, 65 C per 100g
    let custom_id = db
        .create_custom_food("Homemade granola", 450.0, 10.0, 65.0, 15.0)
        .unwrap();
    assert!(custom_id < 0, "Custom food IDs should be negative");

    // Verify it exists in the food table
    let food = db.get_food(custom_id).unwrap().unwrap();
    assert_eq!(food.description, "Homemade granola");
    assert!(food.is_custom);

    // Build search index and search for it
    db.rebuild_fts_index().unwrap();
    let search = FoodSearch::new();
    let results = search.rank("granola", db.search_foods("granola", 50), 10);
    assert!(!results.is_empty());
    assert_eq!(results[0].food_id, custom_id);

    // Check macros
    let macros = db.get_food_macros(custom_id).unwrap();
    assert!(approx(macros.calories, 450.0));
    assert!(approx(macros.protein, 10.0));
    assert!(approx(macros.fat, 15.0));
    assert!(approx(macros.carbs, 65.0));

    // Add 80 g to diary
    db.add_diary_entry(today, "Breakfast", custom_id, 80.0, Some("g"), 80.0)
        .unwrap();

    // Verify diary totals: 450 * 0.8 = 360 kcal
    let totals = db.daily_macro_totals(today).unwrap();
    assert!(approx(totals.calories, 360.0));
    assert!(approx(totals.protein, 8.0));
    assert!(approx(totals.fat, 12.0));
    assert!(approx(totals.carbs, 52.0));

    // Verify portions include the default 100g portion
    let portions = db.get_food_portions(custom_id).unwrap();
    assert!(!portions.is_empty());
    assert!(approx(portions[0].gram_weight, 100.0));

    assert!(db.delete_custom_food(custom_id).unwrap());
    assert!(db.get_food(custom_id).unwrap().is_none());
    assert!(db
        .search_foods("granola", 50)
        .iter()
        .all(|f| f.0 != custom_id));
    let entries = db.get_diary_entries(today).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].food_name, "Homemade granola");
    assert_eq!(entries[0].calories, Some(360.0));
}

// ---------------------------------------------------------------------------
// 6. Recipe workflow
// ---------------------------------------------------------------------------

#[test]
fn test_recipe_workflow() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    // Create a recipe: "Chicken rice bowl"
    //   200 g chicken breast + 300 g white rice, 2 servings
    let recipe_id = db
        .create_recipe(
            "Chicken rice bowl",
            &[(1, 200.0), (2, 300.0)], // (food_id, gram_weight)
            2.0,                       // servings
        )
        .unwrap();
    assert!(recipe_id < 0, "Recipe IDs should be negative");

    // Verify the recipe food exists
    let food = db.get_food(recipe_id).unwrap().unwrap();
    assert_eq!(food.description, "Chicken rice bowl");
    assert!(food.is_recipe);

    // Check recipe nutrients per 100 g (of one serving)
    // Total nutrients: chicken 200g + rice 300g = 500g total, 250g per serving
    //   Energy: (165 * 2) + (130 * 3) = 330 + 390 = 720 total, 360 per serving
    //   Per 100g of serving: 360 / 250 * 100 = 144 kcal
    let macros = db.get_food_macros(recipe_id).unwrap();
    assert!(
        approx(macros.calories, 144.0),
        "Expected ~144 kcal per 100g, got {}",
        macros.calories
    );

    //   Protein: (31 * 2) + (2.7 * 3) = 62 + 8.1 = 70.1 total, 35.05 per serving
    //   Per 100g of serving: 35.05 / 250 * 100 = 14.02
    assert!(
        approx(macros.protein, 14.02),
        "Expected ~14.02 g protein per 100g, got {}",
        macros.protein
    );

    //   Fat: (3.6 * 2) + (0.3 * 3) = 7.2 + 0.9 = 8.1 total, 4.05 per serving
    //   Per 100g of serving: 4.05 / 250 * 100 = 1.62
    assert!(
        approx(macros.fat, 1.62),
        "Expected ~1.62 g fat per 100g, got {}",
        macros.fat
    );

    //   Carbs: (0 * 2) + (28 * 3) = 84 total, 42 per serving
    //   Per 100g of serving: 42 / 250 * 100 = 16.8
    assert!(
        approx(macros.carbs, 16.8),
        "Expected ~16.8 g carbs per 100g, got {}",
        macros.carbs
    );

    // Verify "1 serving" portion exists with correct gram weight (250 g)
    let portions = db.get_food_portions(recipe_id).unwrap();
    assert_eq!(portions.len(), 1);
    assert_eq!(portions[0].unit, "serving");
    assert!(
        approx(portions[0].gram_weight, 250.0),
        "Expected 250g per serving, got {}",
        portions[0].gram_weight
    );

    // Add 1 serving (250 g) to the diary
    db.add_diary_entry(today, "Dinner", recipe_id, 1.0, Some("serving"), 250.0)
        .unwrap();

    // Verify diary totals: 144 * 2.5 = 360 kcal
    let totals = db.daily_macro_totals(today).unwrap();
    assert!(
        approx(totals.calories, 360.0),
        "Expected 360 kcal from 1 serving, got {}",
        totals.calories
    );
    assert!(
        approx(totals.protein, 35.05),
        "Expected 35.05g protein, got {}",
        totals.protein
    );
}

// ---------------------------------------------------------------------------
// 7. Multi-day trends
// ---------------------------------------------------------------------------

#[test]
fn test_multi_day_trends() {
    let db = setup_test_db();
    let today = Local::now().date_naive();
    let yesterday = today - chrono::Duration::days(1);
    let two_days_ago = today - chrono::Duration::days(2);

    // Day 1 (two_days_ago): 200 g chicken = 330 kcal
    db.add_diary_entry(two_days_ago, "Lunch", 1, 200.0, Some("g"), 200.0)
        .unwrap();

    // Day 2 (yesterday): 300 g rice = 390 kcal
    db.add_diary_entry(yesterday, "Lunch", 2, 300.0, Some("g"), 300.0)
        .unwrap();

    // Day 3 (today): 120 g banana = 106.8 kcal
    db.add_diary_entry(today, "Snacks", 3, 120.0, Some("g"), 120.0)
        .unwrap();

    // Query daily calories for the last 7 days
    let trend = db.daily_calories(7).unwrap();
    assert_eq!(trend.len(), 3);

    // Verify ordering (oldest first)
    assert!(trend[0].0 <= trend[1].0);
    assert!(trend[1].0 <= trend[2].0);

    // Verify calorie values
    assert!(approx(trend[0].1, 330.0));
    assert!(approx(trend[1].1, 390.0));
    assert!(approx(trend[2].1, 106.8));

    // Verify per-nutrient trend for protein (nutrient 1003)
    let protein_trend = db.daily_nutrient_trend(1003, 7).unwrap();
    assert_eq!(protein_trend.len(), 3);
    // Day 1: 31 * 2 = 62
    assert!(approx(protein_trend[0].1, 62.0));
    // Day 2: 2.7 * 3 = 8.1
    assert!(approx(protein_trend[1].1, 8.1));
    // Day 3: 1.1 * 1.2 = 1.32
    assert!(approx(protein_trend[2].1, 1.32));
}

// ---------------------------------------------------------------------------
// 8. Profile and targets
// ---------------------------------------------------------------------------

#[test]
fn test_profile_and_targets() {
    let db = setup_test_db();

    // Default profile should have None values
    let default = db.get_profile().unwrap();
    assert!(default.age.is_none());
    assert!(default.sex.is_none());
    assert_eq!(default.protein_pct, 30);
    assert_eq!(default.carbs_pct, 40);
    assert_eq!(default.fat_pct, 30);

    // Save a profile
    let profile = UserProfile {
        age: Some(30),
        sex: Some("male".to_string()),
        height_cm: Some(180.0),
        weight_kg: Some(80.0),
        activity_level: Some("moderate".to_string()),
        calorie_target: Some(2500),
        protein_pct: 35,
        carbs_pct: 40,
        fat_pct: 25,
        nutrition_mode: "macros".to_string(),
        additional_activity_kcal: None,
        weight_goal_kg_per_week: None,
        tef_enabled: false,
    };
    db.save_profile(&profile).unwrap();

    // Retrieve and verify
    let loaded = db.get_profile().unwrap();
    assert_eq!(loaded.age, Some(30));
    assert_eq!(loaded.sex.as_deref(), Some("male"));
    assert!(approx(loaded.height_cm.unwrap(), 180.0));
    assert!(approx(loaded.weight_kg.unwrap(), 80.0));
    assert_eq!(loaded.activity_level.as_deref(), Some("moderate"));
    assert_eq!(loaded.calorie_target, Some(2500));
    assert_eq!(loaded.protein_pct, 35);
    assert_eq!(loaded.carbs_pct, 40);
    assert_eq!(loaded.fat_pct, 25);

    // Calculate BMR / TDEE using the nutrition module (what the app does)
    let bmr = nutrition::bmr_mifflin("male", 80.0, 180.0, 30);
    // (10*80) + (6.25*180) - (5*30) + 5 = 1780
    assert!(approx(bmr, 1780.0));

    let tdee = nutrition::tdee(bmr, "moderate").unwrap();
    // 1780 * 1.55 = 2759
    assert!(approx(tdee, 2759.0));

    // Update profile and verify persistence
    let updated = UserProfile {
        calorie_target: Some(2200),
        ..profile
    };
    db.save_profile(&updated).unwrap();
    let reloaded = db.get_profile().unwrap();
    assert_eq!(reloaded.calorie_target, Some(2200));
    // Other fields unchanged
    assert_eq!(reloaded.age, Some(30));
}

// ---------------------------------------------------------------------------
// 9. Weight tracking workflow
// ---------------------------------------------------------------------------

#[test]
fn test_weight_tracking_workflow() {
    let db = setup_test_db();
    let today = Local::now().date_naive();
    let yesterday = today - chrono::Duration::days(1);
    let two_days_ago = today - chrono::Duration::days(2);
    let three_days_ago = today - chrono::Duration::days(3);

    // Log weights across multiple days
    db.log_weight(three_days_ago, 81.5, Some("start")).unwrap();
    db.log_weight(two_days_ago, 81.2, None).unwrap();
    db.log_weight(yesterday, 80.8, None).unwrap();
    db.log_weight(today, 80.5, Some("new low")).unwrap();

    // Query last 7 days
    let entries = db.weight_entries(7).unwrap();
    assert_eq!(entries.len(), 4);

    // Verify ordering (oldest to newest)
    assert!(entries[0].0 <= entries[1].0);
    assert!(entries[1].0 <= entries[2].0);
    assert!(entries[2].0 <= entries[3].0);

    // Verify values
    assert!(approx(entries[0].1, 81.5));
    assert!(approx(entries[1].1, 81.2));
    assert!(approx(entries[2].1, 80.8));
    assert!(approx(entries[3].1, 80.5));

    // Update a weight entry (same date replaces via INSERT OR REPLACE)
    db.log_weight(today, 80.3, Some("corrected")).unwrap();
    let entries = db.weight_entries(7).unwrap();
    assert_eq!(entries.len(), 4); // still 4 entries, not 5
    assert!(approx(entries[3].1, 80.3));

    // Query a narrower range
    let recent = db.weight_entries(1).unwrap();
    assert!(recent.len() <= 2); // should include today (and maybe yesterday depending on timing)
    assert!(recent.iter().any(|(_, w)| approx(*w, 80.3)));
}

// ---------------------------------------------------------------------------
// 10. Search ranking
// ---------------------------------------------------------------------------

#[test]
fn test_search_ranking() {
    let db = setup_test_db();

    // Add more apple-related foods for ranking tests
    insert_food(&db, 10, "Apples, raw, with skin", 52.0, 0.3, 0.2, 14.0);
    insert_food(
        &db,
        11,
        "Apple juice, canned or bottled",
        46.0,
        0.1,
        0.1,
        11.0,
    );
    insert_food(
        &db,
        12,
        "Applesauce, canned, sweetened",
        68.0,
        0.2,
        0.1,
        17.0,
    );
    insert_food(
        &db,
        13,
        "Apple pie, commercially prepared",
        237.0,
        1.7,
        11.0,
        34.0,
    );

    // Build search index
    db.rebuild_fts_index().unwrap();
    let search = FoodSearch::new();
    let found = |q: &str| db.search_foods(q, 50);

    // "apple" should return raw apple first (its plural is the first
    // comma-segment, as in the catalog's ranking)
    let results = search.rank("apple", found("apple"), 10);
    assert!(!results.is_empty());
    assert_eq!(
        results[0].food_id, 10,
        "Expected 'Apples, raw, with skin' first, got: {}",
        results[0].description
    );

    // "banana" should return Banana, raw
    let results = search.rank("banana", found("banana"), 10);
    assert!(!results.is_empty());
    assert_eq!(results[0].food_id, 3);

    // "chicken" should return Chicken breast, raw
    let results = search.rank("chicken", found("chicken"), 10);
    assert!(!results.is_empty());
    assert_eq!(results[0].food_id, 1);

    // Now test history boost: log apple juice 20 times in the DB
    let today = date(2026, 3, 27);
    for _ in 0..20 {
        db.add_diary_entry(today, "Snacks", 11, 250.0, Some("ml"), 250.0)
            .unwrap();
    }

    // Rebuild with the recorded meals. Both products match the whole word.
    let search = FoodSearch::from_db(&db);
    let results = search.rank("apple", found("apple"), 10);
    assert_eq!(
        results[0].food_id, 11,
        "Expected apple juice first after history boost, got: {}",
        results[0].description
    );
}

// ---------------------------------------------------------------------------
// Additional edge cases
// ---------------------------------------------------------------------------

#[test]
fn test_empty_diary_totals() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    let totals = db.daily_macro_totals(today).unwrap();
    assert!(approx(totals.calories, 0.0));
    assert!(approx(totals.protein, 0.0));
    assert!(approx(totals.carbs, 0.0));
    assert!(approx(totals.fat, 0.0));
}

#[test]
fn test_cannot_delete_non_custom_food() {
    let db = setup_test_db();
    // Food 1 is not custom, so delete should return false
    let deleted = db.delete_custom_food(1).unwrap();
    assert!(!deleted);
    // Food should still exist
    assert!(db.get_food(1).unwrap().is_some());
}

#[test]
fn test_move_diary_entry_between_meals() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    let entry_id = db
        .add_diary_entry(today, "Breakfast", 1, 100.0, Some("g"), 100.0)
        .unwrap();

    // Move from Breakfast to Dinner
    db.move_diary_entry(entry_id, "Dinner").unwrap();

    let entries = db.get_diary_entries(today).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].meal, "Dinner");
}

#[test]
fn test_swap_diary_sort_order() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    let id_a = db
        .add_diary_entry(today, "Lunch", 1, 100.0, Some("g"), 100.0)
        .unwrap();
    let id_b = db
        .add_diary_entry(today, "Lunch", 2, 150.0, Some("g"), 150.0)
        .unwrap();

    // Initial order: chicken (0) then rice (1)
    let entries = db.get_diary_entries(today).unwrap();
    assert_eq!(entries[0].food_id, 1);
    assert_eq!(entries[1].food_id, 2);

    // Swap sort order
    db.swap_diary_sort_order(id_a, id_b).unwrap();

    // Now rice should come first
    let entries = db.get_diary_entries(today).unwrap();
    assert_eq!(entries[0].food_id, 2);
    assert_eq!(entries[1].food_id, 1);
}

#[test]
fn test_food_log_counts() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    // Initially no log counts
    let counts = db.food_history();
    assert!(counts.is_empty());

    // Log some entries
    db.add_diary_entry(today, "Breakfast", 1, 100.0, Some("g"), 100.0)
        .unwrap();
    db.add_diary_entry(today, "Lunch", 1, 200.0, Some("g"), 200.0)
        .unwrap();
    db.add_diary_entry(today, "Dinner", 2, 150.0, Some("g"), 150.0)
        .unwrap();

    let counts = db.food_history();
    assert_eq!(counts[&1].0, 2);
    assert_eq!(counts[&2].0, 1);
    assert!(counts[&2].1 > counts[&1].1);
    assert!(!counts.contains_key(&3));
}

#[test]
fn test_food_nutrients_list() {
    let db = setup_test_db();

    let nutrients = db.get_food_nutrients(1).unwrap();
    // Chicken breast has 4 nutrients seeded
    assert_eq!(nutrients.len(), 4);

    // Check they are ordered by display_order
    let ids: Vec<i64> = nutrients.iter().map(|n| n.nutrient_id).collect();
    assert_eq!(ids, vec![1008, 1003, 1004, 1005]);

    // Check values
    let energy = nutrients.iter().find(|n| n.nutrient_id == 1008).unwrap();
    assert!(approx(energy.amount, 165.0));
    assert_eq!(energy.unit, "KCAL");
}

#[test]
fn test_multiple_entries_same_meal() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    // Add multiple foods to the same meal
    db.add_diary_entry(today, "Lunch", 1, 200.0, Some("g"), 200.0)
        .unwrap();
    db.add_diary_entry(today, "Lunch", 2, 300.0, Some("g"), 300.0)
        .unwrap();
    db.add_diary_entry(today, "Lunch", 3, 120.0, Some("g"), 120.0)
        .unwrap();

    let entries = db.get_diary_entries(today).unwrap();
    assert_eq!(entries.len(), 3);

    // All should be in "Lunch"
    assert!(entries.iter().all(|e| e.meal == "Lunch"));

    // Sort orders should be sequential
    let orders: Vec<i32> = entries.iter().map(|e| e.sort_order).collect();
    assert_eq!(orders, vec![0, 1, 2]);

    // Total calories: 330 + 390 + 106.8 = 826.8
    let totals = db.daily_macro_totals(today).unwrap();
    assert!(approx(totals.calories, 826.8));
}

// ---------------------------------------------------------------------------
// 15. Frequent foods
// ---------------------------------------------------------------------------

#[test]
fn test_frequent_foods_empty() {
    let db = setup_test_db();

    let frequent = db.frequent_foods(10);
    assert!(frequent.is_empty());
}

#[test]
fn test_frequent_foods_ordering() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    // Log chicken 3 times, rice 1 time, banana 2 times
    for _ in 0..3 {
        db.add_diary_entry(today, "Lunch", 1, 200.0, Some("g"), 200.0)
            .unwrap();
    }
    db.add_diary_entry(today, "Dinner", 2, 150.0, Some("g"), 150.0)
        .unwrap();
    for _ in 0..2 {
        db.add_diary_entry(today, "Snacks", 3, 120.0, Some("g"), 120.0)
            .unwrap();
    }

    let frequent = db.frequent_foods(10);
    assert_eq!(frequent.len(), 3);

    // Chicken first (logged 3x)
    assert_eq!(frequent[0].0, 1);
    assert_eq!(frequent[0].1, "Chicken breast, raw");

    // Banana second (logged 2x)
    assert_eq!(frequent[1].0, 3);
    assert_eq!(frequent[1].1, "Banana, raw");

    // Rice third (logged 1x)
    assert_eq!(frequent[2].0, 2);
}

#[test]
fn test_frequent_foods_limit() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    db.add_diary_entry(today, "Lunch", 1, 100.0, Some("g"), 100.0)
        .unwrap();
    db.add_diary_entry(today, "Lunch", 2, 100.0, Some("g"), 100.0)
        .unwrap();
    db.add_diary_entry(today, "Lunch", 3, 100.0, Some("g"), 100.0)
        .unwrap();

    // Limit to 2
    let frequent = db.frequent_foods(2);
    assert_eq!(frequent.len(), 2);
}

#[test]
fn test_frequent_foods_across_days() {
    let db = setup_test_db();
    let day1 = date(2026, 3, 25);
    let day2 = date(2026, 3, 26);

    // Chicken on both days
    db.add_diary_entry(day1, "Lunch", 1, 200.0, Some("g"), 200.0)
        .unwrap();
    db.add_diary_entry(day2, "Lunch", 1, 200.0, Some("g"), 200.0)
        .unwrap();
    // Rice only on day1
    db.add_diary_entry(day1, "Dinner", 2, 150.0, Some("g"), 150.0)
        .unwrap();

    let frequent = db.frequent_foods(10);
    assert_eq!(frequent.len(), 2);
    assert_eq!(frequent[0].0, 1); // chicken (2 logs)
    assert_eq!(frequent[1].0, 2); // rice (1 log)
}

// ---------------------------------------------------------------------------
// Nutrient breakdown by food
// ---------------------------------------------------------------------------

#[test]
fn test_nutrient_breakdown_by_food() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    // Log chicken (200g) and rice (150g)
    db.add_diary_entry(today, "Lunch", 1, 200.0, Some("g"), 200.0)
        .unwrap();
    db.add_diary_entry(today, "Lunch", 2, 150.0, Some("g"), 150.0)
        .unwrap();

    // Breakdown for calories (nutrient 1008):
    //   Chicken: 165 kcal/100g * 200g = 330 kcal
    //   Rice:    130 kcal/100g * 150g = 195 kcal
    let breakdown = db.nutrient_breakdown_by_food(today, 1008);
    assert_eq!(breakdown.len(), 2);
    // Sorted descending by contribution
    assert_eq!(breakdown[0].0, "Chicken breast, raw");
    assert!((breakdown[0].1 - 330.0).abs() < 0.1);
    assert_eq!(breakdown[1].0, "Rice, white, cooked");
    assert!((breakdown[1].1 - 195.0).abs() < 0.1);
}

#[test]
fn test_nutrient_breakdown_empty_day() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    let breakdown = db.nutrient_breakdown_by_food(today, 1008);
    assert!(breakdown.is_empty());
}

#[test]
fn test_nutrient_breakdown_zero_nutrient() {
    let db = setup_test_db();
    let today = date(2026, 3, 27);

    // Log chicken — has 0 carbs
    db.add_diary_entry(today, "Lunch", 1, 200.0, Some("g"), 200.0)
        .unwrap();

    // Carbs (1005): chicken has 0, so HAVING contrib > 0 should filter it out
    let breakdown = db.nutrient_breakdown_by_food(today, 1005);
    assert!(breakdown.is_empty());
}

// ---------------------------------------------------------------------------
// Meal deletion
// ---------------------------------------------------------------------------

#[test]
fn test_delete_meal_removes_entries_and_record() {
    let db = setup_test_db();
    let today = date(2026, 4, 8);

    // Write the day's meal rows, as the app's delete does first
    db.ensure_daily_meals(today).unwrap();
    let meals = db.get_daily_meals(today).unwrap();
    assert!(meals.contains(&"Lunch".to_string()));

    // Add entries to Lunch
    db.add_diary_entry(today, "Lunch", 1, 200.0, Some("g"), 200.0)
        .unwrap();
    db.add_diary_entry(today, "Lunch", 2, 150.0, Some("g"), 150.0)
        .unwrap();

    // Delete all entries in Lunch
    let date_str = today.format("%Y-%m-%d").to_string();
    db.conn()
        .execute(
            "DELETE FROM diary_entries WHERE date = ?1 AND meal = ?2",
            params![date_str, "Lunch"],
        )
        .unwrap();
    // Remove the meal record
    db.conn()
        .execute(
            "DELETE FROM daily_meals WHERE date = ?1 AND meal_name = ?2",
            params![date_str, "Lunch"],
        )
        .unwrap();

    // Verify entries are gone
    let entries = db.get_diary_entries(today).unwrap();
    assert!(entries.iter().all(|e| e.meal != "Lunch"));

    // Verify meal is gone from the list
    let meals = db.get_daily_meals(today).unwrap();
    assert!(!meals.contains(&"Lunch".to_string()));
}

#[test]
fn test_delete_empty_meal() {
    let db = setup_test_db();
    let today = date(2026, 4, 8);

    // Add a custom meal with no entries
    let _meals_before = db.get_daily_meals(today).unwrap();
    db.add_daily_meal(today, "Pre-workout").unwrap();
    let meals_with = db.get_daily_meals(today).unwrap();
    assert!(meals_with.contains(&"Pre-workout".to_string()));

    // Delete the empty meal
    let date_str = today.format("%Y-%m-%d").to_string();
    db.conn()
        .execute(
            "DELETE FROM daily_meals WHERE date = ?1 AND meal_name = ?2",
            params![date_str, "Pre-workout"],
        )
        .unwrap();

    let meals_after = db.get_daily_meals(today).unwrap();
    assert!(!meals_after.contains(&"Pre-workout".to_string()));
}

// ---------------------------------------------------------------------------
// Meal paste positioning
// ---------------------------------------------------------------------------

#[test]
fn test_paste_meal_positioning_after_specific_meal() {
    let db = setup_test_db();
    let today = date(2026, 4, 8);

    // Get default meals: Breakfast, Lunch, Dinner, Snacks, written as
    // the app's paste does first
    let meals = db.get_daily_meals(today).unwrap();
    assert_eq!(meals.len(), 4);
    db.ensure_daily_meals(today).unwrap();

    // Simulate pasting a meal after "Lunch" (position 1)
    let cursor_meal = "Lunch";
    let new_meal = "Afternoon Snack";

    // Build desired order
    let mut desired = meals.clone();
    let pos = desired.iter().position(|m| m == cursor_meal).unwrap() + 1;
    desired.insert(pos, new_meal.to_string());

    // Insert and reorder
    let date_str = today.format("%Y-%m-%d").to_string();
    db.conn()
        .execute(
            "INSERT OR IGNORE INTO daily_meals (date, meal_name, sort_order) VALUES (?1, ?2, 0)",
            params![date_str, new_meal],
        )
        .unwrap();
    for (i, name) in desired.iter().enumerate() {
        db.conn()
            .execute(
                "UPDATE daily_meals SET sort_order = ?1 WHERE date = ?2 AND meal_name = ?3",
                params![i as i32, date_str, name],
            )
            .unwrap();
    }

    let updated = db.get_daily_meals(today).unwrap();
    assert_eq!(
        updated,
        vec!["Breakfast", "Lunch", "Afternoon Snack", "Dinner", "Snacks"]
    );
}

#[test]
fn test_paste_meal_at_beginning() {
    let db = setup_test_db();
    let today = date(2026, 4, 8);

    let meals = db.get_daily_meals(today).unwrap();
    db.ensure_daily_meals(today).unwrap(); // as the app's paste does
    let new_meal = "Pre-Breakfast";

    // Insert at position 0 (before all meals)
    let mut desired = meals.clone();
    desired.insert(0, new_meal.to_string());

    let date_str = today.format("%Y-%m-%d").to_string();
    db.conn()
        .execute(
            "INSERT OR IGNORE INTO daily_meals (date, meal_name, sort_order) VALUES (?1, ?2, 0)",
            params![date_str, new_meal],
        )
        .unwrap();
    for (i, name) in desired.iter().enumerate() {
        db.conn()
            .execute(
                "UPDATE daily_meals SET sort_order = ?1 WHERE date = ?2 AND meal_name = ?3",
                params![i as i32, date_str, name],
            )
            .unwrap();
    }

    let updated = db.get_daily_meals(today).unwrap();
    assert_eq!(updated[0], "Pre-Breakfast");
    assert_eq!(updated[1], "Breakfast");
}

#[test]
fn test_paste_meal_with_name_conflict() {
    let db = setup_test_db();
    let today = date(2026, 4, 8);

    let meals = db.get_daily_meals(today).unwrap();
    assert!(meals.contains(&"Lunch".to_string()));

    // Try to paste a meal named "Lunch" — should become "Lunch 2"
    let mut new_name = "Lunch".to_string();
    let mut suffix = 2;
    while meals.contains(&new_name) {
        new_name = format!("Lunch {}", suffix);
        suffix += 1;
    }
    assert_eq!(new_name, "Lunch 2");

    let _date_str = today.format("%Y-%m-%d").to_string();
    db.add_daily_meal(today, &new_name).unwrap();
    let updated = db.get_daily_meals(today).unwrap();
    assert!(updated.contains(&"Lunch".to_string()));
    assert!(updated.contains(&"Lunch 2".to_string()));
}

// ---------------------------------------------------------------------------
// Cut and restore (undo simulation)
// ---------------------------------------------------------------------------

#[test]
fn test_cut_entry_and_undo_restores() {
    let db = setup_test_db();
    let today = date(2026, 4, 8);

    let entry_id = db
        .add_diary_entry(today, "Lunch", 1, 200.0, Some("g"), 200.0)
        .unwrap();
    let entries_before = db.get_diary_entries(today).unwrap();
    assert_eq!(entries_before.len(), 1);

    // Simulate cut: save entry data, then delete
    let entry = &entries_before[0];
    let saved = (
        entry.food_id,
        entry.meal.clone(),
        entry.serving_qty,
        entry.serving_unit.clone(),
        entry.gram_weight,
    );
    db.delete_diary_entry(entry_id).unwrap();

    let entries_after_cut = db.get_diary_entries(today).unwrap();
    assert!(entries_after_cut.is_empty());

    // Simulate undo: re-add the entry
    let restored_id = db
        .add_diary_entry(
            today,
            &saved.1,
            saved.0,
            saved.2,
            saved.3.as_deref(),
            saved.4,
        )
        .unwrap();
    assert!(restored_id > 0);

    let entries_restored = db.get_diary_entries(today).unwrap();
    assert_eq!(entries_restored.len(), 1);
    assert_eq!(entries_restored[0].food_id, 1);
}

#[test]
fn test_cut_meal_and_undo_restores() {
    let db = setup_test_db();
    let today = date(2026, 4, 8);

    // Write the day's meals (Breakfast, Lunch, Dinner, Snacks), as
    // the app's cut does first
    db.ensure_daily_meals(today).unwrap();

    // Add entries to Lunch
    db.add_diary_entry(today, "Lunch", 1, 200.0, Some("g"), 200.0)
        .unwrap();
    db.add_diary_entry(today, "Lunch", 2, 150.0, Some("g"), 150.0)
        .unwrap();

    let date_str = today.format("%Y-%m-%d").to_string();

    // Save meal sort_order for undo
    let meal_sort: i32 = db
        .conn()
        .query_row(
            "SELECT sort_order FROM daily_meals WHERE date = ?1 AND meal_name = 'Lunch'",
            params![date_str],
            |row| row.get(0),
        )
        .unwrap();

    // Save entries for undo
    let entries_before = db.get_diary_entries(today).unwrap();
    let saved_entries: Vec<_> = entries_before
        .iter()
        .filter(|e| e.meal == "Lunch")
        .map(|e| {
            (
                e.food_id,
                e.serving_qty,
                e.serving_unit.clone(),
                e.gram_weight,
            )
        })
        .collect();
    assert_eq!(saved_entries.len(), 2);

    // Cut: delete entries and meal
    db.conn()
        .execute(
            "DELETE FROM diary_entries WHERE date = ?1 AND meal = 'Lunch'",
            params![date_str],
        )
        .unwrap();
    db.conn()
        .execute(
            "DELETE FROM daily_meals WHERE date = ?1 AND meal_name = 'Lunch'",
            params![date_str],
        )
        .unwrap();

    // Verify deleted
    let meals_after_cut = db.get_daily_meals(today).unwrap();
    assert!(!meals_after_cut.contains(&"Lunch".to_string()));
    let entries_after_cut = db.get_diary_entries(today).unwrap();
    assert!(entries_after_cut.iter().all(|e| e.meal != "Lunch"));

    // Undo: restore meal and entries
    db.conn().execute(
        "INSERT OR IGNORE INTO daily_meals (date, meal_name, sort_order) VALUES (?1, 'Lunch', ?2)",
        params![date_str, meal_sort],
    ).unwrap();
    for (food_id, qty, unit, grams) in &saved_entries {
        db.add_diary_entry(today, "Lunch", *food_id, *qty, unit.as_deref(), *grams)
            .unwrap();
    }

    // Verify restored
    let meals_restored = db.get_daily_meals(today).unwrap();
    assert!(meals_restored.contains(&"Lunch".to_string()));
    let entries_restored = db.get_diary_entries(today).unwrap();
    let lunch_entries: Vec<_> = entries_restored
        .iter()
        .filter(|e| e.meal == "Lunch")
        .collect();
    assert_eq!(lunch_entries.len(), 2);
}

// ---------------------------------------------------------------------------
// Multi-meal paste with positioning
// ---------------------------------------------------------------------------

#[test]
fn test_multi_meal_paste_positioning() {
    let db = setup_test_db();
    let today = date(2026, 4, 8);

    let meals = db.get_daily_meals(today).unwrap();
    // Default: Breakfast, Lunch, Dinner, Snacks, written as the app's
    // paste does first
    db.ensure_daily_meals(today).unwrap();

    // Simulate pasting 2 meals after Breakfast
    let cursor_meal = "Breakfast";
    let new_meals = vec!["Brunch".to_string(), "Second Breakfast".to_string()];

    let mut desired = meals.clone();
    let insert_pos = desired.iter().position(|m| m == cursor_meal).unwrap() + 1;
    for name in new_meals.iter().rev() {
        desired.insert(insert_pos, name.clone());
    }

    let date_str = today.format("%Y-%m-%d").to_string();
    for name in &new_meals {
        db.conn().execute(
            "INSERT OR IGNORE INTO daily_meals (date, meal_name, sort_order) VALUES (?1, ?2, 0)",
            params![date_str, name],
        ).unwrap();
    }
    for (i, name) in desired.iter().enumerate() {
        db.conn()
            .execute(
                "UPDATE daily_meals SET sort_order = ?1 WHERE date = ?2 AND meal_name = ?3",
                params![i as i32, date_str, name],
            )
            .unwrap();
    }

    let updated = db.get_daily_meals(today).unwrap();
    assert_eq!(
        updated,
        vec![
            "Breakfast",
            "Brunch",
            "Second Breakfast",
            "Lunch",
            "Dinner",
            "Snacks"
        ]
    );
}

// ---------------------------------------------------------------------------
// Copy/paste entry into different meal
// ---------------------------------------------------------------------------

#[test]
fn test_paste_entry_into_different_meal() {
    let db = setup_test_db();
    let today = date(2026, 4, 8);

    // Add chicken to Lunch
    db.add_diary_entry(today, "Lunch", 1, 200.0, Some("g"), 200.0)
        .unwrap();

    // Simulate copy entry, then paste into Dinner
    let entries = db.get_diary_entries(today).unwrap();
    let entry = &entries[0];
    let target_meal = "Dinner";

    db.add_diary_entry(
        today,
        target_meal,
        entry.food_id,
        entry.serving_qty,
        entry.serving_unit.as_deref(),
        entry.gram_weight,
    )
    .unwrap();

    let all_entries = db.get_diary_entries(today).unwrap();
    let lunch: Vec<_> = all_entries.iter().filter(|e| e.meal == "Lunch").collect();
    let dinner: Vec<_> = all_entries.iter().filter(|e| e.meal == "Dinner").collect();
    assert_eq!(lunch.len(), 1);
    assert_eq!(dinner.len(), 1);
    assert_eq!(dinner[0].food_id, 1); // chicken
}

#[test]
fn test_paste_multiple_entries_into_meal() {
    let db = setup_test_db();
    let today = date(2026, 4, 8);

    // Add entries to Lunch
    db.add_diary_entry(today, "Lunch", 1, 200.0, Some("g"), 200.0)
        .unwrap();
    db.add_diary_entry(today, "Lunch", 2, 150.0, Some("g"), 150.0)
        .unwrap();

    // Simulate paste both into Dinner
    let entries = db.get_diary_entries(today).unwrap();
    let lunch_entries: Vec<_> = entries.iter().filter(|e| e.meal == "Lunch").collect();

    for entry in &lunch_entries {
        db.add_diary_entry(
            today,
            "Dinner",
            entry.food_id,
            entry.serving_qty,
            entry.serving_unit.as_deref(),
            entry.gram_weight,
        )
        .unwrap();
    }

    let all = db.get_diary_entries(today).unwrap();
    let dinner: Vec<_> = all.iter().filter(|e| e.meal == "Dinner").collect();
    assert_eq!(dinner.len(), 2);
}

// ---------------------------------------------------------------------------
// Clone day
// ---------------------------------------------------------------------------

#[test]
fn test_clone_day_to_different_date() {
    let db = setup_test_db();
    let day1 = date(2026, 4, 8);
    let day2 = date(2026, 4, 9);

    db.add_diary_entry(day1, "Breakfast", 1, 200.0, Some("g"), 200.0)
        .unwrap();
    db.add_diary_entry(day1, "Lunch", 2, 150.0, Some("g"), 150.0)
        .unwrap();
    db.add_diary_entry(day1, "Dinner", 3, 120.0, Some("g"), 120.0)
        .unwrap();

    let count = db.clone_day(day1, day2).unwrap();
    assert_eq!(count, 3);

    let entries = db.get_diary_entries(day2).unwrap();
    assert_eq!(entries.len(), 3);

    // Verify meals preserved
    let meals: Vec<&str> = entries.iter().map(|e| e.meal.as_str()).collect();
    assert!(meals.contains(&"Breakfast"));
    assert!(meals.contains(&"Lunch"));
    assert!(meals.contains(&"Dinner"));
}

// ---------------------------------------------------------------------------
// Nutrient description coverage
// ---------------------------------------------------------------------------

#[test]
fn test_all_tracked_nutrients_have_descriptions() {
    use nutriterm::nutrition::*;

    let nutrient_ids = [
        ENERGY_KCAL,
        PROTEIN,
        TOTAL_FAT,
        CARBOHYDRATE,
        FIBER,
        SUGAR,
        SATURATED_FAT,
        MONOUNSATURATED_FAT,
        POLYUNSATURATED_FAT,
        TRANS_FAT,
        CHOLESTEROL,
        VITAMIN_A,
        VITAMIN_C,
        VITAMIN_D,
        VITAMIN_E,
        VITAMIN_K,
        THIAMIN,
        RIBOFLAVIN,
        NIACIN,
        PANTOTHENIC_ACID,
        VITAMIN_B6,
        FOLATE,
        VITAMIN_B12,
        CALCIUM,
        IRON,
        MAGNESIUM,
        PHOSPHORUS,
        POTASSIUM,
        SODIUM,
        ZINC,
        COPPER,
        MANGANESE,
        SELENIUM,
        WATER,
        ALCOHOL,
        CAFFEINE,
        CHOLINE,
        BETA_CAROTENE,
        ALPHA_CAROTENE,
        LYCOPENE,
        LUTEIN_ZEAXANTHIN,
        RETINOL,
        EPA,
        DHA,
        PUFA_18_3,
        PUFA_18_2,
        MUFA_18_1,
        TRYPTOPHAN,
        THREONINE,
        ISOLEUCINE,
        LEUCINE,
        LYSINE,
        METHIONINE,
        PHENYLALANINE,
        VALINE,
        HISTIDINE,
        ALANINE,
        ARGININE,
        ASPARTIC_ACID,
        GLUTAMIC_ACID,
        GLYCINE,
        PROLINE,
        SERINE,
        TYROSINE,
    ];

    for &nid in &nutrient_ids {
        let desc = nutrient_description(nid);
        assert_ne!(
            desc, "No description available.",
            "Missing description for nutrient ID {}",
            nid
        );
        assert!(
            desc.len() > 50,
            "Description too short for nutrient ID {}: '{}'",
            nid,
            desc
        );
    }
}

// ---------------------------------------------------------------------------
// Daily meal management
// ---------------------------------------------------------------------------

#[test]
fn test_daily_meals_initialized_from_defaults() {
    let db = setup_test_db();
    let today = date(2026, 4, 8);

    let meals = db.get_daily_meals(today).unwrap();
    assert!(meals.len() >= 4); // At least the defaults
    assert!(meals.contains(&"Breakfast".to_string()));
    assert!(meals.contains(&"Lunch".to_string()));
    assert!(meals.contains(&"Dinner".to_string()));
    assert!(meals.contains(&"Snacks".to_string()));
}

#[test]
fn test_add_and_remove_daily_meal() {
    let db = setup_test_db();
    let today = date(2026, 4, 8);

    db.get_daily_meals(today).unwrap(); // initialize
    db.add_daily_meal(today, "Late Night").unwrap();

    let meals = db.get_daily_meals(today).unwrap();
    assert!(meals.contains(&"Late Night".to_string()));

    // Can remove empty meal
    assert!(db.remove_daily_meal(today, "Late Night").unwrap());
    let meals = db.get_daily_meals(today).unwrap();
    assert!(!meals.contains(&"Late Night".to_string()));
}

#[test]
fn test_cannot_remove_meal_with_entries() {
    let db = setup_test_db();
    let today = date(2026, 4, 8);

    db.get_daily_meals(today).unwrap(); // initialize
    db.add_diary_entry(today, "Lunch", 1, 200.0, Some("g"), 200.0)
        .unwrap();

    // remove_daily_meal should refuse if entries exist
    assert!(!db.remove_daily_meal(today, "Lunch").unwrap());
}

// ---------------------------------------------------------------------------
// Nutrient Targets Workflow
// ---------------------------------------------------------------------------

#[test]
fn test_nutrient_target_customization_workflow() {
    let db = setup_test_db();

    // Default RDA for Protein (male, 30) is 56g
    let default = nutrition::get_effective_rda(&db, 1003, "male", 30).unwrap();
    assert_eq!(default.rda, Some(56.0));

    // Set custom target
    assert!(db.set_custom_target(1003, Some(120.0), Some(250.0)));

    // Effective RDA now uses custom
    let custom = nutrition::get_effective_rda(&db, 1003, "male", 30).unwrap();
    assert_eq!(custom.rda, Some(120.0));
    assert_eq!(custom.ul, Some(250.0));

    // Revert single target
    db.delete_custom_target(1003);
    let reverted = nutrition::get_effective_rda(&db, 1003, "male", 30).unwrap();
    assert_eq!(reverted.rda, Some(56.0));

    // Set multiple custom targets then revert all
    db.set_custom_target(1003, Some(100.0), None);
    db.set_custom_target(1004, Some(70.0), None);
    db.delete_all_custom_targets();
    assert!(db.get_custom_target(1003).is_none());
    assert!(db.get_custom_target(1004).is_none());
}

#[test]
fn test_nutrient_target_partial_override() {
    let db = setup_test_db();

    // Calcium (1087) has default RDA=1000, UL=2500
    // Only override RDA, UL should remain
    db.set_custom_target(1087, Some(1200.0), None);

    let result = nutrition::get_effective_rda(&db, 1087, "male", 30).unwrap();
    assert_eq!(result.rda, Some(1200.0));
    assert_eq!(result.ul, Some(2500.0)); // default UL preserved
}

// ---------------------------------------------------------------------------
// Sleep Tracking Workflow
// ---------------------------------------------------------------------------

#[test]
fn test_sleep_tracking_workflow() {
    let db = setup_test_db();
    let today = date(2026, 4, 1);
    let yesterday = date(2026, 3, 31);

    // No sleep logged initially
    assert!(db.get_sleep(today).is_none());
    assert!(db.get_sleep(yesterday).is_none());

    // Log sleep on two days
    db.log_sleep(yesterday, 6.5).unwrap();
    db.log_sleep(today, 8.0).unwrap();

    assert!(approx(db.get_sleep(yesterday).unwrap(), 6.5));
    assert!(approx(db.get_sleep(today).unwrap(), 8.0));

    // Update today's sleep
    db.log_sleep(today, 7.5).unwrap();
    assert!(approx(db.get_sleep(today).unwrap(), 7.5));

    // Yesterday unchanged
    assert!(approx(db.get_sleep(yesterday).unwrap(), 6.5));
}

// ---------------------------------------------------------------------------
// Daily Notes Workflow
// ---------------------------------------------------------------------------

#[test]
fn test_notes_workflow() {
    let db = setup_test_db();
    let today = date(2026, 4, 1);

    // No note initially
    assert!(db.get_note(today).is_none());

    // Save a note
    db.save_note(today, "Ate really well today").unwrap();
    assert_eq!(db.get_note(today).unwrap(), "Ate really well today");

    // Edit the note
    db.save_note(today, "Updated: good nutrition day").unwrap();
    assert_eq!(db.get_note(today).unwrap(), "Updated: good nutrition day");

    // Delete note with empty string
    db.save_note(today, "").unwrap();
    assert!(db.get_note(today).is_none());
}

// ---------------------------------------------------------------------------
// Clone Day Workflow
// ---------------------------------------------------------------------------

#[test]
fn test_clone_day_workflow() {
    let db = setup_test_db();
    let day1 = date(2026, 4, 1);
    let day2 = date(2026, 4, 2);

    // Log food on day1
    db.add_diary_entry(day1, "Breakfast", 3, 1.0, Some("100g"), 100.0)
        .unwrap(); // banana
    db.add_diary_entry(day1, "Lunch", 1, 1.0, Some("200g"), 200.0)
        .unwrap(); // chicken
    db.add_diary_entry(day1, "Dinner", 2, 1.0, Some("150g"), 150.0)
        .unwrap(); // rice

    // Clone day1 → day2
    let count = db.clone_day(day1, day2).unwrap();
    assert_eq!(count, 3);

    // Verify day2 has same entries
    let entries = db.get_diary_entries(day2).unwrap();
    assert_eq!(entries.len(), 3);

    // Verify day1 unchanged
    let entries1 = db.get_diary_entries(day1).unwrap();
    assert_eq!(entries1.len(), 3);

    // Verify macros match
    let totals1 = db.daily_macro_totals(day1).unwrap();
    let totals2 = db.daily_macro_totals(day2).unwrap();
    assert!(approx(totals1.calories, totals2.calories));
    assert!(approx(totals1.protein, totals2.protein));
}

// ---------------------------------------------------------------------------
// Dates With Entries
// ---------------------------------------------------------------------------

#[test]
fn test_dates_with_entries_range() {
    let db = setup_test_db();
    let d1 = date(2026, 4, 1);
    let d3 = date(2026, 4, 3);
    let d5 = date(2026, 4, 5);
    let range_start = date(2026, 4, 1);
    let range_end = date(2026, 4, 7);

    db.add_diary_entry(d1, "Lunch", 1, 1.0, None, 100.0)
        .unwrap();
    db.add_diary_entry(d3, "Lunch", 2, 1.0, None, 100.0)
        .unwrap();
    db.add_diary_entry(d5, "Lunch", 3, 1.0, None, 100.0)
        .unwrap();

    let dates = db.dates_with_entries(range_start, range_end);
    assert_eq!(dates.len(), 3);
    assert!(dates.contains(&d1));
    assert!(dates.contains(&d3));
    assert!(dates.contains(&d5));

    // Narrow range
    let dates = db.dates_with_entries(d3, d5);
    assert_eq!(dates.len(), 2);
}

// ---------------------------------------------------------------------------
// Nutrient Breakdown by Food
// ---------------------------------------------------------------------------

#[test]
fn test_nutrient_breakdown_workflow() {
    let db = setup_test_db();
    let today = date(2026, 4, 1);

    // Log chicken (31g protein/100g) and rice (2.7g protein/100g)
    db.add_diary_entry(today, "Lunch", 1, 1.0, Some("200g"), 200.0)
        .unwrap();
    db.add_diary_entry(today, "Lunch", 2, 1.0, Some("300g"), 300.0)
        .unwrap();

    // Protein breakdown (nutrient 1003)
    let breakdown = db.nutrient_breakdown_by_food(today, 1003);
    assert_eq!(breakdown.len(), 2);

    // Chicken should be first (higher protein contribution)
    assert_eq!(breakdown[0].0, "Chicken breast, raw");
    assert!(approx(breakdown[0].1, 62.0)); // 31g * 200/100
    assert_eq!(breakdown[1].0, "Rice, white, cooked");
    assert!(approx(breakdown[1].1, 8.1)); // 2.7g * 300/100
}
