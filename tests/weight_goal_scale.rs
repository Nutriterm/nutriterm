use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use nutriterm::app::{App, InputMode, View};
use nutriterm::config::Config;
use nutriterm::db::Database;
use ratatui::{backend::TestBackend, Terminal};

fn key(app: &mut App, key: KeyCode) {
    app.handle_key(KeyEvent::new(key, KeyModifiers::NONE));
}

fn goal_screen() -> App {
    let mut app = App::new(Config::default(), Database::open_in_memory().unwrap());
    assert_eq!(app.input_mode, InputMode::FirstRunStorage);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.input_mode, InputMode::FirstRunDisclaimer);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.input_mode, InputMode::Normal);
    assert_eq!(app.view, View::Diary);
    key(&mut app, KeyCode::Char('4'));
    assert_eq!(app.view, View::Profile);
    for _ in 0..10 {
        key(&mut app, KeyCode::Down);
    }
    assert_eq!(app.profile_cursor, 10);
    app
}

fn screen(app: &App, w: u16, h: u16) -> Vec<String> {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|frame| nutriterm::ui::render(frame, app))
        .unwrap();
    let buf = term.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect())
        .collect()
}

fn click(app: &mut App, column: u16, row: u16) {
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    });
}

#[test]
fn weight_goal_scale_matches_rendered_clicks_after_resize_and_scroll() {
    let mut app = goal_screen();
    for mode in ["recommended", "targets", "macros"] {
        let mut profile = app.db.get_profile().unwrap_or_default();
        profile.nutrition_mode = mode.into();
        app.db.save_profile(&profile).unwrap();
        for (w, h) in [
            (212, 48),
            (144, 34),
            (126, 32),
            (80, 24),
            (81, 24),
            (60, 16),
        ] {
            app.apply_weight_goal_preset(4);
            let lines = screen(&app, w, h);
            let y = lines.iter().position(|s| s.contains('◆')).unwrap();
            let header = lines
                .iter()
                .position(|s| s.contains("WEIGHT GOAL"))
                .unwrap();
            assert!(lines[header + 1].contains("◀ 0.00 kg/wk ▶"));
            assert!(lines[header + 1..y].join("").contains("Maintain"));
            assert!(lines[y + 1].contains("-1.00"));
            assert!(lines[y + 1].contains("+1.00"));
            assert_eq!(lines[y + 1].contains("-0.75"), w != 80 && w != 81);
            let ticks: Vec<_> = lines[y]
                .chars()
                .enumerate()
                .filter(|(_, c)| "├┼◆┤".contains(*c))
                .collect();
            assert_eq!(ticks.len(), 9);
            assert_eq!(ticks[4].1, '◆');
            let first = ticks[0].0;
            let panel = lines[y + 1].chars().skip(1).position(|c| c == '│').unwrap() + 2;
            assert_eq!(first, 5);
            assert_eq!(ticks[8].0, panel - 6);
            assert_eq!(ticks[4].0, panel / 2);
            let left: String = lines[y + 1].chars().skip(first - 2).take(5).collect();
            assert_eq!(left, "-1.00");
            for (i, &(x, _)) in ticks.iter().enumerate() {
                click(&mut app, x as u16, y as u16);
                let saved = app.db.get_profile().unwrap().weight_goal_kg_per_week;
                assert_eq!(saved.unwrap_or(0.0), (i as f64 - 4.0) * 0.25);
            }
            click(&mut app, ticks[4].0 as u16, y as u16 + 1);
            assert_eq!(app.db.get_profile().unwrap().weight_goal_kg_per_week, None);
            let mode_row = lines.iter().position(|s| s.contains("Mode  ◀"));
            if let Some(r) = mode_row {
                click(&mut app, 3, r as u16);
                assert_eq!(app.profile_cursor, 5);
                app.profile_cursor = 10;
            }
        }
    }
}

