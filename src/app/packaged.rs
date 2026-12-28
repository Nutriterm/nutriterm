//! Packaged foods in the search box: from the downloaded library, which is
//! read off the UI thread, and from Open Food Facts once Search online is
//! chosen. Either is saved with the diary when it is logged.
use super::{App, InputMode};
use crate::barcode::normalize_typed;
use crate::barcode_library::{Found, Library};
use crate::food::FoodPortion;
use crate::food_facts::{self, Limited};
use crate::packaged::{self, Packaged};
use crate::search::SearchResult;
use anyhow::Result;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const SHOWN: usize = 20;
/// Most answers are ready by then, and show in the same frame as the others.
const SAME_FRAME: Duration = Duration::from_millis(8);
const AGAIN: Duration = Duration::from_secs(1);
/// For an Enter that came before the answer. A first look reads the whole file.
const BARCODE: Duration = Duration::from_secs(2);
const WORDS: Duration = Duration::from_millis(300);

type Search = fn(&str) -> Result<Vec<Packaged>>;
/// The thread that reads the library: texts go in, and answers come back.
type Reader = (Sender<String>, Receiver<(String, Found)>);

pub(crate) enum Answer {
    Looking(JoinHandle<Result<Vec<Packaged>>>),
    /// Empty when nothing there matches.
    Found(Vec<Packaged>),
    Limited,
    Failed,
}

pub(crate) struct State {
    running: Option<Reader>,
    /// The text on the screen that the library was asked about.
    pub(super) asked: Option<String>,
    waiting: bool,
    /// The library's names are being indexed since then.
    preparing: Option<Instant>,
    pub(super) search: Search,
    /// Each search is sent once while the search box is open.
    pub(super) answers: HashMap<String, Answer>,
    shown: bool,
}

impl Default for State {
    fn default() -> Self {
        let search: Search = if cfg!(test) {
            |_| panic!("unexpected online search")
        } else {
            food_facts::search
        };
        Self {
            running: None,
            asked: None,
            waiting: false,
            preparing: None,
            search,
            answers: HashMap::new(),
            shown: false,
        }
    }
}

impl State {
    #[cfg(test)]
    pub(super) fn open(&mut self, library: Library) {
        self.running = Some(start(library));
    }

    /// Another text's foods are on the screen, or none.
    pub(super) fn reset(&mut self) {
        (self.asked, self.preparing) = (None, None);
        (self.waiting, self.shown) = (false, false);
    }
}

/// The thread ends when the app drops its side.
fn start(library: Library) -> Reader {
    let (ask, questions) = channel::<String>();
    let (answer, answers) = channel();
    thread::spawn(move || {
        let region = packaged::local_region();
        while let Ok(mut text) = questions.recv() {
            // Only the latest text is still in the search box.
            while let Ok(newer) = questions.try_recv() {
                text = newer;
            }
            let found = look(&library, &text, region.as_deref()).unwrap_or_default();
            if answer.send((text, found)).is_err() {
                return;
            }
        }
    });
    (ask, answers)
}

fn look(library: &Library, text: &str, region: Option<&str>) -> Result<Found> {
    if normalize_typed(text).is_none() {
        return library.search(text, region);
    }
    Ok(Found {
        foods: library.find_typed(text)?,
        ..Found::default()
    })
}

fn row(item: Packaged) -> SearchResult {
    SearchResult {
        food_id: 0,
        description: item.food.title(),
        score: 0,
        brand: None,
        packaged: Some(Box::new(item)),
    }
}

impl App {
    /// The words that Search online would send.
    fn online_words(&self) -> Option<String> {
        food_facts::searchable(&self.input_buffer)
    }

    fn words_answer(&self) -> Option<&Answer> {
        self.packaged.answers.get(&self.online_words()?)
    }

