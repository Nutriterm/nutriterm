//! Six time-aligned traces and a detailed view of one metric.
mod plot;

use chrono::{Local, NaiveDate};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::app::{App, InputMode};
use crate::nutrition;
use plot::{Dots, Scale};

const METRIC_WEIGHT: i64 = -1;
const METRIC_WATER: i64 = -2;
const HISTORY: usize = 6; // Days before the visible window needed by the first 7-day mean.

struct Series {
    slot: usize,
    id: i64,
    color: Color,
    samples: Vec<Option<f64>>,
    refs: Vec<(f64, &'static str)>,
}

fn average(slice: &[Option<f64>]) -> Option<f64> {
    let count = slice.iter().flatten().count();
    (count > 0).then(|| slice.iter().flatten().sum::<f64>() / count as f64)
}

impl Series {
    fn load(app: &App, slot: usize, start: NaiveDate, profile: &crate::db::UserProfile) -> Self {
        let id = app.chart_metrics[slot];
        let days = app.trend_days + HISTORY as u32;
        let raw = app.cached_trend(id, days, || match id {
            METRIC_WEIGHT => app.db.weight_entries(days).unwrap_or_default(),
            METRIC_WATER => app
                .db
                .daily_water_trend(days)
                .unwrap_or_default()
                .into_iter()
                .map(|(d, v)| (d, f64::from(v)))
                .collect(),
            _ => app.db.daily_nutrient_trend(id, days).unwrap_or_default(),
        });
        let mut samples = vec![None; app.chart_days() + HISTORY];
        for (date, v) in raw {
            let i = (date - start).num_days() + HISTORY as i64;
            if let Some(cell) = samples.get_mut(i as usize) {
                *cell = v.is_finite().then_some(v);
            }
        }
        Self {
            slot,
            id,
            color: metric_color(app, id),
            samples,
            refs: metric_reference_lines(app, id, profile),
        }
    }
    fn values(&self) -> &[Option<f64>] {
        &self.samples[HISTORY..]
    }
    fn rolling(&self) -> Vec<Option<f64>> {
        self.samples
            .windows(7)
            .map(|slice| slice[6].and_then(|_| average(slice)))
            .collect()
    }
    fn amount(&self, v: f64) -> String {
        match self.id {
            METRIC_WATER | nutrition::ENERGY_KCAL => super::format_count(v.round() as i64),
            _ if v.abs() < 1. && v != 0. => number(v),
            _ => format!("{v:.1}"),
        }
    }

    fn display(&self, value: Option<f64>) -> String {
        let num = value.map(|v| self.amount(v)).unwrap_or_else(|| "—".into());
        format!("{num} {}", App::chart_metric_unit(self.id))
    }

