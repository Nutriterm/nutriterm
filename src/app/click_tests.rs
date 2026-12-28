//! Everything on screen that asks to be clicked can be.
//!
//! The screens are opened by hand, one or more for every `InputMode`. What a
//! click should do is read from the words that are drawn, with a list of keys
//! that is kept apart from the one in `ui::popup`.

use super::sync_panel::Screen;
use super::test_support::*;
use super::*;
use crate::sync::{Difference, Report};
use ratatui::buffer::Buffer;
use ratatui::layout::Position;

/// The first is the smallest that is drawn at all.
const WINDOWS: [(u16, u16); 4] = [(60, 16), (80, 24), (120, 36), (200, 60)];

type Open = fn(&mut Shared);
type Screens = Vec<(&'static str, Open)>;

/// A diary with something of everything, today and the day before.
fn diary() -> Result<Shared> {
    let mut s = shared()?;
    let soup = s.food("Barley soup")?;
    let before = s.day.pred_opt().unwrap();
    s.other
        .add_diary_entry(before, "Lunch", soup, 1.0, None, 150.0)?;
    s.log("Lunch", soup, 100.0)?;
    s.other.save_day_as_template(s.day, "Usual day")?;
    s.other.add_activity(s.day, "Walk", 100, true)?;
    s.other.log_weight(s.day, 80.0, None)?;
    s.other.log_water(s.day, 500)?;
    s.other.save_profile(&crate::db::UserProfile {
        age: Some(40),
        height_cm: Some(170.0),
        ..s.other.get_profile()?
    })?;
    s.reopen()?;
    s.app.weight_unit_kg = true;
    s.app.height_unit_cm = true;
    s.app.confirm_before_delete = false;
    Ok(s)
}

fn go(s: &mut Shared, keys: &[KeyCode]) {
    for &key in keys {
        s.press(key);
    }
}

fn food(s: &mut Shared) {
    s.row(|row| matches!(row, DiaryRow::FoodEntry { .. }));
}

fn search(s: &mut Shared, words: &str) {
    s.press(KeyCode::Char('/'));
    s.text(words);
    s.app.force_flush_pending_search();
}

fn recipe(s: &mut Shared) {
    search(s, "nothing like it");
    go(s, &[KeyCode::Enter, KeyCode::Char('2')]);
    s.text("Stew");
}

fn ingredient(s: &mut Shared) {
    recipe(s);
    go(s, &[KeyCode::Down; 4]);
    s.press(KeyCode::Enter);
    s.text("barley");
    s.app.force_flush_pending_recipe_search();
}

fn profile_row(s: &mut Shared, mode: &str, row: usize) {
    s.profile(mode).unwrap();
    s.app.profile_cursor = row;
}

fn option(s: &mut Shared, row: usize) {
    s.press(KeyCode::Char('o'));
    s.app.options_cursor = row;
}

fn date(s: &mut Shared) {
    s.app.selected_date = NaiveDate::from_ymd_opt(2026, 3, 2).unwrap();
    s.app.refresh_diary();
    s.click_on("Monday");
}

fn paired(s: &mut Shared) {
    s.app.sync_panel.server = Some("https://example.org".into());
    s.app.input_mode = InputMode::Sync;
}

fn report(conflicts: &[&str]) -> Report {
    Report {
        uploaded: 3,
        downloaded: 2,
        removed_local: 0,
        removed_remote: 0,
        conflicts: conflicts.iter().map(|key| key.to_string()).collect(),
        titles: conflicts
            .iter()
            .map(|key| (key.to_string(), format!("{key} · Dec 5")))
            .collect(),
        differences: conflicts
            .iter()
            .map(|key| {
                let difference = Difference {
                    field: "Weight (kg)".into(),
                    local: "81.2".into(),
                    remote: "80.7".into(),
                };
                (key.to_string(), vec![difference])
            })
            .collect(),
        auto_merged: 0,
        optional_foods: 0,
        revision: 41,
        applied: false,
        preview_id: "review".into(),
    }
}

/// The ways into a mode, and the mode after it. A new mode doesn't compile
/// until its screens are here, and then everything on them is clicked.
fn screens(mode: InputMode) -> (Option<InputMode>, Screens) {
    use InputMode::*;
    use KeyCode::{Char, Down, Enter, Right, Tab};
    match mode {
        Normal => (
            Some(Search),
            vec![
                ("diary", |_| ()),
                ("diary on a food", food),
                ("diary with a copy", |s| {
                    food(s);
                    s.text("ce");
                }),
                ("diary after a delete", |s| {
                    food(s);
                    s.press(Char('d'));
                    assert!(s.status().contains("Ctrl+Z"), "{}", s.status());
                }),
                ("diary while sync is paused", |s| {
                    s.app.sync_panel.paused = true;
                    assert!(s.app.sync_panel.indicator().is_some());
                }),
                ("diary after a failed sync", |s| {
                    s.app.set_status("Sync failed │ Server unreachable.");
                }),
                ("diary after an export", |s| {
                    s.app.set_status("Diary exported │ /home/me/diary.csv");
                }),
                ("nutrients", |s| s.text("2")),
                ("trends", |s| s.text("3")),
                ("one trend", |s| s.text("35")),
                ("metrics of a trend", |s| s.text("3m")),
                ("sex", |s| profile_row(s, "recommended", 0)),
                ("age", |s| profile_row(s, "recommended", 1)),
                ("activity", |s| profile_row(s, "recommended", 3)),
                ("locked calories", |s| profile_row(s, "macros", 4)),
                ("extra activity", |s| profile_row(s, "macros", 9)),
                ("nutrition mode", |s| profile_row(s, "macros", 5)),
                ("weekly goal", |s| profile_row(s, "recommended", 10)),
                ("budget table", |s| {
                    profile_row(s, "recommended", 10);
                    s.press(Char('v'));
                }),
                ("profile chart", |s| {
                    profile_row(s, "recommended", 10);
                    s.press(Char('5'));
                }),
                ("a target in the profile", |s| profile_row(s, "targets", 6)),
                ("reset it", |s| {
                    let id = INLINE_TARGET_IDS[0];
                    assert!(s.other.set_custom_target(id, Some(120.0), None));
                    profile_row(s, "targets", 6);
                    s.press(Char('d'));
                    assert!(s.app.target_confirm_revert.is_some());
                }),
                ("help", |s| s.text("?")),
            ],
        ),
        Search => (
            Some(Repeat),
            vec![
                ("frequent foods", |s| search(s, "")),
                ("results", |s| search(s, "barley")),
                ("no results", |s| search(s, "nothing like it")),
                ("a barcode", |s| search(s, "4006381333931")),
            ],
        ),
        Repeat => (Some(QuickCalories), vec![("repeat", |s| s.text("r"))]),
        QuickCalories => (
            Some(ConfirmServing),
            vec![("quick calories", |s| s.text("A250"))],
        ),
        ConfirmServing => (
            Some(WeightInput),
            vec![
                ("edit a food", |s| {
                    food(s);
                    s.press(Enter);
                }),
                ("add a food", |s| {
                    search(s, "barley");
                    s.press(Enter);
                }),
            ],
        ),
        WeightInput => (
            Some(BodyFatInput),
            vec![
                ("weight", Shared::open_weight),
                ("unit of the weight", |s| {
                    s.open_weight();
                    s.press(Right);
                }),
                ("units of the weight", |s| {
                    s.open_weight();
                    go(s, &[Right, Enter]);
                    assert!(s.app.weight_unit_open);
                }),
            ],
        ),
        BodyFatInput => (
            Some(CreateFood),
            vec![("body fat", |s| {
                s.open_body_fat();
                s.text("21");
            })],
        ),
        CreateFood => (
            Some(EditProfile),
            vec![
                ("new food", |s| {
                    search(s, "nothing like it");
                    go(s, &[Enter, Char('1')]);
                }),
                ("its sodium", |s| {
                    search(s, "nothing like it");
                    go(s, &[Enter, Char('1')]);
                    s.app.create_food_field = CreateFoodField::Sodium;
                }),
            ],
        ),
        EditProfile => (
            Some(RenameMeal),
            vec![
                ("edit age", |s| {
                    profile_row(s, "recommended", 1);
                    s.press(Enter);
                }),
                ("edit height", |s| {
                    profile_row(s, "recommended", 2);
                    s.press(Enter);
                }),
                ("edit height in feet", |s| {
                    s.app.height_unit_cm = false;
                    profile_row(s, "recommended", 2);
                    s.press(Enter);
                }),
                ("units of the height", |s| {
                    profile_row(s, "recommended", 2);
                    go(s, &[Enter, Right, Enter]);
                    assert!(s.app.profile_unit_open);
                }),
                ("edit a target", |s| {
                    profile_row(s, "targets", 6);
                    s.press(Enter);
                }),
                ("edit the weekly goal", |s| {
                    profile_row(s, "recommended", 10);
                    s.press(Enter);
                }),
                ("units of the weekly goal", |s| {
                    profile_row(s, "recommended", 10);
                    go(s, &[Enter, Right, Enter]);
                    assert!(s.app.profile_unit_open);
                }),
            ],
        ),
        RenameMeal => (
            Some(AddMealInput),
            vec![("rename a meal", |s| {
                s.meal_header("Lunch");
                s.press(Enter);
            })],
        ),
        AddMealInput => (
            Some(Moving),
            vec![("new meal", |s| {
                s.row(|row| matches!(row, DiaryRow::AddMeal));
                s.press(Enter);
            })],
        ),
        Moving => (
            Some(SleepInput),
            vec![("move a food", |s| {
                food(s);
                s.press(Char('m'));
            })],
        ),
        SleepInput => (
            Some(NoteInput),
            vec![("sleep", |s| {
                s.open_sleep();
                s.text("7");
            })],
        ),
        NoteInput => (
            Some(CalendarPicker),
            vec![("note", |s| {
                s.open_note();
                s.text("Slept well");
            })],
        ),
        CalendarPicker => (Some(CalendarMonthPicker), vec![("calendar", date)]),
        CalendarMonthPicker => (
            Some(CalendarYearPicker),
            vec![("months", |s| {
                date(s);
                let title = s.find("March 2026").1;
                let (x, y) = s.find_below(title + 1, "March 2026");
                s.click(x, y);
            })],
        ),
        CalendarYearPicker => (
            Some(DayActions),
            vec![("years", |s| {
                date(s);
                let title = s.find("March 2026").1;
                let (x, y) = s.find_below(title + 1, "March 2026");
                s.click(x + 6, y);
            })],
        ),
        DayActions => (
            Some(CreateFoodPicker),
            vec![("day actions", |s| {
                food(s);
                s.press(Char('c'));
            })],
        ),
        CreateFoodPicker => (
            Some(CreateFoodRecipe),
            vec![("two ways to create", |s| {
                search(s, "nothing like it");
                s.press(Enter);
            })],
        ),
        CreateFoodRecipe => (
            Some(RecipeSearch),
            vec![
                ("recipe", recipe),
                ("its grams", |s| {
                    recipe(s);
                    go(s, &[Down, Down]);
                    s.text("250");
                }),
                ("its ingredients", |s| {
                    ingredient(s);
                    s.press(Enter);
                    assert_eq!(s.app.recipe_ingredients.len(), 1);
                }),
            ],
        ),
        RecipeSearch => (Some(RecipeAmount), vec![("find an ingredient", ingredient)]),
        RecipeAmount => (
            Some(ConfirmClearDay),
            vec![("grams of an ingredient", |s| {
                ingredient(s);
                go(s, &[Enter, Enter]);
            })],
        ),
        ConfirmClearDay => (
            Some(SaveDayTemplate),
            vec![("clear the day", |s| s.text("cx"))],
        ),
        SaveDayTemplate => (
            Some(ApplyDayTemplate),
            vec![("save a template", |s| s.text("csRest day"))],
        ),
        ApplyDayTemplate => (
            Some(ConfirmReplaceWithTemplate),
            vec![("templates", |s| s.text("ca"))],
        ),
        ConfirmReplaceWithTemplate => (
            Some(ConfirmClonePreviousDay),
            vec![("replace with a template", |s| s.text("car"))],
        ),
        ConfirmClonePreviousDay => (
            Some(ConfirmCloneDayToToday),
            vec![("clone the day before", |s| s.text("cr"))],
        ),
        ConfirmCloneDayToToday => (
            Some(ConfirmDeleteMeal),
            vec![("clone to today", |s| {
                s.press(KeyCode::Left);
                s.text("cT");
            })],
        ),
        ConfirmDeleteMeal => (
            Some(ConfirmDeleteEntry),
            vec![("delete a meal", |s| {
                s.meal_header("Lunch");
                s.press(Char('d'));
            })],
        ),
        ConfirmDeleteEntry => (
            Some(Options),
            vec![
                ("delete a food", |s| {
                    s.app.confirm_before_delete = true;
                    food(s);
                    s.press(Char('d'));
                }),
                ("delete a template", |s| s.text("cad")),
            ],
        ),
        Options => (
            Some(Updates),
            vec![
                ("options", |s| option(s, App::OPT_DESC)),
                ("theme", |s| option(s, App::OPT_THEME)),
                ("last options", |s| option(s, App::OPT_UPDATES)),
            ],
        ),
        Updates => (Some(Sync), vec![("updates", |s| s.text("ou"))]),
        Sync => (
            Some(NutrientTargets),
            vec![
                ("pair, address", |s| s.text("os")),
                ("pair, file", |s| {
                    s.text("oshttps://example.org");
                    s.press(Enter);
                    assert!(matches!(s.app.sync_panel.screen, Screen::File));
                }),
                ("sync", paired),
                ("sync with optional foods", |s| {
                    paired(s);
                    s.app.sync_panel.optional = 2;
                }),
                ("unreadable pairing", |s| {
                    paired(s);
                    s.app.sync_panel.server = None;
                    s.app.sync_panel.message = "Pairing changed.".into();
                }),
                ("copy foods", |s| {
                    paired(s);
                    s.app.sync_panel.optional = 2;
                    s.press(Char('c'));
                    assert!(matches!(s.app.sync_panel.screen, Screen::Portable(_)));
                }),
                ("disconnect", |s| {
                    paired(s);
                    s.press(Char('d'));
                    assert!(matches!(s.app.sync_panel.screen, Screen::Disconnect));
                }),
                ("review", |s| {
                    paired(s);
                    s.app.sync_panel.screen = Screen::Review(report(&[]));
                }),
                ("conflicts", |s| {
                    paired(s);
                    s.app.sync_panel.screen = Screen::Review(report(&["Weight", "Sleep"]));
                }),
                ("conflicts, all chosen", |s| {
                    paired(s);
                    s.app.sync_panel.screen = Screen::Review(report(&["Weight", "Sleep"]));
                    s.press(Char('L'));
                }),
            ],
        ),
        NutrientTargets => (
            Some(NutrientTargetEdit),
            vec![
                ("targets", |s| {
                    option(s, App::OPT_EDIT_TARGETS);
                    s.press(Enter);
                }),
                ("a search in the targets", |s| {
                    option(s, App::OPT_EDIT_TARGETS);
                    s.press(Enter);
                    s.text("fib");
                }),
                ("reset one target", |s| {
                    let fiber = nutrition::FIBER;
                    assert!(s.other.set_custom_target(fiber, Some(41.0), None));
                    option(s, App::OPT_EDIT_TARGETS);
                    s.press(Enter);
                    s.text("fib");
                    s.press(KeyCode::Delete);
                    assert!(s.app.target_confirm_revert.is_some());
                }),
                ("reset all targets", |s| {
                    option(s, App::OPT_RESET_TARGETS);
                    s.press(Enter);
                }),
            ],
        ),
        NutrientTargetEdit => (
            Some(ActivityInput),
            vec![
                ("one target", |s| {
                    option(s, App::OPT_EDIT_TARGETS);
                    s.press(Enter);
                    s.text("fib");
                    s.press(Enter);
                }),
                ("its upper limit", |s| {
                    option(s, App::OPT_EDIT_TARGETS);
                    s.press(Enter);
                    s.text("fib");
                    go(s, &[Enter, Tab]);
                }),
            ],
        ),
        ActivityInput => (
            Some(ActivityCatalogSearch),
            vec![
                ("edit an activity", |s| {
                    s.row(|row| matches!(row, DiaryRow::ActivityRow { .. }));
                    s.press(Enter);
                }),
                ("its calories", |s| {
                    s.row(|row| matches!(row, DiaryRow::ActivityRow { .. }));
                    go(s, &[Enter, Down]);
                }),
                ("its switch", |s| {
                    s.row(|row| matches!(row, DiaryRow::ActivityRow { .. }));
                    go(s, &[Enter, Down, Down]);
                }),
                ("its buttons", |s| {
                    s.row(|row| matches!(row, DiaryRow::ActivityRow { .. }));
                    go(s, &[Enter, Down, Down, Down]);
                }),
            ],
        ),
        ActivityCatalogSearch => (
            Some(Legal),
            vec![
                ("find an activity", |s| {
                    s.row(|row| matches!(row, DiaryRow::AddActivity));
                    s.press(Enter);
                }),
                ("its minutes", |s| {
                    s.row(|row| matches!(row, DiaryRow::AddActivity));
                    go(s, &[Enter, Enter]);
                    assert_eq!(s.app.catalog_focus, 1);
                }),
            ],
        ),
        Legal => (
            Some(Details),
            vec![("legal", |s| {
                option(s, App::OPT_LEGAL);
                s.press(Enter);
            })],
        ),
        Details => (
            Some(FirstRunStorage),
            vec![("details", |s| {
                option(s, App::OPT_DETAILS);
                s.press(Enter);
            })],
        ),
        FirstRunStorage => (
            Some(FirstRunDisclaimer),
            vec![("first launch", |s| s.app.input_mode = FirstRunStorage)],
        ),
        FirstRunDisclaimer => (
            Some(FirstRunDetails),
            vec![("disclaimer", |s| s.app.input_mode = FirstRunDisclaimer)],
        ),
        FirstRunDetails => (
            None,
            vec![("whole disclaimer", |s| s.app.input_mode = FirstRunDetails)],
        ),
    }
}

/// Every screen, opened in a window of its own.
fn each_screen(mut run: impl FnMut(&str, Open, &mut Shared) -> Result<()>) -> Result<usize> {
    let mut next = Some(InputMode::Normal);
    let mut count = 0;
    while let Some(mode) = next {
        let (after, screens) = screens(mode);
        assert!(!screens.is_empty(), "{mode:?} is never opened");
        for (name, open) in screens {
            let mut s = diary()?;
            open(&mut s);
            assert_eq!(s.app.input_mode, mode, "{name}\n{}", s.screen());
            run(name, open, &mut s)?;
            count += 1;
        }
        next = after;
    }
    Ok(count)
}

// ── What is drawn ────────────────────────────────────────────────────

/// A line of the screen, with the column of each of its characters.
struct Drawn {
    y: u16,
    /// The bottom line of the window.
    last: bool,
    text: Vec<char>,
    columns: Vec<u16>,
}

fn drawn(buffer: &Buffer) -> Vec<Drawn> {
    let line = |y| {
        let mut line = Drawn {
            y,
            last: y + 1 == buffer.area.height,
            text: vec![],
            columns: vec![],
        };
        for x in 0..buffer.area.width {
            for c in buffer[(x, y)].symbol().chars() {
                line.text.push(c);
                line.columns.push(x);
            }
        }
        line
    };
    (0..buffer.area.height).map(line).collect()
}

/// A hint such as `Enter:save` or `y / Enter = confirm`: where each of its keys
/// is, and where its words are.
struct Hint {
    keys: Vec<(std::ops::Range<usize>, Vec<KeyEvent>)>,
    words: std::ops::Range<usize>,
}

const NAMED: [(&str, KeyCode); 18] = [
    ("Enter", KeyCode::Enter),
    ("Esc", KeyCode::Esc),
    ("any other key", KeyCode::Esc),
    ("any key", KeyCode::Esc),
    ("Tab", KeyCode::Tab),
    ("Shift+Tab", KeyCode::BackTab),
    ("PgUp", KeyCode::PageUp),
    ("PgDn", KeyCode::PageDown),
    ("Del", KeyCode::Delete),
    ("Backspace", KeyCode::Backspace),
    ("F8", KeyCode::F(8)),
    ("F10", KeyCode::F(10)),
    ("Space", KeyCode::Char(' ')),
    ("↑", KeyCode::Up),
    ("↓", KeyCode::Down),
    ("←", KeyCode::Left),
    ("→", KeyCode::Right),
    ("Ctrl+Z", KeyCode::Char('z')),
];

/// Sentences that start with the name of a key.
const PROSE: [&str; 3] = ["Enter a ", "Enter an ", "Enter nutrition"];

fn starts(text: &[char], at: usize, word: &str) -> bool {
    word.chars()
        .enumerate()
        .all(|(i, c)| text.get(at + i) == Some(&c))
}

/// The key named here, if a hint can start or go on here.
fn named(text: &[char], at: usize, first: bool) -> Option<(usize, Vec<KeyEvent>)> {
    if PROSE.iter().any(|prose| starts(text, at, prose)) {
        return None;
    }
    let after = |end: usize| text.get(end).copied().unwrap_or(' ');
    if let Some((name, code)) = NAMED.iter().find(|(name, _)| starts(text, at, name)) {
        let end = at + name.chars().count();
        let arrow = |c| "↑↓←→".contains(c);
        let fine = matches!(after(end), ' ' | ':' | '/' | '│') || arrow(after(end));
        let modifiers = if name.starts_with("Ctrl") {
            KeyModifiers::CONTROL
        } else {
            KeyModifiers::NONE
        };
        // `↑ 3 / 19 ↓` says where a list is.
        let place = arrow(text[at]) && after(end) == ' ' && !after(end + 1).is_alphabetic();
        return (fine && !(first && place)).then(|| (end, vec![KeyEvent::new(*code, modifiers)]));
    }
    let c = text[at];
    let key = |c: char| KeyEvent::from(KeyCode::Char(c));
    if !(c.is_ascii_alphabetic() || "*+-[]?".contains(c) || !first && c.is_ascii_digit()) {
        return None;
    }
    match (after(at + 1), after(at + 2)) {
        // `o s Sync`
        (' ', second) if second.is_ascii_lowercase() && after(at + 3) == ' ' && c != 'a' => {
            Some((at + 3, vec![key(c), key(second)]))
        }
        // `+ Add food...` is a row, `[ Done ]` has a test of its own, and
        // `* Required` says what the star means.
        (' ', next) if next.is_alphabetic() && "+*[".contains(c) => None,
        (' ', next) if next.is_alphabetic() || !first => Some((at + 1, vec![key(c)])),
        (' ', '=' | '/') | (':' | '/', _) => Some((at + 1, vec![key(c)])),
        _ => None,
    }
}

fn hints(line: &Drawn) -> Vec<Hint> {
    let text = &line.text;
    let border = |c| "│├┤╭╮╰╯─┌┐└┘".contains(c);
    let mut hints = vec![];
    let mut at = 0;
    while at < text.len() {
        // After a border, a wide gap, or what stands between two hints.
        let gap = text[..at].iter().rev().take_while(|c| **c == ' ').count();
        let before = text[..at - gap].last().copied();
        let start = !text[at].is_whitespace()
            && !border(text[at])
            && (gap >= 2 || before.is_none_or(|c| border(c) || "·,".contains(c)) && gap > 0);
        let Some((end, keys)) = named(text, at, true).filter(|_| start) else {
            at += 1;
            continue;
        };
        let mut hint = Hint {
            keys: vec![(at..end, keys)],
            words: end..end,
        };
        let mut next = end;
        loop {
            let gap = text[next..]
                .iter()
                .take_while(|c| " /".contains(**c))
                .count();
            let slash = text[next..next + gap].contains(&'/');
            let arrow = gap == 0 && text.get(next).is_some_and(|c| "↑↓←→".contains(*c));
            let more = (slash || arrow)
                .then(|| text.get(next + gap).and(named(text, next + gap, false)))
                .flatten();
            let Some((end, keys)) = more else { break };
            hint.keys.push((next + gap..end, keys));
            next = end;
        }
        // The words go on until the next gap.
        let rest = &text[next..];
        let from = next + rest.iter().take_while(|c| " :=".contains(**c)).count();
        let mut end = from;
        while end < text.len() && !border(text[end]) {
            let pause = [text[end], text.get(end + 1).copied().unwrap_or(' ')];
            let next = |name: &str| text[end] == ' ' && starts(text, end + 1, name);
            let full = ["Esc ", "Shift+Tab "].into_iter().any(next);
            if pause == [' ', ' '] || pause == [' ', '·'] || pause == [',', ' '] || full {
                break;
            }
            end += 1;
        }
        // A form has them in a column of their own.
        let apart = line.last && text[next..from].iter().all(|c| *c == ' ') && from > next + 1;
        let words = text[from..end.max(from)].iter().rev();
        let spare = words.take_while(|c| **c == ' ').count();
        hint.words = from..if apart { from } else { end.max(from) - spare };
        at = end.max(next);
        hints.push(hint);
    }
    hints
}

/// Two keys that go opposite ways, so the words after them name neither.
fn opposite(keys: &[(std::ops::Range<usize>, Vec<KeyEvent>)]) -> bool {
    let codes: Vec<_> = keys.iter().map(|(_, keys)| keys[0].code).collect();
    use KeyCode::*;
    [
        [Up, Down],
        [Left, Right],
        [PageUp, PageDown],
        [Char('+'), Char('-')],
        [Char('['), Char(']')],
        [Char('L'), Char('R')],
    ]
    .iter()
    .any(|pair| pair.iter().all(|code| codes.contains(code)))
}

// ── The tests ────────────────────────────────────────────────────────

/// A click on a key that is named on screen is a press of that key, and so is
/// one on the words after it.
#[test]
fn every_key_named_on_screen_is_a_button() -> Result<()> {
    let mut wrong = vec![];
    let mut found = 0;
    let screens = each_screen(|name, _, s| {
        let mut seen = 0;
        for size in WINDOWS {
            s.size = size;
            let buffer = s.draw();
            let help = s.app.show_help;
            for line in drawn(&buffer) {
                // Help lists every key. Its own are on the last lines.
                if help && line.y < size.1 - 4 {
                    continue;
                }
                for hint in hints(&line) {
                    let spot = |at: usize| {
                        let (x, y) = (line.columns[at], line.y);
                        s.app.popup.borrow().hit(x, y)
                    };
                    let told = |at: std::ops::Range<usize>| {
                        let text: String = line.text[at].iter().collect();
                        format!("{name} at {size:?}, line {}: {text:?}", line.y)
                    };
                    let mut all = vec![];
                    for (at, keys) in &hint.keys {
                        let expected = match keys[..] {
                            [one] => Hit::Key(one),
                            [one, two] => Hit::Keys(one, two),
                            _ => unreachable!(),
                        };
                        all.push(expected);
                        seen += 1;
                        for x in [at.start, at.end - 1] {
                            if spot(x) != Some(expected) {
                                wrong.push(format!("{}: {:?}", told(at.clone()), spot(x)));
                                break;
                            }
                        }
                    }
                    if !hint.words.is_empty() && !opposite(&hint.keys) {
                        for x in [hint.words.start, hint.words.end - 1] {
                            if !spot(x).is_some_and(|hit| all.contains(&hit)) {
                                let whole = hint.keys[0].0.start..hint.words.end;
                                wrong.push(format!("the words of {}: {:?}", told(whole), spot(x)));
                                break;
                            }
                        }
                    }
                }
            }
        }
        if seen == 0 {
            wrong.push(format!("{name} names no keys\n{}", s.screen()));
        }
        found += seen;
        Ok(())
    })?;
    assert!(
        screens > 70 && found > 1000,
        "{screens} screens, {found} keys"
    );
    check(wrong)
}

/// Boxes, arrows and buttons. Whatever has one of these does something.
const SIGNS: [&str; 13] = [
    "[ ", "[x]", "[-]", "[+]", "▾", "‹", "›", "◀", "▶", "⋯", "○", "+ Add", "...",
];

#[test]
fn every_button_arrow_and_box_on_screen_does_something() -> Result<()> {
    let mut wrong = vec![];
    let mut tried = std::collections::HashSet::new();
    each_screen(|name, open, first| {
        let before = first.screen();
        let mut failed = false;
        let mut spots = vec![];
        for line in drawn(&first.draw()) {
            let mut at = 0;
            while at < line.text.len() {
                if SIGNS.iter().any(|sign| starts(&line.text, at, sign)) {
                    let text: String = line.text[at..].iter().take(12).collect();
                    spots.push((line.columns[at], line.y, text));
                    at += 2;
                }
                at += 1;
            }
        }
        for (x, y, text) in spots {
            let outer = first.app.popup.borrow().outer;
            let open_popup = first.app.input_mode != InputMode::Normal;
            // What is behind a popup only closes it.
            if open_popup && !outer.contains(Position::new(x, y)) {
                continue;
            }
            // Each one gets a diary of its own, so never the same one twice.
            let opened = format!("{:?} {outer:?} {x},{y} {text}", first.app.open());
            if !tried.insert(opened) {
                continue;
            }
            let mut s = diary()?;
            open(&mut s);
            s.click(x, y);
            if s.screen() == before {
                wrong.push(format!("{name}: {text:?} at {x},{y}"));
                failed = true;
            }
        }
        if failed {
            wrong.push(before);
        }
        Ok(())
    })?;
    assert!(tried.len() > 60, "{}", tried.len());
    check(wrong)
}

fn edit_activity(s: &mut Shared) {
    s.row(|row| matches!(row, DiaryRow::ActivityRow { .. }));
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::ActivityInput);
}

