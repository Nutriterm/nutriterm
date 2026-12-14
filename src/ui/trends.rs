use chrono::Datelike;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use ratatui::Frame;

use crate::app::{App, InputMode};
use crate::nutrition;

// Special metric IDs
const METRIC_WEIGHT: i64 = -1;
const METRIC_WATER: i64 = -2;

pub fn render(f: &mut Frame, app: &App, area: Rect) {
    render_charts(f, app, area);

    // Dropdown overlay (on top of everything)
    if let Some(chart_idx) = app.chart_dropdown {
        render_dropdown(f, app, area, chart_idx);
    }

    if app.input_mode == InputMode::WeightInput {
        render_weight_input(f, app, area);
    }
}

fn load_metric_data(app: &App, metric_id: i64, days: u32) -> Vec<(chrono::NaiveDate, f64)> {
    app.cached_trend(metric_id, days, || read_metric_data(app, metric_id, days))
}

fn read_metric_data(app: &App, metric_id: i64, days: u32) -> Vec<(chrono::NaiveDate, f64)> {
    let raw = match metric_id {
        METRIC_WEIGHT => app.db.weight_entries(days).unwrap_or_default(),
        METRIC_WATER => {
            let data = app.db.daily_water_trend(days).unwrap_or_default();
            data.iter().map(|(d, v)| (*d, *v as f64)).collect()
        }
        nutrition::ENERGY_KCAL => app.db.daily_calories(days).unwrap_or_default(),
        id => app.db.daily_nutrient_trend(id, days).unwrap_or_default(),
    };
    if metric_id == METRIC_WEIGHT {
        return raw;
    }
    fill_date_gaps(&raw, days as usize)
}

/// Compute how many bars fit for a given chart width and zoom level.
fn bars_fit_for(chart_w: usize, zoom: usize) -> usize {
    match zoom {
        3 => chart_w * 4,
        2 => chart_w,
        1 => chart_w * 2,
        _ => chart_w / 2,
    }
    .max(1)
}

/// Fill missing dates with 0.0 so every day from (today - days) to today has an entry.
fn fill_date_gaps(data: &[(chrono::NaiveDate, f64)], days: usize) -> Vec<(chrono::NaiveDate, f64)> {
    use std::collections::HashMap;
    let today = chrono::Local::now().date_naive();
    let start = today - chrono::Duration::days(days as i64 - 1);
    let lookup: HashMap<chrono::NaiveDate, f64> = data.iter().copied().collect();
    let mut result = Vec::with_capacity(days);
    let mut d = start;
    while d <= today {
        let val = lookup.get(&d).copied().unwrap_or(0.0);
        result.push((d, val));
        d += chrono::Duration::days(1);
    }
    result
}

fn metric_color(app: &App, metric_id: i64) -> Color {
    match metric_id {
        nutrition::ENERGY_KCAL => app.theme.accent,
        nutrition::PROTEIN => app.theme.good,
        nutrition::CARBOHYDRATE => app.theme.accent,
        nutrition::TOTAL_FAT | nutrition::SODIUM | nutrition::CHOLESTEROL => app.theme.warning,
        METRIC_WEIGHT => app.theme.highlight,
        METRIC_WATER => app.theme.good,
        nutrition::FIBER => app.theme.good,
        id if nutrition::VITAMIN_NUTRIENTS
            .iter()
            .any(|(nid, _)| *nid == id) =>
        {
            app.theme.accent
        }
        id if nutrition::MINERAL_NUTRIENTS
            .iter()
            .any(|(nid, _)| *nid == id) =>
        {
            app.theme.highlight
        }
        _ => app.theme.fg_dim,
    }
}

