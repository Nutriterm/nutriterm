//! Packaged foods in the search box, from a small library and an online search
//! that is answered from this process.

use super::packaged::Answer;
use super::test_support::{shared, Shared};
use super::*;
use crate::barcode_library::Library;
use crate::food_facts::Limited;
use crate::packaged::sample;
use std::sync::atomic::{AtomicUsize, Ordering};

const NOTE: &str = "Sends only these words to Open Food Facts.";
const SKYR: &str = "00067000104022";

impl Shared {
    fn names(&self) -> Vec<&str> {
        let rows = self.app.search_results.iter();
        rows.map(|row| row.description.as_str()).collect()
    }

    /// Until the library's names are indexed.
    fn prepared(&mut self) {
        for _ in 0..1000 {
            self.answered();
            if self.app.search_origin() != Some("Preparing packaged foods…") {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("no index");
    }

    fn leave(&mut self) {
        while self.app.input_mode != InputMode::Normal {
            self.press(KeyCode::Esc);
        }
    }
}

fn with_library() -> Result<Shared> {
    let mut s = shared()?;
    let library = Library::sample(&s.path())?;
    s.app.packaged.open(library);
    s.search("oat");
    s.prepared();
    s.leave();
    Ok(s)
}

#[test]
fn the_library_answers_beside_the_diary_and_what_is_logged_stays() -> Result<()> {
    let mut s = shared()?;
    s.food("Oat porridge")?;
    s.food("Soup with oats")?;
    let library = Library::sample(&s.path())?;
    s.app.packaged.open(library);
    s.app.tick();
    s.search("oat");
    // The diary's own foods never wait for the library.
    assert_eq!(s.names(), ["Oat porridge", "Soup with oats"]);
    s.press(KeyCode::Down);
    s.prepared();
    let found = [
        "Oat porridge",
        "Soup with oats",
        "Oat bar (Example)",
        "Oat milk (Example)",
        "Crème brûlée (Oatly & Co)",
    ];
    assert_eq!(s.names(), found);
    assert_eq!(s.app.search_cursor, 1, "the highlight stays on its food");
    let screen = s.screen();
    assert!(!screen.contains("Open Food Facts ·"), "{screen}");
    for text in ["Oat bar (Example)", "400kcal", "Search online"] {
        assert!(screen.contains(text), "{text}\n{screen}");
    }

    s.press(KeyCode::Down);
    assert!(s.screen().contains("Open Food Facts · ODbL"));
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::ConfirmServing);
    let screen = s.screen();
    for text in ["Oat bar (Example)", "100 g", "400"] {
        assert!(screen.contains(text), "{text}\n{screen}");
    }
    let before = s.live()?;
    // Going back saves nothing.
    s.press(KeyCode::Esc);
    assert_eq!(s.app.input_mode, InputMode::Search);
    assert_eq!(s.other.search_foods("Oat bar", 5).len(), 0);
    s.press(KeyCode::Enter);
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::Normal);
    assert_eq!(s.live()?.len(), before.len() + 1);
    let entry = s.other.get_diary_entries(s.day)?.pop().unwrap();
    assert_eq!(entry.food_name, "Oat bar");
    assert_eq!((entry.serving_qty, entry.gram_weight), (1.0, 100.0));
    assert_eq!(s.other.search_foods("4006381333931", 5).len(), 1);

    // From now on it is the diary's own, and listed once.
    s.search("oat");
    s.prepared();
    let bars = s
        .names()
        .iter()
        .filter(|name| name.starts_with("Oat bar"))
        .count();
    assert_eq!(bars, 1, "{:?}", s.names());
    let own = &s.app.search_results[0];
    assert!(own.packaged.is_none() && own.food_id < 0);
    s.leave();
    s.undo();
    assert_eq!(s.live()?, before);
    Ok(())
}

