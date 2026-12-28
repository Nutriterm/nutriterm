//! Every screen and dialog is drawn, at sizes from tiny to wide.

use super::test_support::*;
use super::*;
use chrono::Duration;

const VIEWS: [View; 4] = [View::Diary, View::Dashboard, View::Trends, View::Profile];

/// A diary with something in every part of the screen.
fn lived_in() -> Result<Shared> {
    let mut s = shared()?;
    let food = s.food("Barley soup with a name longer than its column")?;
    for back in 0..30 {
        let day = s.day - Duration::days(back);
        for meal in ["Breakfast", "Lunch"] {
            let grams = 100.0 + back as f64;
            s.other.add_diary_entry(day, meal, food, 1.0, None, grams)?;
        }
        s.other.log_weight(day, 80.0 + back as f64 / 10.0, None)?;
        s.other.log_body_fat(day, 20.0, None)?;
        s.other.log_sleep(day, 7.5)?;
        s.other.log_water(day, 1500)?;
    }
    s.other.save_note(s.day, "Slept well")?;
    s.other.add_activity(s.day, "Walk", 200, true)?;
    s.other.save_day_as_template(s.day, "Usual day")?;
    s.other.save_profile(&crate::db::UserProfile {
        age: Some(40),
        sex: Some("female".into()),
        height_cm: Some(170.0),
        calorie_target: Some(2000),
        nutrition_mode: "targets".into(),
        ..Default::default()
    })?;
    s.app.tick();
    Ok(s)
}

/// Each dialog, and words only it shows.
fn dialogs(s: &mut Shared) -> Vec<(InputMode, &'static str)> {
    use InputMode::*;
    s.app.deleting_meal_name = "Lunch".into();
    s.app.pending_delete = Some(PendingDelete::FoodEntry(Box::new(DiaryEntry {
        food_name: "Barley soup".into(),
        ..s.app.diary_entries[0].clone()
    })));
    s.app.calendar_view_date = NaiveDate::from_ymd_opt(2026, 3, 2).unwrap();
    s.app.calendar_year_cursor = 2026;
    s.app.recent.foods = s.app.db.recent_foods(9).unwrap();
    s.app.load_frequent_foods();
    s.app.refresh_catalog_results();
    s.app.target_list = App::editable_target_ids();
    s.app.recipe_ingredients = vec![RecipeIngredient {
        food_id: 1,
        food_name: "Barley".into(),
        gram_weight: 100.0,
    }];
    vec![
        (Search, "Search Foods"),
        (Repeat, "Repeat"),
        (QuickCalories, "kcal"),
        (ConfirmServing, "Serving"),
        (WeightInput, "Log Weight"),
        (BodyFatInput, "Log Body Fat"),
        (SleepInput, "Log Sleep"),
        (NoteInput, "Daily Note"),
        (RenameMeal, "Rename Meal"),
        (AddMealInput, "New Meal Name"),
        (CalendarPicker, "March 2026"),
        (CalendarMonthPicker, "Month"),
        (CalendarYearPicker, "Year"),
        (DayActions, "Day Actions"),
        (SaveDayTemplate, "Save Day As Template"),
        (ApplyDayTemplate, "Usual day"),
        (ConfirmReplaceWithTemplate, "Replace Day"),
        (ConfirmClearDay, "Clear Day"),
        (ConfirmClonePreviousDay, "Clone Previous Day"),
        (ConfirmCloneDayToToday, "Clone This Day to Today"),
        (ConfirmDeleteMeal, "Delete Meal"),
        (ConfirmDeleteEntry, "Delete Entry"),
        (CreateFood, "Name"),
        (CreateFoodPicker, "Build a recipe"),
        (CreateFoodRecipe, "Create from Ingredients"),
        (RecipeSearch, "ngredient"),
        (RecipeAmount, "Cancel edit"),
        (ActivityInput, "Activity"),
        (ActivityCatalogSearch, "Search activities"),
        (Options, "Options"),
        (Updates, "Check for Updates"),
        (Sync, "Sync & Storage"),
        (NutrientTargets, "Nutrient Targets"),
        (NutrientTargetEdit, "Nutrient Targets"),
        (Legal, "Legal & Disclaimer"),
    ]
}

#[test]
fn every_dialog_is_drawn_at_every_size() -> Result<()> {
    let mut s = lived_in()?;
    let mut wrong = vec![];
    for (mode, words) in dialogs(&mut s) {
        s.app.input_mode = mode;
        for (width, height) in [(1, 1), (8, 3), (30, 8), (50, 14), (80, 24), (200, 60)] {
            for view in VIEWS {
                s.app.view = view;
                s.draw_at(width, height);
            }
        }
        s.app.view = View::Diary;
        s.app.input_mode = InputMode::Normal;
        let plain = lines(&s.draw_at(120, 40));
        s.app.input_mode = mode;
        let open = lines(&s.draw_at(120, 40));
        let count = |screen: &str| screen.matches(words).count();
        if count(&open) <= count(&plain) {
            wrong.push(format!("{mode:?} does not show {words:?}:\n{open}"));
        }
    }
    check(wrong)
}

#[test]
fn every_view_is_drawn_at_every_size() -> Result<()> {
    let mut s = lived_in()?;
    for (view, words) in [
        (View::Diary, "Barley soup"),
        (View::Dashboard, "Vitamins & Minerals"),
        (View::Trends, "Traces"),
        (View::Profile, "ENERGY ESTIMATE"),
    ] {
        s.app.view = view;
        for width in [1, 5, 20, 40, 60, 79, 80, 100, 140, 250] {
            for height in [1, 2, 4, 7, 12, 24, 50] {
                s.draw_at(width, height);
            }
        }
        let screen = lines(&s.draw_at(120, 45));
        assert!(screen.contains(words), "{view:?}:\n{screen}");
        s.app.show_help = true;
        s.draw_at(30, 8);
        let help = lines(&s.draw_at(120, 45));
        assert_ne!(help, screen, "{view:?}");
        s.app.show_help = false;
    }
    Ok(())
}

