//! The diary is open in the terminal while another program, or a sync,
//! changes it. What was typed, shown or undone here must not harm that.

use super::test_support::*;
use super::*;

type Open = fn(&mut Shared);

const MEASUREMENTS: [(&str, Open); 3] = [
    ("weight", Shared::open_weight),
    ("body fat", Shared::open_body_fat),
    ("sleep", Shared::open_sleep),
];

fn move_first_meal_down(s: &mut Shared) {
    let first = s.app.meals[0].clone();
    s.meal_header(&first);
    s.press(KeyCode::Char('m'));
    s.press(KeyCode::Down);
    s.press(KeyCode::Char('m'));
}

// ── Fields ───────────────────────────────────────────────────────────

#[test]
fn enter_on_an_unchanged_field_writes_nothing() -> Result<()> {
    let mut s = shared()?;
    s.app.weight_unit_kg = true;
    let fields: [(&str, Open); 4] = [
        MEASUREMENTS[0],
        MEASUREMENTS[1],
        MEASUREMENTS[2],
        ("note", Shared::open_note),
    ];
    let mut wrong = vec![];
    for filled in [false, true] {
        if filled {
            s.other.log_weight(s.day, 80.123, None)?;
            s.other.log_body_fat(s.day, 21.34, None)?;
            s.other.log_sleep(s.day, 7.25)?;
            s.other.save_note(s.day, "Slept badly")?;
            s.app.tick();
        }
        for (name, open) in fields {
            open(&mut s);
            let before = s.writes();
            s.press(KeyCode::Enter);
            assert_eq!(s.app.input_mode, InputMode::Normal, "{name}");
            if s.writes() != before {
                wrong.push(format!("{name}, filled {filled}: {:?}", s.status()));
            }
        }
    }
    let kept = (
        s.other.get_weight(s.day),
        s.other.get_body_fat(s.day),
        s.other.get_sleep(s.day),
        s.other.get_note(s.day),
    );
    let note = Some("Slept badly".to_string());
    if kept != (Some(80.123), Some(21.34), Some(7.25), note) {
        wrong.push(format!("kept {kept:?}"));
    }
    check(wrong)
}

#[test]
fn looking_at_a_field_spares_what_another_program_saved_meanwhile() -> Result<()> {
    let mut s = shared()?;
    s.other.log_sleep(s.day, 7.0)?;
    s.open_sleep();
    s.other.log_sleep(s.day, 8.5)?;
    s.press(KeyCode::Enter);
    assert_eq!(s.other.get_sleep(s.day), Some(8.5));

    s.open_note();
    s.other.save_note(s.day, "Written in the other window")?;
    s.press(KeyCode::Enter);
    let note = s.other.get_note(s.day);
    assert_eq!(note.as_deref(), Some("Written in the other window"));
    Ok(())
}

#[test]
fn a_measurement_that_was_not_saved_stays_in_its_field() -> Result<()> {
    let mut s = shared()?;
    s.app.weight_unit_kg = true;
    let mut wrong = vec![];
    for (case, value) in [("busy", "7.5"), ("invalid", "0.0.1")] {
        for (name, open) in MEASUREMENTS {
            open(&mut s);
            let mode = s.app.input_mode;
            s.retype(value);
            if case == "busy" {
                s.lock()?;
            }
            s.press(KeyCode::Enter);
            if case == "busy" {
                s.unlock()?;
            }
            if s.app.input_mode != mode || s.app.input_buffer != value || s.status().is_empty() {
                let (text, said) = (&s.app.input_buffer, s.status());
                wrong.push(format!(
                    "{case} {name}: field holds {text:?}, says {said:?}"
                ));
            }
            s.app.input_mode = InputMode::Normal;
            s.app.status_msg = None;
        }
    }
    // Clearing one is a save as well.
    s.other.log_body_fat(s.day, 21.0, None)?;
    s.other.log_sleep(s.day, 7.0)?;
    for (name, open) in &MEASUREMENTS[1..] {
        open(&mut s);
        s.retype("");
        s.lock()?;
        s.press(KeyCode::Enter);
        s.unlock()?;
        if s.app.input_mode == InputMode::Normal {
            wrong.push(format!("cleared {name}: closed, says {:?}", s.status()));
        }
        s.app.input_mode = InputMode::Normal;
    }
    check(wrong)
}

