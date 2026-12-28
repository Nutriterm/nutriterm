use super::super::test_support::{shared, Shared};
use super::super::{InputMode, MULTIPLE_LABELS, SEARCH_DEBOUNCE_MS};
use super::*;
use anyhow::Result;
use crossterm::event::KeyCode;

/// Searches that end when the test says so. Each finds one food, named after
/// its text. When a key waits for one, the search gives up and finds none.
struct Slow {
    started: Receiver<String>,
    finish: Sender<()>,
}

impl Slow {
    fn start(s: &mut Shared) -> Self {
        let (start_of, started) = channel();
        let (finish, finished) = channel::<()>();
        s.app.search_thread.running = Some(start(move |question| {
            start_of.send(question.text.clone()).ok()?;
            finished.recv_timeout(Duration::from_secs(10)).ok()?;
            Some(vec![(1, format!("Found for {}", question.text), None)])
        }));
        Self { started, finish }
    }

    /// The text of the next search to start.
    fn next(&self) -> String {
        self.started.recv_timeout(Duration::from_secs(30)).unwrap()
    }
}

fn type_and_tick(s: &mut Shared, text: &str) {
    s.text(text);
    s.app.tick();
}

fn wait_for(s: &mut Shared, done: impl Fn(&Shared) -> bool) {
    let since = Instant::now();
    while !done(s) {
        assert!(since.elapsed() < Duration::from_secs(30), "no results");
        std::thread::sleep(Duration::from_millis(2));
        s.app.tick();
    }
}

fn found(s: &Shared) -> Vec<&str> {
    let results = s.app.search_results.iter();
    results.map(|found| found.description.as_str()).collect()
}

fn found_for_recipe(s: &Shared) -> Vec<&str> {
    let results = s.app.recipe_search_results.iter();
    results.map(|found| found.description.as_str()).collect()
}

#[test]
fn a_search_on_its_own_thread_finds_the_diarys_foods() -> Result<()> {
    let mut s = shared()?;
    for name in ["Zucchini soup", "Zucchini bread", "Milk"] {
        s.food(name)?;
    }
    s.app.open_search_for_meal("Lunch");
    type_and_tick(&mut s, "zucch");
    wait_for(&mut s, |s| s.app.pending_search_at.is_none());
    assert_eq!(found(&s), ["Zucchini soup", "Zucchini bread"]);
    s.app.open_ingredient_search();
    type_and_tick(&mut s, "zucchini b");
    wait_for(&mut s, |s| s.app.pending_recipe_search_at.is_none());
    assert_eq!(found_for_recipe(&s), ["Zucchini bread"]);
    assert!(s.app.search_thread.running.is_some());

    // The thread let go of the diary, so closing it leaves one whole file.
    s.other = Database::open_in_memory()?;
    s.app.db = Database::open_in_memory()?;
    let left: Vec<_> = std::fs::read_dir(s.path())?
        .map(|file| Ok(file?.file_name()))
        .collect::<std::io::Result<_>>()?;
    assert_eq!(left, ["diary.sqlite3"]);
    Ok(())
}

#[test]
fn keys_do_not_wait_for_a_slow_search_and_only_the_latest_text_counts() -> Result<()> {
    let mut s = shared()?;
    let slow = Slow::start(&mut s);
    s.app.open_search_for_meal("Lunch");
    type_and_tick(&mut s, "mi");
    assert_eq!(slow.next(), "mi");
    type_and_tick(&mut s, "l");
    type_and_tick(&mut s, "k");
    assert!(s.app.pending_search_at.is_some());

    // The first search is done once the thread starts another, but its text
    // is no longer in the box. Nobody needs the one for "mil" at all.
    slow.finish.send(())?;
    assert_eq!(slow.next(), "milk");
    s.app.tick();
    assert!(found(&s).is_empty());
    assert!(s.app.pending_search_at.is_some());
    slow.finish.send(())?;
    wait_for(&mut s, |s| s.app.pending_search_at.is_none());
    assert_eq!(found(&s), ["Found for milk"]);

    s.app.open_ingredient_search();
    type_and_tick(&mut s, "ri");
    assert_eq!(slow.next(), "ri");
    type_and_tick(&mut s, "ce");
    slow.finish.send(())?;
    assert_eq!(slow.next(), "rice");
    s.app.tick();
    assert!(found_for_recipe(&s).is_empty());
    slow.finish.send(())?;
    wait_for(&mut s, |s| s.app.pending_recipe_search_at.is_none());
    assert_eq!(found_for_recipe(&s), ["Found for rice"]);
    Ok(())
}

