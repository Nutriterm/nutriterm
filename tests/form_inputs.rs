use crossterm::event::{
    KeyCode::{self, *},
    KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use nutriterm::{
    app::{App, CreateFoodField, DiaryRow, InputMode, INLINE_TARGET_IDS},
    config::Config,
    db::Database,
    legal::ACK_SETTING_KEY,
    ui,
};
use ratatui::{backend::TestBackend, Terminal};

fn app() -> App {
    let db = Database::open_in_memory().unwrap();
    db.set_setting(ACK_SETTING_KEY, "2026-01-01T00:00:00")
        .unwrap();
    App::new(Config::default(), db)
}

fn keys(app: &mut App, codes: &[KeyCode]) {
    for &code in codes {
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        keys(app, &[Char(c)]);
    }
}

fn clear_input(app: &mut App) {
    for _ in 0..app.input_buffer.len() {
        keys(app, &[Backspace]);
    }
}

fn screen(app: &App, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| ui::render(f, app)).unwrap();
    let buf = terminal.backend().buffer();
    (0..height)
        .map(|y| (0..width).map(|x| buf[(x, y)].symbol()).collect())
        .collect()
}

#[test]
fn weight_unit_change_preserves_precision_and_a_cli_note() {
    let mut app = app();
    app.weight_unit_kg = true;
    let day = app.selected_date;
    app.db.log_weight(day, 80.024, Some("test note")).unwrap();
    app.refresh_diary();
    app.diary_cursor = 0;
    keys(&mut app, &[Enter, Tab, Enter, Down, Enter]);
    assert!(!app.weight_unit_kg);
    assert_eq!(app.input_buffer, "176.4");
    keys(&mut app, &[Enter]);
    assert_eq!(app.db.get_weight(day), Some(80.024));

    keys(&mut app, &[Enter]);
    clear_input(&mut app);
    type_text(&mut app, "180");
    keys(&mut app, &[Tab, Enter, Up, Enter, Enter]);
    assert_eq!(app.db.get_weight(day), Some(180.0 / 2.20462));
    let note: String = app
        .db
        .conn()
        .query_row("SELECT note FROM weight_log", [], |r| r.get(0))
        .unwrap();
    assert_eq!(note, "test note");
}

#[test]
fn height_uses_both_fields_and_round_trips_without_drift() {
    let mut app = app();
    let mut profile = app.db.get_profile().unwrap();
    profile.height_cm = Some(178.0);
    app.db.save_profile(&profile).unwrap();
    app.height_unit_cm = false;
    keys(&mut app, &[Char('4')]);
    app.profile_cursor = 2;
    keys(&mut app, &[Enter, Tab, Tab, Enter, Up, Enter]);
    assert!(app.height_unit_cm);
    assert_eq!(app.input_buffer, "178");
    keys(&mut app, &[Tab, Enter]);
    assert_eq!(app.db.get_profile().unwrap().height_cm, Some(178.0));

    keys(&mut app, &[Enter, Tab, Enter, Down, Enter, Tab]);
    assert_eq!(app.height_feet_buf, "5");
    assert_eq!(app.height_inches_buf, "10");
    keys(&mut app, &[Tab, Backspace, Char('2'), Enter]);
    assert_eq!(app.input_mode, InputMode::EditProfile);
    assert_eq!(app.db.get_profile().unwrap().height_cm, Some(178.0));
    keys(
        &mut app,
        &[
            Backspace,
            Backspace,
            Char('8'),
            Tab,
            Enter,
            Up,
            Enter,
            Tab,
            Enter,
        ],
    );
    assert_eq!(app.db.get_profile().unwrap().height_cm, Some(68.0 * 2.54));
}

#[test]
fn malformed_profile_fields_keep_the_previous_value_and_allow_correction() {
    let mut app = app();
    let mut profile = app.db.get_profile().unwrap();
    profile.calorie_target = Some(2100);
    profile.activity_level = Some("custom".into());
    profile.height_cm = Some(172.0);
    app.db.save_profile(&profile).unwrap();
    keys(&mut app, &[Char('4')]);
    app.profile_cursor = 4;
    keys(&mut app, &[Enter, Char('x'), Enter]);
    assert_eq!(app.input_mode, InputMode::EditProfile);
    assert_eq!(app.db.get_profile().unwrap().calorie_target, Some(2100));
    clear_input(&mut app);
    keys(&mut app, &[Enter]);
    assert_eq!(app.db.get_profile().unwrap().calorie_target, None);
    app.height_unit_cm = true;
    app.profile_cursor = 2;
    keys(&mut app, &[Enter]);
    clear_input(&mut app);
    type_text(&mut app, "13");
    keys(&mut app, &[Enter]);
    assert_eq!(app.input_mode, InputMode::EditProfile);
    assert_eq!(app.db.get_profile().unwrap().height_cm, Some(172.0));
}

