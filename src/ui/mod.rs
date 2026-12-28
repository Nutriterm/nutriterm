// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
pub(crate) mod create_food;
pub mod dashboard;
mod details;
pub mod diary;
pub(crate) mod first_run;
pub mod help;
mod legal;
mod notice;
pub(crate) mod options;
pub(crate) mod popup;
pub mod profile;
pub(crate) mod quick_log;
mod serving;
mod sync_panel;
mod targets;
pub(crate) mod trends;
mod updates;

use crossterm::event::KeyCode;
use popup::Hit;
use ratatui::layout::{Constraint, Direction, Layout, Margin, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Tabs};
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use crate::app::online::{Answer, Row};
use crate::app::{
    App, FlashTarget, HoverDescription, HoverNutrient, InputMode, PendingDelete, View,
};
use crate::numbers;

/// Format a large number with comma separators: 13324 → "13,324".
pub(crate) fn format_count(n: i64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Minimum terminal dimensions below which the UI degrades too much
/// to be usable. We show a message instead of a broken layout.
pub(crate) const MIN_COLS: u16 = 60;
pub(crate) const MIN_ROWS: u16 = 16;
/// Below this width, the diary nutrient sidebar is hidden to give the
/// diary entries more room.
const SIDEBAR_COLLAPSE_W: u16 = 100;

/// The diary, and the nutrient sidebar beside it on a wide terminal.
fn diary_columns(area: Rect) -> std::rc::Rc<[Rect]> {
    let widths: &[u16] = if area.width < SIDEBAR_COLLAPSE_W {
        &[100]
    } else {
        &[65, 35]
    };
    Layout::horizontal(Constraint::from_percentages(widths.iter().copied())).split(area)
}

/// Where the nutrient sidebar starts, which is past the edge of a narrow
/// terminal.
pub(crate) fn sidebar_start(term_w: u16) -> u16 {
    diary_columns(Rect::new(0, 0, term_w, 1))[0].width
}

// Clear also resets a popup's colors, so restore the same canvas underneath it.
fn clear(f: &mut Frame, app: &App, area: Rect) {
    app.popup.borrow_mut().cover(area);
    // A diary icon can straddle the left edge. Its second cell would hide the border.
    if let Some(x) = area.x.checked_sub(1) {
        for y in area.top()..area.bottom() {
            let cell = f.buffer_mut().cell_mut((x, y));
            if let Some(cell) = cell.filter(|cell| cell.symbol().width() > 1) {
                cell.reset();
                cell.set_style(app.theme.base());
            }
        }
    }
    f.render_widget(Clear, area);
    f.buffer_mut().set_style(area, app.theme.base());
}

/// One line of `area`, empty below its end.
fn line_at(area: Rect, line: usize) -> Rect {
    let y = area.y.saturating_add(line as u16);
    Rect::new(area.x, y, area.width, 1).intersection(area)
}

/// Draws the lines of a popup, the last of which names its keys.
fn render_with_keys(f: &mut Frame, app: &App, area: Rect, lines: Vec<Line>) {
    if let Some((keys, above)) = lines.split_last() {
        popup::hints(app, line_at(area, above.len()), keys);
    }
    f.render_widget(Paragraph::new(lines), area);
}

/// Draws the rows of a list. A click on one is for the row it stands for.
fn render_rows(f: &mut Frame, app: &App, area: Rect, first: usize, lines: Vec<Line>) {
    let mut drawn = app.popup.borrow_mut();
    for line in 0..lines.len() {
        drawn.add(line_at(area, line), Hit::Row(first + line));
    }
    f.render_widget(Paragraph::new(lines), area);
}

pub fn render(f: &mut Frame, app: &App) {
    let size = f.area();
    f.buffer_mut().set_style(size, app.theme.base());
    app.begin_frame();

    // Guard: if terminal is too small, show a resize message instead
    // of rendering a broken layout.
    if size.width < MIN_COLS || size.height < MIN_ROWS {
        app.profile_panel.set(None);
        let msg = format!(
            "Terminal too small ({}×{}). Need at least {}×{}.",
            size.width, size.height, MIN_COLS, MIN_ROWS,
        );
        let y = size.height / 2;
        let x = size.width.saturating_sub(msg.len() as u16) / 2;
        let area = Rect::new(x, y, msg.len() as u16, 1);
        f.render_widget(
            Paragraph::new(Span::styled(msg, Style::default().fg(app.theme.warning))),
            area,
        );
        return;
    }

    let constraints = vec![
        Constraint::Length(3), // tab bar
        Constraint::Min(1),    // content
        Constraint::Length(1), // status bar
    ];
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(size);

    let (tabs_idx, content_idx, status_idx) = (0, 1, 2);

    render_tabs(f, app, chunks[tabs_idx]);

    match app.view {
        View::Diary => {
            // The summary bar (calories, macros, weight, sleep, ⋯) spans
            // the full terminal width, sitting above the diary/sidebar
            // split. Below it, the left column holds the meals + water
            // bar and the right column holds the nutrient sidebar.
            let summary_split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(diary::DATE_HEADER_HEIGHT),
                    Constraint::Min(1),
                ])
                .split(chunks[content_idx]);

            diary::render_summary(f, app, summary_split[0]);

            let show_sidebar = size.width >= SIDEBAR_COLLAPSE_W;
            let cols = diary_columns(summary_split[1]);

            // Diary column: split vertically to fit water bar at bottom.
            // When the water tracker is hidden, the diary area takes the
            // whole column.
            let water_h = if app.show_water_tracker { 3 } else { 0 };
            let diary_rows = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Min(1),          // diary entries
                    Constraint::Length(water_h), // water bar (blank + bar + blank)
                ])
                .split(cols[0]);

            diary::render(f, app, diary_rows[0]);
            if app.show_water_tracker {
                render_water_bar(f, app, diary_rows[1]);
            }

            if show_sidebar {
                render_nutrient_sidebar(f, app, cols[1]);
            }
        }
        View::Dashboard => dashboard::render(f, app, chunks[content_idx]),
        View::Trends => trends::render(f, app, chunks[content_idx]),
        View::Profile => profile::render(f, app, chunks[content_idx]),
    }

    if popup::framed(app.input_mode) {
        // Keep the diary visible for context, with only the dialog's shortcuts active.
        let behind = Rect::new(0, 0, size.width, chunks[status_idx].y);
        f.buffer_mut()
            .set_style(behind, Style::new().add_modifier(Modifier::DIM));
    }
    if app.input_mode.first_run() {
        first_run::render(f, app, size);
        return;
    }

    render_status_bar(f, app, chunks[status_idx]);

    if app.input_mode == InputMode::Legal {
        legal::render(f, app, size);
    }
    if app.input_mode == InputMode::Details {
        details::render(f, app, size);
    }

    if app.show_help {
        help::render(f, app, size);
    }

    if app.input_mode == InputMode::Search {
        render_search_overlay(f, app, size);
    }

    if app.input_mode == InputMode::Repeat {
        quick_log::render_repeat(f, app, size);
    }

    if app.input_mode == InputMode::QuickCalories {
        quick_log::render_quick_calories(f, app, size);
    }

    if app.input_mode == InputMode::ConfirmServing {
        serving::render(f, app, size);
    }

    if app.input_mode == InputMode::WeightInput {
        render_weight_overlay(f, app, size);
    }

    if app.input_mode == InputMode::BodyFatInput {
        render_body_fat_overlay(f, app, size);
    }

    if app.input_mode == InputMode::SleepInput {
        render_sleep_overlay(f, app, size);
    }

    if app.input_mode == InputMode::NoteInput {
        render_note_overlay(f, app, size);
    }

    if app.input_mode == InputMode::ActivityInput {
        render_activity_overlay(f, app, size);
    }

    if app.input_mode == InputMode::ActivityCatalogSearch {
        render_activity_catalog_overlay(f, app, size);
    }

    if app.input_mode == InputMode::RenameMeal {
        render_rename_meal(f, app, size);
    }

    if app.input_mode == InputMode::AddMealInput {
        render_add_meal(f, app, size);
    }

    if app.input_mode == InputMode::CalendarPicker {
        render_calendar(f, app, size);
    }

    if app.input_mode == InputMode::DayActions {
        render_day_actions(f, app, size);
    }

    create_food::render(f, app, size);

    if app.input_mode == InputMode::CalendarMonthPicker {
        render_calendar_month_picker(f, app, size);
    }

    if app.input_mode == InputMode::CalendarYearPicker {
        render_calendar_year_picker(f, app, size);
    }

    if app.input_mode == InputMode::ConfirmClearDay {
        render_confirm_clear_day(f, app, size);
    }

    if app.input_mode == InputMode::SaveDayTemplate {
        render_save_day_template(f, app, size);
    }

    if app.input_mode == InputMode::ApplyDayTemplate
        || app.input_mode == InputMode::ConfirmReplaceWithTemplate
        || app.input_mode == InputMode::ConfirmDeleteEntry
            && matches!(app.pending_delete, Some(PendingDelete::Template { .. }))
    {
        render_day_template_picker(f, app, size);
    }

    // Drawn over the picker so the list stays visible behind it.
    if app.input_mode == InputMode::ConfirmReplaceWithTemplate {
        render_confirm_replace_with_template(f, app, size);
    }

    if app.input_mode == InputMode::ConfirmClonePreviousDay {
        render_confirm_clone_previous_day(f, app, size);
    }

    if app.input_mode == InputMode::ConfirmCloneDayToToday {
        render_confirm_clone_day_to_today(f, app, size);
    }

    if app.input_mode == InputMode::ConfirmDeleteMeal {
        render_confirm_delete_meal(f, app, size);
    }

    if app.input_mode == InputMode::ConfirmDeleteEntry {
        render_confirm_delete_entry(f, app, size);
    }

    if app.input_mode == InputMode::Options {
        options::render(f, app, size);
    }
    if app.input_mode == InputMode::Updates {
        updates::render(f, app, size);
    }
    if app.input_mode == InputMode::Sync {
        sync_panel::render(f, app, size);
    }

    if app.input_mode == InputMode::NutrientTargets
        || app.input_mode == InputMode::NutrientTargetEdit
    {
        targets::render(f, app, size);
    }

    // Nutrient hover tooltip (food breakdown)
    if app.show_breakdown_tooltips
        && (app.view == View::Diary || app.view == View::Dashboard)
        && app.input_mode == InputMode::Normal
    {
        if let Some(ref hover) = app.hover_nutrient {
            render_nutrient_tooltip(f, app, hover, size);
        }
    }

    // Nutrient description tooltip
    if app.show_description_tooltips && app.input_mode == InputMode::Normal {
        if let Some(ref hover) = app.hover_description {
            render_description_tooltip(f, app, hover, size);
        }
    }

    // BMI explanation tooltip (profile right panel)
    if app.show_other_tooltips && app.view == View::Profile && app.input_mode == InputMode::Normal {
        if let Some((x, y)) = app.hover_bmi {
            profile::render_bmi_tooltip(f, app, x, y, size);
        }
    }
}

fn render_tabs(f: &mut Frame, app: &App, area: Rect) {
    let titles: Vec<Line> = [View::Diary, View::Dashboard, View::Trends, View::Profile]
        .iter()
        .enumerate()
        .map(|(i, v)| {
            Line::from(vec![
                Span::styled(
                    format!("{}", i + 1),
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(" "),
                Span::raw(v.label()),
            ])
        })
        .collect();

    let selected = match app.view {
        View::Diary => 0,
        View::Dashboard => 1,
        View::Trends => 2,
        View::Profile => 3,
    };

    let food_count = app.food_count;
    let title_str = if food_count > 0 {
        format!(" nutriterm ({} foods) ", format_count(food_count))
    } else {
        " nutriterm ".to_string()
    };

    // The date title doubles as a calendar button.
    let show_date = matches!(app.view, View::Diary | View::Dashboard);
    let date_title = if show_date {
        Some(app.date_title(area.width))
    } else if app.view == View::Trends {
        let selected =
            chrono::Local::now().date_naive() - chrono::Duration::days(app.chart_day as i64);
        let mode = if app.chart_focus { "Focus" } else { "Traces" };
        Some(format!(
            " {mode} · {}d · {} ",
            app.chart_days(),
            app.short_date(selected)
        ))
    } else {
        None
    };

    let mut right_spans: Vec<Span> = Vec::new();
    if let Some(date_text) = date_title {
        right_spans.push(Span::styled(
            date_text,
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD),
        ));
    }

    let mut block = Block::default()
        .borders(Borders::BOTTOM)
        .border_style(Style::default().fg(app.theme.border))
        .title_top(Line::from(Span::styled(
            title_str,
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )));
    if !right_spans.is_empty() {
        block = block.title_top(Line::from(right_spans).right_aligned());
    }

    let tabs = Tabs::new(titles)
        .block(block)
        .select(selected)
        .highlight_style(
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        )
        .style(Style::default().fg(app.theme.fg_dim));

    f.render_widget(tabs, area);
}

pub const WATER_CUP_ML: i32 = 250;
pub const WATER_SAFE_MAX_ML: i32 = 5000;
pub const WATER_MAX_ML: i32 = numbers::WATER_DAY_ML.max as i32;

