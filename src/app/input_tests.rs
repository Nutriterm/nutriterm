//! What the number fields take, and values that can't be read: never opened
//! or shown as nothing, and never replaced by it.

use super::test_support::*;
use super::*;

const UNREADABLE_DIARY: &str = "Couldn't read the diary.";

// ── Typed numbers ────────────────────────────────────────────────────

/// Open the field on its first value, type `text` and press Enter.
fn enter(s: &mut Shared, field: &Field, text: &str) -> Result<()> {
    s.app.input_mode = InputMode::Normal;
    s.app.status_msg = None;
    (field.save)(s, field.values[0])?;
    s.app.tick();
    (field.open)(s);
    s.retype(text);
    assert_eq!((field.typed)(s), text, "{}", field.name);
    s.press(KeyCode::Enter);
    Ok(())
}

/// A refused number stays in the field, with the reason, and saves nothing.
fn refused(s: &mut Shared, field: &Field, text: &str, reason: &str) -> Result<Option<String>> {
    enter(s, field, text)?;
    let (now, said) = ((field.read)(s)?, s.status());
    let kept = s.app.input_mode != InputMode::Normal && (field.typed)(s) == text;
    let fine = kept && now == Some(field.values[0]) && said.contains(reason);
    Ok((!fine).then(|| {
        let typed = (field.typed)(s);
        format!(
            "{} {text:?}: saved {now:?}, field holds {typed:?}, says {said:?}",
            field.name
        )
    }))
}

#[test]
fn a_comma_or_a_point_marks_the_decimals_in_every_field() -> Result<()> {
    let mut s = shared()?;
    let mut wrong = vec![];
    let fields = number_fields(&mut s)?;
    for field in &fields {
        let whole = ["activity", "age", "calorie target", "protein percentage"];
        if whole.contains(&field.name) {
            for text in ["42,5", "42.5"] {
                wrong.extend(refused(&mut s, field, text, "Enter a number")?);
            }
        } else {
            let half = if field.name == "weekly goal" {
                1.5
            } else {
                field.values[1] + 0.5
            };
            for separator in [",", "."] {
                let text = half.to_string().replace('.', separator);
                enter(&mut s, field, &text)?;
                let now = (field.read)(&s)?;
                if now != Some(half) {
                    wrong.push(format!(
                        "{} {text:?}: {now:?}, {:?}",
                        field.name,
                        s.status()
                    ));
                }
            }
        }
        wrong.extend(refused(&mut s, field, "1,500", "Use 1500 or 1.5")?);
        for text in ["1.2.3", "."] {
            let reason = match field.name {
                "weekly goal" => "Enter a rate such as -0.35",
                "sleep" => "Enter sleep as 7.5 or 7:30",
                _ => "Enter a number",
            };
            wrong.extend(refused(&mut s, field, text, reason)?);
        }
    }
    assert_eq!(fields.len(), 13);
    check(wrong)
}

// ── Pasted text ──────────────────────────────────────────────────────

