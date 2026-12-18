//! Both views of Rate use the last rendered geometry for clicks.
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::{selector, weight_goal_presets};
use crate::app::{App, InputMode};
use crate::nutrition::kcal_delta_per_day;

const ZERO: usize = 4;
const LAST: usize = 8;
const FIRST: usize = 4;

#[derive(Clone, Copy)]
pub(crate) enum GoalTarget {
    Step(i32),
    Preset(usize),
    Custom,
}

#[derive(Clone, Copy)]
pub(super) struct GoalLayout {
    pub(super) rate_line: usize,
    arrows: Option<(usize, usize)>,
    detail: Detail,
}

#[derive(Clone, Copy)]
enum Detail {
    Scale {
        line: usize,
        custom: Option<usize>,
    },
    Table {
        line: usize,
        rows: [Option<GoalTarget>; 10],
    },
}

impl GoalLayout {
    pub(super) fn hit(self, width: usize, col: usize, line: usize) -> Option<GoalTarget> {
        if line == self.rate_line {
            let (left, right) = self.arrows?;
            // Include one space on either side, leaving the rate and unit editable.
            return if col.abs_diff(left) <= 1 {
                Some(GoalTarget::Step(-1))
            } else if col.abs_diff(right) <= 1 {
                Some(GoalTarget::Step(1))
            } else if (left..right).contains(&col) {
                Some(GoalTarget::Custom)
            } else {
                None
            };
        }
        match self.detail {
            Detail::Table { line: top, rows } => *rows.get(line.checked_sub(top)?)?,
            Detail::Scale { line: top, custom } => {
                let scale = Scale::new(width);
                if line == top && Some(col) == custom {
                    return Some(GoalTarget::Custom);
                }
                if line == top + 1 {
                    return (0..=LAST)
                        .find(|&i| scale.labeled(i) && scale.x(i).abs_diff(col) <= 2)
                        .map(GoalTarget::Preset);
                }
                if line != top || !(FIRST..=scale.x(LAST)).contains(&col) {
                    return None;
                }
                (0..=LAST)
                    .min_by_key(|&i| scale.x(i).abs_diff(col))
                    .map(GoalTarget::Preset)
            }
        }
    }
}

struct Scale {
    span: usize,
}

impl Scale {
    fn new(width: usize) -> Self {
        // Leave two cells on either side of the five-character end labels.
        Self {
            span: width.saturating_sub(2 * FIRST + 1),
        }
    }

    fn x(&self, i: usize) -> usize {
        FIRST + (i * self.span + LAST / 2) / LAST
    }

    fn labeled(&self, i: usize) -> bool {
        self.span >= 6 * LAST || i.is_multiple_of(ZERO)
    }

    // The diamond for a custom amount never covers a preset, even if the
    // nearest terminal cell is a tick. An arrow indicates an off-scale rate.
    fn marker(&self, presets: &[f64], v: f64) -> (usize, &'static str) {
        if v < presets[0] {
            return (FIRST - 1, "◀");
        }
        if v > presets[LAST] {
            return (self.x(LAST) + 1, "▶");
        }
        let hi = presets.partition_point(|p| *p < v).clamp(1, LAST);
        let a = self.x(hi - 1);
        let b = self.x(hi);
        let fraction = (v - presets[hi - 1]) / (presets[hi] - presets[hi - 1]);
        let x = a + ((b - a) as f64 * fraction).round() as usize;
        (x.clamp(a + 1, b - 1), "◇")
    }

    fn render(
        &self,
        lines: &mut Vec<Line<'_>>,
        app: &App,
        value: Option<f64>,
        active: Option<usize>,
    ) -> Detail {
        let dim = Style::default().fg(app.theme.fg_dim);
        let rule = Style::default().fg(app.theme.border);
        let accent = Style::default().fg(app.theme.accent);
        let presets = weight_goal_presets(app);
        let marker = value
            .filter(|_| active.is_none())
            .map(|v| self.marker(presets, v));
        let mut track = Line::default();
        let mut labels = Line::default();
        for (i, &p) in presets.iter().enumerate() {
            let on = active == Some(i);
            let x = self.x(i);
            let fill = if i == 0 { " " } else { "─" };
            if let Some((col, glyph)) = marker.filter(|(col, _)| *col < x && *col >= track.width())
            {
                track.push_span(Span::styled(fill.repeat(col - track.width()), rule));
                track.push_span(Span::styled(glyph, accent));
            }
            track.push_span(Span::styled(fill.repeat(x - track.width()), rule));
            let tick = match i {
                _ if on => "◆",
                0 => "├",
                LAST => "┤",
                _ => "┼",
            };
            track.push_span(Span::styled(tick, if on { accent } else { rule }));
            if self.labeled(i) {
                labels.push_span(" ".repeat(x - 2 - labels.width()));
                labels.push_span(Span::styled(
                    format!("{:>5}", format_rate(app, p)),
                    if on { accent } else { dim },
                ));
            }
        }
        if let Some((_, glyph)) = marker.filter(|(col, _)| *col > self.x(LAST)) {
            track.push_span(Span::styled(glyph, accent));
        }
        let line = lines.len();
        lines.push(track);
        lines.push(labels);
        Detail::Scale {
            line,
            custom: marker.map(|(col, _)| col),
        }
    }
}

