// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-22.
use super::popup::{bold, page, Body, Key, Popup, Scroll};
use ratatui::layout::Rect;
use ratatui::text::Span;
use ratatui::Frame;

use crate::app::{App, InputMode};

const QUIT: (&str, &str) = ("Ctrl+C", "Quit");

pub(super) fn render(f: &mut Frame, app: &App, area: Rect) {
    match app.input_mode {
        InputMode::FirstRunStorage => storage(f, app, area),
        InputMode::FirstRunDetails => details(f, app, area),
        _ => disclaimer(f, app, area),
    }
}

fn storage(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let hosted = app.sync_panel.first_hosted;
    let mut body = Body::new(t, area, 68);
    body.text("Where should your diary live?", bold(t.fg));
    body.blank();
    for (i, (title, info)) in [
        (
            "Standalone",
            "Keep your diary on this device and log offline.",
        ),
        ("Self-hosted", "Sync devices through a server you control."),
    ]
    .into_iter()
    .enumerate()
    {
        let chosen = hosted == (i == 1);
        let (mark, color, title_color) = if chosen {
            (" ●  ", t.accent, t.accent)
        } else {
            (" ○  ", t.muted(), t.fg)
        };
        let title = vec![
            Span::styled(mark, color),
            Span::styled(title, bold(title_color)),
        ];
        body.option(chosen, title.into(), i);
        body.option(chosen, format!("    {info}").into(), i);
        body.blank();
    }
    let hint = if hosted {
        "You can review changes before the first sync."
    } else {
        "Change this later in Options → Sync & Storage."
    };
    body.text(hint, t.muted());
    let title = ("Welcome to Nutriterm", "1 / 2");
    let keys = [("↑↓", "Choose"), ("Enter", "Continue"), QUIT];
    page(f, app, area, title, 68, &[&keys], body, &Scroll::default());
}

fn disclaimer(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let mut body = Body::new(t, area, 70);
    if app.write_failed {
        let text = "Could not save. Check diary permissions and retry.";
        body.marked("!", text, t.danger);
        body.blank();
    }
    body.text("For adults 18+", bold(t.fg));
    for paragraph in crate::legal::FIRST_RUN_SUMMARY {
        body.blank();
        body.text(paragraph, t.fg);
    }
    let fixed = app.sync_panel.existing_setup;
    let mut keys = vec![("Enter", "I acknowledge"), ("D", "Full disclaimer")];
    if !fixed {
        keys.push(("Esc", "Back"));
    }
    keys.push(QUIT);
    let step = if fixed { "Already paired" } else { "2 / 2" };
    let title = ("Before You Start", step);
    page(f, app, area, title, 70, &[&keys], body, &Scroll::default());
}

