//! Another program saves something between showing it here and acting on it.
//! That is refused once, and doing the same again goes through.

use super::test_support::*;
use super::*;

const CHANGED: &str = "Changed elsewhere. Enter to replace.";

// ── Fields ───────────────────────────────────────────────────────────

/// Open a field on its first value, change that elsewhere and type the third.
fn overtake(s: &mut Shared, field: &Field) -> Result<InputMode> {
    let [first, second, third] = field.values;
    (field.save)(s, first)?;
    s.app.tick();
    (field.open)(s);
    (field.save)(s, second)?;
    s.app.tick();
    s.retype(&third.to_string());
    Ok(s.app.input_mode)
}

#[test]
fn a_field_replaces_a_value_changed_elsewhere_only_when_told_twice() -> Result<()> {
    let mut s = shared()?;
    let mut wrong = vec![];
    let fields = number_fields(&mut s)?;
    for field in &fields {
        let [_, second, third] = field.values;
        let mode = overtake(&mut s, field)?;
        s.press(KeyCode::Enter);
        let (kept, said) = ((field.read)(&s)?, s.status());
        let typed = (field.typed)(&s);
        if kept != Some(second) || said != CHANGED || typed != third.to_string() {
            wrong.push(format!(
                "{}: {second} became {kept:?}, field holds {typed:?}, says {said:?}",
                field.name
            ));
        }
        if s.app.input_mode != mode {
            wrong.push(format!("{}: closed", field.name));
            continue;
        }
        s.press(KeyCode::Enter);
        let now = (field.read)(&s)?;
        if now != Some(third) || s.app.input_mode == mode {
            let (mode, said) = (s.app.input_mode, s.status());
            wrong.push(format!(
                "{}: the second Enter left {now:?}, {mode:?}, says {said:?}",
                field.name
            ));
        }
        s.app.input_mode = InputMode::Normal;
        s.app.status_msg = None;
    }
    assert_eq!(fields.len(), 13);
    // Each saved only its own value.
    let profile = s.other.get_profile()?;
    assert_eq!(profile.activity_level.as_deref(), Some("custom"));
    let limit = |id| s.other.get_custom_target(id).unwrap().1;
    assert_eq!(limit(nutrition::CALCIUM), Some(2000.0));
    assert_eq!(limit(INLINE_TARGET_IDS[0]), Some(300.0));
    check(wrong)
}

/// Escape after the message leaves the other program's value. The next time
/// the field opens on that value, one Enter is enough.
#[test]
fn a_field_opened_again_has_seen_the_newer_value() -> Result<()> {
    let mut s = shared()?;
    let mut wrong = vec![];
    for field in &number_fields(&mut s)? {
        let [_, second, third] = field.values;
        overtake(&mut s, field)?;
        s.press(KeyCode::Enter);
        for _ in 0..2 {
            s.press(KeyCode::Esc);
        }
        s.app.input_mode = InputMode::Normal;
        s.app.tick();
        if (field.read)(&s)? != Some(second) {
            wrong.push(format!("{}: Escape saved it", field.name));
        }
        (field.open)(&mut s);
        s.retype(&third.to_string());
        s.press(KeyCode::Enter);
        if (field.read)(&s)? != Some(third) {
            wrong.push(format!("{}: {:?}", field.name, s.status()));
        }
        s.app.input_mode = InputMode::Normal;
    }
    check(wrong)
}

#[test]
fn a_click_beside_a_field_never_replaces_a_value_changed_elsewhere() -> Result<()> {
    let mut s = shared()?;
    let mut wrong = vec![];
    for field in &number_fields(&mut s)? {
        if ["serving", "activity"].contains(&field.name) {
            continue; // A click beside these cancels them, as Escape does.
        }
        let [_, second, third] = field.values;
        let mode = overtake(&mut s, field)?;
        for _ in 0..3 {
            s.click(0, 1);
        }
        let kept = (field.read)(&s)?;
        if kept != Some(second) || s.app.input_mode != mode || s.status() != CHANGED {
            let said = s.status();
            wrong.push(format!(
                "{}: {second} became {kept:?}, {said:?}",
                field.name
            ));
        }
        s.press(KeyCode::Enter);
        if (field.read)(&s)? != Some(third) {
            wrong.push(format!("{}: {:?}", field.name, s.status()));
        }
        s.app.input_mode = InputMode::Normal;
    }
    check(wrong)
}