#[test]
fn a_paste_goes_into_every_field_on_one_line() -> Result<()> {
    type Text = (&'static str, fn(&mut Shared), fn(&Shared) -> String);
    macro_rules! plain {
        ($mode:ident) => {
            (
                stringify!($mode),
                |s| s.app.open_field(InputMode::$mode, String::new()),
                |s| s.app.input_buffer.clone(),
            )
        };
    }
    let fields: [Text; 17] = [
        plain!(NoteInput),
        plain!(RenameMeal),
        plain!(AddMealInput),
        plain!(SaveDayTemplate),
        (
            "search",
            |s| s.app.open_food_search(),
            |s| s.app.input_buffer.clone(),
        ),
        (
            "ingredient search",
            |s| s.app.open_ingredient_search(),
            |s| s.app.recipe_search_buffer.clone(),
        ),
        (
            "food name",
            |s| {
                s.app.input_mode = InputMode::CreateFood;
                s.app.create_food_field = CreateFoodField::Name;
            },
            |s| s.app.create_food_values[0].clone(),
        ),
        (
            "food serving",
            |s| {
                s.app.input_mode = InputMode::CreateFood;
                s.app.create_food_field = CreateFoodField::ServingName;
            },
            |s| s.app.create_food_values[1].clone(),
        ),
        (
            "recipe name",
            |s| {
                s.app.input_mode = InputMode::CreateFoodRecipe;
                s.app.recipe_field = RecipeField::Name;
            },
            |s| s.app.recipe_name.clone(),
        ),
        (
            "recipe serving",
            |s| {
                s.app.input_mode = InputMode::CreateFoodRecipe;
                s.app.recipe_field = RecipeField::ServingName;
                s.app.recipe_serving_name.clear();
            },
            |s| s.app.recipe_serving_name.clone(),
        ),
        (
            "activity name",
            |s| {
                s.app.input_mode = InputMode::ActivityInput;
                s.app.activity_input_focus = 0;
            },
            |s| s.app.activity_input_name.clone(),
        ),
        (
            "activity search",
            |s| s.app.start_activity_catalog_search(),
            |s| s.app.catalog_query.clone(),
        ),
        (
            "target filter",
            |s| s.app.input_mode = InputMode::NutrientTargets,
            |s| s.app.target_filter.clone(),
        ),
        (
            "chart filter",
            |s| {
                s.app.input_mode = InputMode::Normal;
                s.app.view = View::Trends;
                s.app.open_chart_dropdown(0);
            },
            |s| s.app.chart_dropdown_filter.clone(),
        ),
        (
            "sync address",
            |s| {
                s.app.input_mode = InputMode::Sync;
                s.app.sync_panel.screen = sync_panel::Screen::Address;
            },
            |s| s.app.sync_panel.address.clone(),
        ),
        (
            "sync file",
            |s| {
                s.app.input_mode = InputMode::Sync;
                s.app.sync_panel.screen = sync_panel::Screen::File;
            },
            |s| s.app.sync_panel.file.clone(),
        ),
        (
            "quick calories",
            |s| s.app.open_quick_calories(),
            |s| s.app.input_buffer.clone(),
        ),
    ];
    let mut wrong = vec![];
    let mut s = shared()?;
    for (name, open, typed) in fields {
        open(&mut s);
        let mode = s.app.input_mode;
        s.app.handle_paste("d Oat\tmilk\r\n\r\nD y\nq\n");
        let now = typed(&s);
        if now != "d Oat milk D y q" || s.app.input_mode != mode || s.app.should_quit {
            wrong.push(format!("{name}: {now:?}, {:?}", s.app.input_mode));
        }
    }
    let mut s = shared()?;
    for field in &number_fields(&mut s)? {
        s.app.input_mode = InputMode::Normal;
        (field.save)(&s, field.values[0])?;
        s.app.tick();
        (field.open)(&mut s);
        s.retype("");
        s.app.handle_paste("\n42\n");
        if (field.typed)(&s) != "42" {
            wrong.push(format!("{}: {:?}", field.name, (field.typed)(&s)));
        }
    }
    check(wrong)
}

#[test]
fn a_paste_with_no_field_open_does_nothing() -> Result<()> {
    use InputMode::*;
    let mut s = shared()?;
    let food = s.food("Soup")?;
    s.log("Lunch", food, 100.0)?;
    s.other.save_day_as_template(s.day, "Usual")?;
    s.app.tick();
    s.app.refresh_day_templates();
    s.app.open_repeat();
    s.app.recipe_field = RecipeField::Ingredients;
    s.app.weight_unit_focus = true;
    s.app.profile_unit_focus = true;
    let writes = s.writes();
    let mut wrong = vec![];
    for mode in [
        Normal,
        Repeat,
        Moving,
        WeightInput,
        EditProfile,
        CreateFoodRecipe,
        CalendarPicker,
        CalendarMonthPicker,
        CalendarYearPicker,
        DayActions,
        CreateFoodPicker,
        ConfirmClearDay,
        ApplyDayTemplate,
        ConfirmReplaceWithTemplate,
        ConfirmClonePreviousDay,
        ConfirmCloneDayToToday,
        ConfirmDeleteMeal,
        ConfirmDeleteEntry,
        Options,
        Updates,
        Sync,
        Legal,
        FirstRunStorage,
        FirstRunDisclaimer,
        FirstRunDetails,
    ] {
        for text in ["y\n1\nd", " a\nx\nr\nq\n"] {
            s.app.input_mode = mode;
            s.app.handle_paste(text);
            let same = s.app.input_mode == mode && s.writes() == writes;
            if !same || s.app.should_quit || s.app.show_help {
                wrong.push(format!("{mode:?} {text:?}: {:?}", s.app.input_mode));
                s.app.should_quit = false;
            }
        }
    }
    s.app.input_mode = NutrientTargets;
    s.app.target_confirm_revert = Some(-1);
    s.app.handle_paste("y");
    assert_eq!(s.app.target_confirm_revert, Some(-1));
    assert_eq!(s.live()?.len(), 1);
    check(wrong)
}

#[test]
fn a_pasted_barcode_or_name_finds_its_food() -> Result<()> {
    for text in ["036000291452\n", "Barley\nsoup\n"] {
        let mut s = shared()?;
        let food = s.food("Barley soup")?;
        crate::barcode::assign(s.other.conn(), food, "00036000291452")?;
        s.app.rebuild_search_index();
        s.app.open_food_search();
        s.app.handle_paste(text);
        s.press(KeyCode::Enter);
        assert_eq!(s.app.input_mode, InputMode::ConfirmServing, "{text:?}");
        assert_eq!(s.app.search_selected_food_id, Some(food), "{text:?}");
    }
    Ok(())
}

/// A text too long to save is refused as one typed is, not cut to fit.
#[test]
fn a_paste_over_the_limit_is_refused() -> Result<()> {
    let mut s = shared()?;
    s.open_note();
    s.app.handle_paste(&"word\n".repeat(200_000));
    assert!(s.status().starts_with("Limit · Note"), "{}", s.status());
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::NoteInput);
    assert_eq!(s.other.get_note(s.day), None);
    Ok(())
}