/// None of this answered the mouse at first.
#[test]
fn an_activity_is_changed_with_the_mouse_alone() -> Result<()> {
    for size in WINDOWS {
        let mut s = diary()?;
        s.size = size;
        let saved = |s: &Shared| {
            let activity = &s.other.activities_on(s.day).unwrap()[0];
            (activity.name.clone(), activity.kcal, activity.included)
        };
        let before = saved(&s);
        assert_eq!(before, ("Walk".into(), 100, true));

        edit_activity(&mut s);
        s.click_on("Burned");
        s.retype("250");
        s.click_on("[x] Include");
        assert!(!s.app.activity_input_included, "{size:?}");
        s.click_on("[ Cancel ]");
        assert_eq!(s.app.input_mode, InputMode::Normal, "{size:?}");
        assert_eq!(saved(&s), before, "{size:?}");

        edit_activity(&mut s);
        s.click_on("Burned");
        s.retype("250");
        s.click_on("Name");
        s.retype("Long walk");
        s.click_on("[x] Include");
        s.click_on("[ ] Include");
        s.click_on("[x] Include");
        // A click beside the form keeps what was typed.
        s.click(0, 5);
        assert_eq!(s.app.input_mode, InputMode::ActivityInput, "{size:?}");
        s.click_on("[ Done ]");
        assert_eq!(s.app.input_mode, InputMode::Normal, "{}", s.status());
        assert_eq!(saved(&s), ("Long walk".into(), 250, false), "{size:?}");
    }
    Ok(())
}

