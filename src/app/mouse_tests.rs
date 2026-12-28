//! Clicks, drags and the wheel, on what is really drawn.

use super::test_support::*;
use super::*;
use crate::ui::{water_bar_y, WATER_MAX_ML};

type Open = fn(&mut Shared);

/// Clear of every one-line field and of the header, the tabs and the water bar.
const OUTSIDE: (u16, u16) = (1, 9);

// ── Water ────────────────────────────────────────────────────────────

#[test]
fn water_clicks_add_remove_and_drag() -> Result<()> {
    let mut s = shared()?;
    s.click_on("[+]");
    s.click_on("[+]");
    assert_eq!(s.other.daily_water(s.day), 500);
    s.click_on("[-]");
    assert_eq!(s.other.daily_water(s.day), 250);
    s.undo();
    assert_eq!(s.other.daily_water(s.day), 500);

    // A drag saves once, when the button is released.
    let y = water_bar_y(s.size.1);
    let (start, end, ..) = s.water_bar();
    s.mouse(MouseEventKind::Down(MouseButton::Left), start, y);
    s.mouse(MouseEventKind::Drag(MouseButton::Left), end - 1, y);
    assert_eq!(s.other.daily_water(s.day), 500);
    s.mouse(MouseEventKind::Up(MouseButton::Left), end - 1, y);
    let dragged = s.other.daily_water(s.day);
    assert!(dragged > 500, "{dragged}");
    s.undo();
    assert_eq!(s.other.daily_water(s.day), 500);

    // Another program's pour during the drag wins.
    s.mouse(MouseEventKind::Down(MouseButton::Left), start, y);
    s.other.log_water(s.day, 300)?;
    s.mouse(MouseEventKind::Up(MouseButton::Left), start, y);
    assert_eq!(s.other.daily_water(s.day), 800, "{}", s.status());

    // Below zero there is nothing to remove, or to undo.
    s.other.change_water(s.day, -800)?;
    let steps = s.app.undo_stack.len();
    s.click_on("[-]");
    assert_eq!(s.other.daily_water(s.day), 0);
    assert_eq!(s.app.undo_stack.len(), steps);

    s.click_on("0.0L/");
    assert_eq!(s.app.input_mode, InputMode::NutrientTargetEdit);
    Ok(())
}

/// The sidebar takes a third of a wide terminal and none of a narrow one.
#[test]
fn the_mouse_finds_what_is_drawn_at_every_width() -> Result<()> {
    let mut s = shared()?;
    let mut wrong = vec![];
    for width in 60..=220 {
        s.size.0 = width;
        let (start, end, minus, plus) = s.water_bar();
        let drawn = (s.find("💧").0 + 3, s.find("[-]").0, s.find("[+]").0);
        if drawn != (start, minus + 1, plus + 1) || end + 10 > minus {
            wrong.push(format!(
                "{width}: {drawn:?} is hit at {start}, {minus}, {plus}"
            ));
        }
        // Past the diary there is a nutrient to explain, or nothing at all.
        s.mouse(MouseEventKind::Moved, width * 65 / 100 + 3, 10);
        let nutrient = s.app.hover_description.is_some();
        if nutrient != s.screen().contains("MACROS") {
            wrong.push(format!("{width}: hovering finds a nutrient: {nutrient}"));
        }
    }
    check(wrong)
}

#[test]
fn adding_water_stops_at_the_limit_and_never_removes_any() -> Result<()> {
    let mut s = shared()?;
    s.other.log_water(s.day, WATER_MAX_ML - 100)?;
    s.app.tick();
    s.click_on("[+]");
    assert_eq!(s.other.daily_water(s.day), WATER_MAX_ML);

    s.other.log_water(s.day, 2000)?;
    s.app.tick();
    let adders: [(&str, Open); 2] = [
        ("click", |s| s.click_on("[+]")),
        ("key", |s| s.press(KeyCode::Char('+'))),
    ];
    let mut wrong = vec![];
    for (name, add) in adders {
        s.app.status_msg = None;
        add(&mut s);
        let now = s.other.daily_water(s.day);
        if now != WATER_MAX_ML + 2000 || s.status() != "💧 Max reached (20L)" {
            wrong.push(format!("{name}: {now} ml, says {:?}", s.status()));
        }
    }
    check(wrong)
}