/// Fixed layout: " 💧 " = 4 chars, then BAR_WIDTH chars of slider, then label + buttons
fn render_water_bar(f: &mut Frame, app: &App, area: Rect) {
    // 3-row area: top blank + bar + bottom blank
    if area.height < 1 {
        return;
    }
    let bar_y = area.y + area.height / 2; // middle row
    let bar_area = Rect::new(area.x, bar_y, area.width, 1);

    let shown = app.water_shown();
    let water_ml = shown.unwrap_or_default();
    let target_ml = app.water_target_ml();
    let water_l = crate::food::display_value(shown.map(|ml| ml as f64 / 1000.0), 1);
    let target_l = target_ml as f64 / 1000.0;
    let over_safe = water_ml > WATER_SAFE_MAX_ML;
    let met = water_ml >= target_ml;
    let fill_color = if over_safe {
        app.theme.danger
    } else if met {
        app.theme.good
    } else {
        app.theme.accent
    };

    // Fixed layout with known positions:
    // " 💧 " (3 visible chars + emoji) | slider | " X.XL/X.XL " | " [-] [+] "
    let prefix = " 💧 "; // 4 cols (emoji is 2-wide)
    let suffix_label = format!(" {water_l}L/{target_l:.1}L ");
    let suffix_btns = " [-] [+] ";
    let suffix_len = suffix_label.len() + suffix_btns.len();

    let slider_w = (bar_area.width as usize)
        .saturating_sub(4) // prefix
        .saturating_sub(suffix_len)
        .max(5);

    let fill_ratio = (water_ml as f64 / target_ml.max(1) as f64).min(1.0);
    let filled = (fill_ratio * slider_w as f64).round() as usize;
    let empty = slider_w.saturating_sub(filled);

    let btn_style = Style::default()
        .fg(app.theme.accent)
        .add_modifier(Modifier::BOLD);
    let label_style = Style::default().fg(if met {
        app.theme.good
    } else {
        app.theme.fg_dim
    });

    let flash_style = app.theme.selected().add_modifier(Modifier::BOLD);
    let minus_flash = app.is_flashing(FlashTarget::WaterMinus);
    let plus_flash = app.is_flashing(FlashTarget::WaterPlus);

    let spans = vec![
        Span::styled(prefix, Style::default().fg(fill_color)),
        Span::styled("█".repeat(filled), Style::default().fg(fill_color)),
        Span::styled("░".repeat(empty), Style::default().fg(app.theme.border)),
        Span::styled(suffix_label, label_style),
        Span::raw(" "),
        Span::styled("[-]", if minus_flash { flash_style } else { btn_style }),
        Span::raw(" "),
        Span::styled("[+]", if plus_flash { flash_style } else { btn_style }),
        Span::raw(" "),
    ];

    f.render_widget(Paragraph::new(Line::from(spans)), bar_area);
}

/// Get the screen y of the water bar's interactive row.
pub fn water_bar_y(term_h: u16) -> u16 {
    // Layout: tab(3) + content + status(1)
    // Content splits: diary column has diary_entries + water_bar(3 rows)
    // Water bar area is the last 3 rows of the diary column (before status bar)
    // The middle row of those 3 is the interactive bar
    // Status bar is at term_h - 1
    // Water area: term_h - 4 to term_h - 2
    // Middle (bar): term_h - 3
    term_h.saturating_sub(3)
}

/// Compute water bar layout positions relative to the diary column.
/// Returns (slider_start_x, slider_end_x, minus_btn_x, plus_btn_x)
/// Must match render_water_bar() span layout exactly. `target_ml` is
/// the user's current daily water target (used to size the suffix
/// label so the slider width matches what render_water_bar draws).
pub fn water_bar_layout(term_w: u16, water_ml: i32, target_ml: i32) -> (u16, u16, u16, u16) {
    // The water bar is within the diary column
    let diary_w = sidebar_start(term_w);

    // Match the render spans: " 💧 " | slider | suffix_label | " " | "[-]" | " " | "[+]" | " "
    let prefix_w = 4u16; // " 💧 " = space + 2-wide emoji + space
    let water_l = water_ml as f64 / 1000.0;
    let target_l = target_ml as f64 / 1000.0;
    let suffix_label_w = format!(" {:.1}L/{:.1}L ", water_l, target_l).len() as u16;
    let btns_w = 1 + 3 + 1 + 3 + 1; // " " + "[-]" + " " + "[+]" + " "
    let suffix_w = suffix_label_w + btns_w;

    let slider_w = diary_w
        .saturating_sub(prefix_w)
        .saturating_sub(suffix_w)
        .max(5);

    let slider_start = prefix_w;
    let slider_end = prefix_w + slider_w;

    // Buttons: ...suffix_label " [-] [+] " from right edge
    // minus_x points to the " " before "[-]", so "[-]" text starts at minus_x+1
    // plus_x points to the " " before "[+]", so "[+]" text starts at plus_x+1
    let minus_x = diary_w.saturating_sub(btns_w); // start of " [-] [+] "
    let plus_x = diary_w.saturating_sub(btns_w - 4); // start of " [+] "

    (slider_start, slider_end, minus_x, plus_x)
}
/// What the app last had to say.
fn message(app: &App) -> Option<&str> {
    app.status_msg.as_deref().or(app.read_error())
}

/// Whether a message says that something didn't work.
fn trouble(msg: &str) -> bool {
    [
        "Couldn't save",
        "Couldn't read",
        "Changed elsewhere",
        "Error:",
        "Limit · ",
    ]
    .iter()
    .any(|start| msg.starts_with(start))
}

fn render_status_bar(f: &mut Frame, app: &App, area: Rect) {
    app.popup.borrow_mut().status = area;
    if let Some(line) = notice::line(app, area) {
        message_hints(app, area, &line);
        return f.render_widget(line, area);
    }
    // Reserve room independently of temporary messages and per-view hints.
    let area = if let Some(state) = notice::state(app) {
        let width = (state.width() as u16).min(area.width);
        let place = Rect::new(area.x, area.y, width, area.height);
        notice::act(
            app,
            place,
            app.sync_panel.indicator().unwrap_or_default(),
            "",
        );
        f.render_widget(state, place);
        Rect::new(area.x + width, area.y, area.width - width, area.height)
    } else {
        area
    };
    let clipboard_hint = if app.has_clipboard() {
        "  Esc:clear clipboard"
    } else {
        ""
    };
    if app.show_help {
        let hints: String = "↑/↓:scroll  PgUp/PgDn:page  ?/Esc:close".into();
        f.render_widget(Line::from(keys_after_theme(app, area, hints)), area);
        return;
    }
    let hints = match app.input_mode {
        InputMode::Normal => match app.view {
            // Keep help in view at 80 columns. It lists the keys left out here.
            View::Diary if area.width < 120 => format!("a:add  r:repeat  A:kcal  e:edit  c:actions  o:options  ?:help{clipboard_hint}"),
            View::Diary => format!("↑/↓:nav  ←/→:day  a:add  r:repeat  A:kcal  d:del  e:edit  m:move  c:actions  t:today  o:options  ?:help{clipboard_hint}"),
            View::Dashboard => format!("↑/↓:scroll  1-4:view  o:options  ?:help  q:quit{}", clipboard_hint),
            View::Trends if app.chart_dropdown.is_some() => "type:filter  ↑/↓:move  Enter:pick  Esc:close".into(),
            View::Trends if !app.chart_focus => {
                let available = (area.width as usize).saturating_sub(app.theme.preset_name.width() + 3);
                trends::hints(app, f.area(), available)
            }
            View::Trends => {
                if area.width < 90 {
                    "Esc:traces  m:metric  ←/→:day  ?:help".into()
                } else {
                    "←/→:day  ↑/↓:slot  5-0:focus  Esc:traces  m:metric  +/-:zoom  t:latest  ?:help".into()
                }
            }
            View::Profile => {
                if app.is_on_inline_target() {
                    format!("←/→:RDA/UL  Enter:edit  d:reset  ↑/↓:nav  o:options  ?:help  q:quit{}", clipboard_hint)
                } else if app.profile_cursor < crate::app::ProfileField::ALL.len() {
                    let field = crate::app::ProfileField::ALL[app.profile_cursor];
                    match field {
                        crate::app::ProfileField::Sex =>
                            format!("←/→:toggle  ↑/↓:nav  o:options  ?:help  q:quit{}", clipboard_hint),
                        crate::app::ProfileField::NutritionMode =>
                            format!("←/→:change mode  ↑/↓:nav  o:options  ?:help  q:quit{}", clipboard_hint),
                        crate::app::ProfileField::Activity =>
                            format!("←/→:cycle level  ↑/↓:nav  o:options  ?:help  q:quit{}", clipboard_hint),
                        crate::app::ProfileField::CalorieTarget => {
                            let level = app.drawn(app.db.get_profile()).activity_level;
                            let is_custom = level.as_deref() == Some("custom");
                            if is_custom {
                                format!("Enter:edit  ↑/↓:nav  o:options  ?:help  q:quit{}", clipboard_hint)
                            } else {
                                format!("locked — set Activity → Custom  ↑/↓:nav  o:options  ?:help{}", clipboard_hint)
                            }
                        },
                        crate::app::ProfileField::AdditionalActivity =>
                            format!("Enter:edit (±)  ↑/↓:nav  o:options  ?:help  q:quit{}", clipboard_hint),
                        crate::app::ProfileField::WeightGoal if app.profile_chart_focus.is_some() =>
                            "Esc:back to Rate  ←/→:scroll  +/-:zoom".into(),
                        crate::app::ProfileField::WeightGoal => {
                            let next = if app.goal_table { "scale" } else { "budget table" };
                            format!("v:{next}  Enter:custom  ←/→:preset  ↑/↓:nav  ?:help  q:quit{clipboard_hint}")
                        }
                        _ =>
                            format!("↑/↓:nav  Enter:edit  o:options  ?:help  q:quit{}", clipboard_hint),
                    }
                } else {
                    format!("↑/↓:nav  Enter:edit  o:options  ?:help  q:quit{}", clipboard_hint)
                }
            },
        },
        InputMode::Search => "↑/↓:navigate  Enter:select  Esc:cancel".into(),
        InputMode::Repeat => {
            let last = app.recent.foods.len();
            format!("1-{last}:add  ↑/↓:move  Enter:add  Tab:meal  Esc:cancel")
        }
        InputMode::QuickCalories => "Type:kcal  Tab:meal  Enter:add  Esc:cancel".into(),
        InputMode::WeightInput => {
            if app.weight_unit_open {
                "↑/↓:select  Enter:confirm  Esc:back".into()
            } else if app.weight_unit_focus {
                "Enter:open  ←:back  Esc:cancel".into()
            } else {
                "→:unit  Enter:save  Esc:cancel".into()
            }
        }
        InputMode::BodyFatInput => "Enter:save  Esc:cancel".into(),
        InputMode::EditProfile if app.profile_unit_open => "↑/↓:unit  Enter:select  Esc:back".into(),
        InputMode::EditProfile if app.profile_unit_focus => "Enter:units  ←/Tab:value  Esc:cancel".into(),
        InputMode::EditProfile => "Enter:save  →/Tab:units  Esc:cancel".into(),
        InputMode::RenameMeal => "Enter:save  Esc:cancel".into(),
        InputMode::AddMealInput => "Enter:add  Esc:cancel".into(),
        InputMode::SleepInput => "Enter:save  Esc:cancel".into(),
        InputMode::NoteInput => "Enter:save  Esc:cancel".into(),
        InputMode::Moving => "↑/↓:navigate  m/Enter:drop here  Esc:cancel".into(),
        InputMode::CalendarPicker => "←/→:day  ↑/↓:week  [/]:month  t:today  Enter:select  Esc:cancel".into(),
        InputMode::DayActions => "↑/↓:navigate  Enter:select  Esc:cancel".into(),
        // These dialogs own their shortcuts and validation feedback.
        InputMode::CreateFoodPicker
        | InputMode::CreateFood
        | InputMode::CreateFoodRecipe
        | InputMode::RecipeAmount
        | InputMode::RecipeSearch => return,
        InputMode::ConfirmClearDay => "y/Enter:confirm  any other key:cancel".into(),
        InputMode::SaveDayTemplate => "type a name  Enter:save  Esc:cancel".into(),
        InputMode::ApplyDayTemplate if !app.selected_day_template_can_replace() => {
            "↑/↓:nav  Enter:add  *:default  d:delete  Esc:back".into()
        }
        InputMode::ApplyDayTemplate => {
            "↑/↓:nav  Enter:add  r:replace  *:default  d:delete  Esc:back".into()
        }
        InputMode::ConfirmReplaceWithTemplate => {
            "y/Enter:confirm  any other key:back".into()
        }
        InputMode::ConfirmClonePreviousDay => {
            "y/Enter:erase today + clone yesterday  any other key:cancel".into()
        }
        InputMode::ConfirmCloneDayToToday => {
            "y/Enter:erase today + clone this day to today  any other key:cancel".into()
        }
        InputMode::ConfirmDeleteMeal => "y/Enter:confirm  any other key:cancel".into(),
        InputMode::ConfirmDeleteEntry => "y/Enter:confirm  any other key:cancel".into(),
        InputMode::CalendarMonthPicker => "↑/↓:select  Enter:confirm  Esc:cancel".into(),
        InputMode::CalendarYearPicker => "↑/↓:select  Enter:confirm  Esc:cancel".into(),
        InputMode::ActivityInput => match app.activity_input_focus {
            0 => "Type name  Enter:next  ↑/↓:nav  Esc:cancel".into(),
            1 => "0-9:kcal  Enter:save  ↑/↓:nav  Esc:cancel".into(),
            2 => "Enter:toggle include  ↑/↓:nav  Esc:cancel".into(),
            3 => "Enter:cancel  →:Done  ↑/↓:nav  Esc:cancel".into(),
            4 => "Enter:save  ←:Cancel  ↑/↓:nav  Esc:cancel".into(),
            _ => "↑/↓:nav  Esc:cancel".into(),
        },
        InputMode::ActivityCatalogSearch => match app.catalog_focus {
            0 => "Type to filter  ↑/↓:pick  PgUp/PgDn:jump  Enter:duration  Esc:cancel".into(),
            _ => "0-9:duration  Enter:save  ←/↑:back  Esc:cancel".into(),
        },
        InputMode::Legal => "↑/↓:scroll  PgUp/PgDn:page  Esc:back to Options".into(),
        InputMode::ConfirmServing
        | InputMode::Options
        | InputMode::Updates
        | InputMode::Sync
        | InputMode::NutrientTargets
        | InputMode::NutrientTargetEdit
        | InputMode::Details
        | InputMode::FirstRunStorage
        | InputMode::FirstRunDisclaimer
        | InputMode::FirstRunDetails => String::new(),
    };

    let mut spans = vec![];
    let framed = popup::framed(app.input_mode);
    if !framed {
        spans = keys_after_theme(app, area, hints);
    }

    if let Some(msg) = notice::message(app) {
        let color = if trouble(msg) {
            app.theme.danger
        } else {
            app.theme.good
        };
        let message = Span::styled(format!(" {msg} "), Style::default().fg(color));
        if spans.iter().map(Span::width).sum::<usize>() + message.width() + 2 > area.width as usize
        {
            spans.clear();
            let mut drawn = app.popup.borrow_mut();
            drawn.hits.retain(|(hit, _)| !hit.intersects(area));
        } else {
            spans.push(Span::raw("  "));
        }
        spans.push(message);
    }

    let line = Line::from(spans);
    message_hints(app, area, &line);
    f.render_widget(line, area);
}