#[test]
fn a_scanned_code_opens_its_label_from_the_library_without_going_online() -> Result<()> {
    // Any lookup or online search fails these tests.
    let mut s = with_library()?;
    s.press(KeyCode::Char('/'));
    s.text(SKYR);
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::ConfirmServing);
    assert_eq!(s.app.search_selected_food_name, "Skyr (Dairy)");
    s.leave();

    // One that is typed shows first, and the switch asks only about a miss.
    s.app.online.dir = Some(s.path());
    crate::food_facts::Client::Terminal.set_always(&s.path(), true)?;
    s.search(SKYR);
    s.answered();
    assert_eq!(s.names(), ["Skyr (Dairy)"]);
    s.leave();
    s.app.online.look_up = |code| {
        assert_eq!(code, "00041570054161", "the library's label is unusable");
        Ok(None)
    };
    s.search("041570054161");
    s.answered();
    assert!(s.screen().contains("This one's new."));
    Ok(())
}

#[test]
fn words_are_sent_only_from_the_search_online_row() -> Result<()> {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    let mut s = shared()?;
    s.food("Oat porridge")?;
    s.app.tick();
    s.app.packaged.search = |words| {
        ASKED.fetch_add(1, Ordering::SeqCst);
        assert_eq!(words, "oat drink");
        let mut drink = sample("00036000291452", "Oat drink", "Example", 45.0);
        drink.food.serving = Some(250.0);
        drink.food.per = crate::food_facts::Unit::Ml;
        Ok(vec![drink, sample(SKYR, "Oat drink vanilla", "", 60.0)])
    };
    // Typing, waiting, moving about and Enter send nothing.
    s.search("Oat DRINK!");
    for _ in 0..5 {
        s.answered();
    }
    let screen = s.screen();
    for text in [
        "No match",
        "  Search online",
        NOTE,
        "▸ + Create custom food...",
    ] {
        assert!(screen.contains(text), "{text}\n{screen}");
    }
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::CreateFoodPicker);
    s.leave();
    s.press(KeyCode::Char('/'));
    s.text("oat");
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::ConfirmServing);
    s.leave();
    assert_eq!(ASKED.load(Ordering::SeqCst), 0);

    s.search("Oat DRINK!");
    s.press(KeyCode::Up);
    assert!(s.screen().contains("▸ Search online"));
    s.press(KeyCode::Enter);
    assert!(s.screen().contains("Searching online…"));
    s.press(KeyCode::Enter);
    s.answered();
    s.app.tick();
    assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    assert_eq!(s.names(), ["Oat drink (Example)", "Oat drink vanilla"]);
    assert_eq!(s.app.search_cursor, 0);
    let screen = s.screen();
    assert!(screen.contains("Open Food Facts · ODbL"), "{screen}");
    assert!(!screen.contains("Search online"), "{screen}");

    // The same words again in this search box need no other request.
    s.press(KeyCode::Backspace);
    s.app.force_flush_pending_search();
    s.answered();
    assert_eq!(s.names(), ["Oat drink (Example)", "Oat drink vanilla"]);
    assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    s.press(KeyCode::Enter);
    assert!(s.screen().contains("250 ml"));
    s.press(KeyCode::Enter);
    let entry = s.other.get_diary_entries(s.day)?.pop().unwrap();
    assert_eq!(
        (entry.food_name.as_str(), entry.gram_weight),
        ("Oat drink", 250.0)
    );
    assert_eq!(entry.serving_unit.as_deref(), Some("250 ml"));

    // It is in the diary now, so it works offline.
    s.search("oat drink");
    s.answered();
    assert_eq!(s.names()[0], "Oat drink");
    assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    Ok(())
}

#[test]
fn a_search_that_brings_nothing_says_why() -> Result<()> {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    let mut s = shared()?;
    s.app.packaged.search = |_| match ASKED.fetch_add(1, Ordering::SeqCst) {
        0 => Err(Limited.into()),
        1 => anyhow::bail!("offline"),
        _ => Ok(Vec::new()),
    };
    s.food("Barley soup")?;
    s.app.tick();
    // With a food above the row, and with none.
    for (text, size) in [
        ("barley", (80, 24)),
        ("zzz", (80, 24)),
        ("barley", (60, 16)),
        ("zzz", (60, 16)),
    ] {
        ASKED.store(0, Ordering::SeqCst);
        s.size = size;
        s.search(text);
        s.click_on("Search online");
        s.press(KeyCode::Enter);
        for (asked, message) in [
            (1, "Open Food Facts limits requests."),
            (2, "Couldn't reach Open Food Facts."),
        ] {
            for _ in 0..3 {
                s.answered();
            }
            assert_eq!(ASKED.load(Ordering::SeqCst), asked, "no retries by itself");
            let screen = s.screen();
            assert!(screen.contains(message), "{screen}");
            s.click_on("Try again");
            s.press(KeyCode::Enter);
        }
        s.answered();
        let screen = s.screen();
        assert!(screen.contains("Open Food Facts has no match"), "{screen}");
        for gone in ["Try again", "Search online"] {
            assert!(!screen.contains(gone), "{screen}");
        }
        assert_eq!(s.app.search_cursor, s.app.last_search_row());
        s.leave();
    }
    Ok(())
}

