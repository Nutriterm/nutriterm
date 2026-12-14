use chrono::{Datelike, NaiveDate};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Axis, Block, Borders, Chart, Clear, Dataset, GraphType, Paragraph};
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

pub const PRESET_MAX_PER_ROW: usize = 5;
/// Width of a single rendered preset button including its brackets
/// (`"[ +0.50 ]"` = 9 chars). The hit-tester assumes a 1-column
/// separator between buttons, so each button's cell is 10 cols wide.
pub const PRESET_BTN_W: usize = 9;
pub const PRESET_CELL_W: usize = PRESET_BTN_W + 1; // button + separator
/// Column (relative to the left panel's inner origin) where the first
/// preset button's `[` is rendered: 2 spaces of line indent.
pub const PRESET_INDENT: usize = 2;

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

            f.render_widget(Clear, popup);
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

            f.render_widget(
                Paragraph::new(vec![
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
                ]),
                popup_inner,
            );
        }
    }
}

// ── Left Panel: Editable Fields ──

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

    let profile = app.db.get_profile().unwrap_or_default();
    let is_editing = app.input_mode == InputMode::EditProfile && app.profile_editing;
    let latest_weight = app.db.latest_weight();
    let latest_body_fat = app.db.latest_body_fat();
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
        Some((date, w)) => {
            let display_w = if app.weight_unit_kg { *w } else { w * 2.20462 };
            let date_str = date.format("%b %-d").to_string();
            (format!("{:.1}", display_w), format!("  from {}", date_str))
        }
        None => ("—".into(), "  record in diary".into()),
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
        Some((date, pct)) => {
            let date_str = date.format("%b %-d").to_string();
            (format!("{:.1}", pct), format!("  from {}", date_str))
        }
        None => ("—".into(), "  record in diary".into()),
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
        let act_selected = app.profile_cursor == 3;
        let cursor = if act_selected { "▸ " } else { "  " };
        let style = if act_selected {
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg)
        };
        let arrow_style = if act_selected {
            Style::default().fg(app.theme.fg_dim)
        } else {
            Style::default().fg(app.theme.border)
        };

        let level = profile.activity_level.as_deref().unwrap_or("moderate");
        let is_custom = level == "custom";

        let value_text = if is_custom {
            "Custom".to_string()
        } else {
            let label = nutrition::activity_label(level).unwrap_or("Moderately Active");
            let mult = nutrition::activity_multiplier(level).unwrap_or(1.55);
            format!("{} ({:.2}×)", label, mult)
        };

        let val_style = Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD);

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

        lines.push(Line::from(vec![
            Span::styled(cursor, style),
            Span::styled("Activity         ", style),
            Span::styled("◀ ", arrow_style),
            Span::styled(value_text, val_style),
            Span::styled(" ▶  ", arrow_style),
            Span::styled(desc, Style::default().fg(app.theme.fg_dim)),
        ]));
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
                        v.map(|val| format!("{:.0}{}", val, unit))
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

    // ── separator + WEIGHT GOAL section ──
    lines.push(Line::from(Span::styled(
        sep.clone(),
        Style::default().fg(app.theme.border),
    )));
    lines.push(Line::from(Span::styled(
        "  WEIGHT GOAL",
        Style::default()
            .fg(app.theme.fg_dim)
            .add_modifier(Modifier::BOLD),
    )));

    let goal_selected = app.profile_cursor == 10;
    let editing_goal = goal_selected && is_editing;
    // Track the line index of the Rate row so the dropdown overlay can
    // align below the unit button.
    let goal_row_line_idx = lines.len();
    let goal_input_len = app.input_buffer.len();
    {
        let cursor = if goal_selected { "▸ " } else { "  " };
        let label_style = if goal_selected {
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg)
        };
        let val_style = Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD);
        let dim = Style::default().fg(app.theme.fg_dim);

        let unit = if app.weight_unit_kg { "kg/wk" } else { "lb/wk" };
        let cursor_char = if editing_goal && !app.profile_unit_focus {
            "_"
        } else {
            ""
        };

        let value_str = if editing_goal {
            format!("{}{}", app.input_buffer, cursor_char)
        } else {
            let kg = profile.weight_goal_kg_per_week.unwrap_or(0.0);
            let display = if app.weight_unit_kg { kg } else { kg * 2.20462 };
            if display == 0.0 {
                "0.00".to_string()
            } else {
                format!("{:+.2}", display)
            }
        };

        // Compute the kcal delta suffix shown inline next to the rate
        let delta_suffix = profile
            .weight_goal_kg_per_week
            .filter(|kg| *kg != 0.0)
            .map(|kg| {
                let delta = crate::nutrition::kcal_delta_per_day(kg);
                let label = if delta < 0.0 { "deficit" } else { "surplus" };
                format!("   ({:+.0} kcal/day {})", delta, label)
            })
            .unwrap_or_default();

        if editing_goal {
            // Show the unit button (focused or not) for the dropdown
            let btn_style = if app.profile_unit_focus {
                Style::default()
                    .fg(Color::Black)
                    .bg(app.theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(app.theme.fg_dim)
            };
            lines.push(Line::from(vec![
                Span::styled(cursor, label_style),
                Span::styled(format!("{:<16} ", "Rate"), label_style),
                Span::styled(value_str, val_style),
                Span::styled("  ", Style::default()),
                Span::styled(format!(" {} ▾ ", unit), btn_style),
                Span::styled(delta_suffix, dim),
            ]));
        } else {
            lines.push(Line::from(vec![
                Span::styled(cursor, label_style),
                Span::styled(format!("{:<16} ", "Rate"), label_style),
                Span::styled(value_str, val_style),
                Span::styled(format!(" {}", unit), dim),
                Span::styled(delta_suffix, dim),
            ]));
        }

        // ── Quick-select preset buttons ──
        use crate::nutrition::{WEIGHT_GOAL_PRESETS_KG, WEIGHT_GOAL_PRESETS_LBS};
        let presets: &[f64] = if app.weight_unit_kg {
            WEIGHT_GOAL_PRESETS_KG
        } else {
            WEIGHT_GOAL_PRESETS_LBS
        };
        let cur_in_unit =
            profile.weight_goal_kg_per_week.map(
                |kg| {
                    if app.weight_unit_kg {
                        kg
                    } else {
                        kg * 2.20462
                    }
                },
            );

        // Bracketed buttons: "[ +0.50 ]" = 9 chars each, 1-space separator.
        // max_per_row adapts to the panel width but caps at PRESET_MAX_PER_ROW
        // so the layout wraps to at most two balanced rows for the 9 presets.
        let max_per_row =
            ((iw.saturating_sub(PRESET_INDENT)) / PRESET_CELL_W).clamp(1, PRESET_MAX_PER_ROW);

        let label_normal = Style::default().fg(app.theme.fg_dim);
        let label_active = Style::default()
            .fg(Color::Black)
            .bg(app.theme.accent)
            .add_modifier(Modifier::BOLD);
        let border_normal = Style::default().fg(app.theme.border);
        let border_active = Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD);

        // Top padding + dim "Quick select:" header.
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  Quick select:",
            Style::default().fg(app.theme.fg_dim),
        )));

        for chunk in presets.chunks(max_per_row) {
            let mut spans: Vec<Span> = vec![Span::raw("  ")];
            for (i, &p) in chunk.iter().enumerate() {
                if i > 0 {
                    spans.push(Span::raw(" "));
                }
                let is_current = matches!(cur_in_unit, Some(v) if (v - p).abs() < 0.01)
                    || (cur_in_unit.is_none() && p == 0.0);
                // 5-char label: "+0.50", "-0.50", or " 0.00"
                let label = if p.abs() < 1e-6 {
                    " 0.00".to_string()
                } else {
                    format!("{:+.2}", p)
                };
                let (b_style, l_style) = if is_current {
                    (border_active, label_active)
                } else {
                    (border_normal, label_normal)
                };
                spans.push(Span::styled("[", b_style));
                spans.push(Span::styled(format!(" {} ", label), l_style));
                spans.push(Span::styled("]", b_style));
            }
            lines.push(Line::from(spans));
        }
    }

    lines.push(Line::from(""));

    f.render_widget(Paragraph::new(lines), inner);

    // Inline unit-dropdown overlay for the Weight Goal field. The shared
    // render_unit_dropdown helper is hard-coded for Height's row position,
    // so we render this one ourselves at the actual Rate-row coordinates.
    if app.profile_unit_open && app.profile_cursor == 10 && editing_goal {
        let opts = ["kg/wk", "lb/wk"];
        // "▸ " (2) + "Rate            " (16) + " " (1) + value + "  " (2)
        let value_w = goal_input_len as u16; // input buffer width (no cursor in focus)
        let btn_x = inner.x + 2 + 16 + 1 + value_w + 2;
        let btn_y = inner.y + goal_row_line_idx as u16;
        let dd_w = 9u16;
        let dd_h = 4u16;
        // Open upwards if there's no room below
        let dd_y = if btn_y + dd_h <= inner.y + inner.height {
            btn_y + 1
        } else {
            btn_y.saturating_sub(dd_h)
        };
        let dd_area = Rect::new(btn_x, dd_y, dd_w, dd_h);
        f.render_widget(Clear, dd_area);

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
                    Style::default()
                        .fg(Color::Black)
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

    let profile = app.db.get_profile().unwrap_or_default();
    let latest_weight = app.db.latest_weight();
    let weight_for_calc = latest_weight.as_ref().map(|(_, w)| *w);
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
            let cal_target =
                crate::nutrition::daily_calorie_budget(&profile, Some(w), 0.0).unwrap_or(tdee);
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
                let display = if app.weight_unit_kg { kg } else { kg * 2.20462 };
                let unit = if app.weight_unit_kg { "kg/wk" } else { "lb/wk" };
                Some(format!("{:+.2} {}", display, unit))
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
                let p_g = cal_target * (profile.protein_pct as f64 / 100.0) / 4.0;
                let c_g = cal_target * (profile.carbs_pct as f64 / 100.0) / 4.0;
                let f_g = cal_target * (profile.fat_pct as f64 / 100.0) / 9.0;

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
        app.db
            .weight_entries(PROFILE_CHART_HISTORY_DAYS)
            .unwrap_or_default()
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

    let sleep_pts: Vec<(NaiveDate, f64)> = app
        .db
        .sleep_entries(PROFILE_CHART_HISTORY_DAYS)
        .unwrap_or_default();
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

    let bf_pts: Vec<(NaiveDate, f64)> = app
        .db
        .body_fat_entries(PROFILE_CHART_HISTORY_DAYS)
        .unwrap_or_default();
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
    let x_label_strs = compute_x_labels(window_start, window_end, window_days);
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
/// same step-magnitude rounding `trends.rs::compute_y_ticks` uses,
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
                d.format("%b %-d").to_string()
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
    let line_text = format!("—  {}  —", msg);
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
    _app: &App,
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
        date.format("%b %-d"),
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
    f.render_widget(Clear, rect);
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

pub fn preset_max_per_row(inner_w: usize) -> usize {
    ((inner_w.saturating_sub(PRESET_INDENT)) / PRESET_CELL_W).clamp(1, PRESET_MAX_PER_ROW)
}

/// Returns the 0-based line index of the **first** weight-goal preset
/// button row within the left panel. The row count itself depends on
/// how many buttons fit per row (and therefore on the panel width),
/// but the starting index only depends on everything above it.
pub fn weight_goal_preset_first_line(app: &App) -> usize {
    let profile = app.db.get_profile().unwrap_or_default();
    let mut n = 0usize;
    // BODY: header + Sex + Age + Height + Weight + Body fat + separator
    n += 7;
    // ACTIVITY & GOALS: header + Activity + Calorie Target + Activity Offset + separator
    n += 5;
    // NUTRITION MODE: header + mode + tooltip
    n += 3;
    match profile.nutrition_mode.as_str() {
        "targets" => n += 5, // blank + table header + 3 data rows
        "macros" => {
            n += 4; // blank + P/C/F rows
            let total_pct = profile.protein_pct + profile.carbs_pct + profile.fat_pct;
            if total_pct > 0 {
                n += 3; // blank + bar + legend
                if total_pct != 100 {
                    n += 1; // total warning
                }
            }
        }
        _ => {} // "recommended" — no extra rows
    }
    // WEIGHT GOAL: separator + header + Rate + blank + "Quick select:"
    n + 5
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
    let profile = app.db.get_profile().unwrap_or_default();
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
pub fn profile_line_cursors(app: &App, max_per_row: usize) -> Vec<Option<usize>> {
    let profile = app.db.get_profile().unwrap_or_default();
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
    layout.push(None); // blank padding
    layout.push(None); // "  Quick select:"

    // Preset button rows — clicking a preset row stays on the Rate cursor.
    let n_presets = weight_goal_presets(app).len();
    let n_rows = n_presets.div_ceil(max_per_row.max(1));
    for _ in 0..n_rows {
        layout.push(Some(10));
    }
    layout.push(None); // trailing blank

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
    f.render_widget(Clear, tooltip_area);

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
                Style::default()
                    .fg(Color::Black)
                    .bg(app.theme.accent)
                    .add_modifier(Modifier::BOLD)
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
                Style::default()
                    .fg(Color::Black)
                    .bg(app.theme.accent)
                    .add_modifier(Modifier::BOLD)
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
        let row_y = inner.y + 1 + app.profile_cursor as u16 + 1;
        let btn_x = inner.x + 2 + 16 + 1 + app.input_buffer.len() as u16 + 1 + 2;

        let max_label = opts.iter().map(|o| o.len()).max().unwrap_or(3);
        let dropdown_w = (max_label + 4) as u16;
        let dropdown_h = opts.len() as u16 + 2;

        let overlay = Rect::new(btn_x, row_y, dropdown_w, dropdown_h);
        f.render_widget(Clear, overlay);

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
                    Style::default()
                        .fg(Color::Black)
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
        let labels30 = compute_x_labels(s, s + chrono::Duration::days(30), 30);
        assert_eq!(labels30.len(), 3);
        assert!(labels30[0].contains("Mar"));

        // 365d window → "%b" only, 4 ticks.
        let labels365 = compute_x_labels(s, s + chrono::Duration::days(365), 365);
        assert_eq!(labels365.len(), 4);
        // No day numbers.
        for l in &labels365 {
            assert!(!l.chars().any(|c| c.is_ascii_digit()), "{} has digits", l);
        }

        // 5y window → year-abbrev "Mar'31", 4 ticks.
        let labels5y = compute_x_labels(s, s + chrono::Duration::days(1825), 1825);
        assert_eq!(labels5y.len(), 4);
        assert!(
            labels5y[0].contains("'"),
            "expected year-abbrev: {}",
            labels5y[0]
        );

        // 10y window → "%Y", 4 ticks.
        let labels10y = compute_x_labels(s, s + chrono::Duration::days(3650), 3650);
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
        let layout = profile_line_cursors(&app, 5);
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

        let layout = profile_line_cursors(&app, 5);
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

        let layout = profile_line_cursors(&app, 5);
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

        let layout = profile_line_cursors(&app, 5);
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