#[test]
fn weight_goal_scale_tracks_arrows_custom_entry_and_unit_menu() {
    let mut app = goal_screen();
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Left);
    let wide = screen(&app, 126, 40).join("\n");
    assert!(wide.contains("-0.50 kg/wk"));
    assert!(wide.contains("◀ -0.50 kg/wk ▶  Lose (-550 kcal/day)"));
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Enter);
    let edit = screen(&app, 80, 24).join("\n");
    assert!(edit.contains("lb/wk"));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Enter);
    assert!(!app.weight_unit_kg);
    let custom = screen(&app, 80, 24).join("\n");
    assert!(custom.contains("Custom"));
    assert!(custom.contains("-1.10 lb/wk"));
    assert!(!custom.contains('◆'));
    key(&mut app, KeyCode::Right);
    let narrow = screen(&app, 80, 24).join("\n");
    assert!(narrow.contains("-1.00 lb/wk"));
    assert!(narrow.contains("-499 kcal/day"));
    assert!(narrow.contains('◆'));
}

#[test]
fn weight_goal_scale_shares_activity_style_and_stays_visible_on_blur() {
    let mut app = goal_screen();
    let mut profile = app.db.get_profile().unwrap_or_default();
    profile.nutrition_mode = "recommended".into();
    app.db.save_profile(&profile).unwrap();
    let mut term = Terminal::new(TestBackend::new(212, 46)).unwrap();
    let mut draw = |app: &App| {
        term.draw(|frame| nutriterm::ui::render(frame, app))
            .unwrap();
        term.backend().buffer().clone()
    };
    let rate = draw(&app);
    let rows = screen(&app, 212, 46);
    let row = |needle: &str| rows.iter().position(|s| s.contains(needle)).unwrap() as u16;
    let activity_y = row("Activity ");
    let rate_y = row("▸ Rate");
    let track_y = row("◆");
    let col = |y: u16, ch| rows[y as usize].chars().position(|c| c == ch).unwrap() as u16;
    let left = col(rate_y, '◀');
    assert_eq!(left, col(activity_y, '◀'));
    assert_eq!(
        rate[(3, rate_y - 1)].style(),
        rate[(3, activity_y - 1)].style()
    );
    assert_eq!(rate[(left + 7, rate_y)].fg, app.theme.fg_dim);
    assert_eq!(rate[(5, track_y + 1)].fg, app.theme.fg_dim);
    assert_eq!(rate[(53, track_y + 1)].bg, app.theme.bg);
    assert_eq!(col(track_y, '┤'), 100);
    app.profile_cursor = 3;
    let activity = draw(&app);
    for x in [1, 3, left, left + 2] {
        assert_eq!(rate[(x, rate_y)].style(), activity[(x, activity_y)].style());
    }
    assert_eq!(track_y, rate_y + 2);
    assert_eq!(activity[(5, track_y)].symbol(), "├");
    assert_eq!(activity[(53, track_y)].symbol(), "◆");
    click(&mut app, 5, track_y - 1);
    assert_eq!(app.profile_cursor, 3);
    assert_eq!(app.db.get_profile().unwrap().weight_goal_kg_per_week, None);
    click(&mut app, left, rate_y);
    assert_eq!(app.profile_cursor, 10);
    let updated = screen(&app, 212, 46);
    assert!(updated[rate_y as usize].contains("-0.25 kg/wk"));
    assert!(updated[track_y as usize].contains('◆'));
    let right = updated[rate_y as usize]
        .chars()
        .position(|c| c == '▶')
        .unwrap();
    click(&mut app, right as u16, rate_y);
    assert_eq!(app.db.get_profile().unwrap().weight_goal_kg_per_week, None);
}