type Chosen = fn(&App) -> bool;

/// Words on a screen, and how to see that a click on them chose what they name.
type Choices = (&'static str, Open, Vec<(&'static str, Chosen)>);

fn choices() -> Vec<Choices> {
    use CreateFoodField as Food;
    use RecipeField as Recipe;
    vec![
        (
            "new food",
            |s| {
                search(s, "nothing like it");
                go(s, &[KeyCode::Enter, KeyCode::Char('1')]);
            },
            vec![
                ("Fat", |a| a.create_food_field == Food::Fat),
                ("Sodium", |a| a.create_food_field == Food::Sodium),
                ("Calories", |a| a.create_food_field == Food::Calories),
                ("Protein", |a| a.create_food_field == Food::Protein),
                ("Serving name", |a| a.create_food_field == Food::ServingName),
                ("Name *", |a| a.create_food_field == Food::Name),
            ],
        ),
        (
            "two ways to create",
            |s| {
                search(s, "nothing like it");
                s.press(KeyCode::Enter);
            },
            vec![("Enter nutrition by hand", |a| {
                a.input_mode == InputMode::CreateFood
            })],
        ),
        (
            "two ways to create",
            |s| {
                search(s, "nothing like it");
                s.press(KeyCode::Enter);
            },
            vec![("Build a recipe", |a| {
                a.input_mode == InputMode::CreateFoodRecipe
            })],
        ),
        (
            "recipe",
            recipe,
            vec![
                ("Servings", |a| a.recipe_field == Recipe::Servings),
                ("Serving name", |a| a.recipe_field == Recipe::ServingName),
                ("Serving weight", |a| a.recipe_field == Recipe::ServingGrams),
                ("Name *", |a| a.recipe_field == Recipe::Name),
                ("No ingredients yet", |a| {
                    a.input_mode == InputMode::RecipeSearch
                }),
            ],
        ),
        (
            "find an ingredient",
            ingredient,
            vec![("Barley soup", |a| a.recipe_ingredients.len() == 1)],
        ),
        (
            "day actions",
            |s| s.text("c"),
            vec![("Clear day", |a| a.input_mode == InputMode::ConfirmClearDay)],
        ),
        (
            "months",
            |s| {
                date(s);
                s.app.input_mode = InputMode::CalendarMonthPicker;
                s.app.calendar_month_cursor = 2;
            },
            vec![("August", |a| {
                a.input_mode == InputMode::CalendarPicker && a.calendar_view_date.month() == 8
            })],
        ),
        (
            "years",
            |s| {
                date(s);
                s.app.input_mode = InputMode::CalendarYearPicker;
                s.app.calendar_year_cursor = 2026;
            },
            vec![("2024", |a| {
                a.input_mode == InputMode::CalendarPicker && a.calendar_view_date.year() == 2024
            })],
        ),
        (
            "find an activity",
            |s| {
                s.row(|row| matches!(row, DiaryRow::AddActivity));
                s.press(KeyCode::Enter);
                s.text("yoga");
            },
            vec![
                ("Yoga, Bikram", |a| {
                    a.catalog_focus == 1 && a.catalog_pick_idx == 1
                }),
                ("Search:", |a| a.catalog_focus == 0),
                ("Duration", |a| a.catalog_focus == 1),
            ],
        ),
        (
            "pair, file",
            |s| {
                s.text("oshttps://example.org");
                s.press(KeyCode::Enter);
            },
            vec![
                ("Server address", |a| {
                    matches!(a.sync_panel.screen, Screen::Address)
                }),
                ("~/laptop.token", |a| {
                    matches!(a.sync_panel.screen, Screen::File)
                }),
            ],
        ),
        (
            "conflicts",
            |s| {
                paired(s);
                s.app.sync_panel.screen = Screen::Review(report(&["Weight"]));
            },
            vec![
                ("80.7 kg", |a| {
                    a.sync_panel.choices["Weight"] == crate::sync::Resolution::Remote
                }),
                ("81.2 kg", |a| {
                    a.sync_panel.choices["Weight"] == crate::sync::Resolution::Local
                }),
                ("Server", |a| {
                    a.sync_panel.choices["Weight"] == crate::sync::Resolution::Remote
                }),
                ("This device", |a| {
                    a.sync_panel.choices["Weight"] == crate::sync::Resolution::Local
                }),
            ],
        ),
        (
            "height in feet",
            |s| {
                s.app.height_unit_cm = false;
                profile_row(s, "recommended", 2);
                s.press(KeyCode::Enter);
            },
            vec![
                ("7in", |a| a.height_field == 1),
                ("5ft", |a| a.height_field == 0),
            ],
        ),
        (
            "targets in the profile",
            |s| profile_row(s, "targets", 1),
            vec![
                ("Protein", |a| a.profile_cursor == 6),
                ("Protein", |a| a.input_mode == InputMode::EditProfile),
                ("Fat", |a| {
                    a.profile_cursor == 8 && a.input_mode == InputMode::Normal
                }),
            ],
        ),
    ]
}

