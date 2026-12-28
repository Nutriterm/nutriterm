use chrono::Duration;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use nutriterm::app::{App, InputMode, View};
use nutriterm::config::Config;
use nutriterm::db::{Database, UserProfile};
use nutriterm::nutrition::{
    CARBOHYDRATE, ENERGY_KCAL, FIBER, PROTEIN, SODIUM, TOTAL_FAT, WATER_METRIC_ID,
};
use nutriterm::ui;
use ratatui::{backend::TestBackend, Terminal};
use std::process::Command;

fn app(db: Database) -> App {
    let mut app = App::new(Config::default(), db);
    app.input_mode = InputMode::Normal;
    app.chart_metrics = [
        ENERGY_KCAL,
        PROTEIN,
        CARBOHYDRATE,
        TOTAL_FAT,
        FIBER,
        WATER_METRIC_ID,
    ];
    app
}

fn key(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn replace_input(app: &mut App, text: &str) {
    for _ in 0..app.input_buffer.len() {
        key(app, KeyCode::Backspace);
    }
    for c in text.chars() {
        key(app, KeyCode::Char(c));
    }
}

fn display(app: &mut App, view: View, width: u16, height: u16) -> String {
    app.view = view;
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| ui::render(f, app)).unwrap();
    let buf = terminal.backend().buffer();
    let mut result = String::new();
    for y in 0..height {
        for x in 0..width {
            result.push_str(buf[(x, y)].symbol());
        }
        result.push('\n');
    }
    result
}

fn profile() -> UserProfile {
    UserProfile {
        sex: Some("male".into()),
        age: Some(30),
        height_cm: Some(180.0),
        activity_level: Some("custom".into()),
        calorie_target: Some(2000),
        nutrition_mode: "targets".into(),
        protein_pct: 30,
        carbs_pct: 45,
        fat_pct: 25,
        ..Default::default()
    }
}

#[test]
fn macro_goals_match_the_active_mode_across_views() {
    let mut app = app(Database::open_in_memory().unwrap());
    let mut profile = profile();
    let date = app.selected_date;
    app.db.save_profile(&profile).unwrap();
    app.db.log_weight(date, 80.0, None).unwrap();
    for (id, grams) in [(PROTEIN, 50.), (CARBOHYDRATE, 100.), (TOTAL_FAT, 25.)] {
        assert!(app.db.set_custom_target(id, Some(grams), None));
    }
    let food = app
        .db
        .create_custom_food("Lunch", 1000., 50., 100., 25.)
        .unwrap();
    app.db
        .add_diary_entry(date, "Lunch", food, 1., None, 100.)
        .unwrap();
    app.refresh_diary();

    for view in [View::Diary, View::Dashboard] {
        let screen = display(&mut app, view, 164, 56);
        for amount in ["50.0g", "100.0g", "25.0g"] {
            assert!(screen
                .lines()
                .any(|line| line.contains(amount) && line.contains("100%")));
        }
    }
    let trends = display(&mut app, View::Trends, 164, 56);
    for goal in ["Target 50", "Target 100", "Target 25"] {
        assert!(trends.contains(goal));
    }

    // Stored custom goals should not mask a split or an age/sex reference.
    profile.nutrition_mode = "macros".into();
    app.db.save_profile(&profile).unwrap();
    assert!(display(&mut app, View::Profile, 164, 56).contains("150g"));
    for view in [View::Diary, View::Dashboard] {
        let screen = display(&mut app, view, 164, 56);
        assert!(screen
            .lines()
            .any(|line| line.contains("50.0g") && line.contains("33%")));
    }
    assert!(display(&mut app, View::Trends, 164, 56).contains("Target 150"));
    profile.nutrition_mode = "recommended".into();
    app.db.save_profile(&profile).unwrap();
    assert_eq!(
        app.cached_targets()
            .goal(PROTEIN, &profile, Some(2000.))
            .unwrap()
            .rda,
        Some(56.)
    );
    assert!(display(&mut app, View::Diary, 164, 56).contains("89%"));
    assert!(display(&mut app, View::Trends, 164, 56).contains("RDA 56"));
}

#[test]
fn automatic_budget_tracks_the_selected_day_on_diary_and_trends() {
    let mut app = app(Database::open_in_memory().unwrap());
    let today = app.selected_date;
    let yesterday = today - Duration::days(1);
    let mut p = profile();
    p.calorie_target = Some(3300);
    app.db.save_profile(&p).unwrap();
    app.cycle_activity_level(1);
    app.db.log_weight(yesterday, 70.0, None).unwrap();
    app.db.log_weight(today, 80.0, None).unwrap();
    app.db.add_activity(yesterday, "Walk", 100, true).unwrap();
    app.db
        .add_activity(yesterday, "Excluded", 200, false)
        .unwrap();
    let food = app
        .db
        .create_custom_food("Snack", 100., 10., 15., 0.)
        .unwrap();
    for date in [today, yesterday] {
        app.db
            .add_diary_entry(date, "Lunch", food, 1., None, 100.)
            .unwrap();
    }
    app.selected_date = yesterday;
    app.refresh_diary();
    assert!(display(&mut app, View::Diary, 164, 56).contains("2116 kcal"));
    assert!(display(&mut app, View::Profile, 164, 56).contains("2116 kcal/day"));
    assert!(display(&mut app, View::Trends, 164, 56).contains("Target 2,136"));
    key(&mut app, KeyCode::Left);
    assert!(display(&mut app, View::Trends, 164, 56).contains("Target 2,116"));
}