#[test]
fn rate_arrows_include_one_cell_on_each_side_and_keep_the_value_editable() {
    let mut app = goal_screen();
    for (w, h) in [(212, 46), (80, 16)] {
        for _ in 0..2 {
            for (kg, metric) in [
                (None, true),
                (Some(-0.35), true),
                (Some(0.68), false), // +1.499 lb/wk, one cell wider
            ] {
                app.weight_unit_kg = metric;
                let mut profile = app.db.get_profile().unwrap();
                profile.weight_goal_kg_per_week = kg;
                app.db.save_profile(&profile).unwrap();
                let rows = screen(&app, w, h);
                let y = rows.iter().position(|s| s.contains("▸ Rate")).unwrap();
                let x = |ch| rows[y].chars().position(|c| c == ch).unwrap() as u16;
                let (left, right) = (x('◀'), x('▶'));
                for col in [left - 2, right + 2] {
                    click(&mut app, col, y as u16);
                    assert_eq!(app.input_mode, InputMode::Normal);
                    assert_eq!(goal(&app), kg);
                }
                for col in left + 2..right - 1 {
                    click(&mut app, col, y as u16);
                    assert_eq!(app.input_mode, InputMode::EditProfile, "column {col}");
                    assert_eq!(goal(&app), kg);
                    key(&mut app, KeyCode::Esc);
                }
                for col in [left - 1, left, left + 1, right - 1, right, right + 1] {
                    app.db.save_profile(&profile).unwrap();
                    click(&mut app, col, y as u16);
                    assert_eq!(app.input_mode, InputMode::Normal);
                    let new = goal(&app).unwrap_or_default();
                    let old = kg.unwrap_or_default();
                    assert!(if col <= left + 1 {
                        new < old
                    } else {
                        new > old
                    });
                }
            }
            toggle(&mut app);
        }
    }
}

#[test]
fn short_profiles_scroll_above_the_scale_and_keep_clicks_aligned() {
    let mut app = goal_screen();
    for (w, h) in [(60, 16), (80, 16), (81, 24), (126, 24)] {
        for mode in ["recommended", "macros", "targets"] {
            let mut profile = app.db.get_profile().unwrap();
            profile.nutrition_mode = mode.into();
            profile.weight_goal_kg_per_week = None;
            app.db.save_profile(&profile).unwrap();
            app.profile_cursor = 0;
            let mut track = None;
            loop {
                let rows = screen(&app, w, h);
                let y = rows.iter().position(|s| s.contains('◆')).unwrap();
                assert_eq!(*track.get_or_insert(y), y);
                assert!(rows[y - 1].split('│').nth(1).unwrap().trim().is_empty());
                assert!(rows[y + 1].contains("-1.00") && rows[y + 1].contains("+1.00"));
                let field = rows
                    .iter()
                    .position(|s| s.starts_with("│▸ "))
                    .unwrap_or_else(|| {
                        panic!(
                            "{w}x{h} {mode} cursor {}\n{}",
                            app.profile_cursor,
                            rows.join("\n")
                        )
                    });
                let cursor = app.profile_cursor;
                click(&mut app, 3, field as u16);
                assert_eq!(app.profile_cursor, cursor);
                // It was chosen, so a value that is typed is open now.
                if app.input_mode == InputMode::EditProfile {
                    key(&mut app, KeyCode::Esc);
                }
                assert_eq!(app.input_mode, InputMode::Normal);
                if cursor == 10 {
                    break;
                }
                key(&mut app, KeyCode::Down);
                assert_ne!(cursor, app.profile_cursor);
            }
            app.profile_cursor = 1;
            let rows = screen(&app, w, h);
            let y = rows.iter().position(|s| s.contains("0.00 kg/wk")).unwrap();
            click(&mut app, 23, y as u16);
            assert_eq!(app.input_mode, InputMode::EditProfile);
            for ch in "-0.35".chars() {
                key(&mut app, KeyCode::Char(ch));
            }
            key(&mut app, KeyCode::Enter);
            assert_eq!(goal(&app), Some(-0.35));
            app.profile_cursor = 0;
            let rows = screen(&app, w, h);
            let y = rows.iter().position(|s| s.contains('◇')).unwrap();
            click(&mut app, 5, y as u16);
            assert_eq!(goal(&app), Some(-1.0));
        }
    }
}