#[test]
fn the_profile_draws_every_mode_and_each_of_its_editors() -> Result<()> {
    let mut s = lived_in()?;
    s.size = (120, 45);
    for (mode, words) in [
        ("recommended", "Recommended"),
        ("targets", "Custom Targets"),
        ("macros", "Macro Split"),
    ] {
        s.profile(mode)?;
        assert!(s.screen().contains(words), "{mode}:\n{}", s.screen());
        for cursor in s.app.profile_navigable_indices() {
            s.app.profile_cursor = cursor;
            s.press(KeyCode::Enter);
            for (width, height) in [(30, 8), (80, 24), (160, 50)] {
                s.draw_at(width, height);
            }
            if s.app.input_mode == InputMode::EditProfile {
                s.retype("12");
                assert!(s.screen().contains("12"), "{mode}, row {cursor}");
                if s.app.field_has_unit_selector() {
                    s.press(KeyCode::Right);
                    s.press(KeyCode::Right);
                    s.press(KeyCode::Enter);
                    s.draw();
                }
                s.app.input_mode = InputMode::Normal;
                s.app.profile_editing = false;
                s.app.profile_unit_open = false;
                s.app.profile_unit_focus = false;
            }
        }
    }
    Ok(())
}

#[test]
fn the_weight_unit_list_and_a_long_note_fit_small_terminals() -> Result<()> {
    let mut s = lived_in()?;
    s.open_weight();
    s.press(KeyCode::Right);
    s.press(KeyCode::Enter);
    assert!(s.screen().contains("lbs"), "{}", s.screen());
    for (width, height) in [(1, 1), (20, 5), (36, 13), (80, 24)] {
        s.draw_at(width, height);
    }
    s.press(KeyCode::Esc);
    s.press(KeyCode::Esc);
    s.press(KeyCode::Esc);
    s.open_note();
    s.text(&"słowo 📝 ".repeat(60));
    for (width, height) in [(1, 1), (20, 5), (36, 13), (80, 24)] {
        s.draw_at(width, height);
    }
    Ok(())
}

/// Ten percent of 2,527 kcal, activity and digestion included, is
/// 28.077777777777776 g.
#[test]
fn a_calculated_target_is_rounded() -> Result<()> {
    let mut s = lived_in()?;
    let mut profile = s.other.get_profile()?;
    profile.calorie_target = Some(2310);
    profile.nutrition_mode = "recommended".into();
    s.other.save_profile(&profile)?;
    s.app.tick();
    s.app.target_list = vec![crate::nutrition::SATURATED_FAT];
    s.app.input_mode = InputMode::NutrientTargets;
    let list = s.screen();
    assert!(list.contains(" 28.08 g "), "{list}");
    s.app
        .open_target_edit_for(crate::nutrition::SATURATED_FAT, InputMode::NutrientTargets);
    assert_eq!(s.app.input_buffer, "28.08");
    Ok(())
}

#[test]
fn a_nutrient_tooltip_shows_all_of_its_text() -> Result<()> {
    let mut s = lived_in()?;
    let small = s.food("Lemon")?;
    s.log("Lunch", small, 10.0)?;
    s.app.tick();
    let (width, height) = (120, 40);
    s.size = (width, height);
    let sidebar = ui::sidebar_start(width);
    let row = s.find("Protein  ").1;
    s.mouse(MouseEventKind::Moved, sidebar + 18, row);
    let shares = s.screen();
    assert!(shares.contains("5%"), "{shares}");

    // A food without a value makes the total incomplete, and that is said.
    assert!(!shares.contains("No value from"), "{shares}");
    let broth = s.app.db.insert_custom_food(
        "Broth",
        [Some(10.0), None, None, None, None, None, None],
        None,
    )?;
    s.log("Lunch", broth, 100.0)?;
    s.app.hover_nutrient = None;
    s.mouse(MouseEventKind::Moved, sidebar + 18, row);
    let entries = s.app.db.nutrient_report(s.app.selected_date)?.entries;
    let shown = s.screen();
    let missing = format!("No value from 1 of {entries} entries");
    assert!(shown.contains(&missing), "{shown}");
    assert!(shown.contains("g+?"), "{shown}");

    // Small targets keep their decimals.
    s.app.hover_nutrient = Some(HoverNutrient {
        nutrient_id: crate::nutrition::TRYPTOPHAN,
        name: "Tryptophan".into(),
        unit: "g".into(),
        screen_x: 90,
        screen_y: 20,
        breakdown: Vec::new(),
    });
    let shown = s.screen();
    assert!(shown.contains("RDA 0.35g"), "{shown}");

    s.app.hover_nutrient = None;
    s.app.view = View::Dashboard;
    for &nutrient_id in crate::nutrition::ALL_TRACKED_NUTRIENTS {
        s.app.hover_description = Some(HoverDescription {
            nutrient_id,
            name: "Name".into(),
            screen_x: 5,
            screen_y: 5,
        });
        let shown = s.screen();
        let text = crate::nutrition::nutrient_description(nutrient_id);
        for word in text.split_whitespace() {
            assert!(shown.contains(word), "{word} of {text}\n{shown}");
        }
    }
    Ok(())
}
