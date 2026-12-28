//! The terminal app and a second program on one diary, driven by real keys
//! and by clicks on what is drawn.

use super::*;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;

pub(super) struct Shared {
    pub(super) app: App,
    /// Another program's connection. Reads what was really saved.
    pub(super) other: Database,
    pub(super) day: NaiveDate,
    /// The terminal's columns and rows.
    pub(super) size: (u16, u16),
    dir: tempfile::TempDir,
}

pub(super) fn shared() -> Result<Shared> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().to_owned();
    let other = Database::open(Some(&path))?;
    other.set_setting(crate::legal::ACK_SETTING_KEY, "2026-01-01T00:00:00")?;
    let mut app = App::new(Config::default(), Database::open(Some(&path))?);
    app.tick();
    Ok(Shared {
        day: app.selected_date,
        app,
        other,
        size: (80, 24),
        dir,
    })
}

impl Shared {
    /// Close the terminal as it is and open the app again.
    pub(super) fn reopen(&mut self) -> Result<()> {
        self.app.keep_note_draft();
        let db = Database::open(Some(&self.dir.path().to_owned()))?;
        self.app = App::new(Config::default(), db);
        self.app.tick();
        Ok(())
    }

    pub(super) fn path(&self) -> std::path::PathBuf {
        self.dir.path().to_owned()
    }

    pub(super) fn food(&self, name: &str) -> Result<i64> {
        self.other.create_custom_food(name, 100.0, 10.0, 10.0, 2.0)
    }

    /// Log from the other program.
    pub(super) fn log(&self, meal: &str, food: i64, grams: f64) -> Result<i64> {
        self.other
            .add_diary_entry(self.day, meal, food, 1.0, None, grams)
    }

    pub(super) fn live(&self) -> Result<Vec<i64>> {
        let rows = self.other.get_diary_entries(self.day)?;
        Ok(rows.into_iter().map(|e| e.id).collect())
    }

    pub(super) fn row(&mut self, wanted: impl Fn(&DiaryRow) -> bool) {
        self.app.diary_cursor = self.app.diary_rows.iter().position(wanted).unwrap();
    }

    pub(super) fn meal_header(&mut self, name: &str) {
        self.row(|r| matches!(r, DiaryRow::MealHeader { meal_name } if meal_name == name));
    }

    pub(super) fn press(&mut self, code: KeyCode) {
        self.app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    pub(super) fn undo(&mut self) {
        let key = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL);
        self.app.handle_key(key);
    }

    pub(super) fn text(&mut self, text: &str) {
        for c in text.chars() {
            self.press(KeyCode::Char(c));
        }
    }

    /// Replace what a one-line field holds.
    pub(super) fn retype(&mut self, text: &str) {
        for _ in 0..40 {
            self.press(KeyCode::Backspace);
        }
        self.text(text);
    }

    pub(super) fn status(&self) -> String {
        self.app.status_msg.clone().unwrap_or_default()
    }

    /// Fail the app's writes at once instead of after its usual patience.
    pub(super) fn lock(&self) -> Result<()> {
        self.app.db.conn().busy_timeout(std::time::Duration::ZERO)?;
        Ok(self.other.conn().execute_batch("BEGIN IMMEDIATE")?)
    }

    pub(super) fn unlock(&self) -> Result<()> {
        Ok(self.other.conn().execute_batch("ROLLBACK")?)
    }

    /// Rows the app itself has written since it opened.
    pub(super) fn writes(&self) -> u64 {
        self.app.db.conn().total_changes()
    }

    // ── What is drawn, and the mouse on it ───────────────────────────

    pub(super) fn draw(&self) -> Buffer {
        self.draw_at(self.size.0, self.size.1)
    }