#[test]
fn a_click_on_a_full_water_bar_keeps_what_is_above_the_target() -> Result<()> {
    let mut s = shared()?;
    let over = s.app.water_target_ml() + 750;
    s.other.log_water(s.day, over)?;
    s.app.tick();
    let y = water_bar_y(s.size.1);
    let (start, end, ..) = s.water_bar();
    s.click(end - 1, y);
    assert_eq!(s.other.daily_water(s.day), over, "{}", s.status());
    // Anywhere else still sets what it points at.
    s.click(start, y);
    assert_eq!(s.other.daily_water(s.day), 0);
    Ok(())
}

/// Released outside the terminal, the button never reports it.
#[test]
fn a_drag_whose_end_was_missed_is_saved_and_the_diary_keeps_up() -> Result<()> {
    let mut s = shared()?;
    let y = water_bar_y(s.size.1);
    let (start, end, ..) = s.water_bar();
    s.mouse(MouseEventKind::Down(MouseButton::Left), start, y);
    s.mouse(MouseEventKind::Drag(MouseButton::Left), end - 1, y);

    let food = s.food("Soup")?;
    s.log("Lunch", food, 100.0)?;
    s.app.tick();
    assert_eq!(s.app.diary_entries.len(), 1);

    // Moving with no button down means the drag is over.
    s.mouse(MouseEventKind::Moved, end - 1, y - 4);
    assert!(s.other.daily_water(s.day) > 0, "{}", s.status());
    assert!(s.app.water_drag_start_ml.is_none());
    Ok(())
}

// ── A click beside an open field ─────────────────────────────────────

type Saved = fn(&Shared) -> String;
const FIELDS: [(&str, Open, &str, &str, Saved); 5] = [
    ("note", Shared::open_note, "Slept well", "", |s| {
        s.other.get_note(s.day).unwrap_or_default()
    }),
    ("weight", Shared::open_weight, "80.5", "0.0.1", |s| {
        format!("{:?}", s.other.get_weight(s.day))
    }),
    ("body fat", Shared::open_body_fat, "21.5", "150", |s| {
        format!("{:?}", s.other.get_body_fat(s.day))
    }),
    ("sleep", Shared::open_sleep, "7:30", "25", |s| {
        format!("{:?}", s.other.get_sleep(s.day))
    }),
    (
        "calories",
        |s| s.press(KeyCode::Char('A')),
        "250",
        "1,500",
        |s| format!("{} entries", s.live().unwrap().len()),
    ),
];

#[test]
fn a_click_beside_a_field_saves_what_was_typed() -> Result<()> {
    let mut wrong = vec![];
    for (name, open, typed, _, saved) in FIELDS {
        let mut by_key = shared()?;
        by_key.app.weight_unit_kg = true;
        open(&mut by_key);
        by_key.text(typed);
        by_key.press(KeyCode::Enter);

        let mut s = shared()?;
        s.app.weight_unit_kg = true;
        let before = saved(&s);
        open(&mut s);
        s.text(typed);
        s.click(OUTSIDE.0, OUTSIDE.1);
        assert_ne!(saved(&by_key), before, "{name}");
        if saved(&s) != saved(&by_key) || s.status() != by_key.status() {
            wrong.push(format!("{name}: {}, says {:?}", saved(&s), s.status()));
        }
        assert_eq!(s.app.input_mode, InputMode::Normal, "{name}");
    }
    check(wrong)
}