// ── Limits ───────────────────────────────────────────────────────────

#[test]
fn every_field_has_the_limits_the_phone_has() -> Result<()> {
    let mut s = shared()?;
    let mut wrong = vec![];
    // Lowest and highest taken, then just outside, then the reason.
    let limits = [
        (
            "weight",
            [1.0, 500.0],
            ["0.9", "500.1"],
            "Choose 1 to 500 kg.",
        ),
        (
            "body fat",
            [0.0, 100.0],
            ["", "100.1"],
            "Choose 0 to 100 %.",
        ),
        ("sleep", [0.0, 24.0], ["", "24.1"], "up to 24h"),
        (
            "target",
            [0.5, 100_000.0],
            ["", "100000.5"],
            "Choose 0 to 100,000.",
        ),
        (
            "target in the profile",
            [0.5, 100_000.0],
            ["", "100000.5"],
            "Choose 0 to 100,000.",
        ),
        (
            "serving",
            [0.001, 100_000.0],
            ["0.0001", "100000.5"],
            "Choose 0.001 to 100,000 g.",
        ),
        (
            "activity",
            [0.0, 10_000_000.0],
            ["", "10000001"],
            "Choose 0 to 10,000,000 kcal.",
        ),
        ("age", [1.0, 150.0], ["0", "151"], "Choose 1 to 150 years."),
        (
            "height",
            [40.0, 300.0],
            ["39.9", "300.1"],
            "Choose 40 to 300 cm.",
        ),
        (
            "calorie target",
            [1.0, 1_000_000.0],
            ["", "1000001"],
            "Choose 0 to 1,000,000 kcal.",
        ),
        (
            "extra activity",
            [-10_000.0, 30_000.0],
            ["-10001", "30001"],
            "Choose -10,000 to 30,000 kcal.",
        ),
        (
            "protein percentage",
            [0.0, 100.0],
            ["", "101"],
            "Choose 0 to 100 %.",
        ),
        (
            "weekly goal",
            [-2.0, 2.0],
            ["-2.01", "2.01"],
            "-2.00 to +2.00 kg/wk",
        ),
    ];
    for field in &number_fields(&mut s)? {
        let (_, taken, outside, reason) =
            limits.iter().find(|limit| limit.0 == field.name).unwrap();
        for value in taken {
            enter(&mut s, field, &value.to_string())?;
            let now = (field.read)(&s)?;
            if now != Some(*value) {
                let said = s.status();
                wrong.push(format!("{} {value}: {now:?}, {said:?}", field.name));
            }
        }
        for text in outside.iter().filter(|text| !text.is_empty()) {
            wrong.extend(refused(&mut s, field, text, reason)?);
        }
    }
    check(wrong)
}