#[test]
fn a_note_changed_elsewhere_is_replaced_or_cleared_only_when_told_twice() -> Result<()> {
    for typed in ["Slept well", ""] {
        let mut s = shared()?;
        s.other.save_note(s.day, "Slept badly")?;
        s.open_note();
        s.other.save_note(s.day, "Slept badly, long walk")?;
        s.app.tick();
        s.retype(typed);
        s.press(KeyCode::Enter);
        let kept = s.other.get_note(s.day);
        assert_eq!(kept.as_deref(), Some("Slept badly, long walk"), "{typed:?}");
        assert_eq!(s.status(), CHANGED);
        assert_eq!(s.app.input_buffer, typed);
        assert_eq!(s.app.input_mode, InputMode::NoteInput);
        s.press(KeyCode::Enter);
        let note = s.other.get_note(s.day);
        assert_eq!(note.unwrap_or_default(), typed, "{}", s.status());
        assert_eq!(s.app.input_mode, InputMode::Normal);
    }
    Ok(())
}

#[test]
fn a_measurement_changed_elsewhere_is_removed_only_when_told_twice() -> Result<()> {
    let mut s = shared()?;
    for field in &number_fields(&mut s)?[..3] {
        let [first, second, _] = field.values;
        (field.save)(&s, first)?;
        (field.open)(&mut s);
        (field.save)(&s, second)?;
        s.retype("");
        s.press(KeyCode::Enter);
        assert_eq!((field.read)(&s)?, Some(second), "{}", field.name);
        assert_eq!(s.status(), CHANGED);
        s.press(KeyCode::Enter);
        assert_eq!((field.read)(&s)?, None, "{}", field.name);
    }
    Ok(())
}

/// The values of one form are saved together, so all of them are compared.
#[test]
fn an_activity_renamed_or_excluded_elsewhere_is_not_put_back() -> Result<()> {
    for (name, included) in [("Long walk", true), ("Walk", false)] {
        let mut s = shared()?;
        let id = s.other.add_activity(s.day, "Walk", 100, true)?;
        s.app.tick();
        s.app.start_activity_edit(0);
        s.other.update_activity(id, name, 100, included)?;
        s.app.activity_input_focus = 1;
        s.retype("120");
        s.press(KeyCode::Enter);
        assert_eq!(s.status(), CHANGED);
        let now = s.other.activity(id)?.unwrap();
        assert_eq!(
            (now.name.as_str(), now.kcal, now.included),
            (name, 100, included)
        );
        s.press(KeyCode::Enter);
        let now = s.other.activity(id)?.unwrap();
        assert_eq!(
            (now.name.as_str(), now.kcal, now.included),
            ("Walk", 120, true)
        );
    }
    Ok(())
}

/// There is nothing to replace, and what was typed isn't logged again.
#[test]
fn a_food_or_an_activity_deleted_elsewhere_stays_deleted() -> Result<()> {
    let mut s = shared()?;
    for field in &number_fields(&mut s)? {
        let delete: fn(&Shared) -> Result<()> = match field.name {
            "serving" => |s| s.other.delete_diary_entry(s.live()?[0]).map(|_| ()),
            "activity" => |s| {
                let id = s.app.daily_activities[0].id;
                s.other.delete_activity(id).map(|_| ())
            },
            _ => continue,
        };
        s.app.input_mode = InputMode::Normal;
        (field.open)(&mut s);
        let mode = s.app.input_mode;
        delete(&s)?;
        s.app.tick();
        s.retype("120");
        for _ in 0..2 {
            s.press(KeyCode::Enter);
            assert_eq!(s.app.input_mode, mode, "{}", s.status());
            assert_eq!((field.typed)(&s), "120");
            assert!(s.status().starts_with("Couldn't save"), "{}", s.status());
        }
    }
    assert!(s.live()?.is_empty());
    assert!(s.other.activities_on(s.day)?.is_empty());
    Ok(())
}

/// Two programs that each change their own part of the profile.
#[test]
fn profile_changes_in_two_programs_keep_each_others_fields() -> Result<()> {
    const ROUNDS: i64 = 200;
    let mut s = shared()?;
    s.other.save_profile(&crate::db::UserProfile {
        age: Some(1),
        sex: Some("male".into()),
        ..Default::default()
    })?;
    let path = s.path();
    let app = &mut s.app;
    // Opening takes a while. Start both loops together.
    let ready = std::sync::Barrier::new(2);
    let start = &ready;
    std::thread::scope(|scope| {
        let birthdays = scope.spawn(move || -> Result<()> {
            let db = Database::open(Some(&path))?;
            // On a slow disk, one can be ahead of the other for a long time.
            db.conn()
                .busy_timeout(std::time::Duration::from_secs(600))?;
            start.wait();
            for _ in 0..ROUNDS {
                db.conn()
                    .execute("UPDATE user_profile SET age = age + 1", [])?;
            }
            Ok(())
        });
        ready.wait();
        for _ in 0..ROUNDS {
            app.toggle_sex();
        }
        birthdays.join().unwrap()
    })?;
    let age = s.other.get_profile()?.age.map(i64::from);
    assert_eq!(age, Some(1 + ROUNDS), "saves of the other field were lost");
    Ok(())
}

