//! Fast ways to log from the diary: repeat a recent food with its last
//! serving (`r`), or add calories without choosing a food (`A`).
//!
//! Both write ordinary diary entries, so undo, editing, exports and sync
//! treat them like any other food.
use super::{App, InputMode};
use crate::db::RecentFood;
use crate::numbers::{self, NumberError};
use crate::ui;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

/// One digit reaches every row.
const RECENT_LIMIT: usize = 9;

#[derive(Default)]
pub(crate) struct Recent {
    pub(crate) foods: Vec<RecentFood>,
    pub(crate) cursor: usize,
}

impl App {
    /// The meal under the cursor. On the weight and note rows above the
    /// meals, keep the last meal used when this day has it.
    pub(super) fn logging_meal(&self) -> String {
        self.current_cursor_meal()
            .or_else(|| {
                self.meals
                    .iter()
                    .find(|meal| **meal == self.search_meal)
                    .or_else(|| self.meals.first())
                    .cloned()
            })
            .unwrap_or_else(|| self.search_meal.clone())
    }

    /// Tab order of the day's meals, wrapping at both ends.
    pub(super) fn cycle_search_meal(&mut self, forward: bool) {
        let count = self.meals.len();
        let next = match self.meals.iter().position(|m| *m == self.search_meal) {
            Some(i) if forward => (i + 1) % count,
            Some(i) => (i + count - 1) % count,
            None if forward => 0,
            None => count.saturating_sub(1),
        };
        if let Some(meal) = self.meals.get(next) {
            self.search_meal = meal.clone();
        }
    }

    pub(super) fn open_repeat(&mut self) {
        let Some(foods) = self.read(self.db.recent_foods(RECENT_LIMIT)) else {
            return;
        };
        if foods.is_empty() {
            self.set_status("Nothing to repeat yet. Press a to add a food.");
            return;
        }
        self.recent = Recent { foods, cursor: 0 };
        self.search_meal = self.logging_meal();
        self.input_mode = InputMode::Repeat;
    }

    pub(super) fn open_quick_calories(&mut self) {
        self.search_meal = self.logging_meal();
        self.input_buffer.clear();
        self.input_mode = InputMode::QuickCalories;
    }

    pub(super) fn handle_repeat_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.input_mode = InputMode::Normal,
            KeyCode::Down => {
                self.recent.cursor = (self.recent.cursor + 1).min(self.recent.foods.len() - 1);
            }
            KeyCode::Up => self.recent.cursor = self.recent.cursor.saturating_sub(1),
            KeyCode::Tab => self.cycle_search_meal(true),
            KeyCode::BackTab => self.cycle_search_meal(false),
            // `r` is left out on purpose. A held key would otherwise open this
            // list and log from it over and over.
            KeyCode::Enter => self.repeat_food(self.recent.cursor),
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                if let Some(i) = c.to_digit(10).and_then(|n| n.checked_sub(1)) {
                    self.repeat_food(i as usize);
                }
            }
            _ => {}
        }
    }

    pub(super) fn handle_repeat_mouse(&mut self, mouse: MouseEvent, area: Rect) {
        let step = match mouse.kind {
            MouseEventKind::ScrollDown => KeyCode::Down,
            MouseEventKind::ScrollUp => KeyCode::Up,
            MouseEventKind::Down(MouseButton::Left) => {
                let popup = ui::quick_log::repeat_rect(area, self.recent.foods.len());
                if !popup.contains((mouse.column, mouse.row).into()) {
                    self.input_mode = InputMode::Normal;
                } else if let Some(i) = ui::quick_log::repeat_index_at(popup, mouse.row) {
                    self.repeat_food(i);
                }
                return;
            }
            _ => return,
        };
        self.handle_repeat_key(step.into());
    }

    fn repeat_food(&mut self, index: usize) {
        let Some(food) = self.recent.foods.get(index).cloned() else {
            return;
        };
        let Some(current) = self.read(self.db.get_food(food.food_id)) else {
            return;
        };
        // Another window or a sync can retire a food while the list is open.
        if current.is_none() {
            self.input_mode = InputMode::Normal;
            self.set_status("Food unavailable. Press r for the current list.");
            return;
        }
        let saved = self.db.add_diary_entry(
            self.selected_date,
            &self.search_meal,
            food.food_id,
            food.quantity,
            food.unit.as_deref(),
            food.grams,
        );
        if let Some(entry_id) = self.check_write(saved) {
            let notice = self.sync_panel.catalog_notice(&self.db, food.food_id);
            self.finish_quick_log(entry_id, notice);
        }
    }

    pub(super) fn handle_quick_calories_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.input_mode = InputMode::Normal;
                self.input_buffer.clear();
            }
            KeyCode::Tab => self.cycle_search_meal(true),
            KeyCode::BackTab => self.cycle_search_meal(false),
            KeyCode::Backspace => {
                self.input_buffer.pop();
            }
            // Show every character typed. Dropping a stray separator would
            // turn 87,5 into 875.
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.input_buffer.push(c);
            }
            KeyCode::Enter => self.save_quick_calories(),
            _ => {}
        }
    }

    pub(super) fn save_quick_calories(&mut self) {
        let kcal = match numbers::parse(&self.input_buffer) {
            Ok(kcal) if (1.0..=crate::db::MAX_QUICK_KCAL).contains(&kcal) => kcal,
            Err(error @ NumberError::Ambiguous { .. }) => return self.refuse(error),
            _ => {
                return self.refuse(format!(
                    "Enter 1 to {} kcal",
                    ui::format_count(crate::db::MAX_QUICK_KCAL as i64)
                ))
            }
        };
        let saved = self
            .db
            .add_quick_calories(self.selected_date, &self.search_meal, kcal);
        let Some((entry_id, created)) = self.check_write(saved) else {
            return;
        };
        if created {
            self.rebuild_search_index();
        }
        self.input_buffer.clear();
        self.finish_quick_log(entry_id, None);
    }

    /// Leave the cursor on the new entry, ready for `e`, `d` or another log.
    fn finish_quick_log(&mut self, entry_id: i64, notice: Option<String>) {
        self.input_mode = InputMode::Normal;
        self.refresh_diary();
        self.push_added(entry_id);
        let row = self.diary_rows.iter().position(|row| {
            matches!(row, super::DiaryRow::FoodEntry { entry_idx }
                if self.diary_entries.get(*entry_idx).is_some_and(|e| e.id == entry_id))
        });
        if let Some(row) = row {
            self.diary_cursor = row;
            self.update_diary_scroll();
        }
        let added = || format!("Added to {} · Ctrl+Z to undo", self.search_meal);
        self.set_status(&notice.unwrap_or_else(added));
    }
}

