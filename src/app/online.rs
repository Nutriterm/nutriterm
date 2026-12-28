//! Open Food Facts for a barcode that nothing here matches. It is asked off
//! the UI thread, only after someone chose to or with the switch in Options.
use super::{App, CreateFoodMethod, InputMode};
use crate::barcode::{normalize_typed, typed_codes};
use crate::db::MAX_FOOD_CHARS;
use crate::food_facts::{self, Client, Limited, Product, Unit};
use crate::nutrition::{CARBOHYDRATE, ENERGY_KCAL, FIBER, PROTEIN, SODIUM, SUGAR, TOTAL_FAT};
use anyhow::Result;
use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Eight of the digits still being typed can be a barcode too.
const TYPED: Duration = Duration::from_millis(700);
const LOOKING: &str = "Looking up…";
const UNSAVED: &str = "Couldn't save this setting. Try again in Options.";

/// In the order of the create form's fields.
const NUTRIENTS: [i64; 7] = [
    ENERGY_KCAL,
    PROTEIN,
    CARBOHYDRATE,
    TOTAL_FAT,
    FIBER,
    SUGAR,
    SODIUM,
];

pub(super) type LookUp = fn(&str) -> Result<Option<Product>>;
type Reply = Result<Option<(String, Product)>>;

pub(crate) enum Answer {
    Looking(JoinHandle<Reply>),
    Missing,
    /// A name without nutrition facts.
    Unlabelled(String, Product),
    Limited,
    Failed,
}

/// What follows the foods in the search box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// Turn the switch on and look this barcode up.
    Always,
    Once,
    /// Says what the search waits for. It does nothing.
    Looking,
    Words,
    Create,
}

pub(crate) struct State {
    // Keep the switch out of the diary, its backups and sync transfers.
    pub(super) dir: Option<PathBuf>,
    pub always: bool,
    pub(super) look_up: LookUp,
    /// The search text that was asked about, and what came of it.
    pub(super) asked: Option<(String, Answer)>,
    /// The switch couldn't be turned on.
    unsaved: bool,
}

impl Default for State {
    fn default() -> Self {
        let mut state = Self {
            dir: dirs::data_local_dir().map(|dir| dir.join("nutriterm")),
            always: false,
            look_up: food_facts::look_up,
            asked: None,
            unsaved: false,
        };
        if cfg!(test) {
            state.dir = None;
            state.look_up = |_| panic!("unexpected online lookup");
        }
        state.read();
        state
    }
}

impl State {
    /// Another window may have changed the switch.
    pub(super) fn read(&mut self) {
        self.always = self
            .dir
            .as_ref()
            .is_some_and(|dir| Client::Terminal.always(dir));
    }

    fn set(&mut self, always: bool) -> Result<()> {
        let dir = self.dir.as_ref();
        let dir = dir.ok_or_else(|| anyhow::anyhow!("no folder for this setting"))?;
        Client::Terminal.set_always(dir, always)?;
        self.always = always;
        Ok(())
    }
}

/// Ask about each reading of the digits until one has a label.
fn ask(look_up: LookUp, codes: (String, Option<String>)) -> Reply {
    let mut unlabelled = None;
    for code in [Some(codes.0), codes.1].into_iter().flatten() {
        match look_up(&code) {
            Ok(Some(food)) if !food.nutrients.is_empty() => return Ok(Some((code, food))),
            Ok(food) => unlabelled = unlabelled.or(food.map(|food| (code, food))),
            Err(error) if unlabelled.is_none() => return Err(error),
            Err(_) => {}
        }
    }
    Ok(unlabelled)
}

/// What the form's fields show. Rounded, but a trace doesn't become zero.
fn amount(value: f64) -> String {
    let decimals = if value < 0.01 { 6 } else { 2 };
    let shown = format!("{value:.decimals$}");
    let shown = shown.trim_end_matches('0').trim_end_matches('.');
    shown.to_owned()
}

impl App {
    /// A complete barcode that no saved label or catalog matches.
    pub(crate) fn barcode_miss(&self) -> bool {
        self.search_results.is_empty()
            && self.pending_search_at.is_none()
            && normalize_typed(&self.input_buffer).is_some()
    }

    /// What Open Food Facts said about the barcode in the search box.
    pub(crate) fn online_answer(&self) -> Option<&Answer> {
        let (text, answer) = self.online.asked.as_ref()?;
        (self.barcode_miss() && *text == self.input_buffer).then_some(answer)
    }

