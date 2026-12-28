// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
//! In-app help overlay (`?`).
//!
//! Barebones reference card — two columns of (key, description) pairs
//! with light subgroup headers, scoped to the current view (1 Diary /
//! 2 Nutrients / 3 Trends / 4 Profile). Modeled after lazygit and
//! btop's help panels: no narrative, no cross-references, just the
//! keys you can press here. The status bar already does the per-mode
//! "what does this row understand" hinting, so this overlay only has
//! to cover view-level shortcuts.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::app::{App, View};

/// Width of the key column inside the body, in characters. Long enough
/// for "5/6/7/8/9/0" but tight enough that the description column
/// gets the lion's share of the panel width.
const KEY_COL: usize = 22;

/// Chrome rows around the body: top border + bottom border + the
/// pre-footer separator + the footer line.
const CHROME_ROWS: u16 = 4;

pub fn view_help_line_count(view: View) -> usize {
    let view_specific = match view {
        View::Diary => 25, // 1 blank + 1 group + 4 + 1 + 1 + 10 + 1 + 1 + 5
        View::Dashboard => 8,
        View::Trends => 22,
        View::Profile => 19, // 1 + 1 + 4 + 1 + 1 + 6 + 1 + 1 + 3
    };
    let global_tail = 8; // 1 blank + 1 group + 6 entries
    view_specific + global_tail
}

/// Compute the overlay's screen rectangle for a given terminal area.
/// Height fits the current view's content (no dead space at the
/// bottom for sparse panels like Nutrients); width stays fixed so
/// the panel doesn't bounce around as the user switches views.
/// Lives here (not inlined into `render`) so the mouse handler in
/// `App::handle_mouse` can decide whether a click landed inside or
/// outside the overlay without duplicating the sizing math.
pub fn overlay_rect(area: Rect, view: View) -> Rect {
    let width = area.width.clamp(40, 64);
    let needed = view_help_line_count(view) as u16 + CHROME_ROWS;
    let height = needed.min(area.height);
    let x = area.width.saturating_sub(width) / 2;
    let y = area.height.saturating_sub(height) / 2;
    Rect::new(x, y, width, height)
}

pub fn render(f: &mut Frame, app: &App, area: Rect) {
    let overlay = overlay_rect(area, app.view);

    super::clear(f, app, overlay);

    let title = format!(" Help — {} ", app.view.label());
    let block = Block::default()
        .title(Span::styled(
            title,
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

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

    let lines = view_help_lines(app, app.view);
    let content_height = chunks[0].height as usize;
    let max_scroll = lines.len().saturating_sub(content_height) as u16;
    let scroll = app.help_scroll.min(max_scroll);
    let content = Paragraph::new(lines).scroll((scroll, 0));
    f.render_widget(content, chunks[0]);

    let sep = "─".repeat(inner.width as usize);
    let sep_style = Style::default().fg(app.theme.border);
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(sep, sep_style))),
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
            "?/Esc",
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(": close", Style::default().fg(app.theme.fg_dim)),
    ]);
    super::popup::hints(app, chunks[2], &footer);
    f.render_widget(Paragraph::new(footer), chunks[2]);
}

// ── Row helpers ────────────────────────────────────────────────────

fn kv(k: &'static str, desc: &'static str, key_style: Style, body_style: Style) -> Line<'static> {
    Line::from(vec![
        Span::raw("  "),
        Span::styled(format!("{:<width$}", k, width = KEY_COL), key_style),
        Span::styled(desc.to_string(), body_style),
    ])
}

fn group(label: &'static str, dim: Style) -> Line<'static> {
    Line::from(vec![
        Span::raw("  "),
        Span::styled(format!("─── {} ───", label), dim),
    ])
}

fn blank() -> Line<'static> {
    Line::from("")
}

// ── Per-view content ───────────────────────────────────────────────

pub fn view_help_lines(app: &App, view: View) -> Vec<Line<'static>> {
    let body = Style::default().fg(app.theme.fg);
    let dim = Style::default().fg(app.theme.fg_dim);
    let key = Style::default()
        .fg(app.theme.fg)
        .add_modifier(Modifier::BOLD);

    let mut lines = match view {
        View::Diary => diary_lines(key, body, dim),
        View::Dashboard => nutrients_lines(key, body, dim),
        View::Trends => trends_lines(key, body, dim),
        View::Profile => profile_lines(key, body, dim),
    };

    // Every view shares the same global tail — kept here (not in each
    // view) so adding a new global key only updates one place.
    lines.push(blank());
    lines.push(group("Global", dim));
    lines.push(kv("/", "Search by food name or barcode", key, body));
    lines.push(kv("o", "Options", key, body));
    lines.push(kv("o u", "Check for updates", key, body));
    lines.push(kv("1 / 2 / 3 / 4", "Switch view", key, body));
    lines.push(kv("?", "Toggle help", key, body));
    lines.push(kv("q", "Quit", key, body));
    lines
}

