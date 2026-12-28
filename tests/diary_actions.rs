// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
//! Verify what a key sequence actually persists, including stale selections.
use chrono::NaiveDate;
use crossterm::event::{
    KeyCode::{self, *},
    KeyEvent, KeyModifiers,
};
use nutriterm::{
    app::{App, DiaryRow as Row, InputMode},
    config::Config,
    db::Database,
    legal::ACK_SETTING_KEY,
    ui,
};
use ratatui::{backend::TestBackend, Terminal};

fn setup(db: Database) -> App {
    db.set_setting(ACK_SETTING_KEY, "2026-01-01T00:00:00")
        .unwrap();
    let mut app = App::new(Config::default(), db);
    app.selected_date = day();
    app.refresh_diary();
    app
}

fn app() -> App {
    setup(Database::open_in_memory().unwrap())
}

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2099, 5, 12).unwrap()
}

fn next() -> NaiveDate {
    day().succ_opt().unwrap()
}

fn add(db: &Database, date: NaiveDate, meal: &str, food: &str) -> i64 {
    let id = db.create_custom_food(food, 90., 2., 10., 3.).unwrap();
    db.add_diary_entry(date, meal, id, 1., Some("100g"), 100.)
        .unwrap()
}

fn keys(a: &mut App, sequence: &[KeyCode]) {
    for &k in sequence {
        a.handle_key(KeyEvent::new(k, KeyModifiers::NONE));
    }
}

fn undo(a: &mut App) {
    a.handle_key(KeyEvent::new(Char('z'), KeyModifiers::CONTROL));
}

fn select(a: &mut App, p: impl Fn(&Row) -> bool) {
    a.diary_cursor = a.diary_rows.iter().position(p).unwrap();
}

fn breakfast(a: &mut App) {
    select(
        a,
        |r| matches!(r, Row::MealHeader { meal_name } if meal_name == "Breakfast"),
    );
}

fn first(a: &mut App) {
    select(a, |r| matches!(r, Row::FoodEntry { .. }));
}

fn names(db: &Database, date: NaiveDate) -> Vec<String> {
    db.get_diary_entries(date)
        .unwrap()
        .into_iter()
        .map(|r| r.food_name)
        .collect()
}

#[test]
fn moved_rows_can_be_reordered_even_with_legacy_ties() {
    let a = app();
    let x = add(&a.db, day(), "Lunch", "Rice");
    let y = add(&a.db, day(), "Breakfast", "Bread");
    a.db.move_diary_entry(y, "Lunch").unwrap();
    assert_eq!(names(&a.db, day()), ["Rice", "Bread"]);
    a.db.conn()
        .execute("UPDATE diary_entries SET sort_order=0 WHERE id=?1", [y])
        .unwrap();
    // Concurrent rows at one position appear in sync identity order.
    let mut expected = names(&a.db, day());
    expected.reverse();
    a.db.swap_diary_sort_order(x, y).unwrap();
    assert_eq!(names(&a.db, day()), expected);
    assert!(!a.db.remove_daily_meal(day(), "Lunch").unwrap());
    a.db.delete_diary_entry(x).unwrap();
    a.db.delete_diary_entry(y).unwrap();
    assert!(a.db.remove_daily_meal(day(), "Lunch").unwrap());
    assert!(a.db.remove_meal("Lunch").unwrap());
}

#[test]
fn failed_multi_cut_and_undo_are_atomic() {
    let mut a = app();
    let x = add(&a.db, day(), "Lunch", "Rice");
    let y = add(&a.db, day(), "Lunch", "Beans");
    a.refresh_diary();
    first(&mut a);
    a.selection_anchor = Some(a.diary_cursor);
    a.diary_cursor += 1;
    a.db.conn()
        .execute_batch(&format!(
            "CREATE TRIGGER fail_cut BEFORE UPDATE OF deleted_at ON diary_entries
         WHEN NEW.id={y} AND NEW.deleted_at IS NOT NULL
         BEGIN SELECT RAISE(ABORT, 'cut failed'); END;"
        ))
        .unwrap();
    let cut = KeyEvent::new(Char('x'), KeyModifiers::CONTROL);
    a.handle_key(cut);
    assert_eq!(names(&a.db, day()), ["Rice", "Beans"]);
    assert!(a.status_msg.as_deref().unwrap().contains("cut failed"));
    a.db.conn()
        .execute_batch(&format!(
            "DROP TRIGGER fail_cut;
         CREATE TRIGGER fail_restore BEFORE UPDATE OF deleted_at ON diary_entries
         WHEN NEW.id={y} AND NEW.deleted_at IS NULL
         BEGIN SELECT RAISE(ABORT, 'undo failed'); END;"
        ))
        .unwrap();
    let cut_both = |a: &mut App| {
        first(a);
        a.selection_anchor = Some(a.diary_cursor);
        a.diary_cursor += 1;
        a.handle_key(cut);
        assert!(names(&a.db, day()).is_empty());
    };
    cut_both(&mut a);
    undo(&mut a);
    assert!(names(&a.db, day()).is_empty());
    a.db.conn()
        .execute_batch("DROP TRIGGER fail_restore;")
        .unwrap();
    a.db.restore_diary_entries(&[x, y]).unwrap();
    a.refresh_diary();

    // A diary that can't be written for now keeps the step for later.
    cut_both(&mut a);
    let writable = |a: &App, on: bool| {
        a.db.conn().pragma_update(None, "query_only", !on).unwrap();
    };
    writable(&a, false);
    undo(&mut a);
    assert!(names(&a.db, day()).is_empty());
    writable(&a, true);
    undo(&mut a);
    let ids: Vec<_> =
        a.db.get_diary_entries(day())
            .unwrap()
            .iter()
            .map(|e| e.id)
            .collect();
    assert_eq!(ids, [x, y]);
}