/// The bottom line without a message: the theme, then the keys.
fn keys_after_theme(app: &App, area: Rect, hints: String) -> Vec<Span<'static>> {
    let theme = Span::styled(format!(" {} ", app.theme.preset_name), app.theme.selected());
    let before = theme.width() as u16 + 1;
    let hints = Span::styled(hints, Style::default().fg(app.theme.fg_dim));
    let rest = Rect::new(
        area.x + before,
        area.y,
        area.width.saturating_sub(before),
        1,
    );
    popup::hints(app, rest, &Line::from(hints.clone()));
    vec![theme, Span::raw(" "), hints]
}

/// What a message says can be done next, as `Ctrl+Z to undo`, is a button for as
/// long as that key does it.
fn message_hints(app: &App, area: Rect, line: &Line) {
    let mode = app.input_mode;
    let normal = mode == InputMode::Normal;
    let diary = normal && app.view == View::Diary;
    let moving = mode == InputMode::Moving;
    let text: String = line.spans.iter().map(|span| &*span.content).collect();
    for (hint, listens) in [
        ("Ctrl+Z to undo", normal),
        ("Ctrl+V to paste", diary),
        ("Ctrl+C to copy", diary),
        ("a to add a food", diary),
        ("r for the current list", diary),
        ("m/Enter to drop", moving),
        ("Esc to cancel", moving),
        ("Enter to replace", !normal),
    ] {
        if let Some(at) = text.rfind(hint).filter(|_| listens) {
            let x = area.x + text[..at].width() as u16;
            let place = Rect::new(x, area.y, hint.len() as u16, 1).intersection(area);
            popup::hints(app, place, &Line::from(hint));
        }
    }
}

/// The first food to draw. It stays while the chosen one is in view, so a
/// second click lands on the food that the first one chose.
pub(crate) fn search_top(app: &App, cursor: usize, count: usize, rows: usize) -> usize {
    popup::top(app, cursor.min(count.saturating_sub(1)), count, rows)
}

pub(crate) struct SearchLayout {
    overlay: Rect,
    results: Rect,
    frequent: bool,
    /// The rows below the foods.
    below: usize,
    /// Without foods, the row that each line belongs to.
    empty: Vec<Option<usize>>,
    visible: std::ops::Range<usize>,
}

impl SearchLayout {
    pub(crate) fn index_at(&self, column: u16, row: u16, count: usize) -> Option<usize> {
        if !self.results.contains((column, row).into()) {
            return None;
        }
        let offset = usize::from(row - self.results.y);
        if count == 0 {
            return *self.empty.get(offset)?;
        }
        let i = offset.checked_sub(usize::from(self.frequent))?;
        match i.checked_sub(self.visible.len()) {
            None => Some(self.visible.start + i),
            Some(below) => (below < self.below).then_some(count + below),
        }
    }
}

pub(crate) fn search_layout(app: &App, area: Rect) -> SearchLayout {
    // Scale with the terminal: ~80% of width up to 70 cols, ~80% of height.
    let width = (area.width * 4 / 5).min(70);
    let height = (area.height * 4 / 5).min(22);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);
    // Border, input, info and spacer above results, bottom border below.
    let results = Rect::new(
        x + 1,
        y + 4,
        width.saturating_sub(2),
        height.saturating_sub(5),
    );
    let frequent = app.input_buffer.len() < 2;
    let below = app.search_rows().len();
    let food_rows = usize::from(results.height).saturating_sub(below + usize::from(frequent));
    let count = app.search_results.len();
    let start = search_top(app, app.search_cursor, count, food_rows);
    SearchLayout {
        overlay,
        results,
        frequent,
        below,
        empty: match count {
            0 => empty_search(app).into_iter().map(|(row, _)| row).collect(),
            _ => Vec::new(),
        },
        visible: start..(start + food_rows).min(count),
    }
}

/// The lines of a search without foods, and the row that a click on one chooses.
fn empty_search(app: &App) -> Vec<(Option<usize>, String)> {
    let note = |text: &str| (None, text.to_owned());
    let rows = app.search_rows();
    let mut choices = rows
        .iter()
        .enumerate()
        .map(|(index, (_, label))| (Some(index), (*label).to_owned()));
    if !app.barcode_miss() {
        let sources = "More food databases via `nutriterm sources`.";
        let words = app.words_row().is_some();
        let [first, second] = if app.pending_search_at.is_some() {
            ["", ""]
        } else if app.input_buffer.len() < 2 {
            ["Enter a food name or barcode.", ""]
        } else {
            let none = "No match. Check the name or barcode.";
            match app.words_note() {
                Some([note, ""]) if words => [none, note],
                Some(note) => note,
                None if words => [none, ""],
                None => [none, sources],
            }
        };
        let mut lines = vec![note(first)];
        lines.extend(choices.by_ref().take(usize::from(words)));
        lines.push(note(second));
        lines.extend(choices);
        lines.extend(words.then(|| note(sources)));
        return lines;
    }
    let asking = rows[0].0 == Row::Always;
    let mut lines = match app.online_answer() {
        Some(Answer::Limited) => vec![
            note("Open Food Facts is busy."),
            note("Try again in a minute."),
        ],
        Some(Answer::Failed) => vec![note("No connection.")],
        Some(Answer::Missing) => vec![
            note("This one's new. Add its label once."),
            note("After that, every search opens it."),
        ],
        Some(Answer::Unlabelled(_, food)) => vec![
            note(&match (food.name.as_str(), food.brand.as_str()) {
                ("", "") => "Nutrition is missing.".into(),
                (name, "") | ("", name) => name.to_owned(),
                (name, brand) => format!("{name} · {brand}"),
            }),
            note("Add the nutrition from its label."),
        ],
        _ if asking => vec![note("Look up packages online?")],
        // The first row says it.
        _ => Vec::new(),
    };
    lines.extend(choices);
    if asking {
        lines.push(note(""));
        lines.push(note("Sends only the barcode to Open Food Facts."));
    }
    lines
}

fn render_search_overlay(f: &mut Frame, app: &App, area: Rect) {
    let layout = search_layout(app, area);
    let overlay_area = layout.overlay;

    clear(f, app, overlay_area);

    let title_span = Span::styled(
        " Search Foods · per 100 g ",
        Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD),
    );
    let block = Block::default()
        .title(title_span)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay_area);
    f.render_widget(block, overlay_area);

    if inner.height == 0 {
        return;
    }

    // Input line
    let input_area = Rect::new(inner.x, inner.y, inner.width, 1);
    let input =
        Paragraph::new(format!("/ {}", app.input_buffer)).style(Style::default().fg(app.theme.fg));
    f.render_widget(input, input_area);

    let cursor_x = inner.x + 2 + app.input_buffer.len() as u16;
    if cursor_x < inner.x + inner.width {
        f.set_cursor_position((cursor_x, inner.y));
    }

    if inner.height > 1 {
        let info_area = Rect::new(inner.x, inner.y + 1, inner.width, 1);
        let info_text = if app.pending_search_at.is_some() {
            "  Searching...".to_string()
        } else {
            let meal = format!("  Meal: {}", app.search_meal);
            let (_, note) = words_note(app, inner.width);
            match app.search_origin() {
                _ if !note.is_empty() && !app.search_results.is_empty() => format!("  {note}"),
                Some(origin) => format!("{meal} · {origin}"),
                None => meal,
            }
        };
        f.render_widget(
            Paragraph::new(info_text).style(Style::default().fg(app.theme.fg_dim)),
            info_area,
        );
    }

    // Results
    if inner.height > 3 {
        let results_area = layout.results;

        if app.search_results.is_empty() {
            let title = app.barcode_miss();
            let looking = app.search_rows()[0].0 == Row::Looking;
            let width = usize::from(inner.width).saturating_sub(2);
            let lines: Vec<_> = empty_search(app)
                .into_iter()
                .enumerate()
                .map(|(line, (row, text))| {
                    let text = truncate_str(&text, width);
                    let plain = Style::default();
                    if title && line == 0 && (row.is_none() || looking) {
                        Line::styled(format!("  {text}"), plain.fg(app.theme.fg))
                    } else if row == Some(app.search_cursor) {
                        let chosen = plain.fg(app.theme.accent).add_modifier(Modifier::BOLD);
                        Line::styled(format!("▸ {text}"), chosen)
                    } else {
                        Line::styled(format!("  {text}"), plain.fg(app.theme.fg_dim))
                    }
                })
                .collect();
            f.render_widget(Paragraph::new(lines), results_area);
        } else {
            let result_count = app.search_results.len();
            let mut lines: Vec<Line> = Vec::new();
            if layout.frequent {
                lines.push(Line::from(Span::styled(
                    "  Frequent",
                    Style::default()
                        .fg(app.theme.fg_dim)
                        .add_modifier(Modifier::BOLD),
                )));
            }
            let food_lines: Vec<Line> = app
                .search_results
                .iter()
                .enumerate()
                .skip(layout.visible.start)
                .take(layout.visible.len())
                .map(|(i, result)| {
                    let is_selected = i == app.search_cursor;
                    let cursor = if is_selected { "▸ " } else { "  " };

                    let macros = match &result.packaged {
                        Some(item) => item.macros(),
                        None => app.drawn(app.db.search_macros(result.food_id)),
                    };

                    let style = if is_selected {
                        Style::default()
                            .fg(app.theme.fg)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(app.theme.fg)
                    };

                    // Budget the name column so the macros suffix never
                    // overflows the overlay. The four macro spans take
                    // ~24 chars total:
                    //   " 9999kcal" (9) + " 999P" (5) + " 999C" (5) + " 999F" (5)
                    // plus the 2-char cursor span at the front. Earlier
                    // versions subtracted 22 here, which clipped the F
                    // column on standard 80-col terminals (visible
                    // in the search overlay where F just vanished).
                    const MACROS_SUFFIX_W: usize = 24;
                    const CURSOR_W: usize = 2;
                    let name_col = (inner.width as usize)
                        .saturating_sub(MACROS_SUFFIX_W + CURSOR_W)
                        .max(12);
                    let basis = match macros.per_serving {
                        true => " per serving",
                        false => "",
                    };
                    let name_col = name_col.saturating_sub(basis.width());
                    let name = truncate_str(&result.description, name_col);

                    Line::from(vec![
                        Span::styled(cursor, style),
                        Span::styled(format!("{:<width$}", name, width = name_col), style),
                        Span::styled(basis, Style::default().fg(app.theme.fg_dim)),
                        Span::styled(macros.kcal_cell(), Style::default().fg(app.theme.accent)),
                        Span::styled(
                            format!(" {:>3}P", crate::food::display_value(macros.protein, 0)),
                            Style::default().fg(app.theme.fg_dim),
                        ),
                        Span::styled(
                            format!(" {:>3}C", crate::food::display_value(macros.carbs, 0)),
                            Style::default().fg(app.theme.fg_dim),
                        ),
                        Span::styled(
                            format!(" {:>3}F", crate::food::display_value(macros.fat, 0)),
                            Style::default().fg(app.theme.fg_dim),
                        ),
                    ])
                })
                .collect();
            lines.extend(food_lines);

            if let Some(label) = app.words_row() {
                let chosen = app.search_cursor == result_count;
                let style = match chosen {
                    true => Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
                    false => Style::default().fg(app.theme.fg_dim),
                };
                let cursor = if chosen { "▸ " } else { "  " };
                let (note, _) = words_note(app, inner.width);
                lines.push(Line::from(vec![
                    Span::styled(format!("{cursor}{label}  "), style),
                    Span::styled(note, Style::default().fg(app.theme.fg_dim)),
                ]));
            }

            // "Create custom food" row at the bottom
            let create_selected = app.search_cursor == app.last_search_row();
            let create_style = if create_selected {
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(app.theme.fg_dim)
            };
            let create_cursor = if create_selected { "▸ " } else { "  " };
            lines.push(Line::from(vec![
                Span::styled(create_cursor, create_style),
                Span::styled("+ Create custom food...", create_style),
            ]));

            f.render_widget(Paragraph::new(lines), results_area);
        }
    }
}