#[test]
fn a_note_that_was_not_saved_stays_in_its_field() -> Result<()> {
    let mut s = shared()?;
    s.open_note();
    s.text("A long thought");
    s.lock()?;
    s.press(KeyCode::Enter);
    s.unlock()?;
    assert_eq!(s.app.input_buffer, "A long thought", "{:?}", s.status());
    assert_eq!(s.app.input_mode, InputMode::NoteInput);
    s.press(KeyCode::Enter);
    let note = s.other.get_note(s.day);
    assert_eq!(note.as_deref(), Some("A long thought"));
    Ok(())
}

#[test]
fn a_note_left_open_is_back_in_its_field_until_it_is_saved_or_dropped() -> Result<()> {
    type End = fn(&mut Shared);
    let ends: [(&str, End, &str); 5] = [
        ("Enter", |s| s.press(KeyCode::Enter), "Slept well"),
        ("a click", |s| s.click(1, 9), "Slept well"),
        ("Esc", |s| s.press(KeyCode::Esc), "Slept"),
        (
            "Ctrl+C",
            |s| {
                let key = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
                s.app.handle_key(key);
            },
            "Slept",
        ),
        (
            "taking it back",
            |s| {
                s.retype("Slept");
                s.reopen().unwrap();
            },
            "Slept",
        ),
    ];
    for (name, end, left) in ends {
        let mut s = shared()?;
        s.other.save_note(s.day, "Slept")?;
        s.app.tick();
        s.open_note();
        s.text(" well");
        s.reopen()?;
        assert_eq!(s.other.get_note(s.day).as_deref(), Some("Slept"));

        // Another day's note is its own.
        s.app.selected_date = s.day.pred_opt().unwrap();
        s.app.refresh_diary();
        s.open_note();
        assert_eq!(s.app.input_buffer, "", "{name}");
        s.press(KeyCode::Esc);
        s.app.selected_date = s.day;
        s.app.refresh_diary();

        s.open_note();
        assert_eq!(s.app.input_buffer, "Slept well", "{name}");
        // Still there if the terminal closes on it again.
        s.reopen()?;
        s.open_note();
        assert_eq!(s.app.input_buffer, "Slept well", "{name}");
        end(&mut s);
        assert_eq!(s.app.input_mode, InputMode::Normal, "{name}");
        assert_eq!(s.other.get_note(s.day).as_deref(), Some(left), "{name}");
        s.open_note();
        assert_eq!(s.app.input_buffer, left, "{name}");
        let settings: i64 = s.other.conn().query_row(
            "SELECT COUNT(*) FROM app_settings WHERE key LIKE 'note_draft%'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(settings, 0, "{name}");
    }
    Ok(())
}

#[test]
fn an_activity_that_was_not_saved_stays_open() -> Result<()> {
    let mut s = shared()?;
    s.row(|r| matches!(r, DiaryRow::AddActivity));
    s.press(KeyCode::Enter);
    s.press(KeyCode::Enter);
    s.retype("45");
    s.lock()?;
    s.press(KeyCode::Enter);
    s.unlock()?;
    let (mode, minutes) = (s.app.input_mode, s.app.catalog_duration_buf.clone());
    assert_eq!(
        (mode, minutes.as_str()),
        (InputMode::ActivityCatalogSearch, "45"),
        "{:?}",
        s.status()
    );
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::Normal);
    assert_eq!(s.other.daily_activities(s.day).len(), 1);
    Ok(())
}

#[test]
fn an_edit_that_was_not_saved_keeps_its_form() -> Result<()> {
    let mut s = shared()?;
    let food = s.food("Soup")?;
    s.log("Lunch", food, 100.0)?;
    s.app.tick();
    let mut wrong = vec![];

    s.app.open_edit_entry(0);
    s.app.search_qty_buffer = "150".into();
    s.lock()?;
    s.app.confirm_food_selection();
    s.unlock()?;
    if !s.app.write_failed || s.app.search_qty_buffer != "150" {
        wrong.push(format!("serving: {:?}", s.status()));
    }
    s.app.input_mode = InputMode::Normal;
    s.app.write_failed = false;

    type Row = fn(&DiaryRow) -> bool;
    let rows: [(&str, Row); 2] = [
        (
            "meal name",
            |r| matches!(r, DiaryRow::MealHeader { meal_name } if meal_name == "Lunch"),
        ),
        ("new meal", |r| matches!(r, DiaryRow::AddMeal)),
    ];
    for (name, row) in rows {
        s.row(row);
        s.press(KeyCode::Enter);
        s.retype("Noon");
        s.lock()?;
        s.press(KeyCode::Enter);
        s.unlock()?;
        if !s.status().contains("locked") || s.app.input_buffer != "Noon" {
            wrong.push(format!("{name}: {:?}", s.status()));
        }
        s.press(KeyCode::Esc);
    }
    check(wrong)
}