#[test]
fn inline_targets_keep_precision_and_reject_malformed_values() {
    let mut app = app();
    let mut profile = app.db.get_profile().unwrap();
    profile.nutrition_mode = "targets".into();
    app.db.save_profile(&profile).unwrap();
    keys(&mut app, &[Char('4')]);
    app.profile_cursor = 6;
    let id = INLINE_TARGET_IDS[0];
    keys(&mut app, &[Enter, Enter]);
    assert_eq!(app.db.get_custom_target(id), None);
    assert!(app.db.set_custom_target(id, Some(65.75), Some(100.0)));
    keys(&mut app, &[Enter]);
    assert_eq!(app.input_buffer, "65.75");
    keys(&mut app, &[Enter, Enter, Char('.'), Enter]);
    assert_eq!(app.input_mode, InputMode::EditProfile);
    assert_eq!(
        app.db.get_custom_target(id),
        Some((Some(65.75), Some(100.0)))
    );
    clear_input(&mut app);
    keys(&mut app, &[Enter]);
    assert_eq!(app.db.get_custom_target(id), Some((None, Some(100.0))));
}

#[test]
fn recipe_portion_weight_and_label_are_independently_optional() {
    for (label, grams, count, expected, description) in [
        ("", "50", "", 50.0, "1 serving"),
        ("bowl", "50", "", 50.0, "bowl"),
        ("bowl", "", "2", 50.0, "bowl"),
        ("", "", "4", 25.0, "1 serving"),
    ] {
        let mut app = app();
        app.db.create_custom_food("Oats", 400., 0., 0., 0.).unwrap();
        keys(&mut app, &[Char('/'), Enter, Char('r')]);
        type_text(&mut app, "Porridge");
        keys(&mut app, &[Tab]);
        type_text(&mut app, label);
        keys(&mut app, &[Tab]);
        type_text(&mut app, grams);
        keys(&mut app, &[Tab]);
        type_text(&mut app, count);
        keys(&mut app, &[Tab, Enter]);
        type_text(&mut app, "Oats");
        keys(&mut app, &[Enter, F(10), Char('/')]);
        type_text(&mut app, "Porridge");
        keys(&mut app, &[Enter]);
        let calories = format!("{} kcal", 4.0 * expected);
        assert!(screen(&app, 120, 40).iter().any(|s| s.contains(&calories)));
        keys(&mut app, &[Enter]);
        let entry = &app.db.get_diary_entries(app.selected_date).unwrap()[0];
        assert_eq!(entry.gram_weight, expected);
        assert_eq!(entry.serving_unit.as_deref(), Some(description));
    }
}

#[test]
fn quantity_replaces_prefill_and_meal_edit_undo_restores_both() {
    let mut app = app();
    app.db
        .insert_custom_food("Rice", [Some(100.); 7], Some(("cup", 160.)))
        .unwrap();
    keys(&mut app, &[Char('/')]);
    type_text(&mut app, "Rice");
    keys(&mut app, &[Enter, Char('2'), Enter]);
    let day = app.selected_date;
    let original = app.db.get_diary_entries(day).unwrap().remove(0);
    assert_eq!(original.gram_weight, 320.);
    assert_eq!(original.meal, "Breakfast");
    app.diary_cursor = app
        .diary_rows
        .iter()
        .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
        .unwrap();
    keys(&mut app, &[Enter, Tab, Down]);
    type_text(&mut app, "75.5");
    keys(&mut app, &[Enter]);
    let changed = app.db.get_diary_entries(day).unwrap().remove(0);
    assert_eq!(changed.meal, "Lunch");
    assert_eq!(changed.gram_weight, 75.5);
    app.handle_key(KeyEvent::new(Char('z'), KeyModifiers::CONTROL));
    let restored = app.db.get_diary_entries(day).unwrap().remove(0);
    assert_eq!(restored.id, original.id);
    assert_eq!(restored.meal, original.meal);
    assert_eq!(restored.serving_unit, original.serving_unit);
    assert_eq!(restored.serving_qty, original.serving_qty);
    assert_eq!(restored.gram_weight, original.gram_weight);
}

