//! Options, one row per setting.
use super::popup::{bold, on_off, Body, Hit, Popup};
use super::*;

/// The settings in the order they are shown and stepped through.
pub(crate) const SECTIONS: &[(&str, &[usize])] = &[
    (
        "Display",
        &[
            App::OPT_DESC,
            App::OPT_BREAKDOWN,
            App::OPT_OTHER,
            App::OPT_TEF,
        ],
    ),
    (
        "Behavior",
        &[
            App::OPT_CONFIRM_DELETE,
            App::OPT_SHOW_WATER,
            App::OPT_SHOW_NOTES,
            App::OPT_ONLINE,
        ],
    ),
    (
        "Appearance",
        &[App::OPT_THEME, App::OPT_WEIGHT_UNIT, App::OPT_HEIGHT_UNIT],
    ),
    (
        "Data",
        &[App::OPT_BACKUPS, App::OPT_EXPORT_CSV, App::OPT_SYNC],
    ),
    ("Targets", &[App::OPT_EDIT_TARGETS, App::OPT_RESET_TARGETS]),
    (
        "About",
        &[App::OPT_UPDATES, App::OPT_DETAILS, App::OPT_LEGAL],
    ),
];

enum Value {
    Switch(bool),
    Choice(&'static str),
    Page,
}

fn setting(app: &App, option: usize) -> (&'static str, Value) {
    use Value::*;
    let units = |metric, yes, no| Choice(if metric { yes } else { no });
    match option {
        App::OPT_DESC => (
            "Description tooltips",
            Switch(app.show_description_tooltips),
        ),
        App::OPT_BREAKDOWN => (
            "Food breakdown tooltips",
            Switch(app.show_breakdown_tooltips),
        ),
        App::OPT_OTHER => ("Other tooltips", Switch(app.show_other_tooltips)),
        App::OPT_TEF => ("Thermic effect of food", Switch(app.tef_enabled)),
        App::OPT_CONFIRM_DELETE => ("Confirm before deleting", Switch(app.confirm_before_delete)),
        App::OPT_SHOW_WATER => ("Show water tracker", Switch(app.show_water_tracker)),
        App::OPT_SHOW_NOTES => ("Show notes row", Switch(app.show_notes_row)),
        App::OPT_ONLINE => ("Always look up barcodes online", Switch(app.online.always)),
        App::OPT_THEME => ("Theme", Choice(app.theme.preset_name)),
        App::OPT_WEIGHT_UNIT => ("Weight units", units(app.weight_unit_kg, "kg", "lbs")),
        App::OPT_HEIGHT_UNIT => ("Height units", units(app.height_unit_cm, "cm", "ft'in")),
        App::OPT_BACKUPS => ("Automatic backups", Switch(app.automatic_backups.enabled)),
        App::OPT_EXPORT_CSV => ("Export diary to CSV", Page),
        App::OPT_SYNC => ("Sync & Storage", Page),
        App::OPT_EDIT_TARGETS => ("Edit Nutrient Targets", Page),
        App::OPT_RESET_TARGETS => ("Reset All Targets to Default", Page),
        App::OPT_UPDATES => ("Check for Updates", Page),
        App::OPT_DETAILS => ("Copy Details", Page),
        _ => ("Legal & Disclaimer", Page),
    }
}

pub(super) fn render(f: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let mut body = Body::new(t, area, 60);
    let (mut chosen, mut place, mut count) = (0, 0, 0);
    for (section, options) in SECTIONS {
        body.heading(section);
        for &option in *options {
            count += 1;
            if option == app.options_cursor {
                (chosen, place) = (body.rows.len(), count);
            }
            let (label, value) = setting(app, option);
            let note = match option {
                App::OPT_THEME if app.config.theme.preset.is_some() => "Session only   ".into(),
                App::OPT_BACKUPS => match app.automatic_backups.days.first() {
                    Some(day) => day.format("Last %b %-d   ").to_string(),
                    None => String::new(),
                },
                _ => String::new(),
            };
            let mut right = Line::from(Span::styled(note, t.muted()));
            let mut arrows = vec![];
            match value {
                Value::Switch(on) => right.push_span(on_off(t, on)),
                Value::Choice(name) => {
                    right.push_span(Span::styled("‹ ", t.muted()));
                    right.push_span(Span::styled(name, bold(t.accent)));
                    right.push_span(Span::styled(" ›", t.muted()));
                    let before = name.width() + 2;
                    arrows = vec![
                        (0..2, Hit::Step(option, true)),
                        (before..before + 2, Hit::Step(option, false)),
                    ];
                }
                Value::Page => right.push_span(Span::styled("›", t.muted())),
            }
            let here = option == app.options_cursor;
            let mark = if here { "▸ " } else { "  " };
            let label = Span::styled(label, t.fg);
            body.choice_with(here, mark, label, right, option, arrows);
        }
    }
    let (_, value) = setting(app, app.options_cursor);
    let act = match value {
        Value::Switch(_) => ("Enter", "Toggle"),
        Value::Choice(_) => ("←→", "Change"),
        Value::Page => ("Enter", "Open"),
    };
    let keys = [
        ("↑↓", "Move"),
        act,
        ("s", "Sync"),
        ("u", "Updates"),
        ("Esc", "Exit"),
    ];
    let popup = Popup::new(t, area, 60, body.rows.len(), &[&keys]);
    let visible = usize::from(popup.body.height);
    // The first heading comes back into view with the first setting.
    let chosen = if chosen == 1 { 0 } else { chosen };
    let top = popup::top(app, chosen, body.rows.len(), visible);
    let up = if top > 0 { "↑ " } else { "" };
    let more = top + visible < body.rows.len();
    let down = if more { " ↓" } else { "" };
    popup.frame(f, app, "Options", &format!("{up}{place} / {count}{down}"));
    popup.rows(f, app, 0, body.rows.into_iter().skip(top));
}