fn details(f: &mut Frame, app: &App, area: Rect) {
    let mut body = Body::new(&app.theme, area, 68);
    for line in super::legal::lines(body.width as u16) {
        body.line(line);
    }
    let lines = body.rows.len();
    let fit = |keys: &[Key]| Popup::new(&app.theme, area, 68, lines, &[keys]);
    let mut popup = fit(&[("Esc", "Back"), QUIT]);
    let end = lines.saturating_sub(popup.body.height.into()) as u16;
    if end > 0 {
        popup = fit(&[("↑↓", "Scroll"), ("Esc", "Back"), QUIT]);
    }
    app.first_run_scroll_limit.set(end);
    let top = app.first_run_disclaimer_scroll.min(end);
    popup.frame(f, app, "Full Disclaimer", "Nutriterm");
    popup.rows(f, app, 0, body.rows.into_iter().skip(top.into()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, db::Database, legal::ACK_SETTING_KEY};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::{backend::TestBackend, Terminal};

    /// Clicks `label` where `page` shows it.
    fn click(app: &mut App, page: &str, label: &str) {
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        let (row, line) = page
            .lines()
            .enumerate()
            .find(|(_, line)| line.contains(label))
            .unwrap();
        let before = &line[..line.find(label).unwrap()];
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: before.chars().count() as u16,
            row: row as u16,
            modifiers: KeyModifiers::NONE,
        });
    }

    fn screen(app: &App, width: u16, height: u16) -> String {
        crop(app, width, height, Rect::new(0, 0, width, height))
    }

    fn crop(app: &App, width: u16, height: u16, region: Rect) -> String {
        let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
        term.draw(|f| crate::ui::render(f, app)).unwrap();
        let buffer = term.backend().buffer();
        (region.y..region.bottom())
            .map(|y| {
                (region.x..region.right())
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn first_run_fits_small_screens_and_details_do_not_acknowledge() {
        for (w, h) in [(60, 16), (61, 17), (68, 19), (80, 24), (165, 55)] {
            let mut app = App::new(Config::default(), Database::open_in_memory().unwrap());
            let page = screen(&app, w, h);
            for label in [
                "Welcome to Nutriterm",
                "Standalone",
                "Self-hosted",
                "Continue",
                "Quit",
            ] {
                assert!(page.contains(label), "{page}");
            }
            assert!(!page.contains("I acknowledge"));
            for (label, hosted) in [("Sync devices", true), ("Standalone", false)] {
                click(&mut app, &page, label);
                assert_eq!(app.sync_panel.first_hosted, hosted, "{label}: {page}");
            }
            app.handle_key(KeyCode::Enter.into());
            let page = screen(&app, w, h);
            let popup = app.popup.borrow().outer;
            let text = crop(&app, w, h, popup)
                .replace('│', " ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            for paragraph in crate::legal::FIRST_RUN_SUMMARY {
                assert!(text.contains(paragraph), "{page}");
            }
            for label in [
                "For adults 18+",
                "Full disclaimer",
                "I acknowledge",
                "Back",
                "Quit",
            ] {
                assert!(page.contains(label), "{page}");
            }
            app.handle_key(KeyCode::Char('d').into());
            assert!(screen(&app, w, h).contains("Nutriterm — Disclaimer"));
            app.handle_key(KeyCode::End.into());
            assert!(screen(&app, w, h).contains("DISCLAIMER.md"));
            app.handle_key(KeyCode::Enter.into());
            assert_eq!(app.input_mode, InputMode::FirstRunDisclaimer);
            assert!(app.db.get_setting(ACK_SETTING_KEY).is_none());
            app.handle_key(KeyCode::Enter.into());
            assert_eq!(app.input_mode, InputMode::Normal);
            let again = App::new(Config::default(), app.db);
            assert_eq!(again.input_mode, InputMode::Normal);
        }
    }

    #[test]
    fn first_run_dialogs_overlay_the_diary_and_clear_their_interior() {
        let mut app = App::new(Config::default(), Database::open_in_memory().unwrap());
        for key in [KeyCode::Enter, KeyCode::Char('d'), KeyCode::Esc] {
            let page = screen(&app, 160, 52);
            let outer = app.popup.borrow().outer;
            assert!(
                page.contains("1 Diary") && page.contains("Nutrients"),
                "{page}"
            );
            assert!(
                page.contains("Breakfast") && !page.contains("o:options"),
                "{page}"
            );
            // The same popup without a diary behind it.
            let inside = crop(&app, 160, 52, outer);
            app.view = crate::app::View::Profile;
            assert_eq!(crop(&app, 160, 52, outer), inside);
            app.view = crate::app::View::Diary;
            app.handle_key(key.into());
        }
        assert!(app.db.get_setting(ACK_SETTING_KEY).is_none());
    }

    #[test]
    fn first_run_interruption_and_failed_save_preserve_the_gate() {
        for mode in [
            InputMode::FirstRunStorage,
            InputMode::FirstRunDisclaimer,
            InputMode::FirstRunDetails,
        ] {
            let mut app = App::new(Config::default(), Database::open_in_memory().unwrap());
            app.input_mode = mode;
            app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
            assert!(app.should_quit);
            assert!(app.db.get_setting(ACK_SETTING_KEY).is_none());
        }
        let mut app = App::new(Config::default(), Database::open_in_memory().unwrap());
        app.db
            .conn()
            .execute_batch("PRAGMA query_only = ON")
            .unwrap();
        for key in [KeyCode::Down, KeyCode::Enter, KeyCode::Enter] {
            app.handle_key(key.into());
        }
        assert_eq!(app.input_mode, InputMode::FirstRunDisclaimer);
        assert!(screen(&app, 60, 16).contains("Could not save"));
        assert!(app.db.get_setting(ACK_SETTING_KEY).is_none());
    }
}