#[test]
fn hidden_shortcuts_cannot_cut_the_clipboard_or_a_nearby_meal() {
    let mut a = app();
    add(&a.db, day(), "Breakfast", "Oats");
    add(&a.db, day(), "Lunch", "Rice");
    add(&a.db, next(), "Snacks", "Apple");
    a.refresh_diary();
    keys(&mut a, &[Char('c'), Char('y'), Right]);
    breakfast(&mut a);
    keys(&mut a, &[Char('c'), Char('d'), Esc]);
    assert_eq!(names(&a.db, day()), ["Oats", "Rice"]);
    select(&mut a, |r| matches!(r, Row::ActivityHeader));
    keys(&mut a, &[Char('c'), Char('n')]);
    assert_eq!(names(&a.db, next()), ["Apple"]);
}

#[test]
fn pending_delete_never_changes_identity_when_rows_shift() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().to_path_buf();
    let mut a = setup(Database::open(Some(&path)).unwrap());
    let b = Database::open(Some(&path)).unwrap();
    let id = add(&a.db, day(), "Breakfast", "Toast");
    add(&a.db, day(), "Breakfast", "Egg");
    a.refresh_diary();
    first(&mut a);
    keys(&mut a, &[Char('d')]);
    assert_eq!(a.input_mode, InputMode::ConfirmDeleteEntry);
    b.delete_diary_entry(id).unwrap();
    a.tick();
    keys(&mut a, &[Enter]);
    assert_eq!(names(&b, day()), ["Egg"]);

    let walk = a.db.add_activity(day(), "Walk", 40, true).unwrap();
    a.db.add_activity(day(), "Run", 140, true).unwrap();
    a.refresh_diary();
    select(&mut a, |r| matches!(r, Row::ActivityRow { .. }));
    keys(&mut a, &[Char('d')]);
    b.delete_activity(walk).unwrap();
    a.tick();
    keys(&mut a, &[Enter]);
    assert_eq!(b.daily_activities(day())[0].name, "Run");
}

#[test]
fn undo_does_not_reach_through_a_dialog_or_across_a_clear() {
    let mut a = app();
    for name in ["Apple", "Banana", "Cherry"] {
        add(&a.db, day(), "Breakfast", name);
    }
    a.refresh_diary();
    first(&mut a);
    keys(&mut a, &[Char('d'), Enter]);
    first(&mut a);
    keys(&mut a, &[Down, Char('d')]);
    undo(&mut a);
    assert_eq!(names(&a.db, day()), ["Banana", "Cherry"]);
    keys(&mut a, &[Enter]);
    assert_eq!(names(&a.db, day()), ["Banana"]);
    keys(&mut a, &[Char('c'), Char('x'), Enter]);
    undo(&mut a);
    assert!(names(&a.db, day()).is_empty());
}

#[test]
fn meal_undo_uses_the_original_date() {
    let mut a = app();
    a.db.add_daily_meal(next(), "Tea").unwrap();
    select(&mut a, |r| matches!(r, Row::AddMeal));
    keys(
        &mut a,
        &[Enter, Char('T'), Char('e'), Char('a'), Enter, Right],
    );
    assert!(a
        .db
        .get_daily_meals(day())
        .unwrap()
        .iter()
        .any(|m| m == "Tea"));
    undo(&mut a);
    assert!(!a
        .db
        .get_daily_meals(day())
        .unwrap()
        .iter()
        .any(|m| m == "Tea"));
    assert!(a.meals.iter().any(|m| m == "Tea"));
    a.db.rename_daily_meal(next(), "Breakfast", "BreakfastB")
        .unwrap();
    add(&a.db, day(), "Breakfast", "A");
    add(&a.db, next(), "BreakfastB", "B");
    keys(&mut a, &[Left]);
    breakfast(&mut a);
    keys(&mut a, &[Char('e'), Char('B'), Enter, Right]);
    undo(&mut a);
    assert_eq!(a.db.get_diary_entries(day()).unwrap()[0].meal, "Breakfast");
    assert_eq!(
        a.db.get_diary_entries(next()).unwrap()[0].meal,
        "BreakfastB"
    );
}