    pub(super) fn draw_at(&self, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| ui::render(f, &self.app)).unwrap();
        terminal.backend().buffer().clone()
    }

    pub(super) fn screen(&self) -> String {
        lines(&self.draw())
    }

    /// Where `text` is drawn first.
    pub(super) fn find(&self, text: &str) -> (u16, u16) {
        self.find_below(0, text)
    }

    pub(super) fn find_below(&self, top: u16, text: &str) -> (u16, u16) {
        let buffer = self.draw();
        for y in top..buffer.area.height {
            let mut line = String::new();
            let mut columns = vec![];
            for x in 0..buffer.area.width {
                let symbol = buffer[(x, y)].symbol();
                columns.extend(symbol.bytes().map(|_| x));
                line.push_str(symbol);
            }
            if let Some(at) = line.find(text) {
                return (columns[at], y);
            }
        }
        panic!("{text:?} is not drawn:\n{}", self.screen());
    }

    pub(super) fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
        let event = MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        };
        self.app.handle_mouse_at(event, self.size.0, self.size.1);
    }

    /// A click on what is on screen by now.
    pub(super) fn click(&mut self, column: u16, row: u16) {
        self.draw();
        self.mouse(MouseEventKind::Down(MouseButton::Left), column, row);
        self.mouse(MouseEventKind::Up(MouseButton::Left), column, row);
    }

    pub(super) fn click_on(&mut self, text: &str) {
        let (x, y) = self.find(text);
        self.click(x, y);
    }

    /// Start of the water slider, its end, [-] and [+].
    pub(super) fn water_bar(&self) -> (u16, u16, u16, u16) {
        let water = self.app.db.daily_water(self.day);
        ui::water_bar_layout(self.size.0, water, self.app.water_target_ml())
    }

    // ── Opening things the way a user does ───────────────────────────

    pub(super) fn open_note(&mut self) {
        self.row(|r| matches!(r, DiaryRow::NoteEntry));
        self.press(KeyCode::Enter);
        assert_eq!(self.app.input_mode, InputMode::NoteInput);
    }

    pub(super) fn open_weight(&mut self) {
        self.row(|r| matches!(r, DiaryRow::WeightEntry));
        self.press(KeyCode::Enter);
        assert_eq!(self.app.input_mode, InputMode::WeightInput);
    }

    pub(super) fn open_body_fat(&mut self) {
        self.click_on("BF ");
        assert_eq!(self.app.input_mode, InputMode::BodyFatInput);
    }

    pub(super) fn open_sleep(&mut self) {
        self.click_on("😴");
        assert_eq!(self.app.input_mode, InputMode::SleepInput);
    }

    pub(super) fn profile(&mut self, mode: &str) -> Result<()> {
        self.app.view = View::Profile;
        self.profile_mode(mode)
    }

    /// Change the nutrition mode from the other program.
    pub(super) fn profile_mode(&mut self, mode: &str) -> Result<()> {
        let mut profile = self.other.get_profile()?;
        profile.nutrition_mode = mode.into();
        self.other.save_profile(&profile)
    }
}

/// A number field and how another program saves and reads its value.
pub(super) struct Field {
    pub(super) name: &'static str,
    pub(super) open: fn(&mut Shared),
    pub(super) save: fn(&Shared, f64) -> Result<()>,
    pub(super) read: fn(&Shared) -> Result<Option<f64>>,
    pub(super) typed: fn(&Shared) -> String,
    /// Three values it takes.
    pub(super) values: [f64; 3],
}

const NUTRIENT: i64 = nutrition::CALCIUM;
const MACRO: i64 = INLINE_TARGET_IDS[0];

fn open_profile(s: &mut Shared, cursor: usize) {
    s.app.view = View::Profile;
    s.app.profile_cursor = cursor;
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::EditProfile);
}

fn save_profile(s: &Shared, change: impl FnOnce(&mut crate::db::UserProfile)) -> Result<()> {
    let mut profile = s.other.get_profile()?;
    change(&mut profile);
    s.other.save_profile(&profile)
}

fn target(s: &Shared, id: i64) -> Result<Option<f64>> {
    Ok(s.other.get_custom_target(id).and_then(|(rda, _)| rda))
}