#[test]
fn enter_picks_a_food_for_the_typed_text_while_its_search_runs() -> Result<()> {
    let mut s = shared()?;
    s.food("Zucchini soup")?;
    let slow = Slow::start(&mut s);
    s.app.open_search_for_meal("Lunch");
    type_and_tick(&mut s, "zucch");
    assert_eq!(slow.next(), "zucch");
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::ConfirmServing);
    assert_eq!(s.app.search_selected_food_name, "Zucchini soup");

    slow.finish.send(())?;
    s.press(KeyCode::Esc);
    type_and_tick(&mut s, "i");
    assert_eq!(slow.next(), "zucchi");
    assert_eq!(found(&s), ["Zucchini soup"]);
    Ok(())
}

#[test]
fn enter_does_not_pick_between_labels_that_were_only_just_found() -> Result<()> {
    let mut s = shared()?;
    for name in ["Small box", "Large box"] {
        let id = s.food(name)?;
        crate::barcode::assign(s.other.conn(), id, "04006381333931")?;
    }
    let (finish, finished) = channel::<()>();
    s.app.search_thread.running = Some(start(move |question| {
        finished.recv_timeout(Duration::from_secs(10)).ok()?;
        read_foods(question)
    }));
    s.app.open_search_for_meal("Lunch");
    type_and_tick(&mut s, "4006381333931");
    // The search takes longer than anyone would call typing ahead.
    std::thread::sleep(Duration::from_millis(SEARCH_DEBOUNCE_MS + 20));
    finish.send(())?;
    wait_for(&mut s, |s| s.app.pending_search_at.is_none());
    assert_eq!(found(&s).len(), 2);
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::Search);
    assert_eq!(s.status(), MULTIPLE_LABELS);
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::ConfirmServing);
    Ok(())
}

#[test]
fn a_closed_search_takes_no_answer_and_holds_up_nothing() -> Result<()> {
    let mut s = shared()?;
    let slow = Slow::start(&mut s);
    s.app.open_search_for_meal("Lunch");
    type_and_tick(&mut s, "milk");
    assert_eq!(slow.next(), "milk");
    s.press(KeyCode::Esc);
    assert_eq!(s.app.input_mode, InputMode::Normal);
    assert!(s.app.pending_search_at.is_none());

    // The same text again is another search: the foods may have changed.
    s.app.open_search_for_meal("Lunch");
    type_and_tick(&mut s, "milk");
    slow.finish.send(())?;
    assert_eq!(slow.next(), "milk");
    s.app.tick();
    assert!(found(&s).is_empty());

    // Closing the app while the search still runs.
    drop(s);
    assert!(slow.finish.send(()).is_ok());
    Ok(())
}

#[test]
fn a_search_that_fails_on_the_thread_runs_without_it() -> Result<()> {
    let mut s = shared()?;
    s.food("Zucchini soup")?;
    s.app.open_search_for_meal("Lunch");
    s.app.search_thread.running = Some(start(|_| None));
    type_and_tick(&mut s, "zucch");
    wait_for(&mut s, |s| s.app.pending_search_at.is_none());
    assert_eq!(found(&s), ["Zucchini soup"]);

    let (ask, _) = channel();
    let (_, answers) = channel();
    s.app.search_thread.running = Some((ask, answers));
    type_and_tick(&mut s, "ini s");
    assert!(s.app.pending_search_at.is_none());
    assert_eq!(found(&s), ["Zucchini soup"]);
    Ok(())
}
