//! The update screen opened from Options. The full address stays on
//! one line so a terminal can select it when no browser is available.
use super::popup::{bold, on_off, page, Body, Scroll};
use super::*;
use crate::app::updates::{Method, Outcome, Status, RELEASES_URL};
use crossterm::event::KeyCode;

pub(super) fn render(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let updates = &app.updates;
    let mut body = Body::new(t, area, 66);
    match &updates.status {
        Status::Idle => body.text("Check for a newer stable release.", bold(t.fg)),
        Status::Checking => body.marked("◌", "Checking GitHub…", bold(t.accent)),
        Status::Complete(release) if release.newer => {
            body.marked("↑", "Update available", t.good);
        }
        Status::Complete(_) => body.marked("✓", "You are up to date.", t.good),
        Status::Failed => body.marked("!", "Unable to reach GitHub.", t.danger),
        Status::Installing(version) => {
            body.marked("◌", &format!("Installing {version}…"), bold(t.accent));
        }
        Status::Installed(version) => {
            let text = format!("{version} installed. Reopen to start using it.");
            body.marked("✓", &text, t.good);
        }
        Status::InstallFailed(version) => {
            body.marked("!", &format!("Could not install {version}."), t.danger);
        }
    }
    body.blank();
    let label = |text| Span::styled(text, t.fg);
    let running = Span::styled(env!("CARGO_PKG_VERSION"), bold(t.fg));
    body.pair(label("Running version"), running);
    let (latest, newer) = match &updates.status {
        Status::Idle | Status::Checking | Status::Failed => (None, false),
        Status::Complete(release) => (Some(&release.version), release.newer),
        Status::Installing(version)
        | Status::Installed(version)
        | Status::InstallFailed(version) => (Some(version), true),
    };
    let latest = match latest {
        Some(version) => Span::styled(version.clone(), if newer { t.good } else { t.fg }),
        None => Span::styled("—", t.muted()),
    };
    body.pair(label("Latest stable"), latest);
    if updates.every_device() {
        let text = "Update your other devices too. Sync pauses until then.";
        body.text(text, t.warning);
    } else if let (true, Method::Managed(tool)) = (newer, &updates.method) {
        let mut lines = popup::wrap(tool, body.width - 15).into_iter();
        body.line(vec![
            Span::styled("Install with   ", t.muted()),
            Span::styled(lines.next().unwrap_or_default(), bold(t.accent)),
        ]);
        for line in lines {
            body.line(Line::styled(format!("{:15}{line}", ""), bold(t.accent)));
        }
    }
    body.blank();
    let (state, note, toggle) = if updates.settings_error {
        (
            Span::styled("Unknown", t.warning),
            "Cannot read settings. You can still turn checks off.",
            "Turn checks off",
        )
    } else if updates.automatic {
        (
            on_off(t, true),
            "At most one GitHub check a day. You choose when to install.",
            "Toggle launch checks",
        )
    } else {
        (
            on_off(t, false),
            "Checks contact GitHub. You choose when to install.",
            "Toggle launch checks",
        )
    };
    body.pair(label("Check on launch"), state);
    body.hit(0..body.width, KeyCode::Char('a'));
    body.text(note, t.muted());
    body.blank();
    body.heading("Latest Release");
    body.line(Span::styled(RELEASES_URL, t.highlight));
    body.hit(0..RELEASES_URL.width(), KeyCode::Char('b'));
    match app.update_outcome {
        Outcome::Waiting => {}
        Outcome::Sent => {
            let text = "Sent to your browser. You can also copy the link.";
            body.text(text, t.good);
        }
        Outcome::Unavailable => {
            body.text("No browser here. Open the link on any device.", t.warning);
        }
    }

    let mut keys = vec![];
    if updates.installable() {
        let action = match updates.status {
            Status::InstallFailed(_) => "Retry install",
            _ => "Install now",
        };
        keys.push(("i", action));
    }
    match updates.status {
        Status::Checking | Status::Installing(_) => {}
        Status::Installed(_) => keys.push(("Enter", "Reopen")),
        Status::Failed => keys.push(("Enter", "Retry")),
        _ => keys.push(("Enter", "Check now")),
    }
    keys.push(("b", "Open in browser"));
    let keys = [&keys[..], &[("a", toggle), ("Esc", "Back")]];
    let title = ("Check for Updates", "Nutriterm");
    page(f, app, area, title, 66, &keys, body, &Scroll::default());
}

#[cfg(test)]
mod tests {
    use super::super::create_food_tests::draw;
    use super::*;

    fn app() -> App {
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_setting(crate::legal::ACK_SETTING_KEY, "2026-01-01T00:00:00")
            .unwrap();
        App::new(crate::config::Config::default(), db)
    }

    /// What a row says on the right of its label.
    fn value(rows: &[String], label: &str) -> String {
        let row = rows.iter().find_map(|row| row.split_once(label));
        let (_, rest) = row.unwrap_or_else(|| panic!("{label}\n{}", rows.join("\n")));
        rest.split('│').next().unwrap().trim().to_owned()
    }

    #[test]
    fn the_whole_address_fits_the_smallest_window_whatever_happened() {
        let mut app = app();
        app.input_mode = InputMode::Updates;
        for (outcome, message) in [
            (Outcome::Waiting, "Checks contact GitHub."),
            (
                Outcome::Sent,
                "Sent to your browser. You can also copy the link.",
            ),
            (
                Outcome::Unavailable,
                "No browser here. Open the link on any device.",
            ),
        ] {
            app.update_outcome = outcome;
            for (width, height) in [(MIN_COLS, MIN_ROWS), (80, 24), (180, 48)] {
                let rows = draw(&app, width, height);
                let screen = rows.join("\n");
                assert!(rows.iter().any(|r| r.contains(RELEASES_URL)), "{screen}");
                assert_eq!(value(&rows, "Running version"), env!("CARGO_PKG_VERSION"));
                assert_eq!(value(&rows, "Latest stable"), "—");
                assert_eq!(value(&rows, "Check on launch"), "○ Off");
                for text in [message, "Enter Check now", "Esc Back"] {
                    assert!(screen.contains(text), "{screen}");
                }
            }
        }
    }