fn format_rate(app: &App, rate: f64) -> String {
    if rate == 0.0 {
        "0.00".into()
    } else {
        format!("{rate:+.prec$}", prec = app.goal_precision(rate))
    }
}

fn budget(kg: f64) -> String {
    let delta = kcal_delta_per_day(kg).round();
    if delta == 0.0 {
        "0".into()
    } else {
        format!("{delta:+.0}")
    }
}

pub(super) fn display_rate(app: &App, saved_kg: Option<f64>) -> String {
    format_rate(app, saved_kg.unwrap_or_default() * app.goal_factor())
}

fn render_table(
    lines: &mut Vec<Line<'_>>,
    app: &App,
    width: usize,
    available: usize,
    value: Option<f64>,
    active: Option<usize>,
) -> Detail {
    let dim = Style::default().fg(app.theme.fg_dim);
    let rule = Style::default().fg(app.theme.border);
    let accent = Style::default().fg(app.theme.accent);
    let presets = weight_goal_presets(app);
    let mut entries: Vec<_> = presets
        .iter()
        .copied()
        .enumerate()
        .map(|(i, p)| (p, GoalTarget::Preset(i), active == Some(i)))
        .collect();
    if let Some(v) = value.filter(|_| active.is_none()) {
        let i = entries.partition_point(|(p, _, _)| *p < v);
        entries.insert(i, (v, GoalTarget::Custom, true));
    }

    let unit = if app.weight_unit_kg { "kg/wk" } else { "lb/wk" };
    let rate_col = if width >= 54 { 19 } else { 12 };
    let right = width - 2;
    let half = (right - 7 - (rate_col + 7) - 1) / 2;
    let axis = rate_col + 7 + half;
    let max = presets[LAST].max(value.unwrap_or_default().abs());
    let gap = right - rate_col - 5;
    let header = format!(
        "  {:<w$}{unit}{:>gap$}",
        "Goal",
        "Δ kcal/day",
        w = rate_col - 2
    );
    lines.push(Line::from(Span::styled(
        header,
        dim.add_modifier(Modifier::BOLD),
    )));

    // On short screens leave the editor visible. Follow the selected row and
    // mark any clipped end, keeping clicks relative to the visible slice.
    let count = entries.len().min(available.saturating_sub(1));
    let current = entries.iter().position(|e| e.2).unwrap_or(ZERO);
    let start = current.saturating_sub(count / 2).min(entries.len() - count);
    let line = lines.len();
    let mut rows = [None; 10];
    let lose = active.filter(|&p| p < ZERO).unwrap_or(0);
    let gain = active.filter(|&p| p > ZERO).unwrap_or(ZERO + 1);
    for (offset, &(v, target, on)) in entries[start..start + count].iter().enumerate() {
        rows[offset] = Some(target);
        let name = match target {
            GoalTarget::Custom => "Custom",
            GoalTarget::Preset(ZERO) => "Maintain",
            GoalTarget::Preset(i) if i == lose => "Lose",
            GoalTarget::Preset(i) if i == gain => "Gain",
            _ => "",
        };
        let text = if on {
            accent.add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg)
        };
        let mut row = Line::from(vec![
            Span::styled(if on { "◆ " } else { "  " }, accent),
            Span::styled(
                format!("{name:<w$}", w = rate_col - 2),
                if on { text } else { dim },
            ),
            Span::styled(format!("{:>5}", format_rate(app, v)), text),
        ]);
        let len = if v == 0.0 {
            0
        } else {
            ((half as f64 * v.abs() / max).round() as usize).clamp(1, half)
        };
        let bar = Span::styled("━".repeat(len), if on { accent } else { dim });
        row.push_span(" ".repeat(axis - row.width() - if v < 0.0 { len } else { 0 }));
        if v < 0.0 {
            row.push_span(bar.clone());
        }
        row.push_span(Span::styled(
            if v == 0.0 { "┼" } else { "│" },
            if on { accent } else { rule },
        ));
        if v > 0.0 {
            row.push_span(bar);
        }
        let delta = budget(v / app.goal_factor());
        row.push_span(Span::styled(
            format!("{delta:>w$}", w = right - row.width()),
            text,
        ));
        if offset == 0 && start > 0 {
            row.push_span(Span::styled(" ↑", dim));
        } else if offset + 1 == count && start + count < entries.len() {
            row.push_span(Span::styled(" ↓", dim));
        }
        lines.push(row);
    }
    Detail::Table { line, rows }
}