#[test]
fn every_field_and_every_row_of_a_list_is_chosen_with_a_click() -> Result<()> {
    let mut wrong = vec![];
    for (name, open, words) in choices() {
        for size in [(80, 34), (120, 45)] {
            let mut s = diary()?;
            s.size = size;
            open(&mut s);
            let popup = s.app.input_mode != InputMode::Normal;
            for (text, chosen) in &words {
                let screen = s.screen();
                // The diary behind a popup shows some of the same words.
                let outer = s.app.popup.borrow().outer;
                let place = drawn(&s.draw()).iter().find_map(|line| {
                    (0..line.text.len()).find_map(|at| {
                        let place = (line.columns[at], line.y);
                        let inside = !popup || outer.width == 0 || outer.contains(place.into());
                        let found = inside && (popup || line.y > 2) && starts(&line.text, at, text);
                        found.then_some(place)
                    })
                });
                let Some((x, y)) = place else {
                    wrong.push(format!("{name}: {text:?} is not drawn\n{screen}"));
                    break;
                };
                s.click(x, y);
                if !chosen(&s.app) {
                    wrong.push(format!("{name}: {text:?} at {x},{y}\n{screen}"));
                    break;
                }
            }
        }
    }
    check(wrong)
}

#[test]
fn a_list_or_a_question_closes_on_a_click_beside_it_and_a_form_stays() -> Result<()> {
    use InputMode::*;
    let mut wrong = vec![];
    each_screen(|name, _, s| {
        let mode = s.app.input_mode;
        s.draw();
        let outer = s.app.popup.borrow().outer;
        if mode == Normal || outer.width == 0 || outer.contains((0, 10).into()) {
            return Ok(());
        }
        let typed = matches!(
            mode,
            Search
                | ConfirmServing
                | ActivityInput
                | ActivityCatalogSearch
                | RenameMeal
                | AddMealInput
                | CreateFood
                | CreateFoodRecipe
                | RecipeSearch
                | RecipeAmount
                | SaveDayTemplate
                | FirstRunStorage
                | FirstRunDisclaimer
                | FirstRunDetails
        ) || matches!(
            s.app.sync_panel.screen,
            Screen::Address | Screen::File | Screen::Review(_)
        ) && mode == Sync;
        let before = s.screen();
        s.click(0, 10);
        let stayed = s.screen() == before;
        if stayed != typed {
            wrong.push(format!("{name}: stayed {stayed}\n{before}"));
        }
        Ok(())
    })?;
    check(wrong)
}