/// The note beside the online row, or for the info line when it has no room
/// there or no row.
fn words_note(app: &App, width: u16) -> (String, String) {
    let Some(note) = app.words_note() else {
        return Default::default();
    };
    let width = usize::from(width);
    let text = note.join(" ").trim_end().to_owned();
    match app.words_row() {
        Some(label) if label.width() + text.width() + 4 <= width => (text, String::new()),
        _ if text.width() + 2 <= width => (String::new(), text),
        _ => (String::new(), note[0].to_owned()),
    }
}

fn render_day_actions(f: &mut Frame, app: &App, area: Rect) {
    let actions = app.day_actions();
    let height = (actions.len() as u16 + 2).min(area.height);

    // Each row renders as `<cursor 2><label><space 1+><key 1><space 1>` inside
    // the block's inner area; the block adds 2 columns of borders.
    // The widest label ("Clone this day to today (replace)" today)
    // used to overflow the hardcoded 34-wide popup — labels showed
    // truncated as "Clone previous day (replace" etc. Size the width
    // from the longest label so new entries don't reintroduce the
    // clip on the next add. Floor at 34 so a short menu still has
    // breathing room; cap at area.width so a narrow terminal still
    // fits.
    let max_label = actions
        .iter()
        .map(|(_, label)| label.chars().count() as u16)
        .max()
        .unwrap_or(0);
    let width = (max_label + 7).max(34).min(area.width);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Day Actions ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let lines: Vec<Line> = actions
        .iter()
        .enumerate()
        .map(|(i, (key, label))| {
            let is_selected = i == app.day_actions_cursor;
            let cursor = if is_selected { "▸ " } else { "  " };
            let key_style = Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD);
            let label_style = if is_selected {
                Style::default()
                    .fg(app.theme.fg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(app.theme.fg)
            };
            let room = usize::from(inner.width).saturating_sub(4);
            Line::from(vec![
                Span::styled(cursor, label_style),
                Span::styled(format!("{label:<room$}"), label_style),
                Span::styled(*key, key_style),
            ])
        })
        .collect();

    render_rows(f, app, inner, 0, lines);
}

fn render_save_day_template(f: &mut Frame, app: &App, area: Rect) {
    let width = 52u16.min(area.width);
    let height = 6u16.min(area.height);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);
    let block = Block::default()
        .title(Span::styled(
            " Save Day As Template ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));
    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let n = app.diary_entries.len();
    let lines = vec![
        Line::from(Span::styled(
            format!(
                "  {} entr{} from this day",
                n,
                if n == 1 { "y" } else { "ies" }
            ),
            Style::default().fg(app.theme.fg_dim),
        )),
        Line::from(vec![
            Span::styled("  Name: ", Style::default().fg(app.theme.fg)),
            Span::styled(
                format!(
                    "{}_",
                    create_food::tail(&app.input_buffer, inner.width.saturating_sub(9) as usize)
                ),
                Style::default().fg(app.theme.accent),
            ),
        ]),
        Line::from(Span::styled(
            "  Enter = save, Esc = cancel",
            Style::default().fg(app.theme.fg_dim),
        )),
    ];
    render_with_keys(f, app, inner, lines);
}

fn render_day_template_picker(f: &mut Frame, app: &App, area: Rect) {
    let rows = app.day_templates.len().min(10) as u16;
    let width = 58u16.min(area.width);
    let height = (rows + 5).min(area.height);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);
    let block = Block::default()
        .title(Span::styled(
            " Apply Template ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));
    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let mut lines: Vec<Line> = Vec::new();
    let count = app.day_templates.len();
    let first = popup::top(app, app.day_template_cursor, count, 10);
    for (i, t) in app.day_templates.iter().enumerate().skip(first).take(10) {
        let selected = i == app.day_template_cursor;
        let marker = if selected { "> " } else { "  " };
        let style = if selected {
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg)
        };
        let name = truncate_str(&t.name, 21);
        let mut spans = vec![Span::styled(
            format!(
                "{}{:<4} {}{} {:>3} entr{}",
                marker,
                if t.kind == "day" { "Day" } else { "Meal" },
                name,
                " ".repeat(21usize.saturating_sub(name.width())),
                t.entry_count,
                if t.entry_count == 1 { "y" } else { "ies" }
            ),
            style,
        )];
        // The default is what lands on every new day, so it needs to be
        // obvious at a glance which one that is.
        if t.is_default {
            spans.push(Span::styled(
                "  ★ new days",
                Style::default().fg(app.theme.good),
            ));
        }
        let row = line_at(inner, lines.len());
        app.popup.borrow_mut().add(row, Hit::Row(i));
        lines.push(Line::from(spans));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        if app.selected_day_template_can_replace() {
            "  Enter = add, r = replace, * = default, d = delete"
        } else {
            "  Enter = add, * = default, d = delete"
        },
        Style::default().fg(app.theme.fg_dim),
    )));
    render_with_keys(f, app, inner, lines);
}

fn render_confirm_replace_with_template(f: &mut Frame, app: &App, area: Rect) {
    let width = 46u16.min(area.width);
    let height = 5u16.min(area.height);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);
    let block = Block::default()
        .title(Span::styled(
            " Replace Day ",
            Style::default()
                .fg(app.theme.danger)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.danger));
    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let count = app.diary_entries.len();
    let lines = vec![
        Line::from(Span::styled(
            format!(
                "  Clear {} existing entr{} first?",
                count,
                if count == 1 { "y" } else { "ies" }
            ),
            Style::default().fg(app.theme.fg),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  y",
                Style::default()
                    .fg(app.theme.danger)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "/Enter = confirm, any key = back",
                Style::default().fg(app.theme.fg_dim),
            ),
        ]),
    ];
    render_with_keys(f, app, inner, lines);
}

fn render_confirm_clear_day(f: &mut Frame, app: &App, area: Rect) {
    let width = 56u16.min(area.width);
    let height = 7u16.min(area.height);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Clear Day ",
            Style::default()
                .fg(app.theme.danger)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.danger));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let counts = app.pending_clear.unwrap_or_default();
    let lines = vec![
        Line::from(format!(
            "  Clear {}? This cannot be undone.",
            app.selected_date
        )),
        Line::from(format!(
            "  {} foods, {} activities, {} saved meal slots",
            counts.foods, counts.activities, counts.meals
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  y",
                Style::default()
                    .fg(app.theme.danger)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "/Enter = confirm, any key = cancel",
                Style::default().fg(app.theme.fg_dim),
            ),
        ]),
    ];
    render_with_keys(f, app, inner, lines);
}

/// Show the affected date even when browsing a past or future day.
fn render_confirm_clone_previous_day(f: &mut Frame, app: &App, area: Rect) {
    let width = 50u16.min(area.width);
    let height = 6u16.min(area.height);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Clone Previous Day ",
            Style::default()
                .fg(app.theme.danger)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.danger));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let lines = vec![
        Line::from(Span::styled(
            format!("  Replace {} with the previous day?", app.selected_date),
            Style::default().fg(app.theme.fg),
        )),
        Line::from(Span::styled(
            "  Overwrites food, activities and meal slots.",
            Style::default().fg(app.theme.fg_dim),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  y",
                Style::default()
                    .fg(app.theme.danger)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "/Enter = confirm, any key = cancel",
                Style::default().fg(app.theme.fg_dim),
            ),
        ]),
    ];
    render_with_keys(f, app, inner, lines);
}

fn render_confirm_clone_day_to_today(f: &mut Frame, app: &App, area: Rect) {
    // Same shape as the previous-day variant; the source date label
    // differs so the user knows which day is about to overwrite
    // today's content.
    let width = 58u16.min(area.width);
    let height = 6u16.min(area.height);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Clone This Day to Today ",
            Style::default()
                .fg(app.theme.danger)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.danger));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let from = app.short_date(app.selected_date);
    let lines = vec![
        Line::from(Span::styled(
            format!("  Replace today's entries with {}?", from),
            Style::default().fg(app.theme.fg),
        )),
        Line::from(Span::styled(
            "  Overwrites food, activities and meal slots.",
            Style::default().fg(app.theme.fg_dim),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  y",
                Style::default()
                    .fg(app.theme.danger)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "/Enter = confirm, any key = cancel",
                Style::default().fg(app.theme.fg_dim),
            ),
        ]),
    ];
    render_with_keys(f, app, inner, lines);
}

fn render_confirm_delete_meal(f: &mut Frame, app: &App, area: Rect) {
    let entry_count = app
        .diary_entries
        .iter()
        .filter(|e| e.meal == app.deleting_meal_name)
        .count();

    let width = 42u16.min(area.width);
    let height = 6u16.min(area.height);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Delete Meal ",
            Style::default()
                .fg(app.theme.danger)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.danger));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let msg = if entry_count > 0 {
        format!(
            "  Delete \"{}\" and {} entries?",
            app.deleting_meal_name, entry_count
        )
    } else {
        format!("  Delete \"{}\"?", app.deleting_meal_name)
    };

    let lines = vec![
        Line::from(Span::styled(msg, Style::default().fg(app.theme.fg))),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "  y",
                Style::default()
                    .fg(app.theme.danger)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "/Enter = confirm, any key = cancel",
                Style::default().fg(app.theme.fg_dim),
            ),
        ]),
    ];
    render_with_keys(f, app, inner, lines);
}

fn render_confirm_delete_entry(f: &mut Frame, app: &App, area: Rect) {
    let (title, msg) = match &app.pending_delete {
        Some(PendingDelete::FoodEntry(entry)) => (
            " Delete Entry ",
            format!("  Delete \"{}\"?", entry.food_name),
        ),
        Some(PendingDelete::Activity(activity)) => (
            " Delete Activity ",
            format!("  Delete activity \"{}\"?", activity.name),
        ),
        Some(PendingDelete::Template { name, .. }) => {
            (" Delete Template ", format!("  Delete \"{name}\"?"))
        }
        None => (" Delete ", "  Delete this entry?".to_string()),
    };
    // Everything else comes back with Ctrl+Z.
    let warning = match &app.pending_delete {
        Some(PendingDelete::Template { .. }) => "  This cannot be undone.",
        _ => "",
    };

    let width = 48u16.min(area.width);
    let height = 6u16.min(area.height);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            title,
            Style::default()
                .fg(app.theme.danger)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.danger));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let lines = vec![
        Line::from(Span::styled(msg, Style::default().fg(app.theme.fg))),
        Line::from(warning),
        Line::from(vec![
            Span::styled(
                "  y",
                Style::default()
                    .fg(app.theme.danger)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "/Enter = confirm, any key = cancel",
                Style::default().fg(app.theme.fg_dim),
            ),
        ]),
    ];
    render_with_keys(f, app, inner, lines);
}

fn render_nutrient_sidebar(f: &mut Frame, app: &App, area: Rect) {
    use crate::nutrition::{self, MINERAL_NUTRIENTS, VITAMIN_NUTRIENTS};

    let block = Block::default()
        .title(Span::styled(
            " Nutrients ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::LEFT)
        .border_style(Style::default().fg(app.theme.border));

    let inner = block.inner(area);
    f.render_widget(block, area);

    let report = app.drawn(app.db.nutrient_report(app.selected_date));
    let bars = NutrientBars {
        name_width: 13,
        width: inner.width as usize,
        theme: &app.theme,
        report: &report,
    };
    let profile = app.drawn(app.db.get_profile());
    let budget = app.budget_on(app.selected_date, &profile);
    let targets = app.cached_targets();
    let target = |id| targets.goal(id, &profile, budget);

    let mut lines = vec![
        bars.line(nutrition::ENERGY_KCAL, "Energy", budget, None),
        bars.draw(
            "Water",
            app.water_shown().map(|ml| ml as f64 / 1000.0),
            "L",
            Some(app.water_target_ml() as f64 / 1000.0),
            Some(WATER_SAFE_MAX_ML as f64 / 1000.0),
            false,
        ),
        Line::from(""),
        section_header("Macros", &app.theme),
        bars.target(nutrition::PROTEIN, "Protein", target(nutrition::PROTEIN)),
        bars.target(
            nutrition::CARBOHYDRATE,
            "Carbs",
            target(nutrition::CARBOHYDRATE),
        ),
        bars.target(nutrition::TOTAL_FAT, "Fat", target(nutrition::TOTAL_FAT)),
        bars.target(nutrition::FIBER, "Fiber", target(nutrition::FIBER)),
    ];
    lines.push(bars.target(
        nutrition::SATURATED_FAT,
        "Sat Fat",
        target(nutrition::SATURATED_FAT),
    ));
    for (section, nutrients) in [
        ("Vitamins", VITAMIN_NUTRIENTS),
        ("Minerals", MINERAL_NUTRIENTS),
    ] {
        lines.push(Line::from(""));
        lines.push(section_header(section, &app.theme));
        for &(nid, _) in nutrients {
            lines.push(bars.target(nid, sidebar_name(nid), target(nid)));
        }
    }
    lines.push(Line::from(""));
    lines.push(section_header("Caffeine & Alcohol", &app.theme));
    for (id, name) in [
        (nutrition::CAFFEINE, "Caffeine"),
        (nutrition::ALCOHOL, "Alcohol"),
    ] {
        // The bar fills towards the limit.
        let limit = target(id).and_then(|t| t.ul);
        lines.push(bars.line(id, name, limit, limit));
    }
    let alcohol = report.amount(nutrition::ALCOHOL).unwrap_or_default();
    let std_drinks = alcohol / 14.0;
    if alcohol > 0.0 {
        lines.push(Line::from(Span::styled(
            format!("  ({:.1} std drinks)", std_drinks),
            Style::default().fg(app.theme.fg_dim),
        )));
    }

    let visible: Vec<Line> = lines.into_iter().skip(app.sidebar_scroll).collect();
    f.render_widget(Paragraph::new(visible), inner);
}

/// Short display names for the sidebar that fit in NAME_W chars.
fn sidebar_name(nutrient_id: i64) -> &'static str {
    use crate::nutrition::*;
    match nutrient_id {
        VITAMIN_A => "Vitamin A",
        VITAMIN_C => "Vitamin C",
        VITAMIN_D => "Vitamin D",
        VITAMIN_E => "Vitamin E",
        VITAMIN_K => "Vitamin K",
        THIAMIN => "B1 Thiamin",
        RIBOFLAVIN => "B2 Riboflavn",
        NIACIN => "B3 Niacin",
        PANTOTHENIC_ACID => "B5 Pantothen",
        VITAMIN_B6 => "B6",
        BIOTIN => "B7 Biotin",
        FOLATE => "Folate (DFE)",
        TOTAL_FOLATE => "Folate, total",
        FOLIC_ACID => "Folic acid",
        VITAMIN_B12 => "B12",
        CALCIUM => "Calcium",
        IRON => "Iron",
        MAGNESIUM => "Magnesium",
        PHOSPHORUS => "Phosphorus",
        POTASSIUM => "Potassium",
        SODIUM => "Sodium",
        ZINC => "Zinc",
        COPPER => "Copper",
        MANGANESE => "Manganese",
        SELENIUM => "Selenium",
        IODINE => "Iodine",
        _ => "Unknown",
    }
}

fn section_header<'a>(title: &'a str, theme: &crate::theme::Theme) -> Line<'a> {
    Line::from(Span::styled(
        format!("  {}", title.to_uppercase()),
        Style::default()
            .fg(theme.fg_dim)
            .add_modifier(Modifier::BOLD),
    ))
}