/// Reference lines for a chart metric: (value, label) pairs.
fn metric_reference_lines(app: &App, metric_id: i64) -> Vec<(f64, &'static str)> {
    let profile = app.db.get_profile().unwrap_or_default();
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

fn render_charts(f: &mut Frame, app: &App, area: Rect) {
    // Adaptive grid: on narrow terminals show a single column (3×1)
    // instead of the default 3×2 grid, so each chart gets enough width.
    let single_col = area.width < 100;
    let n_rows: u32 = 3;
    let n_cols: u32 = if single_col { 1 } else { 2 };

    let row_constraints: Vec<Constraint> =
        (0..n_rows).map(|_| Constraint::Ratio(1, n_rows)).collect();
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints(row_constraints)
        .split(area);

    let col_constraints: Vec<Constraint> =
        (0..n_cols).map(|_| Constraint::Ratio(1, n_cols)).collect();

    let mut chart_areas = Vec::with_capacity((n_rows * n_cols) as usize);
    for &row_area in rows.iter() {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints(col_constraints.clone())
            .split(row_area);
        for &col_area in cols.iter() {
            chart_areas.push(col_area);
        }
    }

    // Compute days needed based on chart width and zoom
    let y_axis_w = 7usize;
    let chart_w = (chart_areas[0].width as usize).saturating_sub(y_axis_w + 2);
    let bars_needed = bars_fit_for(chart_w, app.chart_zoom);
    let days = (bars_needed as u32).max(app.trend_days);

    for (i, &chart_area) in chart_areas.iter().enumerate() {
        if i >= 6 {
            break;
        }
        let metric_id = app.chart_metrics[i];
        let data = load_metric_data(app, metric_id, days);
        let color = metric_color(app, metric_id);
        let name = App::chart_metric_name(metric_id);
        let unit = App::chart_metric_unit(metric_id);
        let chart_num = (i + 5) % 10; // 5,6,7,8,9,0
        let ref_lines = metric_reference_lines(app, metric_id);
        let is_weight = metric_id == METRIC_WEIGHT;
        render_single_chart(
            f, app, chart_area, &data, color, name, unit, chart_num, is_weight, &ref_lines,
        );
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "render helper taking the pieces of the frame it draws"
)]
fn render_single_chart(
    f: &mut Frame,
    app: &App,
    area: Rect,
    data: &[(chrono::NaiveDate, f64)],
    color: Color,
    name: &str,
    unit: &str,
    chart_num: usize,
    is_weight: bool,
    ref_lines: &[(f64, &str)],
) {
    if area.height < 4 || area.width < 15 {
        return;
    }

    let title = Line::from(vec![
        Span::styled(
            format!(" {} ", chart_num),
            Style::default().fg(app.theme.fg_dim),
        ),
        Span::styled(
            format!("▾ {} ({}) ", name, unit),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
    ]);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.border))
        .title(title);

    let inner = block.inner(area);
    f.render_widget(block, area);

    if inner.height < 2 || inner.width < 10 {
        return;
    }

    // Chart body fills inner — floor + x-axis labels are merged as last row
    render_chart_body(f, app, inner, data, color, is_weight, ref_lines);

    // Overlay reference line labels on top of the chart
    let y_axis_w = 7u16;
    let bar_rows = inner.height.saturating_sub(1).max(1);
    let max_val = {
        let chart_w = (inner.width as usize).saturating_sub(y_axis_w as usize);
        let bars_fit = bars_fit_for(chart_w, app.chart_zoom);
        let max_scroll = data.len().saturating_sub(bars_fit);
        let scroll = app.chart_scroll.min(max_scroll);
        let end = data.len().saturating_sub(scroll);
        let start = end.saturating_sub(bars_fit);
        let visible = &data[start..end];
        let values: Vec<f64> = if is_weight {
            let min = visible
                .iter()
                .map(|(_, v)| *v)
                .fold(f64::INFINITY, f64::min);
            let max = visible.iter().map(|(_, v)| *v).fold(0.0f64, f64::max);
            let range = (max - min).max(0.5);
            visible
                .iter()
                .map(|(_, v)| ((v - min) / range) * 100.0)
                .collect()
        } else {
            visible.iter().map(|(_, v)| *v).collect()
        };
        let mv = values.iter().fold(0.0f64, |a, &b| a.max(b)).max(1.0);
        let ref_max = ref_lines.iter().map(|(v, _)| *v).fold(0.0f64, f64::max);
        if ref_lines.is_empty() || is_weight {
            mv
        } else {
            mv.max(ref_max * 1.1)
        }
    };

    for (val, label) in ref_lines {
        let tick_row =
            (bar_rows as usize).saturating_sub(((*val / max_val) * bar_rows as f64) as usize);
        if tick_row == 0 {
            continue;
        }
        let label_color = if *label == "UL" {
            app.theme.warning
        } else {
            app.theme.good
        };
        let text = format!(" {} {:.0}{} ", label, val, unit);
        let label_y = inner.y + (tick_row as u16).saturating_sub(1);
        if label_y >= inner.y + inner.height {
            continue;
        }
        let label_x = inner.x + y_axis_w + 1;
        let label_w = (text.len() as u16).min(inner.width.saturating_sub(y_axis_w + 1));
        if label_w == 0 {
            continue;
        }
        let label_area = Rect::new(label_x, label_y, label_w, 1);
        f.render_widget(
            Paragraph::new(Span::styled(
                text,
                Style::default()
                    .fg(label_color)
                    .add_modifier(Modifier::BOLD),
            )),
            label_area,
        );
    }
}

