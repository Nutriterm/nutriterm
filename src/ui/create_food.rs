// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
//! The create dialogs own their entire footer, including validation feedback.
use super::popup::{key, opposite, Hit};
use super::{clear, search_top, truncate_str};
use crate::app::{typed_number, App, CreateFoodField, CreateFoodMethod, InputMode, RecipeField};
use crate::numbers;
use crate::theme::Theme;
use crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType};
use ratatui::Frame;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub(crate) type Shortcut = (&'static str, &'static str);
const NEXT: Shortcut = ("Tab/Enter/↓", "Next");
const PREVIOUS: Shortcut = ("Shift+Tab/↑", "Previous");
const CANCEL: Shortcut = ("Esc", "Cancel");
const SAVE: Shortcut = ("F10", "Save recipe");

/// In a recipe, the rows after its four fields are ingredients, or the foods
/// found for one.
pub(crate) const FIRST_INGREDIENT: usize = 4;

const PICKER_HEIGHT: u16 = 8;
const FIRST_CHOICE: u16 = 1;
pub(crate) const CHOICES: [(CreateFoodMethod, Shortcut); 2] = [
    (CreateFoodMethod::Manual, ("m/1", "Enter nutrition by hand")),
    (
        CreateFoodMethod::Recipe,
        ("r/2", "Build a recipe from ingredients"),
    ),
];

fn popup_rect(area: Rect, height: u16) -> Rect {
    let width = area.width.min(66);
    let height = area.height.min(height);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

pub(super) fn render(f: &mut Frame, app: &App, area: Rect) {
    let (title, height) = match app.input_mode {
        InputMode::CreateFoodPicker => ("Create Custom Food", PICKER_HEIGHT),
        InputMode::CreateFood => ("Create Custom Food", 19),
        InputMode::RecipeSearch => ("Create from Ingredients", 22),
        InputMode::CreateFoodRecipe | InputMode::RecipeAmount => (
            "Create from Ingredients",
            13 + app.recipe_ingredients.len().clamp(2, 9) as u16,
        ),
        _ => return,
    };
    let labelled_title;
    let title = match (&app.create_food_barcode, &app.input_mode) {
        (Some(code), InputMode::CreateFoodPicker | InputMode::CreateFood) => {
            labelled_title = format!("Create food · {code}");
            &labelled_title
        }
        _ => title,
    };
    let popup = popup_rect(area, height);
    clear(f, app, popup);
    let t = &app.theme;
    let accent = Style::new().fg(t.accent).add_modifier(Modifier::BOLD);
    let mut block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(t.accent))
        .title(Span::styled(format!(" {title} "), accent));
    if app.input_mode != InputMode::CreateFoodPicker {
        block = block
            .title(Line::from(Span::styled(" * Required ", Style::new().fg(t.fg))).right_aligned());
    }
    if app.input_mode == InputMode::CreateFood && app.create_food_online.is_some() {
        let credit = " © Open Food Facts contributors · ODbL 1.0 ";
        block = block.title_bottom(Span::styled(credit, Style::new().fg(t.fg_dim)));
    }
    f.render_widget(block, popup);
    let mut form = Form {
        frame: f,
        app,
        t,
        accent,
        body: Rect::new(popup.x + 3, popup.y + 1, popup.width - 6, popup.height - 2),
    };
    match app.input_mode {
        InputMode::CreateFoodPicker => {
            for (i, (method, shortcut)) in CHOICES.into_iter().enumerate() {
                let y = FIRST_CHOICE + i as u16;
                let shortcut = match (method, &app.create_food_barcode) {
                    (CreateFoodMethod::Manual, Some(_)) => {
                        (shortcut.0, "Enter nutrition and save barcode")
                    }
                    _ => shortcut,
                };
                form.text(2, y, shortcut.1, Style::new().fg(t.fg));
                form.shortcut(form.body.width - 6, y, 0, (shortcut.0, ""));
                form.hit(0, y, form.body.width, Hit::Row(i));
                if method == app.create_food_method {
                    form.text(0, y, "▸", accent);
                    let row = Rect::new(form.body.x, form.body.y + y, form.body.width, 1);
                    form.frame.buffer_mut().set_style(row, accent);
                }
            }
            let y = form.body.height - 1;
            let third = form.body.width / 3;
            form.rule(y - 1);
            form.shortcut(0, y, 7, ("↑/↓", "Move"));
            form.shortcut(third, y, 7, ("Enter", "Open"));
            form.shortcut(2 * third, y, 7, CANCEL);
        }
        InputMode::CreateFood => form.manual(),
        _ => form.recipe(),
    }
}