#[test]
fn moving_or_editing_an_entry_spares_an_edit_made_elsewhere() -> Result<()> {
    let mut s = shared()?;
    let food = s.food("Soup")?;
    let id = s.log("Lunch", food, 100.0)?;
    s.app.tick();
    s.other.set_serving(id, 3.0, 330.0, None)?;
    s.app.move_entry(id, "Lunch".into(), "Dinner".into(), 0);
    assert_eq!(s.other.diary_entry(id)?.gram_weight, 330.0);

    s.app.refresh_diary();
    s.app.open_edit_entry(0);
    s.other.set_serving(id, 4.0, 440.0, None)?;
    s.app.tick();
    s.app.search_qty_buffer = "150".into();
    s.app.confirm_food_selection();
    assert_eq!(s.other.diary_entry(id)?.gram_weight, 440.0);
    assert!(s.app.write_failed, "{}", s.status());
    Ok(())
}

// ── Profile ──────────────────────────────────────────────────────────

/// The row under the cursor is a gram target in one mode and a percentage
/// in another.
#[test]
fn a_mode_changed_elsewhere_does_not_redirect_a_typed_target() -> Result<()> {
    let mut wrong = vec![];
    for (from, to) in [("targets", "macros"), ("macros", "targets")] {
        let mut s = shared()?;
        s.profile(from)?;
        let protein = INLINE_TARGET_IDS[0];
        let state = |db: &Database| -> Result<_> {
            Ok((db.get_profile()?.protein_pct, db.get_custom_target(protein)))
        };
        let before = state(&s.other)?;
        s.app.profile_cursor = 6;
        s.press(KeyCode::Enter);
        s.retype("90");
        s.profile_mode(to)?;
        s.press(KeyCode::Enter);
        let after = state(&s.other)?;
        let expected = if from == "targets" {
            (before.0, Some((Some(90.0), None)))
        } else {
            (90, before.1)
        };
        if after != expected {
            let said = s.status();
            wrong.push(format!(
                "{from} to {to}: {before:?} became {after:?}, says {said:?}"
            ));
        }
    }
    check(wrong)
}

#[test]
fn a_target_that_was_not_reset_is_not_called_reset() -> Result<()> {
    let mut s = shared()?;
    s.profile("targets")?;
    let protein = INLINE_TARGET_IDS[0];
    s.other.set_custom_target(protein, Some(120.0), None);
    s.app.profile_cursor = 6;
    s.press(KeyCode::Char('d'));
    s.lock()?;
    s.press(KeyCode::Char('y'));
    s.unlock()?;
    assert!(s.other.get_custom_target(protein).is_some());
    assert_eq!(s.status(), "Could not reset nutrient targets");
    s.press(KeyCode::Char('d'));
    s.press(KeyCode::Char('y'));
    assert_eq!(s.other.get_custom_target(protein), None);
    assert!(s.status().contains("reset to default"), "{}", s.status());
    Ok(())
}

#[test]
fn macro_percentages_and_targets_in_the_profile_are_saved_and_reset() -> Result<()> {
    let mut s = shared()?;
    s.profile("macros")?;
    for (cursor, value) in [(6, "35"), (7, "45"), (8, "20")] {
        s.app.profile_cursor = cursor;
        s.press(KeyCode::Enter);
        s.retype(value);
        s.press(KeyCode::Enter);
    }
    let p = s.other.get_profile()?;
    assert_eq!((p.protein_pct, p.carbs_pct, p.fat_pct), (35, 45, 20));
    s.press(KeyCode::Enter);
    s.retype("250");
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::EditProfile);
    s.press(KeyCode::Esc);
    assert_eq!(s.other.get_profile()?.fat_pct, 20);

    s.profile_mode("targets")?;
    s.app.profile_cursor = 6;
    for value in ["120", "200"] {
        s.press(KeyCode::Enter);
        s.retype(value);
        s.press(KeyCode::Enter);
        s.press(KeyCode::Right);
    }
    let protein = INLINE_TARGET_IDS[0];
    let both = Some((Some(120.0), Some(200.0)));
    assert_eq!(s.other.get_custom_target(protein), both);
    s.press(KeyCode::Char('d'));
    s.press(KeyCode::Char('n'));
    assert_eq!(s.other.get_custom_target(protein), both);
    Ok(())
}

