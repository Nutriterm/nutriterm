// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use super::truncate_str;
use crate::app::{App, DiaryRow, InputMode, MovingItem};
use crate::food::{display_value, subtotal};
use crate::nutrition::format_grams;

/// Number of screen rows the summary bar takes (1 content row + bottom border).
/// The bar is rendered full-width in `ui::mod.rs` above the diary/sidebar
/// split, so `screen_y_to_diary_row` can still rely on this constant for the
/// absolute y where diary entries begin.
pub const DATE_HEADER_HEIGHT: u16 = 2;

pub fn render(f: &mut Frame, app: &App, area: Rect) {
    render_rows(f, app, area);
}

pub fn render_summary(f: &mut Frame, app: &App, area: Rect) {
    // Date + nav arrows are now in the tab bar (see render_tabs in
    // mod.rs), so this header only renders the calorie budget,
    // weight, and sleep inline fields.

    let t = &app.daily_totals;
    let dim = Style::default().fg(app.theme.fg_dim);
    let fg = Style::default().fg(app.theme.fg);
    let accent = Style::default()
        .fg(app.theme.accent)
        .add_modifier(Modifier::BOLD);
    let sep = Span::styled(" │ ", dim);
    let field_active = app.theme.selected().add_modifier(Modifier::BOLD);

    // ── Calories + budget ──
    let profile = app.drawn(app.db.get_profile());
    let cal_target = app.budget_on(app.selected_date, &profile);

    let ([cal, protein, carbs, fat], complete) = app.summary_labels();
    let cal_spans: Vec<Span> = match cal_target.filter(|_| complete) {
        Some(budget) => {
            let remaining = budget - t.calories;
            let is_over = remaining < 0.0;
            let rem_color = if is_over {
                app.theme.danger
            } else {
                app.theme.good
            };
            let (rem_label, rem_val) = if is_over {
                ("over", -remaining)
            } else {
                ("left", remaining)
            };
            vec![
                Span::styled(format!("{:.0}", t.calories), accent),
                Span::styled(format!(" / {:.0} kcal", budget), dim),
                Span::styled(" │ ", dim),
                Span::styled(
                    format!("{:.0}", rem_val),
                    Style::default().fg(rem_color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!(" {}", rem_label), dim),
            ]
        }
        None => vec![Span::styled(cal, accent), Span::styled(" kcal", dim)],
    };

    // ── Macros (P │ C │ F) ──
    let macro_spans: Vec<Span> = vec![
        Span::styled(protein, fg),
        Span::styled(" P", dim),
        Span::styled(" │ ", dim),
        Span::styled(carbs, fg),
        Span::styled(" C", dim),
        Span::styled(" │ ", dim),
        Span::styled(fat, fg),
        Span::styled(" F", dim),
    ];

    // ── Weight ──
    // Always show the date the weight was logged — "(Today)" when the
    // entry was created on the real calendar today, otherwise the short
    // date. If no weight has been logged on or before the viewed day,
    // fall back to a placeholder. Editing starts from the buffer state
    // owned by the click/key handlers so we never pre-fill a carried
    // value into the input box.
    let weight_entry = app.drawn(app.db.last_weight(app.selected_date));
    let weight_today_value = app.drawn(app.db.weight_on(app.selected_date));
    let weight_unit = if app.weight_unit_kg { "kg" } else { "lbs" };
    let weight_active = app.input_mode == InputMode::WeightInput;
    let today = chrono::Local::now().date_naive();
    let to_display = |w: f64| {
        if app.weight_unit_kg {
            w
        } else {
            w * 2.20462
        }
    };

    let weight_spans = if weight_active {
        if let Some(w) = weight_today_value {
            vec![Span::styled(
                format!(" ⚖ {:.1}{} ", to_display(w), weight_unit),
                field_active,
            )]
        } else {
            vec![Span::styled(" ⚖ ···· ", field_active)]
        }
    } else if let Some((entry_date, w, written_on)) = weight_entry {
        // "(Today)" only fires when all three align — the weight is
        // logged for today, the row was written today, and the user is
        // viewing today. On future/past days, or when the number is
        // carried forward from another day, show the applies-to date so
        // the user can tell how stale the value is.
        let is_today_label =
            app.selected_date == today && entry_date == today && written_on == today;
        let date_label = if is_today_label {
            "Today".to_string()
        } else {
            app.short_date(entry_date)
        };
        vec![
            Span::styled("⚖ ", dim),
            Span::styled(format!("{:.1}{}", to_display(w), weight_unit), fg),
            Span::styled(format!(" ({})", date_label), dim),
        ]
    } else {
        vec![Span::styled("⚖ ", dim), Span::styled("····", dim)]
    };

    // ── Body fat ──
    // Same carry-forward + "(Today)" rules as weight so the two fields
    // read consistently. BF is always a percentage so there's no unit
    // toggle to mirror.
    let body_fat_entry = app.drawn(app.db.last_body_fat(app.selected_date));
    let body_fat_today_value = app.drawn(app.db.body_fat_on(app.selected_date));
    let body_fat_active = app.input_mode == InputMode::BodyFatInput;

    let body_fat_spans = if body_fat_active {
        if let Some(v) = body_fat_today_value {
            vec![Span::styled(format!(" BF {:.1}% ", v), field_active)]
        } else {
            vec![Span::styled(" BF ···% ", field_active)]
        }
    } else if let Some((entry_date, v, written_on)) = body_fat_entry {
        let is_today_label =
            app.selected_date == today && entry_date == today && written_on == today;
        let date_label = if is_today_label {
            "Today".to_string()
        } else {
            app.short_date(entry_date)
        };
        vec![
            Span::styled("BF ", dim),
            Span::styled(format!("{:.1}%", v), fg),
            Span::styled(format!(" ({})", date_label), dim),
        ]
    } else {
        vec![Span::styled("BF ", dim), Span::styled("···%", dim)]
    };

    // ── Sleep ──
    let sleep = app.drawn(app.db.sleep_on(app.selected_date));
    let sleep_active = app.input_mode == InputMode::SleepInput;

    let sleep_spans = if let Some(h) = sleep {
        let value = format!("{:.1}h", h);
        if sleep_active {
            vec![Span::styled(format!(" 😴 {} ", value), field_active)]
        } else {
            vec![Span::styled("😴 ", dim), Span::styled(value, fg)]
        }
    } else if sleep_active {
        vec![Span::styled(" 😴 ···h ", field_active)]
    } else {
        vec![Span::styled("😴 ", dim), Span::styled("···h", dim)]
    };

    // ── Assemble ──
    // Left content: sep │ cals │ remaining │ macros │ weight │ bodyfat │ sleep
    let mut left_spans = vec![sep.clone()];
    left_spans.extend(cal_spans);
    left_spans.push(sep.clone());
    left_spans.extend(macro_spans);
    left_spans.push(sep.clone());
    left_spans.extend(weight_spans);
    left_spans.push(sep.clone());
    left_spans.extend(body_fat_spans);
    left_spans.push(sep.clone());
    left_spans.extend(sleep_spans);
    left_spans.push(sep.clone());

    // Calculate how much space the left content takes, then pad to
    // push ⋯ to the right edge.
    let left_w: usize = left_spans
        .iter()
        .map(|s| unicode_width::UnicodeWidthStr::width(s.content.as_ref()))
        .sum();
    let bar_w = area.width as usize;
    let pad = bar_w.saturating_sub(left_w + 2); // 2 for " ⋯"
    left_spans.push(Span::styled(format!("{: >width$}⋯", "", width = pad), dim));

    let header = Paragraph::new(Line::from(left_spans)).block(
        Block::default()
            .borders(Borders::BOTTOM)
            .border_style(Style::default().fg(app.theme.border)),
    );

    f.render_widget(header, area);
}

/// Render directly from diary_rows — this is the source of truth for visual order.
fn render_rows(f: &mut Frame, app: &App, area: Rect) {
    let meal_colors = [
        app.theme.meal_breakfast,
        app.theme.meal_lunch,
        app.theme.meal_dinner,
        app.theme.meal_snacks,
    ];

    let meal_color = |name: &str| -> ratatui::style::Color {
        if let Some(idx) = app.meals.iter().position(|m| m == name) {
            meal_colors[idx % meal_colors.len()]
        } else {
            app.theme.fg_dim
        }
    };

    let width = area.width as usize;

    // Adaptive column widths for food entries. On wide terminals we show
    // full serving + kcal + 3 macros. On narrow terminals we progressively
    // shrink or hide the macro columns.
    let (serving_w, kcal_w, macro_w) = if width >= 90 {
        (14, 9, 6) // full
    } else if width >= 70 {
        (10, 8, 5) // compact
    } else {
        (8, 7, 0) // narrow: hide macros entirely
    };
    // Each column needs at least 1 space of separation from its
    // neighbour. With wide kcal counts or unit strings that exactly
    // fill the cell ("28 g" in a 4-wide serving) the right-aligned
    // formats end up touching ("28 g107 kcal"). Reserve one explicit
    // space between every cell pair on the right side.
    let separators = if macro_w > 0 { 4 } else { 1 };
    let right_total = serving_w + kcal_w + macro_w * 3 + separators;
    let name_max = width.saturating_sub(2).saturating_sub(right_total).max(10);

    // Compute meal calorie subtotals
    let mut meal_cals = std::collections::HashMap::new();
    for entry in &app.diary_entries {
        let (sum, reported, total) = meal_cals.entry(entry.meal.as_str()).or_insert((0.0, 0, 0));
        *total += 1;
        if let Some(value) = entry.calories {
            *sum += value;
            *reported += 1;
        }
    }

    let mut lines: Vec<Line> = Vec::new();

    for (i, row) in app.diary_rows.iter().enumerate() {
        // WeightEntry is rendered in the header, not in the rows
        if matches!(row, DiaryRow::WeightEntry) {
            continue;
        }
        let is_cursor = i == app.diary_cursor;
        let is_in_selection = app.is_selected(i);

        match row {
            DiaryRow::NoteEntry => {
                let read = app.db.note_on(app.selected_date);
                let unread = read.is_err().then(|| "—".to_string());
                let note = app.drawn(read).or(unread);
                let cursor = if is_cursor { "▸ " } else { "  " };
                let (icon, text) = if let Some(ref n) = note {
                    ("📝 ", n.as_str())
                } else {
                    ("📝 ", "Add note...")
                };
                let style = if is_cursor {
                    if note.is_some() {
                        Style::default()
                            .fg(app.theme.fg)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                            .fg(app.theme.fg_dim)
                            .add_modifier(Modifier::BOLD)
                    }
                } else if note.is_some() {
                    Style::default().fg(app.theme.fg)
                } else {
                    Style::default().fg(app.theme.fg_dim)
                };
                lines.push(Line::from(vec![
                    Span::styled(cursor, style),
                    Span::styled(icon, style),
                    Span::styled(truncate_str(text, width.saturating_sub(6)), style),
                ]));
            }
            DiaryRow::MealHeader { meal_name } => {
                // Blank line before each meal header (except the first)
                if !lines.is_empty() {
                    lines.push(Line::from(""));
                }

                let color = meal_color(meal_name);
                let cal_str = match meal_cals.get(meal_name.as_str()) {
                    Some(&(sum, reported, total)) => {
                        format!(" ({} kcal) ", subtotal(sum, reported, total))
                    }
                    None => " ".to_string(),
                };

                let is_being_moved = app.input_mode == InputMode::Moving
                    && matches!(&app.moving_item, Some(MovingItem::Meal { meal_name: n }) if n == meal_name);

                let is_copied_meal = app.clipboard_source_date == Some(app.selected_date)
                    && app.clipboard_source_meal.as_deref() == Some(meal_name.as_str());

                let label = format!(" {}{}", meal_name, cal_str);
                let fill_len = width.saturating_sub(label.width());
                let fill: String = "─".repeat(fill_len);

                let style = if is_being_moved {
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD)
                } else if is_copied_meal {
                    Style::default()
                        .fg(app.theme.highlight)
                        .add_modifier(Modifier::BOLD)
                } else if is_in_selection {
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD)
                } else if is_cursor {
                    Style::default().fg(color).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(color)
                };

                let border_color = if is_being_moved {
                    app.theme.accent
                } else if is_copied_meal {
                    app.theme.highlight
                } else if is_in_selection {
                    app.theme.accent
                } else if is_cursor {
                    color
                } else {
                    app.theme.border
                };

                lines.push(Line::from(vec![
                    Span::styled(label, style),
                    Span::styled(fill, Style::default().fg(border_color)),
                ]));
            }
            DiaryRow::FoodEntry { entry_idx } => {
                let entry = &app.diary_entries[*entry_idx];
                let color = meal_color(&entry.meal);

                let is_being_moved = app.input_mode == InputMode::Moving
                    && matches!(&app.moving_item, Some(MovingItem::Entry { entry_id, .. }) if *entry_id == entry.id);

                let is_copied = app.clipboard_source_date == Some(app.selected_date)
                    && app.clipboard_source_ids.contains(&entry.id);

                let cursor = if is_being_moved {
                    "≡ "
                } else if is_copied {
                    "⧫ "
                } else if is_in_selection {
                    "▪ "
                } else if is_cursor {
                    "▸ "
                } else {
                    "  "
                };

                let serving_label = format_serving_label(
                    entry.serving_qty,
                    entry.serving_unit.as_deref(),
                    entry.gram_weight,
                );
                let name = truncate_str(&entry.food_name, name_max);
                let serving_str = truncate_str(&serving_label, serving_w - 2);

                let copied_style = Style::default().fg(app.theme.highlight);
                let selected_style = Style::default().fg(app.theme.accent);

                let style = if is_being_moved {
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD)
                } else if is_copied {
                    copied_style
                } else if is_in_selection {
                    selected_style.add_modifier(Modifier::BOLD)
                } else if is_cursor {
                    Style::default()
                        .fg(app.theme.fg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(app.theme.fg)
                };

                let dim = if is_being_moved {
                    Style::default().fg(app.theme.accent)
                } else if is_copied {
                    copied_style
                } else if is_in_selection {
                    selected_style
                } else {
                    Style::default().fg(app.theme.fg_dim)
                };

                let kcal_style = if is_being_moved {
                    Style::default().fg(app.theme.accent)
                } else if is_copied {
                    copied_style
                } else if is_in_selection {
                    selected_style
                } else {
                    Style::default().fg(color)
                };

                let mut spans = vec![
                    Span::styled(cursor, style),
                    Span::styled(format!("{:<width$}", name, width = name_max), style),
                    Span::styled(format!("{:>width$}", serving_str, width = serving_w), dim),
                    Span::raw(" "),
                    Span::styled(
                        format!(
                            "{:>width$}",
                            format!("{} kcal", display_value(entry.calories, 0)),
                            width = kcal_w
                        ),
                        kcal_style,
                    ),
                ];
                if macro_w > 0 {
                    spans.push(Span::raw(" "));
                    spans.push(Span::styled(
                        format!(
                            "{:>width$}",
                            format!("{}P", display_value(entry.protein, 0)),
                            width = macro_w
                        ),
                        dim,
                    ));
                    spans.push(Span::raw(" "));
                    spans.push(Span::styled(
                        format!(
                            "{:>width$}",
                            format!("{}C", display_value(entry.carbs, 0)),
                            width = macro_w
                        ),
                        dim,
                    ));
                    spans.push(Span::raw(" "));
                    spans.push(Span::styled(
                        format!(
                            "{:>width$}",
                            format!("{}F", display_value(entry.fat, 0)),
                            width = macro_w
                        ),
                        dim,
                    ));
                }
                lines.push(Line::from(spans));
            }
            DiaryRow::AddFood { meal_name } => {
                let color = meal_color(meal_name);
                let cursor = if is_cursor { "▸ " } else { "  " };
                let style = if is_cursor {
                    Style::default().fg(color)
                } else {
                    Style::default().fg(app.theme.fg_dim)
                };
                lines.push(Line::from(vec![
                    Span::styled(cursor, style),
                    Span::styled("+ Add food...", style),
                ]));
            }
            DiaryRow::AddMeal => {
                // Blank line before add meal
                lines.push(Line::from(""));
                let cursor = if is_cursor { "▸ " } else { "  " };
                let style = if is_cursor {
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(app.theme.fg_dim)
                };
                lines.push(Line::from(vec![
                    Span::styled(cursor, style),
                    Span::styled("+ Add meal...", style),
                ]));
            }
            DiaryRow::ActivityHeader => {
                if !lines.is_empty() {
                    lines.push(Line::from(""));
                }
                let activity_total = app.daily_included_activity_kcal as f64;
                let tef = app.daily_tef_kcal();
                let total_int = (activity_total + tef).round() as i64;
                let label = if total_int != 0 {
                    format!(" ACTIVITY (+{} kcal) ", total_int)
                } else {
                    " ACTIVITY ".to_string()
                };
                let fill_len = width.saturating_sub(label.width());
                let fill: String = "─".repeat(fill_len);
                let style = if is_cursor {
                    Style::default()
                        .fg(app.theme.good)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(app.theme.good)
                };
                let border_style = Style::default().fg(app.theme.border);
                lines.push(Line::from(vec![
                    Span::styled(label, style),
                    Span::styled(fill, border_style),
                ]));
            }
            DiaryRow::ActivityRow { entry_idx } => {
                let act = match app.daily_activities.get(*entry_idx) {
                    Some(a) => a,
                    None => continue,
                };
                let cursor = if is_cursor { "▸ " } else { "  " };
                let mark = if act.included { "✓" } else { "✗" };
                let mark_style = if act.included {
                    Style::default().fg(app.theme.good)
                } else {
                    Style::default().fg(app.theme.fg_dim)
                };
                let name_style = if !act.included {
                    Style::default().fg(app.theme.fg_dim)
                } else if is_cursor {
                    Style::default()
                        .fg(app.theme.fg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(app.theme.fg)
                };
                let kcal_style = if act.included {
                    Style::default()
                        .fg(app.theme.good)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(app.theme.fg_dim)
                };
                let kcal_str = format!("-{} kcal", act.kcal);
                let display_name = match act.duration_minutes {
                    Some(d) => format!("{} ({} min)", act.name, d),
                    None => act.name.clone(),
                };
                lines.push(Line::from(vec![
                    Span::styled(cursor, name_style),
                    Span::styled(format!("{} ", mark), mark_style),
                    Span::styled(
                        format!(
                            "{:<width$}",
                            display_name,
                            width = name_max.saturating_sub(2)
                        ),
                        name_style,
                    ),
                    Span::styled(format!("{:>width$}", kcal_str, width = kcal_w), kcal_style),
                ]));
            }
            DiaryRow::AddActivity => {
                let cursor = if is_cursor { "▸ " } else { "  " };
                let style = if is_cursor {
                    Style::default().fg(app.theme.good)
                } else {
                    Style::default().fg(app.theme.fg_dim)
                };
                lines.push(Line::from(vec![
                    Span::styled(cursor, style),
                    Span::styled("+ Add activity...", style),
                ]));
                // Synthetic TEF row, rendered last in the activities section.
                // Not navigable; explicitly read-only.
                let tef = app.daily_tef_kcal();
                if tef >= 0.5 {
                    let dim = Style::default().fg(app.theme.fg_dim);
                    let good = Style::default()
                        .fg(app.theme.good)
                        .add_modifier(Modifier::BOLD);
                    let kcal_str = format!("-{:.0} kcal", tef);
                    let label = "Thermic Effect of Food";
                    lines.push(Line::from(vec![
                        Span::styled("  ⚙ ", dim),
                        Span::styled(
                            format!("{:<width$}", label, width = name_max.saturating_sub(2)),
                            dim,
                        ),
                        Span::styled(format!("{:>width$}", kcal_str, width = kcal_w), good),
                    ]));
                }
            }
            DiaryRow::WeightEntry => {} // skipped (filtered above)
        }
    }

    // Scroll
    let visible_lines: Vec<Line> = lines.into_iter().skip(app.diary_scroll).collect();
    let paragraph = Paragraph::new(visible_lines);
    f.render_widget(paragraph, area);
}