fn edit(app: &mut App, text: &str) {
    key(app, KeyCode::Enter);
    assert_eq!(app.input_mode, InputMode::EditProfile);
    for ch in text.chars() {
        key(app, KeyCode::Char(ch));
    }
    key(app, KeyCode::Enter);
}

fn goal(app: &App) -> Option<f64> {
    app.db.get_profile().unwrap().weight_goal_kg_per_week
}

fn toggle(app: &mut App) {
    key(app, KeyCode::Char('v'));
}

fn change_unit(app: &mut App, to: KeyCode) {
    for k in [
        KeyCode::Tab,
        KeyCode::Enter,
        to,
        KeyCode::Enter,
        KeyCode::Tab,
    ] {
        key(app, k);
    }
}

#[test]
fn both_views_share_a_custom_rate_and_clicks_follow_the_rendered_rows() {
    let mut app = goal_screen();
    key(&mut app, KeyCode::Right);
    edit(&mut app, "−0,35");
    assert_eq!(goal(&app), Some(-0.35));
    let rows = screen(&app, 212, 46);
    let y = rows.iter().position(|s| s.contains('◇')).unwrap();
    let col = rows[y].chars().position(|ch| ch == '◇').unwrap();
    assert!(col > 29 && col < 41);
    click(&mut app, col as u16, y as u16);
    assert_eq!(app.input_mode, InputMode::EditProfile);
    key(&mut app, KeyCode::Esc);
    toggle(&mut app);
    for (w, h) in [(212, 46), (80, 24), (60, 16), (81, 16)] {
        let rows = screen(&app, w, h);
        assert!(rows.iter().any(|s| s.contains("Δ kcal/day")));
        assert!(rows.iter().any(|s| s.contains("▸ Rate")));
        let y = rows.iter().position(|s| s.contains("◆ Custom")).unwrap();
        assert!(rows[y].contains("-0.35") && rows[y].contains("-385"));
        assert!(rows[y - 1].contains("-0.50") && rows[y - 1].contains("-550"));
        assert!(rows[y + 1].contains("-0.25") && rows[y + 1].contains("-275"));
        click(&mut app, 4, y as u16);
        assert_eq!(app.input_mode, InputMode::EditProfile);
        key(&mut app, KeyCode::Esc);
        click(&mut app, 18, y as u16 + 1);
        assert_eq!(goal(&app), Some(-0.25));
        edit(&mut app, "-.35");
    }
    key(&mut app, KeyCode::Left);
    assert_eq!(goal(&app), Some(-0.5));
    edit(&mut app, "-.35");
    key(&mut app, KeyCode::Right);
    assert_eq!(goal(&app), Some(-0.25));
    toggle(&mut app);
    assert!(screen(&app, 80, 24).join("").contains("◀ -0.25 kg/wk ▶"));
}

#[test]
fn budget_table_clicks_and_edges_work_after_resize() {
    let mut app = goal_screen();
    toggle(&mut app);
    for (w, h) in [(80, 24), (112, 30), (212, 46)] {
        let rows = screen(&app, w, h);
        let header = rows.iter().position(|s| s.contains("Δ kcal/day")).unwrap();
        for i in 0..9 {
            let rate = (i as f64 - 4.0) * 0.25;
            click(&mut app, 6, (header + 1 + i) as u16);
            assert_eq!(goal(&app).unwrap_or_default(), rate);
        }
    }
    for (s, direction, expected, delta) in [
        ("-2.00", KeyCode::Left, -2.0, "-2200"),
        ("+1.65", KeyCode::Right, 1.65, "+1815"),
    ] {
        edit(&mut app, s);
        key(&mut app, direction);
        assert_eq!(goal(&app), Some(expected));
        let rows = screen(&app, 80, 16);
        assert!(rows
            .iter()
            .any(|s| s.contains("◆ Custom") && s.contains(delta)));
        toggle(&mut app);
        let rows = screen(&app, 80, 16).join("");
        assert!(rows.contains(if expected < 0.0 { "◀├" } else { "┤▶" }));
        key(
            &mut app,
            if expected < 0.0 {
                KeyCode::Right
            } else {
                KeyCode::Left
            },
        );
        assert_eq!(goal(&app), Some(expected.signum()));
        toggle(&mut app);
    }
    key(&mut app, KeyCode::Up);
    assert!(screen(&app, 212, 46).join("").contains("Δ kcal/day"));
    key(&mut app, KeyCode::Down);
    assert!(screen(&app, 80, 16).join("").contains("Δ kcal/day"));
}