    fn target(&self) -> Option<f64> {
        self.refs
            .iter()
            .find(|(_, label)| *label != "UL")
            .map(|r| r.0)
    }
}

fn number(v: f64) -> String {
    if v.abs() >= 1_000_000. || (v != 0. && v.abs() < 0.001) {
        return format!("{v:.1e}");
    }
    if v.abs() >= 1000. {
        return super::format_count(v.round() as i64);
    }
    format!("{v:.3}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

fn metric_color(app: &App, id: i64) -> Color {
    let t = &app.theme;
    match id {
        nutrition::ENERGY_KCAL => t.accent,
        nutrition::PROTEIN => t.good,
        METRIC_WATER | nutrition::CARBOHYDRATE => t.highlight,
        METRIC_WEIGHT | nutrition::TOTAL_FAT => t.meal_snacks,
        nutrition::FIBER => t.warning,
        _ if nutrition::MINERAL_NUTRIENTS.iter().any(|(n, _)| *n == id) => t.over_limit,
        _ => t.accent,
    }
}
/// Reference lines for a chart metric: (value, label) pairs.
fn metric_reference_lines(
    app: &App,
    metric_id: i64,
    profile: &crate::db::UserProfile,
) -> Vec<(f64, &'static str)> {
    let sex = profile.sex.as_deref().unwrap_or("male");
    let age = profile.age.unwrap_or(30);

    match metric_id {
        nutrition::ENERGY_KCAL => {
            let target = profile.calorie_target.unwrap_or(2000) as f64;
            vec![(target, "Target")]
        }
        nutrition::CARBOHYDRATE => vec![(275.0, "RDA")],
        nutrition::TOTAL_FAT => vec![(78.0, "RDA")],
        METRIC_WEIGHT => vec![],
        METRIC_WATER => {
            let target = nutrition::water_target_ml(&app.db) as f64;
            vec![(target, "Target")]
        }
        id => {
            // Try to look up RDA for any nutrient
            if let Some(rda) = app.cached_targets().effective(id, sex, age) {
                let mut lines = Vec::new();
                if let Some(v) = rda.rda {
                    lines.push((v, "RDA"));
                }
                if let Some(v) = rda.ul {
                    lines.push((v, "UL"));
                }
                lines
            } else {
                vec![]
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Layout {
    Plots { columns: u16 },
    List,
    Focus,
}
impl Layout {
    fn for_area(app: &App, area: Rect) -> Self {
        if app.chart_focus {
            Self::Focus
        } else if area.width >= 88 && area.height >= 21 {
            Self::Plots { columns: 2 }
        } else if area.height >= 42 {
            Self::Plots { columns: 1 }
        } else {
            Self::List
        }
    }
    fn panel(self, area: Rect, slot: usize) -> Rect {
        match self {
            Self::Plots { columns } => {
                let rows = 6 / columns;
                let (row, col) = (slot as u16 / columns, slot as u16 % columns);
                let x = area.x + area.width / columns * col;
                let y = area.y + area.height / rows * row;
                let right = if col + 1 == columns {
                    area.right()
                } else {
                    x + area.width / columns - 1
                };
                let bottom = if row + 1 == rows {
                    area.bottom()
                } else {
                    y + area.height / rows - 1
                };
                Rect::new(x + 1, y, right - x - 2, bottom - y)
            }
            Self::Focus => Rect::new(
                area.x + 1,
                area.y,
                area.width - 2,
                area.height - self.table_height(area),
            ),
            Self::List => area,
        }
    }
    fn table_height(self, area: Rect) -> u16 {
        if matches!(self, Self::List) {
            area.height
        } else if area.height >= 30 {
            14
        } else if area.height >= 15 {
            8
        } else {
            6
        }
    }
    fn table_row(self, area: Rect, slot: usize) -> Rect {
        let h = self.table_height(area);
        let top = area.bottom() - h;
        let head = if h >= 8 { 2 } else { 0 };
        let step = (h - head) / 6;
        Rect::new(
            area.x + 1,
            top + head + slot as u16 * step,
            area.width - 2,
            step,
        )
    }
}

fn plot_area(panel: Rect) -> Rect {
    Rect::new(panel.x + 8, panel.y + 2, panel.width - 9, panel.height - 3)
}

fn picker(app: &App, area: Rect) -> (Rect, usize) {
    let width = 38.min(area.width - 4);
    let height = (app.filtered_metrics().len() as u16 + 2).clamp(5, area.height - 2);
    let offset = (app.chart_dropdown_cursor + 1).saturating_sub(height as usize - 2);
    (
        Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        ),
        offset,
    )
}

#[derive(Debug, PartialEq)]
pub(crate) enum Hit {
    Day(usize),
    Slot(usize),
    Picker(usize),
    Item(usize),
}

// Input uses the very same rectangles as the renderer, including after a resize.
pub(crate) fn hit(app: &App, area: Rect, x: u16, y: u16) -> Option<Hit> {
    if area.width < 60 || area.height < 12 || !area.contains((x, y).into()) {
        return None;
    }
    if app.chart_dropdown.is_some() {
        let (r, offset) = picker(app, area);
        if x > r.x && x < r.right() - 1 && y > r.y && y < r.bottom() - 1 {
            let idx = offset + (y - r.y - 1) as usize;
            if idx < app.filtered_metrics().len() {
                return Some(Hit::Item(idx));
            }
        }
        return None;
    }
    let layout = Layout::for_area(app, area);
    for slot in 0..6 {
        let choose = |left| {
            if x < left + 3 {
                Hit::Picker(slot)
            } else {
                Hit::Slot(slot)
            }
        };
        if !matches!(layout, Layout::Plots { .. }) {
            let row = layout.table_row(area, slot);
            if row.contains((x, y).into()) {
                return Some(choose(row.x));
            }
        }
        if matches!(layout, Layout::List) || (app.chart_focus && app.chart_slot != slot) {
            continue;
        }
        let r = layout.panel(area, slot);
        if !r.contains((x, y).into()) {
            continue;
        }
        if y == r.y {
            return Some(choose(r.x));
        }
        let plot = plot_area(r);
        if plot.contains((x, y).into()) {
            let col = (x - plot.x) as usize;
            let age = plot::x(
                plot.width as usize - 1 - col,
                plot.width as usize,
                app.chart_days(),
            );
            return Some(Hit::Day(app.chart_scroll + age));
        }
    }
    None
}

pub fn render(f: &mut Frame, app: &App, area: Rect) {
    let layout = Layout::for_area(app, area);
    let selected = app.chart_days() - 1 - (app.chart_day - app.chart_scroll);
    let start = Local::now().date_naive()
        - chrono::Duration::days((app.chart_scroll + app.chart_days() - 1) as i64);
    let profile = app.db.get_profile().unwrap_or_default();
    let series: Vec<_> = (0..6)
        .map(|slot| Series::load(app, slot, start, &profile))
        .collect();
    match layout {
        Layout::Plots { columns } => {
            if columns == 2 {
                let x = area.x + area.width / 2 - 1;
                for y in area.top()..area.bottom() {
                    f.buffer_mut()[(x, y)]
                        .set_char('│')
                        .set_fg(app.theme.border);
                }
            }
            for s in &series {
                let panel = layout.panel(area, s.slot);
                if panel.bottom() < area.bottom() {
                    f.buffer_mut().set_string(
                        panel.x,
                        panel.bottom(),
                        "─".repeat(panel.width as usize),
                        Style::new().fg(app.theme.border),
                    );
                }
                chart(f, app, panel, s, start, selected);
            }
        }
        Layout::Focus | Layout::List => {
            if app.chart_focus {
                chart(
                    f,
                    app,
                    layout.panel(area, app.chart_slot),
                    &series[app.chart_slot],
                    start,
                    selected,
                );
            }
            table(f, app, area, layout, &series, selected);
        }
    }
    if app.chart_dropdown.is_some() {
        render_dropdown(f, app, area);
    }
    if app.input_mode == InputMode::WeightInput {
        render_weight_input(f, app, area);
    }
}

fn pair(f: &mut Frame, area: Rect, left: Line<'_>, right: Span<'_>) {
    let rw = (right.width() as u16).min(area.width);
    f.buffer_mut()
        .set_line(area.x, area.y, &left, area.width.saturating_sub(rw + 1));
    f.buffer_mut()
        .set_span(area.right() - rw, area.y, &right, rw);
}

fn name(app: &App, s: &Series) -> Line<'static> {
    let selected = app.chart_slot == s.slot;
    let style = if selected {
        app.theme.selected()
    } else {
        Style::new().fg(s.color)
    };
    Line::from(vec![
        Span::styled(
            format!("{}▾", (s.slot + 5) % 10),
            style.add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" {}", App::chart_metric_name(s.id)),
            Style::new().fg(app.theme.fg).add_modifier(Modifier::BOLD),
        ),
    ])
}

fn chart(f: &mut Frame, app: &App, area: Rect, s: &Series, start: NaiveDate, selected: usize) {
    let values = s.values();
    let theme = &app.theme;
    let emph = Style::new().fg(s.color).add_modifier(Modifier::BOLD);
    let dim = Style::new().fg(theme.fg_dim);
    let weight = s.id == METRIC_WEIGHT;
    pair(
        f,
        area,
        name(app, s),
        Span::styled(s.display(values[selected]), emph),
    );
    let captions = if weight {
        let mut points = values.iter().flatten();
        match (points.next(), points.next_back()) {
            (Some(first), Some(last)) => format!("Δ {:+.1} kg", last - first),
            _ => String::new(),
        }
    } else {
        s.refs
            .iter()
            .map(|(v, label)| format!("{label} {}", number(*v)))
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let means = app.chart_focus.then(|| s.rolling());
    let text = if let Some(m) = &means {
        let count = s.samples[selected..=selected + HISTORY]
            .iter()
            .flatten()
            .count();
        let coverage = if count < 7 && m[selected].is_some() {
            format!(" ({count}/7)")
        } else {
            String::new()
        };
        format!("7d avg {}{coverage}", s.display(m[selected]))
    } else {
        format!("avg {}", s.display(average(values)))
    };
    let mut subtitle = vec![Span::styled(text, if app.chart_focus { emph } else { dim })];
    if app.chart_focus && area.width >= 76 {
        subtitle.push(Span::styled(
            if weight {
                "    • daily weight   ⠶ 7d average"
            } else {
                "    ▌ daily total   ⠶ 7d average"
            },
            dim,
        ));
    }
    pair(
        f,
        Rect::new(area.x, area.y + 1, area.width, 1),
        Line::from(subtitle),
        Span::styled(
            captions,
            if weight {
                dim
            } else {
                Style::new().fg(theme.warning)
            },
        ),
    );
    let plot = plot_area(area);
    let labels = if plot.width >= 52 {
        4
    } else if plot.width >= 31 {
        3
    } else {
        2
    };
    for k in 0..labels {
        let j = plot::x(k, labels, values.len());
        let date = start + chrono::Duration::days(j as i64);
        let label = date.format("%b %e").to_string();
        let x = plot.x + plot::x(j, values.len(), plot.width as usize) as u16;
        let x = x.saturating_sub(3).clamp(plot.x, plot.right() - 6);
        f.buffer_mut().set_string(x, plot.bottom(), label, dim);
    }
    let mut extent = values.to_vec();
    if let Some(m) = &means {
        extent.extend(m);
    }
    let Some(scale) = Scale::new(&extent, s.target(), app.chart_focus && !weight) else {
        f.buffer_mut().set_string(
            plot.x,
            plot.y + plot.height / 2,
            "No data in this range",
            dim,
        );
        return;
    };
    let height = plot.height as usize;
    let width = plot.width as usize;
    for (v, y) in [(scale.high, plot.y), (scale.low, plot.bottom() - 1)] {
        let label = number(v);
        f.buffer_mut()
            .set_stringn(area.x, y, format!("{label:>7}"), 7, dim);
        for x in (plot.x..plot.right()).step_by(2) {
            f.buffer_mut()[(x, y)].set_char('·').set_fg(theme.grid);
        }
    }
    for &(val, label) in &s.refs {
        if val < scale.low || val > scale.high {
            continue;
        }
        let y = plot.y + (scale.y(val, height * 4) / 4) as u16;
        for x in (plot.x..plot.right()).step_by(2) {
            f.buffer_mut()[(x, y)]
                .set_char('╌')
                .set_fg(if label == "UL" {
                    theme.over_limit
                } else {
                    theme.warning
                })
                .set_style(Style::new().add_modifier(Modifier::DIM));
        }
    }
    let cursor = plot.x + (plot::x(selected, values.len(), width * 2) / 2) as u16;
    for y in plot.top()..plot.bottom() {
        f.buffer_mut()[(cursor, y)]
            .set_char('┊')
            .set_fg(theme.fg_dim);
    }
    let mut dots = Dots::new(plot);
    if let Some(mean) = means {
        // Plot observations on their own layer so the mean remains legible.
        for (i, &value) in values.iter().enumerate() {
            let Some(value) = value else { continue };
            let x = plot.x + (plot::x(i, values.len(), width * 2) / 2) as u16;
            let y = plot.y + (scale.y(value, height * 4) / 4) as u16;
            if weight {
                f.buffer_mut()[(x, y)].set_char('•').set_fg(theme.fg);
            } else if value > 0. {
                for row in y..plot.bottom() {
                    let cell = &mut f.buffer_mut()[(x, row)];
                    if cell.symbol() == "╌" {
                        continue;
                    }
                    cell.set_char(if width >= 2 * values.len() {
                        '▌'
                    } else {
                        '│'
                    })
                    .set_fg(s.color)
                    .set_style(Style::new().add_modifier(Modifier::DIM));
                }
            }
        }
        dots.plot(&mean, scale);
    } else {
        dots.plot(values, scale);
    }
    dots.draw(f, plot, s.color);
    // Pin the actual selected value, never a missing observation or a mean.
    if let Some(value) = values[selected] {
        let y = plot.y + (scale.y(value, height * 4) / 4) as u16;
        f.buffer_mut()[(cursor, y)]
            .set_char('▪')
            .set_style(emph.remove_modifier(Modifier::DIM));
    }
}

fn table(f: &mut Frame, app: &App, area: Rect, layout: Layout, series: &[Series], selected: usize) {
    let first = layout.table_row(area, 0);
    let wide = first.width >= 89;
    let name_w = if wide { 23 } else { 17 };
    let stats_w = if wide { 49 } else { 27 };
    let x = first.x + name_w;
    let width = first.width - name_w - stats_w;
    let right = first.right();
    let dim = Style::new().fg(app.theme.fg_dim);
    if layout.table_height(area) >= 8 {
        let y = first.y - 1;
        f.buffer_mut().set_string(
            first.x,
            y - 1,
            "─".repeat(first.width as usize),
            Style::new().fg(app.theme.border),
        );
        let day = Local::now().date_naive() - chrono::Duration::days(app.chart_day as i64);
        let label = day.format("%b %e").to_string().to_uppercase();
        for (cx, label) in [
            (first.x, "METRIC"),
            (x, "TREND"),
            (right - stats_w + 8, "AVG"),
            (right - 6, label.as_str()),
        ] {
            f.buffer_mut().set_string(cx, y, label, dim);
        }
        if wide {
            f.buffer_mut().set_string(right - 21, y, "RANGE", dim);
        }
    }
    for s in series {
        let row = layout.table_row(area, s.slot);
        let y = row.y;
        let vals = s.values();
        f.buffer_mut().set_line(row.x, y, &name(app, s), name_w - 1);
        let spark = Rect::new(x, y, width, row.height);
        let mut dots = Dots::new(spark);
        if let Some(scale) = Scale::new(vals, None, false) {
            dots.plot(vals, scale);
            dots.draw(f, spark, s.color);
            if let Some(v) = vals[selected] {
                let dx = plot::x(selected, vals.len(), width as usize * 2) / 2;
                let dy = scale.y(v, row.height as usize * 4) / 4;
                f.buffer_mut()[(x + dx as u16, y + dy as u16)]
                    .set_char('▪')
                    .set_fg(s.color);
            }
        }
        let mean = average(vals)
            .map(|v| s.amount(v))
            .unwrap_or_else(|| "—".into());
        f.buffer_mut()
            .set_stringn(right - stats_w, y, format!("{mean:>11}"), 11, dim);
        if let Some((lo, hi)) = extremes(vals).filter(|_| wide) {
            let range = format!("{}–{}", s.amount(lo), s.amount(hi));
            f.buffer_mut()
                .set_stringn(right - 36, y, format!("{range:>20}"), 20, dim);
        }
        f.buffer_mut().set_stringn(
            right - 15,
            y,
            format!("{:>15}", s.display(vals[selected])),
            15,
            Style::new().fg(s.color).add_modifier(Modifier::BOLD),
        );
    }
}

fn extremes(vals: &[Option<f64>]) -> Option<(f64, f64)> {
    let mut iter = vals.iter().flatten().copied();
    let first = iter.next()?;
    Some(iter.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v))))
}

fn render_dropdown(f: &mut Frame, app: &App, charts_area: Rect) {
    let filtered = app.filtered_metrics();
    let has_filter = !app.chart_dropdown_filter.is_empty();
    let (overlay, scroll_offset) = picker(app, charts_area);
    super::clear(f, app, overlay);

    let title = if has_filter {
        format!(" Search: {} ", app.chart_dropdown_filter)
    } else {
        " Select Metric (type to search) ".to_string()
    };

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

    let mut lines: Vec<Line> = Vec::new();

    // Scrollable list — show items around cursor
    let cursor = app.chart_dropdown_cursor;
    let visible_rows = inner.height as usize;
    for (list_i, &metric_id) in filtered
        .iter()
        .enumerate()
        .skip(scroll_offset)
        .take(visible_rows)
    {
        let name = App::chart_metric_name(metric_id);
        let unit = App::chart_metric_unit(metric_id);
        let is_selected = list_i == cursor;
        let marker = if is_selected { "▸ " } else { "  " };
        let style = if is_selected {
            Style::default()
                .fg(metric_color(app, metric_id))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg_dim)
        };
        lines.push(Line::from(vec![
            Span::styled(marker, style),
            Span::styled(name, style),
            Span::styled(
                format!(" ({})", unit),
                Style::default().fg(app.theme.fg_dim),
            ),
        ]));
    }

    if filtered.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No match",
            Style::default().fg(app.theme.fg_dim),
        )));
    }

    f.render_widget(Paragraph::new(lines), inner);
}

