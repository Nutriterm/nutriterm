//! The daily target and upper limit of every nutrient, and the question before
//! they go back to their defaults.
use super::popup::{bold, page, Body, Hit, Popup, Scroll};
use super::*;
use crate::nutrition::{target_text, WATER_METRIC_ID};
use crossterm::event::KeyCode;

/// A value's column.
const CELL: usize = 14;

pub(super) fn render(f: &mut Frame, app: &App, area: Rect) {
    if let Some(nid) = app.target_confirm_revert {
        return ask(f, app, area, nid);
    }
    let t = &app.theme;
    let targets = app.cached_targets();
    let profile = app.drawn(app.db.get_profile());
    let budget = app.budget_on(app.selected_date, &profile);
    let sex = profile.sex.as_deref().unwrap_or("male");
    let age = profile.age.unwrap_or(30);
    let filtered = app.filtered_target_list();
    let editing = app.input_mode == InputMode::NutrientTargetEdit;

    let mut body = Body::new(t, area, 66);
    match message(app).filter(|_| notice::message(app).is_none()) {
        Some(text) => {
            let failed = trouble(text) || text.starts_with("Could not");
            let (mark, color) = if failed {
                ("!", t.danger)
            } else {
                ("✓", t.good)
            };
            let text = text.trim_start_matches("Error: ").trim_end_matches('.');
            body.marked(mark, &format!("{text}."), color);
        }
        None => body.text(
            match (editing, app.target_edit_field) {
                (false, _) => "Select a nutrient to adjust its targets.",
                (true, 0) => "Enter a daily target.",
                (true, _) => "Enter an upper limit.",
            },
            t.muted(),
        ),
    }
    if area.height >= 20 {
        body.blank();
    }
    let name = body.width - 2 * CELL - 2;
    body.line(Line::styled(
        format!(
            "{:<name$}{:>CELL$}{:>CELL$}",
            "  Nutrient", "Daily target", "Upper limit"
        ),
        t.muted(),
    ));
    body.rule();
    let head = body.rows.len();
    let cell = |value: Option<f64>, unit: &str, field: u8, row: usize| {
        let (text, style) = if editing && row == app.target_cursor && field == app.target_edit_field
        {
            let room = CELL - unit.width() - 3;
            let typed = create_food::tail(&app.input_buffer, room);
            (format!("{typed}▏ {unit}"), bold(t.accent))
        } else if let Some(value) = value {
            (format!("{} {unit}", target_text(value)), t.fg.into())
        } else {
            ("—".into(), t.muted().into())
        };
        let pad = CELL.saturating_sub(text.width());
        Span::styled(format!("{:pad$}{text}", ""), style)
    };
    for (row, &nid) in filtered.iter().enumerate() {
        let unit = App::chart_metric_unit(nid);
        let effective = targets.effective_on(nid, sex, age, budget);
        let custom = if targets.is_custom(nid) { "*" } else { "" };
        let label = format!("{}{custom}", App::chart_metric_name(nid));
        let mark = if row == app.target_cursor {
            "▸ "
        } else {
            "  "
        };
        let values = Line::from(vec![
            cell(effective.and_then(|r| r.rda), unit, 0, row),
            cell(effective.and_then(|r| r.ul), unit, 1, row),
            Span::raw(" "),
        ]);
        let here = row == app.target_cursor;
        // The value beside the one that is typed.
        let other = match (editing && here, app.target_edit_field) {
            (true, _) if nid == WATER_METRIC_ID => vec![],
            (true, 0) => vec![(1..1 + CELL, Hit::from(KeyCode::Tab))],
            (true, _) => vec![(1 + CELL..1 + 2 * CELL, Hit::from(KeyCode::Tab))],
            _ => vec![],
        };
        let label = Span::styled(label, t.fg);
        body.choice_with(here, mark, label, values, row, other);
    }
    if filtered.is_empty() {
        body.text("  No matching nutrients.", t.muted());
    }

    let mut keys = vec![("↑↓", "Move"), ("Enter", "Edit")];
    let status = if editing {
        keys = vec![("0-9", "Value")];
        if app.target_edit_nid != WATER_METRIC_ID {
            keys.push(("Tab", "Switch field"));
        }
        keys.extend([("Enter", "Save"), ("Esc", "Cancel")]);
        String::new()
    } else if app.target_filter.is_empty() {
        keys.extend([("d", "Reset"), ("D", "Reset all"), ("Esc", "Back")]);
        "Type to search".into()
    } else {
        keys.extend([("Del", "Reset"), ("Backspace", "Filter"), ("Esc", "Back")]);
        format!("Search  {}▏", create_food::tail(&app.target_filter, 24))
    };
    let popup = Popup::new(t, area, 66, body.rows.len(), &[&keys]);
    let mut rows = body.rows;
    let list = rows.split_off(head);
    let visible = usize::from(popup.body.height).saturating_sub(head);
    let top = popup::top(app, app.target_cursor, list.len(), visible);
    popup.frame(f, app, "Nutrient Targets", &status);
    popup.rows(f, app, 0, rows);
    popup.rows(f, app, head as u16, list.into_iter().skip(top));
}

fn ask(f: &mut Frame, app: &App, area: Rect, nid: i64) {
    let t = &app.theme;
    let mut body = Body::new(t, area, 60);
    let (title, yes);
    if nid == -1 {
        (title, yes) = ("Reset Nutrient Targets", "Reset all");
        body.text("Reset all targets to their defaults?", t.warning);
        body.blank();
        body.text("This will remove your custom targets.", t.fg);
    } else {
        (title, yes) = ("Reset Nutrient Target", "Reset");
        let name = App::chart_metric_name(nid);
        body.text(&format!("Reset {name} to its default?"), t.warning);
        body.blank();
        body.text("This will remove your custom target.", t.fg);
    }
    let keys = [("y", yes), ("n", "Cancel")];
    let title = (title, "Confirm");
    page(f, app, area, title, 60, &[&keys], body, &Scroll::default());
}
