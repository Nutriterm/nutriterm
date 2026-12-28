//! Open Food Facts from the search box, answered from this process.

use super::online::Answer;
use super::test_support::{shared, Shared};
use super::*;
use crate::food_facts::{Client, Product, Unit};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

const COLA: &str = "067000104022";

fn product(name: &str, per: Unit, serving: Option<f64>, nutrients: &[(i64, f64)]) -> Product {
    Product {
        name: name.into(),
        brand: "Coca-Cola".into(),
        nutrients: nutrients.iter().copied().collect(),
        per,
        serving,
    }
}

fn cola() -> Product {
    let label = [
        (nutrition::ENERGY_KCAL, 39.4366),
        (nutrition::PROTEIN, 0.0),
        (nutrition::CARBOHYDRATE, 10.9859),
        (nutrition::SODIUM, 7.04225),
    ];
    product("Coca-Cola", Unit::Ml, Some(355.0), &label)
}

impl Shared {
    /// Search the way someone at a keyboard does, then read the result.
    pub(super) fn search(&mut self, text: &str) {
        self.press(KeyCode::Char('/'));
        self.text(text);
        self.app.force_flush_pending_search();
        self.wait_out_typing();
        assert_eq!(self.app.input_mode, InputMode::Search);
    }

    /// The question's second row. The first one turns the switch on.
    fn just_once(&mut self) {
        self.answered();
        self.press(KeyCode::Down);
        assert!(self.screen().contains("▸ Just this once"));
        self.press(KeyCode::Enter);
    }

    fn wait_out_typing(&mut self) {
        let long_ago = Instant::now().checked_sub(std::time::Duration::from_secs(2));
        self.app.search_typed_at = long_ago;
    }

    /// Let the lookup finish the way the main loop does.
    pub(super) fn answered(&mut self) {
        let start = Instant::now();
        self.app.tick();
        while self.app.online_busy() || self.app.packaged_busy() {
            assert!(start.elapsed().as_secs() < 10, "no answer");
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.app.tick();
        }
    }

    fn switch_on(&mut self) {
        self.app.online.dir = Some(self.path());
        Client::Terminal.set_always(&self.path(), true).unwrap();
    }
}

#[test]
fn a_miss_is_sent_only_once_someone_chose_to() -> Result<()> {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    let mut s = shared()?;
    s.app.online.look_up = |code| {
        assert_eq!(code, "00067000104022");
        ASKED.fetch_add(1, Ordering::SeqCst);
        Ok(Some(cola()))
    };
    // A scanner types the digits and Enter faster than anyone reads.
    s.press(KeyCode::Char('/'));
    s.text(COLA);
    s.press(KeyCode::Enter);
    s.press(KeyCode::Enter);
    s.wait_out_typing();
    s.answered();
    assert_eq!(s.app.input_mode, InputMode::Search);
    let screen = s.screen();
    let question = [
        "Look up packages online?",
        "▸ Always look up online",
        "  Just this once",
        "+ Add from the label...",
        "Sends only the barcode to Open Food Facts.",
    ];
    for text in question {
        assert!(screen.contains(text), "{text}\n{screen}");
    }
    assert_eq!(ASKED.load(Ordering::SeqCst), 0);
    assert!(
        !s.app.online.always,
        "nor does its Enter turn the switch on"
    );

    s.just_once();
    let screen = s.screen();
    assert!(screen.contains("Looking up…"), "{screen}");
    assert!(!screen.contains("▸"), "nothing to choose yet: {screen}");
    s.press(KeyCode::Enter);
    s.answered();
    assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    assert!(!s.app.online.always);

    // A drink keeps the numbers on its label, and says what it is measured in.
    assert_eq!(s.app.input_mode, InputMode::CreateFood);
    let filled = ["Coca-Cola", "", "355", "140", "0", "39", "", "", "", "25"];
    assert_eq!(s.app.create_food_values, filled);
    for (width, height) in [(60, 16), (120, 40)] {
        s.size = (width, height);
        let screen = s.screen();
        for text in [
            "Serving size *",
            "1 ml counts as 1 g",
            "© Open Food Facts contributors · ODbL 1.0",
        ] {
            assert!(screen.contains(text), "{text}\n{screen}");
        }
    }
    s.press(KeyCode::F(10));
    let food = s.other.search_foods("Coca-Cola", 2);
    assert_eq!(food.len(), 1);
    let serving = &s.other.get_food_portions(food[0].0)?[0];
    assert_eq!(serving.description.as_deref(), Some("355 ml"));
    let saved = s.other.get_food_nutrients(food[0].0)?;
    let ids: Vec<_> = saved.iter().map(|n| n.nutrient_id).collect();
    assert!(!ids.contains(&nutrition::TOTAL_FAT), "still unknown");

    // The next scan is offline. The lookup's label belongs to one form.
    assert!(s.app.create_food_online.is_none());
    s.app.input_mode = InputMode::Normal;
    s.search(COLA);
    s.answered();
    assert_eq!(s.app.search_results[0].description, "Coca-Cola");
    assert!(!s.screen().contains("online"));
    assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    Ok(())
}