/// Given a y coordinate on screen, map it to a diary_row index.
pub fn screen_y_to_diary_row(app: &App, y: u16, term_h: u16) -> Option<usize> {
    let tab_height = 3u16;
    let content_start = tab_height + DATE_HEADER_HEIGHT;
    // Exclude water bar (3 rows) and status bar (1 row)
    let content_end = term_h.saturating_sub(4);

    if y < content_start || y >= content_end {
        return None;
    }

    let row_in_view = (y - content_start) as usize;
    let rendered_idx = row_in_view + app.diary_scroll;

    // Build a complete mapping of rendered line index → diary_rows index.
    // Must mirror exactly what render_rows() produces, including blank lines.
    let mut rendered_to_diary: Vec<usize> = Vec::new();
    let mut has_lines = false;

    for (i, row) in app.diary_rows.iter().enumerate() {
        if matches!(row, DiaryRow::WeightEntry) {
            continue;
        }

        match row {
            DiaryRow::MealHeader { .. } => {
                if has_lines {
                    rendered_to_diary.push(i); // blank line before header → maps to header
                }
                rendered_to_diary.push(i); // the header itself
            }
            DiaryRow::ActivityHeader => {
                if has_lines {
                    rendered_to_diary.push(i);
                }
                rendered_to_diary.push(i);
            }
            DiaryRow::AddMeal => {
                rendered_to_diary.push(i); // blank line before AddMeal → maps to AddMeal
                rendered_to_diary.push(i); // the AddMeal row itself
            }
            DiaryRow::FoodEntry { .. }
            | DiaryRow::AddFood { .. }
            | DiaryRow::NoteEntry
            | DiaryRow::ActivityRow { .. }
            | DiaryRow::AddActivity => {
                rendered_to_diary.push(i);
            }
            DiaryRow::WeightEntry => {} // already filtered above
        }

        has_lines = true;
    }

    rendered_to_diary.get(rendered_idx).copied()
}

