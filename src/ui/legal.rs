//! Read-only legal disclaimer overlay opened from Options → Legal.
//!
//! Pulls long-form copy from `crate::legal::LEGAL_PANEL_LINES` so the
//! source of truth lives in one place (next to `FIRST_RUN_PROMPT`).
//! Scrollable; Esc / q returns to the Options menu.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;

use crate::app::App;

pub fn render(f: &mut Frame, app: &App, area: Rect) {
    let width = area.width.clamp(48, 68);
    let target_height = ((area.height as u32) * 4 / 5) as u16;
    let height = target_height.clamp(16, 48).min(area.height);
    let x = area.width.saturating_sub(width) / 2;
    let y = area.height.saturating_sub(height) / 2;
    let overlay = Rect::new(x, y, width, height);

    f.render_widget(Clear, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Legal & Disclaimer ",
            Style::default()
                .fg(app.theme.warning)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.warning));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    // content / sep / footer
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
    let scroll = app.legal_scroll.min(max_scroll);
    let content = Paragraph::new(lines)
        .scroll((scroll, 0))
        .wrap(Wrap { trim: false });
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
            "Esc",
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(": back to Options", Style::default().fg(app.theme.fg_dim)),
    ]);
    f.render_widget(Paragraph::new(footer), chunks[2]);
}