#[cfg(test)]
mod tests {
    use super::super::DiaryRow;
    use super::*;
    use crate::config::Config;
    use crate::db::{Database, QUICK_CALORIES};
    use crossterm::event::KeyCode::*;

    fn app() -> App {
        let db = Database::open_in_memory().unwrap();
        db.set_setting(crate::legal::ACK_SETTING_KEY, "2026-01-01T00:00:00")
            .unwrap();
        App::new(Config::default(), db)
    }

    fn keys(app: &mut App, codes: &[KeyCode]) {
        for code in codes {
            app.handle_key(KeyEvent::from(*code));
        }
    }

    fn food(app: &App, name: &str) -> i64 {
        app.db.create_custom_food(name, 200., 5., 6., 7.).unwrap()
    }

    /// Log on an earlier day so today starts empty.
    fn eaten(app: &App, food: i64, qty: f64, unit: Option<&str>, grams: f64) {
        let day = app.selected_date.pred_opt().unwrap();
        app.db
            .add_diary_entry(day, "Breakfast", food, qty, unit, grams)
            .unwrap();
    }

    fn on_meal(app: &mut App, meal: &str) {
        app.diary_cursor = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::MealHeader { meal_name } if meal_name == meal))
            .unwrap();
    }

    fn rows(app: &App) -> Vec<(String, String, f64, Option<String>, f64)> {
        app.db
            .get_diary_entries(app.selected_date)
            .unwrap()
            .into_iter()
            .map(|e| {
                (
                    e.meal,
                    e.food_name,
                    e.serving_qty,
                    e.serving_unit,
                    e.gram_weight,
                )
            })
            .collect()
    }

    fn click(column: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    #[test]
    fn two_keys_repeat_the_latest_food_with_its_serving_in_this_meal() {
        let mut app = app();
        let (oats, milk) = (food(&app, "Oats"), food(&app, "Milk"));
        eaten(&app, oats, 1., Some("bowl"), 80.);
        eaten(&app, milk, 1.5, Some("glass"), 375.);
        on_meal(&mut app, "Dinner");
        keys(&mut app, &[Char('r')]);
        assert_eq!(app.input_mode, InputMode::Repeat);
        assert!(rows(&app).is_empty(), "opening the list logs nothing");
        keys(&mut app, &[Enter]);
        let milk = (
            "Dinner".into(),
            "Milk".into(),
            1.5,
            Some("glass".into()),
            375.,
        );
        assert_eq!(rows(&app), [milk]);
        assert_eq!(app.input_mode, InputMode::Normal);

        // The cursor sits on the entry, so the next repeat stays in this meal
        // and `e` corrects the portion straight away.
        assert!(matches!(
            app.diary_rows[app.diary_cursor],
            DiaryRow::FoodEntry { .. }
        ));
        keys(&mut app, &[Char('r'), Char('2')]);
        assert_eq!(rows(&app).len(), 2);
        assert_eq!(rows(&app)[1].1, "Oats");
        keys(&mut app, &[Char('e')]);
        assert_eq!(app.search_selected_food_name, "Oats");
        keys(&mut app, &[Esc]);

        let undo = KeyEvent::new(Char('z'), KeyModifiers::CONTROL);
        app.handle_key(undo);
        assert_eq!(rows(&app).len(), 1);
        app.handle_key(undo);
        assert!(rows(&app).is_empty());
    }

    #[test]
    fn a_held_repeat_key_cannot_log_anything() {
        let mut app = app();
        let oats = food(&app, "Oats");
        eaten(&app, oats, 1., None, 100.);
        keys(&mut app, &[Char('r'); 40]);
        assert_eq!(app.input_mode, InputMode::Repeat);
        assert!(rows(&app).is_empty());
        // Digits past the end and 0 are ignored too.
        keys(&mut app, &[Char('0'), Char('2'), Char('9'), Char('x')]);
        assert!(rows(&app).is_empty());
        keys(&mut app, &[Esc]);
        assert_eq!(app.input_mode, InputMode::Normal);
    }

    #[test]
    fn repeat_picks_a_meal_from_the_cursor_then_tab() {
        let mut app = app();
        let oats = food(&app, "Oats");
        eaten(&app, oats, 1., None, 100.);
        // The diary opens on the weight row, above every meal.
        assert_eq!(app.diary_cursor, 0);
        keys(&mut app, &[Char('r')]);
        assert_eq!(app.search_meal, "Breakfast");
        keys(&mut app, &[BackTab]);
        assert_eq!(app.search_meal, "Snacks");
        keys(&mut app, &[Tab, Tab, Enter]);
        assert_eq!(rows(&app)[0].0, "Lunch");

        // A meal left over from another day must not appear out of nowhere.
        app.search_meal = "Second breakfast".into();
        app.diary_cursor = 0;
        keys(&mut app, &[Char('r')]);
        assert_eq!(app.search_meal, "Breakfast");
        keys(&mut app, &[Esc]);
        app.search_meal = "Dinner".into();
        keys(&mut app, &[Char('r')]);
        assert_eq!(app.search_meal, "Dinner");
    }

    #[test]
    fn repeat_explains_an_empty_or_outdated_list() {
        let mut app = app();
        keys(&mut app, &[Char('r')]);
        assert_eq!(app.input_mode, InputMode::Normal);
        assert!(app.status_msg.as_deref().unwrap().contains("Press a"));

        let oats = food(&app, "Oats");
        eaten(&app, oats, 1., None, 100.);
        keys(&mut app, &[Char('r')]);
        app.db.delete_custom_food(oats).unwrap();
        keys(&mut app, &[Enter]);
        assert!(rows(&app).is_empty());
        assert_eq!(app.input_mode, InputMode::Normal);
        assert!(app.status_msg.as_deref().unwrap().contains("unavailable"));
    }

    #[test]
    fn a_failed_repeat_keeps_the_list_and_adds_no_undo() {
        let mut app = app();
        let oats = food(&app, "Oats");
        eaten(&app, oats, 1., None, 100.);
        keys(&mut app, &[Char('r')]);
        app.db
            .conn()
            .execute_batch(
                "CREATE TRIGGER refuse BEFORE INSERT ON diary_entries
                 BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
            )
            .unwrap();
        keys(&mut app, &[Char('1')]);
        assert_eq!(app.input_mode, InputMode::Repeat);
        assert!(app
            .status_msg
            .as_deref()
            .unwrap()
            .starts_with("Couldn't save"));
        assert!(app.undo_stack.is_empty());
        app.db.conn().execute_batch("DROP TRIGGER refuse").unwrap();
        keys(&mut app, &[Char('1')]);
        assert_eq!(rows(&app).len(), 1);
    }

    #[test]
    fn the_repeat_list_takes_clicks_and_the_wheel() {
        let area = Rect::new(0, 0, 80, 24);
        let mouse = |app: &mut App, event| app.handle_mouse_at(event, area.width, area.height);
        let mut app = app();
        for name in ["Oats", "Milk", "Rice"] {
            let id = food(&app, name);
            eaten(&app, id, 1., None, 100.);
        }
        keys(&mut app, &[Char('r')]);
        let wheel = |kind| MouseEvent {
            kind,
            ..click(40, 12)
        };
        mouse(&mut app, wheel(MouseEventKind::ScrollDown));
        assert_eq!(app.recent.cursor, 1);
        mouse(&mut app, wheel(MouseEventKind::ScrollUp));
        mouse(&mut app, wheel(MouseEventKind::ScrollUp));
        assert_eq!(app.recent.cursor, 0);

        let popup = ui::quick_log::repeat_rect(area, 3);
        mouse(&mut app, click(popup.x + 4, popup.y));
        assert_eq!(app.input_mode, InputMode::Repeat, "the border does nothing");
        mouse(&mut app, click(popup.x + 4, popup.y + 2));
        assert_eq!(rows(&app).len(), 1);
        assert_eq!(rows(&app)[0].1, "Milk");
        keys(&mut app, &[Char('r')]);
        mouse(&mut app, click(0, 0));
        assert_eq!(app.input_mode, InputMode::Normal);
        assert_eq!(rows(&app).len(), 1);
    }

    #[test]
    fn calories_alone_go_to_the_current_meal_and_can_be_edited_and_repeated() {
        let mut app = app();
        on_meal(&mut app, "Lunch");
        keys(
            &mut app,
            &[Char('A'), Char('4'), Char('5'), Char('0'), Enter],
        );
        let lunch = (
            "Lunch".into(),
            QUICK_CALORIES.into(),
            450.,
            Some("kcal".into()),
            450.,
        );
        assert_eq!(rows(&app), [lunch]);
        assert_eq!(app.daily_totals.calories, 450.);
        assert!(app.input_buffer.is_empty());

        // The usual editor reads and changes it as a count of kcal.
        keys(&mut app, &[Char('e')]);
        assert_eq!(app.search_qty_buffer, "450");
        keys(&mut app, &[Char('5'), Char('0'), Char('0'), Enter]);
        assert_eq!(app.daily_totals.calories, 500.);
        assert_eq!(rows(&app)[0].3.as_deref(), Some("kcal"));

        keys(&mut app, &[Char('r'), Enter]);
        assert_eq!(app.daily_totals.calories, 1000.);
        let foods = app.db.search_foods(QUICK_CALORIES, 20);
        assert_eq!(foods.iter().filter(|f| f.1 == QUICK_CALORIES).count(), 1);
    }

    #[test]
    fn unclear_calories_stay_in_the_box_until_corrected() {
        let mut app = app();
        for draft in ["", "0", "8,7,5", "-20", "100000", "nan", "inf", "4 50"] {
            keys(&mut app, &[Char('A')]);
            for c in draft.chars() {
                keys(&mut app, &[Char(c)]);
            }
            keys(&mut app, &[Enter]);
            assert_eq!(app.input_mode, InputMode::QuickCalories, "{draft}");
            assert_eq!(app.input_buffer, draft);
            assert!(app.status_msg.as_deref().unwrap().contains("99,999"));
            keys(&mut app, &[Esc]);
        }
        assert!(rows(&app).is_empty());
        keys(
            &mut app,
            &[
                Char('A'),
                Char('8'),
                Char('7'),
                Char(','),
                Backspace,
                Char('.'),
                Char('5'),
                Enter,
            ],
        );
        assert_eq!(app.daily_totals.calories, 87.5);
    }

    #[test]
    fn quick_keys_belong_to_the_diary_and_never_reach_a_text_field() {
        let mut app = app();
        let oats = food(&app, "Oats");
        eaten(&app, oats, 1., None, 100.);
        for view in [Char('2'), Char('3'), Char('4')] {
            keys(&mut app, &[view, Char('r'), Char('A')]);
            assert_eq!(app.input_mode, InputMode::Normal);
        }
        keys(&mut app, &[Char('1'), Char('/'), Char('r'), Char('A')]);
        assert_eq!(app.input_mode, InputMode::Search);
        assert_eq!(app.input_buffer, "rA");
    }
}