/// Build the right-column "serving" label shown on a diary entry.
///
/// Cases:
/// - `serving_unit = None` → fall back to `"{gram_weight}g"`, whole grams
///   or the fraction under one gram (see [`format_grams`]).
/// - `serving_unit = Some("g" | "kg" | "")` → same fallback. A bare
///   unit string with no quantity used to render as just `"g"`,
///   which was the bug the user spotted in screenshots 1 and 2.
/// - `serving_unit = Some("1g")` on a row under a gram → the weight, as
///   above. Older builds rounded the label they stored, so a 0.6 g row
///   can say `1g`.
/// - `serving_unit = Some("4 oz")` (starts with a number) → the unit, with
///   how many of them: `"2x 4 oz"`. A number of grams that is the whole
///   weight already, or a name an older build put the count in, stands as
///   it is.
/// - `serving_unit = Some("tsp" | "cup" | …)` → render as
///   `"{serving_qty} {unit}"`, e.g. `"1 tsp"` or `"2.5 cups"`.
pub fn format_serving_label(
    serving_qty: f64,
    serving_unit: Option<&str>,
    gram_weight: f64,
) -> String {
    let trimmed = serving_unit.map(str::trim).unwrap_or("");
    let is_raw_weight = trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("g")
        || trimmed.eq_ignore_ascii_case("kg");
    let grams = plain_grams(trimmed);
    let rounded_label = gram_weight > 0.0 && gram_weight < 1.0 && grams.is_some();
    if is_raw_weight || rounded_label {
        return format!("{}g", format_grams(gram_weight));
    }
    let starts_with_digit = trimmed.chars().next().is_some_and(|c| c.is_ascii_digit());
    if starts_with_digit {
        let counted = crate::food::portion_name(trimmed) != trimmed;
        let total = grams.is_some_and(|g| (g * serving_qty - gram_weight).abs() > 0.5);
        if serving_qty != 1.0 && !counted && !total {
            return format!("{}x {}", format_qty(serving_qty), trimmed);
        }
        return trimmed.to_string();
    }
    format!("{} {}", format_qty(serving_qty), trimmed)
}