#[test]
fn both_views_apply_the_goal_once_to_the_selected_days_budget() {
    let mut app = goal_screen();
    let mut profile = app.db.get_profile().unwrap();
    profile.activity_level = Some("custom".into());
    profile.calorie_target = Some(2100);
    profile.additional_activity_kcal = Some(-75.0);
    app.db.save_profile(&profile).unwrap();
    edit(&mut app, "-0.25");
    for _ in 0..2 {
        let rows = screen(&app, 160, 40).join("\n");
        assert!(rows.contains("Daily Budget   1750 kcal/day"));
        assert!(rows.contains("-275"));
        toggle(&mut app);
    }

    let day = app.selected_date;
    app.db.log_weight(day, 70.0, None).unwrap();
    app.db
        .log_weight(day.succ_opt().unwrap(), 80.0, None)
        .unwrap();
    let mut profile = app.db.get_profile().unwrap();
    profile.calorie_target = None;
    profile.sex = Some("male".into());
    profile.age = Some(30);
    profile.height_cm = Some(180.0);
    app.db.save_profile(&profile).unwrap();
    let bmr = nutriterm::nutrition::bmr_mifflin("male", 70.0, 180.0, 30);
    for _ in 0..2 {
        let rows = screen(&app, 160, 40).join("\n");
        assert!(rows.contains(&format!("Daily Budget   {:.0} kcal/day", bmr - 350.0)));
        toggle(&mut app);
    }
}

#[test]
fn invalid_drafts_never_save_and_can_be_corrected_or_cancelled() {
    let mut app = goal_screen();
    edit(&mut app, "+0.37");
    for _ in 0..2 {
        for bad in [
            "-",
            "+",
            ".",
            "NaN",
            "inf",
            "-1e2",
            "--1",
            " ",
            "0.123",
            "12.00",
            "-2.01",
            "0.2.1",
            "9999999999999",
        ] {
            edit(&mut app, bad);
            assert_eq!(app.input_mode, InputMode::EditProfile, "{bad}");
            assert_eq!(goal(&app), Some(0.37));
            let view = screen(&app, 80, 16).join("");
            assert!(
                view.contains("Enter a rate")
                    || view.contains("Enter -2.00")
                    || view.contains("decimal places")
                    || view.contains("Rate too long")
            );
            key(&mut app, KeyCode::Tab);
            assert!(!app.profile_unit_focus);
            key(&mut app, KeyCode::Esc);
            assert_eq!(goal(&app), Some(0.37));
        }
        toggle(&mut app);
    }
    edit(&mut app, "-.345");
    key(&mut app, KeyCode::Backspace);
    key(&mut app, KeyCode::Enter);
    assert_eq!(goal(&app), Some(-0.34));
    edit(&mut app, "-0");
    assert_eq!(goal(&app), None);
    edit(&mut app, ".26");
    key(&mut app, KeyCode::Enter);
    key(&mut app, KeyCode::Delete);
    key(&mut app, KeyCode::Enter);
    assert_eq!(goal(&app), None);
}

#[test]
fn editing_only_the_rate_keeps_the_configured_unit_as_the_default() {
    let mut app = goal_screen();
    edit(&mut app, "-0.35");
    assert_eq!(app.db.get_setting("weight_unit_kg"), None);
    let mut config = Config::default();
    config.display.units = "imperial".into();
    let reopened = App::new(config, app.db);
    assert!(!reopened.weight_unit_kg);
    assert_eq!(goal(&reopened), Some(-0.35));
}