#[test]
fn a_click_beside_a_field_keeps_text_that_cannot_be_saved() -> Result<()> {
    let mut wrong = vec![];
    for (name, open, valid, invalid, saved) in FIELDS {
        let mut s = shared()?;
        s.app.weight_unit_kg = true;
        let before = saved(&s);
        open(&mut s);
        let mode = s.app.input_mode;
        // Every note can be saved, unless the diary is busy.
        let busy = invalid.is_empty();
        let text = if busy { valid } else { invalid };
        s.text(text);
        if busy {
            s.lock()?;
        }
        s.click(OUTSIDE.0, OUTSIDE.1);
        if busy {
            s.unlock()?;
        }
        if s.app.input_mode != mode || s.app.input_buffer != text || s.status().is_empty() {
            let (text, said) = (&s.app.input_buffer, s.status());
            wrong.push(format!("{name}: field holds {text:?}, says {said:?}"));
        }
        assert_eq!(saved(&s), before, "{name}");
    }
    check(wrong)
}

#[test]
fn a_click_beside_an_untouched_field_closes_it_and_writes_nothing() -> Result<()> {
    let mut s = shared()?;
    s.other.log_weight(s.day, 80.123, None)?;
    s.other.log_body_fat(s.day, 21.34, None)?;
    s.other.log_sleep(s.day, 7.25)?;
    s.other.save_note(s.day, "Slept badly")?;
    s.app.tick();
    for (name, open, _, _, _) in FIELDS {
        open(&mut s);
        let before = s.writes();
        s.click(OUTSIDE.0, OUTSIDE.1);
        assert_eq!(s.app.input_mode, InputMode::Normal, "{name}");
        assert_eq!(s.writes(), before, "{name}");
    }
    Ok(())
}

#[test]
fn a_click_inside_a_field_leaves_it_alone() -> Result<()> {
    let mut wrong = vec![];
    for (name, open, typed, _, _) in FIELDS {
        let mut s = shared()?;
        s.app.weight_unit_kg = true;
        open(&mut s);
        let mode = s.app.input_mode;
        s.text(typed);
        // The text, then each corner of the frame.
        let (x, y) = s.find(typed);
        let buffer = s.draw();
        let left = (0..x)
            .rev()
            .find(|x| buffer[(*x, y)].symbol() == "│")
            .unwrap();
        for (x, y) in [(x + 2, y), (left, y), (left, y - 1)] {
            s.click(x, y);
            if s.app.input_mode != mode || s.app.input_buffer != typed {
                wrong.push(format!("{name}: a click at {x},{y} closed it"));
                break;
            }
        }
    }
    check(wrong)
}

#[test]
fn a_click_chooses_from_the_open_unit_list_of_the_weight() -> Result<()> {
    let mut s = shared()?;
    s.app.weight_unit_kg = true;
    s.open_weight();
    s.text("80");
    s.press(KeyCode::Right);
    s.press(KeyCode::Enter);
    assert!(s.app.weight_unit_open);
    let (x, y) = s.find("lbs");
    s.click(x, y);
    assert_eq!(s.app.input_mode, InputMode::WeightInput);
    assert!(!s.app.weight_unit_open);
    assert_eq!(s.app.input_buffer, "176.4");
    Ok(())
}

// ── Profile ──────────────────────────────────────────────────────────

#[test]
fn a_click_on_another_profile_row_saves_what_was_typed() -> Result<()> {
    let mut s = shared()?;
    s.profile("macros")?;
    s.click_on("Age  ");
    s.press(KeyCode::Enter);
    s.retype("41");
    s.click_on("Height (cm)");
    assert_eq!(s.other.get_profile()?.age, Some(41), "{}", s.status());
    assert_eq!(s.app.input_mode, InputMode::Normal);
    assert_eq!(s.app.profile_cursor, 2, "the clicked row is selected");

    // Text that can't be saved keeps its row and its field.
    s.click_on("Age  ");
    s.press(KeyCode::Enter);
    s.retype("forty");
    s.click_on("Height (cm)");
    assert_eq!(s.app.input_mode, InputMode::EditProfile, "{}", s.status());
    assert_eq!(
        (s.app.profile_cursor, s.app.input_buffer.as_str()),
        (1, "forty")
    );
    assert_eq!(s.other.get_profile()?.age, Some(41));

    // A click on the field itself changes nothing.
    s.retype("42");
    s.click_on("Age  ");
    assert_eq!(s.app.input_buffer, "42");
    assert_eq!(s.other.get_profile()?.age, Some(41));

    // Nothing under the click, so only the save.
    s.click_on("BODY");
    assert_eq!(s.other.get_profile()?.age, Some(42), "{}", s.status());
    assert_eq!(
        (s.app.input_mode, s.app.profile_cursor),
        (InputMode::Normal, 1)
    );

    // An untouched field closes without a write.
    s.press(KeyCode::Enter);
    let before = s.writes();
    s.click_on("Height (cm)");
    assert_eq!(s.app.input_mode, InputMode::Normal);
    assert_eq!(s.writes(), before);
    Ok(())
}