// ── Undo ─────────────────────────────────────────────────────────────

#[test]
fn a_step_that_cannot_be_undone_does_not_hide_the_ones_before_it() -> Result<()> {
    let mut s = shared()?;
    let food = s.food("Soup")?;
    let first = s.log("Lunch", food, 100.0)?;
    let second = s.log("Lunch", food, 200.0)?;
    s.app.confirm_before_delete = false;
    s.app.tick();
    let entry = s.app.db.diary_entry(first)?;
    s.app.delete_food_entry_now(&entry);
    assert!(s.app.move_entry(second, "Lunch".into(), "Dinner".into(), 0));
    s.other.delete_diary_entry(second)?;
    s.undo();
    assert!(s.status().starts_with("Couldn't save"), "{}", s.status());
    s.undo();
    assert_eq!(s.live()?, [first], "{}", s.status());
    Ok(())
}

#[test]
fn a_food_put_down_where_it_was_leaves_earlier_moves_undoable() -> Result<()> {
    let mut s = shared()?;
    let food = s.food("Soup")?;
    let first = s.log("Lunch", food, 100.0)?;
    let second = s.log("Lunch", food, 200.0)?;
    let third = s.log("Lunch", food, 300.0)?;
    s.app.confirm_before_delete = false;
    s.app.tick();
    let on = |s: &mut Shared, id: i64| {
        let at = s.app.diary_entries.iter().position(|e| e.id == id);
        s.row(|r| matches!(r, DiaryRow::FoodEntry { entry_idx } if Some(*entry_idx) == at));
    };
    on(&mut s, third);
    for code in [KeyCode::Char('m'), KeyCode::Up, KeyCode::Char('m')] {
        s.press(code);
    }
    assert_eq!(s.live()?, [first, third, second]);
    on(&mut s, first);
    s.press(KeyCode::Char('d'));
    on(&mut s, third);
    s.press(KeyCode::Char('m'));
    s.press(KeyCode::Char('m'));
    assert_eq!(s.app.undo_stack.len(), 2);
    s.undo();
    s.undo();
    assert_eq!(s.live()?, [first, second, third], "{}", s.status());
    Ok(())
}

#[test]
fn a_busy_diary_keeps_every_undo_for_later() -> Result<()> {
    type Do = fn(&mut Shared, i64);
    let actions: [(&str, Do); 8] = [
        ("delete entry", |s, id| {
            s.app.confirm_before_delete = false;
            let entry = s.app.db.diary_entry(id).unwrap();
            s.app.delete_food_entry_now(&entry);
        }),
        ("rename meal", |s, _| {
            s.meal_header("Lunch");
            s.press(KeyCode::Enter);
            s.retype("Noon");
            s.press(KeyCode::Enter);
        }),
        ("add meal", |s, _| {
            s.row(|r| matches!(r, DiaryRow::AddMeal));
            s.press(KeyCode::Enter);
            s.text("Tea");
            s.press(KeyCode::Enter);
        }),
        ("reorder meals", |s, _| move_first_meal_down(s)),
        ("add entry", |s, _| {
            s.app.open_repeat();
            s.press(KeyCode::Char('1'));
        }),
        ("edit serving", |s, id| {
            let index = s.app.diary_entries.iter().position(|e| e.id == id);
            s.app.open_edit_entry(index.unwrap());
            s.app.search_qty_buffer = "150".into();
            s.app.confirm_food_selection();
        }),
        ("cut meal", |s, _| {
            s.meal_header("Lunch");
            s.app
                .handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
        }),
        ("water", |s, _| s.press(KeyCode::Char('+'))),
    ];
    let mut wrong = vec![];
    for (name, act) in actions {
        let mut s = shared()?;
        let food = s.food("Soup")?;
        let id = s.log("Lunch", food, 100.0)?;
        s.app.tick();
        let state = |s: &Shared| -> Result<String> {
            let rows = s.other.get_diary_entries(s.day)?;
            let rows: Vec<_> = rows.iter().map(|e| (&e.meal, e.gram_weight)).collect();
            let meals = s.other.get_daily_meals(s.day)?;
            Ok(format!("{rows:?} {meals:?} {}", s.other.daily_water(s.day)))
        };
        let before = state(&s)?;
        act(&mut s, id);
        assert_eq!(s.app.undo_stack.len(), 1, "{name}: {}", s.status());
        assert_ne!(state(&s)?, before, "{name}");
        s.lock()?;
        s.undo();
        s.unlock()?;
        let left = s.app.undo_stack.len();
        s.undo();
        if left != 1 || state(&s)? != before {
            wrong.push(format!("{name}: {left} steps left, says {:?}", s.status()));
        }
    }
    check(wrong)
}

