// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
use chrono::{Datelike, NaiveDate};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Axis, Block, Borders, Chart, Dataset, GraphType, Paragraph};
use ratatui::Frame;

use crate::app::{App, InputMode, ProfileField, INLINE_TARGET_IDS};

/// Chart slot layout cached after each render so the mouse handler can
/// hit-test against the actual on-screen plot. `points` are the visible
/// (date, value) pairs in the order they were rendered, after the
/// per-chart zoom + scroll window has been applied.
#[derive(Clone, Debug)]
pub struct ProfileChartLayout {
    /// The bordered Block's outer rect (used for click hit-testing).
    pub block_rect: Rect,
    /// The interior plot area where data points are drawn (mouse hover
    /// only fires inside here).
    pub plot_rect: Rect,
    pub points: Vec<(NaiveDate, f64)>,
    /// Per-point screen position computed from the current axis bounds.
    /// Parallel to `points`; `(col, row)` in absolute terminal coords.
    /// The hover overlay snaps the crosshair onto these positions
    /// rather than tracking the raw mouse cursor.
    pub point_screen_xy: Vec<(u16, u16)>,
    /// Display unit shown in the tooltip (e.g. "kg", "hr", "%").
    pub unit: &'static str,
    /// Number of digits after the decimal point in the tooltip value.
    pub decimals: u8,
    /// Line color, reused for the hover-snap dot highlight.
    pub color: Color,
}

/// Result of resolving a mouse-move into a specific data point on a
/// specific chart. Stored on App and rendered as a tooltip overlay.
#[derive(Clone, Debug)]
pub struct ProfileChartHover {
    pub chart_idx: usize,
    /// Index into `ProfileChartLayout.points`.
    pub point_idx: usize,
    pub screen_x: u16,
    pub screen_y: u16,
}

/// Window sizes (in days) per zoom level. Index = zoom value;
/// index 0 = most zoomed out (10y), last index = most zoomed in (7d).
/// Each `+` step moves one entry to the right, `-` one to the left.
pub const PROFILE_CHART_ZOOM_DAYS: &[u32] = &[3650, 1825, 730, 365, 180, 90, 60, 30, 14, 7];
/// Default zoom level on app start — 60d, the same window the chart
/// shipped with before the long-range zoom was added.
pub const PROFILE_CHART_DEFAULT_ZOOM: usize = 6;
/// Total days fetched from the database (covers max zoom-out, 10y).
pub const PROFILE_CHART_HISTORY_DAYS: u32 = 3650;

/// Render a window-size in days as a compact badge: `7d`, `30d`,
/// `1y`, `5y`, etc. Multiples of 365 are shown in years; everything
/// else stays in days.
pub fn format_zoom_badge(days: u32) -> String {
    if days >= 365 && days.is_multiple_of(365) {
        format!("{}y", days / 365)
    } else {
        format!("{}d", days)
    }
}

/// Where the two values of a row of targets start, and how wide each is.
pub(crate) const TARGETS_FROM: usize = 20;
pub(crate) const TARGET_WIDTH: usize = 10;

mod weight_goal;
pub(crate) use weight_goal::GoalTarget;

/// Geometry of the last painted frame, including the scroll needed for short terminals.
#[derive(Clone, Copy)]
pub(crate) struct ProfilePanel {
    inner: Rect,
    scroll: usize,
    goal_scroll: usize,
    goal: weight_goal::GoalLayout,
}

impl ProfilePanel {
    pub(crate) fn content_at(self, x: u16, y: u16) -> Option<(usize, usize)> {
        if !self.inner.contains((x, y).into()) {
            return None;
        }
        let row = (y - self.inner.y) as usize;
        let scroll = if row + self.goal_scroll >= self.goal.rate_line - 2 {
            self.goal_scroll
        } else {
            self.scroll
        };
        Some(((x - self.inner.x) as usize, scroll + row))
    }

    pub(crate) fn goal_at(self, col: usize, line: usize) -> Option<GoalTarget> {
        self.goal.hit(self.inner.width as usize, col, line)
    }
}

pub fn render(f: &mut Frame, app: &App, area: Rect) {
    // On narrow terminals, give the editable left panel the full width
    // and skip the stats/chart right panel.
    let single_col = area.width < 80;
    let cols = if single_col {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(100)])
            .split(area)
    } else {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(area)
    };

    render_left_panel(f, app, cols[0]);
    if !single_col {
        render_right_panel(f, app, cols[1]);
    } else {
        *app.profile_chart_layouts.borrow_mut() = [None, None, None];
    }

    // Unit dropdown overlay (rendered on top)
    if app.profile_unit_open && app.input_mode == InputMode::EditProfile {
        render_unit_dropdown(f, app, cols[0]);
    }

    // Confirmation popup for target reset
    if let Some(revert_id) = app.target_confirm_revert {
        if app.is_on_inline_target() {
            let name = crate::app::App::chart_metric_name(revert_id);
            let msg = format!("Reset {} to default?", name);
            let popup_w = (msg.len() as u16 + 6).min(area.width.saturating_sub(4));
            let popup_h = 5u16;
            let px = (area.width.saturating_sub(popup_w)) / 2;
            let py = (area.height.saturating_sub(popup_h)) / 2;
            let popup = Rect::new(px, py, popup_w, popup_h);

            super::clear(f, app, popup);
            let block = Block::default()
                .title(Span::styled(
                    " Confirm ",
                    Style::default()
                        .fg(app.theme.warning)
                        .add_modifier(Modifier::BOLD),
                ))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(app.theme.warning));
            let popup_inner = block.inner(popup);
            f.render_widget(block, popup);

            let lines = vec![
                Line::from(Span::styled(&msg, Style::default().fg(app.theme.fg))),
                Line::from(""),
                Line::from(vec![
                    Span::styled(
                        "  y",
                        Style::default()
                            .fg(app.theme.good)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(":yes  ", Style::default().fg(app.theme.fg_dim)),
                    Span::styled(
                        "n",
                        Style::default()
                            .fg(app.theme.warning)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(":cancel", Style::default().fg(app.theme.fg_dim)),
                ]),
            ];
            super::render_with_keys(f, app, popup_inner, lines);
        }
    }
}

// ── Left Panel: Editable Fields ──

/// Return the field and the two arrow columns as painted, before any trailing hint.
fn selector(
    app: &App,
    idx: usize,
    label: &str,
    value: String,
    unit: &str,
) -> (Line<'static>, (usize, usize)) {
    let focused = app.profile_cursor == idx;
    let mut field = Style::default().fg(app.theme.fg);
    if focused {
        field = field.add_modifier(Modifier::BOLD);
    }
    let arrows = Style::default().fg(if focused {
        app.theme.fg_dim
    } else {
        app.theme.border
    });
    let accent = Style::default()
        .fg(app.theme.accent)
        .add_modifier(Modifier::BOLD);
    let mut line = Line::from(vec![
        Span::styled(if focused { "▸ " } else { "  " }, field),
        Span::styled(format!("{label:<17}"), field),
    ]);
    let left = line.width();
    line.push_span(Span::styled("◀ ", arrows));
    line.push_span(Span::styled(value, accent));
    if !unit.is_empty() {
        line.push_span(Span::styled(
            format!(" {unit}"),
            Style::default().fg(app.theme.fg_dim),
        ));
    }
    line.push_span(Span::styled(" ▶", arrows));
    let right = line.width() - 1;
    (line, (left, right))
}