#[test]
fn water_undo_restores_partial_pours_and_preserves_other_records() {
    let mut a = app();
    a.db.log_water(day(), 500).unwrap();
    keys(&mut a, &[Char('+'), Char('-')]);
    undo(&mut a);
    assert_eq!(a.db.daily_water(day()), 750);
    undo(&mut a);
    assert_eq!(a.db.daily_water(day()), 500);
    keys(&mut a, &[Char('-')]);
    assert_eq!(a.db.daily_water(day()), 250);
    a.db.log_water(day(), 100).unwrap();
    undo(&mut a);
    assert_eq!(a.db.daily_water(day()), 600);
    assert_eq!(a.db.undo_last_water(day()).unwrap(), Some(100));
    assert_eq!(a.db.undo_last_water(day()).unwrap(), Some(500));
}

#[test]
fn day_template_replacement_is_atomic_and_requires_live_contents() {
    let mut a = app();
    add(&a.db, next(), "Lunch", "Soup");
    let id = a.db.save_day_as_template(next(), "Lunch box").unwrap();
    add(&a.db, day(), "Breakfast", "Oats");
    a.refresh_day_templates();
    a.refresh_diary();
    keys(&mut a, &[Char('c'), Char('a')]);
    assert_eq!(a.input_mode, InputMode::ApplyDayTemplate);
    a.db.delete_day_template(id).unwrap();
    keys(&mut a, &[Char('r'), Enter]);
    assert_eq!(names(&a.db, day()), ["Oats"]);
    let id = a.db.save_day_as_template(next(), "Lunch").unwrap();
    a.db.conn()
        .execute_batch(
            "CREATE TEMP TRIGGER fail_insert BEFORE INSERT ON diary_entries
        BEGIN SELECT RAISE(ABORT, 'write failed'); END",
        )
        .unwrap();
    assert!(a.db.apply_day_template(id, day(), true).is_err());
    assert_eq!(names(&a.db, day()), ["Oats"]);
}

#[test]
fn activity_only_clone_refreshes_the_diary_and_can_be_cleared() {
    let mut a = app();
    a.db.add_activity(day(), "Run", 140, true).unwrap();
    add(&a.db, next(), "Breakfast", "Apple");
    keys(&mut a, &[Right, Char('c'), Char('r'), Enter]);
    assert!(a.diary_entries.is_empty());
    assert_eq!(a.daily_activities.len(), 1);
    assert!(a.status_msg.as_deref().unwrap().contains("1 activit"));
    keys(&mut a, &[Char('c'), Char('x')]);
    assert_eq!(a.pending_clear.unwrap().activities, 1);
    keys(&mut a, &[Enter]);
    assert!(a.daily_activities.is_empty());
    keys(&mut a, &[Char('c'), Char('c')]);
    assert_eq!(a.daily_activities.len(), 1);
}

#[test]
fn failed_clear_preserves_all_categories_and_shows_the_error_at_80_columns() {
    let mut a = app();
    a.db.add_daily_meal(day(), "Tea").unwrap();
    add(&a.db, day(), "Tea", "Toast");
    a.db.add_activity(day(), "Run", 140, true).unwrap();
    a.refresh_diary();
    let before = a.db.day_counts(day()).unwrap();
    a.db.conn()
        .execute_batch(
            "CREATE TEMP TRIGGER fail_clear BEFORE UPDATE ON diary_entries
        BEGIN SELECT RAISE(ABORT, 'write failed'); END",
        )
        .unwrap();
    keys(&mut a, &[Char('c'), Char('x'), Enter]);
    assert_eq!(a.db.day_counts(day()).unwrap(), before);
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| ui::render(f, &a)).unwrap();
    let buf = terminal.backend().buffer();
    let status: String = (0..80).map(|x| buf[(x, 23)].symbol()).collect();
    assert!(status.contains("Couldn't save"), "{status}");
}

#[test]
fn move_and_undo_restore_visible_order_even_when_positions_collide() {
    let mut a = app();
    add(&a.db, day(), "Breakfast", "Toast");
    add(&a.db, day(), "Breakfast", "Fruit");
    let id = add(&a.db, day(), "Breakfast", "Coffee");
    a.db.conn()
        .execute("UPDATE diary_entries SET sort_order=1 WHERE id=?1", [id])
        .unwrap();
    let original = names(&a.db, day());
    assert_eq!(original[0], "Toast");
    let mut moved = original.clone();
    moved.rotate_right(1);
    a.refresh_diary();
    first(&mut a);
    keys(&mut a, &[Down, Down, Char('m'), Up, Up, Enter]);
    assert_eq!(names(&a.db, day()), moved);
    undo(&mut a);
    assert_eq!(names(&a.db, day()), original);
}

#[test]
fn cannot_move_before_the_first_meal() {
    let mut a = app();
    add(&a.db, day(), "Breakfast", "Toast");
    a.refresh_diary();
    first(&mut a);
    keys(&mut a, &[Char('m'), Up, Enter]);
    assert_eq!(a.db.get_diary_entries(day()).unwrap()[0].meal, "Breakfast");
    assert!(!a.meals.iter().any(String::is_empty));
}