#[test]
fn a_click_saves_an_inline_target_and_a_weekly_goal() -> Result<()> {
    let mut s = shared()?;
    s.size = (120, 45);
    s.profile("targets")?;
    s.app.profile_cursor = 6;
    s.press(KeyCode::Enter);
    s.retype("120");
    s.click_on("Age  ");
    let protein = s.other.get_custom_target(INLINE_TARGET_IDS[0]);
    assert_eq!(protein, Some((Some(120.0), None)), "{}", s.status());

    s.app.weight_unit_kg = true;
    s.app.profile_cursor = 10;
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::EditProfile);
    s.retype("-0.35");
    s.click_on("Age  ");
    let goal = s.other.get_profile()?.weight_goal_kg_per_week;
    assert_eq!(goal, Some(-0.35), "{}", s.status());

    s.app.profile_cursor = 10;
    s.press(KeyCode::Enter);
    s.retype("-0.3.5");
    s.click_on("Age  ");
    assert_eq!(s.app.input_mode, InputMode::EditProfile, "{}", s.status());
    assert_eq!(s.app.input_buffer, "-0.3.5");
    Ok(())
}

#[test]
fn profile_clicks_choose_a_row_and_step_its_arrows() -> Result<()> {
    let mut s = shared()?;
    s.profile("macros")?;
    s.click_on("Sex  ");
    assert_eq!(s.app.profile_cursor, 0);
    let before = s.other.get_profile()?.sex;
    let (_, y) = s.find("Sex  ");
    let buffer = s.draw();
    let arrow = (0..s.size.0).find(|x| buffer[(*x, y)].symbol() == "▶");
    s.click(arrow.unwrap(), y);
    assert_ne!(s.other.get_profile()?.sex, before, "{}", s.status());
    Ok(())
}

// ── The rest of the diary ────────────────────────────────────────────

#[test]
fn the_header_opens_each_measurement_and_the_day_menu() -> Result<()> {
    let mut s = shared()?;
    for (text, mode) in [
        ("⚖", InputMode::WeightInput),
        ("BF ", InputMode::BodyFatInput),
        ("😴", InputMode::SleepInput),
        ("⋯", InputMode::DayActions),
    ] {
        s.click_on(text);
        assert_eq!(s.app.input_mode, mode, "{text}");
        s.press(KeyCode::Esc);
        assert_eq!(s.app.input_mode, InputMode::Normal, "{text}");
    }
    Ok(())
}

#[test]
fn the_date_opens_a_calendar_that_answers_clicks() -> Result<()> {
    let mut s = shared()?;
    let march = |day| NaiveDate::from_ymd_opt(2026, 3, day).unwrap();
    s.app.selected_date = march(2);
    s.app.refresh_diary();
    s.click_on("◀");
    assert_eq!(s.app.selected_date, march(1));
    s.click_on("▶");
    assert_eq!(s.app.selected_date, march(2));
    s.click_on("Monday");
    assert_eq!(s.app.input_mode, InputMode::CalendarPicker);

    // Below the title, which names the month as well.
    let title = s.find("March 2026").1;
    let (x, y) = s.find_below(title + 1, "March 2026");
    s.click(x, y);
    assert_eq!(s.app.input_mode, InputMode::CalendarMonthPicker);
    s.press(KeyCode::Esc);
    s.app.input_mode = InputMode::CalendarPicker;
    s.click(x + 6, y);
    assert_eq!(s.app.input_mode, InputMode::CalendarYearPicker);
    s.app.input_mode = InputMode::CalendarPicker;

    s.mouse(MouseEventKind::ScrollDown, x, y);
    assert_eq!(s.app.calendar_view_date.month(), 4);
    s.mouse(MouseEventKind::ScrollUp, x, y);
    assert_eq!(s.app.calendar_view_date.month(), 3);
    s.mouse(MouseEventKind::ScrollDown, x, y + 5);
    assert_eq!(s.app.calendar_view_date, march(3));
    s.mouse(MouseEventKind::ScrollUp, x, y + 5);
    assert_eq!(s.app.calendar_view_date, march(2));

    s.click_on("27 ");
    assert_eq!(s.app.input_mode, InputMode::Normal);
    assert_eq!(s.app.selected_date, march(27));
    Ok(())
}