fn render_left_panel(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .title(Span::styled(
            " Profile ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.border));

    let inner = block.inner(area);
    f.render_widget(block, area);

    let profile = app.drawn(app.db.get_profile());
    let is_editing = app.input_mode == InputMode::EditProfile && app.profile_editing;
    let latest_weight = app.drawn(app.db.last_weight(app.selected_date));
    let any_day = NaiveDate::from_ymd_opt(9999, 12, 31).unwrap();
    let latest_body_fat = app.drawn(app.db.last_body_fat(any_day));
    let not_logged = format!("  {}", app.read_error().unwrap_or("record in diary"));
    let iw = inner.width as usize;
    let sep = "─".repeat(iw);

    let mode_display = match profile.nutrition_mode.as_str() {
        "recommended" => "Recommended",
        "targets" => "Custom Targets",
        "macros" => "Macro Split",
        _ => "Macro Split",
    };

    let fields: Vec<(&str, String)> = vec![
        ("Sex", profile.sex.clone().unwrap_or("not set".into())),
        (
            "Age",
            profile
                .age
                .map(|a| a.to_string())
                .unwrap_or("not set".into()),
        ),
        (
            if app.height_unit_cm {
                "Height (cm)"
            } else {
                "Height (ft'in)"
            },
            profile
                .height_cm
                .map(|h| {
                    if app.height_unit_cm {
                        format!("{:.0}", h)
                    } else {
                        let total_in = h / 2.54;
                        let feet = (total_in / 12.0).floor() as u32;
                        let inches = (total_in % 12.0).round() as u32;
                        format!("{}'{}\"", feet, inches)
                    }
                })
                .unwrap_or("not set".into()),
        ),
        ("Activity", String::new()), // rendered as a custom row below
        ("Calorie Target", String::new()), // rendered as a locked row below
        ("Nutrition Mode", mode_display.to_string()),
        ("Protein %", profile.protein_pct.to_string()),
        ("Carbs %", profile.carbs_pct.to_string()),
        ("Fat %", profile.fat_pct.to_string()),
    ];

    let mut lines: Vec<Line> = Vec::new();

    // ── BODY section ──
    lines.push(Line::from(Span::styled(
        "  BODY",
        Style::default()
            .fg(app.theme.fg_dim)
            .add_modifier(Modifier::BOLD),
    )));

    // Field 0: Sex (toggle with arrows)
    {
        let sex_selected = app.profile_cursor == 0;
        let cursor = if sex_selected { "▸ " } else { "  " };
        let style = if sex_selected {
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg)
        };
        let arrow_style = if sex_selected {
            Style::default().fg(app.theme.fg_dim)
        } else {
            Style::default().fg(app.theme.border)
        };
        let sex_display = profile.sex.as_deref().unwrap_or("not set");
        let sex_label = match sex_display {
            "male" => "Male",
            "female" => "Female",
            other => other,
        };
        lines.push(Line::from(vec![
            Span::styled(cursor, style),
            Span::styled("Sex              ", style),
            Span::styled("◀ ", arrow_style),
            Span::styled(
                sex_label,
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" ▶", arrow_style),
        ]));
    }

    // Fields 1-2: Age, Height
    for (i, (label, value)) in fields.iter().enumerate().take(3).skip(1) {
        lines.push(render_field(app, i, label, value, is_editing));
    }

    // Read-only weight row after Height
    let weight_label = if app.weight_unit_kg {
        "Weight (kg)"
    } else {
        "Weight (lbs)"
    };
    let (weight_val, weight_hint) = match &latest_weight {
        Some((date, w, _)) => {
            let display_w = if app.weight_unit_kg { *w } else { w * 2.20462 };
            let date_str = app.short_date(*date);
            (format!("{:.1}", display_w), format!("  from {}", date_str))
        }
        None => ("—".into(), not_logged.clone()),
    };
    lines.push(Line::from(vec![
        Span::styled("  ", Style::default().fg(app.theme.fg_dim)),
        Span::styled(
            format!("{:<16} ", weight_label),
            Style::default().fg(app.theme.fg_dim),
        ),
        Span::styled(weight_val, Style::default().fg(app.theme.accent)),
        Span::styled(weight_hint, Style::default().fg(app.theme.fg_dim)),
    ]));

    // Read-only body-fat row mirroring the weight row layout.
    let (bf_val, bf_hint) = match &latest_body_fat {
        Some((date, pct, _)) => {
            let date_str = app.short_date(*date);
            (format!("{:.1}", pct), format!("  from {}", date_str))
        }
        None => ("—".into(), not_logged),
    };
    lines.push(Line::from(vec![
        Span::styled("  ", Style::default().fg(app.theme.fg_dim)),
        Span::styled(
            format!("{:<16} ", "Body fat (%)"),
            Style::default().fg(app.theme.fg_dim),
        ),
        Span::styled(bf_val, Style::default().fg(app.theme.accent)),
        Span::styled(bf_hint, Style::default().fg(app.theme.fg_dim)),
    ]));

    // ── separator ──
    lines.push(Line::from(Span::styled(
        sep.clone(),
        Style::default().fg(app.theme.border),
    )));

    // ── ACTIVITY & GOALS section ──
    lines.push(Line::from(Span::styled(
        "  ACTIVITY & GOALS",
        Style::default()
            .fg(app.theme.fg_dim)
            .add_modifier(Modifier::BOLD),
    )));

    // Field 3: Activity Level (toggle with arrows + optional custom multiplier)
    {
        use crate::nutrition;
        let level = profile.activity_level.as_deref().unwrap_or("moderate");
        let is_custom = level == "custom";

        let value_text = if is_custom {
            "Custom".to_string()
        } else {
            let label = nutrition::activity_label(level).unwrap_or("Moderately Active");
            let mult = nutrition::activity_multiplier(level).unwrap_or(1.55);
            format!("{} ({:.2}×)", label, mult)
        };

        // Description shown to the right of the value
        let desc = if is_custom {
            "Set calorie target or extra activity below"
        } else {
            nutrition::ACTIVITY_LEVELS
                .iter()
                .find(|(k, _, _, _)| *k == level)
                .map(|(_, _, d, _)| *d)
                .unwrap_or("")
        };

        let (mut line, _) = selector(app, 3, "Activity", value_text, "");
        line.push_span(Span::styled(
            format!("  {desc}"),
            Style::default().fg(app.theme.fg_dim),
        ));
        lines.push(line);
    }

    // Field 4: Calorie Target — only editable when activity is "custom".
    // Field 9: Additional Activity — always editable; can be negative.
    {
        let is_custom = profile.activity_level.as_deref() == Some("custom");

        let cal_value = if is_custom {
            profile
                .calorie_target
                .map(|c| c.to_string())
                .unwrap_or_else(|| "—".into())
        } else {
            "auto".into()
        };
        let extra_value = profile
            .additional_activity_kcal
            .map(|v| format!("{:+.0}", v))
            .unwrap_or_else(|| "0".into());

        lines.push(render_locked_field(
            app,
            4,
            "Calorie Target",
            cal_value,
            "kcal",
            is_custom,
            is_editing,
        ));

        {
            let idx = 9;
            let is_selected = idx == app.profile_cursor;
            let editing_extra = is_selected && is_editing;
            let cursor = if is_selected { "▸ " } else { "  " };
            let label_style = if is_selected {
                Style::default()
                    .fg(app.theme.fg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(app.theme.fg)
            };
            let val_style = Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD);
            let unit_style = Style::default().fg(app.theme.fg_dim);

            let display_val = if editing_extra {
                format!("{}_", app.input_buffer)
            } else {
                extra_value
            };
            lines.push(Line::from(vec![
                Span::styled(cursor.to_string(), label_style),
                Span::styled(format!("{:<16} ", "Activity Offset"), label_style),
                Span::styled(display_val, val_style),
                Span::styled(" kcal", unit_style),
                Span::styled("   (global)", unit_style),
            ]));
        }
    }

    // ── separator ──
    lines.push(Line::from(Span::styled(
        sep.clone(),
        Style::default().fg(app.theme.border),
    )));

    // ── NUTRITION MODE section ──
    lines.push(Line::from(Span::styled(
        "  NUTRITION MODE",
        Style::default()
            .fg(app.theme.fg_dim)
            .add_modifier(Modifier::BOLD),
    )));

    // Mode selector (field index 5) — rendered with arrows
    let mode_selected = app.profile_cursor == 5;
    let mode_cursor = if mode_selected { "▸ " } else { "  " };
    let mode_style = if mode_selected {
        Style::default()
            .fg(app.theme.fg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(app.theme.fg)
    };
    let arrow_style = if mode_selected {
        Style::default().fg(app.theme.fg_dim)
    } else {
        Style::default().fg(app.theme.border)
    };
    lines.push(Line::from(vec![
        Span::styled(mode_cursor, mode_style),
        Span::styled("Mode  ", mode_style),
        Span::styled("◀ ", arrow_style),
        Span::styled(
            mode_display,
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" ▶", arrow_style),
    ]));

    // Tooltip for current mode
    let tooltip = match profile.nutrition_mode.as_str() {
        "recommended" => "  Uses standard RDA values based on your sex and age.",
        "targets" => "  Set custom RDA and upper limits for each macro.",
        _ => "  Set calorie distribution as protein/carbs/fat %.", // "macros"
    };
    lines.push(Line::from(Span::styled(
        tooltip,
        Style::default().fg(app.theme.fg_dim),
    )));

    // Mode-specific content
    match profile.nutrition_mode.as_str() {
        "targets" => {
            lines.push(Line::from(""));
            use crate::nutrition;

            let sex = profile.sex.as_deref().unwrap_or("male");
            let age = profile.age.unwrap_or(30);
            let dim = Style::default().fg(app.theme.fg_dim);

            // Header
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{:<20}", "  Macro"),
                    dim.add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{:>10}", "RDA"),
                    Style::default()
                        .fg(app.theme.good)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{:>10}", "UL"),
                    Style::default()
                        .fg(app.theme.warning)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));

            let names = ["Protein", "Carbohydrate", "Total Fat"];
            let targets = app.cached_targets();
            for (ti, &nid) in INLINE_TARGET_IDS.iter().enumerate() {
                let cursor_idx = 6 + ti;
                let is_row_selected = app.profile_cursor == cursor_idx;
                let eff = targets.effective(nid, sex, age);
                let unit = nutrition::nutrient_unit(nid);
                let is_custom = targets.is_custom(nid);
                let marker = if is_custom { "*" } else { " " };

                let editing = is_row_selected && is_editing;
                let editing_rda = editing && app.profile_target_col == 0;
                let editing_ul = editing && app.profile_target_col == 1;

                let cursor_str = if is_row_selected { "▸ " } else { "  " };
                let name_style = if is_row_selected {
                    Style::default()
                        .fg(app.theme.fg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(app.theme.fg)
                };

                let fmt_val = |v: Option<f64>, is_ed: bool| -> String {
                    if is_ed {
                        format!("[{}{}]", app.input_buffer, unit)
                    } else {
                        v.map(|val| format!("{val}{unit}"))
                            .unwrap_or_else(|| "—".into())
                    }
                };

                let rda_val = eff.as_ref().and_then(|r| r.rda);
                let ul_val = eff.as_ref().and_then(|r| r.ul);

                // Highlight the active column
                let rda_style = if is_row_selected && app.profile_target_col == 0 {
                    Style::default()
                        .fg(app.theme.good)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(app.theme.good)
                };
                let ul_style = if is_row_selected && app.profile_target_col == 1 {
                    Style::default()
                        .fg(app.theme.warning)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(app.theme.warning)
                };

                lines.push(Line::from(vec![
                    Span::styled(cursor_str, name_style),
                    Span::styled(format!("{:<17}{}", names[ti], marker), name_style),
                    Span::styled(format!("{:>10}", fmt_val(rda_val, editing_rda)), rda_style),
                    Span::styled(format!("{:>10}", fmt_val(ul_val, editing_ul)), ul_style),
                ]));
            }
        }
        "macros" => {
            lines.push(Line::from(""));
            // Fields 6-8: Protein%, Carbs%, Fat%
            for (i, (label, value)) in fields.iter().enumerate().take(9).skip(6) {
                lines.push(render_field(app, i, label, value, is_editing));
            }

            // Visual macro bar
            let total_pct = profile.protein_pct + profile.carbs_pct + profile.fat_pct;
            if total_pct > 0 {
                let bar_w = iw.saturating_sub(4);
                let p_len =
                    (profile.protein_pct as f64 / total_pct as f64 * bar_w as f64).round() as usize;
                let c_len =
                    (profile.carbs_pct as f64 / total_pct as f64 * bar_w as f64).round() as usize;
                let f_len = bar_w.saturating_sub(p_len).saturating_sub(c_len);

                lines.push(Line::from(""));
                lines.push(Line::from(vec![
                    Span::raw("  "),
                    Span::styled("█".repeat(p_len), Style::default().fg(app.theme.meal_lunch)),
                    Span::styled("█".repeat(c_len), Style::default().fg(app.theme.accent)),
                    Span::styled(
                        "█".repeat(f_len),
                        Style::default().fg(app.theme.meal_dinner),
                    ),
                ]));
                lines.push(Line::from(vec![
                    Span::raw("  "),
                    Span::styled(
                        format!("■ P {}%", profile.protein_pct),
                        Style::default().fg(app.theme.meal_lunch),
                    ),
                    Span::raw("  "),
                    Span::styled(
                        format!("■ C {}%", profile.carbs_pct),
                        Style::default().fg(app.theme.accent),
                    ),
                    Span::raw("  "),
                    Span::styled(
                        format!("■ F {}%", profile.fat_pct),
                        Style::default().fg(app.theme.meal_dinner),
                    ),
                ]));

                if total_pct != 100 {
                    lines.push(Line::from(Span::styled(
                        format!("  Total: {}% (should be 100%)", total_pct),
                        Style::default().fg(app.theme.danger),
                    )));
                }
            }
        }
        _ => {} // "recommended" — nothing extra to show
    }

    lines.push(Line::from(Span::styled(
        sep,
        Style::default().fg(app.theme.border),
    )));
    let (unit_col, goal) = weight_goal::append(
        &mut lines,
        app,
        iw,
        inner.height as usize,
        profile.weight_goal_kg_per_week,
    );

    // Keep the scale and its separator together at the bottom of a short
    // panel. The taller budget table scrolls normally with the rest of Profile.
    let height = inner.height as usize;
    let last = lines.len().saturating_sub(height);
    let goal_start = goal.rate_line - 2;
    let body_height = if app.goal_table {
        height
    } else {
        height.saturating_sub(lines.len() - goal_start)
    };
    let scroll = match app.profile_cursor {
        10 => last,
        // The body heading takes one row above the first three fields.
        0..=2 => (app.profile_cursor + 2).saturating_sub(body_height),
        cursor => {
            let row = profile_line_cursors(&profile)
                .iter()
                .position(|&c| c == Some(cursor))
                .unwrap_or_default();
            let previous = app.profile_panel.get().map_or(0, |p| p.scroll);
            previous
                .min(row)
                .max((row + 1).saturating_sub(body_height))
                .min(last)
        }
    };
    let goal_scroll = if app.goal_table { scroll } else { last };
    if is_editing && matches!(app.profile_cursor, 2 | 10) {
        let (row, top) = if app.profile_cursor == 10 {
            (goal.rate_line, goal_scroll)
        } else {
            (app.profile_cursor + 1, scroll)
        };
        let inches = (app.profile_cursor == 2 && !app.height_unit_cm).then_some(4);
        if let Some(line) = row.checked_sub(top) {
            let place = super::line_at(inner, line);
            super::popup::number_and_unit(app, place, &lines[row], inches);
        }
    }
    if goal_scroll > scroll {
        lines.drain(scroll + body_height..goal_start);
    }
    app.profile_panel.set(Some(ProfilePanel {
        inner,
        scroll,
        goal_scroll,
        goal,
    }));
    f.render_widget(Paragraph::new(lines).scroll((scroll as u16, 0)), inner);

    if app.profile_unit_open && app.profile_cursor == 10 && is_editing {
        let opts = ["kg/wk", "lb/wk"];
        let dd_w = 9u16;
        let dd_h = 4u16;
        let btn_x = (inner.x + unit_col as u16).min(inner.right().saturating_sub(dd_w));
        let btn_y = inner.y + goal.rate_line.saturating_sub(goal_scroll) as u16;
        let dd_y = if btn_y + dd_h < inner.bottom() {
            btn_y + 1
        } else {
            btn_y.saturating_sub(dd_h)
        };
        let dd_area = Rect::new(btn_x, dd_y, dd_w, dd_h);
        super::clear(f, app, dd_area);

        let dd_block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(app.theme.accent));
        let dd_inner = dd_block.inner(dd_area);
        f.render_widget(dd_block, dd_area);

        let mut dd_lines = Vec::new();
        for (i, opt) in opts.iter().enumerate() {
            if i == app.profile_unit_cursor {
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
        super::render_rows(f, app, dd_inner, 0, dd_lines);
    }
}

// ── Right Panel: Stats & Insights ──

fn render_right_panel(f: &mut Frame, app: &App, area: Rect) {
    let block = Block::default()
        .title(Span::styled(
            " Stats ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.border));

    let inner = block.inner(area);
    f.render_widget(block, area);

    let profile = app.drawn(app.db.get_profile());
    let weight_for_calc = app
        .drawn(app.db.last_weight(app.selected_date))
        .map(|(_, w, _)| w);
    let budget = app.budget_on(app.selected_date, &profile);
    let iw = inner.width as usize;
    let sep = "─".repeat(iw);

    // `lines` holds everything above the weight trend chart (ENERGY ESTIMATE
    // section + a trailing separator). The weight trend is rendered as a
    // real Chart widget after the stats paragraph, so we split `inner` into
    // a top Paragraph area and a bottom chart area below.
    let mut lines: Vec<Line> = Vec::new();

    // ── ENERGY ESTIMATE section ──
    lines.push(Line::from(Span::styled(
        "  ENERGY ESTIMATE",
        Style::default()
            .fg(app.theme.fg_dim)
            .add_modifier(Modifier::BOLD),
    )));

    match (
        profile.sex.as_deref(),
        weight_for_calc,
        profile.height_cm,
        profile.age,
    ) {
        (Some(sex), Some(w), Some(h), Some(a)) => {
            let bmr = crate::nutrition::bmr_mifflin(sex, w, h, a);
            let level = profile.activity_level.as_deref().unwrap_or("moderate");
            let is_custom = level == "custom";
            let extra = profile.additional_activity_kcal.unwrap_or(0.0);
            // Base TDEE (without weight-goal delta) for the TDEE row.
            let base = if is_custom {
                profile.calorie_target.map(|c| c as f64).unwrap_or(bmr)
            } else {
                crate::nutrition::tdee_for_profile(bmr, Some(level), None)
            };
            let tdee = base + extra;
            let cal_target = budget.unwrap_or(tdee);
            let level_label = if is_custom {
                if profile.calorie_target.is_some() {
                    "custom target".to_string()
                } else {
                    "custom (BMR only)".to_string()
                }
            } else {
                crate::nutrition::activity_label(level)
                    .unwrap_or("moderate")
                    .to_string()
            };
            let goal_label = profile.weight_goal_kg_per_week.and_then(|kg| {
                if kg == 0.0 {
                    return None;
                }
                let display = weight_goal::display_rate(app, Some(kg));
                let unit = if app.weight_unit_kg { "kg/wk" } else { "lb/wk" };
                Some(format!("{display} {unit}"))
            });

            let stat_style = Style::default().fg(app.theme.fg);
            let val_style = Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD);
            let dim = Style::default().fg(app.theme.fg_dim);

            lines.push(Line::from(vec![
                Span::styled("  BMR            ", stat_style),
                Span::styled(format!("{:.0}", bmr), val_style),
                Span::styled(" kcal/day", dim),
            ]));
            lines.push(Line::from(vec![
                Span::styled("  TDEE           ", stat_style),
                Span::styled(format!("{:.0}", tdee), val_style),
                Span::styled(format!(" kcal/day ({})", level_label), dim),
            ]));
            let budget_suffix = match goal_label {
                Some(label) => format!(" kcal/day ({})", label),
                None => " kcal/day".to_string(),
            };
            lines.push(Line::from(vec![
                Span::styled("  Daily Budget   ", stat_style),
                Span::styled(format!("{:.0}", cal_target), val_style),
                Span::styled(budget_suffix, dim),
            ]));

            // BMI row — kg/m². Categorized; full explainer is in the
            // hover tooltip rendered in render() at the top level.
            let bmi = crate::nutrition::bmi(w, h);
            let cat = crate::nutrition::bmi_category(bmi);
            let cat_style = match cat {
                "Normal" => Style::default().fg(app.theme.good),
                "Underweight" | "Overweight" => Style::default().fg(app.theme.warning),
                _ => Style::default().fg(app.theme.danger),
            };
            lines.push(Line::from(vec![
                Span::styled("  BMI            ", stat_style),
                Span::styled(format!("{:.1}", bmi), val_style),
                Span::styled(format!(" kg/m² ({})", cat), cat_style),
            ]));

            // Macro gram targets (only in macros mode)
            if profile.nutrition_mode == "macros" {
                lines.push(Line::from(""));
                let [p_g, c_g, f_g] = crate::nutrition::macro_grams(&profile, cal_target);

                lines.push(Line::from(Span::styled(
                    "  DAILY MACRO TARGETS",
                    Style::default()
                        .fg(app.theme.fg_dim)
                        .add_modifier(Modifier::BOLD),
                )));
                lines.push(Line::from(vec![
                    Span::styled("  Protein        ", stat_style),
                    Span::styled(
                        format!("{:.0}g", p_g),
                        Style::default()
                            .fg(app.theme.meal_lunch)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(format!("  ({}%)", profile.protein_pct), dim),
                ]));
                lines.push(Line::from(vec![
                    Span::styled("  Carbs          ", stat_style),
                    Span::styled(
                        format!("{:.0}g", c_g),
                        Style::default()
                            .fg(app.theme.accent)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(format!("  ({}%)", profile.carbs_pct), dim),
                ]));
                lines.push(Line::from(vec![
                    Span::styled("  Fat            ", stat_style),
                    Span::styled(
                        format!("{:.0}g", f_g),
                        Style::default()
                            .fg(app.theme.meal_dinner)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(format!("  ({}%)", profile.fat_pct), dim),
                ]));
            } else {
                lines.push(Line::from(""));
                let mode_label = match profile.nutrition_mode.as_str() {
                    "recommended" => "Using standard RDA targets",
                    "targets" => "Using custom nutrient targets",
                    _ => "Using macro split targets",
                };
                lines.push(Line::from(Span::styled(format!("  {}", mode_label), dim)));
            }
        }
        _ => {
            if let Some(cal) = budget {
                lines.push(Line::from(format!("  Daily Budget   {cal:.0} kcal/day")));
            }
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "  Set sex, age, height + log weight",
                Style::default().fg(app.theme.fg_dim),
            )));
            lines.push(Line::from(Span::styled(
                "  to calculate BMR/TDEE",
                Style::default().fg(app.theme.fg_dim),
            )));
        }
    }

    // ── separator above the trend chart section ──
    lines.push(Line::from(Span::styled(
        sep,
        Style::default().fg(app.theme.border),
    )));

    // Reserve space at the bottom for three stacked trend charts (weight,
    // sleep, body fat). Each chart needs ~1 header row + ~5 chart rows
    // (incl. x-axis labels), so 3 × ~7 = ~21 rows minimum.
    let trend_min_h: u16 = 24;
    let stats_h = (lines.len() as u16).min(inner.height.saturating_sub(trend_min_h));
    let stats_area = Rect::new(inner.x, inner.y, inner.width, stats_h);
    let trend_area = Rect::new(
        inner.x,
        inner.y + stats_h,
        inner.width,
        inner.height.saturating_sub(stats_h),
    );

    f.render_widget(Paragraph::new(lines), stats_area);
    render_trend_charts(f, app, trend_area);
}

/// Split the reserved trend area into three equal vertical slices and
/// render the WEIGHT, SLEEP, and BODY FAT % trend charts in order.
/// The layouts ([block_rect, plot_rect, visible points]) for each
/// chart are written back into `app.profile_chart_layouts` so the
/// mouse handler can hit-test against the on-screen plot rectangles.
fn render_trend_charts(f: &mut Frame, app: &App, area: Rect) {
    // Reset cached layouts so a too-small terminal doesn't leave stale
    // hit-areas pointing at last frame's coordinates.
    *app.profile_chart_layouts.borrow_mut() = [None, None, None];

    if area.height == 0 {
        return;
    }
    let slices = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Ratio(1, 3),
            Constraint::Ratio(1, 3),
            Constraint::Ratio(1, 3),
        ])
        .split(area);

    let weight_unit: &'static str = if app.weight_unit_kg { "kg" } else { "lbs" };
    let weight_pts: Vec<(NaiveDate, f64)> = {
        let convert = |w: f64| if app.weight_unit_kg { w } else { w * 2.20462 };
        app.drawn(app.db.weight_entries(PROFILE_CHART_HISTORY_DAYS))
            .into_iter()
            .map(|(d, w)| (d, convert(w)))
            .collect()
    };
    render_trend_chart(
        f,
        app,
        slices[0],
        0,
        "WEIGHT",
        "No weight entries yet",
        &weight_pts,
        weight_unit,
        1,
        app.theme.accent,
    );

    let sleep_pts = app.drawn(app.db.sleep_entries(PROFILE_CHART_HISTORY_DAYS));
    render_trend_chart(
        f,
        app,
        slices[1],
        1,
        "SLEEP",
        "No sleep entries yet",
        &sleep_pts,
        "hr",
        1,
        app.theme.good,
    );

    let bf_pts = app.drawn(app.db.body_fat_entries(PROFILE_CHART_HISTORY_DAYS));
    render_trend_chart(
        f,
        app,
        slices[2],
        2,
        "BODY FAT",
        "No body-fat entries yet",
        &bf_pts,
        "%",
        1,
        app.theme.warning,
    );

    // Hover tooltip overlay (rendered after all charts so it sits on top)
    if let Some(hover) = app.profile_chart_hover.clone() {
        let layouts = app.profile_chart_layouts.borrow();
        if let Some(Some(layout)) = layouts.get(hover.chart_idx) {
            if let Some((date, value)) = layout.points.get(hover.point_idx).copied() {
                render_chart_hover_tooltip(
                    f,
                    app,
                    layout,
                    date,
                    value,
                    hover.screen_x,
                    hover.screen_y,
                );
            }
        }
    }
}

/// Render one bordered chart card with focus highlighting, latest-value
/// badge in the title, a min/max/avg/Δ subtitle, and a braille line
/// over the per-chart zoom+scroll window. Caches the resulting plot
/// rectangle on `app.profile_chart_layouts[idx]` for hover hit-testing.
#[allow(clippy::too_many_arguments)]
fn render_trend_chart(
    f: &mut Frame,
    app: &App,
    area: Rect,
    chart_idx: usize,
    name: &str,
    empty_msg: &str,
    all_points: &[(NaiveDate, f64)],
    unit: &'static str,
    decimals: u8,
    color: Color,
) {
    if area.height < 3 || area.width < 12 {
        return;
    }

    let focused = app.profile_chart_focus == Some(chart_idx);
    let border_color = if focused {
        app.theme.accent
    } else {
        app.theme.border
    };

    // Title: ` [5] WEIGHT  75.8 kg  60d ` — hotkey + metric + latest
    // value + window-size badge. The badge mirrors the trends tab's
    // zoom UX (visible at all times, +/- changes it).
    let hotkey = match chart_idx {
        0 => "5",
        1 => "6",
        2 => "7",
        _ => "?",
    };
    let latest_str = all_points
        .last()
        .map(|(_, v)| format!("  {:.dec$} {}", v, unit, dec = decimals as usize))
        .unwrap_or_default();
    let max_zoom = PROFILE_CHART_ZOOM_DAYS.len() - 1;
    let zoom = app
        .profile_chart_zoom
        .get(chart_idx)
        .copied()
        .unwrap_or(PROFILE_CHART_DEFAULT_ZOOM)
        .min(max_zoom);
    let zoom_days = PROFILE_CHART_ZOOM_DAYS[zoom];
    let zoom_str = format!("  {} ", format_zoom_badge(zoom_days));

    let title_spans = vec![
        Span::styled(
            format!(" [{}] ", hotkey),
            Style::default()
                .fg(if focused {
                    app.theme.accent
                } else {
                    app.theme.fg_dim
                })
                .add_modifier(if focused {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
        ),
        Span::styled(
            name.to_string(),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            latest_str,
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(zoom_str, Style::default().fg(app.theme.fg_dim)),
    ];

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .title(Line::from(title_spans));

    let inner = block.inner(area);
    f.render_widget(block, area);

    if inner.height < 1 || inner.width < 8 {
        return;
    }

    if all_points.is_empty() {
        render_empty_chart(f, app, inner, empty_msg);
        // Cache the block rect so 5/6/7 / clicks can still focus an
        // empty chart even when there is no plot to hover over.
        record_layout(
            app,
            chart_idx,
            ProfileChartLayout {
                block_rect: area,
                plot_rect: Rect::new(inner.x, inner.y, 0, 0),
                points: Vec::new(),
                point_screen_xy: Vec::new(),
                unit,
                decimals,
                color,
            },
        );
        return;
    }

    let window_days = zoom_days as i64;
    let scroll = app
        .profile_chart_scroll
        .get(chart_idx)
        .copied()
        .unwrap_or(0) as i64;
    let visible = window_slice(all_points, window_days, scroll);
    let (vis_min, vis_max, _) = window_stats(&visible);

    // Plot fills the whole inner area now; stats subtitle is gone.
    let plot_area = inner;
    let dim = Style::default().fg(app.theme.fg_dim);

    if plot_area.height < 3 {
        record_layout(
            app,
            chart_idx,
            ProfileChartLayout {
                block_rect: area,
                plot_rect: Rect::new(plot_area.x, plot_area.y, 0, 0),
                points: visible,
                point_screen_xy: Vec::new(),
                unit,
                decimals,
                color,
            },
        );
        return;
    }

    // The visible window's x-bounds: cover exactly `window_days` so the
    // line doesn't stretch when there are only a couple of points
    // inside a wide window.
    let today = chrono::Local::now().date_naive();
    let window_end = today - chrono::Duration::days(scroll);
    let window_start = window_end - chrono::Duration::days(window_days);
    let first_ord = window_start.num_days_from_ce() as f64;
    let last_ord = window_end.num_days_from_ce() as f64;
    let x_span = (last_ord - first_ord).max(1.0);

    let rebased: Vec<(f64, f64)> = visible
        .iter()
        .map(|(d, v)| (d.num_days_from_ce() as f64 - first_ord, *v))
        .collect();

    let range = (vis_max - vis_min).max(0.5);
    let pad = range * 0.15;
    let y_min = vis_min - pad;
    let y_max = vis_max + pad;

    // X-axis labels — 3 evenly-spaced ticks formatted by window size.
    // Same scheme as trends: short ranges show day, mid ranges show
    // month, multi-year ranges show year-abbreviated months.
    let x_label_strs = compute_x_labels(
        window_start,
        window_end,
        window_days,
        app.config.display.date_pattern(true),
    );
    let line_style = Style::default().fg(color);
    let fmt_y = |v: f64| -> String {
        // Normalize -0.0 → 0.0 so labels never read "-0.0".
        let v = if v.abs() < 10f64.powi(-(decimals as i32 + 1)) {
            0.0
        } else {
            v
        };
        format!("{:.dec$}", v, dec = decimals as usize)
    };

    // Y-axis labels — pick "nice" tick values inside [y_min, y_max]
    // using the same step-magnitude rounding trends.rs uses, so the
    // labels show round numbers (78.0, 79.0, 80.0…) instead of the
    // padded data extremes (76.84, 79.10, 81.36). No unit suffix —
    // the title already shows the latest value with units.
    let y_tick_values = compute_y_ticks_in_range(y_min, y_max, plot_area.height as usize);
    let y_labels: Vec<Line> = y_tick_values
        .iter()
        .map(|v| Line::from(Span::styled(fmt_y(*v), dim)))
        .collect();

    // Compute the graph rect the same way ratatui's `Chart::layout`
    // does, BEFORE rendering the chart (chart constructor consumes
    // the label strings). Layout reserves:
    //   - left:   max y-label width (+ 1 col for the y-axis line)
    //   - bottom: 2 rows (x-axis line + x-label row)
    let widest_y_label = y_tick_values
        .iter()
        .map(|v| fmt_y(*v))
        .max_by_key(|s| s.len())
        .unwrap_or_else(|| fmt_y(y_max));
    let y_label_w = ratatui_y_label_left_pad_str(
        &widest_y_label,
        x_label_strs.first().map(|s| s.as_str()).unwrap_or(""),
        plot_area.width,
    );
    let graph_x = plot_area.x.saturating_add(y_label_w + 1);
    let graph_w = plot_area.width.saturating_sub(y_label_w + 1);
    let graph_h = plot_area.height.saturating_sub(2);
    let plot_data_rect = Rect::new(graph_x, plot_area.y, graph_w, graph_h.max(1));

    // Single clean braille line — no per-point dot decoration. Hover
    // overlay supplies the only on-line marker.
    let datasets = vec![Dataset::default()
        .marker(symbols::Marker::Braille)
        .graph_type(GraphType::Line)
        .style(line_style)
        .data(&rebased)];

    let chart = Chart::new(datasets)
        .x_axis(
            Axis::default()
                .style(Style::default().fg(app.theme.border))
                .bounds([0.0, x_span])
                .labels(
                    x_label_strs
                        .iter()
                        .map(|s| Line::from(Span::styled(s.clone(), dim)))
                        .collect::<Vec<_>>(),
                ),
        )
        .y_axis(
            Axis::default()
                .style(Style::default().fg(app.theme.border))
                .bounds([y_min, y_max])
                .labels(y_labels),
        );

    f.render_widget(chart, plot_area);

    // Pre-compute each visible point's screen coordinates using
    // ratatui's canvas pixel→cell math, so the snap dot lands on the
    // exact same cell the line widget drew the data point into.
    let point_screen_xy: Vec<(u16, u16)> = rebased
        .iter()
        .map(|(dx, dy)| data_to_screen(*dx, *dy, x_span, y_min, y_max, plot_data_rect))
        .collect();

    record_layout(
        app,
        chart_idx,
        ProfileChartLayout {
            block_rect: area,
            plot_rect: plot_data_rect,
            points: visible,
            point_screen_xy,
            unit,
            decimals,
            color,
        },
    );
}

/// Project a (data_x, data_y) point onto the on-screen plot rect,
/// matching ratatui's Canvas/Painter::get_point exactly so the snap
/// dot lands in the same cell the braille line widget drew the
/// point into.
///
/// Braille canvas resolution = (graph_w * 2, graph_h * 4) pixels.
/// Pixel coordinate of (data_x, data_y) is then divided by 2/4 to
/// find the containing cell — matching ratatui-0.29 widgets/canvas.rs
/// `Painter::get_point` and BrailleGrid::paint.
fn data_to_screen(
    data_x: f64,
    data_y: f64,
    x_span: f64,
    y_min: f64,
    y_max: f64,
    graph: Rect,
) -> (u16, u16) {
    let gw = graph.width.max(1) as f64;
    let gh = graph.height.max(1) as f64;
    let res_x = gw * 2.0;
    let res_y = gh * 4.0;
    let span_x = x_span.max(1e-9);
    let span_y = (y_max - y_min).max(1e-9);
    // Pixel coords inside the canvas.
    let pix_x = ((data_x.clamp(0.0, x_span)) * (res_x - 1.0) / span_x).max(0.0);
    let pix_y = ((y_max - data_y.clamp(y_min, y_max)) * (res_y - 1.0) / span_y).max(0.0);
    // Cell coords = pixel / dots-per-cell.
    let cell_x = (pix_x / 2.0) as u16;
    let cell_y = (pix_y / 4.0) as u16;
    let col = graph.x + cell_x.min(graph.width.saturating_sub(1));
    let row = graph.y + cell_y.min(graph.height.saturating_sub(1));
    (col, row)
}

/// Replica of ratatui's `Chart::max_width_of_labels_left_of_y_axis`,
/// returning the column count reserved for y-axis labels (everything
/// to the left of the y-axis vertical line).
/// Mirror of ratatui's `Chart::max_width_of_labels_left_of_y_axis`,
/// taking the already-formatted widest y-label string + first x-label
/// (which spills half its width left of the y-axis under Center
/// alignment). Capped at `area_width / 3` to match ratatui's clamp.
fn ratatui_y_label_left_pad_str(widest_y_label: &str, first_x_label: &str, area_width: u16) -> u16 {
    use unicode_width::UnicodeWidthStr;
    let y_label_max = widest_y_label.width() as u16;
    let x_first_overlap = (first_x_label.width() as u16) / 2;
    let raw = y_label_max.max(x_first_overlap);
    raw.min(area_width / 3)
}

/// Pick "nice" Y-axis tick values inside `[y_min, y_max]` using the
/// same step-magnitude rounding as the Trends plots,
/// then snap to round multiples so the labels read 78.0 / 79.0 / 80.0
/// instead of 76.84 / 79.10 / 81.36 (the padded data extremes). Always
/// returned in ascending order — the caller passes them straight to
/// `Axis::labels`, which renders index 0 at the bottom of the axis.
fn compute_y_ticks_in_range(y_min: f64, y_max: f64, chart_h: usize) -> Vec<f64> {
    let target_ticks = (chart_h / 3).clamp(2, 5);
    let span = (y_max - y_min).max(1e-9);
    let raw_step = span / target_ticks as f64;
    if raw_step <= 0.0 || !raw_step.is_finite() {
        return vec![y_min, y_max];
    }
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

    // Round y_min UP to the next multiple of nice_step so labels
    // sit on round numbers.
    let first_tick = (y_min / nice_step).ceil() * nice_step;
    let mut ticks = Vec::new();
    let mut v = first_tick;
    while v <= y_max + nice_step * 1e-6 {
        ticks.push(v);
        v += nice_step;
    }
    if ticks.is_empty() {
        ticks.push(y_min);
        ticks.push(y_max);
    } else if ticks.len() == 1 {
        // Pad with the data bounds so the axis never collapses to a
        // single label.
        if (ticks[0] - y_min).abs() > nice_step * 0.5 {
            ticks.insert(0, y_min);
        }
        if (y_max - ticks[ticks.len() - 1]).abs() > nice_step * 0.5 {
            ticks.push(y_max);
        }
    }
    ticks
}

/// Pick adaptive x-axis labels based on the visible window length:
///   ≤ 60d   → "Mar 4"  (3 ticks)
///   ≤ 365d  → "Mar"    (4 ticks, month abbrev)
///   ≤ 1825d → "Mar'25" (4 ticks, month + 2-digit year)
///   else    → "2023"   (4 ticks, year)
/// Returned strings line up with the Axis::labels evenly-distributed
/// rendering — i.e. the i-th string lands at i / (n-1) of x_span.
fn compute_x_labels(
    window_start: NaiveDate,
    window_end: NaiveDate,
    window_days: i64,
    short_date: &str,
) -> Vec<String> {
    let n = if window_days <= 60 { 3 } else { 4 };
    let span = (window_end.num_days_from_ce() - window_start.num_days_from_ce()) as f64;
    (0..n)
        .map(|i| {
            let frac = if n == 1 {
                0.0
            } else {
                i as f64 / (n - 1) as f64
            };
            let offset = (frac * span).round() as i64;
            let d = window_start + chrono::Duration::days(offset);
            if window_days <= 60 {
                d.format(short_date).to_string()
            } else if window_days <= 365 {
                d.format("%b").to_string()
            } else if window_days <= 1825 {
                d.format("%b'%y").to_string()
            } else {
                d.format("%Y").to_string()
            }
        })
        .collect()
}

/// Empty-state placeholder for a chart with no data yet — vertically
/// and horizontally centered, italic + dim, with a small em-dash
/// frame. Replaces the previous top-aligned dim text.
fn render_empty_chart(f: &mut Frame, app: &App, area: Rect, msg: &str) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    use unicode_width::UnicodeWidthStr;
    let line_text = format!("—  {}  —", app.read_error().unwrap_or(msg));
    let line_w = (line_text.width() as u16).min(area.width);
    let pad_y = area.height / 2;
    let pad_x = area.width.saturating_sub(line_w) / 2;
    let row = Rect::new(area.x + pad_x, area.y + pad_y, line_w, 1);
    f.render_widget(
        Paragraph::new(Span::styled(
            line_text,
            Style::default()
                .fg(app.theme.fg_dim)
                .add_modifier(Modifier::ITALIC),
        )),
        row,
    );
}

/// Light hover overlay: a single highlight cell on the snapped data
/// point and a one-line `Apr 22 · 75.8 kg` label nearby. No
/// crosshair lines, no bordered tooltip card — the point pops just
/// enough to read.
fn render_chart_hover_tooltip(
    f: &mut Frame,
    app: &App,
    layout: &ProfileChartLayout,
    date: NaiveDate,
    value: f64,
    _mouse_x: u16,
    _mouse_y: u16,
) {
    use unicode_width::UnicodeWidthStr;

    let point_idx = layout
        .points
        .iter()
        .position(|(d, v)| *d == date && (*v - value).abs() < 1e-9)
        .unwrap_or(0);
    let (snap_col, snap_row) = match layout.point_screen_xy.get(point_idx).copied() {
        Some(xy) => xy,
        None => return,
    };

    let plot = layout.plot_rect;
    if plot.width == 0 || plot.height == 0 {
        return;
    }

    // Snap dot — single bold `●` in the line color, drawn on top of
    // the line so the user knows exactly which entry is selected.
    if snap_col >= plot.x
        && snap_col < plot.x + plot.width
        && snap_row >= plot.y
        && snap_row < plot.y + plot.height
    {
        let cell = Rect::new(snap_col, snap_row, 1, 1);
        f.render_widget(
            Paragraph::new(Span::styled(
                "\u{25CF}",
                Style::default()
                    .fg(layout.color)
                    .add_modifier(Modifier::BOLD),
            )),
            cell,
        );
    }

    // One-line label `Apr 22 · 75.8 kg` floated next to the snap.
    let label = format!(
        " {} · {:.dec$} {} ",
        app.short_date(date),
        value,
        layout.unit,
        dec = layout.decimals as usize,
    );
    let lw = label.width() as u16;
    let bx_end = layout.block_rect.x + layout.block_rect.width.saturating_sub(1);
    let by_end = layout.block_rect.y + layout.block_rect.height.saturating_sub(1);

    // Prefer to the right of the snap, on the same row; flip left if
    // the label would clip; nudge up a row if it lands on the snap.
    let mut x = snap_col.saturating_add(2);
    if x + lw > bx_end {
        x = snap_col.saturating_sub(lw + 1);
    }
    let mut y = snap_row;
    if y == snap_row && y + 1 < by_end {
        y = y.saturating_sub(1).max(layout.block_rect.y + 1);
    }
    if y >= by_end {
        y = by_end.saturating_sub(1);
    }

    let rect = Rect::new(x, y, lw.min(bx_end.saturating_sub(x)), 1);
    super::clear(f, app, rect);
    f.render_widget(
        Paragraph::new(Span::styled(
            label,
            Style::default()
                .fg(layout.color)
                .add_modifier(Modifier::BOLD),
        )),
        rect,
    );
}

/// Slice the trailing window from `all_points` corresponding to the
/// last `window_days` ending at `today - scroll_days`. Points are
/// kept chronological.
fn window_slice(
    all_points: &[(NaiveDate, f64)],
    window_days: i64,
    scroll_days: i64,
) -> Vec<(NaiveDate, f64)> {
    let today = chrono::Local::now().date_naive();
    let window_end = today - chrono::Duration::days(scroll_days);
    let window_start = window_end - chrono::Duration::days(window_days);
    all_points
        .iter()
        .filter(|(d, _)| *d >= window_start && *d <= window_end)
        .copied()
        .collect()
}

fn window_stats(points: &[(NaiveDate, f64)]) -> (f64, f64, f64) {
    if points.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut sum = 0.0;
    for (_, v) in points {
        if *v < min {
            min = *v;
        }
        if *v > max {
            max = *v;
        }
        sum += *v;
    }
    (min, max, sum / points.len() as f64)
}

/// Stash the layout into `app.profile_chart_layouts[idx]`. The
/// renderer is the only place that knows the actual on-screen plot
/// rectangles, and the mouse handler later in the same tick needs
/// them, so the array lives behind a `RefCell`.
fn record_layout(app: &App, idx: usize, layout: ProfileChartLayout) {
    if idx >= 3 {
        return;
    }
    app.profile_chart_layouts.borrow_mut()[idx] = Some(layout);
}

/// Returns the preset slice used for the active weight unit.
pub fn weight_goal_presets(app: &App) -> &'static [f64] {
    if app.weight_unit_kg {
        crate::nutrition::WEIGHT_GOAL_PRESETS_KG
    } else {
        crate::nutrition::WEIGHT_GOAL_PRESETS_LBS
    }
}

/// Hit-test for left/right arrow clicks on profile toggle rows
/// (Sex / Activity / Nutrition Mode). Each row renders as
/// `[cursor:2][label:L]◀ [value:V] ▶...` so the arrow positions are
/// determined by the label width and current value width. Returns
/// `Some(-1)` for the left arrow, `Some(1)` for the right arrow / value
/// text, or `None` if the click is on the label.
///
/// Click zones:
///   - left arrow + adjacent space (2 cells) → cycle backward
///   - value text + right arrow + adjacent space → cycle forward
///   - label text → no-op (nothing to cycle there)
///
/// The value text doubles as a forward-cycle target so users don't have
/// to hit the 1-cell ▶ arrow precisely — clicking the visible value
/// just advances to the next mode.
pub fn profile_arrow_hit(app: &App, cursor: usize, inner_col: usize) -> Option<i32> {
    let profile = app.drawn(app.db.get_profile());
    let (label_len, value_len) = match cursor {
        0 => {
            let val = match profile.sex.as_deref().unwrap_or("not set") {
                "male" => "Male",
                "female" => "Female",
                other => other,
            };
            (17usize, val.chars().count())
        }
        3 => {
            let level = profile.activity_level.as_deref().unwrap_or("moderate");
            let v = if level == "custom" {
                "Custom".to_string()
            } else {
                let label = crate::nutrition::activity_label(level).unwrap_or("Moderately Active");
                let mult = crate::nutrition::activity_multiplier(level).unwrap_or(1.55);
                format!("{} ({:.2}×)", label, mult)
            };
            (17usize, v.chars().count())
        }
        5 => {
            let val = match profile.nutrition_mode.as_str() {
                "recommended" => "Recommended",
                "targets" => "Custom Targets",
                _ => "Macro Split",
            };
            (6usize, val.chars().count())
        }
        _ => return None,
    };

    // Layout: cursor(2) + label(L) + ◀(1) + space(1) + value(V) + space(1) + ▶(1)
    let left_lo = 2 + label_len;
    let left_hi = left_lo + 1;
    let value_lo = left_hi + 1;
    let value_hi = value_lo + value_len.saturating_sub(1);
    let right_hi = value_hi + 2;
    if inner_col >= left_lo && inner_col <= left_hi {
        Some(-1)
    } else if inner_col >= value_lo && inner_col <= right_hi {
        // Value text + trailing space + ▶ all cycle forward — gives the
        // user a wide click target instead of asking them to hit a
        // 1-cell glyph precisely.
        Some(1)
    } else {
        None
    }
}

#[allow(
    clippy::vec_init_then_push,
    reason = "one push per rendered line, mirroring the render code"
)]
pub(crate) fn profile_line_cursors(profile: &crate::db::UserProfile) -> Vec<Option<usize>> {
    let mut layout: Vec<Option<usize>> = Vec::new();

    // ── BODY section ──
    layout.push(None); // "  BODY" header
    layout.push(Some(0)); // Sex
    layout.push(Some(1)); // Age
    layout.push(Some(2)); // Height
    layout.push(None); // Weight (read-only)
    layout.push(None); // Body fat (read-only)
    layout.push(None); // separator

    // ── ACTIVITY & GOALS section ──
    layout.push(None); // header
    layout.push(Some(3)); // Activity
    layout.push(Some(4)); // Calorie Target
    layout.push(Some(9)); // Activity Offset
    layout.push(None); // separator

    // ── NUTRITION MODE section ──
    layout.push(None); // header
    layout.push(Some(5)); // Mode selector
    layout.push(None); // tooltip

    match profile.nutrition_mode.as_str() {
        "targets" => {
            layout.push(None); // blank
            layout.push(None); // table header
            layout.push(Some(6));
            layout.push(Some(7));
            layout.push(Some(8));
        }
        "macros" => {
            layout.push(None); // blank
            layout.push(Some(6));
            layout.push(Some(7));
            layout.push(Some(8));
            let total_pct = profile.protein_pct + profile.carbs_pct + profile.fat_pct;
            if total_pct > 0 {
                layout.push(None); // blank
                layout.push(None); // macro bar
                layout.push(None); // legend
                if total_pct != 100 {
                    layout.push(None); // total warning
                }
            }
        }
        _ => {} // "recommended" — no extra rows
    }

    // ── WEIGHT GOAL section ──
    layout.push(None); // separator
    layout.push(None); // "  WEIGHT GOAL" header
    layout.push(Some(10)); // Rate row
    layout
}

