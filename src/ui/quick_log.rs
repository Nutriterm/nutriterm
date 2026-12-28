//! Popups for repeating a recent food and for logging calories alone.
use super::*;
use crate::food::display_value;

/// Marker, digit and the gap after it.
const LEAD: usize = 5;
const SERVING: usize = 16;
const KCAL: usize = 10;

/// Shared with the mouse handler, so a click lands on the row it looks like.
pub(crate) fn repeat_rect(area: Rect, count: usize) -> Rect {
    let width = area.width.saturating_sub(4).min(70);
    let height = (count as u16 + 2).min(area.height);
    Rect::new(
        area.width.saturating_sub(width) / 2,
        area.height.saturating_sub(height) / 2,
        width,
        height,
    )
}

pub(crate) fn repeat_index_at(popup: Rect, row: u16) -> Option<usize> {
    (row > popup.y && row + 1 < popup.bottom()).then(|| usize::from(row - popup.y - 1))
}

fn frame(f: &mut Frame, app: &App, popup: Rect, action: &str) -> Rect {
    clear(f, app, popup);
    let accent = Style::default().fg(app.theme.accent);
    let room = usize::from(popup.width).saturating_sub(action.width() + 7);
    let block = Block::default()
        .title(Span::styled(
            format!(" {action} · {} ", truncate_str(&app.search_meal, room)),
            accent.add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(accent);
    let inner = block.inner(popup);
    f.render_widget(block, popup);
    inner
}

pub(super) fn render_repeat(f: &mut Frame, app: &App, area: Rect) {
    let foods = &app.recent.foods;
    let inner = frame(f, app, repeat_rect(area, foods.len()), "Repeat");
    let name_w = usize::from(inner.width).saturating_sub(LEAD + SERVING + KCAL + 1);
    let dim = Style::default().fg(app.theme.fg_dim);
    let lines: Vec<Line> = foods
        .iter()
        .enumerate()
        .map(|(i, food)| {
            let (marker, style) = if i == app.recent.cursor {
                let bold = Style::default()
                    .fg(app.theme.fg)
                    .add_modifier(Modifier::BOLD);
                ("▸", bold)
            } else {
                (" ", Style::default().fg(app.theme.fg))
            };
            let name = truncate_str(&food.name, name_w);
            // Pad by columns. Format widths count characters, which misaligns
            // names in wide scripts.
            let gap = " ".repeat(name_w.saturating_sub(name.width()));
            let serving =
                diary::format_serving_label(food.quantity, food.unit.as_deref(), food.grams);
            let serving = truncate_str(&serving, SERVING - 1);
            let pad = " ".repeat(SERVING.saturating_sub(serving.width()));
            let kcal = format!("{} kcal", display_value(food.calories, 0));
            Line::from(vec![
                Span::styled(format!("{marker} "), style),
                Span::styled(
                    format!("{}  ", i + 1),
                    Style::default().fg(app.theme.accent),
                ),
                Span::styled(format!("{name}{gap}"), style),
                Span::styled(format!("{pad}{serving}"), dim),
                Span::styled(
                    format!("{kcal:>KCAL$}"),
                    Style::default().fg(app.theme.accent),
                ),
            ])
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

pub(super) fn render_quick_calories(f: &mut Frame, app: &App, area: Rect) {
    let Some(popup) = field_rect(InputMode::QuickCalories, area) else {
        return;
    };
    let inner = frame(f, app, popup, "Calories only");
    let room = usize::from(inner.width).saturating_sub(6);
    let value = create_food::tail(&app.input_buffer, room);
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                format!("{value}▏"),
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("kcal", Style::default().fg(app.theme.fg_dim)),
        ])),
        inner,
    );
    let x = inner.x + value.width() as u16;
    if x < inner.right() {
        f.set_cursor_position((x, inner.y));
    }
}

#[cfg(test)]
mod tests {
    use super::super::create_food_tests::draw;
    use super::*;
    use crate::db::RecentFood;

    fn app() -> App {
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_setting(crate::legal::ACK_SETTING_KEY, "2026-01-01T00:00:00")
            .unwrap();
        App::new(crate::config::Config::default(), db)
    }

    fn food(name: &str, quantity: f64, unit: Option<&str>, calories: Option<f64>) -> RecentFood {
        RecentFood {
            food_id: 1,
            name: name.into(),
            quantity,
            unit: unit.map(Into::into),
            grams: 150.,
            calories,
        }
    }

    #[test]
    fn the_repeat_list_shows_portions_at_every_size_and_clicks_match_rows() {
        let mut app = app();
        app.input_mode = InputMode::Repeat;
        app.search_meal = "Dinner".into();
        app.recent.foods = vec![
            food("Strawberries, raw", 1., None, Some(48.)),
            food(
                "Oat porridge made with whole milk and a very long description",
                1.5,
                Some("bowl with a long label"),
                None,
            ),
            food(
                "北京烤鸭配荷叶饼和甜面酱葱丝黄瓜条",
                2.,
                Some("plate"),
                Some(910.),
            ),
        ];
        app.recent
            .foods
            .extend((4..=9).map(|n| food(&format!("Food {n}"), 1., Some("cup"), Some(100.))));
        app.recent.cursor = 1;
        for (width, height) in [(MIN_COLS, MIN_ROWS), (80, 24), (180, 48)] {
            let rows = draw(&app, width, height);
            let screen = rows.join("\n");
            let popup = repeat_rect(Rect::new(0, 0, width, height), 9);
            assert!(rows[usize::from(popup.y)].contains(" Repeat · Dinner "));
            for (i, expected) in ["150g", "1.5 bowl with", "2 plate", "1 cup"]
                .iter()
                .enumerate()
            {
                let y = popup.y + 1 + i as u16;
                let row = &rows[usize::from(y)];
                assert!(row.contains(&format!("{}  ", i + 1)), "{screen}");
                assert!(row.contains(expected), "{screen}");
                assert!(row.contains("kcal │"), "{screen}");
                assert_eq!(repeat_index_at(popup, y), Some(i));
            }
            assert!(rows[usize::from(popup.y) + 2].contains("▸ 2"), "{screen}");
            assert!(screen.contains("? kcal"), "unknown calories stay unknown");
            assert!(screen.contains("9  Food 9"));
            assert_eq!(repeat_index_at(popup, popup.y), None);
            assert_eq!(repeat_index_at(popup, popup.bottom() - 1), None);
            assert!(rows.last().unwrap().contains("Tab:meal") || width < 80);
        }
    }

    #[test]
    fn calories_only_names_the_meal_and_keeps_the_end_of_the_draft_visible() {
        let mut app = app();
        app.input_mode = InputMode::QuickCalories;
        app.search_meal = "A meal with quite a long name for a small dialog".into();
        app.input_buffer = "450".into();
        let screen = draw(&app, MIN_COLS, MIN_ROWS).join("\n");
        assert!(screen.contains("Calories only · A meal"), "{screen}");
        assert!(screen.contains("450▏kcal"), "{screen}");
        app.input_buffer = format!("{}789", "1".repeat(60));
        let screen = draw(&app, MIN_COLS, MIN_ROWS).join("\n");
        assert!(screen.contains("789▏kcal"), "{screen}");
    }

    #[test]
    fn help_and_the_new_keys_stay_in_the_hint_at_80_columns() {
        for index in 0..crate::theme::PRESET_NAMES.len() {
            let mut app = app();
            app.theme = crate::theme::Theme::by_index(index);
            for width in [80, 119, 120] {
                let hint = draw(&app, width, 24).pop().unwrap();
                for key in ["a:add", "r:repeat", "A:kcal", "o:options", "?:help"] {
                    assert!(hint.contains(key), "{width}: {hint}");
                }
            }
        }
    }
}