/// The sidebar and dashboard use the same coverage and target rules.
struct NutrientBars<'a> {
    name_width: usize,
    width: usize,
    theme: &'a crate::theme::Theme,
    report: &'a crate::db::NutrientReport,
}

impl NutrientBars<'_> {
    fn target(
        &self,
        id: i64,
        name: &str,
        target: Option<crate::nutrition::RdaTarget>,
    ) -> Line<'static> {
        let goal = target.as_ref().and_then(|t| t.rda);
        self.line(id, name, goal, target.and_then(|t| t.ul))
    }

    fn line(&self, id: i64, name: &str, goal: Option<f64>, limit: Option<f64>) -> Line<'static> {
        let count = self.report.reported(id);
        self.draw(
            name,
            self.report.amount(id),
            crate::nutrition::nutrient_unit(id),
            goal,
            limit,
            count > 0 && count < self.report.entries,
        )
    }

    fn draw(
        &self,
        name: &str,
        amount: Option<f64>,
        unit: &str,
        goal: Option<f64>,
        limit: Option<f64>,
        partial: bool,
    ) -> Line<'static> {
        let pct = amount
            .zip(goal.filter(|g| *g > 0.0))
            .map(|(v, g)| v / g * 100.0);
        let color = match (amount, limit) {
            (Some(value), Some(max)) if value > max => self.theme.danger,
            _ => pct
                .map(|p| {
                    self.theme
                        .nutrient_color(p, amount.unwrap_or_default(), limit)
                })
                .unwrap_or(self.theme.fg_dim),
        };
        let amount = match amount {
            None => "—".to_owned(),
            Some(0.0) => format!("0{unit}"),
            Some(v) if v >= 1000.0 => format!("{v:.0}{unit}"),
            Some(v) if v >= 1.0 => format!("{v:.1}{unit}"),
            Some(v) if v > 0.0 && v < 0.01 => format!("<0.01{unit}"),
            Some(v) => format!("{v:.2}{unit}"),
        };
        let status = match pct {
            Some(p) => format!("{:.0}%", if p < 100.0 { p.round().min(99.0) } else { p }),
            None => "—".to_owned(),
        };
        let name_w = self.name_width;
        let short = if name.chars().count() > name_w {
            format!("{}…", name.chars().take(name_w - 1).collect::<String>())
        } else {
            name.to_owned()
        };
        let amount = format!("{amount:>9}");
        // Some of the day's foods have no value, so the real total is higher.
        let more = if partial { "+?" } else { "  " };
        let status = format!(" {status:>4}");
        let bar_len = self
            .width
            .saturating_sub(name_w + 2 + amount.width() + more.len() + status.width());
        let filled = ((pct.unwrap_or_default() / 100.0).clamp(0.0, 1.0) * bar_len as f64) as usize;
        Line::from(vec![
            Span::styled(
                format!(" {short:<name_w$} "),
                Style::default().fg(self.theme.fg),
            ),
            Span::styled("━".repeat(filled), Style::default().fg(color)),
            Span::styled(
                "─".repeat(bar_len - filled),
                Style::default().fg(self.theme.border),
            ),
            Span::styled(amount, Style::default().fg(color)),
            Span::styled(more, Style::default().fg(self.theme.fg_dim)),
            Span::styled(status, Style::default().fg(color)),
        ])
    }
}

fn render_rename_meal(f: &mut Frame, app: &App, area: Rect) {
    let width = 40u16.min(area.width);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = area.height / 2;
    let overlay = Rect::new(x, y, width, 3);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Rename Meal ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let visible = create_food::tail(&app.input_buffer, inner.width.saturating_sub(1) as usize);
    let input = Paragraph::new(format!("{visible}▏")).style(
        Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD),
    );
    f.render_widget(input, inner);

    let cursor_x = inner.x + visible.width() as u16;
    if cursor_x < inner.x + inner.width {
        f.set_cursor_position((cursor_x, inner.y));
    }
}

/// The frame of a one-line editor, for drawing it and for clicks beside it.
pub(crate) fn field_rect(mode: InputMode, area: Rect) -> Option<Rect> {
    let middle = area.height / 2;
    let (width, y, height) = match mode {
        InputMode::NoteInput => (60.min(area.width.saturating_sub(4)), area.height / 3, 4),
        InputMode::SleepInput => (40, middle, 4),
        InputMode::QuickCalories => (40, middle, 3),
        InputMode::WeightInput => (36, middle, 3),
        InputMode::BodyFatInput => (32, middle, 3),
        _ => return None,
    };
    let width = width.min(area.width);
    Some(Rect::new((area.width - width) / 2, y, width, height))
}

/// The open unit list, which hangs below the weight editor.
pub(crate) fn weight_unit_rect(app: &App, area: Rect) -> Option<Rect> {
    let field = field_rect(app.input_mode, area)?;
    let x = field.x + 7 + app.input_buffer.len() as u16;
    let open = app.input_mode == InputMode::WeightInput && app.weight_unit_open;
    open.then(|| Rect::new(x, field.y + 2, 7, 4))
}

fn render_weight_overlay(f: &mut Frame, app: &App, area: Rect) {
    let Some(overlay) = field_rect(InputMode::WeightInput, area) else {
        return;
    };
    let unit = if app.weight_unit_kg { "kg" } else { "lbs" };

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Log Weight ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let input_style = if app.weight_unit_focus {
        Style::default().fg(app.theme.accent)
    } else {
        Style::default()
            .fg(app.theme.accent)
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
            format!(" {}{} ", app.input_buffer, cursor_char),
            input_style,
        ),
        Span::raw(" "),
        Span::styled(format!(" {} ▾ ", unit), btn_style),
    ]);
    popup::number_and_unit(app, inner, &line, None);
    f.render_widget(Paragraph::new(line), inner);

    // Unit dropdown overlay
    if let Some(dd_area) = weight_unit_rect(app, area) {
        let opts = ["kg", "lbs"];
        clear(f, app, dd_area);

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
        render_rows(f, app, dd_inner, 0, dd_lines);
    }
}

fn render_body_fat_overlay(f: &mut Frame, app: &App, area: Rect) {
    let Some(overlay) = field_rect(InputMode::BodyFatInput, area) else {
        return;
    };

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Log Body Fat ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let input_style = Style::default()
        .fg(app.theme.accent)
        .add_modifier(Modifier::BOLD);
    let unit_style = Style::default().fg(app.theme.fg_dim);

    let line = Line::from(vec![
        Span::styled(format!(" {}_ ", app.input_buffer), input_style),
        Span::styled(" % ", unit_style),
    ]);
    f.render_widget(Paragraph::new(line), inner);
}