/// Render the BMI explanation tooltip near the given screen coordinates.
/// Called from the top-level `render()` after the rest of the frame is drawn.
pub fn render_bmi_tooltip(f: &mut Frame, app: &App, x: u16, y: u16, area: Rect) {
    let title = " BMI (Body Mass Index) ";
    let body: &[&str] = &[
        "A simple ratio of weight to height² used to flag",
        "likely under-/over-weight ranges:",
        "",
        "  < 18.5    Underweight",
        "  18.5–25   Normal",
        "  25–30     Overweight",
        "  30+       Obese",
        "",
        "Note: BMI cannot tell muscle from fat, so",
        "muscular and athletic people often score high",
        "without being unhealthily overweight. Treat it",
        "as a rough indicator, not a diagnosis.",
    ];

    let max_w = body
        .iter()
        .map(|l| l.len())
        .max()
        .unwrap_or(0)
        .max(title.len());
    let tooltip_w = (max_w as u16 + 4).min(area.width);
    let tooltip_h = (body.len() as u16 + 2).min(area.height);

    let px = if x + tooltip_w <= area.width {
        x
    } else {
        area.width.saturating_sub(tooltip_w)
    };
    let py_below = y + 1;
    let py = if py_below + tooltip_h <= area.height {
        py_below
    } else {
        y.saturating_sub(tooltip_h)
    };

    let tooltip_area = Rect::new(px, py, tooltip_w, tooltip_h);
    super::clear(f, app, tooltip_area);

    let block = Block::default()
        .title(Span::styled(
            title,
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.border));
    let inner = block.inner(tooltip_area);
    f.render_widget(block, tooltip_area);

    let lines: Vec<Line> = body
        .iter()
        .map(|l| {
            Line::from(Span::styled(
                format!(" {}", l),
                Style::default().fg(app.theme.fg),
            ))
        })
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

// ── Helpers ──

/// Render a numeric field whose editability depends on whether the activity
/// level is "custom". When `unlocked == false`, the row is dimmed and Enter
/// is rejected (handled in `handle_profile_key`).
fn render_locked_field(
    app: &App,
    idx: usize,
    label: &str,
    value: String,
    unit: &str,
    unlocked: bool,
    is_editing: bool,
) -> Line<'static> {
    let is_selected = idx == app.profile_cursor;
    let cursor = if is_selected { "▸ " } else { "  " };

    let label_style = if !unlocked {
        Style::default().fg(app.theme.fg_dim)
    } else if is_selected {
        Style::default()
            .fg(app.theme.fg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(app.theme.fg)
    };

    let val_style = if !unlocked {
        Style::default().fg(app.theme.fg_dim)
    } else {
        Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD)
    };

    let unit_style = Style::default().fg(app.theme.fg_dim);

    let display_val = if unlocked && is_editing && is_selected {
        format!("{}_", app.input_buffer)
    } else {
        value
    };

    Line::from(vec![
        Span::styled(cursor.to_string(), label_style),
        Span::styled(format!("{:<16} ", label), label_style),
        Span::styled(display_val, val_style),
        Span::styled(format!(" {}", unit), unit_style),
    ])
}