// ── What is behind a menu ────────────────────────────────────────────

#[test]
fn the_diary_behind_a_menu_follows_other_programs() -> Result<()> {
    use InputMode::*;
    let mut s = shared()?;
    let food = s.food("Soup")?;
    s.log("Lunch", food, 100.0)?;
    s.app.tick();
    let mut wrong = vec![];
    for mode in [
        Normal,
        Search,
        Repeat,
        QuickCalories,
        ConfirmServing,
        CreateFood,
        CreateFoodPicker,
        CreateFoodRecipe,
        RecipeSearch,
        RecipeAmount,
        WeightInput,
        BodyFatInput,
        SleepInput,
        NoteInput,
        RenameMeal,
        AddMealInput,
        EditProfile,
        CalendarPicker,
        CalendarMonthPicker,
        CalendarYearPicker,
        DayActions,
        SaveDayTemplate,
        ApplyDayTemplate,
        Options,
        Updates,
        Sync,
        NutrientTargets,
        NutrientTargetEdit,
        ActivityInput,
        ActivityCatalogSearch,
        Legal,
        FirstRunStorage,
    ] {
        s.app.input_mode = mode;
        s.log("Dinner", food, 50.0)?;
        s.app.tick();
        let (shown, saved) = (s.app.diary_entries.len(), s.live()?.len());
        let total = s.other.daily_macro_totals(s.day)?.calories;
        if shown != saved || s.app.daily_totals.calories != total {
            wrong.push(format!("{mode:?}: {shown} of {saved} entries"));
        }
        s.app.input_mode = Normal;
        s.app.tick();
    }
    check(wrong)
}

/// These act on the rows as they were shown.
#[test]
fn rows_stay_put_while_a_question_or_a_move_is_about_them() -> Result<()> {
    use InputMode::*;
    let mut s = shared()?;
    let food = s.food("Soup")?;
    s.log("Lunch", food, 100.0)?;
    s.app.tick();
    for mode in [
        Moving,
        ConfirmClearDay,
        ConfirmReplaceWithTemplate,
        ConfirmClonePreviousDay,
        ConfirmCloneDayToToday,
        ConfirmDeleteMeal,
        ConfirmDeleteEntry,
    ] {
        s.app.input_mode = mode;
        let shown = s.app.diary_entries.len();
        s.log("Dinner", food, 50.0)?;
        s.app.tick();
        assert_eq!(s.app.diary_entries.len(), shown, "{mode:?}");
        s.app.input_mode = Normal;
        s.app.tick();
        assert_eq!(s.app.diary_entries.len(), shown + 1, "{mode:?}");
    }
    s.app.selection_anchor = Some(s.app.diary_cursor);
    let shown = s.app.diary_entries.len();
    s.log("Dinner", food, 50.0)?;
    s.app.tick();
    assert_eq!(s.app.diary_entries.len(), shown);
    s.app.selection_anchor = None;
    s.app.tick();
    assert_eq!(s.app.diary_entries.len(), shown + 1);
    Ok(())
}