#[test]
fn rows_are_chosen_and_opened_with_clicks_and_the_wheel() -> Result<()> {
    let mut s = shared()?;
    let food = s.food("Barley soup")?;
    s.log("Breakfast", food, 100.0)?;
    s.app.tick();
    s.click_on("Barley soup");
    assert!(matches!(
        s.app.diary_rows[s.app.diary_cursor],
        DiaryRow::FoodEntry { .. }
    ));
    assert_eq!(s.app.input_mode, InputMode::Normal);
    let at = s.app.diary_cursor;
    s.mouse(MouseEventKind::ScrollDown, 5, 10);
    assert_eq!(s.app.diary_cursor, at + 1);
    s.mouse(MouseEventKind::ScrollUp, 5, 10);
    assert_eq!(s.app.diary_cursor, at);
    s.click_on("Barley soup");
    assert_eq!(s.app.input_mode, InputMode::ConfirmServing);

    // The unit list of the serving: click a unit, or turn the wheel.
    let unit = s.app.search_portion_idx;
    s.mouse(MouseEventKind::ScrollDown, 40, 12);
    s.mouse(MouseEventKind::ScrollUp, 40, 12);
    assert_eq!(s.app.search_portion_idx, unit);
    s.press(KeyCode::Esc);
    Ok(())
}

#[test]
fn search_results_are_chosen_with_clicks_and_the_wheel() -> Result<()> {
    let mut s = shared()?;
    for name in ["Barley soup", "Barley bread"] {
        s.food(name)?;
    }
    s.app.tick();
    s.press(KeyCode::Char('/'));
    s.text("barley");
    s.app.force_flush_pending_search();
    assert_eq!(s.app.search_results.len(), 2);
    for wanted in [1, 0] {
        let name = s.app.search_results[wanted].description.clone();
        let (x, y) = s.find(&name);
        s.click(x, y);
        assert_eq!(s.app.search_cursor, wanted);
    }
    s.mouse(MouseEventKind::ScrollDown, 40, 12);
    assert_eq!(s.app.search_cursor, 1);
    s.mouse(MouseEventKind::ScrollUp, 40, 12);
    assert_eq!(s.app.search_cursor, 0);
    Ok(())
}

#[test]
fn menus_close_on_a_click_beside_them_and_follow_the_wheel() -> Result<()> {
    let mut s = shared()?;
    s.press(KeyCode::Char('?'));
    s.mouse(MouseEventKind::ScrollDown, 40, 12);
    assert_eq!(s.app.help_scroll, 1);
    s.mouse(MouseEventKind::ScrollUp, 40, 12);
    assert_eq!(s.app.help_scroll, 0);
    s.click(0, 0);
    assert!(!s.app.show_help);
    assert_eq!(s.app.view, View::Diary, "the click was not passed on");

    s.press(KeyCode::Char('o'));
    let first = s.app.options_cursor;
    s.mouse(MouseEventKind::ScrollDown, 40, 12);
    assert_ne!(s.app.options_cursor, first);
    s.mouse(MouseEventKind::ScrollUp, 40, 12);
    assert_eq!(s.app.options_cursor, first);
    s.click(0, 0);
    assert_eq!(s.app.input_mode, InputMode::Normal);

    s.app.input_mode = InputMode::NutrientTargets;
    s.app.target_list = App::editable_target_ids();
    let first = s.app.target_cursor;
    s.mouse(MouseEventKind::ScrollDown, 40, 12);
    assert_eq!(s.app.target_cursor, first + 1);
    s.click(0, 0);
    assert_eq!(s.app.input_mode, InputMode::Options);
    Ok(())
}

