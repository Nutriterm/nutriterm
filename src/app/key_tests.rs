//! Keys that change the diary, each read back by a second program.

use super::test_support::*;
use super::*;

fn move_meal(s: &mut Shared, name: &str, way: KeyCode) {
    s.meal_header(name);
    s.press(KeyCode::Char('m'));
    s.press(way);
    s.press(KeyCode::Char('m'));
}

#[test]
fn moving_a_meal_keeps_its_food_and_undoes() -> Result<()> {
    let mut s = shared()?;
    let food = s.food("Soup")?;
    let before = s.app.meals.clone();
    for meal in &before[..2] {
        s.log(meal, food, 100.0)?;
    }
    s.app.tick();
    let foods = |s: &Shared| -> Result<Vec<(i64, String)>> {
        let rows = s.other.get_diary_entries(s.day)?;
        let mut rows: Vec<_> = rows.into_iter().map(|e| (e.id, e.meal)).collect();
        rows.sort();
        Ok(rows)
    };
    let entries = foods(&s)?;

    move_meal(&mut s, &before[0], KeyCode::Down);
    let mut swapped = before.clone();
    swapped.swap(0, 1);
    assert_eq!(s.other.get_daily_meals(s.day)?, swapped);
    move_meal(&mut s, &before[0], KeyCode::Up);
    assert_eq!(s.other.get_daily_meals(s.day)?, before);
    s.undo();
    assert_eq!(s.other.get_daily_meals(s.day)?, swapped);
    s.undo();
    assert_eq!(s.other.get_daily_meals(s.day)?, before);

    // The last meal has nowhere to go, and Esc puts everything back.
    move_meal(&mut s, before.last().unwrap(), KeyCode::Down);
    assert_eq!(s.other.get_daily_meals(s.day)?, before);
    s.meal_header(&before[0]);
    s.press(KeyCode::Char('m'));
    s.press(KeyCode::Down);
    s.press(KeyCode::Esc);
    assert_eq!(s.app.meals, before);
    assert_eq!(s.other.get_daily_meals(s.day)?, before);
    assert_eq!(foods(&s)?, entries);
    Ok(())
}

#[test]
fn typed_measurements_are_saved_and_escape_keeps_the_old_one() -> Result<()> {
    let mut s = shared()?;
    for (typed, saved) in [("7:30", 7.5), ("6.25", 6.25)] {
        s.open_sleep();
        s.retype(typed);
        s.press(KeyCode::Enter);
        assert_eq!(s.other.get_sleep(s.day), Some(saved));
    }
    s.open_sleep();
    s.retype("9");
    s.press(KeyCode::Esc);
    assert_eq!(s.other.get_sleep(s.day), Some(6.25));

    s.open_body_fat();
    s.retype("21.55");
    s.press(KeyCode::Enter);
    assert_eq!(s.other.get_body_fat(s.day), Some(21.55));

    // Changing the unit alone must not change the weight.
    s.other.log_weight(s.day, 71.234, None)?;
    s.open_weight();
    for code in [
        KeyCode::Right,
        KeyCode::Enter,
        KeyCode::Down,
        KeyCode::Enter,
        KeyCode::Enter,
    ] {
        s.press(code);
    }
    assert_eq!(s.app.input_mode, InputMode::Normal);
    assert_eq!(s.other.get_weight(s.day), Some(71.234), "{}", s.status());
    Ok(())
}

#[test]
fn switches_are_kept_and_leave_the_rest_of_the_profile_alone() -> Result<()> {
    let mut s = shared()?;
    let mut profile = s.other.get_profile()?;
    profile.age = Some(41);
    profile.height_cm = Some(171.5);
    profile.protein_pct = 35;
    profile.sex = Some("female".into());
    s.other.save_profile(&profile)?;
    s.press(KeyCode::Char('o'));
    for (option, key) in [
        (App::OPT_DESC, "show_description_tooltips"),
        (App::OPT_BREAKDOWN, "show_breakdown_tooltips"),
        (App::OPT_OTHER, "show_other_tooltips"),
    ] {
        let old = s.other.get_setting(key);
        s.app.options_cursor = option;
        s.press(KeyCode::Enter);
        assert_ne!(s.other.get_setting(key), old, "{key}");
    }
    s.app.options_cursor = App::OPT_TEF;
    s.press(KeyCode::Enter);
    s.press(KeyCode::Esc);
    s.app.view = View::Profile;
    s.app.profile_cursor = 0;
    s.press(KeyCode::Right);
    let now = s.other.get_profile()?;
    assert_eq!(now.sex.as_deref(), Some("male"));
    assert_eq!(now.tef_enabled, !profile.tef_enabled);
    assert_eq!(
        (now.age, now.height_cm, now.protein_pct),
        (Some(41), Some(171.5), 35)
    );
    Ok(())
}

