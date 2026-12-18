pub mod dashboard;
pub mod diary;
mod first_run;
pub mod help;
mod legal;
pub mod profile;
pub(crate) mod trends;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Tabs};
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, FlashTarget, HoverDescription, HoverNutrient, InputMode, View};

/// Format a large number with comma separators: 13324 → "13,324".
fn format_count(n: i64) -> String {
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
const MIN_COLS: u16 = 60;
const MIN_ROWS: u16 = 16;
/// Below this width, the diary nutrient sidebar is hidden to give the
/// diary entries more room.
const SIDEBAR_COLLAPSE_W: u16 = 100;

// Clear also resets a popup's colors, so restore the same canvas underneath it.
fn clear(f: &mut Frame, app: &App, area: Rect) {
    f.render_widget(Clear, area);
    f.buffer_mut().set_style(area, app.theme.base());
}

pub fn render(f: &mut Frame, app: &App) {
    let size = f.area();
    f.buffer_mut().set_style(size, app.theme.base());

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

            // On narrow terminals (< SIDEBAR_COLLAPSE_W), hide the
            // nutrient sidebar and give the diary the full width.
            let show_sidebar = size.width >= SIDEBAR_COLLAPSE_W;
            let cols = if show_sidebar {
                Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Percentage(65), Constraint::Percentage(35)])
                    .split(summary_split[1])
            } else {
                Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Percentage(100)])
                    .split(summary_split[1])
            };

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

    render_status_bar(f, app, chunks[status_idx]);

    if app.input_mode == InputMode::Legal {
        legal::render(f, app, size);
    }
    if app.input_mode == InputMode::FirstRunDisclaimer {
        first_run::render_disclaimer(f, app, size);
    }

    if app.show_help {
        help::render(f, app, size);
    }

    if app.input_mode == InputMode::Search {
        render_search_overlay(f, app, size);
    }

    if app.input_mode == InputMode::ConfirmServing {
        render_confirm_serving(f, app, size);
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

    if app.input_mode == InputMode::EditServing {
        render_edit_serving(f, app, size);
    }

    if app.input_mode == InputMode::SelectMeal {
        render_meal_selector(f, app, size);
    }

    if app.input_mode == InputMode::CreateFood {
        render_create_food(f, app, size);
    }

    if app.input_mode == InputMode::WaterInput {
        render_water_input(f, app, size);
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

    if app.input_mode == InputMode::CreateFoodPicker {
        render_create_food_picker(f, app, size);
    }

    if matches!(
        app.input_mode,
        InputMode::CreateFoodRecipe | InputMode::RecipeSearch | InputMode::RecipeAmount
    ) {
        render_recipe_editor(f, app, size);
    }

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
        render_options(f, app, size);
    }

    if app.input_mode == InputMode::NutrientTargets
        || app.input_mode == InputMode::NutrientTargetEdit
    {
        render_nutrient_targets(f, app, size);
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

    // Date navigation on the right side of the tab bar, shown for
    // date-dependent views (Diary + Dashboard). Format adapts to
    // available width:
    //   Wide (≥60):  "◀ Wednesday, April 16, 2026 ▶"
    //   Medium (≥40): "◀ Apr 16, 2026 ▶"
    //   Narrow:       "◀ 04/16 ▶"
    let show_date = matches!(app.view, View::Diary | View::Dashboard);
    let date_title = if show_date {
        let is_today = app.selected_date == chrono::Local::now().date_naive();
        let today_tag = if is_today { " (today)" } else { "" };
        let w = area.width as usize;
        let date_text = if w >= 80 {
            format!(
                " ◀ {}{} ▶ ",
                app.selected_date.format("%A, %B %-d, %Y"),
                today_tag
            )
        } else if w >= 50 {
            format!(
                " ◀ {}{} ▶ ",
                app.selected_date.format("%b %-d, %Y"),
                today_tag
            )
        } else {
            format!(" ◀ {} ▶ ", app.selected_date.format("%m/%d"))
        };
        Some(date_text)
    } else if app.view == View::Trends {
        let selected =
            chrono::Local::now().date_naive() - chrono::Duration::days(app.chart_day as i64);
        let mode = if app.chart_focus { "Focus" } else { "Traces" };
        Some(format!(
            " {mode} · {}d · {} ",
            app.chart_days(),
            selected.format("%a, %b %-d")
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
pub const WATER_MAX_ML: i32 = 10000;

/// Fixed layout: " 💧 " = 4 chars, then BAR_WIDTH chars of slider, then label + buttons
fn render_water_bar(f: &mut Frame, app: &App, area: Rect) {
    // 3-row area: top blank + bar + bottom blank
    if area.height < 1 {
        return;
    }
    let bar_y = area.y + area.height / 2; // middle row
    let bar_area = Rect::new(area.x, bar_y, area.width, 1);

    let water_ml = app.db.daily_water(app.selected_date);
    let target_ml = app.water_target_ml();
    let water_l = water_ml as f64 / 1000.0;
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
    let suffix_label = format!(" {:.1}L/{:.1}L ", water_l, target_l);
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
    // The water bar is within the diary column (65% of terminal)
    let diary_w = (term_w as f64 * 0.65) as u16;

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
fn render_status_bar(f: &mut Frame, app: &App, area: Rect) {
    let clipboard_hint = if app.has_clipboard() {
        "  Esc:clear clipboard"
    } else {
        ""
    };
    if app.show_help {
        let hints: String = "↑/↓:scroll  PgUp/PgDn:page  ?/Esc:close".into();
        let spans = vec![
            Span::styled(format!(" {} ", app.theme.preset_name), app.theme.selected()),
            Span::raw(" "),
            Span::styled(hints, Style::default().fg(app.theme.fg_dim)),
        ];
        f.render_widget(Paragraph::new(Line::from(spans)), area);
        return;
    }
    let hints = match app.input_mode {
        InputMode::Normal => match app.view {
            View::Diary => format!("↑/↓:nav  ←/→:day  a:add  d:del  e:edit  m:move  c:actions  t:today  o:options  ?:help{}", clipboard_hint),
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
                            let is_custom = app
                                .db
                                .get_profile()
                                .ok()
                                .and_then(|p| p.activity_level)
                                .as_deref()
                                == Some("custom");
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
        InputMode::ConfirmServing => "↑/↓:unit  Type:amount  Tab:meal  Enter:add  Esc:back".into(),
        InputMode::EditServing => "Enter:confirm  Esc:cancel".into(),
        InputMode::SelectMeal => "1-9 or first letter:select  Esc:cancel".into(),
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
        InputMode::CreateFood => "Tab/Enter:next  Esc:cancel".into(),
        InputMode::EditProfile if app.profile_unit_open => "↑/↓:unit  Enter:select  Esc:back".into(),
        InputMode::EditProfile if app.profile_unit_focus => "Enter:units  ←/Tab:value  Esc:cancel".into(),
        InputMode::EditProfile => "Enter:save  →/Tab:units  Esc:cancel".into(),
        InputMode::RenameMeal => "Enter:save  Esc:cancel".into(),
        InputMode::AddMealInput => "Enter:add  Esc:cancel".into(),
        InputMode::WaterInput => "Enter:log  Esc:cancel".into(),
        InputMode::SleepInput => "Enter:save  Esc:cancel".into(),
        InputMode::NoteInput => "Enter:save  Esc:cancel".into(),
        InputMode::Moving => "↑/↓:navigate  m/Enter:drop here  Esc:cancel".into(),
        InputMode::CalendarPicker => "←/→:day  ↑/↓:week  [/]:month  t:today  Enter:select  Esc:cancel".into(),
        InputMode::DayActions => "↑/↓:navigate  Enter:select  Esc:cancel".into(),
        InputMode::CreateFoodPicker => "m:manual  r:from ingredients  Esc:cancel".into(),
        InputMode::CreateFoodRecipe => "↑/↓:move  a:add  F10:save  Esc:cancel".into(),
        InputMode::RecipeAmount => "Type grams  Enter:apply  Esc:cancel edit".into(),
        InputMode::RecipeSearch => "Type:search  Enter:add  Esc:back".into(),
        InputMode::ConfirmClearDay => "y/Enter:confirm  any other key:cancel".into(),
        InputMode::SaveDayTemplate => "type a name  Enter:save  Esc:cancel".into(),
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
        InputMode::Options => "↑/↓:navigate  Space/Enter:toggle  Esc:close".into(),
        InputMode::NutrientTargets if !app.target_filter.is_empty() => {
            "↑/↓:nav  Enter:edit  Del:revert  Backspace:filter  Esc:back".into()
        }
        InputMode::NutrientTargets => "↑/↓ PgUp/PgDn:nav  Enter:edit  d:revert  D:revert all  Esc:back".into(),
        InputMode::NutrientTargetEdit => "0-9:value  Tab:switch field  Enter:save  Esc:cancel".into(),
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
        InputMode::FirstRunDisclaimer => {
            "↑/↓:scroll  Enter:I acknowledge  Ctrl+C:quit".into()
        }
    };

    let mut spans = vec![
        Span::styled(format!(" {} ", app.theme.preset_name), app.theme.selected()),
        Span::raw(" "),
        Span::styled(hints, Style::default().fg(app.theme.fg_dim)),
    ];

    if let Some(ref msg) = app.status_msg {
        let color = if msg.starts_with("Couldn't save") || msg.starts_with("Error:") {
            app.theme.danger
        } else {
            app.theme.good
        };
        let message = Span::styled(format!(" {msg} "), Style::default().fg(color));
        if spans.iter().map(Span::width).sum::<usize>() + message.width() + 2 > area.width as usize
        {
            spans.clear();
        } else {
            spans.push(Span::raw("  "));
        }
        spans.push(message);
    }

    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Compute where to start the visible window of food results given the
/// cursor position, total result count, and how many rows are available
/// for foods on screen.
///
/// The visible virtual list is `[foods…, "Create custom food"]` of
/// length `result_count + 1`. Foods occupy `food_rows` rows on screen
/// and the Create row sits below them; Create is always visible because
/// it renders separately, so the scroll window only needs to track the
/// food slice.
///
/// Behavior:
/// - Cursor on a food at index `i < food_rows`: no scroll, render the
///   first `food_rows` foods.
/// - Cursor on a food at index `i >= food_rows`: scroll so that food
///   `i` is the last row of the visible window.
/// - Cursor on the Create row (`== result_count`): show the last
///   `food_rows` foods so the user has context above Create.
///
/// Pulled out as a free function so the scroll arithmetic can be
/// unit-tested without standing up a real `Frame` / `App`.
pub(crate) fn compute_search_scroll_offset(
    cursor: usize,
    result_count: usize,
    food_rows: usize,
) -> usize {
    if food_rows == 0 {
        return 0;
    }
    if cursor < result_count {
        if cursor >= food_rows {
            cursor + 1 - food_rows
        } else {
            0
        }
    } else {
        result_count.saturating_sub(food_rows)
    }
}

pub(crate) struct SearchLayout {
    overlay: Rect,
    results: Rect,
    frequent: bool,
    visible: std::ops::Range<usize>,
}

impl SearchLayout {
    /// The Create row follows the visible foods, or the two-line empty state.
    pub(crate) fn index_at(&self, column: u16, row: u16, count: usize) -> Option<usize> {
        if !self.results.contains((column, row).into()) {
            return None;
        }
        let offset = usize::from(row - self.results.y);
        if count == 0 {
            return (offset == 2).then_some(0);
        }
        let i = offset.checked_sub(usize::from(self.frequent))?;
        match i.cmp(&self.visible.len()) {
            std::cmp::Ordering::Less => Some(self.visible.start + i),
            std::cmp::Ordering::Equal => Some(count),
            std::cmp::Ordering::Greater => None,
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
    let food_rows = usize::from(results.height).saturating_sub(1 + usize::from(frequent));
    let count = app.search_results.len();
    let start = compute_search_scroll_offset(app.search_cursor, count, food_rows);
    SearchLayout {
        overlay,
        results,
        frequent,
        visible: start..(start + food_rows).min(count),
    }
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
        } else if app.search_results.is_empty() && app.input_buffer.len() < 2 {
            "  Type to search...".to_string()
        } else {
            format!("  Meal: {}", app.search_meal)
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
            let mut lines = Vec::new();
            let msg = if app.input_buffer.len() < 2 {
                "Type to search food database..."
            } else {
                "No results found. Run `nutriterm sources` for more databases."
            };
            lines.push(Line::from(Span::styled(
                format!("  {}", msg),
                Style::default().fg(app.theme.fg_dim),
            )));
            // Always show create option
            let create_selected = app.search_cursor == 0;
            let create_style = if create_selected {
                Style::default()
                    .fg(app.theme.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(app.theme.fg_dim)
            };
            let create_cursor = if create_selected { "▸ " } else { "  " };
            lines.push(Line::from(""));
            lines.push(Line::from(vec![
                Span::styled(create_cursor, create_style),
                Span::styled("+ Create custom food...", create_style),
            ]));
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

                    let macros = app.db.search_macros(result.food_id).unwrap_or_default();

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
                    let name = truncate_str(&result.description, name_col);

                    Line::from(vec![
                        Span::styled(cursor, style),
                        Span::styled(format!("{:<width$}", name, width = name_col), style),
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

            // "Create custom food" row at the bottom
            let create_selected = app.search_cursor == result_count;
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

fn render_edit_serving(f: &mut Frame, app: &App, area: Rect) {
    let width = 40u16.min(area.width);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = area.height / 2;
    let overlay = Rect::new(x, y, width, 3);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Edit Serving (grams) ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let input =
        Paragraph::new(format!("> {}", app.input_buffer)).style(Style::default().fg(app.theme.fg));
    f.render_widget(input, inner);

    let cursor_x = inner.x + 2 + app.input_buffer.len() as u16;
    if cursor_x < inner.x + inner.width {
        f.set_cursor_position((cursor_x, inner.y));
    }
}

fn render_meal_selector(f: &mut Frame, app: &App, area: Rect) {
    let meal_count = app.meals.len();
    let height = (meal_count as u16 + 3).min(area.height);
    let width = 35u16.min(area.width);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Move to Meal ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let meal_colors = [
        app.theme.meal_breakfast,
        app.theme.meal_lunch,
        app.theme.meal_dinner,
        app.theme.meal_snacks,
    ];

    let lines: Vec<Line> = app
        .meals
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let key = format!("{}", i + 1);
            let first_char = name.chars().next().unwrap_or('?').to_ascii_lowercase();
            let color = meal_colors[i % meal_colors.len()];
            Line::from(vec![
                Span::styled(
                    format!("  {}/{} ", key, first_char),
                    Style::default()
                        .fg(app.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(name.as_str(), Style::default().fg(color)),
            ])
        })
        .collect();

    f.render_widget(Paragraph::new(lines), inner);
}

fn render_day_actions(f: &mut Frame, app: &App, area: Rect) {
    let actions = app.day_actions();
    let height = (actions.len() as u16 + 2).min(area.height);

    // Each row renders as `<cursor 2>< key 2><space 1><label>` inside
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
            Line::from(vec![
                Span::styled(cursor, label_style),
                Span::styled(format!("{:<2}", key), key_style),
                Span::styled(format!(" {}", label), label_style),
            ])
        })
        .collect();

    f.render_widget(Paragraph::new(lines), inner);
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
                format!("{}_", app.input_buffer),
                Style::default().fg(app.theme.accent),
            ),
        ]),
        Line::from(Span::styled(
            "  Enter = save, Esc = cancel",
            Style::default().fg(app.theme.fg_dim),
        )),
    ];
    f.render_widget(Paragraph::new(lines), inner);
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
    for (i, t) in app.day_templates.iter().enumerate().take(10) {
        let selected = i == app.day_template_cursor;
        let marker = if selected { "> " } else { "  " };
        let style = if selected {
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg)
        };
        let mut spans = vec![Span::styled(
            format!(
                "{}{:<22} {:>3} entr{}",
                marker,
                t.name,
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
        lines.push(Line::from(spans));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "  Enter = add, r = replace, * = default, d = delete",
        Style::default().fg(app.theme.fg_dim),
    )));
    f.render_widget(Paragraph::new(lines), inner);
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
    f.render_widget(Paragraph::new(lines), inner);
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
    f.render_widget(Paragraph::new(lines), inner);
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
    f.render_widget(Paragraph::new(lines), inner);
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

    let from = app.selected_date.format("%b %-d").to_string();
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
    f.render_widget(Paragraph::new(lines), inner);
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
    f.render_widget(Paragraph::new(lines), inner);
}

fn render_confirm_delete_entry(f: &mut Frame, app: &App, area: Rect) {
    use crate::app::PendingDelete;

    let (title, msg) = match &app.pending_delete {
        Some(PendingDelete::FoodEntry { description, .. }) => {
            (" Delete Entry ", format!("  Delete \"{}\"?", description))
        }
        Some(PendingDelete::Activity { name, .. }) => (
            " Delete Activity ",
            format!("  Delete activity \"{}\"?", name),
        ),
        None => (" Delete ", "  Delete this entry?".to_string()),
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
    f.render_widget(Paragraph::new(lines), inner);
}

/// Sizing math for the Options popup, shared between the render and
/// the mouse hit-test in `App::handle_mouse`. Keeping a single source
/// of truth means a click maps to the same row the user sees.
pub fn options_overlay_rect(area: Rect) -> Rect {
    let width = 42u16.min(area.width.saturating_sub(4));
    let height = 27u16.min(area.height.saturating_sub(2));
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    Rect::new(x, y, width, height)
}

fn render_options(f: &mut Frame, app: &App, area: Rect) {
    let overlay = options_overlay_rect(area);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Options ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let iw = inner.width as usize;
    let sep_line = "─".repeat(iw);

    let mut lines: Vec<Line> = Vec::new();

    // Helper to render a "[x] Label" toggle row keyed to an options_cursor index.
    let render_toggle = |lines: &mut Vec<Line>, idx: usize, label: &str, enabled: bool| {
        let cursor = if idx == app.options_cursor {
            "▸ "
        } else {
            "  "
        };
        let toggle = if enabled { "[x]" } else { "[ ]" };
        let style = if idx == app.options_cursor {
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg_dim)
        };
        lines.push(Line::from(vec![
            Span::styled(cursor, style),
            Span::styled(
                format!("{} ", toggle),
                Style::default().fg(app.theme.accent),
            ),
            Span::styled(label.to_string(), style),
        ]));
    };

    // ── Display ──
    lines.push(Line::from(Span::styled(
        "  DISPLAY",
        Style::default()
            .fg(app.theme.fg_dim)
            .add_modifier(Modifier::BOLD),
    )));
    render_toggle(
        &mut lines,
        App::OPT_DESC,
        "Description tooltips",
        app.show_description_tooltips,
    );
    render_toggle(
        &mut lines,
        App::OPT_BREAKDOWN,
        "Food breakdown tooltips",
        app.show_breakdown_tooltips,
    );
    render_toggle(
        &mut lines,
        App::OPT_OTHER,
        "Other tooltips",
        app.show_other_tooltips,
    );
    render_toggle(
        &mut lines,
        App::OPT_TEF,
        "Thermic Effect of Food",
        app.tef_enabled,
    );

    // ── separator ──
    lines.push(Line::from(Span::styled(
        sep_line.clone(),
        Style::default().fg(app.theme.border),
    )));

    // ── Behavior ──
    lines.push(Line::from(Span::styled(
        "  BEHAVIOR",
        Style::default()
            .fg(app.theme.fg_dim)
            .add_modifier(Modifier::BOLD),
    )));
    render_toggle(
        &mut lines,
        App::OPT_CONFIRM_DELETE,
        "Confirm before deleting",
        app.confirm_before_delete,
    );
    render_toggle(
        &mut lines,
        App::OPT_SHOW_WATER,
        "Show water tracker",
        app.show_water_tracker,
    );
    render_toggle(
        &mut lines,
        App::OPT_SHOW_NOTES,
        "Show notes row",
        app.show_notes_row,
    );

    // ── separator ──
    lines.push(Line::from(Span::styled(
        sep_line.clone(),
        Style::default().fg(app.theme.border),
    )));

    // ── Appearance ──
    lines.push(Line::from(Span::styled(
        "  APPEARANCE",
        Style::default()
            .fg(app.theme.fg_dim)
            .add_modifier(Modifier::BOLD),
    )));
    let theme_idx = App::OPT_THEME;
    let cursor = if theme_idx == app.options_cursor {
        "▸ "
    } else {
        "  "
    };
    let style = if theme_idx == app.options_cursor {
        Style::default()
            .fg(app.theme.fg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(app.theme.fg_dim)
    };
    lines.push(Line::from(vec![
        Span::styled(cursor, style),
        Span::styled("Theme         ", style),
        Span::styled(
            "◀ ",
            if theme_idx == app.options_cursor {
                Style::default().fg(app.theme.fg_dim)
            } else {
                Style::default().fg(app.theme.border)
            },
        ),
        Span::styled(
            app.theme.preset_name,
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            " ▶",
            if theme_idx == app.options_cursor {
                Style::default().fg(app.theme.fg_dim)
            } else {
                Style::default().fg(app.theme.border)
            },
        ),
        Span::styled(
            if app.config.theme.preset.is_some() {
                "  (session only)"
            } else {
                ""
            },
            Style::new().fg(app.theme.fg_dim),
        ),
    ]));

    // Weight unit (default for the profile graphs and other places
    // that can't pick a unit per field). Per-field unit pickers in
    // the diary log dialogs continue to override on entry.
    let wu_idx = App::OPT_WEIGHT_UNIT;
    let wu_cursor = if wu_idx == app.options_cursor {
        "▸ "
    } else {
        "  "
    };
    let wu_style = if wu_idx == app.options_cursor {
        Style::default()
            .fg(app.theme.fg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(app.theme.fg_dim)
    };
    let wu_arrow_style = if wu_idx == app.options_cursor {
        Style::default().fg(app.theme.fg_dim)
    } else {
        Style::default().fg(app.theme.border)
    };
    let wu_label = if app.weight_unit_kg { "kg" } else { "lbs" };
    lines.push(Line::from(vec![
        Span::styled(wu_cursor, wu_style),
        Span::styled("Weight units  ", wu_style),
        Span::styled("◀ ", wu_arrow_style),
        Span::styled(
            wu_label,
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" ▶", wu_arrow_style),
    ]));

    // Height unit (mirrors weight units — drives the BODY → Height
    // row's display format on the Profile page and ft'in entry mode).
    let hu_idx = App::OPT_HEIGHT_UNIT;
    let hu_cursor = if hu_idx == app.options_cursor {
        "▸ "
    } else {
        "  "
    };
    let hu_style = if hu_idx == app.options_cursor {
        Style::default()
            .fg(app.theme.fg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(app.theme.fg_dim)
    };
    let hu_arrow_style = if hu_idx == app.options_cursor {
        Style::default().fg(app.theme.fg_dim)
    } else {
        Style::default().fg(app.theme.border)
    };
    let hu_label = if app.height_unit_cm { "cm" } else { "ft'in" };
    lines.push(Line::from(vec![
        Span::styled(hu_cursor, hu_style),
        Span::styled("Height units  ", hu_style),
        Span::styled("◀ ", hu_arrow_style),
        Span::styled(
            hu_label,
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" ▶", hu_arrow_style),
    ]));

    // ── separator ──
    lines.push(Line::from(Span::styled(
        sep_line.clone(),
        Style::default().fg(app.theme.border),
    )));

    // ── Data ──
    lines.push(Line::from(Span::styled(
        "  DATA",
        Style::default()
            .fg(app.theme.fg_dim)
            .add_modifier(Modifier::BOLD),
    )));
    {
        let idx = App::OPT_EXPORT_CSV;
        let cursor = if idx == app.options_cursor {
            "▸ "
        } else {
            "  "
        };
        let style = if idx == app.options_cursor {
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg_dim)
        };
        lines.push(Line::from(vec![
            Span::styled(cursor, style),
            Span::styled("Export diary to CSV...", style),
        ]));
    }

    // ── separator ──
    lines.push(Line::from(Span::styled(
        sep_line.clone(),
        Style::default().fg(app.theme.border),
    )));

    // ── Targets ──
    lines.push(Line::from(Span::styled(
        "  TARGETS",
        Style::default()
            .fg(app.theme.fg_dim)
            .add_modifier(Modifier::BOLD),
    )));
    for &(i, label) in &[
        (App::OPT_EDIT_TARGETS, "Edit Nutrient Targets..."),
        (App::OPT_RESET_TARGETS, "Reset All Targets to Default"),
    ] {
        let cursor = if i == app.options_cursor {
            "▸ "
        } else {
            "  "
        };
        let style = if i == app.options_cursor {
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg_dim)
        };
        let fg = if i == App::OPT_RESET_TARGETS {
            app.theme.danger
        } else {
            style.fg.unwrap_or(app.theme.fg_dim)
        };
        lines.push(Line::from(vec![
            Span::styled(cursor, style),
            Span::styled(
                label,
                Style::default()
                    .fg(fg)
                    .add_modifier(if i == app.options_cursor {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
        ]));
    }

    // ── separator ──
    lines.push(Line::from(Span::styled(
        sep_line,
        Style::default().fg(app.theme.border),
    )));

    // ── About ──
    lines.push(Line::from(Span::styled(
        "  ABOUT",
        Style::default()
            .fg(app.theme.fg_dim)
            .add_modifier(Modifier::BOLD),
    )));
    {
        let i = App::OPT_LEGAL;
        let cursor = if i == app.options_cursor {
            "▸ "
        } else {
            "  "
        };
        let style = if i == app.options_cursor {
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg_dim)
        };
        lines.push(Line::from(vec![
            Span::styled(cursor, style),
            Span::styled("Legal & Disclaimer...", style),
        ]));
    }

    // Keep the cursor row inside the visible window on terminals
    // shorter than the popup content. Stateless: if the cursor's
    // line index already fits in the first `inner.height` lines,
    // no scroll; otherwise scroll just enough to put the cursor
    // on the bottom row.
    let cursor_line = app.options_cursor_line(app.options_cursor);
    let inner_h = inner.height;
    let scroll: u16 = if inner_h == 0 || cursor_line < inner_h {
        0
    } else {
        cursor_line + 1 - inner_h
    };
    f.render_widget(Paragraph::new(lines).scroll((scroll, 0)), inner);
}

/// Sizing math for the Nutrient Targets popup. Same single-source-of-
/// truth idea as [`options_overlay_rect`] — mouse hit-test reads this
/// so a click hits the row the user sees.
pub fn nutrient_targets_overlay_rect(area: Rect, filtered_len: usize) -> Rect {
    // 56 cols fits 2 marker + 22 name + 1 custom + 12 RDA + 12 UL +
    // border, with a few cols of headroom. Lets long names like
    // "Pantothenic Acid" + "Monounsaturated*" render in full instead
    // of being chopped to 15 chars at the asterisk.
    let width = 56u16.min(area.width.saturating_sub(4));
    let max_h = area.height.saturating_sub(4);
    let height = max_h.min(filtered_len as u16 + 4).max(8);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    Rect::new(x, y, width, height)
}

fn render_nutrient_targets(f: &mut Frame, app: &App, area: Rect) {
    let targets = app.cached_targets();
    let profile = app.db.get_profile().unwrap_or_default();
    let sex = profile.sex.as_deref().unwrap_or("male");
    let age = profile.age.unwrap_or(30);

    let filtered: Vec<i64> = if app.target_filter.is_empty() {
        app.target_list.clone()
    } else {
        let q = app.target_filter.to_lowercase();
        app.target_list
            .iter()
            .filter(|&&id| App::chart_metric_name(id).to_lowercase().contains(&q))
            .copied()
            .collect()
    };

    let overlay = nutrient_targets_overlay_rect(area, filtered.len());

    clear(f, app, overlay);

    let title = if app.target_filter.is_empty() {
        " Nutrient Targets (type to search) ".to_string()
    } else {
        format!(" Search: {} ", app.target_filter)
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

    // Header — widths: 2(marker) + 23(name + custom_marker) + 12(rda) + 12(ul)
    lines.push(Line::from(vec![
        Span::styled(
            format!("{:<25}", "  Nutrient"),
            Style::default()
                .fg(app.theme.fg_dim)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:>12}", "RDA"),
            Style::default()
                .fg(app.theme.good)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{:>12}", "UL"),
            Style::default()
                .fg(app.theme.warning)
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    let visible_rows = inner.height.saturating_sub(2) as usize;
    let scroll = if app.target_cursor >= visible_rows {
        app.target_cursor - visible_rows + 1
    } else {
        0
    };

    for (list_i, &nid) in filtered.iter().enumerate().skip(scroll).take(visible_rows) {
        let name = App::chart_metric_name(nid);
        let unit = App::chart_metric_unit(nid);
        let effective = targets.effective(nid, sex, age);
        let is_custom = targets.is_custom(nid);
        let rda_val = effective.and_then(|r| r.rda);
        let ul_val = effective.and_then(|r| r.ul);

        let is_selected = list_i == app.target_cursor;
        let editing = is_selected && app.input_mode == InputMode::NutrientTargetEdit;
        let editing_rda = editing && app.target_edit_field == 0;
        let editing_ul = editing && app.target_edit_field == 1;

        let marker = if is_selected { "▸ " } else { "  " };
        let name_style = if is_selected {
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg_dim)
        };

        let fmt_val = |v: Option<f64>, is_editing: bool| -> String {
            if is_editing {
                format!("[{}{}]", app.input_buffer, unit)
            } else {
                v.map(|v| format!("{v}{unit}"))
                    .unwrap_or_else(|| "-".to_string())
            }
        };

        let custom_marker = if is_custom { "*" } else { " " };
        let short_name = if name.len() > 22 { &name[..22] } else { name };

        lines.push(Line::from(vec![
            Span::styled(marker, name_style),
            Span::styled(format!("{:<22}{}", short_name, custom_marker), name_style),
            Span::styled(
                format!("{:>12}", fmt_val(rda_val, editing_rda)),
                if editing_rda {
                    Style::default()
                        .fg(app.theme.good)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(app.theme.good)
                },
            ),
            Span::styled(
                format!("{:>12}", fmt_val(ul_val, editing_ul)),
                if editing_ul {
                    Style::default()
                        .fg(app.theme.warning)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(app.theme.warning)
                },
            ),
        ]));
    }

    // Bottom hint. Kept under 46 chars so it fits the 48-col popup
    // border. ←/→:field is editor-mode-only and doesn't apply on the
    // list itself, so it's dropped here (the editor surfaces it in
    // the status bar when active).
    if lines.len() < inner.height as usize {
        lines.push(Line::from(Span::styled(
            " Enter:edit  d/D:revert  PgUp/Dn  Esc:back",
            Style::default().fg(app.theme.fg_dim),
        )));
    }

    f.render_widget(Paragraph::new(lines), inner);

    // Confirmation popup overlay
    if let Some(revert_id) = app.target_confirm_revert {
        let msg = if revert_id == -1 {
            "Reset ALL nutrient targets to defaults?"
        } else {
            "Reset this nutrient target to default?"
        };
        let popup_w = (msg.len() as u16 + 6).min(area.width.saturating_sub(4));
        let popup_h = 5u16;
        let px = (area.width.saturating_sub(popup_w)) / 2;
        let py = (area.height.saturating_sub(popup_h)) / 2;
        let popup = Rect::new(px, py, popup_w, popup_h);

        clear(f, app, popup);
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

        let popup_lines = vec![
            Line::from(Span::styled(msg, Style::default().fg(app.theme.fg))),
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
        f.render_widget(Paragraph::new(popup_lines), popup_inner);
    }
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

    let report = app
        .db
        .nutrient_report(app.selected_date)
        .unwrap_or_default();
    let bars = NutrientBars {
        name_width: 13,
        width: inner.width as usize,
        theme: &app.theme,
        report: &report,
    };
    let profile = app.db.get_profile().unwrap_or_default();
    let sex = profile.sex.as_deref().unwrap_or("male");
    let budget = app.budget_on(app.selected_date, &profile);
    let targets = app.cached_targets();
    let target = |id| targets.goal(id, &profile, budget);

    let mut lines = vec![
        bars.line(nutrition::ENERGY_KCAL, "Energy", budget, None),
        bars.draw(
            "Water",
            Some(app.db.daily_water(app.selected_date) as f64 / 1000.0),
            "L",
            Some(app.water_target_ml() as f64 / 1000.0),
            Some(WATER_SAFE_MAX_ML as f64 / 1000.0),
            None,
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
    let sat = budget.map(|c| c * 0.10 / 9.0);
    lines.push(bars.line(nutrition::SATURATED_FAT, "Sat Fat", sat, sat));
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
    lines.push(bars.line(nutrition::CAFFEINE, "Caffeine", Some(400.0), Some(400.0)));
    let alcohol_limit = Some(if sex == "female" { 14.0 } else { 28.0 });
    lines.push(bars.line(nutrition::ALCOHOL, "Alcohol", alcohol_limit, alcohol_limit));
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
        let coverage =
            (count > 0 && count < self.report.entries).then_some((count, self.report.entries));
        self.draw(
            name,
            self.report.amount(id),
            crate::nutrition::nutrient_unit(id),
            goal,
            limit,
            coverage,
        )
    }

    fn draw(
        &self,
        name: &str,
        amount: Option<f64>,
        unit: &str,
        goal: Option<f64>,
        limit: Option<f64>,
        coverage: Option<(usize, usize)>,
    ) -> Line<'static> {
        let pct = amount
            .zip(goal.filter(|g| *g > 0.0))
            .map(|(v, g)| v / g * 100.0);
        let color = match (amount, limit) {
            (Some(value), Some(max)) if value > max => self.theme.danger,
            _ if coverage.is_some() => self.theme.fg_dim,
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
        let status = match (coverage, pct) {
            (Some((known, total)), _) => format!("{known}/{total}"),
            (_, Some(p)) => format!("{:.0}%", if p < 100.0 { p.round().min(99.0) } else { p }),
            _ => "—".to_owned(),
        };
        let name_w = self.name_width;
        let short = if name.chars().count() > name_w {
            format!("{}…", name.chars().take(name_w - 1).collect::<String>())
        } else {
            name.to_owned()
        };
        let tail = format!("{amount:>9} {status:>4}");
        let bar_len = self.width.saturating_sub(name_w + 2 + tail.width());
        let filled = if coverage.is_some() {
            0
        } else {
            ((pct.unwrap_or_default() / 100.0).clamp(0.0, 1.0) * bar_len as f64) as usize
        };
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
            Span::styled(tail, Style::default().fg(color)),
        ])
    }
}

fn render_confirm_serving(f: &mut Frame, app: &App, area: Rect) {
    let portion_count = app.search_portions.len() + 1; // +1 for "grams"
    let height = (portion_count as u16 + 10).min(area.height);
    let width = area.width.min(55);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let title = if app.editing_entry_id.is_some() {
        " Edit Serving "
    } else {
        " Add Food "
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

    let food_name = &app.search_selected_food_name;

    // Get macros for preview
    let macros = app
        .search_selected_food_id
        .and_then(|id| app.db.search_macros(id).ok())
        .unwrap_or_default();

    let is_grams_mode = app.search_portion_idx >= app.search_portions.len();
    let entered: f64 = app.search_qty_buffer.parse().unwrap_or(0.0);

    // Compute total grams for the preview
    let total_grams = if is_grams_mode {
        entered
    } else if let Some(portion) = app.search_portions.get(app.search_portion_idx) {
        portion.gram_weight * entered
    } else {
        entered
    };
    let scale = total_grams / 100.0;

    let amount_label = if is_grams_mode {
        " Grams: "
    } else {
        " Count: "
    };
    let amount_style = Style::default()
        .fg(app.theme.accent)
        .add_modifier(Modifier::BOLD);

    let mut lines = vec![
        Line::from(Span::styled(
            format!(" {}", truncate_str(food_name, 48)),
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        // Amount input
        Line::from(vec![
            Span::styled(amount_label, Style::default().fg(app.theme.fg)),
            Span::styled(
                format!("{}▏", app.search_qty_buffer),
                if app.serving_amount_selected {
                    app.theme.selected()
                } else {
                    amount_style
                },
            ),
            Span::styled(
                format!("  ({}g)", crate::nutrition::format_grams(total_grams)),
                Style::default().fg(app.theme.fg_dim),
            ),
            Span::raw("    "),
            Span::styled("Meal: ", Style::default().fg(app.theme.fg_dim)),
            Span::styled(
                app.search_meal.as_str(),
                Style::default().fg(app.theme.accent),
            ),
            Span::styled(" (Tab to cycle)", Style::default().fg(app.theme.fg_dim)),
        ]),
        Line::from(""),
        // Preview
        Line::from(vec![Span::styled(
            format!(
                " {} kcal  |  {}g P  {}g C  {}g F",
                crate::food::display_value(macros.kcal.map(|v| v * scale), 0),
                crate::food::display_value(macros.protein.map(|v| v * scale), 0),
                crate::food::display_value(macros.carbs.map(|v| v * scale), 0),
                crate::food::display_value(macros.fat.map(|v| v * scale), 0),
            ),
            Style::default().fg(app.theme.fg),
        )]),
        Line::from(""),
        // Section header for portions
        Line::from(Span::styled(
            " Serving size (↑/↓ or click):",
            Style::default().fg(app.theme.fg_dim),
        )),
    ];

    // Portion list — each is a selectable row
    for (i, portion) in app.search_portions.iter().enumerate() {
        let is_selected = i == app.search_portion_idx;
        let desc = portion.description.as_deref().unwrap_or(&portion.unit);
        let marker = if is_selected { " ▸ " } else { "   " };

        let style = if is_selected {
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg)
        };

        lines.push(Line::from(vec![
            Span::styled(marker, style),
            Span::styled(
                format!(
                    "{} ({}g)",
                    desc,
                    crate::nutrition::format_grams(portion.gram_weight)
                ),
                style,
            ),
        ]));
    }

    // "Custom grams" option at the end
    let grams_selected = app.search_portion_idx >= app.search_portions.len();
    let grams_marker = if grams_selected { " ▸ " } else { "   " };
    let grams_style = if grams_selected {
        Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(app.theme.fg)
    };
    lines.push(Line::from(vec![
        Span::styled(grams_marker, grams_style),
        Span::styled("Custom (grams)", grams_style),
    ]));

    let paragraph = Paragraph::new(lines);
    f.render_widget(paragraph, inner);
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

    let input = Paragraph::new(format!("{}▏", app.input_buffer)).style(
        Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD),
    );
    f.render_widget(input, inner);

    let cursor_x = inner.x + app.input_buffer.len() as u16;
    if cursor_x < inner.x + inner.width {
        f.set_cursor_position((cursor_x, inner.y));
    }
}

fn render_weight_overlay(f: &mut Frame, app: &App, area: Rect) {
    let unit = if app.weight_unit_kg { "kg" } else { "lbs" };
    let width = 36u16.min(area.width);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = area.height / 2;
    let overlay = Rect::new(x, y, width, 3);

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
    f.render_widget(Paragraph::new(line), inner);

    // Unit dropdown overlay
    if app.weight_unit_open {
        let opts = ["kg", "lbs"];
        let dd_x = inner.x + 2 + app.input_buffer.len() as u16 + 4;
        let dd_y = inner.y + 1;
        let dd_w = 7u16;
        let dd_h = 4u16;
        let dd_area = Rect::new(dd_x, dd_y, dd_w, dd_h);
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
        f.render_widget(Paragraph::new(dd_lines), dd_inner);
    }
}

fn render_body_fat_overlay(f: &mut Frame, app: &App, area: Rect) {
    let width = 32u16.min(area.width);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = area.height / 2;
    let overlay = Rect::new(x, y, width, 3);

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
    let width = 40u16.min(area.width);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = area.height / 2;
    let overlay = Rect::new(x, y, width, 4);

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
    let width = 60u16.min(area.width.saturating_sub(4));
    let x = (area.width.saturating_sub(width)) / 2;
    let y = area.height / 3;
    let overlay = Rect::new(x, y, width, 4);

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

    let lines = vec![Line::from(vec![
        Span::styled(" 📝 ", Style::default().fg(app.theme.fg)),
        Span::styled(
            format!("{}▏", app.input_buffer),
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ),
    ])];

    f.render_widget(Paragraph::new(lines), inner);

    let cursor_x = inner.x + 4 + app.input_buffer.width() as u16;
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

    let editing = app.editing_activity_id.is_some();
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

    let name_line = field_row("Name", &app.activity_input_name, "—", "", on_name);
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
        let cx = value_x_offset + app.activity_input_name.width() as u16;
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
    let dur: Option<i64> = app.catalog_duration_buf.trim().parse().ok();
    let valid_dur = matches!(
        dur,
        Some(d) if (crate::activities::MIN_DURATION_MINUTES..=crate::activities::MAX_DURATION_MINUTES).contains(&d)
    );
    let weight = app
        .db
        .latest_weight_on_or_before(app.selected_date)
        .map(|(_, w, _)| w);
    let preview_kcal = app
        .catalog_results
        .get(app.catalog_pick_idx)
        .and_then(|cat| {
            if valid_dur {
                Some(crate::activities::kcal_from_met(
                    cat.met,
                    weight,
                    dur.unwrap_or(0),
                ))
            } else {
                None
            }
        });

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
    let mut list_state = ListState::default();
    if !app.catalog_results.is_empty() {
        list_state.select(Some(app.catalog_pick_idx));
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
    f.render_widget(Paragraph::new(hint_line), hint_rect);
}

fn render_water_input(f: &mut Frame, app: &App, area: Rect) {
    let width = 40u16.min(area.width);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = area.height / 2;
    let overlay = Rect::new(x, y, width, 3);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Log Water (ml) ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let input = Paragraph::new(format!("{}▏ ml", app.input_buffer)).style(
        Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD),
    );
    f.render_widget(input, inner);

    let cursor_x = inner.x + app.input_buffer.len() as u16;
    if cursor_x < inner.x + inner.width {
        f.set_cursor_position((cursor_x, inner.y));
    }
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

    let input = Paragraph::new(format!("{}▏", app.input_buffer)).style(
        Style::default()
            .fg(app.theme.accent)
            .add_modifier(Modifier::BOLD),
    );
    f.render_widget(input, inner);

    let cursor_x = inner.x + app.input_buffer.len() as u16;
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
    let entry_dates: std::collections::HashSet<NaiveDate> = app
        .db
        .dates_with_entries(first_of_month, last_of_month)
        .into_iter()
        .collect();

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

    f.render_widget(Paragraph::new(lines), inner);
}

fn render_calendar_year_picker(f: &mut Frame, app: &App, area: Rect) {
    use chrono::Datelike;
    let current_year = app.calendar_year_cursor;
    let range_start = current_year - 4;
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

    f.render_widget(Paragraph::new(lines), inner);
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

fn render_create_food(f: &mut Frame, app: &App, area: Rect) {
    use crate::app::CreateFoodField;

    let width = area.width.min(55);
    let height = 17u16.min(area.height);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Create Custom Food (per serving) ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let mut lines = Vec::new();
    for (i, field) in CreateFoodField::ALL.iter().enumerate() {
        let is_active = *field == app.create_food_field;
        let cursor = if is_active { "▸ " } else { "  " };
        let label = format!("{:<20}", field.label());
        let value = &app.create_food_values[i];

        let style = if is_active {
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.fg_dim)
        };

        let value_display = if value.is_empty() && !is_active {
            field.placeholder().to_string()
        } else if is_active {
            format!("{}_", value)
        } else {
            value.clone()
        };

        let value_style = if value.is_empty() && !is_active {
            Style::default().fg(app.theme.fg_dim)
        } else {
            Style::default().fg(app.theme.accent)
        };

        // Add a separator before optional fields
        if *field == CreateFoodField::Fiber && !lines.is_empty() {
            lines.push(Line::from(Span::styled(
                "  ── optional ──────────────",
                Style::default().fg(app.theme.border),
            )));
        }

        lines.push(Line::from(vec![
            Span::styled(cursor, style),
            Span::styled(label, style),
            Span::styled(value_display, value_style),
        ]));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "  Tab: next  Shift+Tab: prev  Esc: cancel",
        Style::default().fg(app.theme.fg_dim),
    )));

    f.render_widget(Paragraph::new(lines), inner);
}

fn render_create_food_picker(f: &mut Frame, app: &App, area: Rect) {
    let width = 36u16.min(area.width);
    let height = 6u16.min(area.height);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Create Custom Food ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let key_style = Style::default()
        .fg(app.theme.accent)
        .add_modifier(Modifier::BOLD);
    let label_style = Style::default().fg(app.theme.fg);

    let lines = vec![
        Line::from(vec![
            Span::styled("  m ", key_style),
            Span::styled(" Enter macros manually", label_style),
        ]),
        Line::from(vec![
            Span::styled("  r ", key_style),
            Span::styled(" From ingredients (recipe)", label_style),
        ]),
    ];

    f.render_widget(Paragraph::new(lines), inner);
}

fn render_recipe_editor(f: &mut Frame, app: &App, area: Rect) {
    use crate::app::RecipeField;

    let width = area.width.min(65);
    let height = area.height.min(25);
    let x = (area.width.saturating_sub(width)) / 2;
    let y = (area.height.saturating_sub(height)) / 2;
    let overlay = Rect::new(x, y, width, height);

    clear(f, app, overlay);

    let block = Block::default()
        .title(Span::styled(
            " Create from Ingredients ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.accent));

    let inner = block.inner(overlay);
    f.render_widget(block, overlay);

    let is_search = app.input_mode == InputMode::RecipeSearch;
    let dim = Style::default().fg(app.theme.fg_dim);

    let mut lines = Vec::new();

    // Name field
    let fields: Vec<(RecipeField, &str, &str)> = vec![
        (RecipeField::Name, "Name", &app.recipe_name),
        (
            RecipeField::ServingName,
            "Serving",
            &app.recipe_serving_name,
        ),
        (
            RecipeField::ServingGrams,
            "Serving (g)",
            &app.recipe_serving_grams,
        ),
        (RecipeField::Servings, "Servings", &app.recipe_servings),
    ];

    for (field, label, value) in &fields {
        let active = !is_search && app.recipe_field == *field;
        let cursor = if active { "▸ " } else { "  " };
        let style = if active {
            Style::default()
                .fg(app.theme.fg)
                .add_modifier(Modifier::BOLD)
        } else {
            dim
        };
        let val_display = if active {
            format!("{}_", value)
        } else if value.is_empty() {
            match field {
                RecipeField::ServingName => "e.g. 1 serving".to_string(),
                RecipeField::ServingGrams => "auto".to_string(),
                RecipeField::Servings => "1".to_string(),
                _ => String::new(),
            }
        } else {
            value.to_string()
        };
        let val_style = if active && *field == RecipeField::Servings && app.recipe_servings_selected
        {
            app.theme.selected()
        } else if active {
            Style::default().fg(app.theme.accent)
        } else if value.is_empty() {
            dim
        } else {
            Style::default().fg(app.theme.accent)
        };
        lines.push(Line::from(vec![
            Span::styled(cursor, style),
            Span::styled(format!("{:<14}", label), style),
            Span::styled(val_display, val_style),
        ]));
    }

    // Ingredients header
    lines.push(Line::from(""));
    let ing_active = !is_search && app.recipe_field == RecipeField::Ingredients;
    lines.push(Line::from(Span::styled(
        format!("  Ingredients ({})", app.recipe_ingredients.len()),
        if ing_active {
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(app.theme.accent)
        },
    )));

    // Leave room for the shortcut line even at the minimum terminal height.
    let rows = (inner.height as usize).saturating_sub(lines.len() + 2);
    if is_search {
        lines.push(Line::from(vec![
            Span::styled("  🔍 ", dim),
            Span::styled(
                format!("{}_", app.recipe_search_buffer),
                Style::default().fg(app.theme.accent),
            ),
        ]));
        let results = &app.recipe_search_results;
        let visible = rows.saturating_sub(1);
        let start = compute_search_scroll_offset(app.recipe_search_cursor, results.len(), visible);
        for (i, result) in results.iter().enumerate().skip(start).take(visible) {
            let selected = i == app.recipe_search_cursor;
            let cursor = if selected { "  ▸ " } else { "    " };
            let style = if selected {
                Style::default()
                    .fg(app.theme.fg)
                    .add_modifier(Modifier::BOLD)
            } else {
                dim
            };
            let name = truncate_str(&result.description, (width as usize).saturating_sub(8));
            lines.push(Line::from(vec![
                Span::styled(cursor, style),
                Span::styled(name, style),
            ]));
        }
    } else if app.recipe_ingredients.is_empty() {
        lines.push(Line::from(Span::styled(
            "    Press Enter or a to add...",
            dim,
        )));
    } else {
        let ingredients = &app.recipe_ingredients;
        let start = compute_search_scroll_offset(app.recipe_cursor, ingredients.len(), rows);
        for (i, ing) in ingredients.iter().enumerate().skip(start).take(rows) {
            let selected = ing_active && i == app.recipe_cursor;
            let cursor = if selected { "  ▸ " } else { "    " };
            let style = if selected {
                Style::default()
                    .fg(app.theme.fg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(app.theme.fg)
            };
            let editing = selected && app.input_mode == InputMode::RecipeAmount;
            let (amount, amount_style) = if editing {
                if app.recipe_amount_selected {
                    (format!("{}g", app.input_buffer), app.theme.selected())
                } else {
                    (
                        format!("{}_ g", app.input_buffer),
                        Style::default().fg(app.theme.accent),
                    )
                }
            } else {
                (format!("{}g", ing.gram_weight), dim)
            };
            let name_width = (inner.width as usize).saturating_sub(8 + amount.width());
            let name = truncate_str(&ing.food_name, name_width);
            let pad = " ".repeat(name_width.saturating_sub(name.width()) + 2);
            lines.push(Line::from(vec![
                Span::styled(cursor, style),
                Span::styled(name, style),
                Span::raw(pad),
                Span::styled(amount, amount_style),
            ]));
        }
    }

    // Footer
    lines.push(Line::from(""));
    let hint = match app.input_mode {
        InputMode::RecipeSearch => Span::styled("  ↑/↓: select  Enter: add  Esc: back", dim),
        InputMode::RecipeAmount if app.recipe_amount_grams().is_none() => Span::styled(
            "  Enter a weight above 0 g   Esc: cancel",
            Style::default().fg(app.theme.warning),
        ),
        InputMode::RecipeAmount => {
            Span::styled("  Type grams  Enter: apply  Esc: cancel edit", dim)
        }
        _ if ing_active && !app.recipe_ingredients.is_empty() => {
            Span::styled("  Enter: edit grams  a: add  d: delete  F10: save", dim)
        }
        _ => Span::styled("  Tab: next  F10: save  Esc: cancel", dim),
    };
    lines.push(Line::from(hint));

    f.render_widget(Paragraph::new(lines), inner);
}

fn render_nutrient_tooltip(f: &mut Frame, app: &App, hover: &HoverNutrient, area: Rect) {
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
    let profile = app.db.get_profile().unwrap_or_default();
    let sex = profile.sex.as_deref().unwrap_or("male");
    let age = profile.age.unwrap_or(30);
    let rda_target = app.cached_targets().effective(hover.nutrient_id, sex, age);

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
            w += 4 + format!("{:.0}{}", rda, hover.unit).len();
        }
        if let Some(ul) = t.ul {
            if t.rda.is_some() {
                w += 2;
            }
            w += 3 + format!("{:.0}{}", ul, hover.unit).len();
        }
        if t.rda.is_none() && t.ul.is_none() {
            w += 13;
        } // "No RDA/UL set"
        w
    } else {
        1 + 13 // " No RDA/UL set"
    };

    let title_w = hover.name.len() + 3; // " Name " + border
    let content_w = breakdown_w.max(rda_line_w).max(title_w);
    let tooltip_w = (content_w + 2).min(52) as u16; // +2 for borders
    let sep_lines = if !entries.is_empty() { 1 } else { 0 };
    let rda_lines = 1; // always rendered
    let no_data_line = if entries.is_empty() { 1 } else { 0 };
    let tooltip_h = (entries.len() + no_data_line + sep_lines + rda_lines + 2) as u16;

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

        let name_w = inner_w.saturating_sub(value_str.len() + pct_str.len() + 3);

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
            if app
                .db
                .nutrient_report(app.selected_date)
                .ok()
                .and_then(|r| r.amount(hover.nutrient_id))
                .is_some()
            {
                " Reported zero"
            } else {
                " No data today"
            },
            Style::default().fg(app.theme.fg_dim),
        )));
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
                    format!("{:.0}{}", rda, hover.unit),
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
                    format!("{:.0}{}", ul, hover.unit),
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
    let wrapped = wrap_words(desc, inner_w);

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
        } else if line.len() + 1 + word.len() <= max {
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
        let row = |value, goal, count| bars.draw("Test", value, "g", goal, Some(100.0), count);
        assert!(!row(None, Some(10.0), None).to_string().contains("0g"));
        assert!(row(Some(0.0), None, None).to_string().contains("0g"));
        assert!(row(Some(3.0), Some(3.0), Some((1, 2)))
            .to_string()
            .contains("1/2"));
        assert!(row(Some(99.7), Some(100.0), None)
            .to_string()
            .contains("99%"));
        assert_eq!(
            row(Some(101.0), None, None).spans.last().unwrap().style.fg,
            Some(theme.danger)
        );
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
    use super::compute_search_scroll_offset;

    // Window of 5 rows means we show foods at offset..offset+5 on screen.

    #[test]
    fn no_scroll_when_cursor_fits_in_first_window() {
        // Results fit entirely in the window — no scrolling needed even
        // if cursor moves through every visible row.
        for cursor in 0..5 {
            assert_eq!(
                compute_search_scroll_offset(cursor, 20, 5),
                0,
                "cursor {cursor} in first 5 rows should not scroll",
            );
        }
    }

    #[test]
    fn scrolls_so_cursor_is_last_visible_row_when_past_window() {
        // Cursor at index 5 with a 5-row window: scroll to 1 so the
        // visible slice is [1, 6) and cursor (5) is the last row.
        assert_eq!(compute_search_scroll_offset(5, 20, 5), 1);
        assert_eq!(compute_search_scroll_offset(6, 20, 5), 2);
        assert_eq!(compute_search_scroll_offset(19, 20, 5), 15);
    }

    #[test]
    fn cursor_on_create_row_shows_last_food_rows_worth() {
        // Cursor at result_count (the Create custom food row) pins
        // foods to the bottom so the user can read the last `food_rows`
        // foods above Create.
        assert_eq!(
            compute_search_scroll_offset(20, 20, 5),
            15,
            "Create cursor on 20-result list with 5-row window shows foods 15..20",
        );
    }

    #[test]
    fn small_result_set_with_cursor_on_create_does_not_scroll() {
        // 3 results + Create row, 5-row window — everything fits, no
        // scroll needed.
        assert_eq!(compute_search_scroll_offset(3, 3, 5), 0);
    }

    #[test]
    fn zero_food_rows_returns_zero_offset_no_panic() {
        // Degenerate case: terminal so small the food area has 0 rows.
        // Don't panic on underflow.
        assert_eq!(compute_search_scroll_offset(10, 20, 0), 0);
        assert_eq!(compute_search_scroll_offset(0, 0, 0), 0);
    }

    #[test]
    fn empty_results_clamps_to_zero() {
        // No foods, cursor on Create — nothing to skip.
        assert_eq!(compute_search_scroll_offset(0, 0, 5), 0);
    }
}

#[cfg(test)]
mod recipe_tests {
    use super::*;
    use crate::app::{RecipeField, RecipeIngredient};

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
        app.input_buffer = "12.5".into();
        let backend = ratatui::backend::TestBackend::new(MIN_COLS, MIN_ROWS);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let buf = terminal.backend().buffer();
        let rows: Vec<String> = (0..MIN_ROWS)
            .map(|y| (0..MIN_COLS).map(|x| buf[(x, y)].symbol()).collect())
            .collect();
        assert!(rows
            .iter()
            .any(|r| r.contains("▸ Ingredient 20") && r.contains("12.5_ g")));
        assert!(rows.iter().any(|r| r.contains("Esc: cancel edit")));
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
        let popup = options_overlay_rect(buf.area);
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
