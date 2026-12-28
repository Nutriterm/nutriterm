use super::NutrientBars;

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::app::App;
use crate::nutrition::{
    NutrientEntry, CARBOHYDRATE, CARB_BREAKDOWN, ENERGY_KCAL, ESSENTIAL_AMINO_ACIDS,
    EXTRA_VITAMINS, FAT_BREAKDOWN, MINERAL_NUTRIENTS, OTHER_AMINO_ACIDS, OTHER_NUTRIENTS, PROTEIN,
    TOTAL_FAT, VITAMIN_NUTRIENTS,
};

pub fn left_width(width: u16) -> u16 {
    if width < 80 {
        width
    } else {
        width.div_ceil(2)
    }
}

/// Use the same limits for keyboard, mouse and rendering after a resize.
pub fn scroll_limit(width: u16, height: u16) -> usize {
    let (left, right) = line_nutrient_maps();
    let rows = if left_width(width) == width {
        left.len()
    } else {
        left.len().max(right.len())
    };
    // One trailing spacer, three tab rows, two borders and the status row.
    rows.saturating_sub(1 + usize::from(height.saturating_sub(6)))
}

pub fn render(f: &mut Frame, app: &App, area: Rect) {
    // On narrow terminals (<80 cols), show only the left panel (Macros).
    // The right panel (Vitamins & Minerals) requires scrolling anyway,
    // so hiding it on narrow screens keeps the layout usable.
    let single_col = left_width(area.width) == area.width;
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

    let profile = app.drawn(app.db.get_profile());
    let sex = profile.sex.as_deref().unwrap_or("male");
    let age = profile.age.unwrap_or(30);

    let report = app.drawn(app.db.nutrient_report(app.selected_date));
    let scroll = app
        .dashboard_scroll
        .min(scroll_limit(area.width, f.area().height));

    // Left column: Summary + Fat Breakdown + Carb Breakdown + Amino Acids
    render_left_panel(f, app, cols[0], &report, &profile, scroll);

    // Right column: Vitamins + Carotenoids + Minerals + Other
    if !single_col {
        render_right_panel(f, app, cols[1], &report, sex, age, scroll);
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "render helper taking the pieces of the frame it draws"
)]
fn render_left_panel(
    f: &mut Frame,
    app: &App,
    area: Rect,
    report: &crate::db::NutrientReport,
    profile: &crate::db::UserProfile,
    scroll: usize,
) {
    let sex = profile.sex.as_deref().unwrap_or("male");
    let age = profile.age.unwrap_or(30);
    let cal_target = app.budget_on(app.selected_date, profile);
    let block = Block::default()
        .title(Span::styled(
            " Macros & Amino Acids ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.border));

    let inner = block.inner(area);
    f.render_widget(block, area);
    let w = inner.width as usize;

    let mut lines: Vec<Line> = Vec::new();

    // Summary
    let targets = app.cached_targets();
    let bars = NutrientBars {
        name_width: 18,
        width: w,
        theme: &app.theme,
        report,
    };
    for (id, label) in [
        (ENERGY_KCAL, "Energy"),
        (PROTEIN, "Protein"),
        (CARBOHYDRATE, "Carbohydrate"),
        (TOTAL_FAT, "Total Fat"),
    ] {
        lines.push(bars.target(id, label, targets.goal(id, profile, cal_target)));
    }
    lines.push(Line::from(""));

    // Fat Breakdown
    add_section(
        "Fats",
        FAT_BREAKDOWN,
        report,
        &targets,
        cal_target,
        sex,
        age,
        w,
        &app.theme,
        &mut lines,
    );

    // Carb Breakdown
    add_section(
        "Carbs",
        CARB_BREAKDOWN,
        report,
        &targets,
        cal_target,
        sex,
        age,
        w,
        &app.theme,
        &mut lines,
    );

    // Essential Amino Acids
    add_section(
        "Essential Amino Acids",
        ESSENTIAL_AMINO_ACIDS,
        report,
        &targets,
        cal_target,
        sex,
        age,
        w,
        &app.theme,
        &mut lines,
    );

    // Other Amino Acids
    add_section(
        "Other Amino Acids",
        OTHER_AMINO_ACIDS,
        report,
        &targets,
        cal_target,
        sex,
        age,
        w,
        &app.theme,
        &mut lines,
    );

    let visible: Vec<Line> = lines.into_iter().skip(scroll).collect();
    f.render_widget(Paragraph::new(visible), inner);
}

fn render_right_panel(
    f: &mut Frame,
    app: &App,
    area: Rect,
    report: &crate::db::NutrientReport,
    sex: &str,
    age: u32,
    scroll: usize,
) {
    let block = Block::default()
        .title(Span::styled(
            " Vitamins & Minerals ",
            Style::default()
                .fg(app.theme.accent)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(app.theme.border));

    let inner = block.inner(area);
    f.render_widget(block, area);
    let w = inner.width as usize;

    let mut lines: Vec<Line> = Vec::new();

    // Vitamins
    let targets = app.cached_targets();
    add_section(
        "Vitamins",
        VITAMIN_NUTRIENTS,
        report,
        &targets,
        None,
        sex,
        age,
        w,
        &app.theme,
        &mut lines,
    );

    // Extra vitamins & carotenoids
    add_section(
        "Carotenoids",
        EXTRA_VITAMINS,
        report,
        &targets,
        None,
        sex,
        age,
        w,
        &app.theme,
        &mut lines,
    );

    // Minerals
    add_section(
        "Minerals",
        MINERAL_NUTRIENTS,
        report,
        &targets,
        None,
        sex,
        age,
        w,
        &app.theme,
        &mut lines,
    );

    // Other
    add_section(
        "Other",
        OTHER_NUTRIENTS,
        report,
        &targets,
        None,
        sex,
        age,
        w,
        &app.theme,
        &mut lines,
    );

    let visible: Vec<Line> = lines.into_iter().skip(scroll).collect();
    f.render_widget(Paragraph::new(visible), inner);
}

/// Build line→nutrient_id maps for each dashboard panel.
/// Returns (left_map, right_map) where each entry is Some(nutrient_id) or None.
#[allow(
    clippy::vec_init_then_push,
    reason = "one push per rendered line, mirroring the render code"
)]
pub fn line_nutrient_maps() -> (Vec<Option<i64>>, Vec<Option<i64>>) {
    let mut left: Vec<Option<i64>> = Vec::new();
    // Summary: Energy, Protein, Carbs, Fat, blank
    left.push(Some(ENERGY_KCAL));
    left.push(Some(PROTEIN));
    left.push(Some(CARBOHYDRATE));
    left.push(Some(TOTAL_FAT));
    left.push(None); // blank

    fn add_section_map(entries: &[NutrientEntry], map: &mut Vec<Option<i64>>) {
        map.push(None); // section header
        for &(nid, _) in entries {
            map.push(Some(nid));
        }
        map.push(None); // blank after section
    }

    add_section_map(FAT_BREAKDOWN, &mut left);
    add_section_map(CARB_BREAKDOWN, &mut left);
    add_section_map(ESSENTIAL_AMINO_ACIDS, &mut left);
    add_section_map(OTHER_AMINO_ACIDS, &mut left);

    let mut right: Vec<Option<i64>> = Vec::new();
    add_section_map(VITAMIN_NUTRIENTS, &mut right);
    add_section_map(EXTRA_VITAMINS, &mut right);
    add_section_map(MINERAL_NUTRIENTS, &mut right);
    add_section_map(OTHER_NUTRIENTS, &mut right);

    (left, right)
}

#[allow(
    clippy::too_many_arguments,
    reason = "render helper taking the pieces of the frame it draws"
)]
fn add_section(
    title: &str,
    entries: &[NutrientEntry],
    report: &crate::db::NutrientReport,
    targets: &crate::app::NutrientTargets,
    budget: Option<f64>,
    sex: &str,
    age: u32,
    width: usize,
    theme: &crate::theme::Theme,
    lines: &mut Vec<Line>,
) {
    lines.push(Line::from(Span::styled(
        format!("  {}", title.to_uppercase()),
        Style::default()
            .fg(theme.fg_dim)
            .add_modifier(Modifier::BOLD),
    )));
    let bars = NutrientBars {
        name_width: 18,
        width,
        theme,
        report,
    };
    for &(nid, name) in entries {
        lines.push(bars.target(nid, name, targets.effective_on(nid, sex, age, budget)));
    }
    lines.push(Line::from(""));
}