/// Every field that shows a saved number, in a diary where all can be opened.
pub(super) fn number_fields(s: &mut Shared) -> Result<Vec<Field>> {
    s.app.weight_unit_kg = true;
    s.app.height_unit_cm = true;
    let food = s.food("Soup")?;
    s.log("Lunch", food, 100.0)?;
    s.other.add_activity(s.day, "Walk", 100, true)?;
    save_profile(s, |p| p.activity_level = Some("custom".into()))?;
    s.app.tick();
    let typed: fn(&Shared) -> String = |s| s.app.input_buffer.clone();
    macro_rules! profile {
        ($name:literal, $cursor:literal, $mode:literal, $values:expr, |$p:ident, $v:ident| $set:expr, $get:expr) => {
            Field {
                name: $name,
                open: |s| {
                    s.profile($mode).unwrap();
                    open_profile(s, $cursor);
                },
                save: |s, $v| save_profile(s, |$p| $set),
                read: |s| {
                    let $p = s.other.get_profile()?;
                    Ok($get(&$p))
                },
                typed,
                values: $values,
            }
        };
    }
    type P = crate::db::UserProfile;
    Ok(vec![
        Field {
            name: "weight",
            open: Shared::open_weight,
            save: |s, v| s.other.log_weight(s.day, v, None),
            read: |s| Ok(s.other.get_weight(s.day)),
            typed,
            values: [80.0, 79.0, 81.0],
        },
        Field {
            name: "body fat",
            open: Shared::open_body_fat,
            save: |s, v| s.other.log_body_fat(s.day, v, None),
            read: |s| Ok(s.other.get_body_fat(s.day)),
            typed,
            values: [21.0, 20.0, 22.0],
        },
        Field {
            name: "sleep",
            open: Shared::open_sleep,
            save: |s, v| s.other.log_sleep(s.day, v),
            read: |s| Ok(s.other.get_sleep(s.day)),
            typed,
            values: [7.0, 8.0, 6.0],
        },
        Field {
            name: "target",
            open: |s| s.app.open_target_edit_for(NUTRIENT, InputMode::Normal),
            save: |s, v| {
                assert!(s.other.set_custom_target(NUTRIENT, Some(v), Some(2000.0)));
                Ok(())
            },
            read: |s| target(s, NUTRIENT),
            typed,
            values: [800.0, 900.0, 850.0],
        },
        Field {
            name: "target in the profile",
            open: |s| {
                s.profile("targets").unwrap();
                open_profile(s, 6);
            },
            save: |s, v| {
                assert!(s.other.set_custom_target(MACRO, Some(v), Some(300.0)));
                Ok(())
            },
            read: |s| target(s, MACRO),
            typed,
            values: [120.0, 130.0, 140.0],
        },
        Field {
            name: "serving",
            open: |s| {
                s.app.view = View::Diary;
                s.app.open_edit_entry(0);
                assert_eq!(s.app.input_mode, InputMode::ConfirmServing);
            },
            save: |s, v| {
                let id = s.live()?[0];
                s.other.set_serving(id, v, v, None)
            },
            read: |s| Ok(Some(s.other.diary_entry(s.live()?[0])?.gram_weight)),
            typed: |s| s.app.search_qty_buffer.clone(),
            values: [100.0, 330.0, 150.0],
        },
        Field {
            name: "activity",
            open: |s| {
                s.app.view = View::Diary;
                s.app.start_activity_edit(0);
                s.app.activity_input_focus = 1;
            },
            save: |s, v| {
                let id = s.app.daily_activities[0].id;
                s.other.update_activity(id, "Walk", v as i32, true)
            },
            read: |s| {
                let activity = &s.other.activities_on(s.day)?[0];
                Ok(Some(f64::from(activity.kcal)))
            },
            typed: |s| s.app.activity_input_kcal_buf.clone(),
            values: [100.0, 300.0, 120.0],
        },
        profile!(
            "age",
            1,
            "macros",
            [40.0, 41.0, 42.0],
            |p, v| p.age = Some(v as u32),
            |p: &P| p.age.map(f64::from)
        ),
        profile!(
            "height",
            2,
            "macros",
            [170.0, 171.0, 172.0],
            |p, v| p.height_cm = Some(v),
            |p: &P| p.height_cm
        ),
        profile!(
            "calorie target",
            4,
            "macros",
            [2000.0, 2100.0, 2200.0],
            |p, v| p.calorie_target = Some(v as i32),
            |p: &P| p.calorie_target.map(f64::from)
        ),
        profile!(
            "extra activity",
            9,
            "macros",
            [100.0, 200.0, 300.0],
            |p, v| p.additional_activity_kcal = Some(v),
            |p: &P| p.additional_activity_kcal
        ),
        profile!(
            "protein percentage",
            6,
            "macros",
            [30.0, 31.0, 32.0],
            |p, v| p.protein_pct = v as i32,
            |p: &P| Some(f64::from(p.protein_pct))
        ),
        profile!(
            "weekly goal",
            10,
            "macros",
            [0.25, 0.5, 0.35],
            |p, v| p.weight_goal_kg_per_week = Some(v),
            |p: &P| p.weight_goal_kg_per_week
        ),
    ])
}

pub(super) fn lines(buffer: &Buffer) -> String {
    let rows = buffer.content.chunks(usize::from(buffer.area.width));
    rows.map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>() + "\n")
        .collect()
}

/// Fail with every wrong case at once.
pub(super) fn check(wrong: Vec<String>) -> Result<()> {
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
    Ok(())
}