#[test]
fn the_serving_on_a_label_is_counted_and_saved() -> Result<()> {
    let mut s = shared()?;
    s.app.packaged.search = |words| {
        let mut skyr = sample(SKYR, words, "Dairy", 60.0);
        skyr.food.serving = Some(175.0);
        Ok(vec![skyr])
    };
    s.search("skyr");
    s.press(KeyCode::Up);
    s.press(KeyCode::Enter);
    s.answered();
    s.press(KeyCode::Enter);
    let screen = s.screen();
    for text in [
        "skyr (Dairy)",
        " 1  serving ",
        "● Label serving",
        " 175 g each ",
        "○ Custom weight",
    ] {
        assert!(screen.contains(text), "{text}\n{screen}");
    }
    s.press(KeyCode::Char('2'));
    let screen = s.screen();
    for text in [" 2▏ serving ", "210 kcal", "Total weight   350 g"] {
        assert!(screen.contains(text), "{text}\n{screen}");
    }
    s.press(KeyCode::Enter);
    let entry = s.other.get_diary_entries(s.day)?.pop().unwrap();
    assert_eq!((entry.serving_qty, entry.gram_weight), (2.0, 350.0));
    Ok(())
}

#[test]
fn an_answer_stays_with_its_words() -> Result<()> {
    let mut s = shared()?;
    s.app.packaged.search = |words| Ok(vec![sample(SKYR, words, "", 60.0)]);
    s.search("skyr");
    s.press(KeyCode::Up);
    s.press(KeyCode::Enter);
    s.text("x");
    s.app.force_flush_pending_search();
    std::thread::sleep(std::time::Duration::from_millis(50));
    s.answered();
    assert!(s.names().is_empty(), "{:?}", s.names());
    assert!(s.screen().contains("Search online"));
    s.press(KeyCode::Backspace);
    s.app.force_flush_pending_search();
    s.answered();
    assert_eq!(s.names(), ["skyr"]);
    // Nothing is kept for the next time the box opens.
    s.leave();
    s.search("skyr");
    assert!(s.app.packaged.answers.is_empty());
    assert!(matches!(s.app.words_row(), Some("Search online")));
    // Barcodes and single letters aren't words to send.
    for text in ["s", "%%", "0670001", "12 34"] {
        s.leave();
        s.search(text);
        s.answered();
        assert_eq!(s.app.words_row(), None, "{text}");
    }
    assert!(!s
        .app
        .packaged
        .answers
        .values()
        .any(|a| matches!(a, Answer::Found(_))));
    Ok(())
}

#[test]
fn the_mouse_finds_the_online_row_at_every_width() -> Result<()> {
    let mut s = with_library()?;
    s.food("Oat porridge")?;
    s.app.tick();
    for size in [(60, 16), (80, 24), (200, 60)] {
        s.size = size;
        for (text, count) in [("oat", 4), ("zzz", 0)] {
            s.search(text);
            s.prepared();
            assert_eq!(s.app.search_results.len(), count, "{text}");
            let screen = s.screen();
            assert!(screen.contains(NOTE), "{size:?}\n{screen}");
            let area = ratatui::layout::Rect::new(0, 0, size.0, size.1);
            let layout = ui::search_layout(&s.app, area);
            for (label, index) in [("Search online", 0), ("+ Create custom food...", 1)] {
                let (x, y) = s.find(label);
                let found = layout.index_at(x, y, count);
                assert_eq!(found, Some(count + index), "{label} {size:?}");
                s.click(x, y);
                if label == "Search online" {
                    assert_eq!(s.app.search_cursor, count);
                }
            }
            s.leave();
        }
    }
    Ok(())
}