    #[test]
    fn checks_and_keyboard_controls_fit_the_smallest_window() {
        use crate::release_check::Release;
        let mut app = app();
        app.input_mode = InputMode::Updates;
        app.updates.automatic = true;
        for (status, expected, latest, key) in [
            (Status::Checking, "◌  Checking GitHub…", "—", None),
            (
                Status::Failed,
                "!  Unable to reach GitHub.",
                "—",
                Some("Enter Retry"),
            ),
            (
                Status::Complete(Release {
                    version: "1.1.0".into(),
                    newer: true,
                }),
                "↑  Update available",
                "1.1.0",
                Some("Enter Check now"),
            ),
            (
                Status::Complete(Release {
                    version: "0.6.1".into(),
                    newer: false,
                }),
                "✓  You are up to date.",
                "0.6.1",
                Some("Enter Check now"),
            ),
        ] {
            app.updates.status = status;
            let rows = draw(&app, MIN_COLS, MIN_ROWS);
            let screen = rows.join("\n");
            assert_eq!(value(&rows, "Latest stable"), latest);
            assert_eq!(value(&rows, "Check on launch"), "● On");
            assert_eq!(screen.contains("Enter"), key.is_some(), "{screen}");
            for message in [
                expected,
                key.unwrap_or_default(),
                "At most one GitHub check a day. You choose when to",
                " install. ",
                "b Open in browser",
                "a Toggle launch checks",
                "Esc Back",
            ] {
                assert!(screen.contains(message), "{message}\n{screen}");
            }
        }
        app.updates.settings_error = true;
        let rows = draw(&app, MIN_COLS, MIN_ROWS);
        let screen = rows.join("\n");
        assert_eq!(value(&rows, "Check on launch"), "Unknown");
        for message in ["You can still turn checks off.", "a Turn checks off"] {
            assert!(screen.contains(message), "{message}\n{screen}");
        }
    }

    #[test]
    fn install_progress_and_managed_commands_fit_the_smallest_window() {
        use crate::release_check::Release;
        let mut app = app();
        app.input_mode = InputMode::Updates;
        let newer = || {
            Status::Complete(Release {
                version: "1.10.10".into(),
                newer: true,
            })
        };
        for tool in ["cargo install nutriterm --locked", "your package manager"] {
            app.updates.method = Method::Managed(tool);
            app.updates.status = newer();
            let screen = draw(&app, MIN_COLS, MIN_ROWS).join("\n");
            assert!(screen.contains(&format!("Install with   {tool}")));
            assert!(!screen.contains("i Install now"), "{screen}");
        }
        app.updates.method = Method::Release;
        app.updates.offer_for_test("1.10.10");
        for outcome in [Outcome::Waiting, Outcome::Sent] {
            app.update_outcome = outcome;
            for (status, expected, keys) in [
                (
                    newer(),
                    "↑  Update available",
                    "i Install now   Enter Check now   b Open in browser",
                ),
                (
                    Status::InstallFailed("1.10.10".into()),
                    "!  Could not install 1.10.10.",
                    "i Retry install   Enter Check now   b Open in browser",
                ),
                (
                    Status::Installing("1.10.10".into()),
                    "◌  Installing 1.10.10…",
                    "   b Open in browser",
                ),
                (
                    Status::Installed("1.10.10".into()),
                    "✓  1.10.10 installed. Reopen to start using it.",
                    "   Enter Reopen   b Open in browser",
                ),
            ] {
                app.updates.status = status;
                let rows = draw(&app, MIN_COLS, MIN_ROWS);
                let screen = rows.join("\n");
                assert_eq!(value(&rows, "Latest stable"), "1.10.10");
                for text in [expected, keys, RELEASES_URL, "Esc Back"] {
                    assert!(screen.contains(text), "{text}\n{screen}");
                }
            }
        }
        app.updates.offer_for_test("1.10.10").every_device = true;
        app.updates.status = newer();
        let screen = draw(&app, MIN_COLS, MIN_ROWS).join("\n");
        for text in [
            "Update your other devices too. Sync pauses until then.",
            "Sent to your browser. You can also copy the link.",
        ] {
            assert!(screen.contains(text), "{screen}");
        }
    }

    #[test]
    fn every_option_is_drawn_on_the_line_the_mouse_expects() {
        let mut app = app();
        app.input_mode = InputMode::Options;
        for (width, height) in [(100, 40), (80, 24), (MIN_COLS, MIN_ROWS)] {
            for place in 1..=19 {
                let rows = draw(&app, width, height);
                let screen = rows.join("\n");
                let drawn = app.popup.borrow();
                let chosen = popup::Hit::Row(app.options_cursor);
                let (line, _) = drawn.hits.iter().find(|(_, hit)| *hit == chosen).unwrap();
                assert!(rows[usize::from(line.y)].contains("│  ▸ "), "{screen}");
                assert!(screen.contains(&format!(" {place} / 19 ")), "{screen}");
                // Everything is in view at once when the window is tall enough.
                if height == 40 {
                    assert!(screen.contains("Check for Updates"));
                    assert!(screen.contains("Legal & Disclaimer"));
                }
                drop(drawn);
                app.handle_key(crossterm::event::KeyCode::Down.into());
            }
            assert_eq!(app.options_cursor, App::OPT_DESC, "19 rows, then around");
        }
    }
}
