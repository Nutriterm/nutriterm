//! The bottom line when it says how sync, an export or an update stands: a
//! label with its mark, what happened, and the keys to act on it.
use super::popup::bold;
use super::*;
use ratatui::style::Color;

/// Between a message's label and the rest of it.
const BAR: &str = " │ ";

const OPTIONS: (&str, &str) = ("o", "Options");
const SYNC: (&str, &str) = ("o s", "Sync & Storage");
const UPDATES: (&str, &str) = ("o u", "Updates");

/// The mark and color of a label, and the keys for what it is about.
fn look(
    app: &App,
    label: &str,
    detail: &str,
) -> (&'static str, Color, (&'static str, &'static str)) {
    let t = &app.theme;
    let diary = app.view == View::Diary;
    match label {
        "Diary exported" => ("✓", t.good, OPTIONS),
        "Export failed" => ("!", t.danger, OPTIONS),
        "Syncing" => ("◌", t.accent, OPTIONS),
        "Synced" | "Standalone" => ("✓", t.good, SYNC),
        "Sync pending" if detail.starts_with("Saved.") => ("●", t.warning, SYNC),
        "Sync pending" if diary => ("●", t.warning, ("F8", "Sync now")),
        "Sync pending" => ("●", t.warning, SYNC),
        "Sync paused" if diary && detail.starts_with("Review removals") => {
            ("!", t.warning, ("F8", "Review"))
        }
        "Update available" => ("↑", t.good, UPDATES),
        "Update installed" => ("✓", t.good, UPDATES),
        "Update failed" => ("!", t.warning, UPDATES),
        _ => ("!", t.warning, SYNC),
    }
}

/// The message the bottom line has room for. A popup shows its own.
pub(super) fn message(app: &App) -> Option<&str> {
    let text = super::message(app)?;
    let labelled = text.contains(BAR);
    let shown = match app.input_mode {
        InputMode::Sync => labelled,
        InputMode::ConfirmServing => trouble(text),
        InputMode::NutrientTargets | InputMode::NutrientTargetEdit => !labelled,
        _ => false,
    };
    (!shown).then_some(text)
}

/// The state of sync, which stays beside every other message.
pub(super) fn state(app: &App) -> Option<Line<'static>> {
    let label = app.sync_panel.indicator()?;
    if app.input_mode == InputMode::Sync {
        return None;
    }
    let (mark, color, (key, _)) = look(app, label, "");
    let key = match label {
        "Sync paused" | "Sync delayed" => format!(" · {key}"),
        _ => String::new(),
    };
    Some(Line::styled(format!(" {mark} {label}{key} "), bold(color)))
}

/// Whether the keys on the bottom line are for the diary, and not text for an
/// open field.
fn listens(app: &App) -> bool {
    app.input_mode == InputMode::Normal && app.chart_dropdown.is_none() && !app.show_help
}

/// A click on `area` presses the keys for what a label is about.
pub(super) fn act(app: &App, area: Rect, label: &str, detail: &str) {
    let (_, _, (keys, _)) = look(app, label, detail);
    if let Some(hit) = popup::press(keys).filter(|_| listens(app)) {
        app.popup.borrow_mut().add(area, hit);
    }
}