struct Form<'a, 'b> {
    frame: &'a mut Frame<'b>,
    app: &'a App,
    t: &'a Theme,
    accent: Style,
    body: Rect,
}

// Editing happens at the end of the field. Keep the cursor in view even for
// long names, and count terminal columns rather than bytes.
pub(super) fn tail(value: &str, width: usize) -> &str {
    let mut left = width;
    for (i, ch) in value.char_indices().rev() {
        let Some(remaining) = left.checked_sub(ch.width().unwrap_or(0)) else {
            return &value[i + ch.len_utf8()..];
        };
        left = remaining;
    }
    value
}

fn grams(n: f64) -> String {
    if !(0.01..1e9).contains(&n) {
        return format!("{n:.2e}");
    }
    format!("{n:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

impl Form<'_, '_> {
    /// What a click on `width` columns from here does.
    fn hit(&self, x: u16, y: u16, width: u16, hit: Hit) {
        let b = self.body;
        let area = Rect::new(b.x + x, b.y + y, width, 1);
        self.app.popup.borrow_mut().add(area.intersection(b), hit);
    }

    fn text(&mut self, x: u16, y: u16, text: &str, style: Style) {
        let b = self.body;
        self.frame
            .buffer_mut()
            .set_stringn(b.x + x, b.y + y, text, (b.width - x) as usize, style);
    }

    fn dim(&self) -> Style {
        Style::new().fg(self.t.fg_dim)
    }

    fn rule(&mut self, y: u16) {
        self.text(
            0,
            y,
            &"─".repeat(self.body.width as usize),
            Style::new().fg(self.t.border),
        );
    }

    fn section(&mut self, y: u16, title: &str, note: &str) {
        self.rule(y);
        self.text(0, y, &format!("  {title} "), self.accent);
        if !note.is_empty() {
            let note = truncate_str(note, 24);
            self.text(
                self.body.width - note.width() as u16 - 1,
                y,
                &format!(" {note}"),
                Style::new().fg(self.t.fg),
            );
        }
    }

    fn shortcut(&mut self, x: u16, y: u16, label: u16, (keys, action): Shortcut) {
        let mut pos = x;
        let mut events = vec![];
        for name in keys.split('/') {
            if pos > x {
                self.text(pos, y, " / ", self.dim());
                pos += 3;
            }
            self.text(pos, y, name, self.accent);
            let width = name.width() as u16;
            if let Some((event, _)) = key(name) {
                self.hit(pos, y, width, Hit::Key(event));
                events.push(event);
            }
            pos += width;
        }
        if !action.is_empty() {
            let at = (x + label).max(pos + 2);
            self.text(at, y, action, Style::new().fg(self.t.fg));
            // The words do what any of the keys does, unless those differ.
            let differ = matches!(events[..], [a, b, ..] if opposite(a, b));
            if let Some(&event) = events.first().filter(|_| !differ) {
                self.hit(x, y, at + action.width() as u16 - x, Hit::Key(event));
            }
        }
    }

    // Reserve the footer first so scrolling can never push a key or an error
    // off the screen. Return the first row unavailable to the list above it.
    fn footer(&mut self, keys: &[Shortcut], error: Option<&str>) -> u16 {
        let divider = self.body.height - keys.len().div_ceil(2) as u16 - 1;
        if let Some(message) = error {
            self.text(
                0,
                divider,
                &truncate_str(message, self.body.width as usize),
                Style::new().fg(self.t.danger),
            );
        } else {
            self.rule(divider);
        }
        // Keep action names aligned, with less space for single-key commands.
        let label = if keys.contains(&PREVIOUS) { 17 } else { 8 };
        for (i, &key) in keys.iter().enumerate() {
            let x = if i % 2 == 0 {
                0
            } else {
                self.body.width / 2 + 2
            };
            self.shortcut(x, divider + 1 + i as u16 / 2, label, key);
        }
        divider
    }

    fn field(&mut self, y: u16, label: &str, value: &str, hint: &str, unit: &str, active: bool) {
        let style = if active {
            self.accent
        } else {
            Style::new().fg(self.t.fg)
        };
        if active {
            self.text(0, y, "▸", style);
        }
        self.text(2, y, label, style);
        self.text(20, y, "│", Style::new().fg(self.t.border));
        let end = self.body.width - unit.len() as u16;
        let space = (end - 23) as usize;
        if value.is_empty() {
            if active {
                self.text(22, y, "_", style);
            }
            if !active || hint != "—" {
                self.text(22 + 2 * u16::from(active), y, hint, self.dim());
            }
        } else if active {
            self.text(22, y, &format!("{}_", tail(value, space - 1)), style);
        } else {
            self.text(
                22,
                y,
                &truncate_str(value, space),
                Style::new().fg(self.t.accent),
            );
        }
        if !unit.is_empty() {
            self.text(end, y, unit, style);
        }
    }

    fn manual(&mut self) {
        use CreateFoodField::*;
        let app = self.app;
        // At 60×16 only the blank rows go away, never fields or shortcuts.
        let mut y = u16::from(self.body.height >= 16);
        let ml = app.create_food_in_ml();
        for (i, &field) in CreateFoodField::ALL.iter().enumerate() {
            if field == Calories {
                y += u16::from(self.body.height >= 17);
                let note = if ml {
                    "1 ml counts as 1 g"
                } else {
                    "Leave blank if unknown"
                };
                self.section(y, "Nutrition per serving", note);
                y += 1;
            }
            let label = match field {
                Name => "Name *",
                ServingGrams if ml => "Serving size *",
                ServingGrams => "Serving weight *",
                _ => field.label(),
            };
            let unit = match field {
                Name | ServingName => "",
                ServingGrams if ml => "ml",
                Calories => "kcal",
                Sodium => "mg",
                _ => "g",
            };
            self.field(
                y,
                label,
                &app.create_food_values[i],
                field.placeholder(),
                unit,
                field == app.create_food_field,
            );
            self.hit(0, y, self.body.width, Hit::Row(i));
            y += 1;
        }
        let keys: &[Shortcut] = if app.create_food_field == Sodium {
            &[
                ("Tab/↓", "First field"),
                PREVIOUS,
                ("Enter/F10", "Save food"),
                CANCEL,
            ]
        } else {
            &[NEXT, PREVIOUS, ("F10", "Save food"), CANCEL]
        };
        self.footer(keys, app.status_msg.as_deref());
    }

    fn recipe(&mut self) {
        use RecipeField::*;
        let app = self.app;
        let items = &app.recipe_ingredients;
        let total: f64 = items.iter().map(|i| i.gram_weight).sum();
        let auto = match typed_number(&app.recipe_servings, numbers::RECIPE_SERVINGS) {
            Ok(Some(n)) if total > 0.0 => {
                format!("Auto · {} g", grams(total / n))
            }
            _ => "Auto from ingredients".to_string(),
        };
        let fields = [
            (Name, "Name *", &app.recipe_name, "e.g. Breakfast bowl"),
            (
                ServingName,
                "Serving name",
                &app.recipe_serving_name,
                "e.g. 1 bowl",
            ),
            (
                ServingGrams,
                if app.recipe_serving_grams.is_empty() {
                    "Serving weight"
                } else {
                    "Fixed weight"
                },
                &app.recipe_serving_grams,
                auto.as_str(),
            ),
            (Servings, "Servings *", &app.recipe_servings, "e.g. 2"),
        ];
        for (i, (field, label, value, hint)) in fields.iter().enumerate() {
            let active =
                app.input_mode == InputMode::CreateFoodRecipe && *field == app.recipe_field;
            let unit = if *field == ServingGrams && !value.is_empty() {
                "g"
            } else {
                ""
            };
            let y = i as u16 + 1;
            self.field(y, label, value, hint, unit, active);
            self.hit(0, y, self.body.width, Hit::Row(i));
            if active && *field == Servings && app.recipe_servings_selected {
                self.text(22, y, &format!("{value} "), self.t.selected());
            }
        }
        if app.input_mode == InputMode::CreateFoodRecipe && app.recipe_field == ServingGrams {
            let hint = if app.recipe_serving_grams.is_empty() {
                "Calculated from ingredients · type to fix weight".to_string()
            } else {
                format!("Del  Calculate from ingredients · {auto}")
            };
            self.text(2, 5, &hint, self.dim());
            if !app.recipe_serving_grams.is_empty() {
                let width = hint.split(" · ").next().unwrap_or_default().width() as u16;
                self.hit(2, 5, width, Hit::from(KeyCode::Delete));
            }
        }
        let note = if items.is_empty() {
            String::new()
        } else {
            format!("{} g total", grams(total))
        };
        self.section(6, &format!("Ingredients ({}) *", items.len()), &note);
        if app.input_mode == InputMode::RecipeSearch {
            self.search();
            return;
        }

        let focused = app.recipe_field == Ingredients;
        let editing = app.input_mode == InputMode::RecipeAmount;
        let keys: &[Shortcut] = if editing {
            &[("Enter", "Apply"), ("Esc", "Cancel edit"), SAVE]
        } else if !focused {
            &[NEXT, PREVIOUS, SAVE, CANCEL]
        } else if items.is_empty() {
            &[("Enter/a", "Add"), PREVIOUS, SAVE, CANCEL]
        } else {
            &[
                ("↑/↓", "Move"),
                ("Enter", "Edit grams"),
                ("a", "Add"),
                ("d", "Remove"),
                SAVE,
                CANCEL,
            ]
        };
        let missing = editing && app.recipe_amount_grams().is_none();
        let hint = missing.then_some("Enter a weight above 0 g");
        let error = app.status_msg.as_deref().or(hint);
        let rows = (self.footer(keys, error) - 7) as usize;
        if items.is_empty() {
            if focused {
                self.text(0, 7, "▸ Choose the first ingredient", self.accent);
            } else {
                self.text(2, 7, "No ingredients yet", self.dim());
            }
            self.hit(0, 7, self.body.width, Hit::Row(FIRST_INGREDIENT));
        }
        let start = search_top(app, app.recipe_cursor, items.len(), rows);
        for (i, item) in items.iter().enumerate().skip(start).take(rows) {
            let y = 7 + (i - start) as u16;
            let selected = focused && i == app.recipe_cursor;
            let (amount, style) = if selected && editing {
                let value = tail(&app.input_buffer, 20);
                if app.recipe_amount_selected {
                    (format!("{value} g"), self.t.selected())
                } else {
                    (format!("{value}_ g"), self.accent)
                }
            } else {
                (
                    format!("{} g", item.gram_weight),
                    Style::new().fg(self.t.fg),
                )
            };
            let amount = truncate_str(&amount, 24);
            let x = self.body.width - amount.width() as u16;
            self.item(y, &item.food_name, selected, x - 2);
            self.hit(0, y, self.body.width, Hit::Row(FIRST_INGREDIENT + i));
            self.text(x, y, &amount, style);
        }
    }

    fn item(&mut self, y: u16, name: &str, selected: bool, width: u16) {
        let style = if selected {
            self.text(0, y, "▸", self.accent);
            self.accent
        } else {
            Style::new().fg(self.t.fg)
        };
        self.text(2, y, &truncate_str(name, (width - 2) as usize), style);
    }

    fn search(&mut self) {
        let app = self.app;
        self.field(
            7,
            "Search",
            &app.recipe_search_buffer,
            "Type a food name",
            "",
            true,
        );
        let rows = (self.footer(
            &[("↑/↓", "Select"), ("Enter", "Add 100 g"), ("Esc", "Back")],
            None,
        ) - 8) as usize;
        let results = &app.recipe_search_results;
        if app.recipe_search_buffer.len() < 2 {
            self.text(2, 8, "Type at least 2 characters", self.dim());
        } else if app.pending_recipe_search_at.is_some() {
            self.text(2, 8, "Searching…", self.dim());
        } else if results.is_empty() {
            self.text(2, 8, "No matches", self.dim());
        } else {
            let cursor = app.recipe_search_cursor;
            let start = search_top(app, cursor, results.len(), rows);
            for (i, result) in results.iter().enumerate().skip(start).take(rows) {
                let y = 8 + (i - start) as u16;
                self.item(y, &result.description, i == cursor, self.body.width);
                self.hit(0, y, self.body.width, Hit::Row(FIRST_INGREDIENT + i));
            }
        }
    }
}