#[test]
fn a_target_typed_into_the_list_is_saved_by_a_click_beside_it() -> Result<()> {
    let mut s = shared()?;
    let iron = 1089;
    s.app.open_target_edit_for(iron, InputMode::Normal);
    s.retype("20");
    s.click(0, 0);
    assert_eq!(s.other.get_custom_target(iron), Some((Some(20.0), None)));
    assert_ne!(s.app.input_mode, InputMode::NutrientTargetEdit);
    Ok(())
}

#[test]
fn tabs_and_nutrients_answer_the_mouse_in_every_view() -> Result<()> {
    let mut s = shared()?;
    let food = s.food("Barley soup")?;
    s.log("Breakfast", food, 100.0)?;
    s.app.tick();
    s.size = (120, 40);
    let (width, height) = s.size;

    // The sidebar: a name explains itself, its amount lists the foods.
    let sidebar = ui::sidebar_start(width);
    let row = (6..height - 2).find(|y| {
        s.mouse(MouseEventKind::Moved, sidebar + 2, *y);
        s.app
            .hover_description
            .as_ref()
            .is_some_and(|h| h.nutrient_id == nutrition::PROTEIN)
    });
    s.mouse(MouseEventKind::Moved, sidebar + 18, row.unwrap());
    let hover = s.app.hover_nutrient.as_ref().unwrap();
    assert_eq!(hover.nutrient_id, nutrition::PROTEIN);
    assert_eq!(hover.breakdown.len(), 1);
    assert!(s.screen().contains("Barley soup"));
    s.mouse(MouseEventKind::ScrollDown, sidebar + 2, 10);
    s.mouse(MouseEventKind::ScrollUp, sidebar + 2, 10);
    assert_eq!(s.app.sidebar_scroll, 0);
    s.mouse(MouseEventKind::Moved, 2, 10);
    assert!(s.app.hover_nutrient.is_none());

    for (tab, view) in [
        ("Nutrients", View::Dashboard),
        ("Trends", View::Trends),
        ("Profile", View::Profile),
        ("Diary", View::Diary),
    ] {
        s.click_on(tab);
        assert_eq!(s.app.view, view);
        s.draw();
        for y in 0..height {
            for x in [2, width / 2 - 2, width / 2 + 2, width - 3] {
                s.mouse(MouseEventKind::Moved, x, y);
                s.draw();
            }
        }
        for kind in [MouseEventKind::ScrollDown, MouseEventKind::ScrollUp] {
            s.mouse(kind, 5, 10);
            s.mouse(kind, width - 5, 10);
        }
    }
    s.click_on("Nutrients");
    s.click_on("Fiber");
    assert_eq!(s.app.input_mode, InputMode::NutrientTargetEdit);
    assert_eq!(s.app.target_edit_nid, nutrition::FIBER);
    Ok(())
}

/// The list used to stop with its last three lines out of reach.
#[test]
fn the_sidebar_scrolls_to_its_last_line_and_no_further() -> Result<()> {
    let mut s = shared()?;
    for size in [(120, 24), (120, 36), (160, 50), (200, 80)] {
        s.size = size;
        s.app.sidebar_scroll = 0;
        let sidebar = ui::sidebar_start(size.0);
        for _ in 0..100 {
            s.mouse(MouseEventKind::ScrollDown, sidebar + 2, 10);
        }
        let (_, row) = s.find("Alcohol  ");
        let fits = s.app.sidebar_scroll == 0;
        assert!(fits || row == size.1 - 2, "{size:?}: {row}\n{}", s.screen());
    }
    Ok(())
}
