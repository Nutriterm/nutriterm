//! How much of a food was eaten: the amount, its unit, the meal and what that
//! adds up to.
use super::popup::{bold, clip, Body, Popup};
use super::*;
use crate::food::display_value;
use crate::nutrition::format_grams;
use crossterm::event::KeyCode;

/// What an amount of this portion is counted in: `cup` for the portion `1 cup`.
fn counted(portion: &crate::food::FoodPortion) -> &str {
    let name = portion.description.as_deref().unwrap_or(&portion.unit);
    name.strip_prefix("1 ")
        .filter(|rest| rest.starts_with(char::is_alphabetic))
        .unwrap_or(name)
}

/// `cup` as the name of a row.
fn capitalized(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Why Enter would not take the amount, or didn't. An empty field may still be
/// typed into.
fn problem(app: &App, typed: &anyhow::Result<(f64, f64)>) -> Option<String> {
    let empty = app.search_qty_buffer.is_empty();
    match typed {
        Err(why) if !empty => Some(why.to_string()),
        _ => message(app)
            .filter(|text| trouble(text) && (empty || !text.starts_with("Error:")))
            .map(|text| text.trim_start_matches("Error: ").to_owned()),
    }
}

pub(super) fn render(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let macros = match (app.search_selected_food_id, &app.search_selected_packaged) {
        (Some(id), _) => app.drawn(app.db.search_macros(id)),
        (None, Some(item)) => item.macros(),
        (None, None) => Default::default(),
    };
    let portion = app.search_portions.get(app.search_portion_idx);
    let typed = app.typed_amount();
    let problem = problem(app, &typed);

    let mut body = Body::new(t, area, 64);
    let lines = if area.height >= 20 { 3 } else { 2 };
    for line in clip(&app.search_selected_food_name, body.width, lines) {
        body.line(Line::styled(line, bold(t.fg)));
    }
    body.blank();
    let dim = |text: &str| Span::styled(text.to_owned(), t.muted());
    body.pair(dim("Amount"), dim("Meal"));
    let meal = truncate_str(&app.search_meal, 24);
    let meal_width = meal.width() + 2;
    let unit = match portion.map(counted) {
        None => " g".into(),
        Some(name) if name.starts_with(|c: char| c.is_ascii_digit()) => format!(" × {name}"),
        Some(name) => format!(" {name}"),
    };
    let room = body.width - meal_width - 2;
    let amount = create_food::tail(&app.search_qty_buffer, room / 2);
    let unit = truncate_str(&unit, room - amount.width() - 1);
    let gap = body.width - amount.width() - 1 - unit.width() - meal_width;
    let (style, cursor) = if app.serving_amount_selected {
        (t.selected(), " ")
    } else {
        (bold(t.accent), "▏")
    };
    body.line(vec![
        Span::styled(amount.to_owned(), style),
        Span::styled(cursor, bold(t.accent)),
        Span::styled(unit, t.muted()),
        Span::raw(" ".repeat(gap)),
        Span::styled(meal, bold(t.accent)),
        dim(" ›"),
    ]);
    body.hit(body.width - meal_width..body.width, KeyCode::Tab);
    body.blank();
    body.heading("Serving Unit");
    let head = body.rows.len();

    let choices = app.serving_choices();
    for row in 0..choices {
        let here = row == app.search_portion_idx;
        let (label, weight) = match app.search_portions.get(row) {
            Some(portion) => {
                let label = match counted(portion) {
                    "serving" if app.search_selected_packaged.is_some() => "Label serving".into(),
                    name => capitalized(name),
                };
                let weight = match macros.per_serving {
                    true => "No weight given".into(),
                    false => format!("{} g each", format_grams(portion.gram_weight)),
                };
                (label, weight)
            }
            None => ("Custom weight".into(), "grams".into()),
        };
        let mark = if here { " ● " } else { " ○ " };
        body.choice(here, mark, Span::styled(label, t.fg), dim(&weight), row);
    }
    let tail = body.rows.len();

    body.blank();
    let less = (58 - body.width).min(2);
    let widths = [17 - less, 16 - less, 15 - less, 0];
    let mut labels = Line::default();
    let mut values = Line::default();
    for (i, (label, value, unit, color)) in [
        ("Energy", macros.kcal, "kcal", t.accent),
        ("Protein", macros.protein, "g", t.good),
        ("Carbs", macros.carbs, "g", t.highlight),
        ("Fat", macros.fat, "g", t.meal_snacks),
    ]
    .into_iter()
    .enumerate()
    {
        let width = widths[i];
        labels.push_span(Span::styled(format!("{label:<width$}"), t.muted()));
        let value = match (&typed, value) {
            (Err(_), _) => "—".into(),
            (_, None) => "?".into(),
            (Ok((_, grams)), Some(value)) => {
                let value = display_value(Some(value * grams / 100.0), 0);
                format!("{value} {unit}")
            }
        };
        values.push_span(Span::styled(format!("{value:<width$}"), bold(color)));
    }
    body.line(labels);
    body.line(values);
    if let Some(problem) = &problem {
        body.blank();
        let problem = problem.trim_end_matches('.');
        body.marked("!", &format!("{problem}."), t.danger);
    } else if [macros.kcal, macros.protein, macros.carbs, macros.fat] == [None; 4] {
        body.blank();
        body.marked("?", "No values reported for these nutrients.", t.muted());
    } else if let (Ok((_, grams)), Some(_), false) = (&typed, portion, macros.per_serving) {
        body.blank();
        body.line(vec![
            dim("Total weight   "),
            Span::styled(format!("{} g", format_grams(*grams)), bold(t.fg)),
        ]);
    }

    let (title, enter, esc) = if app.editing_entry_id.is_some() {
        ("Edit Serving", "Save", "Cancel")
    } else if app.create_from_search {
        ("Saved to Library", "Log", "Skip")
    } else {
        ("Add Food", "Add", "Back")
    };
    let mut keys = vec![("Enter", enter), ("Tab", "Meal")];
    if choices > 1 {
        keys.push(("↑↓", "Unit"));
    }
    keys.push(("Esc", esc));
    let mut rows = body.rows;
    let mut tail = rows.split_off(tail);
    let list = rows.split_off(head);
    let fit = |rows: usize| Popup::new(t, area, 64, rows, &[&keys]);
    let mut popup = fit(rows.len() + list.len() + tail.len());
    if usize::from(popup.body.height) < rows.len() + list.len() + tail.len() {
        rows.retain(|row| !row.is_blank());
        tail.retain(|row| !row.is_blank());
        popup = fit(rows.len() + list.len() + tail.len());
    }
    let visible = usize::from(popup.body.height).saturating_sub(rows.len() + tail.len());
    let top = popup::top(app, app.search_portion_idx, choices, visible);
    let status = if typed.is_err() && !app.search_qty_buffer.is_empty() {
        "Check amount".into()
    } else if visible < choices {
        let up = if top > 0 { "↑ " } else { "" };
        let down = if top + visible < choices { " ↓" } else { "" };
        format!("{up}{} / {choices}{down}", app.search_portion_idx + 1)
    } else {
        "Serving size".to_owned()
    };
    popup.frame(f, app, title, &status);
    let head = rows.len();
    popup.rows(f, app, 0, rows);
    let shown = list.len().min(visible);
    popup.rows(f, app, head as u16, list.into_iter().skip(top).take(shown));
    popup.rows(f, app, (head + shown) as u16, tail);
}