#[test]
fn always_saves_the_switch_and_looks_this_barcode_up() -> Result<()> {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    for writable in [true, false] {
        ASKED.store(0, Ordering::SeqCst);
        let mut s = shared()?;
        s.app.online.look_up = |_| {
            ASKED.fetch_add(1, Ordering::SeqCst);
            Ok(Some(cola()))
        };
        s.app.online.dir = writable.then(|| s.path());
        s.search(COLA);
        s.answered();
        s.press(KeyCode::Enter);
        s.answered();
        assert_eq!(ASKED.load(Ordering::SeqCst), 1);
        assert_eq!(s.app.input_mode, InputMode::CreateFood);
        assert_eq!(s.app.create_food_values[0], "Coca-Cola");
        assert_eq!(Client::Terminal.always(&s.path()), writable);
        let unsaved = "Couldn't save this setting. Try again in Options.";
        s.size = (60, 16);
        assert_eq!(s.screen().contains(unsaved), !writable, "{}", s.screen());
        while s.app.input_mode != InputMode::Normal {
            s.press(KeyCode::Esc);
        }

        // The next one goes straight to the lookup.
        s.search("055000001311");
        s.app.tick();
        assert_eq!(s.screen().contains("Look up packages online?"), !writable);
        s.answered();
        s.answered();
        assert_eq!(ASKED.load(Ordering::SeqCst), 1 + usize::from(writable));
    }
    Ok(())
}

#[test]
fn enter_never_chooses_an_answer_to_a_question_nobody_has_seen() -> Result<()> {
    let mut s = shared()?;
    s.app.online.dir = Some(s.path());
    // The library is still being read, however long ago the digits were typed.
    s.search(COLA);
    assert!(s.screen().contains("Looking up…"));
    assert!(!s.screen().contains("online"));
    s.press(KeyCode::Down);
    s.press(KeyCode::Enter);
    assert_eq!(s.app.input_mode, InputMode::Search);
    assert!(s.screen().contains("▸ Always look up online"));
    assert!(s.app.online.asked.is_none() && !Client::Terminal.always(&s.path()));
    Ok(())
}