#[test]
fn failed_meal_change_also_leaves_the_previous_amount_in_place() {
    let mut app = app();
    let id = app.db.create_custom_food("Oats", 400., 0., 0., 0.).unwrap();
    let day = app.selected_date;
    app.db
        .add_diary_entry(day, "Breakfast", id, 1., None, 100.)
        .unwrap();
    app.refresh_diary();
    app.db
        .conn()
        .execute_batch(
            "CREATE TEMP TRIGGER reject_lunch BEFORE UPDATE OF meal ON diary_entries
         WHEN NEW.meal = 'Lunch' BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
        )
        .unwrap();
    app.diary_cursor = app
        .diary_rows
        .iter()
        .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
        .unwrap();
    keys(&mut app, &[Enter, Tab, Char('5'), Enter]);
    assert_eq!(app.input_mode, InputMode::ConfirmServing);
    let entry = &app.db.get_diary_entries(day).unwrap()[0];
    assert_eq!(entry.meal, "Breakfast");
    assert_eq!(entry.gram_weight, 100.);
}

#[test]
fn search_clicks_match_rendered_foods_after_scrolling_and_with_frequent_header() {
    let mut app = app();
    for i in 0..40 {
        let id = app
            .db
            .create_custom_food(&format!("Oats {i:02}"), 400., 0., 0., 0.)
            .unwrap();
        if i < 3 {
            app.db
                .add_diary_entry(app.selected_date, "Breakfast", id, 1., None, 100.)
                .unwrap();
        }
    }
    app.rebuild_search_index();
    let (w, h) = crossterm::terminal::size().unwrap_or((80, 24));
    for query in ["", "Oats"] {
        keys(&mut app, &[Char('/')]);
        type_text(&mut app, query);
        app.force_flush_pending_search();
        for index in [0, app.search_results.len() - 1] {
            app.search_cursor = index;
            let lines = screen(&app, w, h);
            let (y, expected) = lines
                .iter()
                .enumerate()
                .find_map(|(y, line)| {
                    let index = app
                        .search_results
                        .iter()
                        .position(|r| line.contains(&r.description))?;
                    Some((y, index))
                })
                .expect("visible food");
            app.handle_mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: w / 2,
                row: y as u16,
                modifiers: KeyModifiers::NONE,
            });
            assert_eq!(app.search_cursor, expected);
            assert_eq!(app.input_mode, InputMode::Search);
        }
        click_create(&mut app);
        keys(&mut app, &[Esc]);
    }
}

fn click_create(app: &mut App) {
    let (w, h) = crossterm::terminal::size().unwrap_or((80, 24));
    let row = screen(app, w, h)
        .iter()
        .position(|line| line.contains("+ Create custom food"))
        .expect("visible Create row");
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: w / 2,
        row: row as u16,
        modifiers: KeyModifiers::NONE,
    });
    assert_eq!(app.input_mode, InputMode::CreateFoodPicker);
}

#[test]
fn create_click_opens_picker_with_empty_or_pending_search() {
    let mut app = app();
    keys(&mut app, &[Char('/')]);
    click_create(&mut app);
    keys(&mut app, &[Char('m')]);
    assert_eq!(app.input_mode, InputMode::CreateFood);

    keys(&mut app, &[Esc, Char('/')]);
    type_text(&mut app, "oats");
    assert!(app.pending_search_at.is_some());
    click_create(&mut app);
    assert!(app.pending_search_at.is_none());
    assert!(app.input_buffer.is_empty());
    keys(&mut app, &[Char('r')]);
    assert_eq!(app.input_mode, InputMode::CreateFoodRecipe);
}

#[test]
fn food_picker_click_opens_either_row_even_when_the_other_is_selected() {
    let mut app = app();
    let (w, h) = crossterm::terminal::size().unwrap_or((80, 24));
    let click = |column, row| MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    };
    for (label, mode) in [
        ("Build a recipe", InputMode::CreateFoodRecipe),
        ("Enter nutrition", InputMode::CreateFood),
    ] {
        keys(&mut app, &[Char('/'), Enter]);
        if mode == InputMode::CreateFood {
            keys(&mut app, &[Down]);
        }
        let rows = screen(&app, w, h);
        let y = rows.iter().position(|line| line.contains(label)).unwrap() as u16;
        assert!(!rows[y as usize].contains("▸ m /") && !rows[y as usize].contains("▸ r /"));
        app.handle_mouse(click(0, y));
        app.handle_mouse(click(w / 2, y - 2));
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            ..click(w / 2, y)
        });
        assert_eq!(app.input_mode, InputMode::CreateFoodPicker);
        app.handle_mouse(click(w / 2, y));
        assert_eq!(app.input_mode, mode);
        keys(&mut app, &[Esc]);
    }
}