fn render_sleep_overlay(f: &mut Frame, app: &App, area: Rect) {
    let Some(overlay) = field_rect(InputMode::SleepInput, area) else {
        return;
    };

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Log Sleep ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let lines = vec![
        Line::from(vec![
            Span::styled(" Time:  ", Style::default().fg(app.theme.fg)),
            Span::styled(
                format!("{}▏", app.input_buffer),
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        // The field takes both forms; say so, because "7:30" is the one
        // people reach for and it used to be silently rejected.
        Line::from(Span::styled(
            " 7.5 or 7:30",
            Style::default().fg(app.theme.fg_dim),
        )),
    ];

    f.render_widget(Paragraph::new(lines), inner);

    let cursor_x = inner.x + 8 + app.input_buffer.len() as u16;
    if cursor_x < inner.x + inner.width {
        f.set_cursor_position((cursor_x, inner.y));
    }
}

fn render_note_overlay(f: &mut Frame, app: &App, area: Rect) {
    let Some(overlay) = field_rect(InputMode::NoteInput, area) else {
        return;
    };

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Daily Note ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let visible = create_food::tail(&app.input_buffer, inner.width.saturating_sub(5) as usize);
    let lines = vec![Line::from(vec![
        Span::styled(" 📝 ", Style::default().fg(app.theme.fg)),
        Span::styled(
            format!("{visible}▏"),
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
    ])];

    f.render_widget(Paragraph::new(lines), inner);

    let cursor_x = inner.x + 4 + visible.width() as u16;
    if cursor_x < inner.x + inner.width {
        f.set_cursor_position((cursor_x, inner.y));
    }
}

fn render_activity_overlay(f: &mut Frame, app: &App, area: Rect) {
    // Layout constants
    const PAD_X: u16 = 4; // padding inside the border, left/right
    const LABEL_W: usize = 8; // "Name" / "Burned" column width
    const VALUE_W: usize = 28; // editable text-field width
    const CHECKBOX_TEXT: &str = "Include in today's calorie total";

    let editing = app.editing_activity.is_some();
    let title = if editing {
        " Edit Activity "
    } else {
        " Log Activity "
    };

    // Width: enough to fit the longest content row + padding on both sides
    let content_w = (LABEL_W + 2 + VALUE_W + 5) // "Name    " + value + " kcal"
        .max(4 + CHECKBOX_TEXT.len())            // "[x] " + text
        .max(title.len() + 4)                    // title with padding
        as u16;
    let width = (content_w + PAD_X * 2 + 2).min(area.width.saturating_sub(4));

    // Height: 1 top border + 1 blank + 2 fields + 1 blank + 1 checkbox + 1 blank + 1 buttons + 1 blank + 1 bottom = 10
    let height = 10u16.min(area.height.saturating_sub(2));

    let x = (area.width.saturating_sub(width)) / 2;
    let y = area.height.saturating_sub(height) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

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

    let focus = app.activity_input_focus;
    let on_name = focus == 0;
    let on_kcal = focus == 1;
    let on_inc = focus == 2;
    let on_cancel = focus == 3;
    let on_done = focus == 4;

    let label_style = Style::default().fg(app.theme.fg);
    let label_focused = Style::default()
        .fg(app.theme.fg)
        .add_modifier(Modifier::BOLD);
    let value_style = Style::default()
        .fg(app.theme.accent)
        .add_modifier(Modifier::BOLD);
    let value_dim = Style::default().fg(app.theme.fg_dim);
    let placeholder_style = Style::default().fg(app.theme.fg_dim);

    let pad_left = " ".repeat(PAD_X as usize);

    // ── Field row helper ──
    let field_row =
        |label: &str, buf: &str, placeholder: &str, suffix: &str, focused: bool| -> Line<'static> {
            let label_text = format!("{:<width$}", label, width = LABEL_W);
            let value_text = if focused {
                format!("{}▏", buf)
            } else if buf.is_empty() {
                placeholder.to_string()
            } else {
                buf.to_string()
            };
            let lstyle = if focused { label_focused } else { label_style };
            let vstyle = if focused {
                value_style
            } else if buf.is_empty() {
                placeholder_style
            } else {
                value_dim
            };
            Line::from(vec![
                Span::styled(pad_left.clone(), lstyle),
                Span::styled(label_text, lstyle),
                Span::styled(value_text, vstyle),
                Span::styled(suffix.to_string(), label_style),
            ])
        };

    let room = inner.width as usize - PAD_X as usize - LABEL_W - 1;
    let visible = create_food::tail(&app.activity_input_name, room);
    let name_line = field_row(
        "Name",
        if on_name {
            visible
        } else {
            &app.activity_input_name
        },
        "—",
        "",
        on_name,
    );
    let kcal_line = field_row(
        "Burned",
        &app.activity_input_kcal_buf,
        "—",
        " kcal",
        on_kcal,
    );

    // Include checkbox row
    let included = app.activity_input_included;
    let mark = if included { "[x]" } else { "[ ]" };
    let mark_style = if included {
        Style::default()
            .fg(app.theme.good)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(app.theme.fg_dim)
    };
    let inc_label_style = if on_inc { label_focused } else { label_style };
    let include_line = Line::from(vec![
        Span::styled(pad_left.clone(), inc_label_style),
        Span::styled(mark, mark_style),
        Span::styled(format!(" {}", CHECKBOX_TEXT), inc_label_style),
    ]);

    // ── Buttons row: [ Cancel ]  [ Done ] right-aligned ──
    let cancel_label = "[ Cancel ]";
    let done_label = "[ Done ]";
    let cancel_style = if on_cancel {
        app.theme.selected().add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(app.theme.fg_dim)
    };
    let done_style = if on_done {
        app.theme.selected().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD)
    };
    // Right-align: pad_right + buttons
    let buttons_text_w = cancel_label.len() + 4 + done_label.len();
    let inner_w = inner.width as usize;
    let right_pad = inner_w.saturating_sub(buttons_text_w + PAD_X as usize);
    let button_line = Line::from(vec![
        Span::styled(" ".repeat(right_pad), label_style),
        Span::styled(cancel_label, cancel_style),
        Span::styled("    ", label_style),
        Span::styled(done_label, done_style),
    ]);

    {
        let mut drawn = app.popup.borrow_mut();
        for (field, line) in [1, 2, 4].into_iter().enumerate() {
            drawn.add(line_at(inner, line), Hit::Row(field));
        }
        let buttons = line_at(inner, 6);
        let cancel = right_pad as u16;
        let done = cancel + cancel_label.len() as u16 + 4;
        for (field, x, label) in [(3, cancel, cancel_label), (4, done, done_label)] {
            let button = Rect::new(inner.x + x, buttons.y, label.len() as u16, buttons.height);
            drawn.add(button.intersection(inner), Hit::Row(field));
        }
    }

    let blank = Line::from("");
    let lines = vec![
        blank.clone(),
        name_line,
        kcal_line,
        blank.clone(),
        include_line,
        blank.clone(),
        button_line,
    ];
    f.render_widget(Paragraph::new(lines), inner);

    // Place the terminal cursor in the focused text field
    let value_x_offset = inner.x + PAD_X + LABEL_W as u16;
    if on_name {
        let cx = value_x_offset + visible.width() as u16;
        if cx < inner.x + inner.width {
            f.set_cursor_position((cx, inner.y + 1));
        }
    } else if on_kcal {
        let cx = value_x_offset + app.activity_input_kcal_buf.width() as u16;
        if cx < inner.x + inner.width {
            f.set_cursor_position((cx, inner.y + 2));
        }
    }
}

fn render_activity_catalog_overlay(f: &mut Frame, app: &App, area: Rect) {
    use ratatui::widgets::{List, ListItem, ListState};

    // Modal sizing — wide enough for the longest activity description
    // ("Stationary cycling, very vigorous, 161–200 W" ≈ 47 chars) + chrome.
    let width = 70u16.min(area.width.saturating_sub(2));
    let height = 22u16.min(area.height.saturating_sub(2));
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let popup = Rect {
        x,
        y,
        width,
        height,
    };

    clear(f, app, popup);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(ratatui::widgets::BorderType::Plain)
        .title(" Search activities ")
        .style(Style::default().bg(app.theme.bg).fg(app.theme.fg));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    // Layout: search row (1) + filter hint (1) + spacer (1) + list (rest-4) + duration (1) + preview (1) + hint (1)
    let typed = crate::app::typed_whole(&app.catalog_duration_buf, numbers::ACTIVITY_MINUTES);
    let dur = typed.ok().flatten().map(i64::from);
    let weight = app
        .drawn(app.db.last_weight(app.selected_date))
        .map(|(_, w, _)| w);
    let preview_kcal = app
        .catalog_results
        .get(app.catalog_pick_idx)
        .zip(dur)
        .map(|(cat, dur)| crate::activities::kcal_from_met(cat.met, weight, dur));

    // Search line
    let search_caret = if app.catalog_focus == 0 { "▌" } else { "" };
    let search_line = Line::from(vec![
        Span::styled("Search: ", Style::default().fg(app.theme.fg_dim)),
        Span::styled(
            format!("{}{}", app.catalog_query, search_caret),
            Style::default().fg(app.theme.fg),
        ),
    ]);
    let search_rect = Rect {
        x: inner.x,
        y: inner.y,
        width: inner.width,
        height: 1,
    };
    f.render_widget(Paragraph::new(search_line), search_rect);
    if app.catalog_focus != 0 {
        app.popup.borrow_mut().add(search_rect, KeyCode::Left);
    }

    // Result count + (when something went wrong) a diagnostic line
    // so the user can see why the list is empty. No mid-modal log
    // window — `catalog_diag` is set inside try_pull_activity_catalog
    // and is empty in the happy path.
    let count_text = if app.catalog_diag.is_empty() {
        format!("{} result(s)", app.catalog_results.len())
    } else {
        format!(
            "{} result(s) · {}",
            app.catalog_results.len(),
            app.catalog_diag
        )
    };
    let count_color = if app.catalog_diag.is_empty() {
        app.theme.fg_dim
    } else {
        app.theme.warning
    };
    let count_line = Line::from(Span::styled(count_text, Style::default().fg(count_color)));
    let count_rect = Rect {
        x: inner.x,
        y: inner.y + 1,
        width: inner.width,
        height: 1,
    };
    f.render_widget(Paragraph::new(count_line), count_rect);

    // Results list
    let list_height = inner.height.saturating_sub(7);
    let list_rect = Rect {
        x: inner.x,
        y: inner.y + 2,
        width: inner.width,
        height: list_height,
    };
    let items: Vec<ListItem> = app
        .catalog_results
        .iter()
        .map(|a| {
            let label = format!(
                "{}  ({}, MET {})",
                a.name,
                crate::activities::category_label(&a.category),
                a.met,
            );
            ListItem::new(label)
        })
        .collect();
    // The rows stay where they are as long as the chosen one is in view, so a
    // second click lands on the row that the first one chose.
    let rows = app.catalog_results.len();
    let visible = usize::from(list_height);
    let top = popup::top(app, app.catalog_pick_idx, rows, visible);
    let mut list_state = ListState::default().with_offset(top);
    if !app.catalog_results.is_empty() {
        list_state.select(Some(app.catalog_pick_idx));
    }
    for (line, row) in (top..rows).take(visible).enumerate() {
        let line = line_at(list_rect, line);
        app.popup.borrow_mut().add(line, Hit::Row(row));
    }
    let highlight = if app.catalog_focus == 0 {
        app.theme.selected()
    } else {
        Style::default().fg(app.theme.fg_dim)
    };
    let list = List::new(items).highlight_style(highlight);
    f.render_stateful_widget(list, list_rect, &mut list_state);

    // Duration row
    let dur_caret = if app.catalog_focus == 1 { "▌" } else { "" };
    let dur_line = Line::from(vec![
        Span::styled("Duration: ", Style::default().fg(app.theme.fg_dim)),
        Span::styled(
            format!("{}{}", app.catalog_duration_buf, dur_caret),
            Style::default().fg(if app.catalog_focus == 1 {
                app.theme.fg
            } else {
                app.theme.fg_dim
            }),
        ),
        Span::styled(" min", Style::default().fg(app.theme.fg_dim)),
    ]);
    let dur_rect = Rect {
        x: inner.x,
        y: inner.y + 2 + list_height + 1,
        width: inner.width,
        height: 1,
    };
    f.render_widget(Paragraph::new(dur_line), dur_rect);
    if app.catalog_focus == 0 {
        app.popup.borrow_mut().add(dur_rect, KeyCode::Enter);
    }

    // Preview row
    let preview_text = match preview_kcal {
        Some(k) => format!(
            "Preview: -{} kcal  (weight: {})",
            k,
            match weight {
                Some(w) if w > 0.0 => format!("{:.0} kg", w),
                _ => format!("{} kg default", crate::activities::DEFAULT_WEIGHT_KG as i64),
            },
        ),
        None => "Preview: —".to_string(),
    };
    let preview_line = Line::from(Span::styled(
        preview_text,
        Style::default().fg(app.theme.good),
    ));
    let preview_rect = Rect {
        x: inner.x,
        y: dur_rect.y + 1,
        width: inner.width,
        height: 1,
    };
    f.render_widget(Paragraph::new(preview_line), preview_rect);

    // Hint row
    let hint = match app.catalog_focus {
        0 => "↑↓ pick  PgUp/PgDn jump  Enter → duration  Esc cancel",
        _ => "Number keys edit min  Enter save  ←/↑ back to results  Esc cancel",
    };
    let hint_line = Line::from(Span::styled(hint, Style::default().fg(app.theme.fg_dim)));
    let hint_rect = Rect {
        x: inner.x,
        y: preview_rect.y + 1,
        width: inner.width,
        height: 1,
    };
    popup::hints(app, hint_rect, &hint_line);
    f.render_widget(Paragraph::new(hint_line), hint_rect);
}

fn render_add_meal(f: &mut Frame, app: &App, area: Rect) {
    let width = 40u16.min(area.width);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = area.height / 2;
    let overlay = Rect::new(x, y, width, 3);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " New Meal Name ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let visible = create_food::tail(&app.input_buffer, inner.width.saturating_sub(1) as usize);
    let input = Paragraph::new(format!("{visible}▏")).style(
        Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD),
    );
    f.render_widget(input, inner);

    let cursor_x = inner.x + visible.width() as u16;
    if cursor_x < inner.x + inner.width {
        f.set_cursor_position((cursor_x, inner.y));
    }
}

fn render_calendar(f: &mut Frame, app: &App, area: Rect) {
    use chrono::{Datelike, NaiveDate};

    let view = app.calendar_view_date;
    let today = chrono::Local::now().date_naive();

    // Calendar dimensions: 7 cols * 4 chars + borders = 30 wide, ~11 tall
    let width = 30u16.min(area.width);
    let height = 11u16.min(area.height);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let title = format!(" {} {} ", view.format("%B"), view.year());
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

    if inner.height == 0 || inner.width == 0 {
        return;
    }

    // Get dates with entries for this month
    let first_of_month = NaiveDate::from_ymd_opt(view.year(), view.month(), 1).unwrap();
    let last_day = crate::app::days_in_month(view.year(), view.month());
    let last_of_month = NaiveDate::from_ymd_opt(view.year(), view.month(), last_day).unwrap();
    let read = app.db.dates_with_entries(first_of_month, last_of_month);
    let unreadable = read.is_err();
    let entry_dates: std::collections::HashSet<NaiveDate> = app.drawn(read).into_iter().collect();

    let mut lines: Vec<Line> = Vec::new();

    // Month nav line: ◀  Month Year  ▶
    lines.push(Line::from(vec![
        Span::styled(" ◀", Style::default().fg(app.theme.fg_dim)),
        Span::styled(
            format!(
                "{:^width$}",
                format!("{} {}", view.format("%B"), view.year()),
                width = (inner.width as usize).saturating_sub(4)
            ),
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("▶ ", Style::default().fg(app.theme.fg_dim)),
    ]));

    // Day-of-week header
    lines.push(Line::from(Span::styled(
        " Mo Tu We Th Fr Sa Su ",
        Style::default().fg(app.theme.fg_dim),
    )));

    // Without their marks, the days would look like days without food.
    if unreadable {
        lines.push(Line::from(app.read_error().unwrap_or_default()));
        let text = Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: false });
        return f.render_widget(text, inner);
    }

    // Calendar grid
    let start_weekday = first_of_month.weekday().num_days_from_monday() as usize;

    let mut week_spans: Vec<Span> = vec![Span::raw(" ")];
    // Pad leading empty cells
    for _ in 0..start_weekday {
        week_spans.push(Span::raw("   "));
    }

    for day in 1..=last_day {
        let date = NaiveDate::from_ymd_opt(view.year(), view.month(), day).unwrap();
        let weekday_idx = date.weekday().num_days_from_monday() as usize;
        let is_selected = date == view;
        let is_today = date == today;
        let is_current = date == app.selected_date;
        let has_entries = entry_dates.contains(&date);

        let day_str = format!("{:>2}", day);

        let style = if is_selected {
            app.theme.selected().add_modifier(Modifier::BOLD)
        } else if is_current {
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD)
        } else if is_today {
            Style::default()
                .fg(app.theme.good)
                .add_modifier(Modifier::BOLD)
        } else if has_entries {
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::UNDERLINED)
        } else {
            Style::default().fg(app.theme.fg_dim)
        };

        week_spans.push(Span::styled(day_str, style));
        week_spans.push(Span::raw(" "));

        if weekday_idx == 6 || day == last_day {
            lines.push(Line::from(week_spans));
            week_spans = vec![Span::raw(" ")];
        }
    }

    let visible: Vec<Line> = lines.into_iter().take(inner.height as usize).collect();
    f.render_widget(Paragraph::new(visible), inner);
}

fn render_calendar_month_picker(f: &mut Frame, app: &App, area: Rect) {
    use chrono::Datelike;
    let months = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];

    let width = 20u16.min(area.width);
    let height = 14u16.min(area.height); // 12 months + 2 borders
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Month ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let lines: Vec<Line> = months
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let is_selected = i as u32 == app.calendar_month_cursor;
            let is_current = (i as u32 + 1) == app.calendar_view_date.month();
            let cursor = if is_selected { "▸ " } else { "  " };
            let style = if is_selected {
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else if is_current {
                Style::default().fg(app.theme.fg)
            } else {
                Style::default().fg(app.theme.fg_dim)
            };
            Line::from(Span::styled(format!("{}{}", cursor, name), style))
        })
        .collect();

    render_rows(f, app, inner, 0, lines);
}