/// The grams in `"1g"` or `"28 g"`, a number of grams and nothing else.
fn plain_grams(label: &str) -> Option<f64> {
    label.strip_suffix('g')?.trim_end().parse().ok()
}

/// Format a serving quantity for display. Whole numbers come out
/// without a decimal (`1` not `1.0`); fractional values keep one
/// decimal place but drop the trailing zero (`1.5` not `1.50`).
fn format_qty(q: f64) -> String {
    if (q - q.round()).abs() < 1e-9 {
        format!("{:.0}", q)
    } else if q < 0.01 {
        format_grams(q)
    } else {
        let s = format!("{:.2}", q);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── format_serving_label ─────────────────────────────────────────
    //
    // Regression coverage for the "rows showed just `g` with no
    // number" + "first-line custom serving rendered verbatim" bugs
    // the user spotted in May 2026.

    #[test]
    fn raw_grams_falls_back_to_gram_weight() {
        // serving_unit = "g" used to render as the bare letter "g"
        // because the renderer used the unit string standalone. Now
        // a bare weight unit drops back to "{gram_weight}g".
        assert_eq!(format_serving_label(100.0, Some("g"), 100.0), "100g");
        assert_eq!(format_serving_label(25.0, Some("g"), 25.0), "25g");
        assert_eq!(format_serving_label(0.0, Some("kg"), 1500.0), "1500g");
    }

    #[test]
    fn missing_or_blank_unit_falls_back_to_gram_weight() {
        assert_eq!(format_serving_label(0.0, None, 42.0), "42g");
        assert_eq!(format_serving_label(0.0, Some(""), 42.0), "42g");
        assert_eq!(format_serving_label(0.0, Some("   "), 42.0), "42g");
    }

    #[test]
    fn a_row_under_a_gram_shows_the_fraction() {
        assert_eq!(format_serving_label(0.006, Some("g"), 0.6), "0.6g");
        assert_eq!(format_serving_label(0.0, None, 0.4), "0.4g");
        assert_eq!(format_serving_label(0.0, Some(""), 0.05), "0.05g");
    }

    #[test]
    fn a_label_rounded_by_an_older_build_gives_way_to_the_weight() {
        assert_eq!(format_serving_label(0.006, Some("1g"), 0.6), "0.6g");
        assert_eq!(format_serving_label(0.004, Some("0g"), 0.4), "0.4g");
    }

    #[test]
    fn a_grams_label_stands_on_a_row_of_a_gram_or_more() {
        assert_eq!(format_serving_label(4.5, Some("450g"), 450.0), "450g");
        assert_eq!(format_serving_label(1.0, Some("28 g"), 28.0), "28 g");
    }

    #[test]
    fn a_named_portion_under_a_gram_keeps_its_name() {
        assert_eq!(
            format_serving_label(1.0, Some("1 softgel"), 0.6),
            "1 softgel"
        );
    }

    #[test]
    fn named_portion_combines_qty_and_unit() {
        // Named portions (tsp, cup, slice…) should render as
        // "{qty} {unit}" so the user sees the actual amount.
        assert_eq!(format_serving_label(1.0, Some("tsp"), 4.5), "1 tsp");
        assert_eq!(format_serving_label(2.0, Some("cup"), 240.0), "2 cup");
        assert_eq!(format_serving_label(3.0, Some("slice"), 90.0), "3 slice");
    }

    #[test]
    fn fractional_qty_drops_trailing_zero() {
        // 1.5 not 1.50, 0.5 not 0.50 — terminal columns are tight.
        assert_eq!(format_serving_label(1.5, Some("tsp"), 7.5), "1.5 tsp");
        assert_eq!(format_serving_label(0.5, Some("cup"), 60.0), "0.5 cup");
        // Whole numbers stay integer-formatted.
        assert_eq!(format_serving_label(2.0, Some("tsp"), 9.0), "2 tsp");
    }

    #[test]
    fn unit_already_containing_quantity_renders_verbatim() {
        // Custom-portion picks sometimes encode the qty inside the
        // unit (e.g. "28 g" or "1/2 cup"). Don't double-print.
        assert_eq!(format_serving_label(1.0, Some("28 g"), 28.0), "28 g");
        assert_eq!(format_serving_label(1.0, Some("3 oz"), 85.0), "3 oz",);
    }

    #[test]
    fn a_count_of_a_portion_with_a_number_is_always_shown() {
        for (qty, unit, grams, wanted) in [
            (2.0, "4 oz", 226.0, "2x 4 oz"),
            (0.5, "0.5 cup", 56.5, "0.5x 0.5 cup"),
            (2.0, "45 g", 90.0, "2x 45 g"),
            (0.003, "1 serving", 0.3, "0.003x 1 serving"),
            (3.0, "1 slice (4\" x 1\")", 90.0, "3x 1 slice (4\" x 1\")"),
            // An older version put the count in the name.
            (2.0, "2x cup", 452.0, "2x cup"),
        ] {
            assert_eq!(format_serving_label(qty, Some(unit), grams), wanted);
        }
    }

    #[test]
    fn unit_whitespace_is_trimmed() {
        assert_eq!(format_serving_label(1.0, Some("  tsp  "), 4.5), "1 tsp");
    }
}