#[test]
fn a_click_meant_for_an_earlier_screen_is_dropped() -> Result<()> {
    let press = |s: &mut Shared, (x, y): (u16, u16)| {
        s.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    };
    // Twice on a hint before the first one is drawn deletes one food.
    let mut s = diary()?;
    s.size = (120, 36);
    let soup = s.other.get_diary_entries(s.day)?[0].food_id;
    s.log("Lunch", soup, 200.0)?;
    s.app.tick();
    food(&mut s);
    let delete = s.find("d:del");
    press(&mut s, delete);
    press(&mut s, delete);
    assert_eq!(s.live()?.len(), 1);
    s.click_on("Ctrl+Z to undo");
    assert_eq!(s.live()?.len(), 2);

    // A key opened something else over what was clicked.
    let mut s = diary()?;
    let tab = s.find("4 Profile");
    s.text("cx");
    press(&mut s, tab);
    assert_eq!(s.app.input_mode, InputMode::ConfirmClearDay);
    assert_eq!(s.app.view, View::Diary);
    // Now it is beside what is on screen, which is no.
    s.draw();
    press(&mut s, tab);
    assert_eq!(s.app.input_mode, InputMode::Normal);
    assert_eq!(s.live()?.len(), 1);
    Ok(())
}

/// The list behind a question had been drawn first, with rows of its own.
#[test]
fn what_is_behind_a_question_never_answers_it() -> Result<()> {
    for size in WINDOWS {
        let mut s = diary()?;
        s.size = size;
        s.text("car");
        assert_eq!(s.app.input_mode, InputMode::ConfirmReplaceWithTemplate);
        let buffer = s.draw();
        let popup = s.app.popup.take();
        let bottom = buffer.area.height - 1;
        for (area, hit) in &popup.hits {
            let inside = popup.outer.intersection(*area) == *area;
            assert!(inside || area.y == bottom, "{hit:?} at {area:?}, {size:?}");
            assert!(!matches!(hit, Hit::Row(_)), "{hit:?} at {area:?}, {size:?}");
        }
    }
    Ok(())
}