#[test]
fn another_day_is_copied_or_cloned_onto_today() -> Result<()> {
    let mut s = shared()?;
    let today = s.day;
    let past = today.pred_opt().unwrap();
    let food = s.food("Soup")?;
    s.other
        .add_diary_entry(past, "Lunch", food, 1.0, None, 111.0)?;
    s.log("Lunch", food, 222.0)?;
    let grams = |s: &Shared| -> Result<Vec<f64>> {
        let rows = s.other.get_diary_entries(today)?;
        let mut grams: Vec<_> = rows.iter().map(|e| e.gram_weight).collect();
        grams.sort_by(f64::total_cmp);
        Ok(grams)
    };
    let menu = |s: &mut Shared, key: char| {
        s.app.selected_date = past;
        s.app.refresh_diary();
        s.press(KeyCode::Char('c'));
        s.press(KeyCode::Char(key));
    };
    menu(&mut s, 'T');
    assert_eq!(s.app.input_mode, InputMode::ConfirmCloneDayToToday);
    s.press(KeyCode::Esc);
    assert_eq!(grams(&s)?, [222.0]);
    menu(&mut s, 't');
    assert_eq!(grams(&s)?, [111.0, 222.0]);
    menu(&mut s, 'T');
    s.press(KeyCode::Char('y'));
    assert_eq!(grams(&s)?, [111.0]);
    assert_eq!(s.other.get_diary_entries(past)?.len(), 1);
    Ok(())
}

#[test]
fn a_template_is_made_the_default_and_deleted_without_touching_the_day() -> Result<()> {
    let mut s = shared()?;
    let food = s.food("Soup")?;
    s.log("Lunch", food, 100.0)?;
    s.app.tick();
    s.press(KeyCode::Char('c'));
    s.press(KeyCode::Char('s'));
    s.text("Usual");
    s.press(KeyCode::Enter);
    s.press(KeyCode::Char('c'));
    s.press(KeyCode::Char('a'));
    assert_eq!(
        s.app.input_mode,
        InputMode::ApplyDayTemplate,
        "{}",
        s.status()
    );
    s.press(KeyCode::Char('*'));
    assert!(s.other.default_day_template()?.is_some());
    s.press(KeyCode::Char('*'));
    assert!(s.other.default_day_template()?.is_none());

    // Nothing brings a deleted template back, so it always asks.
    for asks in [false, true] {
        s.app.confirm_before_delete = asks;
        s.press(KeyCode::Char('d'));
        let question = s.screen();
        assert!(question.contains("Delete \"Usual\"?"), "{question}");
        assert!(question.contains("cannot be undone"), "{question}");
        s.press(KeyCode::Char('n'));
        assert_eq!(s.app.input_mode, InputMode::ApplyDayTemplate);
        assert_eq!(s.other.list_day_templates()?.len(), 1);
    }
    s.press(KeyCode::Char('d'));
    s.press(KeyCode::Char('y'));
    assert_eq!(s.app.input_mode, InputMode::Normal);
    assert!(s.other.list_day_templates()?.is_empty());
    assert_eq!(s.live()?.len(), 1);
    Ok(())
}

/// A spreadsheet runs text that starts like a formula.
#[test]
fn exported_text_is_never_a_formula_and_imports_as_it_was() -> Result<()> {
    let s = shared()?;
    let food = s.food("=HYPERLINK(\"a\")")?;
    s.other
        .add_diary_entry(s.day, "+Lunch", food, 2.0, Some("-cup"), 100.0)?;
    let folder = tempfile::tempdir()?;
    let path = s.app.export_diary_csv_in(folder.path())?;
    let mut rows = csv::Reader::from_path(&path)?;
    let row = rows.records().next().unwrap()?;
    assert_eq!(
        [&row[1], &row[2], &row[4]],
        ["'+Lunch", "'=HYPERLINK(\"a\")", "'-cup"]
    );
    let source = crate::import_csv::ImportSource::Csv;
    let files = crate::import_csv::read_folder(folder.path())?;
    let read = crate::import_csv::parse_import(source, files);
    assert_eq!(read.custom_foods[0].name, "=HYPERLINK(\"a\")");
    assert_eq!(read.diary_entries[0].meal, "+Lunch");
    Ok(())
}

/// Spreadsheets treat a carriage return on its own as a new row.
#[test]
fn exported_names_with_a_line_break_stay_in_one_row() -> Result<()> {
    let s = shared()?;
    let names = [
        "Soup\rthin",
        "Soup\r\nthick",
        "Soup\nplain",
        "Soup, \"hot\"",
    ];
    for name in names {
        let food = s.food("Soup")?;
        s.other.conn().execute(
            "UPDATE foods SET description = ?1 WHERE id = ?2",
            rusqlite::params![name, food],
        )?;
        s.log("Lunch", food, 100.0)?;
    }
    let folder = tempfile::tempdir()?;
    let path = s.app.export_diary_csv_in(folder.path())?;
    let mut rows = csv::Reader::from_path(&path)?;
    let mut exported = vec![];
    for row in rows.records() {
        exported.push(row?[2].to_string());
    }
    exported.sort();
    let mut names = names.map(String::from);
    names.sort();
    assert_eq!(exported, names);
    Ok(())
}