#[test]
fn the_day_menu_keeps_its_highlighted_action() -> Result<()> {
    let mut s = shared()?;
    s.row(|r| matches!(r, DiaryRow::NoteEntry));
    s.press(KeyCode::Char('c'));
    let last = s.app.day_actions().len() - 1;
    for _ in 0..last {
        s.press(KeyCode::Down);
    }
    let (picked, _) = s.app.day_actions()[s.app.day_actions_cursor];
    assert_eq!(picked, "r");

    // The first entry adds actions, and its removal takes them away again.
    let food = s.food("Soup")?;
    let id = s.log("Lunch", food, 100.0)?;
    s.app.tick();
    assert_eq!(s.app.day_actions()[s.app.day_actions_cursor].0, picked);
    s.press(KeyCode::Down);
    assert_eq!(s.app.day_actions()[s.app.day_actions_cursor].0, "x");
    s.other.delete_diary_entry(id)?;
    s.app.tick();
    let actions = s.app.day_actions();
    assert!(actions.iter().all(|(key, _)| *key != "x"), "{actions:?}");
    assert!(s.app.day_actions_cursor < actions.len());

    // Under a food, two more actions come first once it is gone.
    s.press(KeyCode::Esc);
    let id = s.log("Lunch", food, 100.0)?;
    s.app.tick();
    s.row(|r| matches!(r, DiaryRow::FoodEntry { .. }));
    s.press(KeyCode::Char('c'));
    for _ in 0..4 {
        s.press(KeyCode::Down);
    }
    assert_eq!(s.app.day_actions()[s.app.day_actions_cursor].0, "y");
    s.other.delete_diary_entry(id)?;
    s.app.tick();
    assert_eq!(s.app.day_actions()[s.app.day_actions_cursor].0, "y");
    Ok(())
}

#[test]
fn the_template_list_keeps_its_highlighted_template() -> Result<()> {
    let mut s = shared()?;
    let food = s.food("Soup")?;
    s.log("Lunch", food, 100.0)?;
    for name in ["Bread day", "Rest day"] {
        s.other.save_day_as_template(s.day, name)?;
    }
    s.app.tick();
    s.press(KeyCode::Char('c'));
    s.press(KeyCode::Char('a'));
    s.press(KeyCode::Down);
    let picked = |s: &Shared| s.app.day_templates[s.app.day_template_cursor].name.clone();
    let highlighted = picked(&s);
    for name in ["A new day", "Zero day"] {
        s.other.save_day_as_template(s.day, name)?;
    }
    s.app.tick();
    assert_eq!(s.app.day_templates.len(), 4);
    assert_eq!(picked(&s), highlighted);
    Ok(())
}

#[test]
fn a_deleted_meal_comes_back_where_it_was_with_its_food() -> Result<()> {
    let mut s = shared()?;
    let food = s.food("Soup")?;
    for grams in [100.0, 250.0] {
        s.log("Lunch", food, grams)?;
    }
    s.log("Dinner", food, 75.0)?;
    s.app.tick();
    let (meals, entries) = (s.app.meals.clone(), s.live()?);
    // One with food, then an empty one.
    for meal in ["Lunch", "Breakfast"] {
        s.meal_header(meal);
        s.press(KeyCode::Char('d'));
        s.press(KeyCode::Char('y'));
        assert!(!s.app.meals.iter().any(|m| m == meal), "{:?}", s.app.meals);
        assert!(s.status().contains("Ctrl+Z"), "{}", s.status());
    }
    assert_eq!(s.live()?, entries[2..]);
    s.undo();
    s.undo();
    assert_eq!(s.status(), format!("Undo: Lunch restored on {}", s.day));
    assert_eq!((s.app.meals.clone(), s.live()?), (meals, entries));
    Ok(())
}

#[test]
fn a_deleted_activity_comes_back() -> Result<()> {
    let mut s = shared()?;
    s.other.add_activity(s.day, "Walk", 200, true)?;
    s.app.tick();
    let before = s.other.activities_on(s.day)?;
    s.row(|r| matches!(r, DiaryRow::ActivityRow { .. }));
    s.app.confirm_before_delete = false;
    s.press(KeyCode::Char('d'));
    assert!(s.other.activities_on(s.day)?.is_empty());
    assert!(s.status().contains("Ctrl+Z"), "{}", s.status());
    s.undo();
    let after = s.other.activities_on(s.day)?;
    assert_eq!(after.len(), 1);
    assert_eq!(
        (after[0].id, &after[0].name),
        (before[0].id, &before[0].name)
    );
    Ok(())
}