#[test]
fn the_units_of_a_number_are_opened_and_chosen_with_clicks() -> Result<()> {
    let mut s = diary()?;
    s.open_weight();
    s.retype("80");
    s.click_on("kg ▾");
    assert!(s.app.weight_unit_open);
    s.click_on("lbs");
    assert!(!s.app.weight_unit_open && !s.app.weight_unit_kg);
    assert_eq!(s.app.input_buffer, "176.4");
    s.retype("170");
    s.click_on("Enter:save");
    let weight = s.other.get_weight(s.day).unwrap();
    assert!((weight - 170.0 / 2.204_622_6).abs() < 0.01, "{weight}");

    // Typing goes on in the number.
    profile_row(&mut s, "recommended", 2);
    s.press(KeyCode::Enter);
    s.click_on("cm ▾");
    assert!(s.app.profile_unit_open);
    let (x, y) = s.find("ft");
    s.click(x, y);
    assert!(!s.app.profile_unit_open && !s.app.height_unit_cm);
    s.retype("6");
    s.click_on("Enter:save");
    let height = s.other.get_profile()?.height_cm.unwrap();
    assert!(height > 182.0, "{height}: {}", s.status());
    Ok(())
}

#[test]
fn a_food_is_carried_to_the_row_that_is_clicked() -> Result<()> {
    let mut s = diary()?;
    s.size = (120, 45);
    let meal = |s: &Shared| s.other.get_diary_entries(s.day).unwrap()[0].meal.clone();
    food(&mut s);
    s.press(KeyCode::Char('m'));
    s.click_on("Dinner");
    assert_eq!(s.app.input_mode, InputMode::Moving);
    s.click_on("Barley soup");
    assert_eq!(s.app.input_mode, InputMode::Normal, "{}", s.status());
    assert_eq!(meal(&s), "Dinner", "\n{}", s.screen());
    s.undo();
    assert_eq!(meal(&s), "Lunch");
    Ok(())
}

