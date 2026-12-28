//! Read-only legal disclaimer overlay opened from Options → Legal.
//!
//! Pulls long-form copy from `crate::legal::LEGAL_PANEL_LINES` so the
//! source of truth lives in one place (next to `FIRST_RUN_PROMPT`).
//! Scrollable; Esc / q returns to the Options menu.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::app::App;

/// Reflow whole paragraphs, including on 60-column terminals. Count the
/// actual rows so the last paragraph can always be scrolled into view.
pub(super) fn lines(width: u16) -> Vec<Line<'static>> {
    let mut lines = vec![];
    for group in crate::legal::LEGAL_PANEL_LINES.split(|s| s.is_empty()) {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.extend(
            super::wrap_words(&group.join(" "), width.into())
                .into_iter()
                .map(Line::from),
        );
    }
    lines
}

pub fn render(f: &mut Frame, app: &App, area: Rect) {
    let width = area.width.clamp(48, 68);
    let target_height = ((area.height as u32) * 4 / 5) as u16;
    let height = target_height.clamp(16, 48).min(area.height);
    let x = area.width.saturating_sub(width) / 2;
    let y = area.height.saturating_sub(height) / 2;
    let overlay = Rect::new(x, y, width, height);

    super::clear(f, app, overlay);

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

    let text = chunks[0].inner(ratatui::layout::Margin::new(2, 0));
    let lines = lines(text.width);
    let end = (lines.len() as u16).saturating_sub(text.height);
    let scroll = app.legal_scroll.min(end);
    f.render_widget(Paragraph::new(lines).scroll((scroll, 0)), text);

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
    super::popup::hints(app, chunks[2], &footer);
    f.render_widget(Paragraph::new(footer), chunks[2]);
}