#[test]
fn no_screen_says_that_a_barcode_was_not_found() -> Result<()> {
    let answers: [(super::online::LookUp, [&str; 3]); 4] = [
        (
            |_| Ok(None),
            [
                "This one's new. Add its label once.",
                "After that, every search opens it.",
                "▸ + Add from the label...",
            ],
        ),
        (
            |_| Ok(Some(product("Cherry cola", Unit::G, None, &[]))),
            [
                "Cherry cola · Coca-Cola",
                "Add the nutrition from its label.",
                "▸ + Add nutrition...",
            ],
        ),
        (
            |_| anyhow::bail!("offline"),
            ["No connection.", "▸ Try again", "  + Add from the label..."],
        ),
        (
            |_| Err(crate::food_facts::Limited.into()),
            [
                "Open Food Facts is busy.",
                "Try again in a minute.",
                "▸ Try again",
            ],
        ),
    ];
    let mut s = shared()?;
    s.size = (60, 16);
    for (look_up, expected) in answers {
        s.app.online.look_up = look_up;
        s.search(COLA);
        s.just_once();
        s.answered();
        let screen = s.screen();
        for text in expected {
            assert!(screen.contains(text), "{text}\n{screen}");
        }
        let lower = screen.to_lowercase();
        for blame in [
            "not found",
            "no match",
            "doesn't have",
            "missing",
            "sources",
        ] {
            assert!(!lower.contains(blame), "{blame}\n{screen}");
        }
        s.press(KeyCode::Esc);
    }
    Ok(())
}

#[test]
fn the_switch_asks_once_for_each_barcode() -> Result<()> {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    let mut s = shared()?;
    s.app.online.dir = Some(s.path());
    s.app.online.look_up = |_| {
        ASKED.fetch_add(1, Ordering::SeqCst);
        Ok(None)
    };
    let file = s.path().join("tui-barcodes.json");
    s.press(KeyCode::Char('o'));
    assert!(s.screen().contains("Always look up barcodes online"));
    assert!(!file.exists(), "off by default");
    s.size = (80, 40);
    // The first click selects a row in Options.
    s.click_on("Always look up barcodes online");
    s.click_on("Always look up barcodes online");
    assert!(s.app.online.always && Client::Terminal.always(&s.path()));
    s.press(KeyCode::Esc);
    assert_eq!(s.other.all_settings()?, s.app.db.all_settings()?);
    let settings = format!("{:?}", s.other.all_settings()?);
    assert!(!settings.contains("online"), "not in the diary: {settings}");

    // The first eight digits of this code are a barcode too.
    s.press(KeyCode::Char('/'));
    s.text(COLA);
    s.app.force_flush_pending_search();
    s.app.tick();
    assert_eq!(ASKED.load(Ordering::SeqCst), 0, "still typing");
    assert!(s.screen().contains("Looking up…"));
    s.wait_out_typing();
    for _ in 0..3 {
        s.answered();
    }
    assert_eq!(ASKED.load(Ordering::SeqCst), 1);
    let screen = s.screen();
    assert!(screen.contains("This one's new."), "{screen}");

    // A scanner's Enter needs no pause. Ordinary words are never sent.
    s.press(KeyCode::Esc);
    s.press(KeyCode::Char('/'));
    s.text("055000001311");
    s.press(KeyCode::Enter);
    s.answered();
    assert_eq!(ASKED.load(Ordering::SeqCst), 2);
    s.press(KeyCode::Esc);
    for text in ["oats", "067000104023", "0670001"] {
        s.search(text);
        s.answered();
        assert!(!s.screen().contains("Look"), "{text}");
        s.press(KeyCode::Esc);
    }
    assert_eq!(ASKED.load(Ordering::SeqCst), 2);

    // Another window turned it off.
    Client::Terminal.set_always(&s.path(), false)?;
    s.search(COLA);
    s.answered();
    assert!(s.screen().contains("▸ Always look up online"));
    assert_eq!(ASKED.load(Ordering::SeqCst), 2);
    Ok(())
}