#[test]
fn a_second_click_opens_what_the_first_one_chose() -> Result<()> {
    let mut s = diary()?;
    for i in 0..30 {
        s.food(&format!("Barley bread {i:02}"))?;
    }
    s.reopen()?;
    search(&mut s, "barley bread");
    for _ in 0..14 {
        s.press(KeyCode::Down);
    }
    // Both land on the same food although the list has moved.
    let line = s.find("Barley bread").1 + 1;
    let words = |s: &Shared| {
        lines(&s.draw())
            .lines()
            .nth(line.into())
            .unwrap()
            .replace('▸', " ")
    };
    let clicked = words(&s);
    s.click(30, line);
    assert_eq!(words(&s), clicked);
    let name = s.app.search_results[s.app.search_cursor]
        .description
        .clone();
    assert!(clicked.contains(&name), "{name} for {clicked}");
    assert_eq!(s.app.input_mode, InputMode::Search);
    s.click(30, line);
    assert_eq!(s.app.input_mode, InputMode::ConfirmServing);
    assert_eq!(s.app.search_selected_food_name, name);
    Ok(())
}

#[test]
fn the_arrows_around_a_choice_step_it_both_ways() -> Result<()> {
    let mut s = diary()?;
    s.text("o");
    let line = s.find("Theme").1;
    let columns = |s: &Shared| -> Vec<u16> {
        let buffer = s.draw();
        let arrow = |x: &u16| ["‹", "›"].contains(&buffer[(*x, line)].symbol());
        (0..s.size.0).filter(arrow).collect()
    };
    let first = s.app.theme.preset_index;
    let next = columns(&s)[1];
    s.click(next, line);
    assert_ne!(s.app.theme.preset_index, first);
    assert_eq!(s.app.options_cursor, App::OPT_THEME);
    let before = columns(&s)[0];
    s.click(before, line);
    assert_eq!(s.app.theme.preset_index, first);
    Ok(())
}