// ── Water ────────────────────────────────────────────────────────────

/// A click on the bar asks for a total. Only the way there is saved, so
/// undoing it leaves what others added.
#[test]
fn undoing_water_leaves_what_was_added_elsewhere() -> Result<()> {
    let mut s = shared()?;
    s.other.log_water(s.day, 1000)?;
    s.app.tick();
    let (.., plus) = s.water_bar();
    let y = ui::water_bar_y(s.size.1);
    s.click(plus + 1, y);
    assert_eq!(s.other.daily_water(s.day), 1250);
    s.other.log_water(s.day, 500)?;
    s.app.tick();
    s.undo();
    assert_eq!(s.other.daily_water(s.day), 1500, "{}", s.status());
    // Removing more than is left stops at zero, and says so by doing nothing.
    s.undo();
    assert_eq!(s.other.daily_water(s.day), 1500);
    Ok(())
}

// ── Questions ────────────────────────────────────────────────────────

#[test]
fn deleting_a_meal_asks_again_when_food_was_added_to_it() -> Result<()> {
    let mut s = shared()?;
    let food = s.food("Soup")?;
    s.log("Lunch", food, 100.0)?;
    s.app.tick();
    s.meal_header("Lunch");
    s.press(KeyCode::Char('d'));
    assert_eq!(s.app.input_mode, InputMode::ConfirmDeleteMeal);
    let unseen = s.log("Lunch", food, 250.0)?;
    let elsewhere = s.log("Dinner", food, 50.0)?;
    s.press(KeyCode::Char('y'));
    assert!(s.live()?.contains(&unseen), "{}", s.status());
    assert_eq!(s.status(), "Changed elsewhere.");
    assert_eq!(s.app.input_mode, InputMode::ConfirmDeleteMeal);
    assert_eq!(s.app.diary_entries.len(), 3);
    s.press(KeyCode::Char('y'));
    assert_eq!(s.live()?, [elsewhere], "{}", s.status());
    Ok(())
}

/// A change to another meal is no reason to ask about this one again.
#[test]
fn deleting_a_meal_goes_ahead_when_another_meal_changed() -> Result<()> {
    let mut s = shared()?;
    let food = s.food("Soup")?;
    s.log("Lunch", food, 100.0)?;
    s.app.tick();
    s.meal_header("Lunch");
    s.press(KeyCode::Char('d'));
    let kept = s.log("Dinner", food, 50.0)?;
    s.press(KeyCode::Char('y'));
    assert_eq!(s.live()?, [kept], "{}", s.status());
    Ok(())
}

#[test]
fn a_question_about_a_day_is_asked_again_when_the_day_changed() -> Result<()> {
    type Open = fn(&mut Shared);
    let questions: [(&str, Open); 4] = [
        ("clone", |s| s.app.clone_previous_day_with_confirm()),
        ("clear", |s| {
            s.press(KeyCode::Char('c'));
            s.press(KeyCode::Char('x'));
        }),
        ("template", |s| {
            s.app.open_apply_day_template_picker();
            s.press(KeyCode::Char('r'));
        }),
        ("onto today", |s| {
            s.press(KeyCode::Left);
            s.app.clone_day_to_today_with_confirm();
        }),
    ];
    let mut wrong = vec![];
    for swapped in [false, true] {
        for (name, open) in questions {
            let mut s = shared()?;
            let food = s.food("Soup")?;
            let yesterday = s.day.pred_opt().unwrap();
            for meal in ["Breakfast", "Lunch"] {
                s.other
                    .add_diary_entry(yesterday, meal, food, 1.0, None, 50.0)?;
            }
            s.other.save_day_as_template(yesterday, "Usual")?;
            let first = s.log("Lunch", food, 100.0)?;
            s.app.tick();
            open(&mut s);
            let mode = s.app.input_mode;
            assert!(mode != InputMode::Normal, "{name}");
            // The number of foods alone doesn't show one swapped for another.
            if swapped {
                s.other.delete_diary_entry(first)?;
            }
            let unseen = s.log("Dinner", food, 250.0)?;
            s.app.tick();
            s.press(KeyCode::Char('y'));
            let said = s.status();
            if !s.live()?.contains(&unseen)
                || said != "Changed elsewhere."
                || s.app.input_mode != mode
            {
                wrong.push(format!(
                    "{name}, swapped {swapped}: {:?}, says {said:?}",
                    s.live()?
                ));
                continue;
            }
            if name == "clear" {
                let count = if swapped { "1 foods" } else { "2 foods" };
                let screen = s.screen();
                if !screen.contains(count) {
                    wrong.push(format!("{name}: not {count:?} in\n{screen}"));
                }
            }
            s.press(KeyCode::Char('y'));
            if s.live()?.contains(&unseen) || s.app.input_mode != InputMode::Normal {
                wrong.push(format!("{name}: the second y says {:?}", s.status()));
            }
        }
    }
    check(wrong)
}