#[test]
fn a_failed_lookup_can_be_tried_again_and_a_name_starts_the_form() -> Result<()> {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    let mut s = shared()?;
    s.switch_on();
    s.app.online.look_up = |_| match ASKED.fetch_add(1, Ordering::SeqCst) {
        0 => anyhow::bail!("offline"),
        _ => Ok(Some(product("Cherry cola", Unit::G, Some(30.0), &[]))),
    };
    s.search(COLA);
    for _ in 0..3 {
        s.answered();
    }
    assert_eq!(ASKED.load(Ordering::SeqCst), 1, "no retries by itself");
    s.size = (60, 16);
    assert!(s.screen().contains("No connection."), "{}", s.screen());
    s.click_on("Try again");
    s.press(KeyCode::Enter);
    s.answered();
    let screen = s.screen();
    assert!(!screen.contains("Try again"), "{screen}");
    s.click_on("+ Add nutrition...");
    if s.app.input_mode == InputMode::Search {
        s.press(KeyCode::Enter);
    }
    assert_eq!(s.app.input_mode, InputMode::CreateFood);
    assert_eq!(s.app.create_food_barcode.as_deref(), Some(COLA));
    let mut filled = <[String; 10]>::default();
    filled[0] = "Cherry cola (Coca-Cola)".into();
    assert_eq!(s.app.create_food_values, filled, "nothing is made up");
    assert!(s.screen().contains("Serving weight *"));

    // Cancelling the form and typing a food by hand starts empty.
    while s.app.input_mode != InputMode::Normal {
        s.press(KeyCode::Esc);
    }
    s.app.open_food_form(CreateFoodMethod::Manual);
    assert_eq!(s.app.create_food_values, <[String; 10]>::default());
    Ok(())
}

#[test]
fn both_readings_of_eight_digits_are_looked_up() -> Result<()> {
    let mut s = shared()?;
    s.app.online.look_up = |code| match code {
        "00012345000058" => Ok(None),
        "00000001234558" => Ok(Some(product("Gum", Unit::G, None, &[(1008, 0.0)]))),
        _ => panic!("{code}"),
    };
    s.search("01234558");
    s.just_once();
    s.answered();
    // Save the reading that Open Food Facts knows.
    let code = s.app.create_food_barcode.as_deref();
    assert_eq!(code, Some("00000001234558"));
    assert_eq!(s.app.create_food_values[2..4], ["100", "0"]);
    Ok(())
}

#[test]
fn an_answer_never_lands_on_another_search() -> Result<()> {
    let mut s = shared()?;
    s.app.online.look_up = |_| Ok(Some(cola()));
    for leave in [KeyCode::Backspace, KeyCode::Esc] {
        s.search(COLA);
        s.just_once();
        assert!(matches!(s.app.online_answer(), Some(Answer::Looking(_))));
        s.press(leave);
        std::thread::sleep(std::time::Duration::from_millis(50));
        s.app.force_flush_pending_search();
        s.answered();
        assert_ne!(s.app.input_mode, InputMode::CreateFood);
        assert!(s.app.create_food_online.is_none());
        s.press(KeyCode::Esc);
    }
    Ok(())
}

#[test]
fn the_mouse_finds_every_row_at_every_width() -> Result<()> {
    let mut s = shared()?;
    s.app.online.look_up = |_| Ok(None);
    for size in [(60, 16), (80, 24), (200, 60)] {
        s.size = size;
        s.search(COLA);
        s.answered();
        let rows = [
            ("Always look up online", 0),
            ("Just this once", 1),
            ("+ Add from the label...", 2),
        ];
        for (text, index) in rows {
            let (x, y) = s.find(text);
            let layout =
                ui::search_layout(&s.app, ratatui::layout::Rect::new(0, 0, size.0, size.1));
            assert_eq!(layout.index_at(x, y, 0), Some(index), "{text} {size:?}");
        }
        for note in ["Look up packages online?", "Sends only the barcode"] {
            let (x, y) = s.find(note);
            s.click(x, y);
            assert!(s.app.online_answer().is_none(), "a note is not a button");
        }
        s.click_on("Just this once");
        s.answered();
        assert!(matches!(s.app.online_answer(), Some(Answer::Missing)));
        s.click_on("+ Add from the label...");
        assert_eq!(s.app.input_mode, InputMode::CreateFood);
        assert!(s.screen().contains(&format!("Create food · {COLA}")));
        while s.app.input_mode != InputMode::Normal {
            s.press(KeyCode::Esc);
        }
    }
    Ok(())
}