    /// The rows below the foods, in order.
    pub(crate) fn search_rows(&self) -> Vec<(Row, &'static str)> {
        if !self.barcode_miss() {
            let words = self.words_row().map(|label| (Row::Words, label));
            let create = (Row::Create, "+ Create custom food...");
            return words.into_iter().chain([create]).collect();
        }
        let add = (Row::Create, "+ Add from the label...");
        match self.online_answer() {
            None if !self.library_asked() => vec![(Row::Looking, LOOKING)],
            None if !self.online.always => vec![
                (Row::Always, "Always look up online"),
                (Row::Once, "Just this once"),
                add,
            ],
            None | Some(Answer::Looking(_)) => vec![(Row::Looking, LOOKING), add],
            Some(Answer::Limited | Answer::Failed) => vec![(Row::Once, "Try again"), add],
            Some(Answer::Missing) => vec![add],
            Some(Answer::Unlabelled(..)) => vec![(Row::Create, "+ Add nutrition...")],
        }
    }

    /// The row under the cursor, unless that is a food.
    pub(super) fn chosen_row(&self) -> Option<Row> {
        let below = self.search_cursor.checked_sub(self.search_results.len())?;
        self.search_rows().get(below).map(|(row, _)| *row)
    }

    pub(super) fn online_busy(&self) -> bool {
        matches!(self.online_answer(), Some(Answer::Looking(_)))
    }

    pub(super) fn look_up_online(&mut self) {
        if self.online_busy() || !self.barcode_miss() {
            return;
        }
        let Some(codes) = typed_codes(&self.input_buffer) else {
            return;
        };
        let look_up = self.online.look_up;
        let answer = thread::Builder::new()
            .spawn(move || ask(look_up, codes))
            .map_or(Answer::Failed, Answer::Looking);
        self.online.asked = Some((self.input_buffer.clone(), answer));
        // Fewer rows are left. Don't move the cursor onto another one.
        self.search_cursor = 0;
    }

    /// The label is wanted now, also when the switch can't be saved.
    pub(super) fn always_look_up_online(&mut self) {
        self.online.unsaved = self.online.set(true).is_err();
        if self.online.unsaved {
            self.set_status(UNSAVED);
        }
        self.look_up_online();
    }

    /// Start what the switch allows and take in an answer. An answer to a
    /// search that is no longer on the screen is dropped.
    pub(super) fn poll_online(&mut self) {
        if self.input_mode != InputMode::Search {
            return;
        }
        let settled = || self.search_typed_at.is_none_or(|at| at.elapsed() >= TYPED);
        if self.online.always
            && self.barcode_miss()
            && self.online_answer().is_none()
            && self.library_asked()
            && settled()
        {
            self.look_up_online();
        }
        if !matches!(self.online_answer(), Some(Answer::Looking(asked)) if asked.is_finished()) {
            return;
        }
        let Some((text, Answer::Looking(asked))) = self.online.asked.take() else {
            return;
        };
        let unsaved = std::mem::take(&mut self.online.unsaved);
        let answer = match asked.join() {
            Ok(Ok(Some((code, food)))) if !food.nutrients.is_empty() => {
                self.open_create_food(Some((code, food)));
                self.open_food_form(CreateFoodMethod::Manual);
                if unsaved {
                    self.set_status(UNSAVED);
                }
                return;
            }
            Ok(Ok(Some((code, food)))) => Answer::Unlabelled(code, food),
            Ok(Ok(None)) => Answer::Missing,
            Ok(Err(error)) if error.is::<Limited>() => Answer::Limited,
            _ => Answer::Failed,
        };
        if !matches!(answer, Answer::Limited | Answer::Failed) {
            // Create is the only row left.
            self.search_cursor = 0;
        }
        self.online.asked = Some((text, answer));
    }

    /// The name found online, when Create is chosen below it.
    pub(super) fn unlabelled(&self) -> Option<(String, Product)> {
        match self.online_answer()? {
            Answer::Unlabelled(code, food) => Some((code.clone(), food.clone())),
            _ => None,
        }
    }

    /// Fill in the create form. Its nutrients are for one serving.
    pub(super) fn fill_from_online(&mut self) {
        let Some(food) = &self.create_food_online else {
            return;
        };
        // As in the Open Food Facts import. This form has no brand field.
        let name = food.title();
        self.create_food_values[0] = name.chars().take(MAX_FOOD_CHARS).collect();
        if food.nutrients.is_empty() {
            return;
        }
        let serving = food.serving.unwrap_or(100.0);
        self.create_food_values[2] = amount(serving);
        for (id, value) in NUTRIENTS.iter().zip(&mut self.create_food_values[3..]) {
            if let Some(per_100) = food.nutrients.get(id) {
                *value = amount(per_100 * serving / 100.0);
            }
        }
    }

    /// This form holds a drink, so its serving is in ml.
    pub(crate) fn create_food_in_ml(&self) -> bool {
        self.create_food_online
            .as_ref()
            .is_some_and(|food| food.per == Unit::Ml)
    }

    pub(super) fn toggle_online(&mut self) {
        let always = !self.online.always;
        let saved = self.online.set(always);
        self.check_write(saved);
    }
}