/// The selector and editor are shared between both views.
pub(super) fn append(
    lines: &mut Vec<Line<'_>>,
    app: &App,
    width: usize,
    height: usize,
    saved_kg: Option<f64>,
) -> (usize, GoalLayout) {
    let focused = app.profile_cursor == 10 && app.profile_chart_focus.is_none();
    let editing = focused && app.profile_editing && app.input_mode == InputMode::EditProfile;
    let unit = if app.weight_unit_kg { "kg/wk" } else { "lb/wk" };
    let draft = if editing {
        app.goal_draft_kg()
    } else {
        Ok(saved_kg.unwrap_or_default())
    };
    let value = draft.ok().map(|kg| kg * app.goal_factor());
    let active = value.and_then(|v| {
        weight_goal_presets(app)
            .iter()
            .position(|p| (v - p).abs() < 1e-6)
    });
    let dim = Style::default().fg(app.theme.fg_dim);
    let top = lines.len();
    lines.push(Line::from(Span::styled(
        "  WEIGHT GOAL",
        dim.add_modifier(Modifier::BOLD),
    )));
    let mut unit_col = 0;
    let (mut row, arrows) = if editing {
        let input = Style::default().fg(app.theme.accent);
        let field = if app.profile_unit_focus {
            input
        } else if app.goal_selected() {
            input.add_modifier(Modifier::UNDERLINED)
        } else {
            input.add_modifier(Modifier::BOLD)
        };
        let mut row = Line::from(vec![
            Span::styled(
                "▸ Rate             ",
                Style::default()
                    .fg(app.theme.fg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    "{}{}  ",
                    if unicode_width::UnicodeWidthStr::width(app.input_buffer.as_str()) <= 7 {
                        app.input_buffer.as_str()
                    } else {
                        "…"
                    },
                    if app.profile_unit_focus { " " } else { "_" }
                ),
                field,
            ),
        ]);
        unit_col = row.width();
        let btn = if app.profile_unit_focus {
            app.theme.selected().add_modifier(Modifier::BOLD)
        } else {
            dim
        };
        row.push_span(Span::styled(format!(" {unit} ▾ "), btn));
        (row, None)
    } else {
        let (row, arrows) = selector(app, 10, "Rate", display_rate(app, saved_kg), unit);
        (row, Some(arrows))
    };
    let (hint, hint_style) = match draft {
        Err(msg) => (msg.to_owned(), Style::default().fg(app.theme.warning)),
        Ok(_) if app.write_failed && editing => (
            "Save failed. Retry or press Esc".to_owned(),
            Style::default().fg(app.theme.warning),
        ),
        Ok(0.0) => ("Maintain".to_owned(), dim),
        Ok(kg) => {
            let kind = if active.is_none() {
                "Custom"
            } else if kg < 0.0 {
                "Lose"
            } else {
                "Gain"
            };
            (format!("{kind} ({} kcal/day)", budget(kg)), dim)
        }
    };
    let hint = Span::styled(format!("  {hint}"), hint_style);
    if width < 60 || row.width() + hint.width() > width {
        lines.push(row);
        lines.push(Line::from(hint));
    } else {
        row.push_span(hint);
        lines.push(row);
    }
    let detail = if app.goal_table {
        let remaining = height.saturating_sub(lines.len() - top);
        render_table(lines, app, width, remaining, value, active)
    } else {
        lines.push(Line::default());
        Scale::new(width).render(lines, app, value, active)
    };
    let layout = GoalLayout {
        rate_line: top + 1,
        arrows,
        detail,
    };
    (unit_col, layout)
}