#[test]
fn food_picker_keeps_wheel_navigation_in_the_popup_and_resets_on_reopen() {
    let mut app = app();
    let cursor = app.diary_cursor;
    let (w, h) = crossterm::terminal::size().unwrap_or((80, 24));
    keys(&mut app, &[Char('/'), Enter]);
    for (kind, label) in [
        (MouseEventKind::ScrollDown, "Build a recipe"),
        (MouseEventKind::ScrollUp, "Enter nutrition"),
        (MouseEventKind::ScrollDown, "Build a recipe"),
    ] {
        for _ in 0..2 {
            app.handle_mouse(MouseEvent {
                kind,
                column: w / 2,
                row: h / 2,
                modifiers: KeyModifiers::NONE,
            });
        }
        assert_eq!(app.diary_cursor, cursor);
        assert_eq!(app.input_mode, InputMode::CreateFoodPicker);
        assert!(screen(&app, w, h)
            .iter()
            .any(|r| r.contains('▸') && r.contains(label)));
    }
    keys(&mut app, &[Enter]);
    assert_eq!(app.input_mode, InputMode::CreateFoodRecipe);
    keys(&mut app, &[Esc, Char('/'), Enter, Enter]);
    assert_eq!(app.input_mode, InputMode::CreateFood);
}

#[test]
fn food_picker_cycles_with_keys_and_preserves_direct_shortcuts() {
    let mut app = app();
    for (codes, expected) in [
        (&[Up, Enter][..], InputMode::CreateFoodRecipe),
        (&[Down, Enter], InputMode::CreateFoodRecipe),
        (&[Tab, Enter], InputMode::CreateFoodRecipe),
        (&[BackTab, Enter], InputMode::CreateFoodRecipe),
        (&[Down, Char('1')], InputMode::CreateFood),
        (&[Down, Char('m')], InputMode::CreateFood),
        (&[Char('2')], InputMode::CreateFoodRecipe),
        (&[Char('r')], InputMode::CreateFoodRecipe),
    ] {
        keys(&mut app, &[Char('/'), Enter]);
        keys(&mut app, codes);
        assert_eq!(app.input_mode, expected);
        keys(&mut app, &[Esc]);
    }
}

#[test]
fn food_popups_never_start_or_continue_a_water_drag() {
    let mut app = app();
    app.show_water_tracker = true;
    let (w, h) = crossterm::terminal::size().unwrap_or((80, 24));
    let mouse = |kind| MouseEvent {
        kind,
        column: w / 2,
        row: ui::water_bar_y(h),
        modifiers: KeyModifiers::NONE,
    };
    for mode in [
        InputMode::Search,
        InputMode::CreateFoodPicker,
        InputMode::CreateFood,
        InputMode::CreateFoodRecipe,
        InputMode::RecipeSearch,
        InputMode::RecipeAmount,
    ] {
        app.input_mode = mode;
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left)));
        assert!(app.water_drag_start_ml.is_none());
        app.water_drag_start_ml = Some(0);
        app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left)));
        assert!(app.water_drag_start_ml.is_none());
        assert_eq!(app.db.daily_water(app.selected_date), 0);
    }
}

#[test]
fn manual_food_navigation_wraps_without_saving_until_enter_on_sodium() {
    let mut app = app();
    keys(&mut app, &[Char('/'), Enter, Char('m')]);
    type_text(&mut app, "Rolled oats");
    keys(&mut app, &[Enter, Enter]);
    type_text(&mut app, "50");
    keys(&mut app, &[Tab; 7]);
    assert_eq!(app.create_food_field, CreateFoodField::Sodium);
    type_text(&mut app, "15");
    let draft = app.create_food_values.clone();
    for (forward, back) in [(Down, Up), (Tab, BackTab)] {
        keys(&mut app, &[forward]);
        assert_eq!(app.create_food_field, CreateFoodField::Name);
        keys(&mut app, &[back]);
        assert_eq!(app.create_food_field, CreateFoodField::Sodium);
        keys(&mut app, &[forward; 2 * CreateFoodField::ALL.len()]);
        assert_eq!(app.input_mode, InputMode::CreateFood);
        assert_eq!(app.create_food_field, CreateFoodField::Sodium);
    }
    assert_eq!(app.create_food_values, draft);
    assert_eq!(app.db.food_count(), 0);
    keys(&mut app, &[Enter]);
    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(app.db.food_count(), 1);
}