#[test]
fn the_wheel_moves_through_lists_and_long_texts() -> Result<()> {
    let mut s = diary()?;
    type At = fn(&App) -> usize;
    let lists: [(Open, At); 5] = [
        (|s| s.text("c"), |a| a.day_actions_cursor),
        (
            |s| {
                option(s, App::OPT_LEGAL);
                s.press(KeyCode::Enter);
            },
            |a| a.legal_scroll as usize,
        ),
        (
            |s| {
                s.row(|row| matches!(row, DiaryRow::AddActivity));
                s.press(KeyCode::Enter);
            },
            |a| a.catalog_pick_idx,
        ),
        (
            |s| {
                s.app.input_mode = InputMode::CalendarMonthPicker;
                s.app.calendar_month_cursor = 3;
            },
            |a| a.calendar_month_cursor as usize,
        ),
        (
            |s| {
                s.app.input_mode = InputMode::CalendarYearPicker;
                s.app.calendar_year_cursor = 2026;
            },
            |a| a.calendar_year_cursor as usize,
        ),
    ];
    for (i, (open, at)) in lists.into_iter().enumerate() {
        open(&mut s);
        s.draw();
        let from = at(&s.app);
        s.mouse(MouseEventKind::ScrollDown, 40, 12);
        assert_eq!(at(&s.app), from + 1, "{i}");
        s.mouse(MouseEventKind::ScrollUp, 40, 12);
        assert_eq!(at(&s.app), from, "{i}");
        s.app.input_mode = InputMode::Normal;
    }
    Ok(())
}

/// A message covers the keys on the bottom line, so what it names has to work.
#[test]
fn what_a_message_says_to_press_can_be_clicked() -> Result<()> {
    let mut s = diary()?;
    let meal = |s: &Shared| s.other.get_diary_entries(s.day).unwrap()[0].meal.clone();
    food(&mut s);
    s.press(KeyCode::Char('m'));
    s.click_on("Esc to cancel");
    assert_eq!(s.app.input_mode, InputMode::Normal);
    s.press(KeyCode::Char('m'));
    s.click_on("Dinner");
    s.click_on("m/Enter to drop");
    assert_eq!(s.app.input_mode, InputMode::Normal);
    assert_eq!(meal(&s), "Dinner");
    s.undo();
    assert_eq!(meal(&s), "Lunch");

    food(&mut s);
    let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    s.app.handle_key(ctrl('v'));
    s.click_on("Ctrl+C to copy");
    s.click_on("Ctrl+V to paste");
    assert_eq!(s.live()?.len(), 2, "{}", s.status());

    // Another program changed the value that is being typed.
    s.open_weight();
    s.retype("81");
    s.other.log_weight(s.day, 82.0, None)?;
    s.press(KeyCode::Enter);
    s.click_on("Enter to replace");
    assert_eq!(s.app.input_mode, InputMode::Normal, "{}", s.status());
    assert_eq!(s.other.get_weight(s.day), Some(81.0));

    s.app
        .set_status("Food unavailable. Press r for the current list.");
    s.click_on("r for the current list");
    assert_eq!(s.app.input_mode, InputMode::Repeat);
    s.press(KeyCode::Esc);
    food(&mut s);
    s.app
        .set_status("Nothing to repeat yet. Press a to add a food.");
    s.click_on("a to add a food");
    assert_eq!(s.app.input_mode, InputMode::Search);
    Ok(())
}

#[test]
fn a_click_on_a_message_brings_the_keys_under_it_back() -> Result<()> {
    let mut s = diary()?;
    s.text("cx");
    s.click_on("any other key");
    assert!(!s.screen().contains("?:help"), "{}", s.screen());
    s.click_on("Clear cancelled");
    s.click_on("?:help");
    assert!(s.app.show_help);
    Ok(())
}

/// `Esc` did nothing here and `q` closed the app.
#[test]
fn every_key_but_yes_leaves_the_question_about_a_target() -> Result<()> {
    let id = INLINE_TARGET_IDS[0];
    for key in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('1')] {
        let mut s = diary()?;
        assert!(s.other.set_custom_target(id, Some(120.0), None));
        profile_row(&mut s, "targets", 6);
        s.press(KeyCode::Char('d'));
        assert!(s.screen().contains("to default?"));
        s.press(key);
        assert!(!s.screen().contains("to default?"), "{key:?}");
        assert!(!s.app.should_quit, "{key:?}");
        assert_eq!(s.app.view, View::Profile, "{key:?}");
        assert!(s.other.custom_target(id)?.is_some(), "{key:?}");
        s.press(KeyCode::Char('d'));
        s.click_on("y:yes");
        assert!(s.other.custom_target(id)?.is_none(), "{key:?}");
    }
    Ok(())
}