fn diary_lines(key: Style, body: Style, dim: Style) -> Vec<Line<'static>> {
    vec![
        blank(),
        group("Navigation", dim),
        kv("↑/↓", "Move cursor", key, body),
        kv("←/→", "Previous / next day", key, body),
        kv("PgUp/PgDn", "Page scroll", key, body),
        kv("t", "Jump to today", key, body),
        blank(),
        group("Diary actions", dim),
        kv("a", "Add food", key, body),
        kv(
            "r, then 1-9 or Enter",
            "Repeat a food, last serving",
            key,
            body,
        ),
        kv("A", "Add calories only", key, body),
        kv("e", "Edit serving", key, body),
        kv("d", "Delete entry / meal", key, body),
        kv("m", "Move entry to another meal", key, body),
        kv("c", "Day actions menu", key, body),
        kv("F8", "Sync now or set up self-hosting", key, body),
        kv("o s", "Sync settings and preview", key, body),
        kv("Enter", "Open / edit row under cursor", key, body),
        blank(),
        group("Clipboard & undo", dim),
        kv("Ctrl+C", "Copy entry / meal / day", key, body),
        kv("Ctrl+X", "Cut entry / meal", key, body),
        kv("Ctrl+V", "Paste", key, body),
        kv("Ctrl+Z", "Undo last change or whole paste", key, body),
        kv("Esc", "Clear selection / clipboard", key, body),
    ]
}

fn nutrients_lines(key: Style, body: Style, dim: Style) -> Vec<Line<'static>> {
    vec![
        blank(),
        group("Navigation", dim),
        kv("↑/↓", "Scroll list", key, body),
        kv("←/→", "Previous / next day", key, body),
        kv("t", "Jump to today", key, body),
        group("Coverage", dim),
        kv("—", "No reported value", key, body),
        kv("+?", "Some foods have no value", key, body),
    ]
}

fn trends_lines(key: Style, body: Style, dim: Style) -> Vec<Line<'static>> {
    vec![
        blank(),
        group("Charts", dim),
        kv("←/→ or hover", "Inspect a day on the charts", key, body),
        kv("Home / t or End", "Oldest day / today", key, body),
        kv("↑/↓", "Select a chart slot", key, body),
        kv("+/-", "Zoom in / out", key, body),
        kv("5/6/7/8/9/0", "Focus a metric by its number", key, body),
        kv("b / Enter", "Toggle Focus and Traces", key, body),
        kv("a / Esc", "Return to Traces", key, body),
        kv("m / click ▾", "Change the selected metric", key, body),
        kv("Click title or row", "Focus that metric", key, body),
        blank(),
        group("Traces plots · 88×25 or 46 rows · settings saved", dim),
        kv("f", "Fill · Bars, Line, Tint, Fade", key, body),
        kv("y", "Axis · Zero or Auto", key, body),
        kv("c", "Cycle cursor styles", key, body),
        blank(),
        group("In metric picker", dim),
        kv("type", "Filter metrics by name", key, body),
        kv("↑/↓ or PgUp/PgDn", "Navigate list", key, body),
        kv("Enter", "Pick metric for this slot", key, body),
        kv("Esc", "Close without changing the metric", key, body),
    ]
}

fn profile_lines(key: Style, body: Style, dim: Style) -> Vec<Line<'static>> {
    vec![
        blank(),
        group("Navigation", dim),
        kv("↑/↓", "Move between fields", key, body),
        kv("←/→", "Toggle / cycle selection", key, body),
        kv("Enter", "Edit current field", key, body),
        kv("v on Rate", "Switch scale / budget table", key, body),
        blank(),
        group("Inline trend charts", dim),
        kv("5", "Focus weight chart", key, body),
        kv("6", "Focus sleep chart", key, body),
        kv("7", "Focus body-fat chart", key, body),
        kv("←/→ when focused", "Scroll chart", key, body),
        kv("+/- when focused", "Zoom in / out", key, body),
        kv("Esc", "Unfocus chart", key, body),
        blank(),
        group("Inline nutrient targets", dim),
        kv("←/→", "Toggle RDA / UL field", key, body),
        kv("Enter", "Edit target", key, body),
        kv("d", "Reset to default", key, body),
    ]
}