fn render_field<'a>(
    app: &'a App,
    idx: usize,
    label: &'a str,
    value: &'a str,
    is_editing: bool,
) -> Line<'a> {
    let is_selected = idx == app.profile_cursor;
    let cursor = if is_selected { "▸ " } else { "  " };
    let label_style = if is_selected {
        Style::default()
            .fg(app.theme.fg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(app.theme.fg)
    };

    if is_editing && is_selected {
        let field = ProfileField::ALL[idx];

        // Imperial height: show split feet/inches fields
        if matches!(field, ProfileField::Height) && !app.height_unit_cm {
            let ft_style = if app.height_field == 0 && !app.profile_unit_focus {
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(app.theme.accent)
            };
            let in_style = if app.height_field == 1 && !app.profile_unit_focus {
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(app.theme.accent)
            };
            let ft_cursor = if app.height_field == 0 && !app.profile_unit_focus {
                "_"
            } else {
                ""
            };
            let in_cursor = if app.height_field == 1 && !app.profile_unit_focus {
                "_"
            } else {
                ""
            };

            let btn_style = if app.profile_unit_focus {
                app.theme.selected().add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(app.theme.fg_dim)
            };

            return Line::from(vec![
                Span::styled(cursor, label_style),
                Span::styled(format!("{:<16} ", label), label_style),
                Span::styled(format!("{}{}", app.height_feet_buf, ft_cursor), ft_style),
                Span::styled("ft ", Style::default().fg(app.theme.fg_dim)),
                Span::styled(format!("{}{}", app.height_inches_buf, in_cursor), in_style),
                Span::styled("in", Style::default().fg(app.theme.fg_dim)),
                Span::styled("  ", Style::default()),
                Span::styled(" ft'in ▾ ", btn_style),
            ]);
        }

        let input_style = if app.profile_unit_focus {
            Style::default().fg(app.theme.accent)
        } else {
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD)
        };
        let cursor_char = if app.profile_unit_focus { " " } else { "_" };

        let mut spans = vec![
            Span::styled(cursor, label_style),
            Span::styled(format!("{:<16} ", label), label_style),
            Span::styled(format!("{}{}", app.input_buffer, cursor_char), input_style),
        ];

        // Unit dropdown button for height (cm mode)
        if matches!(field, ProfileField::Height) {
            let btn_style = if app.profile_unit_focus {
                app.theme.selected().add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(app.theme.fg_dim)
            };
            spans.push(Span::styled("  ", Style::default()));
            spans.push(Span::styled(" cm ▾ ", btn_style));
        }

        Line::from(spans)
    } else {
        Line::from(vec![
            Span::styled(cursor, label_style),
            Span::styled(format!("{:<16} ", label), label_style),
            Span::styled(value, Style::default().fg(app.theme.accent)),
        ])
    }
}