fn render_chart_body(
    f: &mut Frame,
    app: &App,
    area: Rect,
    data: &[(chrono::NaiveDate, f64)],
    color: Color,
    is_weight: bool,
    ref_lines: &[(f64, &str)],
) {
    let y_axis_w = 7usize;
    let chart_w = (area.width as usize).saturating_sub(y_axis_w);
    let chart_h = area.height as usize;

    if chart_w < 3 || chart_h < 1 || data.is_empty() {
        let block = Block::default()
            .borders(Borders::LEFT)
            .border_style(Style::default().fg(app.theme.border));
        let inner = block.inner(area);
        f.render_widget(block, area);
        f.render_widget(
            Paragraph::new("  No data").style(Style::default().fg(app.theme.fg_dim)),
            inner,
        );
        return;
    }

    let bars_fit = bars_fit_for(chart_w, app.chart_zoom);

    let max_scroll = data.len().saturating_sub(bars_fit);
    let scroll = app.chart_scroll.min(max_scroll);
    let end = data.len().saturating_sub(scroll);
    let start = end.saturating_sub(bars_fit);
    let visible = &data[start..end];

    // For weight, relative scale
    let values: Vec<f64> = if is_weight {
        let min = visible
            .iter()
            .map(|(_, v)| *v)
            .fold(f64::INFINITY, f64::min);
        let max = visible.iter().map(|(_, v)| *v).fold(0.0f64, f64::max);
        let range = (max - min).max(0.5);
        visible
            .iter()
            .map(|(_, v)| ((v - min) / range) * 100.0)
            .collect()
    } else {
        visible.iter().map(|(_, v)| *v).collect()
    };

    let max_val = values.iter().fold(0.0f64, |a, &b| a.max(b)).max(1.0);

    // Reference lines (RDA/UL) as prominent ticks
    let (y_ticks, tick_labels): (Vec<f64>, Vec<&str>) = if !ref_lines.is_empty() && !is_weight {
        let vals: Vec<f64> = ref_lines.iter().map(|(v, _)| *v).collect();
        let labels: Vec<&str> = ref_lines.iter().map(|(_, l)| *l).collect();
        (vals, labels)
    } else {
        let ticks = compute_y_ticks(max_val, chart_h);
        let labels = vec![""; ticks.len()];
        (ticks, labels)
    };

    // Y-max must accommodate reference lines
    let ref_max = y_ticks.iter().fold(0.0f64, |a, &b| a.max(b));
    let y_max = if ref_lines.is_empty() || is_weight {
        y_ticks.last().copied().unwrap_or(max_val)
    } else {
        max_val.max(ref_max * 1.1)
    };

    // Background gridlines: always auto-computed, very faint
    let bg_grid_ticks = compute_y_ticks(y_max, chart_h);

    // Pre-compute weight range for Y-axis labels
    let (weight_min, weight_range) = if is_weight {
        let min_w = visible
            .iter()
            .map(|(_, v)| *v)
            .fold(f64::INFINITY, f64::min);
        let max_w = visible.iter().map(|(_, v)| *v).fold(0.0f64, f64::max);
        (min_w, (max_w - min_w).max(0.5))
    } else {
        (0.0, 0.0)
    };

    let mut lines: Vec<Line> = Vec::new();

    let bar_rows = chart_h.saturating_sub(1).max(1);

    for row in 0..chart_h {
        let mut spans: Vec<Span> = Vec::new();
        let is_floor = row == bar_rows && chart_h > 1;

        if is_floor {
            // Floor + x-axis combined: ─ with month labels embedded
            let y_label = if is_weight {
                format!("{:>5.1}", weight_min)
            } else {
                "    0".to_string()
            };
            spans.push(Span::styled(y_label, Style::default().fg(app.theme.fg_dim)));
            spans.push(Span::styled(
                "\u{2534}",
                Style::default().fg(app.theme.border),
            ));

            let chart_w = (area.width as usize).saturating_sub(6);
            let bars_fit = bars_fit_for(chart_w, app.chart_zoom);
            let max_scroll = visible.len().saturating_sub(bars_fit);
            let scroll = app.chart_scroll.min(max_scroll);
            let end = visible.len().saturating_sub(scroll);
            let start = end.saturating_sub(bars_fit);
            let vis = &visible[start..end];

            // Build label buffer: None = floor, Some(ch) = label
            let mut label_buf: Vec<Option<char>> = vec![None; chart_w];
            let mut last_month = 0u32;
            let mut last_label_end = 0usize;
            for (i, (date, _)) in vis.iter().enumerate() {
                let col = match app.chart_zoom {
                    3 => i / 4,
                    2 => i,
                    1 => i / 2,
                    _ => i * 2,
                };
                if col >= chart_w {
                    break;
                }
                if date.day() == 1 && date.month() != last_month {
                    let label = if date.month() == 1 {
                        format!("{}", date.format("%b'%y"))
                    } else {
                        date.format("%b").to_string()
                    };
                    if col >= last_label_end && col + label.len() + 1 < chart_w {
                        for (j, ch) in label.chars().enumerate() {
                            if col + j < chart_w {
                                label_buf[col + j] = Some(ch);
                            }
                        }
                        last_label_end = col + label.len() + 1;
                    }
                    last_month = date.month();
                }
            }

            let floor_style = Style::default().fg(app.theme.border);
            let label_style = Style::default().fg(app.theme.fg_dim);
            let mut run_is_label = false;
            let mut run_str = String::new();
            for ch in label_buf.iter().take(chart_w) {
                let is_label = ch.is_some();
                if is_label != run_is_label && !run_str.is_empty() {
                    spans.push(Span::styled(
                        run_str.clone(),
                        if run_is_label {
                            label_style
                        } else {
                            floor_style
                        },
                    ));
                    run_str.clear();
                }
                run_is_label = is_label;
                run_str.push(ch.unwrap_or('\u{2500}'));
            }
            if !run_str.is_empty() {
                spans.push(Span::styled(
                    run_str,
                    if run_is_label {
                        label_style
                    } else {
                        floor_style
                    },
                ));
            }

            lines.push(Line::from(spans));
            continue;
        }

        let y_value = (bar_rows - row) as f64 / bar_rows as f64 * y_max;
        let y_below = if row + 1 < bar_rows {
            (bar_rows - row - 1) as f64 / bar_rows as f64 * y_max
        } else {
            0.0
        };

        // Find which reference tick (if any) maps to this row
        let tick_match: Option<usize> = y_ticks.iter().enumerate().find_map(|(idx, &t)| {
            let tick_row = bar_rows.saturating_sub(((t / y_max) * bar_rows as f64) as usize);
            if tick_row == row {
                Some(idx)
            } else {
                None
            }
        });
        let is_tick_row = tick_match.is_some();

        // Check if this row has a faint background gridline
        let is_bg_grid = !is_tick_row
            && bg_grid_ticks.iter().any(|&t| {
                let tick_row = bar_rows.saturating_sub(((t / y_max) * bar_rows as f64) as usize);
                tick_row == row && row > 0
            });

        // Y-axis label: max at top, ticks elsewhere
        let y_label = if row == 0 {
            if is_weight {
                let actual = weight_min + weight_range;
                format!("{:.1}", actual)
            } else {
                format!("{:.0}", max_val)
            }
        } else if is_tick_row {
            let tick_val = y_ticks[tick_match.unwrap()];
            if is_weight {
                let actual = weight_min + (tick_val / y_max) * weight_range;
                format!("{:.1}", actual)
            } else {
                format!("{:.0}", tick_val)
            }
        } else if is_bg_grid {
            // Show value for background gridlines too
            let bg_val = bg_grid_ticks
                .iter()
                .find(|&&t| {
                    let tick_row =
                        bar_rows.saturating_sub(((t / y_max) * bar_rows as f64) as usize);
                    tick_row == row
                })
                .copied()
                .unwrap_or(0.0);
            if is_weight {
                let actual = weight_min + (bg_val / y_max) * weight_range;
                format!("{:.1}", actual)
            } else {
                format!("{:.0}", bg_val)
            }
        } else {
            "     ".to_string()
        };
        let y_label = format!("{:>5}", y_label);

        spans.push(Span::styled(y_label, Style::default().fg(app.theme.fg_dim)));
        spans.push(Span::styled(
            "\u{2502}",
            Style::default().fg(app.theme.border),
        ));

        // Grid line: colored for reference lines, very faint for background
        let (grid_char, grid_color) = if let Some(idx) = tick_match {
            let label = tick_labels[idx];
            let color = if label == "UL" {
                app.theme.warning
            } else if !label.is_empty() {
                app.theme.good
            } else {
                app.theme.border
            };
            ("\u{2508}", color) // ┈ dashed
        } else if is_bg_grid {
            ("\u{2508}", Color::Rgb(40, 40, 40)) // very faint dashed
        } else {
            (" ", app.theme.border)
        };
        let has_grid = is_tick_row || is_bg_grid;

        // Bars
        match app.chart_zoom {
            3 => {
                let pair_bits: [u8; 4] = [0x03, 0x44, 0x18, 0xA0];
                let mut i = 0;
                while i < values.len() {
                    let mut bits = 0u8;
                    for (slot, &slot_bits) in pair_bits.iter().enumerate() {
                        let idx = i + slot;
                        if idx < values.len() {
                            let v = values[idx];
                            if v >= y_value || (v > y_below && v > 0.0) {
                                bits |= slot_bits;
                            }
                        }
                    }
                    if bits == 0 {
                        if has_grid {
                            spans.push(Span::styled(grid_char, Style::default().fg(grid_color)));
                        } else {
                            spans.push(Span::raw(" "));
                        }
                    } else {
                        let ch = char::from_u32(0x2800 | bits as u32).unwrap_or(' ');
                        spans.push(Span::styled(ch.to_string(), Style::default().fg(color)));
                    }
                    i += 4;
                }
            }
            2 => {
                for &val in &values {
                    if val >= y_value || (val > y_below && val > 0.0) {
                        spans.push(Span::styled("\u{258F}", Style::default().fg(color)));
                    } else if has_grid {
                        spans.push(Span::styled(grid_char, Style::default().fg(grid_color)));
                    } else {
                        spans.push(Span::raw(" "));
                    }
                }
            }
            1 => {
                let mut i = 0;
                while i < values.len() {
                    let v1 = values[i];
                    let v2 = if i + 1 < values.len() {
                        values[i + 1]
                    } else {
                        0.0
                    };
                    let l = v1 >= y_value || (v1 > y_below && v1 > 0.0);
                    let r = v2 >= y_value || (v2 > y_below && v2 > 0.0);
                    if l && r {
                        spans.push(Span::styled(
                            "\u{258C}",
                            Style::default().fg(color).bg(color),
                        ));
                    } else if l {
                        spans.push(Span::styled("\u{258C}", Style::default().fg(color)));
                    } else if r {
                        spans.push(Span::styled("\u{2590}", Style::default().fg(color)));
                    } else if has_grid {
                        spans.push(Span::styled(grid_char, Style::default().fg(grid_color)));
                    } else {
                        spans.push(Span::raw(" "));
                    }
                    i += 2;
                }
            }
            _ => {
                for &val in &values {
                    let cell = if val >= y_value {
                        "\u{2588}"
                    } else if val > y_below && val > 0.0 {
                        "\u{2584}"
                    } else if has_grid {
                        grid_char
                    } else {
                        " "
                    };
                    let style = if cell == grid_char && has_grid {
                        Style::default().fg(grid_color)
                    } else if cell.trim().is_empty() {
                        Style::default()
                    } else {
                        Style::default().fg(color)
                    };
                    spans.push(Span::styled(cell, style));
                    spans.push(Span::raw(" "));
                }
            }
        }

        lines.push(Line::from(spans));
    }

    f.render_widget(Paragraph::new(lines), area);
}