    pub(crate) fn words_row(&self) -> Option<&'static str> {
        self.online_words()?;
        match self.words_answer() {
            None => Some("Search online"),
            Some(Answer::Looking(_)) => Some("Searching online…"),
            Some(Answer::Limited | Answer::Failed) => Some("Try again"),
            Some(Answer::Found(_)) => None,
        }
    }

    /// What goes with that row, or takes its place. A narrow window splits it.
    pub(crate) fn words_note(&self) -> Option<[&'static str; 2]> {
        self.online_words()?;
        match self.words_answer() {
            None => Some(["Sends only these words to Open Food Facts.", ""]),
            Some(Answer::Limited) => {
                Some(["Open Food Facts limits requests.", "Try again in a minute."])
            }
            Some(Answer::Failed) => {
                Some(["Couldn't reach Open Food Facts.", "Check your connection."])
            }
            Some(Answer::Found(foods)) if foods.is_empty() => {
                Some(["Open Food Facts has no match", "with nutrition facts."])
            }
            Some(_) => None,
        }
    }

    pub(super) fn packaged_busy(&self) -> bool {
        self.packaged.waiting || matches!(self.words_answer(), Some(Answer::Looking(_)))
    }

    /// The library may still have the barcode.
    pub(super) fn library_asked(&self) -> bool {
        self.packaged.asked.is_some() && !self.packaged.waiting
    }

    /// Where the highlighted food comes from, or what the search waits for.
    pub(crate) fn search_origin(&self) -> Option<&'static str> {
        let chosen = self.search_results.get(self.search_cursor);
        if self.packaged.preparing.is_some() {
            Some("Preparing packaged foods…")
        } else {
            chosen?.packaged.as_ref().map(|_| "Open Food Facts · ODbL")
        }
    }

    /// Only for the row that says so. Nothing else sends what was typed.
    pub(super) fn search_online(&mut self) {
        let Some(words) = self.online_words() else {
            return;
        };
        if matches!(
            self.packaged.answers.get(&words),
            Some(Answer::Looking(_) | Answer::Found(_))
        ) {
            return;
        }
        let (search, sent) = (self.packaged.search, words.clone());
        let answer = thread::Builder::new()
            .spawn(move || search(&sent))
            .map_or(Answer::Failed, Answer::Looking);
        self.packaged.answers.insert(words, answer);
    }

    /// Ask the library about the foods on the screen, and add what it and the
    /// online search found.
    pub(super) fn poll_packaged(&mut self) {
        if self.input_mode != InputMode::Search
            || self.pending_search_at.is_some()
            || self.input_buffer.len() < 2
            || self.last_searched_input != self.input_buffer
        {
            return;
        }
        self.ask_library(Duration::ZERO);
        let Some(words) = self.online_words() else {
            return;
        };
        let answers = &mut self.packaged.answers;
        if matches!(answers.get(&words), Some(Answer::Looking(asked)) if asked.is_finished()) {
            let Some(Answer::Looking(asked)) = answers.remove(&words) else {
                return;
            };
            let answer = match asked.join() {
                Ok(Ok(foods)) => Answer::Found(foods),
                Ok(Err(error)) if error.is::<Limited>() => Answer::Limited,
                _ => Answer::Failed,
            };
            answers.insert(words.clone(), answer);
            // The online row may be gone.
            self.search_cursor = self.search_cursor.min(self.last_search_row());
        }
        let answers = &self.packaged.answers;
        if let (false, Some(Answer::Found(foods))) = (self.packaged.shown, answers.get(&words)) {
            let foods = foods.clone();
            self.packaged.shown = true;
            self.place(foods, true);
        }
    }

    /// Before Enter acts on foods that nobody has seen yet.
    pub(super) fn wait_for_library(&mut self, unseen: bool) {
        if self.input_buffer.len() < 2 {
            return;
        }
        if self.barcode_miss() {
            self.ask_library(BARCODE);
        } else if unseen {
            self.ask_library(WORDS);
        }
    }

    fn ask_library(&mut self, mut patience: Duration) {
        let text = self.input_buffer.trim();
        let again = self
            .packaged
            .preparing
            .is_some_and(|at| at.elapsed() >= AGAIN);
        if self.packaged.asked.is_none() || again && !self.packaged.waiting {
            self.packaged.asked = Some(text.to_owned());
            // The diary's own label comes before the library's.
            let labelled = !self.search_results.is_empty() && normalize_typed(text).is_some();
            if self.packaged.running.is_none() {
                self.packaged.running = Library::beside(&self.db, false).map(start);
            }
            let Some((ask, _)) = self.packaged.running.as_ref().filter(|_| !labelled) else {
                return;
            };
            self.packaged.waiting = ask.send(text.to_owned()).is_ok();
            patience = patience.max(SAME_FRAME);
        }
        if !self.packaged.waiting {
            return;
        }
        let Some((_, answers)) = &self.packaged.running else {
            return;
        };
        let until = Instant::now() + patience;
        while let Ok((text, found)) =
            answers.recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            if self.packaged.asked.as_deref() != Some(&text) {
                continue;
            }
            self.packaged.waiting = false;
            self.packaged.preparing = found.preparing.then(Instant::now);
            let mut foods = found.foods;
            let codes: Vec<&str> = foods.iter().map(|item| item.gtin.as_str()).collect();
            let held = self.db.held_barcodes(&codes).unwrap_or_default();
            foods.retain(|item| !held.contains(&item.gtin));
            foods.truncate(SHOWN);
            self.place(foods, false);
            return;
        }
    }

    /// Put packaged foods among the others. What the user asked for goes first.
    /// The highlight stays on its food, unless it was still on the first row.
    fn place(&mut self, foods: Vec<Packaged>, online: bool) {
        if foods.is_empty() {
            return;
        }
        let chosen = self.search_cursor;
        let past = chosen.checked_sub(self.search_results.len());
        let empty = self.search_results.is_empty();
        let identity = |row: &SearchResult| {
            let gtin = row.packaged.as_ref().map(|item| item.gtin.clone());
            (row.food_id, gtin)
        };
        let kept = self.search_results.get(chosen).map(identity);
        let (before, own): (Vec<_>, Vec<_>) = std::mem::take(&mut self.search_results)
            .into_iter()
            .partition(|row| row.packaged.is_some());
        let foods: Vec<_> = foods.into_iter().map(row).collect();
        let (first, mut library) = if online {
            (foods, before)
        } else {
            (before, foods)
        };
        let codes: Vec<_> = first.iter().map(identity).collect();
        library.retain(|row| !codes.contains(&identity(row)));
        let names = own
            .iter()
            .map(|row| (row.food_id, row.description.as_str()));
        let lead = packaged::lead(self.input_buffer.trim(), names);
        let mut own = own.into_iter();
        let rows = first
            .into_iter()
            .chain(own.by_ref().take(lead).collect::<Vec<_>>())
            .chain(library)
            .chain(own);
        self.search_results = rows.collect();
        self.search_cursor = match (past, kept) {
            (Some(_), _) if empty || online => 0,
            (Some(past), _) => self.search_results.len() + past,
            (None, Some(kept)) if chosen > 0 && !online => {
                let rows = &mut self.search_results.iter();
                rows.position(|row| identity(row) == kept).unwrap_or(0)
            }
            _ => 0,
        };
        self.search_typed_at = Some(Instant::now());
        self.load_search_portions();
    }
}

/// The label's own serving, for a food that isn't saved yet.
pub(super) fn portion(item: &Packaged) -> FoodPortion {
    let (name, grams) = item.portion();
    FoodPortion {
        id: 0,
        food_id: 0,
        amount: 1.0,
        unit: name.clone(),
        gram_weight: grams,
        description: Some(name),
    }
}