fn render_weight_input(f: &mut Frame, app: &App, area: Rect) {
    let unit_label = if app.weight_unit_kg { "kg" } else { "lbs" };
    let title = format!(" Log Weight ({}) ", unit_label);
    let width = 40u16.min(area.width);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = area.height / 2;
    let input_area = Rect::new(x, y, width, 3);

    let block = Block::default()
        .title(Span::styled(
            title,
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(input_area);
    super::clear(f, app, input_area);
    f.render_widget(block, input_area);

    let input_style = if app.weight_unit_focus {
        Style::default().fg(app.theme.fg)
    } else {
        Style::default()
            .fg(app.theme.fg)
            .add_modifier(Modifier::BOLD)
    };
    let cursor_char = if app.weight_unit_focus { "" } else { "_" };

    let btn_style = if app.weight_unit_focus {
        app.theme.selected().add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(app.theme.fg_dim)
    };

    let line = Line::from(vec![
        Span::styled(
            format!("> {}{}", app.input_buffer, cursor_char),
            input_style,
        ),
        Span::raw("  "),
        Span::styled(format!(" {} ▾ ", unit_label), btn_style),
    ]);
    f.render_widget(Paragraph::new(line), inner);

    // Unit dropdown overlay
    if app.weight_unit_open {
        let opts = ["kg", "lbs"];
        let dd_x = inner.x + 2 + app.input_buffer.len() as u16 + 4;
        let dd_y = inner.y + 1;
        let dd_w = 7u16;
        let dd_h = 4u16; // 2 options + 2 borders
        let dd_area = Rect::new(dd_x, dd_y, dd_w, dd_h);
        super::clear(f, app, dd_area);

        let dd_block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(app.theme.accent));
        let dd_inner = dd_block.inner(dd_area);
        f.render_widget(dd_block, dd_area);

        let mut dd_lines = Vec::new();
        for (i, opt) in opts.iter().enumerate() {
            if i == app.weight_unit_cursor {
                dd_lines.push(Line::from(Span::styled(
                    format!("{:<width$}", opt, width = dd_inner.width as usize),
                    app.theme.selected().add_modifier(Modifier::BOLD),
                )));
            } else {
                dd_lines.push(Line::from(Span::styled(
                    format!("{:<width$}", opt, width = dd_inner.width as usize),
                    Style::default().fg(app.theme.fg),
                )));
            }
        }
        f.render_widget(Paragraph::new(dd_lines), dd_inner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

    fn sample() -> App {
        let db = crate::db::Database::open_in_memory().unwrap();
        let today = Local::now().date_naive();
        for (age, amount) in [(0, 2200), (2, 1800), (8, 1200), (27, 2300)] {
            db.log_water(today - chrono::Duration::days(age), amount)
                .unwrap();
        }
        db.log_weight(today, 72., None).unwrap();
        db.log_weight(today - chrono::Duration::days(2), 70., None)
            .unwrap();
        let mut app = App::new(crate::config::Config::default(), db);
        app.chart_metrics = [
            METRIC_WATER,
            METRIC_WEIGHT,
            nutrition::PROTEIN,
            nutrition::ENERGY_KCAL,
            nutrition::FIBER,
            nutrition::IRON,
        ];
        app
    }

    #[test]
    fn sparse_series_use_the_same_dates_and_keep_previous_week() {
        let app = sample();
        let profile = app.db.get_profile().unwrap_or_default();
        let first = Local::now().date_naive() - chrono::Duration::days(26);
        let water = Series::load(&app, 0, first, &profile);
        let weight = Series::load(&app, 1, first, &profile);
        assert_eq!(&weight.values()[24..], &[Some(70.), None, Some(72.)]);
        assert_eq!(&water.values()[24..], &[Some(1800.), None, Some(2200.)]);
        assert_eq!(water.rolling()[26], Some(2000.));
        assert_eq!(water.rolling()[25], None);
        assert_eq!(water.rolling()[24], Some(1500.));
        assert_eq!(average(weight.values()), Some(71.));
    }

    #[test]
    fn upper_limit_outside_iron_trace_is_caption_only() {
        let app = sample();
        let profile = app.db.get_profile().unwrap_or_default();
        let iron = Series::load(&app, 5, Local::now().date_naive(), &profile);
        assert!(iron.refs.iter().any(|&(_, label)| label == "UL"));
        let scale = Scale::new(&[Some(16.), Some(22.)], iron.target(), false).unwrap();
        assert!(scale.high >= 22. && scale.high < 45.);
        assert!(scale.low <= iron.target().unwrap());
    }

    #[test]
    fn focus_and_traces_render_all_six_slots_at_minimum_and_large_sizes() {
        let mut app = sample();
        for (w, h) in [
            (60, 16),
            (64, 20),
            (80, 24),
            (80, 46),
            (88, 25),
            (109, 37),
            (128, 47),
        ] {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            for focus in [true, false] {
                app.chart_focus = focus;
                for zoom in [0, 2, 4] {
                    app.chart_zoom = zoom;
                    term.draw(|f| render(f, &app, Rect::new(0, 3, w, h - 4)))
                        .unwrap();
                    let text = term
                        .backend()
                        .buffer()
                        .content
                        .iter()
                        .map(|c| c.symbol())
                        .collect::<String>();
                    for id in app.chart_metrics {
                        assert!(
                            text.contains(App::chart_metric_name(id)),
                            "{w}x{h} {focus} {id}"
                        );
                    }
                    assert!(text.contains("2,200 ml"));
                    assert!(text.contains("72.0 kg"));
                    assert_eq!(text.contains("7d avg"), focus);
                    assert!(text.chars().any(|c| ('\u{2801}'..='\u{28ff}').contains(&c)));
                }
            }
        }
    }

    #[test]
    fn pointer_tracks_panel_dates_and_scrolled_picker() {
        let mut app = sample();
        let area = Rect::new(0, 3, 127, 40);
        let r = Layout::for_area(&app, area).panel(area, 4);
        assert_eq!(hit(&app, area, r.x, r.y), Some(Hit::Picker(4)));
        assert_eq!(hit(&app, area, r.x + 4, r.y), Some(Hit::Slot(4)));
        let p = plot_area(r);
        assert_eq!(hit(&app, area, p.right() - 1, p.y), Some(Hit::Day(0)));
        assert_eq!(hit(&app, area, p.x, p.y), Some(Hit::Day(26)));
        app.chart_dropdown = Some(4);
        app.chart_dropdown_cursor = app.filtered_metrics().len() - 1;
        let (overlay, offset) = picker(&app, area);
        assert!(offset > 0);
        assert_eq!(
            hit(&app, area, overlay.x + 2, overlay.bottom() - 2),
            Some(Hit::Item(app.chart_dropdown_cursor))
        );
    }
}