fn render_dropdown(f: &mut Frame, app: &App, charts_area: Rect, _chart_idx: usize) {
    let filtered = app.filtered_metrics();
    let has_filter = !app.chart_dropdown_filter.is_empty();

    // Centered overlay, large enough for the list
    let width = 30u16.min(charts_area.width.saturating_sub(4));
    let max_h = charts_area.height.saturating_sub(2);
    let list_h = filtered.len() as u16 + if has_filter { 1 } else { 0 };
    let height = (list_h + 2).min(max_h).max(5); // +2 for border
    let x = charts_area.x + (charts_area.width.saturating_sub(width)) / 2;
    let y = charts_area.y + (charts_area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    f.render_widget(Clear, overlay);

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
    let scroll_offset = if cursor >= visible_rows {
        cursor - visible_rows + 1
    } else {
        0
    };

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

fn compute_y_ticks(max_val: f64, chart_h: usize) -> Vec<f64> {
    let target_ticks = (chart_h / 3).clamp(2, 5);
    let raw_step = max_val / target_ticks as f64;
    let magnitude = 10.0f64.powf(raw_step.log10().floor());
    let normalized = raw_step / magnitude;
    let nice_step = if normalized <= 1.5 {
        magnitude
    } else if normalized <= 3.5 {
        2.0 * magnitude
    } else if normalized <= 7.5 {
        5.0 * magnitude
    } else {
        10.0 * magnitude
    };

    let mut ticks = Vec::new();
    let mut val = nice_step;
    while val <= max_val * 1.1 {
        ticks.push(val);
        val += nice_step;
    }
    if ticks.is_empty() {
        ticks.push(max_val);
    }
    ticks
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
    f.render_widget(Clear, input_area);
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
        Style::default()
            .fg(ratatui::style::Color::Black)
            .bg(app.theme.accent)
            .add_modifier(Modifier::BOLD)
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
        f.render_widget(Clear, dd_area);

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
                    Style::default()
                        .fg(ratatui::style::Color::Black)
                        .bg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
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