/// Today's limits don't get in the way of a value saved before them.
#[test]
fn an_old_value_outside_the_limits_stays_until_it_is_changed() -> Result<()> {
    let mut s = shared()?;
    s.app.weight_unit_kg = true;
    s.other.log_weight(s.day, 80.0, None)?;
    s.other
        .conn()
        .execute("UPDATE weight_log SET weight = 650.0", [])?;
    s.app.tick();
    s.open_weight();
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::Normal, "{}", s.status());
    assert_eq!(s.other.get_weight(s.day), Some(650.0));
    s.open_weight();
    s.press(KeyCode::Backspace);
    s.press(KeyCode::Char('1'));
    s.press(KeyCode::Enter);
    assert_eq!(s.other.get_weight(s.day), Some(650.0));
    assert_eq!(s.status(), "Error: Choose 1 to 500 kg.");
    Ok(())
}

#[test]
fn a_catalog_activity_says_why_its_minutes_are_refused() -> Result<()> {
    let mut s = shared()?;
    s.app.start_activity_catalog_search();
    s.text("walk");
    s.press(KeyCode::Enter);
    for (text, reason) in [
        ("0", "Choose 1 to 1,440 min."),
        ("1441", "Choose 1 to 1,440 min."),
        ("1,5", "Enter a number"),
        ("1,440", "Use 1440 or 1.44"),
    ] {
        s.retype(text);
        s.press(KeyCode::Enter);
        assert_eq!(s.status(), format!("Error: {reason}"));
        assert_eq!(s.app.catalog_duration_buf, text);
        assert!(s.other.activities_on(s.day)?.is_empty());
    }
    s.retype("30");
    s.press(KeyCode::Enter);
    let logged = s.other.activities_on(s.day)?;
    assert_eq!(logged[0].duration_minutes, Some(30), "{}", s.status());
    Ok(())
}