fn render_unit_dropdown(f: &mut Frame, app: &App, panel_area: Rect) {
    let field = ProfileField::ALL[app.profile_cursor];
    let options: Option<[&str; 2]> = match field {
        ProfileField::Height => Some(["cm", "ft'in"]),
        // WeightGoal is rendered inline in render_left_panel.
        _ => None,
    };
    if let Some(opts) = options {
        let inner = Block::default().borders(Borders::ALL).inner(panel_area);
        // Row: section header(1) + cursor index + 1 (below the field)
        // Body section starts at line 0 (header), fields at 1,2,3
        let scroll = app.profile_panel.get().map_or(0, |p| p.scroll);
        let row_y = inner.y + (app.profile_cursor + 2).saturating_sub(scroll) as u16;
        let btn_x = inner.x + 2 + 16 + 1 + app.input_buffer.len() as u16 + 1 + 2;

        let max_label = opts.iter().map(|o| o.len()).max().unwrap_or(3);
        let dropdown_w = (max_label + 4) as u16;
        let dropdown_h = opts.len() as u16 + 2;

        let overlay = Rect::new(btn_x, row_y, dropdown_w, dropdown_h);
        super::clear(f, app, overlay);

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(app.theme.accent));
        let dd_inner = block.inner(overlay);
        f.render_widget(block, overlay);

        let mut dd_lines = Vec::new();
        for (di, opt) in opts.iter().enumerate() {
            let is_highlighted = di == app.profile_unit_cursor;
            if is_highlighted {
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
        super::render_rows(f, app, dd_inner, 0, dd_lines);
    }
}

#[cfg(test)]
mod chart_helpers_tests {
    use super::*;
    use chrono::NaiveDate;

    fn pt(y: i32, m: u32, d: u32, v: f64) -> (NaiveDate, f64) {
        (NaiveDate::from_ymd_opt(y, m, d).unwrap(), v)
    }

    #[test]
    fn window_stats_handles_empty() {
        let (mn, mx, av) = window_stats(&[]);
        assert_eq!((mn, mx, av), (0.0, 0.0, 0.0));
    }

    #[test]
    fn window_stats_computes_min_max_avg() {
        let pts = vec![
            pt(2026, 4, 1, 80.0),
            pt(2026, 4, 2, 78.0),
            pt(2026, 4, 3, 82.0),
        ];
        let (mn, mx, av) = window_stats(&pts);
        assert!((mn - 78.0).abs() < 0.01);
        assert!((mx - 82.0).abs() < 0.01);
        assert!((av - 80.0).abs() < 0.01);
    }

    #[test]
    fn ratatui_y_label_pad_picks_widest_label() {
        // Widest = "81.2 kg" = 7 chars; "Mar 4" overlap = 2 cols.
        // In a 100-wide area the cap (width/3) doesn't kick in.
        let pad = ratatui_y_label_left_pad_str("81.2 kg", "Mar 4", 100);
        assert_eq!(pad, 7);
    }

    #[test]
    fn compute_y_ticks_picks_round_intermediate_values() {
        // 76..82 with 8-row chart → step magnitude ~1, expect ticks
        // landing on whole numbers inside the range.
        let ticks = compute_y_ticks_in_range(76.5, 81.8, 8);
        assert!(!ticks.is_empty());
        // Every tick should be inside [y_min, y_max], ascending.
        let mut prev = f64::NEG_INFINITY;
        for t in &ticks {
            assert!(*t >= 76.0 && *t <= 82.0, "tick {} out of band", t);
            assert!(*t > prev, "ticks not ascending: {} after {}", t, prev);
            prev = *t;
        }
    }

    #[test]
    fn compute_x_labels_adapts_to_window_length() {
        let s = NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
        // 30d window → "%b %-d" format, 3 ticks.
        let labels30 = compute_x_labels(s, s + chrono::Duration::days(30), 30, "%b %-d");
        assert_eq!(labels30.len(), 3);
        assert!(labels30[0].contains("Mar"));

        // 365d window → "%b" only, 4 ticks.
        let labels365 = compute_x_labels(s, s + chrono::Duration::days(365), 365, "%b %-d");
        assert_eq!(labels365.len(), 4);
        // No day numbers.
        for l in &labels365 {
            assert!(!l.chars().any(|c| c.is_ascii_digit()), "{} has digits", l);
        }

        // 5y window → year-abbrev "Mar'31", 4 ticks.
        let labels5y = compute_x_labels(s, s + chrono::Duration::days(1825), 1825, "%b %-d");
        assert_eq!(labels5y.len(), 4);
        assert!(
            labels5y[0].contains("'"),
            "expected year-abbrev: {}",
            labels5y[0]
        );

        // 10y window → "%Y", 4 ticks.
        let labels10y = compute_x_labels(s, s + chrono::Duration::days(3650), 3650, "%b %-d");
        assert_eq!(labels10y.len(), 4);
        assert!(
            labels10y[0].len() == 4,
            "expected 4-digit year: {}",
            labels10y[0]
        );
    }

    #[test]
    fn zoom_badge_uses_years_for_clean_multiples() {
        assert_eq!(format_zoom_badge(7), "7d");
        assert_eq!(format_zoom_badge(60), "60d");
        assert_eq!(format_zoom_badge(180), "180d");
        assert_eq!(format_zoom_badge(365), "1y");
        assert_eq!(format_zoom_badge(730), "2y");
        assert_eq!(format_zoom_badge(1825), "5y");
        assert_eq!(format_zoom_badge(3650), "10y");
    }

    #[test]
    fn zoom_default_index_is_60d() {
        assert_eq!(PROFILE_CHART_ZOOM_DAYS[PROFILE_CHART_DEFAULT_ZOOM], 60);
    }

    #[test]
    fn data_to_screen_matches_canvas_corners() {
        // Mirrors ratatui's Painter::get_point for braille markers
        // (resolution = (w*2, h*4)) so the snap dot lands on the same
        // cell the Chart widget rendered the data point into.
        let g = Rect::new(10, 5, 20, 10);
        // Bottom-left of plot.
        let (col, row) = data_to_screen(0.0, 0.0, 60.0, 0.0, 100.0, g);
        assert_eq!((col, row), (10, 14));
        // Top-right.
        let (col, row) = data_to_screen(60.0, 100.0, 60.0, 0.0, 100.0, g);
        assert_eq!((col, row), (29, 5));
    }
}

#[cfg(test)]
mod arrow_hit_tests {
    use super::*;
    use crate::app::App;
    use crate::config::Config;
    use crate::db::Database;

    fn test_app() -> App {
        let db = Database::open_in_memory().unwrap();
        App::new(Config::default(), db)
    }

    /// Default mode is "macros" → "Macro Split" (11 chars).
    /// `[cursor:0..1][Mode  :2..7]◀(8) (9)[Macro Split:10..20] (21)▶(22)`
    #[test]
    fn nutrition_mode_left_arrow_hit() {
        let app = test_app();
        assert_eq!(profile_arrow_hit(&app, 5, 8), Some(-1));
        assert_eq!(profile_arrow_hit(&app, 5, 9), Some(-1)); // adjacent space
    }

    #[test]
    fn nutrition_mode_right_arrow_hit() {
        let app = test_app();
        // "Macro Split" is 11 chars: right zone = (21, 22).
        assert_eq!(profile_arrow_hit(&app, 5, 21), Some(1));
        assert_eq!(profile_arrow_hit(&app, 5, 22), Some(1));
    }

    #[test]
    fn nutrition_mode_label_does_not_register_as_arrow() {
        let app = test_app();
        // "Mode  " spans cols 2..7 — clicking the label should not cycle.
        for col in 2..=7 {
            assert_eq!(profile_arrow_hit(&app, 5, col), None, "col {}", col);
        }
    }

    /// Regression: clicking the value text now cycles forward (a wider
    /// hit target than the 1-cell ▶ glyph). The label still doesn't.
    #[test]
    fn nutrition_mode_value_text_cycles_forward() {
        let app = test_app();
        // Value "Macro Split" spans cols 10..20.
        for col in 10..=20 {
            assert_eq!(profile_arrow_hit(&app, 5, col), Some(1), "col {}", col);
        }
    }

    #[test]
    fn nutrition_mode_arrow_zone_shifts_with_value_width() {
        // "Custom Targets" = 14 chars (3 wider than "Macro Split"),
        // so the right arrow moves 3 cells to the right.
        let app = test_app();
        let mut profile = app.db.get_profile().unwrap_or_default();
        profile.nutrition_mode = "targets".to_string();
        app.db.save_profile(&profile).unwrap();
        // Right arrow now at cols 24..25 instead of 21..22. The value
        // text (cols 10..23) also cycles forward — clicking anywhere
        // inside or on the trailing arrow advances the mode.
        assert_eq!(profile_arrow_hit(&app, 5, 21), Some(1)); // value char
        assert_eq!(profile_arrow_hit(&app, 5, 24), Some(1)); // ▶ arrow
        assert_eq!(profile_arrow_hit(&app, 5, 25), Some(1)); // adjacent cell
    }

    #[test]
    fn sex_arrows_register() {
        // Sex label is 17 chars, so left arrow at 19..20.
        // Default sex is "not set" (7 chars) so right arrow at 28..29.
        // Setting it to "male" (Male=4 chars) puts right arrow at 25..26.
        let app = test_app();
        let mut profile = app.db.get_profile().unwrap_or_default();
        profile.sex = Some("male".to_string());
        app.db.save_profile(&profile).unwrap();
        assert_eq!(profile_arrow_hit(&app, 0, 19), Some(-1));
        assert_eq!(profile_arrow_hit(&app, 0, 25), Some(1));
        assert_eq!(profile_arrow_hit(&app, 0, 26), Some(1));
    }

    #[test]
    fn unknown_cursor_returns_none() {
        let app = test_app();
        assert_eq!(profile_arrow_hit(&app, 1, 19), None); // Age
        assert_eq!(profile_arrow_hit(&app, 4, 19), None); // Calorie target
    }

    /// Same widened-hit-zone rule applies to the Sex row — clicking
    /// the displayed value (e.g. "Male") cycles forward.
    #[test]
    fn sex_value_text_cycles_forward() {
        let app = test_app();
        let mut profile = app.db.get_profile().unwrap_or_default();
        profile.sex = Some("male".to_string());
        app.db.save_profile(&profile).unwrap();
        // Layout: cursor(2) + label(17) + ◀(1) + space(1) + "Male"(4) + space(1) + ▶(1)
        // value cells = 21..24
        for col in 21..=24 {
            assert_eq!(profile_arrow_hit(&app, 0, col), Some(1), "col {}", col);
        }
    }

    /// And the Activity row — the value here is wider ("Moderately
    /// Active (1.55×)" etc.) so the clickable zone scales with it.
    #[test]
    fn activity_value_text_cycles_forward() {
        let app = test_app();
        // Default activity is "moderate" → "Moderately Active (1.55×)"
        // (25 chars). Layout: cursor(2) + label(17) + ◀(1) + space(1)
        // + value(25) + space(1) + ▶(1).
        // First value cell = 21, last = 45.
        assert_eq!(profile_arrow_hit(&app, 3, 21), Some(1));
        assert_eq!(profile_arrow_hit(&app, 3, 30), Some(1));
        assert_eq!(profile_arrow_hit(&app, 3, 45), Some(1));
    }

    /// Regression: the renderer added a Body-fat read-only row in the
    /// Body section but `profile_line_cursors` initially missed it,
    /// shifting every cursor below by one and silently breaking mouse
    /// clicks on Activity / Calorie / Activity Offset / Mode rows.
    /// This pins the layout shape so the renderer + cursor map can't
    /// drift again without a test failure.
    #[test]
    fn line_cursors_maps_each_cursor_after_body_fat_row() {
        use super::profile_line_cursors;
        let app = test_app();
        let layout = profile_line_cursors(&app.db.get_profile().unwrap_or_default());
        // Body section: BODY header, Sex, Age, Height, Weight, Body fat, sep
        assert_eq!(layout[0], None, "BODY header");
        assert_eq!(layout[1], Some(0), "Sex");
        assert_eq!(layout[2], Some(1), "Age");
        assert_eq!(layout[3], Some(2), "Height");
        assert_eq!(layout[4], None, "Weight (read-only)");
        assert_eq!(layout[5], None, "Body fat (read-only)");
        assert_eq!(layout[6], None, "separator");
        // Activity & Goals section
        assert_eq!(layout[7], None, "ACTIVITY & GOALS header");
        assert_eq!(layout[8], Some(3), "Activity");
        assert_eq!(layout[9], Some(4), "Calorie Target");
        assert_eq!(layout[10], Some(9), "Activity Offset");
        assert_eq!(layout[11], None, "separator");
        // Nutrition Mode section
        assert_eq!(layout[12], None, "NUTRITION MODE header");
        assert_eq!(layout[13], Some(5), "Mode selector — must remain clickable");
    }

    /// `profile_line_cursors` shape changes per nutrition mode — each
    /// mode renders a different set of mode-specific rows below the
    /// segmented selector. Pin all three so a renderer change in one
    /// branch can't silently skew the layout in the others.
    #[test]
    fn line_cursors_recommended_mode_layout() {
        use super::profile_line_cursors;
        let app = test_app();
        let mut profile = app.db.get_profile().unwrap_or_default();
        profile.nutrition_mode = "recommended".to_string();
        app.db.save_profile(&profile).unwrap();

        let layout = profile_line_cursors(&app.db.get_profile().unwrap_or_default());
        // Recommended mode adds zero rows below the Mode selector +
        // tooltip. So the WEIGHT GOAL section starts at index 14.
        assert_eq!(layout[13], Some(5), "Mode selector");
        assert_eq!(layout[14], None, "Mode tooltip");
        assert_eq!(layout[15], None, "WEIGHT GOAL separator");
        assert_eq!(layout[16], None, "WEIGHT GOAL header");
        assert_eq!(layout[17], Some(10), "Rate row");
    }

    #[test]
    fn line_cursors_targets_mode_layout() {
        use super::profile_line_cursors;
        let app = test_app();
        let mut profile = app.db.get_profile().unwrap_or_default();
        profile.nutrition_mode = "targets".to_string();
        app.db.save_profile(&profile).unwrap();

        let layout = profile_line_cursors(&app.db.get_profile().unwrap_or_default());
        // targets mode renders: blank, table header, then 3 macro rows
        // (cursors 6, 7, 8).
        assert_eq!(layout[13], Some(5), "Mode selector");
        assert_eq!(layout[14], None, "Mode tooltip");
        assert_eq!(layout[15], None, "blank");
        assert_eq!(layout[16], None, "table header");
        assert_eq!(layout[17], Some(6), "Protein target row");
        assert_eq!(layout[18], Some(7), "Carbs target row");
        assert_eq!(layout[19], Some(8), "Fat target row");
    }

    #[test]
    fn line_cursors_macros_mode_with_zero_pcts_layout() {
        use super::profile_line_cursors;
        let app = test_app();
        let mut profile = app.db.get_profile().unwrap_or_default();
        profile.nutrition_mode = "macros".to_string();
        // Zero out the macro percentages so the macro bar / legend /
        // total-warning rows are skipped — this is the "fresh user"
        // branch the renderer takes when no split has been set yet.
        profile.protein_pct = 0;
        profile.carbs_pct = 0;
        profile.fat_pct = 0;
        app.db.save_profile(&profile).unwrap();

        let layout = profile_line_cursors(&app.db.get_profile().unwrap_or_default());
        // macros mode renders: blank, then 3 macro rows (cursors 6/7/8).
        // No bar, no legend, no warning — those only appear when total>0.
        assert_eq!(layout[13], Some(5), "Mode selector");
        assert_eq!(layout[14], None, "Mode tooltip");
        assert_eq!(layout[15], None, "blank");
        assert_eq!(layout[16], Some(6), "Protein %");
        assert_eq!(layout[17], Some(7), "Carbs %");
        assert_eq!(layout[18], Some(8), "Fat %");
        // No bar/legend rows; WEIGHT GOAL section starts immediately.
        assert_eq!(layout[19], None, "WEIGHT GOAL separator");
    }
}