#[test]
fn target_editor_preserves_precision_rejects_invalid_edits_and_filters_sodium() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_path_buf();
    let mut app = app(Database::open(Some(&path)).unwrap());
    assert!(app.db.set_custom_target(FIBER, Some(12.34), Some(50.)));
    app.open_target_edit_for(FIBER, InputMode::NutrientTargets);
    assert_eq!(app.input_buffer, "12.34");
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Char('.'));
    for code in [KeyCode::Enter, KeyCode::Tab, KeyCode::Down] {
        key(&mut app, code);
        assert_eq!(app.input_mode, InputMode::NutrientTargetEdit);
        assert_eq!(app.target_edit_field, 0);
        assert_eq!(
            app.db.get_custom_target(FIBER),
            Some((Some(12.34), Some(50.)))
        );
    }
    replace_input(&mut app, "12.56");
    key(&mut app, KeyCode::Enter);
    assert!(app.status_msg.as_deref().unwrap().contains("12.56 g"));
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Tab);
    replace_input(&mut app, "");
    key(&mut app, KeyCode::Enter);
    for c in "sodium".chars() {
        key(&mut app, KeyCode::Char(c));
    }
    assert_eq!(app.target_filter, "sodium");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.target_edit_nid, SODIUM);
    drop(app);
    let db = Database::open(Some(&path)).unwrap();
    assert_eq!(db.get_custom_target(FIBER), Some((Some(12.56), None)));
}

#[test]
fn water_editor_individual_and_bulk_reset_use_the_diary_setting() {
    let mut app = app(Database::open_in_memory().unwrap());
    for reset in ['d', 'D'] {
        app.open_target_edit_for(WATER_METRIC_ID, InputMode::NutrientTargets);
        replace_input(&mut app, "3200");
        key(&mut app, KeyCode::Tab);
        assert_eq!(app.target_edit_field, 0);
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.water_target_ml(), 3200);
        assert!(display(&mut app, View::Diary, 164, 56).contains("3200 ml"));
        key(&mut app, KeyCode::Char(reset));
        assert!(app.target_confirm_revert.is_some());
        key(&mut app, KeyCode::Enter);
        assert_eq!(app.water_target_ml(), 2500);
        assert!(!app.cached_targets().is_custom(WATER_METRIC_ID));
    }
}

#[test]
fn scrolling_past_last_nutrient_stays_on_content() {
    let mut app = app(Database::open_in_memory().unwrap());
    app.view = View::Dashboard;
    for _ in 0..90 {
        key(&mut app, KeyCode::Down);
    }
    let limit = app.dashboard_scroll;
    key(&mut app, KeyCode::Down);
    assert_eq!(app.dashboard_scroll, limit);
    for (width, height) in [(72, 20), (132, 24), (164, 56)] {
        let screen = display(&mut app, View::Dashboard, width, height);
        assert!(screen.contains('—'));
    }
}

#[test]
fn cli_patch_keeps_other_field_and_sets_a_live_calorie_budget() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_path_buf();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_nutriterm"))
            .env("NUTRITERM_DATA_DIR", &path)
            .env("HOME", &path)
            .env("USERPROFILE", &path) // The same for Windows.
            .env("XDG_CONFIG_HOME", &path)
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    run(&["targets", "set", "1093", "--rda", "1200"]);
    run(&["targets", "set", "1093", "--ul", "2200"]);
    let updated = run(&["targets", "set", "1093", "--rda", "1550"]);
    assert_eq!(updated["ul"], 2200.);
    run(&["targets", "set", "-2", "--rda", "3200"]);
    run(&["settings", "set", "old", "123"]);
    run(&["settings", "delete", "old"]);
    assert!(run(&["settings", "list"])["settings"].get("old").is_none());
    run(&["profile", "set", "--activity", "light"]);
    run(&[
        "profile",
        "set",
        "--calorie-target",
        "2100",
        "--weight-goal",
        "-0.25",
        "--additional-activity-kcal",
        "-75",
    ]);
    let db = Database::open(Some(&path)).unwrap();
    assert_eq!(
        db.get_custom_target(SODIUM),
        Some((Some(1550.), Some(2200.)))
    );
    let app = app(db);
    assert_eq!(app.water_target_ml(), 3200);
    let p = app.db.get_profile().unwrap();
    assert_eq!(p.activity_level.as_deref(), Some("custom"));
    assert_eq!(p.weight_goal_kg_per_week, Some(-0.25));
    assert_eq!(p.additional_activity_kcal, Some(-75.));
    let budget = app.budget_on(app.selected_date, &p).unwrap();
    assert_eq!(
        budget,
        2025. + nutriterm::nutrition::kcal_delta_per_day(-0.25)
    );
    run(&["targets", "reset", "--all"]);
    assert_eq!(app.water_target_ml(), 2500);
}

#[test]
fn conflicting_calorie_flags_leave_profile_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_path_buf();
    let db = Database::open(Some(&path)).unwrap();
    db.save_profile(&profile()).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nutriterm"))
        .env("NUTRITERM_DATA_DIR", &path)
        .env("HOME", &path)
        .env("USERPROFILE", &path)
        .env("XDG_CONFIG_HOME", &path)
        .args([
            "profile",
            "set",
            "--calorie-target",
            "1800",
            "--activity",
            "moderate",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--activity custom"));
    let saved = db.get_profile().unwrap();
    assert_eq!(saved.calorie_target, Some(2000));
    assert_eq!(saved.activity_level.as_deref(), Some("custom"));
}
