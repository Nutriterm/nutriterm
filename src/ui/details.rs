//! The text for a problem report, shown so that nothing is copied unseen.
use super::popup::{page, Body, Scroll};
use super::*;

pub(super) fn render(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let mut body = Body::new(t, area, 60);
    for line in app.details.lines() {
        body.text(line, t.fg);
    }
    body.blank();
    for line in [
        "Copied to the clipboard, if your terminal allows it.",
        "You can also hold Shift and select the text.",
    ] {
        body.text(line, t.muted());
    }
    let title = ("Copy Details", "Nutriterm");
    let keys = [("Esc", "Back")];
    page(f, app, area, title, 60, &[&keys], body, &Scroll::default());
}

#[cfg(test)]
mod tests {
    use super::super::create_food_tests::draw;
    use super::*;
    use crate::config::Config;
    use crate::db::Database;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn press(app: &mut App, key: KeyCode) {
        app.handle_key(KeyEvent::new(key, KeyModifiers::NONE));
    }

    /// Opens Options and presses Enter on one row.
    fn choose(app: &mut App, option: usize) {
        press(app, KeyCode::Char('o'));
        app.options_cursor = option;
        press(app, KeyCode::Enter);
    }

    fn diary() -> (tempfile::TempDir, App) {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("zelda-diary");
        let db = Database::open(Some(&dir)).unwrap();
        db.set_setting(crate::legal::ACK_SETTING_KEY, "2026-01-01T00:00:00")
            .unwrap();
        let config = Config {
            data_dir: Some(dir),
            ..Default::default()
        };
        (root, App::new(config, db))
    }

    #[test]
    fn copied_details_are_all_on_the_smallest_window() {
        let (_root, mut app) = diary();
        choose(&mut app, App::OPT_DETAILS);
        assert!(app.input_mode == InputMode::Details);
        let screen = draw(&app, MIN_COLS, MIN_ROWS).join("\n");
        let text = app.take_copied().unwrap();
        assert_eq!(text, app.details);
        for line in text.lines().chain([
            "Copy Details",
            "Copied to the clipboard",
            "select the text.",
        ]) {
            assert!(screen.contains(line), "{line}\n{screen}");
        }
        assert!(!text.contains("zelda"), "{text}");
        // Sent once, not with every frame.
        assert!(app.take_copied().is_none());
        press(&mut app, KeyCode::Esc);
        assert!(app.input_mode == InputMode::Options);
    }

    #[test]
    fn options_show_and_switch_automatic_backups() {
        let (root, mut app) = diary();
        let dir = root.path().join("zelda-diary");
        press(&mut app, KeyCode::Char('o'));
        let row = |app: &App| {
            let screen = draw(app, 100, 40);
            let row = screen
                .iter()
                .find(|line| line.contains("Automatic backups"));
            row.unwrap().clone()
        };
        assert!(row(&app).contains("● On "), "{}", row(&app));
        assert!(!row(&app).contains("Last "), "{}", row(&app));
        press(&mut app, KeyCode::Esc);
        for day in ["2026-03-04", "2026-03-06"] {
            let folder = crate::backups::folder(&dir, day.parse().unwrap());
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("diary.sqlite3"), "").unwrap();
        }
        choose(&mut app, App::OPT_BACKUPS);
        assert!(row(&app).contains("Last Mar 6   ○ Off "), "{}", row(&app));
        let other = Database::open(Some(&dir)).unwrap();
        assert!(!crate::backups::Status::read(&other).enabled);
        press(&mut app, KeyCode::Enter);
        assert!(crate::backups::Status::read(&other).enabled);
    }
}