#[test]
fn deleting_an_entry_spares_an_edit_made_while_the_question_was_open() -> Result<()> {
    let mut s = shared()?;
    s.app.confirm_before_delete = true;
    let food = s.food("Soup")?;
    let id = s.log("Lunch", food, 100.0)?;
    let walk = s.other.add_activity(s.day, "Walk", 100, true)?;
    s.app.tick();
    s.row(|r| matches!(r, DiaryRow::FoodEntry { .. }));
    s.press(KeyCode::Char('d'));
    s.other.set_serving(id, 3.0, 330.0, None)?;
    s.press(KeyCode::Char('y'));
    assert_eq!(s.live()?, [id]);
    assert!(s.status().starts_with("Couldn't save"), "{}", s.status());

    s.row(|r| matches!(r, DiaryRow::ActivityRow { .. }));
    s.press(KeyCode::Char('d'));
    s.other.update_activity(walk, "Long walk", 300, true)?;
    s.press(KeyCode::Char('y'));
    assert!(s.other.activity(walk)?.is_some());
    assert!(s.status().starts_with("Couldn't save"), "{}", s.status());

    // Asked again about what is there now, each goes.
    for _ in 0..2 {
        s.row(|r| matches!(r, DiaryRow::FoodEntry { .. } | DiaryRow::ActivityRow { .. }));
        s.press(KeyCode::Char('d'));
        s.press(KeyCode::Char('y'));
    }
    assert!(s.live()?.is_empty(), "{}", s.status());
    assert!(s.other.activity(walk)?.is_none(), "{}", s.status());
    Ok(())
}

// ── Undo ─────────────────────────────────────────────────────────────

#[test]
fn undoing_an_added_food_spares_a_later_edit_elsewhere() -> Result<()> {
    let mut s = shared()?;
    let food = s.food("Soup")?;
    s.log("Lunch", food, 100.0)?;
    s.app.tick();
    s.app.open_repeat();
    s.press(KeyCode::Char('1'));
    let added = *s.live()?.iter().max().unwrap();
    assert_eq!(s.app.undo_stack.len(), 1, "{}", s.status());
    s.other.set_serving(added, 3.0, 330.0, None)?;
    // The new amount is on screen before the key arrives.
    s.app.tick();
    s.undo();
    assert!(s.live()?.contains(&added), "{}", s.status());
    assert!(s.status().starts_with("Couldn't save"), "{}", s.status());
    Ok(())
}

#[test]
fn undoing_a_meal_order_spares_a_later_order_elsewhere() -> Result<()> {
    let mut s = shared()?;
    let first = s.app.meals[0].clone();
    s.meal_header(&first);
    s.press(KeyCode::Char('m'));
    s.press(KeyCode::Down);
    s.press(KeyCode::Char('m'));
    assert_eq!(s.app.undo_stack.len(), 1, "{}", s.status());
    let mut theirs = s.other.get_daily_meals(s.day)?;
    theirs.reverse();
    s.other.set_daily_meal_order(s.day, &theirs)?;
    s.app.tick();
    s.undo();
    assert_eq!(s.other.get_daily_meals(s.day)?, theirs, "{}", s.status());
    assert!(s.status().starts_with("Couldn't save"), "{}", s.status());
    Ok(())
}

// ── Meal names ───────────────────────────────────────────────────────

/// Names that differ only in case or spaces are one meal.
#[test]
fn a_meal_that_is_there_already_says_so() -> Result<()> {
    let mut s = shared()?;
    let meals = s.other.get_daily_meals(s.day)?;
    s.row(|r| matches!(r, DiaryRow::AddMeal));
    s.press(KeyCode::Enter);
    s.text(" lunch");
    s.press(KeyCode::Enter);
    assert_eq!(s.status(), "Meal already exists");
    s.press(KeyCode::Esc);

    s.meal_header("Dinner");
    s.press(KeyCode::Enter);
    s.retype("LUNCH");
    s.press(KeyCode::Enter);
    assert!(s.status().contains("already exists"), "{}", s.status());
    assert_eq!(s.app.input_buffer, "LUNCH");
    assert_eq!(s.other.get_daily_meals(s.day)?, meals);
    s.press(KeyCode::Esc);

    // Its own name in another case is a new name.
    s.meal_header("Dinner");
    s.press(KeyCode::Enter);
    s.retype("DINNER");
    s.press(KeyCode::Enter);
    let now = s.other.get_daily_meals(s.day)?;
    assert!(now.iter().any(|m| m == "DINNER"), "{now:?} {}", s.status());
    assert_eq!(now.len(), meals.len());
    Ok(())
}