#[test]
fn escape_returns_from_a_chart_even_on_a_custom_target_row() {
    let mut app = goal_screen();
    let mut profile = app.db.get_profile().unwrap();
    profile.nutrition_mode = "targets".into();
    app.db.save_profile(&profile).unwrap();
    app.profile_cursor = 6;
    app.profile_chart_focus = Some(0);
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.profile_chart_focus, None);
    assert_eq!(app.profile_cursor, 6);
}

#[test]
fn saving_or_cancelling_unit_conversion_preserves_the_exact_goal() {
    let mut app = goal_screen();
    edit(&mut app, "-0.35");
    toggle(&mut app);
    for finish in [KeyCode::Esc, KeyCode::Enter] {
        key(&mut app, KeyCode::Enter);
        change_unit(&mut app, KeyCode::Down);
        assert_eq!(app.input_buffer, "-0.77");
        assert!(app.db.get_setting_bool("weight_unit_kg", true));
        key(&mut app, finish);
        assert_eq!(app.weight_unit_kg, finish == KeyCode::Esc);
        assert_eq!(
            app.db.get_setting_bool("weight_unit_kg", true),
            app.weight_unit_kg
        );
        assert_eq!(goal(&app), Some(-0.35));
    }
    assert!(screen(&app, 80, 24)
        .iter()
        .any(|s| s.contains("◆ Custom") && s.contains("-385")));
    edit(&mut app, "+4.42");
    assert_eq!(app.input_mode, InputMode::EditProfile);
    key(&mut app, KeyCode::Esc);
    edit(&mut app, "4.41");
    assert_eq!(goal(&app), Some(2.0));
    key(&mut app, KeyCode::Enter);
    change_unit(&mut app, KeyCode::Up);
    app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(!app.weight_unit_kg);
    assert_eq!(app.input_mode, InputMode::Normal);
}

#[test]
fn rounded_conversions_stay_distinct_from_the_nearest_preset() {
    let mut app = goal_screen();
    edit(&mut app, "-0.68");
    key(&mut app, KeyCode::Enter);
    change_unit(&mut app, KeyCode::Down);
    assert_eq!(app.input_buffer, "-1.499");
    key(&mut app, KeyCode::Enter);
    toggle(&mut app);
    let rows = screen(&app, 80, 24);
    let i = rows.iter().position(|s| s.contains("◆ Custom")).unwrap();
    assert!(rows[i].contains("-1.499"));
    assert!(rows[i - 1].contains("-1.50"));
    assert_eq!(goal(&app), Some(-0.68));
    key(&mut app, KeyCode::Left);
    assert!(screen(&app, 80, 16)
        .iter()
        .any(|s| s.contains("◆ Lose") && s.contains("-1.50")));
}

#[test]
fn failed_unit_save_rolls_back_and_chart_escape_restores_the_rate_control() {
    let mut app = goal_screen();
    key(&mut app, KeyCode::Char('5'));
    toggle(&mut app);
    key(&mut app, KeyCode::Esc);
    let restored = screen(&app, 144, 34).join("");
    assert!(restored.contains("◆") && restored.contains("v:budget table"));
    key(&mut app, KeyCode::Enter);
    change_unit(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char('1'));
    app.db.conn().execute_batch("CREATE TRIGGER reject_unit BEFORE INSERT ON app_settings WHEN NEW.key = 'weight_unit_kg' BEGIN SELECT RAISE(ABORT, 'test'); END;").unwrap();
    key(&mut app, KeyCode::Enter);
    assert!(app.write_failed);
    assert_eq!(app.input_mode, InputMode::EditProfile);
    assert_eq!(goal(&app), None);
    assert!(screen(&app, 80, 24).join("").contains("Save failed"));
    key(&mut app, KeyCode::Esc);
    assert!(app.weight_unit_kg);
}