/// The years above the chosen one in the list of years.
pub(crate) const YEARS_BEFORE: i32 = 4;

fn render_calendar_year_picker(f: &mut Frame, app: &App, area: Rect) {
    use chrono::Datelike;
    let current_year = app.calendar_year_cursor;
    let range_start = current_year - YEARS_BEFORE;
    let range_end = current_year + 4;

    let width = 14u16.min(area.width);
    let height = 11u16.min(area.height); // 9 years + 2 borders
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Year ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let lines: Vec<Line> = (range_start..=range_end)
        .map(|yr| {
            let is_selected = yr == current_year;
            let is_current = yr == app.calendar_view_date.year();
            let cursor = if is_selected { "▸ " } else { "  " };
            let style = if is_selected {
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else if is_current {
                Style::default().fg(app.theme.fg)
            } else {
                Style::default().fg(app.theme.fg_dim)
            };
            Line::from(Span::styled(format!("{}{}", cursor, yr), style))
        })
        .collect();

    render_rows(f, app, inner, 0, lines);
}

/// `s` cut to at most `max` columns, ending in "…" when cut. Cuts
/// between chars, never inside one: food names are user-typed or
/// imported and may be accented or CJK.
pub fn truncate_str(s: &str, max: usize) -> String {
    if s.width() <= max {
        s.to_string()
    } else {
        let mut w = 0;
        let mut end = 0;
        for (i, ch) in s.char_indices() {
            let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
            if w + cw >= max {
                break;
            }
            w += cw;
            end = i + ch.len_utf8();
        }
        format!("{}…", &s[..end])
    }
}

fn render_nutrient_tooltip(f: &mut Frame, app: &App, hover: &HoverNutrient, area: Rect) {
    use crate::nutrition::target_text;

    let breakdown = &hover.breakdown;
    let total: f64 = breakdown.iter().map(|(_, a)| a).sum();

    // Build tooltip content
    let max_entries = 10;
    let entries: Vec<_> = breakdown
        .iter()
        .filter(|(_, a)| *a > 0.0)
        .take(max_entries)
        .collect();

    // Look up RDA/UL for this nutrient. We always render an RDA/UL line
    // (falling back to "No RDA/UL set") so every nutrient — even ones
    // without targets or intake — has a visible hover tooltip.
    let profile = app.drawn(app.db.get_profile());
    let sex = profile.sex.as_deref().unwrap_or("male");
    let age = profile.age.unwrap_or(30);
    let budget = app.budget_on(app.selected_date, &profile);
    let rda_target = app
        .cached_targets()
        .effective_on(hover.nutrient_id, sex, age, budget);

    // Calculate tooltip dimensions
    let max_name_len = entries
        .iter()
        .map(|(n, _)| n.len().min(24))
        .max()
        .unwrap_or(10);
    let breakdown_w = if entries.is_empty() {
        18
    } else {
        max_name_len + 20
    };

    // Measure RDA/UL line width: " RDA 1500mg  UL 2300mg" or " No RDA/UL set"
    let rda_line_w = if let Some(ref t) = rda_target {
        let mut w = 1; // leading space
        if let Some(rda) = t.rda {
            w += 4 + format!("{}{}", target_text(rda), hover.unit).len();
        }
        if let Some(ul) = t.ul {
            if t.rda.is_some() {
                w += 2;
            }
            w += 3 + format!("{}{}", target_text(ul), hover.unit).len();
        }
        if t.rda.is_none() && t.ul.is_none() {
            w += 13;
        } // "No RDA/UL set"
        w
    } else {
        1 + 13 // " No RDA/UL set"
    };

    let report = app.drawn(app.db.nutrient_report(app.selected_date));
    let known = report.reported(hover.nutrient_id);
    let missing = (known > 0 && known < report.entries).then(|| {
        format!(
            " No value from {} of {} entries",
            report.entries - known,
            report.entries
        )
    });

    let title_w = hover.name.len() + 3; // " Name " + border
    let missing_w = missing.as_ref().map_or(0, String::len);
    let content_w = breakdown_w.max(rda_line_w).max(title_w).max(missing_w);
    let tooltip_w = (content_w + 2).min(52) as u16; // +2 for borders
    let sep_lines = if !entries.is_empty() { 1 } else { 0 };
    let rda_lines = 1; // always rendered
    let no_data_line = if entries.is_empty() { 1 } else { 0 };
    let missing_lines = usize::from(missing.is_some());
    let tooltip_h =
        (entries.len() + no_data_line + missing_lines + sep_lines + rda_lines + 2) as u16;

    // Position: anchored to the mouse cursor, tooltip to the left and below
    let x = hover.screen_x.saturating_sub(tooltip_w);
    let y_below = hover.screen_y + 1;
    let y = if y_below + tooltip_h <= area.height {
        y_below
    } else {
        hover.screen_y.saturating_sub(tooltip_h)
    };

    let tooltip_area = Rect::new(x, y, tooltip_w, tooltip_h);
    clear(f, app, tooltip_area);

    let block = Block::default()
        .title(Span::styled(
            format!(" {} ", hover.name),
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.border));

    let inner = block.inner(tooltip_area);
    f.render_widget(block, tooltip_area);

    let mut tooltip_lines: Vec<Line> = Vec::new();
    let inner_w = inner.width as usize;

    for (name, amount) in &entries {
        let pct = *amount / total * 100.0;
        let display_name = truncate_str(name, inner_w.saturating_sub(16));

        let value_str = if *amount >= 1000.0 {
            format!("{:.0}{}", amount, hover.unit)
        } else if *amount >= 10.0 {
            format!("{:.1}{}", amount, hover.unit)
        } else {
            format!("{:.2}{}", amount, hover.unit)
        };
        let pct_str = format!("{:.0}%", pct);

        let name_w = inner_w.saturating_sub(value_str.len() + 7); // " name", " " and "100% "

        tooltip_lines.push(Line::from(vec![
            Span::styled(
                format!(" {:<width$}", display_name, width = name_w),
                Style::default().fg(app.theme.fg),
            ),
            Span::styled(
                format!("{:>w$} ", value_str, w = value_str.len()),
                Style::default().fg(app.theme.fg_dim),
            ),
            Span::styled(
                format!("{:>4}", pct_str),
                Style::default().fg(app.theme.accent),
            ),
        ]));
    }

    // "No intake" line when breakdown is empty
    if entries.is_empty() {
        tooltip_lines.push(Line::from(Span::styled(
            if report.amount(hover.nutrient_id).is_some() {
                " Reported zero"
            } else {
                " No data today"
            },
            Style::default().fg(app.theme.fg_dim),
        )));
    }

    if let Some(missing) = missing {
        tooltip_lines.push(Line::styled(missing, app.theme.fg_dim));
    }

    // RDA/UL summary line — always rendered. If the nutrient has no
    // target configured at all, show "No RDA/UL set" so the hover still
    // has meaningful content.
    if !entries.is_empty() {
        let iw = inner.width as usize;
        tooltip_lines.push(Line::from(Span::styled(
            "─".repeat(iw),
            Style::default().fg(app.theme.border),
        )));
    }
    let mut parts: Vec<Span> = vec![Span::raw(" ")];
    match rda_target {
        Some(target) => {
            if let Some(rda) = target.rda {
                parts.push(Span::styled("RDA ", Style::default().fg(app.theme.fg_dim)));
                parts.push(Span::styled(
                    format!("{}{}", target_text(rda), hover.unit),
                    Style::default()
                        .fg(app.theme.good)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            if let Some(ul) = target.ul {
                if target.rda.is_some() {
                    parts.push(Span::raw("  "));
                }
                parts.push(Span::styled("UL ", Style::default().fg(app.theme.fg_dim)));
                parts.push(Span::styled(
                    format!("{}{}", target_text(ul), hover.unit),
                    Style::default()
                        .fg(app.theme.warning)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            if target.rda.is_none() && target.ul.is_none() {
                parts.push(Span::styled(
                    "No RDA/UL set",
                    Style::default().fg(app.theme.fg_dim),
                ));
            }
        }
        None => {
            parts.push(Span::styled(
                "No RDA/UL set",
                Style::default().fg(app.theme.fg_dim),
            ));
        }
    }
    tooltip_lines.push(Line::from(parts));

    f.render_widget(Paragraph::new(tooltip_lines), inner);
}

fn render_description_tooltip(f: &mut Frame, app: &App, hover: &HoverDescription, area: Rect) {
    use crate::nutrition;

    // Always render, even when the nutrient has no description — the
    // fallback text itself becomes the tooltip body so every entry in
    // the nutrients view is hoverable.
    let desc = nutrition::nutrient_description(hover.nutrient_id);

    // Word-wrap description to fit tooltip width
    let tooltip_w = 52u16;
    let inner_w = (tooltip_w - 2) as usize; // borders
    let wrapped = wrap_words(desc, inner_w - 2); // a space on each side

    let tooltip_h = (wrapped.len() + 2) as u16; // +2 for borders

    // Position: below the cursor, shift left if near right edge
    let x = if hover.screen_x + tooltip_w <= area.width {
        hover.screen_x
    } else {
        area.width.saturating_sub(tooltip_w)
    };
    let y_below = hover.screen_y + 1;
    let y = if y_below + tooltip_h <= area.height {
        y_below
    } else {
        hover.screen_y.saturating_sub(tooltip_h)
    };

    let tooltip_area = Rect::new(x, y, tooltip_w, tooltip_h);
    clear(f, app, tooltip_area);

    let block = Block::default()
        .title(Span::styled(
            format!(" {} ", hover.name),
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.border));

    let inner = block.inner(tooltip_area);
    f.render_widget(block, tooltip_area);

    let lines: Vec<Line> = wrapped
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

/// Greedy word-wrap. Splits `text` on whitespace and packs words into
/// lines no wider than `max_width`. A single word longer than the
/// budget gets its own line and overflows visibly — that's intentional
/// (truncation would hide the offending content). Returns at least
/// one line for non-empty input, even if `max_width` is too small.
pub(crate) fn wrap_words(text: &str, max_width: usize) -> Vec<String> {
    let max = max_width.max(1);
    let mut out: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if line.is_empty() {
            line = word.to_string();
        } else if line.width() + 1 + word.width() <= max {
            line.push(' ');
            line.push_str(word);
        } else {
            out.push(line);
            line = word.to_string();
        }
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

#[cfg(test)]
mod sidebar_name_tests {
    use super::sidebar_name;
    use crate::nutrition::{MINERAL_NUTRIENTS, VITAMIN_NUTRIENTS};

    /// Regression: every nutrient listed in the diary sidebar's vitamin
    /// and mineral arrays MUST have a non-"Unknown" entry in
    /// [`sidebar_name`]. Pre-fix, Biotin (B7) and Iodine were in the
    /// display lists but missing from the match, so both rendered as
    /// the literal string "Unknown" in the diary side panel — fine on
    /// the nutrients tab and all other surfaces, broken only there.
    ///
    /// Whenever a nutrient is added to VITAMIN_NUTRIENTS or
    /// MINERAL_NUTRIENTS the corresponding short label has to land
    /// here too; this test fails loudly if anyone forgets.
    #[test]
    fn sidebar_name_covers_every_displayed_vitamin_and_mineral() {
        let mut missing: Vec<i64> = Vec::new();
        for &(id, full_name) in VITAMIN_NUTRIENTS {
            if sidebar_name(id) == "Unknown" {
                missing.push(id);
                eprintln!("sidebar_name missing for vitamin id={id} ({full_name})");
            }
        }
        for &(id, full_name) in MINERAL_NUTRIENTS {
            if sidebar_name(id) == "Unknown" {
                missing.push(id);
                eprintln!("sidebar_name missing for mineral id={id} ({full_name})");
            }
        }
        assert!(
            missing.is_empty(),
            "sidebar_name fell through to \"Unknown\" for ids: {:?}. \
             Add explicit short-label arms to sidebar_name in src/ui/mod.rs.",
            missing,
        );
    }
}

#[cfg(test)]
mod coverage_tests {
    use super::*;

    #[test]
    fn unknown_zero_partial_rounding_and_limits_are_distinct() {
        let theme = crate::theme::Theme::by_index(0);
        let bars = NutrientBars {
            name_width: 13,
            width: 40,
            theme: &theme,
            report: &Default::default(),
        };
        let row = |value, goal, partial| bars.draw("Test", value, "g", goal, Some(100.0), partial);
        let color = |line: &Line| line.spans.last().unwrap().style.fg;
        assert!(!row(None, Some(10.0), false).to_string().contains("0g"));
        assert!(row(Some(0.0), None, false).to_string().contains("0g"));
        assert!(row(Some(99.7), Some(100.0), false)
            .to_string()
            .contains("99%"));
        assert_eq!(color(&row(Some(101.0), None, false)), Some(theme.danger));

        // A total with missing values keeps its bar, percent and color.
        for (value, percent, fg) in [
            (5.0, "50%", theme.warning),
            (12.0, "120%", theme.good),
            (101.0, "1010%", theme.danger),
        ] {
            let (whole, part) = (
                row(Some(value), Some(10.0), false),
                row(Some(value), Some(10.0), true),
            );
            assert_eq!((color(&whole), color(&part)), (Some(fg), Some(fg)));
            assert_eq!(whole.spans[1], part.spans[1]);
            assert!(!whole.to_string().contains("+?"));
            assert!(part.to_string().contains("g+? "));
            assert!(part.to_string().contains(percent));
            assert_eq!(whole.width(), part.width());
        }
    }
}

#[cfg(test)]
mod wrap_tests {
    use super::wrap_words;

    #[test]
    fn empty_input_returns_empty() {
        assert!(wrap_words("", 20).is_empty());
        assert!(wrap_words("   ", 20).is_empty());
    }

    #[test]
    fn short_text_stays_on_one_line() {
        assert_eq!(wrap_words("hello world", 20), vec!["hello world"]);
    }

    #[test]
    fn wraps_at_word_boundary() {
        assert_eq!(
            wrap_words("Unknown food, please try again.", 16),
            vec!["Unknown food,", "please try", "again."],
        );
    }

    #[test]
    fn long_single_word_overflows_alone_on_its_line() {
        // A URL or other unbreakable token gets its own line — no
        // mid-word splitting (would scramble URLs/emails).
        assert_eq!(
            wrap_words("supercalifragilistic short", 10),
            vec!["supercalifragilistic", "short"],
        );
    }

    #[test]
    fn collapses_multiple_whitespace() {
        assert_eq!(wrap_words("a   b\t\tc", 10), vec!["a b c"],);
    }
}

#[cfg(test)]
mod search_scroll_tests {
    use super::*;

    fn app() -> App {
        let db = crate::db::Database::open_in_memory().unwrap();
        App::new(crate::config::Config::default(), db)
    }

    #[test]
    fn the_list_moves_only_when_the_chosen_food_would_leave_it() {
        let app = app();
        let down: Vec<_> = (0..=20).map(|at| search_top(&app, at, 20, 5)).collect();
        // The row below the foods keeps the last five in view.
        let mut expected = vec![0; 5];
        expected.extend(1..=15);
        expected.push(15);
        assert_eq!(down, expected);
        let up: Vec<_> = (0..20)
            .rev()
            .map(|at| search_top(&app, at, 20, 5))
            .collect();
        let mut expected = vec![15; 5];
        expected.extend((0..15).rev());
        assert_eq!(up, expected);
    }

    #[test]
    fn a_jump_or_a_new_search_brings_the_chosen_food_into_view() {
        let app = app();
        for (cursor, count, rows) in [
            (19, 20, 5),
            (0, 20, 5),
            (10, 20, 5),
            (3, 3, 5),
            (0, 1, 1),
            (7, 20, 1),
        ] {
            let top = search_top(&app, cursor, count, rows);
            let food = cursor.min(count - 1);
            assert!(
                (top..top + rows).contains(&food),
                "{cursor} of {count}: {top}"
            );
            assert!(
                top == 0 || top + rows <= count,
                "{cursor} of {count}: {top}"
            );
        }
    }

    #[test]
    fn nothing_to_show_starts_at_the_first_food() {
        let app = app();
        for (cursor, count, rows) in [(10, 20, 0), (0, 0, 0), (0, 0, 5)] {
            assert_eq!(search_top(&app, cursor, count, rows), 0);
        }
    }
}

#[cfg(test)]
mod create_food_tests {
    use super::*;
    use crate::app::{CreateFoodField, RecipeField, RecipeIngredient};

    pub(super) fn draw(app: &App, width: u16, height: u16) -> Vec<String> {
        let backend = ratatui::backend::TestBackend::new(width, height);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, app)).unwrap();
        let buf = terminal.backend().buffer();
        (0..height)
            .map(|y| (0..width).map(|x| buf[(x, y)].symbol()).collect())
            .collect()
    }

    #[test]
    fn creation_shortcuts_only_appear_inside_the_current_popup() {
        let db = crate::db::Database::open_in_memory().unwrap();
        let mut app = App::new(crate::config::Config::default(), db);
        for (mode, action) in [
            (InputMode::CreateFoodPicker, "Enter nutrition"),
            (InputMode::CreateFood, "Save food"),
            (InputMode::CreateFoodRecipe, "Save recipe"),
            (InputMode::RecipeSearch, "Add 100 g"),
        ] {
            app.input_mode = mode;
            for (width, height) in [(MIN_COLS, MIN_ROWS), (72, 23), (180, 48)] {
                let rows = draw(&app, width, height);
                let screen = rows.join("\n");
                assert_eq!(screen.matches("Esc").count(), 1, "{screen}");
                for hint in [action, "Esc"] {
                    assert!(
                        rows.iter()
                            .any(|r| r.contains(hint) && r.matches('│').count() >= 2),
                        "{screen}"
                    );
                }
                if height > 19 {
                    assert!(rows.last().unwrap().trim().is_empty());
                }
            }
        }
    }

    #[test]
    fn smallest_manual_dialog_preserves_units_cursor_feedback_and_footer() {
        let db = crate::db::Database::open_in_memory().unwrap();
        let mut app = App::new(crate::config::Config::default(), db);
        app.input_mode = InputMode::CreateFood;
        app.create_food_values[0] = format!("{}oats", "麥".repeat(40));
        let rows = draw(&app, MIN_COLS, MIN_ROWS);
        assert!(rows.iter().any(|r| r.contains("oats_") && r.ends_with('│')));
        app.create_food_field = CreateFoodField::Sodium;
        app.status_msg = Some("Enter a nonnegative number for Sodium".into());
        let large = draw(&app, 80, 24);
        assert_eq!(large.join("\n").matches("nonnegative").count(), 1);
        assert!(large.last().unwrap().trim().is_empty());
        let rows = draw(&app, MIN_COLS, MIN_ROWS);
        assert!(rows
            .iter()
            .any(|r| r.contains("Calories") && r.contains("kcal")));
        assert!(rows
            .iter()
            .any(|r| r.contains("▸ Sodium") && r.contains("mg")));
        let screen = rows.join("\n");
        for label in [
            "nonnegative",
            "First field",
            "Previous",
            "Save food",
            "Cancel",
        ] {
            assert_eq!(screen.matches(label).count(), 1, "{screen}");
        }
        assert!(rows
            .iter()
            .any(|r| r.contains("Tab / ↓") && r.contains("First field")));
        assert!(rows
            .iter()
            .any(|r| r.contains("Enter / F10") && r.contains("Save food")));
        assert!(!screen.contains("Next"));
    }

    #[test]
    fn template_picker_shows_scope_and_scrolls_to_the_selected_meal() {
        let mut app = App::new(
            crate::config::Config::default(),
            crate::db::Database::open_in_memory().unwrap(),
        );
        app.input_mode = InputMode::ApplyDayTemplate;
        app.day_templates = (0..=11)
            .map(|id| crate::db::DayTemplate {
                id,
                kind: if id == 11 { "meal" } else { "day" }.into(),
                name: format!("Template {id}"),
                is_default: false,
                entry_count: 1,
            })
            .collect();
        let day = draw(&app, MIN_COLS, MIN_ROWS).join("\n");
        assert!(day.contains("> Day") && day.contains("r = replace"));
        app.day_template_cursor = 11;
        let meal = draw(&app, MIN_COLS, MIN_ROWS).join("\n");
        assert!(meal.contains("> Meal Template 11"));
        assert!(!meal.contains("r = replace"));
    }

    #[test]
    fn short_recipe_window_keeps_the_edited_weight_and_hint_visible() {
        let db = crate::db::Database::open_in_memory().unwrap();
        let mut app = App::new(crate::config::Config::default(), db);
        app.input_mode = InputMode::RecipeAmount;
        app.recipe_field = RecipeField::Ingredients;
        app.recipe_ingredients = (1..=20)
            .map(|food_id| RecipeIngredient {
                food_id,
                food_name: format!("Ingredient {food_id}"),
                gram_weight: 100.0,
            })
            .collect();
        app.recipe_cursor = 19;
        app.recipe_servings = "4".into();
        app.input_buffer = "12.5".into();
        let rows = draw(&app, MIN_COLS, MIN_ROWS);
        assert!(rows.iter().any(|r| r.contains("Auto · 500 g")));
        assert!(rows
            .iter()
            .any(|r| r.contains("▸ Ingredient 20") && r.contains("12.5_ g")));
        assert!(rows
            .iter()
            .any(|r| r.contains("Esc") && r.contains("Cancel edit")));
        app.input_mode = InputMode::CreateFoodRecipe;
        app.recipe_field = RecipeField::ServingGrams;
        app.recipe_serving_grams = "45".into();
        let fixed = draw(&app, MIN_COLS, MIN_ROWS).join("\n");
        assert!(fixed.contains("Fixed weight") && fixed.contains("Calculate from ingredients"));
        assert!(fixed.contains("Auto · 500 g"));
        app.handle_key(crossterm::event::KeyCode::Delete.into());
        assert!(app.recipe_serving_grams.is_empty());
        app.recipe_field = RecipeField::Ingredients;
        app.status_msg = Some("Error: example".into());
        let rows = draw(&app, MIN_COLS, MIN_ROWS);
        for label in [
            "▸ Ingredient 20",
            "Error: example",
            "Edit grams",
            "Save recipe",
        ] {
            assert!(rows.iter().any(|r| r.contains(label)));
        }
    }
}

#[cfg(test)]
mod palette_tests {
    use super::*;
    use ratatui::style::Color;

    #[test]
    fn native_frames_follow_the_palette_including_popups() {
        let mut config = crate::config::Config::default();
        config.theme.preset = Some("terminal".into());
        let mut app = App::new(config, crate::db::Database::open_in_memory().unwrap());
        let backend = ratatui::backend::TestBackend::new(140, 48);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        for view in [View::Diary, View::Dashboard, View::Trends, View::Profile] {
            app.view = view;
            for mode in [InputMode::Normal, InputMode::Options, InputMode::Search] {
                app.input_mode = mode;
                terminal.draw(|f| render(f, &app)).unwrap();
                for cell in terminal.backend().buffer().content() {
                    for color in [cell.fg, cell.bg] {
                        assert!(!matches!(color, Color::Rgb(..) | Color::Indexed(16..)));
                    }
                }
            }
        }
        app.theme.bg = Color::Indexed(234);
        app.input_mode = InputMode::Options;
        terminal.draw(|f| render(f, &app)).unwrap();
        let buf = terminal.backend().buffer();
        assert_eq!(buf[(0, 0)].bg, app.theme.bg);
        let popup = app.popup.borrow().outer;
        assert_eq!(buf[(popup.x + 1, popup.y + 1)].bg, app.theme.bg);
    }
}

#[cfg(test)]
mod utf8_cut_tests {
    use super::truncate_str;
    use crate::app::{App, HoverNutrient, InputMode, View};
    use unicode_width::UnicodeWidthStr;

    // Custom foods and the MFP / LoseIt / Cronometer importers carry
    // user-typed names (the USDA catalog is ASCII). Cutting them by byte
    // index panicked whenever the cut fell inside a multi-byte char.
    const NAMES: &[&str] = &[
        "Soupe à l’oignon gratinée maison",
        "Pain perdu à la crème brûlée",
        "Mom’s crème fraîche épaisse entière de Normandie",
        "北京烤鸭配荷叶饼和甜面酱葱丝黄瓜条",
        "Gâteau 🍰 au chocolat noir, crème anglaise",
    ];

    #[test]
    fn truncate_str_cuts_between_chars_at_every_width() {
        for name in NAMES {
            for max in 1..=name.width() + 2 {
                let out = truncate_str(name, max);
                assert!(out.width() <= max, "{name:?} at {max}: {out:?}");
                if name.width() <= max {
                    assert_eq!(out, *name);
                } else {
                    assert!(out.ends_with('…'), "{out:?}");
                    assert!(name.starts_with(out.trim_end_matches('…')));
                }
            }
        }
    }

    #[test]
    fn truncate_str_examples() {
        assert_eq!(truncate_str("Apples, raw", 6), "Apple…");
        assert_eq!(truncate_str("Apples", 6), "Apples");
        assert_eq!(truncate_str("Crème fraîche", 6), "Crème…");
        // CJK chars are two columns wide.
        assert_eq!(truncate_str("北京烤鸭配荷叶饼", 7), "北京烤…");
    }

    #[test]
    fn nutrient_tooltip_renders_non_ascii_food_names() {
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_setting(crate::legal::ACK_SETTING_KEY, "2026-01-01T00:00:00")
            .unwrap();

        let mut app = App::new(crate::config::Config::default(), db);
        assert!(matches!(app.input_mode, InputMode::Normal));
        app.show_breakdown_tooltips = true;
        app.hover_nutrient = Some(HoverNutrient {
            nutrient_id: crate::nutrition::PROTEIN,
            name: "Protein".into(),
            unit: "g".into(),
            screen_x: 70,
            screen_y: 4,
            breakdown: NAMES.iter().map(|n| (n.to_string(), 12.0)).collect(),
        });
        for view in [View::Diary, View::Dashboard] {
            app.view = view;
            let backend = ratatui::backend::TestBackend::new(100, 40);
            let mut terminal = ratatui::Terminal::new(backend).unwrap();
            terminal.draw(|f| super::render(f, &app)).unwrap();
            let buf = terminal.backend().buffer();
            let rows: Vec<String> = (0..buf.area.height)
                .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect())
                .collect();
            // The tooltip is drawn, with the first two names cut.
            assert!(rows.iter().any(|r| r.contains("Soupe à l’oignon")));
            assert!(rows.iter().any(|r| r.contains("Pain perdu à la")));
        }
    }
}