/// The whole bottom line, for a message with a label or beside the state of
/// sync. It takes the place of the keys for as long as it is shown.
pub(super) fn line(app: &App, area: Rect) -> Option<Line<'static>> {
    let text = message(app).filter(|_| !app.show_help)?;
    let state = app
        .sync_panel
        .indicator()
        .filter(|_| app.input_mode != InputMode::Sync);
    let normal = listens(app);
    let (labels, detail) = match (text.split_once(BAR), state) {
        (Some((label, detail)), Some(state)) if !label.starts_with("Sync") => {
            (vec![state, label], detail)
        }
        (Some((label, detail)), _) => (vec![label], detail),
        (None, Some(state)) if normal || popup::framed(app.input_mode) => (vec![state], text),
        (None, _) => return None,
    };
    let looks: Vec<_> = labels
        .iter()
        .map(|label| (look(app, label, detail), label))
        .collect();
    let (_, _, (key, action)) = looks.last()?.0;
    let color = if trouble(detail) {
        app.theme.danger
    } else {
        app.theme.fg
    };
    let width = usize::from(area.width);
    let compose = |gap: &str, detail: &str, keys: bool| {
        let bar = || Span::styled(format!("{gap}│{gap}"), app.theme.fg_dim);
        let edge = &gap[..gap.len().min(2)];
        let mut line = Line::from(edge.to_owned());
        for ((mark, color, _), label) in &looks {
            line.push_span(Span::styled(format!("{mark}{edge}{label}"), *color));
            line.push_span(bar());
        }
        line.push_span(Span::styled(
            detail.replace(" · ", &format!("{gap}·{gap}")),
            color,
        ));
        if keys {
            let used = line.width() + key.width() + 1 + action.width() + edge.width();
            line.push_span(" ".repeat(width.saturating_sub(used).max(edge.width() + 1)));
            line.push_span(Span::styled(key, bold(app.theme.accent)));
            line.push_span(format!(" {action}{edge}"));
        }
        line
    };
    let tries = [("   ", normal), (" ", normal), (" ", false)];
    let fits = tries
        .into_iter()
        .map(|(gap, keys)| (compose(gap, detail, keys), keys))
        .find(|(line, _)| line.width() <= width);
    if let Some((line, true)) = &fits {
        let wide = line
            .spans
            .iter()
            .rev()
            .take(2)
            .map(Span::width)
            .sum::<usize>() as u16;
        let x = area.x + line.width() as u16 - wide;
        act(app, Rect::new(x, area.y, wide, 1), labels.last()?, detail);
    }
    Some(fits.map(|(line, _)| line).unwrap_or_else(|| {
        let room = width.saturating_sub(compose(" ", "", false).width());
        // The end of a path says which file it is.
        let cut = if labels == ["Diary exported"] {
            format!("…{}", create_food::tail(detail, room.saturating_sub(1)))
        } else {
            truncate_str(detail, room)
        };
        compose(" ", &cut, false)
    }))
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

    fn bottom(app: &App, width: u16) -> String {
        draw(app, width, 24).pop().unwrap().trim_end().to_owned()
    }

    #[test]
    fn a_notice_shows_its_keys_where_they_work_and_where_they_fit() {
        let mut app = app();
        app.status_msg = Some("Update available │ Nutriterm 9.9.9".into());
        let wide = bottom(&app, 120);
        assert!(wide.starts_with("  ↑  Update available   │   Nutriterm 9.9.9"));
        assert!(wide.ends_with("o u Updates"), "{wide}");
        app.input_mode = InputMode::Options;
        assert!(!bottom(&app, 120).contains("o u"));
        app.sync_panel.paused = true;
        app.status_msg = Some("Entry updated".into());
        assert_eq!(bottom(&app, 80), "  !  Sync paused   │   Entry updated");
        app.sync_panel.paused = false;
        app.input_mode = InputMode::Normal;
        app.status_msg = Some("Sync paused │ Review removals before syncing.".into());
        assert!(bottom(&app, 80).ends_with("F8 Review"));
        app.view = View::Trends;
        assert!(bottom(&app, 80).ends_with("o s Sync & Storage"));
        app.status_msg = Some(format!("Sync failed │ {}", "very long ".repeat(20)));
        let cut = bottom(&app, 80);
        assert!(cut.starts_with(" ! Sync failed │ very long"), "{cut}");
        assert!(cut.ends_with('…'), "{cut}");
    }

    #[test]
    fn a_cut_export_path_keeps_the_name_of_the_file() {
        let mut app = app();
        let path = format!("/home/{}/diary-20261226.csv", "東京/".repeat(30));
        app.status_msg = Some(format!("Diary exported │ {path}"));
        for width in [60, 80, 120] {
            let line = bottom(&app, width);
            assert!(line.starts_with(" ✓ Diary exported │ …"), "{line}");
            assert!(line.ends_with("/diary-20261226.csv"), "{line}");
        }
    }

    #[test]
    fn a_message_that_a_popup_shows_is_not_repeated_below_it() {
        let mut app = app();
        app.target_list = vec![crate::nutrition::PROTEIN];
        app.input_mode = InputMode::NutrientTargets;
        app.status_msg = Some("Protein reset to default".into());
        let screen = draw(&app, 100, 30).join("\n");
        assert_eq!(screen.matches("reset to default").count(), 1, "{screen}");
        assert_eq!(bottom(&app, 100), "");
    }
}
