use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use ratatui::Frame;

use crate::app::App;

/// Modal first-launch disclaimer. Shown over the (empty) diary on a
/// fresh data directory; user must press Enter to continue.
pub fn render_disclaimer(f: &mut Frame, app: &App, area: Rect) {
    let width = area.width.clamp(48, 70);
    // Content cap = LEGAL_PANEL_LINES + 1 sep + 1 footer + 2 borders.
    // Don't grow past that (avoids dead rows at the bottom on tall
    // terminals); still scale down on short ones via the *9/10 target.
    let content_cap = crate::legal::LEGAL_PANEL_LINES.len() as u16 + 4;
    let target_height = ((area.height as u32) * 9 / 10) as u16;
    let height = target_height.min(content_cap).max(18).min(area.height);
    let x = area.width.saturating_sub(width) / 2;
    let y = area.height.saturating_sub(height) / 2;
    let overlay = Rect::new(x, y, width, height);

    f.render_widget(Clear, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Welcome to Nutriterm — please read ",
            Style::default()
                .fg(app.theme.warning)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.warning));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(inner);

    let body_style = Style::default().fg(app.theme.fg);
    let lines: Vec<Line<'static>> = crate::legal::LEGAL_PANEL_LINES
        .iter()
        .map(|s| {
            Line::from(vec![
                Span::raw("  "),
                Span::styled(s.to_string(), body_style),
            ])
        })
        .collect();

    let content_height = chunks[0].height as usize;
    let max_scroll = lines.len().saturating_sub(content_height) as u16;
    let scroll = app.first_run_disclaimer_scroll.min(max_scroll);
    // No Wrap: LEGAL_PANEL_LINES is hand-wrapped to ≤60 cols and the
    // body has at least that much room. With `Wrap { trim: false }`
    // each empty line renders as two display rows AND the Paragraph's
    // scroll offset stops moving in lockstep with the source lines —
    // pressing Down "scrolls" but the visible content barely changes.
    let content = Paragraph::new(lines).scroll((scroll, 0));
    f.render_widget(content, chunks[0]);

    let sep = "─".repeat(inner.width as usize);
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            sep,
            Style::default().fg(app.theme.border),
        ))),
        chunks[1],
    );

    let footer = Line::from(vec![
        Span::raw("  "),
        Span::styled(
            "↑/↓",
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(": scroll   ", Style::default().fg(app.theme.fg_dim)),
        Span::styled(
            " Enter ",
            Style::default()
                .fg(app.theme.bg)
                .bg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(": I acknowledge   ", Style::default().fg(app.theme.fg_dim)),
        Span::styled(
            "Ctrl+C",
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(": quit", Style::default().fg(app.theme.fg_dim)),
    ]);
    f.render_widget(Paragraph::new(footer), chunks[2]);
}