/// The forms that make something new follow the same rule.
#[test]
fn new_foods_and_calories_take_a_comma_and_refuse_a_guess() -> Result<()> {
    let mut s = shared()?;
    s.app.open_quick_calories();
    for (text, reason) in [
        ("1,500", "Use 1500 or 1.5"),
        ("1.2.3", "Enter 1 to 99,999 kcal"),
        ("0", "Enter 1 to 99,999 kcal"),
    ] {
        s.retype(text);
        s.press(KeyCode::Enter);
        assert_eq!(s.status(), format!("Error: {reason}"));
        assert_eq!(s.app.input_buffer, text);
    }
    s.retype("250,5");
    s.press(KeyCode::Enter);
    let logged = s.other.get_diary_entries(s.day)?;
    assert_eq!(logged.len(), 1, "{}", s.status());
    assert_eq!(logged[0].calories, Some(250.5));

    s.app.input_mode = InputMode::CreateFood;
    s.app.create_food_field = CreateFoodField::Name;
    // Name, serving, its weight, then calories and six nutrients.
    let form = [
        "Barley soup",
        "bowl",
        "250,5",
        "100,2",
        "",
        "",
        "",
        "",
        "",
        "",
    ];
    let filled: Vec<String> = form.iter().map(|text| text.to_string()).collect();
    for (at, text, reason) in [
        (2, "1,500", "Use 1500 or 1.5"),
        (2, "100000.5", "Choose 0.001 to 100,000 g."),
        (3, "1,500", "Use 1500 or 1.5"),
        (4, "1.2.3", "Enter a number"),
        (4, "-1", "Choose 0 to 1,000,000,000."),
    ] {
        s.app.create_food_values.clone_from_slice(&filled);
        s.app.create_food_values[at] = text.into();
        s.press(KeyCode::F(10));
        assert_eq!(s.status(), format!("Error: {reason}"));
        assert_eq!(s.app.create_food_values[at], text);
        assert_eq!(s.app.create_food_field, CreateFoodField::ALL[at]);
        assert_eq!(s.app.input_mode, InputMode::CreateFood);
    }
    s.app.create_food_values.clone_from_slice(&filled);
    s.press(KeyCode::F(10));
    assert_eq!(s.status(), "Created: Barley soup");
    let grams: f64 = s.other.conn().query_row(
        "SELECT p.gram_weight FROM food_portions p JOIN foods f ON f.id = p.food_id
         WHERE f.description = 'Barley soup'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(grams, 250.5);
    Ok(())
}

// ── Values that can't be read ────────────────────────────────────────

type Act = fn(&mut Shared);

/// Each field, and the column behind it.
const COLUMNS: [(&str, &str, Act); 10] = [
    ("note", "daily_notes.note", |s| {
        s.row(|r| matches!(r, DiaryRow::NoteEntry));
        s.press(KeyCode::Enter);
    }),
    ("weight", "weight_log.weight", |s| {
        s.row(|r| matches!(r, DiaryRow::WeightEntry));
        s.press(KeyCode::Enter);
    }),
    ("body fat", "body_fat_log.body_fat_pct", |s| {
        s.click_on("BF ")
    }),
    ("sleep", "sleep_log.hours", |s| s.click_on("😴")),
    ("target", "nutrient_targets.rda", |s| {
        s.app
            .open_target_edit_for(INLINE_TARGET_IDS[0], InputMode::Normal);
    }),
    ("limit", "nutrient_targets.ul", |s| {
        s.app
            .open_target_edit_for(INLINE_TARGET_IDS[0], InputMode::Normal);
    }),
    ("target in the profile", "nutrient_targets.rda", |s| {
        s.profile("targets").unwrap();
        s.app.profile_cursor = 6;
        s.press(KeyCode::Enter);
    }),
    ("age", "user_profile.age", |s| profile_field(s, 1)),
    ("height", "user_profile.height_cm", |s| profile_field(s, 2)),
    ("calorie target", "user_profile.calorie_target", |s| {
        profile_field(s, 4);
    }),
];

fn profile_field(s: &mut Shared, cursor: usize) {
    s.app.view = View::Profile;
    s.app.profile_cursor = cursor;
    s.press(KeyCode::Enter);
}

fn quoted(s: &Shared, column: &str) -> Result<String> {
    let table = column.split('.').next().unwrap();
    let sql = format!("SELECT quote({column}) FROM {table}");
    Ok(s.other.conn().query_row(&sql, [], |r| r.get(0))?)
}

/// Make the saved value something no program here can read.
fn spoil(s: &Shared, column: &str) -> Result<()> {
    let (table, name) = column.split_once('.').unwrap();
    let sql = format!("UPDATE {table} SET {name} = CAST('unreadable' AS BLOB)");
    assert_eq!(s.other.conn().execute(&sql, [])?, 1, "{column}");
    Ok(())
}

fn with_values() -> Result<Shared> {
    let mut s = shared()?;
    s.other.save_note(s.day, "Slept badly")?;
    s.other.log_weight(s.day, 80.0, None)?;
    s.other.log_body_fat(s.day, 21.0, None)?;
    s.other.log_sleep(s.day, 7.0)?;
    s.other
        .save_target(INLINE_TARGET_IDS[0], Some(120.0), Some(300.0))?;
    s.other.save_profile(&crate::db::UserProfile {
        age: Some(41),
        height_cm: Some(181.0),
        calorie_target: Some(2100),
        ..Default::default()
    })?;
    s.app.tick();
    Ok(s)
}

#[test]
fn a_value_that_cannot_be_read_is_never_opened_as_an_empty_field() -> Result<()> {
    let mut wrong = vec![];
    for (name, column, open) in COLUMNS {
        let mut s = with_values()?;
        spoil(&s, column)?;
        let before = quoted(&s, column)?;
        open(&mut s);
        let (mode, said) = (s.app.input_mode, s.status());
        // Typing goes nowhere, and Enter has nothing to save.
        s.text("5");
        s.press(KeyCode::Enter);
        let after = quoted(&s, column)?;
        if mode != InputMode::Normal || said != UNREADABLE_DIARY || after != before {
            wrong.push(format!(
                "{name}: opened {mode:?}, says {said:?}, {before} became {after}"
            ));
        }
    }
    check(wrong)
}

/// The other of a nutrient's two values is saved from what is in the diary.
#[test]
fn a_target_that_cannot_be_read_keeps_its_limit() -> Result<()> {
    let mut s = with_values()?;
    let protein = INLINE_TARGET_IDS[0];
    s.app.open_target_edit_for(protein, InputMode::Normal);
    spoil(&s, "nutrient_targets.rda")?;
    s.retype("130");
    s.press(KeyCode::Enter);
    let limit: f64 = s
        .other
        .conn()
        .query_row("SELECT ul FROM nutrient_targets", [], |r| r.get(0))?;
    assert_eq!(limit, 300.0);
    assert_eq!(
        quoted(&s, "nutrient_targets.rda")?,
        "X'756E7265616461626C65'"
    );
    assert_eq!(s.app.input_buffer, "130");
    assert!(s.status().starts_with("Couldn't save"), "{}", s.status());
    Ok(())
}

#[test]
fn a_profile_that_cannot_be_read_is_never_reset() -> Result<()> {
    let changes: [(&str, Act); 6] = [
        ("sex", |s| s.app.toggle_sex()),
        ("mode", |s| s.app.cycle_nutrition_mode(1)),
        ("activity", |s| s.app.cycle_activity_level(1)),
        ("goal preset", |s| s.app.apply_weight_goal_preset(0)),
        ("goal step", |s| s.app.step_weight_goal_preset(1)),
        ("thermic effect", |s| {
            s.app.input_mode = InputMode::Options;
            s.app.options_cursor = App::OPT_TEF;
            s.press(KeyCode::Enter);
        }),
    ];
    let row = |s: &Shared| -> Result<String> {
        Ok(s.other.conn().query_row(
            "SELECT quote(age) || ' ' || height_cm || ' ' || calorie_target
                    || ' ' || protein_pct || ' ' || tef_enabled
             FROM user_profile",
            [],
            |r| r.get(0),
        )?)
    };
    let mut wrong = vec![];
    for (name, change) in changes {
        let mut s = with_values()?;
        let tef = s.app.tef_enabled;
        spoil(&s, "user_profile.age")?;
        let before = row(&s)?;
        change(&mut s);
        let (after, said) = (row(&s)?, s.status());
        if after != before || said != UNREADABLE_DIARY || s.app.tef_enabled != tef {
            wrong.push(format!("{name}: {before} became {after}, says {said:?}"));
        }
    }
    check(wrong)?;

    // The day's foods don't depend on it.
    let mut s = with_values()?;
    let food = s.food("Barley soup")?;
    s.log("Lunch", food, 100.0)?;
    spoil(&s, "user_profile.age")?;
    s.app.tick();
    let screen = s.screen();
    assert!(screen.contains("Barley soup"), "{screen}");
    assert!(screen.contains(UNREADABLE_DIARY), "{screen}");
    Ok(())
}

#[test]
fn water_that_cannot_be_read_is_not_shown_as_none_or_changed() -> Result<()> {
    let mut s = shared()?;
    s.other.log_water(s.day, 1000)?;
    s.app.tick();
    let (.., plus) = s.water_bar();
    let y = ui::water_bar_y(s.size.1);
    assert!(s.screen().contains("1.0L"), "{}", s.screen());
    spoil(&s, "water_log.amount_ml")?;
    s.app.tick();
    let screen = s.screen();
    assert!(!screen.contains("0.0L"), "{screen}");
    assert!(screen.contains(UNREADABLE_DIARY), "{screen}");
    s.click(plus + 1, y);
    assert_eq!(s.status(), UNREADABLE_DIARY);
    let rows: i64 = s
        .other
        .conn()
        .query_row("SELECT COUNT(*) FROM water_log", [], |r| r.get(0))?;
    assert_eq!(rows, 1);
    Ok(())
}

/// A day whose rows can't all be read has no total, and isn't an empty day.
#[test]
fn a_day_that_cannot_be_read_is_not_shown_as_part_of_one() -> Result<()> {
    let mut s = shared()?;
    s.size = (120, 40);
    let food = s.food("Barley soup")?;
    let id = s.log("Lunch", food, 100.0)?;
    let unread = s.log("Lunch", food, 200.0)?;
    let earlier = s.day.pred_opt().unwrap();
    s.other
        .add_diary_entry(earlier, "Lunch", food, 1.0, None, 777.0)?;
    s.app.tick();
    let shown = s.app.daily_totals.calories;
    let spoil = "UPDATE diary_entries SET gram_weight = CAST('unreadable' AS BLOB)";
    s.other
        .conn()
        .execute(&format!("{spoil} WHERE id = ?1"), [unread])?;
    s.app.tick();

    // The day on screen stays as it was last read.
    assert_eq!(s.app.diary_entries.len(), 2);
    assert_eq!(s.app.daily_totals.calories, shown);
    let screen = s.screen();
    assert!(screen.contains(UNREADABLE_DIARY), "{screen}");

    // Another day has nothing to show, and says that instead of zero.
    s.other.conn().execute(spoil, [])?;
    s.app.tick();
    s.press(KeyCode::Left);
    assert_eq!(s.app.selected_date, earlier);
    let screen = s.screen();
    assert!(screen.contains(UNREADABLE_DIARY), "{screen}");
    assert!(!screen.contains("Barley soup"), "{screen}");
    let ([calories, ..], complete) = s.app.summary_labels();
    assert!(!complete);
    assert!(calories.contains('?'), "{calories}");

    // Once it can be read again it is back by itself.
    s.other
        .conn()
        .execute("UPDATE diary_entries SET gram_weight = 100.0", [])?;
    s.press(KeyCode::Right);
    s.app.tick();
    assert!(s.app.diary_entries.iter().any(|e| e.id == id));
    // A popup's failure is known one frame late, so it stays for one.
    s.draw();
    let screen = s.screen();
    assert!(!screen.contains(UNREADABLE_DIARY), "{screen}");
    Ok(())
}

#[test]
fn a_calendar_that_cannot_be_read_does_not_show_empty_days() -> Result<()> {
    let mut s = shared()?;
    let march = |day| NaiveDate::from_ymd_opt(2026, 3, day).unwrap();
    s.app.selected_date = march(2);
    s.app.refresh_diary();
    let food = s.food("Soup")?;
    let id = s
        .other
        .add_diary_entry(march(14), "Lunch", food, 1.0, None, 50.0)?;
    s.app.tick();
    s.click_on("Monday");
    assert_eq!(s.app.input_mode, InputMode::CalendarPicker);
    assert!(s.screen().contains(" 26 27 28 "), "{}", s.screen());
    // Still sorts into this month, and is no date.
    s.other.conn().execute(
        "UPDATE diary_entries SET date='2026-03-1x' WHERE id=?1",
        [id],
    )?;
    let screen = s.screen();
    assert!(!screen.contains(" 26 27 28 "), "{screen}");
    assert!(screen.contains("Couldn't read"), "{screen}");
    // Another month is fine.
    s.app.calendar_view_date = NaiveDate::from_ymd_opt(2026, 4, 2).unwrap();
    assert!(s.screen().contains(" 28 29 30"), "{}", s.screen());
    Ok(())
}

/// The foods behind an amount, in the sidebar and in the nutrient list.
#[test]
fn foods_that_cannot_be_read_are_not_shown_as_no_foods() -> Result<()> {
    let mut s = shared()?;
    s.size = (120, 40);
    let food = s.food("Barley soup")?;
    s.log("Lunch", food, 100.0)?;
    s.app.tick();
    for view in [View::Diary, View::Dashboard] {
        s.app.view = view;
        s.draw();
        let height = s.size.1;
        let places: Vec<(u16, u16)> = (3..height - 2)
            .flat_map(|y| (0..s.size.0).step_by(4).map(move |x| (x, y)))
            .collect();
        let hovered = |s: &mut Shared| {
            places.iter().find(|(x, y)| {
                s.mouse(MouseEventKind::Moved, *x, *y);
                s.app.hover_nutrient.is_some()
            })
        };
        let &(x, y) = hovered(&mut s).unwrap();
        s.mouse(MouseEventKind::Moved, 0, 0);
        assert!(s.app.hover_nutrient.is_none());
        let rename = "ALTER TABLE food_nutrients RENAME COLUMN";
        let change = |s: &Shared, names: &str| -> Result<()> {
            Ok(s.other.conn().execute_batch(&format!("{rename} {names}"))?)
        };
        change(&s, "amount TO elsewhere")?;
        s.mouse(MouseEventKind::Moved, x, y);
        assert!(s.app.hover_nutrient.is_none());
        assert_eq!(s.status(), UNREADABLE_DIARY);
        change(&s, "elsewhere TO amount")?;
        s.mouse(MouseEventKind::Moved, x, y);
        assert!(s.app.hover_nutrient.is_some());
        s.app.status_msg = None;
    }
    Ok(())
}
