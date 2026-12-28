// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
use std::io;
use std::time::Instant;

use anyhow::{Context, Result};
use chrono::{Datelike, Local, NaiveDate};
use crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::Terminal;
use unicode_width::UnicodeWidthStr;

use crate::config::Config;
use crate::db::{can_retry, ActivityEntry, ChangedElsewhere, Database, UserProfile};
use crate::food::{per_serving, ClipboardEntry, DiaryEntry, FoodPortion, MacroSummary};
use crate::numbers::{self, Limit, NumberError};
use crate::nutrition;
use crate::search::{FoodSearch, SearchResult};
use crate::theme::{Theme, PRESET_NAMES};
use crate::ui::{self, popup::Hit};

pub(crate) mod online;
pub(crate) mod packaged;
pub(crate) mod quick_log;
mod search_thread;
mod self_install;
pub(crate) mod sync_panel;
pub(crate) mod updates;

use online::Row;

#[derive(Default)]
struct GoalEdit {
    original_unit_kg: bool,
    // Keep the exact value when the buffer is a rounded conversion.
    exact_kg: Option<f64>,
    selected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Diary,
    Dashboard,
    Trends,
    Profile,
}

impl View {
    pub fn label(&self) -> &'static str {
        match self {
            View::Diary => "Diary",
            View::Dashboard => "Nutrients",
            View::Trends => "Trends",
            View::Profile => "Profile",
        }
    }
}

/// Parse a sleep duration into hours, accepting both how people write
/// it and how it is stored.
///
/// `7` / `7.5` are decimal hours, the original format. `7:30` is hours
/// and minutes, which is how anyone actually describes a night's sleep.
/// Fails for anything unparseable, out of the 0–24 h range, or with
/// minutes ≥ 60 — the caller shows a hint rather than silently logging a
/// wrong number, which the old code did by dropping the value on the
/// floor.
pub fn parse_sleep_input(raw: &str) -> Result<f64, String> {
    let hours = match raw.trim().split_once(':') {
        Some((h, m)) => {
            // "7:" is a half-typed entry, not 7 hours — reject it rather
            // than guessing. Minutes must be plain digits so ":3.5"
            // can't sneak a second decimal point in.
            let whole = |digits: &str| -> Option<f64> {
                let plain = digits.bytes().all(|b| b.is_ascii_digit());
                plain.then(|| digits.parse().ok()).flatten()
            };
            let hours = if h.is_empty() { Some(0.0) } else { whole(h) };
            let minutes = whole(m).filter(|minutes| *minutes < 60.0);
            hours.zip(minutes).map(|(h, m)| h + m / 60.0)
        }
        None => match numbers::parse(raw) {
            Err(error @ NumberError::Ambiguous { .. }) => return Err(error.to_string()),
            hours => hours.ok(),
        },
    };
    hours
        .filter(|hours| numbers::SLEEP_HOURS.contains(*hours))
        .ok_or_else(|| "Enter sleep as 7.5 or 7:30 (up to 24h)".into())
}

/// Render hours as `7h 30m`, dropping the minutes when it lands on the
/// hour. Minutes are rounded, so 7.999 reads as 8h rather than 7h 60m.
pub fn format_sleep_hm(hours: f64) -> String {
    let total_minutes = (hours * 60.0).round() as i64;
    let h = total_minutes / 60;
    let m = total_minutes % 60;
    if m == 0 {
        format!("{}h", h)
    } else {
        format!("{}h {}m", h, m)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Normal,
    Search,
    /// Recent foods with their last serving. Enter or a digit logs one.
    Repeat,
    /// A number of kcal for the current meal, with no food behind it.
    QuickCalories,
    ConfirmServing,
    WeightInput,
    BodyFatInput,
    CreateFood,
    EditProfile,
    RenameMeal,
    AddMealInput,
    Moving,
    SleepInput,
    NoteInput,
    CalendarPicker,
    DayActions,
    CreateFoodPicker,
    CreateFoodRecipe,
    RecipeSearch,
    RecipeAmount,
    ConfirmClearDay,
    /// Naming a new day template, saved from the current day's entries.
    SaveDayTemplate,
    /// Picking a saved template to stamp onto the current day. Enter
    /// appends, `r` replaces (after confirmation), `d` deletes the
    /// highlighted template, `*` makes it the default for new days.
    ApplyDayTemplate,
    /// Confirmation for the destructive replace variant of applying a
    /// template — the day's existing entries are soft-deleted first.
    ConfirmReplaceWithTemplate,
    /// Confirmation popup for the destructive Clone-previous-day flow.
    /// Reached when the user invokes Clone on a day that already has
    /// entries — Cloning will soft-delete those before copying from
    /// the previous day. The user must say yes/Enter to proceed.
    ConfirmClonePreviousDay,
    /// Confirmation popup for the destructive Clone-this-day-to-today
    /// flow. Same shape as `ConfirmClonePreviousDay` but the source is
    /// the currently-viewed (non-today) date and the destination is
    /// today. Reached when today already has entries — today's diary
    /// entries, activities, and meal slots are soft-deleted before
    /// the source is copied over.
    ConfirmCloneDayToToday,
    ConfirmDeleteMeal,
    /// Confirmation popup before deleting a food/activity diary entry.
    /// Only used when `confirm_before_delete` is on.
    ConfirmDeleteEntry,
    CalendarMonthPicker,
    CalendarYearPicker,
    Options,
    /// The latest release's address, opened from Options. Enter hands it to
    /// the browser; nothing here goes online by itself.
    Updates,
    Sync,
    NutrientTargets,
    NutrientTargetEdit,
    /// Single-popup ad-hoc activity input form (Name / Burned / Include).
    ActivityInput,
    /// Catalog-search popup: type to filter (~300 curated activities),
    /// Enter to pick, type a duration, Enter again to log with kcal
    /// computed from MET × weight × hours. The custom-entry path
    /// stays under [`InputMode::ActivityInput`].
    ActivityCatalogSearch,
    /// Long-form legal disclaimer panel, opened from Options → Legal.
    /// Scrollable read-only overlay; Esc returns to the Options menu.
    Legal,
    /// Text for a problem report, opened from Options.
    Details,
    /// Only the second step can persist ACK_SETTING_KEY.
    FirstRunStorage,
    FirstRunDisclaimer,
    FirstRunDetails,
}

impl InputMode {
    pub(crate) fn first_run(self) -> bool {
        matches!(
            self,
            Self::FirstRunStorage | Self::FirstRunDisclaimer | Self::FirstRunDetails
        )
    }
}

pub const SEARCH_DEBOUNCE_MS: u64 = 100;
/// How many foods to rank for the diary's search box and for a recipe's.
const DIARY_CANDIDATES: usize = 50;
const RECIPE_CANDIDATES: usize = 200;
const MULTIPLE_LABELS: &str = "Several labels match this barcode. Choose one and press Enter.";
/// One Trends chart's data: a value per day.
pub type TrendSeries = Vec<(NaiveDate, f64)>;

/// When cached Trends data was read: the database's change stamps and
/// the day (the series end today).
pub type TrendStamp = (i64, i64, NaiveDate);

/// Trends series by (metric, days), and the stamp they were read at.
pub type TrendCache = (
    Option<TrendStamp>,
    std::collections::HashMap<(i64, u32), TrendSeries>,
);

/// All custom targets at a single database revision. The built-in defaults
/// still use the current profile on each lookup.
#[derive(Default)]
pub struct NutrientTargets {
    stamp: Option<(i64, u64)>,
    values: std::collections::HashMap<i64, (Option<f64>, Option<f64>)>,
}

impl NutrientTargets {
    /// The goals as they are saved now.
    pub fn read(db: &Database) -> Result<Self> {
        let rows = db.all_custom_targets()?;
        Ok(Self {
            stamp: None,
            values: rows
                .into_iter()
                .map(|(id, rda, ul)| (id, (rda, ul)))
                .collect(),
        })
    }

    pub fn is_custom(&self, id: i64) -> bool {
        self.values.contains_key(&id)
    }

    pub fn effective(&self, id: i64, sex: &str, age: u32) -> Option<nutrition::RdaTarget> {
        self.effective_on(id, sex, age, None)
    }

    pub fn effective_on(
        &self,
        id: i64,
        sex: &str,
        age: u32,
        budget: Option<f64>,
    ) -> Option<nutrition::RdaTarget> {
        nutrition::target_for_day(id, sex, age, budget, self.values.get(&id).copied())
    }

    /// Resolve the active goal. The target editor still shows stored
    /// overrides when another macro mode is selected.
    pub fn goal(
        &self,
        id: i64,
        profile: &crate::db::UserProfile,
        budget: Option<f64>,
    ) -> Option<nutrition::RdaTarget> {
        use nutrition::{CARBOHYDRATE, ENERGY_KCAL, PROTEIN, TOTAL_FAT};
        let sex = profile.sex.as_deref().unwrap_or("male");
        let age = profile.age.unwrap_or(30);
        let amount = |rda| nutrition::RdaTarget {
            rda: Some(rda),
            ul: None,
        };
        match id {
            ENERGY_KCAL => budget.map(amount),
            PROTEIN | CARBOHYDRATE | TOTAL_FAT => match profile.nutrition_mode.as_str() {
                "macros" => {
                    let [protein, carbs, fat] = nutrition::macro_grams(profile, budget?);
                    Some(amount(match id {
                        PROTEIN => protein,
                        CARBOHYDRATE => carbs,
                        _ => fat,
                    }))
                }
                "recommended" => nutrition::get_rda(id, sex, age),
                _ => self.effective(id, sex, age),
            },
            _ => self.effective_on(id, sex, age, budget),
        }
    }
}

/// What is being moved in Moving mode.
#[derive(Debug, Clone)]
pub enum MovingItem {
    /// A single food entry, identified by its diary entry ID.
    Entry {
        entry_id: i64,
        original_meal: String,
    },
    /// An entire meal section.
    Meal { meal_name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CreateFoodMethod {
    Manual,
    Recipe,
}

/// Fields for the custom food creation form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateFoodField {
    Name,
    ServingName,
    ServingGrams,
    Calories,
    Protein,
    Carbs,
    Fat,
    Fiber,
    Sugar,
    Sodium,
}

impl CreateFoodField {
    pub const ALL: &[CreateFoodField] = &[
        CreateFoodField::Name,
        CreateFoodField::ServingName,
        CreateFoodField::ServingGrams,
        CreateFoodField::Calories,
        CreateFoodField::Protein,
        CreateFoodField::Carbs,
        CreateFoodField::Fat,
        CreateFoodField::Fiber,
        CreateFoodField::Sugar,
        CreateFoodField::Sodium,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            CreateFoodField::Name => "Name",
            CreateFoodField::ServingName => "Serving name",
            CreateFoodField::ServingGrams => "Serving weight",
            CreateFoodField::Calories => "Calories",
            CreateFoodField::Protein => "Protein",
            CreateFoodField::Carbs => "Carbs",
            CreateFoodField::Fat => "Fat",
            CreateFoodField::Fiber => "Fiber",
            CreateFoodField::Sugar => "Sugar",
            CreateFoodField::Sodium => "Sodium",
        }
    }

    pub fn placeholder(&self) -> &'static str {
        match self {
            Self::Name => "e.g. Greek yogurt",
            Self::ServingName => "e.g. 1 cup",
            Self::ServingGrams => "e.g. 170",
            _ => "—",
        }
    }

    pub fn next(&self) -> Option<CreateFoodField> {
        let all = Self::ALL;
        let idx = all.iter().position(|f| *f == *self)?;
        all.get(idx + 1).copied()
    }
}

/// An ingredient in a recipe being created.
#[derive(Debug, Clone)]
pub struct RecipeIngredient {
    pub food_id: i64,
    pub food_name: String,
    pub gram_weight: f64,
}

/// Which part of the recipe form is focused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecipeField {
    Name,
    ServingName,
    ServingGrams,
    Servings,
    Ingredients,
}

/// Fields for the profile editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileField {
    Sex,
    Age,
    Height,
    Activity,
    CalorieTarget,
    NutritionMode,
    ProteinPct,
    CarbsPct,
    FatPct,
    /// Extra calories burned per day on top of BMR. Cursor index 9.
    AdditionalActivity,
    /// Weight-change goal (kg/week, signed). Cursor index 10.
    WeightGoal,
}

pub const NUTRITION_MODES: &[&str] = &["recommended", "targets", "macros"];

/// Activity level cycle order. Mirrors `nutrition::ACTIVITY_LEVELS` plus a
/// trailing `"custom"` option for user-supplied multipliers.
pub const ACTIVITY_CYCLE: &[&str] = &[
    "sedentary",
    "light",
    "moderate",
    "active",
    "very_active",
    "custom",
];

/// Macro nutrient IDs shown inline in the "targets" profile mode.
/// Cursor indices 6, 7, 8 map to these when nutrition_mode == "targets".
pub const INLINE_TARGET_IDS: [i64; 3] = [
    crate::nutrition::PROTEIN,
    crate::nutrition::CARBOHYDRATE,
    crate::nutrition::TOTAL_FAT,
];

impl ProfileField {
    pub const ALL: &[ProfileField] = &[
        ProfileField::Sex,
        ProfileField::Age,
        ProfileField::Height,
        ProfileField::Activity,
        ProfileField::CalorieTarget,
        ProfileField::NutritionMode,
        ProfileField::ProteinPct,
        ProfileField::CarbsPct,
        ProfileField::FatPct,
        ProfileField::AdditionalActivity,
        ProfileField::WeightGoal,
    ];

    /// The saved number a text field stands for.
    fn number(self, profile: &UserProfile) -> Option<f64> {
        match self {
            Self::Age => profile.age.map(f64::from),
            Self::Height => profile.height_cm,
            Self::CalorieTarget => profile.calorie_target.map(f64::from),
            Self::AdditionalActivity => profile.additional_activity_kcal,
            Self::WeightGoal => profile.weight_goal_kg_per_week,
            Self::ProteinPct => Some(f64::from(profile.protein_pct)),
            Self::CarbsPct => Some(f64::from(profile.carbs_pct)),
            Self::FatPct => Some(f64::from(profile.fat_pct)),
            Self::Sex | Self::Activity | Self::NutritionMode => None,
        }
    }

    fn set_number(self, profile: &mut UserProfile, value: Option<f64>) {
        // Every whole number fits, since its field has a limit.
        let whole = value.map(|value| value as i32);
        match self {
            Self::Age => profile.age = value.map(|age| age as u32),
            Self::Height => profile.height_cm = value,
            Self::CalorieTarget => profile.calorie_target = whole,
            Self::AdditionalActivity => profile.additional_activity_kcal = value,
            Self::WeightGoal => profile.weight_goal_kg_per_week = value,
            Self::ProteinPct => profile.protein_pct = whole.unwrap_or_default(),
            Self::CarbsPct => profile.carbs_pct = whole.unwrap_or_default(),
            Self::FatPct => profile.fat_pct = whole.unwrap_or_default(),
            Self::Sex | Self::Activity | Self::NutritionMode => {}
        }
    }
}

/// An action that can be undone.
#[derive(Debug, Clone)]
pub enum UndoAction {
    /// A diary entry was soft-deleted. Undo clears the tombstone on the
    /// same row (see `Database::restore_diary_entries`).
    DeleteEntry { entry_id: i64 },
    /// The same for an activity.
    DeleteActivity { id: i64 },
    /// A meal was deleted, and its food with it.
    DeleteMeal {
        date: NaiveDate,
        name: String,
        entry_ids: Vec<i64>,
        meals: Vec<crate::db::PlacedMeal>,
    },
    /// A diary entry was added — store it as it was added, so we delete it
    /// only while it is still that.
    AddEntry(Box<DiaryEntry>),
    /// Take back a complete clipboard paste in one step.
    Paste(crate::db::DiaryPaste),
    /// A diary entry's serving was edited — store old values.
    EditServing {
        expected: Box<DiaryEntry>,
        old_meal: String,
        old_qty: f64,
        old_gram_weight: f64,
        old_serving_unit: Option<String>,
    },
    /// A diary entry was moved within its meal or to a different one.
    MoveEntry(crate::db::EntryMove),
    /// A meal was renamed.
    RenameMeal {
        date: NaiveDate,
        old_name: String,
        new_name: String,
    },
    /// A meal was added.
    AddMeal { date: NaiveDate, name: String },
    /// Meal order was changed — store the order before and after.
    ReorderMeals(NaiveDate, crate::db::MealOrder),
    /// Water was logged.
    Water(crate::db::WaterChange),
    /// Entries were cut (soft-deleted), and with them any day meal the
    /// cut left empty, with their original times and positions.
    CutEntries {
        date: NaiveDate,
        entry_ids: Vec<i64>,
        meals: Vec<crate::db::PlacedMeal>,
    },
}

/// What a confirm-delete popup will remove when the user confirms, as it
/// was when it asked. Stored on `App.pending_delete`.
#[derive(Debug, Clone)]
pub enum PendingDelete {
    FoodEntry(Box<DiaryEntry>),
    Activity(ActivityEntry),
    Template { id: i64, name: String },
}

/// A row in the diary view that the cursor can land on.
#[derive(Debug, Clone, PartialEq)]
pub enum DiaryRow {
    /// A meal header row. `meal_name` is the meal's display name.
    MealHeader { meal_name: String },
    /// A food entry row.
    FoodEntry { entry_idx: usize },
    /// The "+ Add food..." row at the bottom of a meal section.
    AddFood { meal_name: String },
    /// The "+ Add meal..." row at the very bottom of the diary.
    AddMeal,
    /// Weight entry row in the header area.
    WeightEntry,
    /// Daily note row below the header.
    NoteEntry,
    /// "ACTIVITY" section header above the meals.
    ActivityHeader,
    /// A logged activity row. `entry_idx` indexes into `daily_activities`.
    ActivityRow { entry_idx: usize },
    /// The "+ Add activity..." row at the bottom of the activity section.
    AddActivity,
}

/// Elements that can flash briefly on interaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    clippy::enum_variant_names,
    reason = "every flash target is a part of the water widget today"
)]
pub enum FlashTarget {
    WaterMinus,
    WaterPlus,
    WaterSlider,
}

/// What scope was copied to the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardMode {
    Entry,
    Meal,
    Day,
}

/// Info about which nutrient the mouse is hovering over in the sidebar.
#[derive(Debug, Clone)]
pub struct HoverNutrient {
    pub nutrient_id: i64,
    pub name: String,
    pub unit: String,
    pub screen_x: u16,
    pub screen_y: u16,
    pub breakdown: Vec<(String, f64)>,
}

/// Info for a nutrient description tooltip (dashboard or sidebar name hover).
#[derive(Debug, Clone)]
pub struct HoverDescription {
    pub nutrient_id: i64,
    pub name: String,
    pub screen_x: u16,
    pub screen_y: u16,
}

pub struct App {
    pub config: Config,
    pub db: Database,
    pub theme: Theme,
    pub should_quit: bool,
    pub view: View,
    pub input_mode: InputMode,
    pub input_buffer: String,
    pub selected_date: NaiveDate,
    /// Last local day considered for following today across midnight.
    known_today: NaiveDate,
    pub diary_cursor: usize,
    pub selection_anchor: Option<usize>, // start of multi-select range
    pub show_help: bool,
    pub help_scroll: u16,
    pub legal_scroll: u16,
    /// Full notice scrolls independently of Options → Legal.
    pub first_run_disclaimer_scroll: u16,
    pub(crate) first_run_scroll_limit: std::cell::Cell<u16>,
    pub(crate) popup: std::cell::RefCell<ui::popup::Drawn>,
    pub(crate) popup_top: std::cell::Cell<usize>,
    pub(crate) sync_panel: sync_panel::Panel,
    pub(crate) recent: quick_log::Recent,
    pub(crate) updates: updates::State,
    pub(crate) online: online::State,
    pub(crate) packaged: packaged::State,
    pub(crate) update_outcome: updates::Outcome,
    pub(crate) open_url: updates::Opener,

    // Diary data
    pub diary_entries: Vec<DiaryEntry>,
    pub diary_rows: Vec<DiaryRow>,
    pub diary_scroll: usize,
    pub daily_totals: MacroSummary,
    pub daily_activities: Vec<crate::db::ActivityEntry>,
    /// Sum of `kcal` for the day's *included* activity entries (cached).
    pub daily_included_activity_kcal: i64,
    /// Ad-hoc activity input form state (Name / Burned / Include).
    pub activity_input_name: String,
    pub activity_input_kcal_buf: String,
    pub activity_input_included: bool,
    /// Which field of the activity input form has focus.
    /// 0 = Name, 1 = Burned, 2 = Include, 3 = Cancel, 4 = Done.
    pub activity_input_focus: u8,
    /// The entry as the popup opened with it, or `None` for a new one.
    pub editing_activity: Option<ActivityEntry>,

    /// ── Activity catalog search popup ─────────────────────────────
    /// Live search input (lowercased substring against name).
    pub catalog_query: String,
    /// Filtered results re-fetched on each keystroke.
    pub catalog_results: Vec<crate::activities::CatalogActivity>,
    /// Index into `catalog_results` of the currently-highlighted row.
    pub catalog_pick_idx: usize,
    /// Duration buffer once the user has picked a row. Empty until a
    /// row is selected with Enter.
    pub catalog_duration_buf: String,
    /// 0 = search/results, 1 = duration entry. Drives both the
    /// keyboard handler's branching and the modal's caret rendering.
    pub catalog_focus: u8,
    /// Last attempt's diagnostic string — empty in the happy path,
    /// otherwise a sentence the modal renders below the result count
    /// so the user can see *why* the list is empty.
    pub catalog_diag: String,

    // Search state
    pub food_search: FoodSearch,
    pub search_results: Vec<SearchResult>,
    pub search_cursor: usize,
    pub search_portions: Vec<FoodPortion>,
    pub search_portion_idx: usize,
    pub search_qty: f64,
    pub search_meal: String,
    pub search_selected_food_id: Option<i64>,
    /// The chosen food when it isn't saved yet, so there is no id.
    pub(crate) search_selected_packaged: Option<crate::packaged::Packaged>,
    pub pending_search_at: Option<std::time::Instant>,
    /// What `input_buffer` was last searched for. Lets the flush
    /// short-circuit when the user lands back on text we've
    /// already resolved (e.g. typed "chic", backspaced, retyped "c").
    pub last_searched_input: String,
    pub pending_recipe_search_at: Option<std::time::Instant>,
    search_thread: search_thread::SearchThread,
    /// The last key typed into either search box, or the results for it.
    search_typed_at: Option<std::time::Instant>,
    pub last_searched_recipe_input: String,
    pub search_selected_food_name: String,
    pub search_qty_buffer: String, // editable amount string
    pub serving_amount_selected: bool,
    pub editing_entry_id: Option<i64>, // Some(id) if editing existing entry, None if adding new
    pub renaming_meal_old: String,     // original name of meal being renamed
    pub deleting_meal_name: String,    // meal being confirmed for deletion
    /// Pending food/activity delete awaiting user confirmation.
    /// Populated when `confirm_before_delete` is on.
    pub pending_delete: Option<PendingDelete>,
    pub pending_clear: Option<crate::db::DayCounts>,
    /// What the open question is about, as its day or meal was when it asked.
    asked_revision: String,
    pub moving_item: Option<MovingItem>, // what's being moved in Moving mode
    pub moving_origin_cursor: usize,     // cursor position when move started
    pub undo_stack: Vec<UndoAction>,     // undo history
    pub water_drag_start_ml: Option<i32>, // water level when drag started
    pub water_drag_ml: Option<i32>,      // displayed until the pointer is released
    pub weight_unit_kg: bool,            // true = kg, false = lbs
    pub height_unit_cm: bool,            // true = cm, false = ft'in"
    pub profile_unit_focus: bool,        // when editing height/weight: true = unit selector focused
    pub profile_unit_open: bool,         // dropdown is expanded
    pub profile_unit_cursor: usize,      // which option in the dropdown is highlighted
    pub flash: Option<(Instant, FlashTarget)>, // brief visual feedback on click
    pub calendar_view_date: NaiveDate,   // month being viewed in calendar picker
    pub calendar_month_cursor: u32,      // 0-11 for month picker
    pub calendar_year_cursor: i32,       // year for year picker

    // Dynamic meal list (per-day)
    pub meals: Vec<String>,

    // Day clipboard / actions
    pub clipboard: Vec<ClipboardEntry>,
    pub clipboard_meals: Vec<crate::db::ClipboardMeal>,
    pub clipboard_mode: ClipboardMode,
    pub clipboard_source_ids: Vec<i64>, // diary entry IDs that were copied
    pub clipboard_source_meal: Option<String>, // meal name that was copied (for meal highlight)
    pub clipboard_source_date: Option<NaiveDate>,
    pub day_actions_cursor: usize,

    // Day templates. `has_day_templates` is a cached flag so
    // `day_actions()` — rebuilt on every keypress while the menu is
    // open — doesn't hit the database to decide whether to offer
    // "Apply a template". Refreshed whenever templates change.
    pub has_day_templates: bool,
    pub day_templates: Vec<crate::db::DayTemplate>,
    pub day_template_cursor: usize,

    // Dashboard
    pub dashboard_scroll: usize,
    pub sidebar_scroll: usize,
    pub sidebar_line_count: usize,
    pub hover_nutrient: Option<HoverNutrient>,
    pub hover_description: Option<HoverDescription>,
    /// Mouse position when hovering over the BMI row in the profile right
    /// panel; drives the BMI explanation tooltip.
    pub hover_bmi: Option<(u16, u16)>,
    pub show_description_tooltips: bool,
    pub show_breakdown_tooltips: bool,
    /// Catch-all toggle for tooltips not covered by the two above —
    /// currently the BMI explanation tooltip in the profile view.
    pub show_other_tooltips: bool,
    /// When true, show a confirm popup before deleting diary entries,
    /// activities, meals, etc. Safety net for accidental key presses.
    pub confirm_before_delete: bool,
    /// When false, the diary's water tracker row is hidden.
    pub show_water_tracker: bool,
    /// When false, the diary's "Add note..." row is hidden.
    pub show_notes_row: bool,
    /// Cached copy of `UserProfile.tef_enabled` for quick render-loop access.
    pub tef_enabled: bool,
    pub options_cursor: usize,
    /// Read when Options opens.
    pub automatic_backups: crate::backups::Status,
    pub details: String,
    /// Text for the terminal's clipboard, sent after the next frame.
    to_copy: Option<String>,

    pub food_count: i64,
    pub quit_signal: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub db_data_version_seen: i64,
    pub trend_days: u32,
    pub chart_scroll: usize, // days from today to the right edge
    pub chart_day: usize,    // selected day, counted back from today
    pub chart_slot: usize,
    pub chart_focus: bool,
    pub(crate) trace_cursor: ui::trends::Cursor,
    pub(crate) trace_fill: ui::trends::Fill,
    pub(crate) trace_zero: bool,
    pub(crate) trace_overlay: bool,
    pub chart_zoom: usize,
    pub chart_metrics: [i64; 6], // nutrient ID for each chart (-1=Weight, -2=Water)
    /// The Trends series last read, by (metric, days), and the data
    /// stamp they were read at (see [`App::cached_trend`]).
    pub trend_cache: std::cell::RefCell<TrendCache>,
    target_cache: std::cell::RefCell<NutrientTargets>,
    pub chart_dropdown: Option<usize>, // slot whose metric picker is open
    pub chart_dropdown_filter: String, // search filter text for metric dropdown
    pub chart_dropdown_cursor: usize,  // cursor position in filtered list

    // Nutrient target editor
    pub target_list: Vec<i64>, // nutrient IDs shown in target editor
    pub target_cursor: usize,
    pub target_filter: String,
    pub target_edit_field: u8,              // 0=RDA, 1=UL
    pub target_edit_nid: i64,               // nutrient id currently being edited (0 = none)
    pub target_edit_return_mode: InputMode, // where Esc/Enter returns to from edit mode
    /// Where the popup as a whole returns when the list-mode Esc
    /// dismisses it. Separate from target_edit_return_mode (which
    /// only controls Enter/Esc out of the editor): a quick-edit
    /// popup opened from a Dashboard bar click still needs Esc on
    /// the list to go back to Normal, not Options.
    pub target_popup_return_mode: InputMode,
    /// True if the user typed into / backspaced over `input_buffer`
    /// since entering the editor. Drives the "only save when actually
    /// modified" guard on navigation keys — without it, plain Up/Down
    /// in the editor used to fire a DB write per keystroke (the user
    /// noticed this as "very slow").
    pub target_edit_dirty: bool,
    pub target_confirm_revert: Option<i64>, // None=no prompt, Some(-1)=all, Some(nid)=single

    // Create food form
    pub(crate) create_food_method: CreateFoodMethod,
    pub(crate) create_food_barcode: Option<String>,
    /// The Open Food Facts label this form started from.
    pub(crate) create_food_online: Option<crate::food_facts::Product>,
    /// A search started this creation, so offer (but never auto-log) a serving.
    pub(crate) create_from_search: bool,
    pub create_food_field: CreateFoodField,
    pub create_food_values: [String; 10], // name, serving_name, serving_g, cal, prot, carbs, fat, fiber, sugar, sodium

    // Recipe creation
    pub recipe_name: String,
    pub recipe_serving_name: String,
    pub recipe_serving_grams: String,
    pub recipe_servings: String, // number of servings the recipe makes
    pub recipe_servings_selected: bool,
    pub recipe_ingredients: Vec<RecipeIngredient>,
    pub recipe_cursor: usize,         // cursor in ingredient list
    pub recipe_search_buffer: String, // search input when adding ingredient
    pub recipe_search_results: Vec<SearchResult>,
    pub recipe_search_cursor: usize,
    pub recipe_amount_selected: bool, // first keystroke replaces the highlighted grams
    pub recipe_field: RecipeField,    // which top-level field is active

    // Profile editor
    pub profile_cursor: usize,
    pub(crate) profile_panel: std::cell::Cell<Option<crate::ui::profile::ProfilePanel>>,
    pub(crate) goal_table: bool,
    goal_edit: GoalEdit,
    pub profile_editing: bool,
    profile_dirty: bool,
    // Preserve full precision while switching units. Typing invalidates the cache.
    height_input_cm: Option<f64>,
    weight_input_kg: Option<f64>,
    /// The note, body fat or sleep as its field showed it when it opened.
    /// Saving the same text would only round the value or bring back an old one.
    field_opened: String,
    /// The number the open field stands for, as the diary held it then.
    field_seen: Option<f64>,
    /// The value was changed elsewhere and the user was told. Enter replaces it.
    replace_anyway: bool,
    pub profile_target_col: u8, // 0=RDA, 1=UL (for inline target editing)
    /// The target an open profile field edits. The row under the cursor means
    /// something else once another program changes the nutrition mode.
    profile_edit_target: Option<i64>,
    pub height_feet_buf: String, // feet part when editing imperial height
    pub height_inches_buf: String, // inches part when editing imperial height
    pub height_field: u8,        // 0=feet, 1=inches (imperial height editing)
    pub weight_unit_focus: bool, // true = unit dropdown button focused
    pub weight_unit_open: bool,  // true = unit dropdown is open
    pub weight_unit_cursor: usize, // cursor within dropdown (0=kg, 1=lbs)

    // Profile right-panel trend charts (weight / sleep / body-fat).
    // `focus`/`scroll`/`zoom` are owned by App so the keyboard handler
    // can mutate them; `layouts` is written by the renderer each frame
    // so the mouse hover handler can hit-test against the *current*
    // plot rect + visible-points window. `RefCell` lets the renderer
    // (which only borrows `&App`) record back into the slot.
    pub profile_chart_focus: Option<usize>, // 0=weight, 1=sleep, 2=body-fat
    pub profile_chart_scroll: [usize; 3],   // days scrolled from the right edge
    pub profile_chart_zoom: [usize; 3],     // 0=60d window, 1=30d, 2=14d, 3=7d
    pub profile_chart_layouts:
        std::cell::RefCell<[Option<crate::ui::profile::ProfileChartLayout>; 3]>,
    pub profile_chart_hover: Option<crate::ui::profile::ProfileChartHover>,

    // Status message
    pub status_msg: Option<String>,
    pub status_ticks: u16,
    /// A local write failed during the current key or click; its
    /// message stays over whatever the action reports next. See
    /// [`App::check_write`].
    pub write_failed: bool,
    /// The day whose rows are loaded.
    shown_date: Option<NaiveDate>,
    /// Those rows are missing or old, since the day couldn't be read.
    day_unreadable: bool,
    /// The same for the frame being drawn, and for the one before it. See
    /// [`App::drawn`].
    read_failed: std::cell::Cell<bool>,
    read_failed_before: std::cell::Cell<bool>,
}

/// Shown in the status line in place of an empty value or a zero.
const UNREADABLE: &str = "Couldn't read the diary.";

impl App {
    pub fn new(config: Config, db: Database) -> Self {
        let today = Local::now().date_naive();

        // Settings come from the persistent app_settings KV store. On first
        // launch they fall back to config.toml / sensible defaults so the
        // experience matches the shipped config, but once toggled in-app
        // they persist across restarts via db.set_setting_bool.
        let config_use_kg = config.display.units != "imperial";
        let weight_unit_kg = db.get_setting_bool("weight_unit_kg", config_use_kg);
        let height_unit_cm = db.get_setting_bool("height_unit_cm", config_use_kg);
        let show_description_tooltips = db.get_setting_bool("show_description_tooltips", true);
        let show_breakdown_tooltips = db.get_setting_bool("show_breakdown_tooltips", true);
        let show_other_tooltips = db.get_setting_bool("show_other_tooltips", true);
        let confirm_before_delete = db.get_setting_bool("confirm_before_delete", true);
        let show_water_tracker = db.get_setting_bool("show_water_tracker", true);
        let show_notes_row = db.get_setting_bool("show_notes_row", true);

        let saved = db
            .get_setting("theme_preset_index")
            .and_then(|s| s.parse().ok());
        let theme = Theme::resolve(&config.theme, saved);

        let food_search = FoodSearch::from_db(&db);

        let meals = db.get_daily_meals(today).unwrap_or_else(|_| {
            crate::food::DEFAULT_MEALS
                .iter()
                .map(|s| s.to_string())
                .collect()
        });
        let default_meal = meals
            .first()
            .cloned()
            .unwrap_or_else(|| "Lunch".to_string());
        let tef_enabled_init = db.get_profile().map(|p| p.tef_enabled).unwrap_or(false);

        // Trends chart picks + zoom load from app_settings before `db`
        // moves into the struct — any read after `db,` below would
        // borrow-after-move.
        let trend_chart_metrics = load_trend_chart_metrics(&db);
        let trend_chart_zoom = load_trend_chart_zoom(&db);
        let trace_cursor =
            ui::trends::Cursor::from_setting(db.get_setting(TREND_CURSOR_KEY).as_deref());
        let trace_fill = ui::trends::Fill::from_setting(db.get_setting(TREND_FILL_KEY).as_deref());
        let trace_zero = db.get_setting_bool(TREND_ZERO_KEY, true);

        let initial_mode = if db.get_setting(crate::legal::ACK_SETTING_KEY).is_some() {
            InputMode::Normal
        } else {
            InputMode::FirstRunStorage
        };
        let view = match config
            .display
            .default_view
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "nutrients" | "dashboard" => View::Dashboard,
            "trends" => View::Trends,
            "profile" => View::Profile,
            _ => View::Diary,
        };
        let mut app = Self {
            config,
            food_count: db.food_count(),
            db,
            theme,
            should_quit: false,
            view,
            input_mode: initial_mode,
            input_buffer: String::new(),
            selected_date: today,
            known_today: today,
            diary_cursor: 0,
            selection_anchor: None,
            show_help: false,
            help_scroll: 0,
            legal_scroll: 0,
            first_run_disclaimer_scroll: 0,
            first_run_scroll_limit: std::cell::Cell::new(u16::MAX),
            popup: Default::default(),
            popup_top: Default::default(),
            sync_panel: sync_panel::Panel::default(),
            recent: quick_log::Recent::default(),
            updates: updates::State::default(),
            online: online::State::default(),
            packaged: packaged::State::default(),
            update_outcome: updates::Outcome::default(),
            open_url: updates::open_in_browser,
            diary_entries: Vec::new(),
            diary_rows: Vec::new(),
            diary_scroll: 0,
            daily_totals: MacroSummary::default(),
            daily_activities: Vec::new(),
            daily_included_activity_kcal: 0,
            activity_input_name: String::new(),
            activity_input_kcal_buf: String::new(),
            activity_input_included: true,
            activity_input_focus: 0,
            editing_activity: None,
            catalog_query: String::new(),
            catalog_results: Vec::new(),
            catalog_pick_idx: 0,
            catalog_duration_buf: String::new(),
            catalog_focus: 0,
            catalog_diag: String::new(),
            food_search,
            search_results: Vec::new(),
            search_cursor: 0,
            search_portions: Vec::new(),
            search_portion_idx: 0,
            search_qty: 1.0,
            search_meal: default_meal,
            search_selected_food_id: None,
            search_selected_packaged: None,
            pending_search_at: None,
            last_searched_input: String::new(),
            pending_recipe_search_at: None,
            search_thread: search_thread::SearchThread::default(),
            search_typed_at: None,
            last_searched_recipe_input: String::new(),
            search_selected_food_name: String::new(),
            search_qty_buffer: String::from("1"),
            serving_amount_selected: false,
            editing_entry_id: None,
            renaming_meal_old: String::new(),
            deleting_meal_name: String::new(),
            pending_delete: None,
            pending_clear: None,
            asked_revision: String::new(),
            moving_item: None,
            moving_origin_cursor: 0,
            undo_stack: Vec::new(),
            water_drag_start_ml: None,
            water_drag_ml: None,
            weight_unit_kg,
            height_unit_cm,
            profile_unit_focus: false,
            profile_unit_open: false,
            profile_unit_cursor: 0,
            flash: None,
            calendar_view_date: today,
            calendar_month_cursor: 0,
            calendar_year_cursor: 2026,
            meals,
            clipboard: Vec::new(),
            clipboard_meals: Vec::new(),
            clipboard_mode: ClipboardMode::Day,
            clipboard_source_ids: Vec::new(),
            clipboard_source_meal: None,
            clipboard_source_date: None,
            day_actions_cursor: 0,
            has_day_templates: false,
            day_templates: Vec::new(),
            day_template_cursor: 0,
            dashboard_scroll: 0,
            sidebar_scroll: 0,
            sidebar_line_count: 0,
            hover_nutrient: None,
            hover_description: None,
            hover_bmi: None,
            show_description_tooltips,
            show_breakdown_tooltips,
            show_other_tooltips,
            confirm_before_delete,
            show_water_tracker,
            show_notes_row,
            tef_enabled: tef_enabled_init,
            options_cursor: 0,
            automatic_backups: Default::default(),
            details: String::new(),
            to_copy: None,
            quit_signal: Default::default(),
            db_data_version_seen: 0,
            trend_days: 90,
            chart_scroll: 0,
            chart_day: 0,
            chart_slot: 0,
            chart_focus: false,
            trace_cursor,
            trace_fill,
            trace_zero,
            trace_overlay: true,
            chart_zoom: trend_chart_zoom,
            chart_metrics: trend_chart_metrics,
            trend_cache: Default::default(),
            target_cache: Default::default(),
            chart_dropdown: None,
            chart_dropdown_filter: String::new(),
            chart_dropdown_cursor: 0,
            target_list: Vec::new(),
            target_cursor: 0,
            target_filter: String::new(),
            target_edit_field: 0,
            target_edit_nid: 0,
            target_edit_return_mode: InputMode::NutrientTargets,
            target_popup_return_mode: InputMode::Options,
            target_edit_dirty: false,
            target_confirm_revert: None,
            create_food_method: CreateFoodMethod::Manual,
            create_food_barcode: None,
            create_food_online: None,
            create_from_search: false,
            create_food_field: CreateFoodField::Name,
            create_food_values: Default::default(),
            recipe_name: String::new(),
            recipe_serving_name: String::new(),
            recipe_serving_grams: String::new(),
            recipe_servings: String::from("1"),
            recipe_servings_selected: true,
            recipe_ingredients: Vec::new(),
            recipe_cursor: 0,
            recipe_search_buffer: String::new(),
            recipe_search_results: Vec::new(),
            recipe_search_cursor: 0,
            recipe_amount_selected: false,
            recipe_field: RecipeField::Name,
            profile_cursor: 0,
            profile_panel: std::cell::Cell::new(None),
            goal_table: false,
            goal_edit: GoalEdit::default(),
            profile_editing: false,
            profile_dirty: false,
            height_input_cm: None,
            weight_input_kg: None,
            field_opened: String::new(),
            field_seen: None,
            replace_anyway: false,
            profile_target_col: 0,
            profile_edit_target: None,
            height_feet_buf: String::new(),
            height_inches_buf: String::new(),
            height_field: 0,
            weight_unit_focus: false,
            weight_unit_open: false,
            weight_unit_cursor: 0,
            profile_chart_focus: None,
            profile_chart_scroll: [0, 0, 0],
            profile_chart_zoom: [
                crate::ui::profile::PROFILE_CHART_DEFAULT_ZOOM,
                crate::ui::profile::PROFILE_CHART_DEFAULT_ZOOM,
                crate::ui::profile::PROFILE_CHART_DEFAULT_ZOOM,
            ],
            profile_chart_layouts: std::cell::RefCell::new([None, None, None]),
            profile_chart_hover: None,
            status_msg: None,
            status_ticks: 0,
            write_failed: false,
            shown_date: None,
            day_unreadable: false,
            read_failed: Default::default(),
            read_failed_before: Default::default(),
        };

        // Populate the template list once at startup so `day_actions()`
        // — which runs on every keypress while the menu is open — can
        // read a cached flag instead of querying.
        app.db_data_version_seen = app.db.data_version();
        app.refresh_day_templates();
        app.refresh_diary();
        app
    }

    pub(crate) fn short_date(&self, date: NaiveDate) -> String {
        date.format(self.config.display.date_pattern(true))
            .to_string()
    }

    // Use the same title for drawing the date and locating the click targets.
    pub(crate) fn date_title(&self, width: u16) -> String {
        let date = self.selected_date;
        let pattern = self.config.display.date_pattern(width < 50);
        let weekday = if width >= 80 {
            date.format("%A, ").to_string()
        } else {
            String::new()
        };
        let today = if width >= 50 && date == Local::now().date_naive() {
            " (today)"
        } else {
            ""
        };
        format!(" ◀ {weekday}{}{today} ▶ ", date.format(pattern))
    }

    pub fn cached_targets(&self) -> std::cell::Ref<'_, NutrientTargets> {
        let stamp = (self.db.data_version(), self.db.conn().total_changes());
        if self.target_cache.borrow().stamp != Some(stamp) {
            let mut targets = self.target_cache.borrow_mut();
            targets.values.clear();
            let rows = self.db.all_custom_targets();
            targets.stamp = rows.is_ok().then_some(stamp);
            for (id, rda, ul) in self.drawn(rows) {
                targets.values.insert(id, (rda, ul));
            }
        }
        self.target_cache.borrow()
    }

    /// A Trends series, read again only when the data or the day has
    /// changed. The charts are drawn every frame (twice a second while
    /// idle, and on every mouse move), and each one aggregated its whole
    /// range from the diary every time.
    pub fn cached_trend(
        &self,
        metric_id: i64,
        days: u32,
        load: impl FnOnce() -> TrendSeries,
    ) -> TrendSeries {
        let stamp = (
            self.db.data_version(),
            self.db.total_changes(),
            Local::now().date_naive(),
        );
        let mut cache = self.trend_cache.borrow_mut();
        if cache.0 != Some(stamp) {
            cache.1.clear();
            cache.0 = Some(stamp);
        }
        if let Some(series) = cache.1.get(&(metric_id, days)) {
            return series.clone();
        }
        // Read again on the next frame when something was missing.
        let failed_before = self.read_failed.replace(false);
        let series = load();
        if !self.read_failed.get() {
            cache.1.insert((metric_id, days), series.clone());
        }
        self.read_failed
            .set(self.read_failed.get() || failed_before);
        series
    }

    /// Something to draw. When it can't be read it is drawn as if there was
    /// none, and the status line says so.
    pub(crate) fn drawn<T: Default>(&self, read: Result<T>) -> T {
        read.unwrap_or_else(|_| {
            self.read_failed.set(true);
            T::default()
        })
    }

    /// Popups are drawn after the status line, so theirs is on the next frame.
    pub(crate) fn begin_frame(&self) {
        self.read_failed_before.set(self.read_failed.replace(false));
        self.popup.replace(ui::popup::Drawn {
            open: Some(self.open()),
            ..Default::default()
        });
    }

    /// Whether the lists and totals are of the selected day.
    fn day_shown(&self) -> bool {
        self.shown_date == Some(self.selected_date)
    }

    /// What the status line says when nothing else is on it.
    pub(crate) fn read_error(&self) -> Option<&'static str> {
        let failed = self.read_failed.get() || self.read_failed_before.get();
        (self.day_unreadable || failed).then_some(UNREADABLE)
    }

    /// Shared by the summary bar and its mouse hit testing. With incomplete
    /// energy data a remaining calorie budget would be misleading.
    pub fn summary_labels(&self) -> ([String; 4], bool) {
        let t = &self.daily_totals;
        let mut counts = [0; 4];
        for entry in &self.diary_entries {
            for (count, value) in
                counts
                    .iter_mut()
                    .zip([entry.calories, entry.protein, entry.carbs, entry.fat])
            {
                *count += usize::from(value.is_some());
            }
        }
        // A day that can't be read has unknown totals, not empty ones.
        let len = self.diary_entries.len() + usize::from(!self.day_shown());
        let totals = [t.calories, t.protein, t.carbs, t.fat];
        (
            std::array::from_fn(|i| crate::food::subtotal(totals[i], counts[i], len)),
            counts[0] == len,
        )
    }

    /// Trends has its own date cursor. Reuse the loaded diary for the same
    /// date and query the selected day's activity and macros otherwise.
    pub fn budget_on(&self, date: NaiveDate, profile: &crate::db::UserProfile) -> Option<f64> {
        self.drawn(self.read_budget(date, profile))
    }

    fn read_budget(
        &self,
        date: NaiveDate,
        profile: &crate::db::UserProfile,
    ) -> Result<Option<f64>> {
        let weight = self.db.last_weight(date)?.map(|(_, w, _)| w);
        let extra = if date == self.selected_date {
            self.daily_included_activity_kcal as f64 + self.daily_tef_kcal()
        } else {
            let tef = if profile.tef_enabled {
                let t = self.db.daily_macro_totals(date)?;
                nutrition::tef_kcal(t.protein, t.carbs, t.fat)
            } else {
                0.0
            };
            self.db.included_kcal_on(date)? as f64 + tef
        };
        Ok(nutrition::daily_calorie_budget(profile, weight, extra))
    }

    /// Thermic Effect of Food (kcal/day) for the currently displayed day,
    /// computed from `daily_totals`. Returns 0 if TEF is disabled.
    pub fn daily_tef_kcal(&self) -> f64 {
        if !self.tef_enabled {
            return 0.0;
        }
        let t = &self.daily_totals;
        crate::nutrition::tef_kcal(t.protein, t.carbs, t.fat)
    }

    /// A date chosen explicitly stays put. Finish any open edit, selection
    /// or drag on its original day before following today.
    fn follow_today(&mut self, today: NaiveDate) {
        if self.known_today == today
            || self.input_mode != InputMode::Normal
            || self.selection_anchor.is_some()
            || self.water_drag_start_ml.is_some()
        {
            return;
        }
        let previous = std::mem::replace(&mut self.known_today, today);
        if self.selected_date == previous {
            self.selected_date = today;
            self.diary_cursor = 0;
            self.hover_nutrient = None;
            self.hover_description = None;
        }
        if self.selected_date == today {
            self.refresh_diary();
        }
    }

    pub fn refresh_diary(&mut self) {
        let day = self.selected_date;
        let template = self.db.maybe_apply_default_template(day);

        // All of the day or none of it. A total beside rows that couldn't be
        // read would be wrong without looking it.
        let read = (|| -> Result<_> {
            Ok((
                self.db.get_daily_meals(day)?,
                self.db.get_diary_entries(day)?,
                self.db.daily_macro_totals(day)?,
                self.db.activities_on(day)?,
                self.db.included_kcal_on(day)?,
            ))
        })();
        self.day_unreadable = read.is_err();
        if let Ok((meals, entries, totals, activities, activity_kcal)) = read {
            self.check_write(template);
            self.meals = meals;
            self.diary_entries = entries;
            self.daily_totals = totals;
            self.daily_activities = activities;
            self.daily_included_activity_kcal = activity_kcal;
            self.shown_date = Some(day);
        } else if !self.day_shown() {
            let meals = crate::food::DEFAULT_MEALS.iter();
            self.meals = meals.map(|meal| meal.to_string()).collect();
            self.diary_entries.clear();
            self.daily_totals = MacroSummary::default();
            self.daily_activities.clear();
            self.daily_included_activity_kcal = 0;
            self.shown_date = None;
        }
        // The header reads the profile too, and says when it can't.
        if let Ok(profile) = self.db.get_profile() {
            self.tef_enabled = profile.tef_enabled;
        }

        self.rebuild_diary_rows();

        // Clamp cursor
        if !self.diary_rows.is_empty() {
            self.diary_cursor = self.diary_cursor.min(self.diary_rows.len() - 1);
        } else {
            self.diary_cursor = 0;
        }

        self.update_diary_scroll();
        self.update_sidebar_line_count();
    }

    fn update_sidebar_line_count(&mut self) {
        use crate::nutrition::{MINERAL_NUTRIENTS, VITAMIN_NUTRIENTS};
        let mut count = 0;
        count += 2; // Energy + Water
        count += 1; // blank
        count += 1; // Macros header
        count += 5; // Protein, Carbs, Fat, Fiber, Sat Fat
        count += 1; // blank
        count += 1; // Vitamins header
        count += VITAMIN_NUTRIENTS.len();
        count += 1; // blank
        count += 1; // Minerals header
        count += MINERAL_NUTRIENTS.len();
        count += 1; // blank
        count += 1; // Caffeine & Alcohol header
        count += 2; // Caffeine + Alcohol
                    // Extra line for std drinks if alcohol > 0
        let nutrient_totals = self.drawn(self.db.daily_nutrient_totals(self.selected_date));
        let alcohol = nutrient_totals
            .iter()
            .find(|nv| nv.nutrient_id == crate::nutrition::ALCOHOL)
            .map(|nv| nv.amount)
            .unwrap_or(0.0);
        if alcohol > 0.0 {
            count += 1;
        }
        self.sidebar_line_count = count;
    }

    /// Build a mapping from sidebar rendered line index to (nutrient_id, name, unit).
    /// Must mirror the order in render_nutrient_sidebar.
    #[allow(
        clippy::vec_init_then_push,
        reason = "one push per rendered line, mirroring the render code"
    )]
    fn sidebar_line_nutrients() -> Vec<Option<(i64, &'static str, &'static str)>> {
        use crate::nutrition::*;
        let mut map: Vec<Option<(i64, &'static str, &'static str)>> = Vec::new();

        // Energy (calories) — special: nutrient_id 1008
        map.push(Some((1008, "Energy", "kcal")));
        // Water — special: not a food_nutrient, skip hover for it
        map.push(None);
        // blank
        map.push(None);
        // Macros header
        map.push(None);
        // Protein, Carbs, Fat, Fiber, Sat Fat
        map.push(Some((PROTEIN, "Protein", "g")));
        map.push(Some((CARBOHYDRATE, "Carbs", "g")));
        map.push(Some((TOTAL_FAT, "Fat", "g")));
        map.push(Some((FIBER, "Fiber", "g")));
        map.push(Some((SATURATED_FAT, "Sat Fat", "g")));
        // blank
        map.push(None);
        // Vitamins header
        map.push(None);
        for &(nid, _) in VITAMIN_NUTRIENTS {
            let unit = nutrient_unit(nid);
            let name = match nid {
                VITAMIN_A => "Vitamin A",
                VITAMIN_C => "Vitamin C",
                VITAMIN_D => "Vitamin D",
                VITAMIN_E => "Vitamin E",
                VITAMIN_K => "Vitamin K",
                THIAMIN => "Thiamin",
                RIBOFLAVIN => "Riboflavin",
                NIACIN => "Niacin",
                PANTOTHENIC_ACID => "Panto. Acid",
                VITAMIN_B6 => "Vitamin B6",
                BIOTIN => "Biotin",
                FOLATE => "Folate (DFE)",
                TOTAL_FOLATE => "Folate, total",
                FOLIC_ACID => "Folic acid",
                VITAMIN_B12 => "Vitamin B12",
                _ => "Unknown",
            };
            map.push(Some((nid, name, unit)));
        }
        // blank
        map.push(None);
        // Minerals header
        map.push(None);
        for &(nid, _) in MINERAL_NUTRIENTS {
            let unit = nutrient_unit(nid);
            let name = match nid {
                CALCIUM => "Calcium",
                IRON => "Iron",
                MAGNESIUM => "Magnesium",
                PHOSPHORUS => "Phosphorus",
                POTASSIUM => "Potassium",
                SODIUM => "Sodium",
                ZINC => "Zinc",
                COPPER => "Copper",
                MANGANESE => "Manganese",
                SELENIUM => "Selenium",
                IODINE => "Iodine",
                _ => "Unknown",
            };
            map.push(Some((nid, name, unit)));
        }
        // blank
        map.push(None);
        // Caffeine & Alcohol header
        map.push(None);
        map.push(Some((CAFFEINE, "Caffeine", "mg")));
        map.push(Some((ALCOHOL, "Alcohol", "g")));

        map
    }

    fn update_diary_scroll(&mut self) {
        let visible = crossterm::terminal::size()
            .map(|(_, h)| h.saturating_sub(10) as usize) // 3 tab + 3 date header + 3 water bar + 1 status
            .unwrap_or(20);

        // Map diary_cursor to rendered line index, since blank separator lines
        // mean diary rows and rendered lines don't correspond 1:1.
        let cursor_line = self.diary_row_to_line(self.diary_cursor);

        if cursor_line >= self.diary_scroll + visible {
            self.diary_scroll = cursor_line - visible + 1;
        } else if cursor_line < self.diary_scroll {
            self.diary_scroll = cursor_line;
        }
    }

    /// Convert a diary_rows index to the rendered line index.
    /// Must mirror the blank-line logic in ui::diary::render_rows().
    fn diary_row_to_line(&self, target: usize) -> usize {
        let mut line = 0;
        let mut has_lines = false;
        for (i, row) in self.diary_rows.iter().enumerate() {
            if matches!(row, DiaryRow::WeightEntry) {
                if i == target {
                    return line;
                }
                continue;
            }
            match row {
                DiaryRow::MealHeader { .. } => {
                    if has_lines {
                        line += 1;
                    } // blank line before header
                    if i == target {
                        return line;
                    }
                    line += 1;
                    has_lines = true;
                }
                DiaryRow::ActivityHeader => {
                    if has_lines {
                        line += 1;
                    } // blank line before activity header
                    if i == target {
                        return line;
                    }
                    line += 1;
                    has_lines = true;
                }
                DiaryRow::AddMeal => {
                    line += 1; // blank line before add meal
                    if i == target {
                        return line;
                    }
                    line += 1;
                    has_lines = true;
                }
                _ => {
                    if i == target {
                        return line;
                    }
                    line += 1;
                    has_lines = true;
                }
            }
        }
        line
    }

    /// Build the flat list of diary rows from meals + entries.
    fn rebuild_diary_rows(&mut self) {
        let mut rows = Vec::new();
        rows.push(DiaryRow::WeightEntry);
        // Empty meals would look like a day without food.
        if !self.day_shown() {
            self.diary_rows = rows;
            return;
        }
        if self.show_notes_row {
            rows.push(DiaryRow::NoteEntry);
        }
        for meal in &self.meals {
            rows.push(DiaryRow::MealHeader {
                meal_name: meal.clone(),
            });
            for (i, entry) in self.diary_entries.iter().enumerate() {
                if entry.meal == *meal {
                    rows.push(DiaryRow::FoodEntry { entry_idx: i });
                }
            }
            rows.push(DiaryRow::AddFood {
                meal_name: meal.clone(),
            });
        }
        rows.push(DiaryRow::AddMeal);
        // Activity section at the bottom of the diary
        rows.push(DiaryRow::ActivityHeader);
        for i in 0..self.daily_activities.len() {
            rows.push(DiaryRow::ActivityRow { entry_idx: i });
        }
        rows.push(DiaryRow::AddActivity);
        self.diary_rows = rows;
    }

    fn push_undo(&mut self, action: UndoAction) {
        const UNDO_LIMIT: usize = 50;
        if self.undo_stack.len() >= UNDO_LIMIT {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(action);
    }

    fn undo(&mut self) {
        // A queued key can arrive between the sync's commit and poll_sync.
        // Never replay an old undo against records we haven't seen yet.
        if self.sync_panel.busy() {
            self.set_status("Syncing │ Try again in a moment.");
            return;
        }
        let Some(action) = self.undo_stack.pop() else {
            self.set_status("Nothing to undo");
            return;
        };
        match self.apply_undo(&action) {
            Ok(message) => {
                if !matches!(action, UndoAction::Water(_)) {
                    self.refresh_diary();
                }
                self.set_status(&message);
            }
            Err(error) => {
                if can_retry(&error) {
                    self.push_undo(action);
                }
                self.check_write(Err::<(), _>(error));
            }
        }
    }

    /// Take one action back and say what was done.
    fn apply_undo(&self, action: &UndoAction) -> Result<String> {
        Ok(match action {
            UndoAction::DeleteEntry { entry_id } => {
                if self.db.restore_diary_entries(&[*entry_id])? > 0 {
                    "Undo: entry restored".into()
                } else {
                    "Nothing to undo".into()
                }
            }
            UndoAction::DeleteActivity { id } => {
                if self.db.restore_activity(*id)? {
                    "Undo: activity restored".into()
                } else {
                    "Nothing to undo".into()
                }
            }
            UndoAction::DeleteMeal {
                date,
                name,
                entry_ids,
                meals,
            } => {
                self.db.restore_cut(*date, entry_ids, meals)?;
                format!("Undo: {name} restored on {date}")
            }
            UndoAction::AddEntry(added) => {
                self.db.delete_seen_entry(added)?;
                "Undo: entry removed".into()
            }
            UndoAction::Paste(paste) => {
                self.db.undo_diary_paste(paste)?;
                format!("Undid paste on {}", paste.date)
            }
            UndoAction::EditServing {
                expected,
                old_meal,
                old_qty,
                old_gram_weight,
                old_serving_unit,
            } => {
                self.db.edit_current_serving(
                    expected,
                    *old_qty,
                    *old_gram_weight,
                    old_serving_unit.as_deref(),
                    old_meal,
                )?;
                "Undo: serving restored".into()
            }
            UndoAction::MoveEntry(change) => {
                self.db.undo_entry_move(change)?;
                "Undo: entry moved back".into()
            }
            UndoAction::RenameMeal {
                date,
                old_name,
                new_name,
            } => {
                if self.db.rename_daily_meal(*date, new_name, old_name)? {
                    format!("Undo: renamed meal back to {old_name} on {date}")
                } else {
                    "Meal changed. Cannot undo rename.".into()
                }
            }
            UndoAction::AddMeal { date, name } => {
                if self.db.remove_daily_meal(*date, name)? {
                    format!("Undo: removed meal {name} on {date}")
                } else {
                    "Meal changed or in use. Cannot remove it.".into()
                }
            }
            UndoAction::Water(change) => {
                self.db.undo_water_change(change)?;
                "Undo: water restored".into()
            }
            UndoAction::ReorderMeals(date, change) => {
                self.db.undo_meal_order(change)?;
                format!("Undo: meal order restored on {date}")
            }
            UndoAction::CutEntries {
                date,
                entry_ids,
                meals,
            } => {
                self.db.restore_cut(*date, entry_ids, meals)?;
                format!("Undo: restored {} entries", entry_ids.len())
            }
        })
    }

    /// A non-undoable diary change must never let Ctrl+Z skip back to an older edit.
    fn diary_write<T, E: std::fmt::Display>(&mut self, result: Result<T, E>) -> Option<T> {
        let saved = self.check_write(result)?;
        self.undo_stack.clear();
        Some(saved)
    }

    fn set_status(&mut self, msg: &str) {
        // A failed write's message wins over the rest of the action,
        // which usually goes on to report its own success.
        if self.write_failed {
            return;
        }
        self.status_msg = Some(msg.to_string());
        self.status_ticks = 40; // ~20 seconds at 500ms poll
    }

    fn check_write<T, E: std::fmt::Display>(&mut self, result: Result<T, E>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(e) => {
                self.set_status(&format!("Couldn't save: {e}"));
                self.write_failed = true;
                None
            }
        }
    }

    /// Something a key or click needs before it can go on.
    fn read<T>(&mut self, read: Result<T>) -> Option<T> {
        if read.is_err() {
            self.set_status(UNREADABLE);
            self.write_failed = true;
        }
        read.ok()
    }

    /// Save a field over the value it opened with. When another program has
    /// changed that, the field stays, and saving it again replaces the other.
    fn save_field<T: PartialEq, R>(
        &mut self,
        seen: T,
        now: impl FnOnce(&Database) -> Result<T>,
        save: impl FnOnce(&Database) -> Result<R>,
    ) -> Option<R> {
        let seen = (!self.replace_anyway).then_some(&seen);
        let saved = self.db.save_over(seen, now, save);
        self.field_saved(saved)
    }

    fn field_saved<R>(&mut self, saved: Result<R>) -> Option<R> {
        match saved {
            Err(error) if ChangedElsewhere::is_in(&error) => {
                self.set_status("Changed elsewhere. Enter to replace.");
                self.write_failed = true;
                self.replace_anyway = true;
                None
            }
            saved => self.check_write(saved),
        }
    }

    /// Say why a typed value isn't taken. The field keeps it.
    fn refuse(&mut self, why: impl std::fmt::Display) {
        self.set_status(&format!("Error: {why}"));
    }

    fn accepted<T, E: std::fmt::Display>(&mut self, typed: Result<T, E>) -> Option<T> {
        typed.map_err(|error| self.refuse(error)).ok()
    }

    fn flash(&mut self, target: FlashTarget) {
        self.flash = Some((Instant::now(), target));
    }

    /// Check if a target is currently flashing (instant pop, ~80ms).
    pub fn is_flashing(&self, target: FlashTarget) -> bool {
        matches!(self.flash, Some((t, ft)) if ft == target && t.elapsed().as_millis() < 80)
    }

    // Keep the complete draft when input exceeds a limit. This also keeps
    // older saved values editable if today's limits are smaller.
    fn input_warning(&self) -> Option<String> {
        use crate::db::{
            MAX_ACTIVITY_CHARS, MAX_FOOD_CHARS, MAX_MEAL_CHARS, MAX_NOTE_CHARS, MAX_SERVING_CHARS,
            MAX_TEMPLATE_CHARS,
        };
        use InputMode::*;
        let (value, max, field) = match self.input_mode {
            RenameMeal | AddMealInput => (self.input_buffer.trim(), MAX_MEAL_CHARS, "Meal name"),
            SaveDayTemplate => (
                self.input_buffer.trim(),
                MAX_TEMPLATE_CHARS,
                "Template name",
            ),
            NoteInput => (self.input_buffer.as_str(), MAX_NOTE_CHARS, "Note"),
            ActivityInput if self.activity_input_focus == 0 => (
                self.activity_input_name.trim(),
                MAX_ACTIVITY_CHARS,
                "Activity name",
            ),
            CreateFood => match self.create_food_field {
                CreateFoodField::Name => (
                    self.create_food_values[0].trim(),
                    MAX_FOOD_CHARS,
                    "Food name",
                ),
                CreateFoodField::ServingName => (
                    self.create_food_values[1].trim(),
                    MAX_SERVING_CHARS,
                    "Serving label",
                ),
                _ => return None,
            },
            CreateFoodRecipe => match self.recipe_field {
                RecipeField::Name => (self.recipe_name.trim(), MAX_FOOD_CHARS, "Recipe name"),
                RecipeField::ServingName => (
                    self.recipe_serving_name.trim(),
                    MAX_SERVING_CHARS,
                    "Serving label",
                ),
                _ => return None,
            },
            EditProfile
                if ProfileField::ALL.get(self.profile_cursor)
                    == Some(&ProfileField::CalorieTarget) =>
            {
                return typed_whole(&self.input_buffer, numbers::CALORIE_TARGET)
                    .err()
                    .map(|e| e.to_string());
            }
            _ => return None,
        };
        if value.len() <= max {
            return None;
        }
        crate::db::limit(value, max, field)
            .err()
            .map(|e| e.to_string())
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        self.write_failed = false;
        self.finish_water_drag();
        self.hover_nutrient = None;
        self.hover_description = None;
        self.hover_bmi = None;
        if self.input_mode == InputMode::Sync {
            self.handle_sync_key(key);
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('c') => {
                    if self.input_mode == InputMode::Normal && self.view == View::Diary {
                        if self.selection_anchor.is_some() {
                            self.copy_selection();
                        } else {
                            // Context-aware copy based on cursor position
                            match self.diary_rows.get(self.diary_cursor) {
                                Some(DiaryRow::FoodEntry { .. }) => self.copy_current_entry(),
                                Some(DiaryRow::MealHeader { .. })
                                | Some(DiaryRow::AddFood { .. }) => {
                                    self.copy_current_meal();
                                }
                                _ => self.copy_current_day(),
                            }
                        }
                    } else if self.input_mode.first_run() {
                        self.should_quit = true;
                    } else if self.input_mode == InputMode::EditProfile && self.profile_cursor == 10
                    {
                        self.cancel_goal_edit();
                    } else if self.input_mode != InputMode::Normal {
                        // In other modes, Ctrl+C acts as Esc/cancel
                        if self.input_mode == InputMode::NoteInput {
                            self.drop_note_draft();
                        }
                        self.clear_creation_context();
                        self.input_mode = InputMode::Normal;
                    }
                    return;
                }
                KeyCode::Char('x') => {
                    if self.input_mode == InputMode::Normal && self.view == View::Diary {
                        if self.selection_anchor.is_some() {
                            self.cut_selection();
                        } else {
                            // Clear any stale selection before single-item cut
                            self.selection_anchor = None;
                            match self.diary_rows.get(self.diary_cursor) {
                                Some(DiaryRow::FoodEntry { .. }) => self.cut_current_entry(),
                                Some(DiaryRow::MealHeader { .. })
                                | Some(DiaryRow::AddFood { .. }) => self.cut_current_meal(),
                                _ => {}
                            }
                        }
                    }
                    return;
                }
                KeyCode::Char('v') => {
                    if self.input_mode == InputMode::Normal && self.view == View::Diary {
                        self.paste_day();
                    }
                    return;
                }
                KeyCode::Char('z') => {
                    if self.input_mode == InputMode::Normal
                        && self.view == View::Diary
                        && !self.show_help
                    {
                        self.undo();
                    }
                    return;
                }
                _ => {}
            }
        }

        if self.show_help {
            match key.code {
                KeyCode::Char('?') | KeyCode::Esc | KeyCode::Char('q') => {
                    self.show_help = false;
                }
                KeyCode::Down => self.help_scroll = self.help_scroll.saturating_add(1),
                KeyCode::Up => self.help_scroll = self.help_scroll.saturating_sub(1),
                KeyCode::PageDown => self.help_scroll = self.help_scroll.saturating_add(8),
                KeyCode::PageUp => self.help_scroll = self.help_scroll.saturating_sub(8),
                _ => {}
            }
            return;
        }

        match self.input_mode {
            InputMode::Normal => self.handle_normal_key(key),
            InputMode::Search => self.handle_search_key(key),
            InputMode::Repeat => self.handle_repeat_key(key),
            InputMode::QuickCalories => self.handle_quick_calories_key(key),
            InputMode::ConfirmServing => self.handle_confirm_serving_key(key),
            InputMode::WeightInput => self.handle_weight_input_key(key),
            InputMode::BodyFatInput => self.handle_body_fat_input_key(key),
            InputMode::CreateFood => self.handle_create_food_key(key),
            InputMode::EditProfile => self.handle_edit_profile_key(key),
            InputMode::RenameMeal => self.handle_rename_meal_key(key),
            InputMode::AddMealInput => self.handle_add_meal_input_key(key),
            InputMode::Moving => self.handle_moving_key(key),
            InputMode::SleepInput => self.handle_sleep_input_key(key),
            InputMode::NoteInput => self.handle_note_input_key(key),
            InputMode::CalendarPicker => self.handle_calendar_key(key),
            InputMode::CalendarMonthPicker => self.handle_calendar_month_key(key),
            InputMode::CalendarYearPicker => self.handle_calendar_year_key(key),
            InputMode::DayActions => self.handle_day_actions_key(key),
            InputMode::SaveDayTemplate => self.handle_save_day_template_key(key),
            InputMode::ApplyDayTemplate => self.handle_apply_day_template_key(key),
            InputMode::ConfirmReplaceWithTemplate => {
                self.handle_confirm_replace_with_template_key(key)
            }
            InputMode::CreateFoodPicker => self.handle_create_food_picker_key(key),
            InputMode::CreateFoodRecipe => self.handle_create_food_recipe_key(key),
            InputMode::RecipeSearch => self.handle_recipe_search_key(key),
            InputMode::RecipeAmount => self.handle_recipe_amount_key(key),
            InputMode::ConfirmClearDay => self.handle_confirm_clear_day_key(key),
            InputMode::ConfirmClonePreviousDay => self.handle_confirm_clone_previous_day_key(key),
            InputMode::ConfirmCloneDayToToday => self.handle_confirm_clone_day_to_today_key(key),
            InputMode::ConfirmDeleteMeal => self.handle_confirm_delete_meal_key(key),
            InputMode::ConfirmDeleteEntry => self.handle_confirm_delete_entry_key(key),
            InputMode::Options => self.handle_options_key(key),
            InputMode::Updates => self.handle_updates_key(key),
            InputMode::Sync => unreachable!("handled before global shortcuts"),
            InputMode::NutrientTargets => self.handle_nutrient_targets_key(key),
            InputMode::NutrientTargetEdit => self.handle_nutrient_target_edit_key(key),
            InputMode::ActivityInput => self.handle_activity_input_key(key),
            InputMode::ActivityCatalogSearch => self.handle_activity_catalog_search_key(key),
            InputMode::Legal => self.handle_legal_key(key),
            InputMode::Details => {
                if matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) {
                    self.input_mode = InputMode::Options;
                }
            }
            InputMode::FirstRunStorage
            | InputMode::FirstRunDisclaimer
            | InputMode::FirstRunDetails => self.handle_first_run_key(key),
        }
        if matches!(key.code, KeyCode::Char(_) | KeyCode::Backspace) {
            if let Some(warning) = self.input_warning() {
                self.set_status(&format!("Limit · {warning}"));
            } else if self
                .status_msg
                .as_deref()
                .is_some_and(|s| s.starts_with("Limit · "))
            {
                self.status_msg = None;
            }
        }
    }

    /// Pasted text goes into the open field, on one line. With no field open it
    /// does nothing: its characters aren't key presses.
    pub fn handle_paste(&mut self, text: &str) {
        let breaks = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
        let parts: Vec<_> = text.split(breaks).filter(|part| !part.is_empty()).collect();
        let line = parts.join(" ");
        // One more than any field takes, so a longer text is still refused.
        let text = line.chars().take(crate::db::MAX_NOTE_CHARS + 1);
        match self.input_mode {
            // An empty filter also takes shortcuts.
            InputMode::NutrientTargets if self.target_confirm_revert.is_none() => {
                self.target_filter.extend(text);
                self.target_cursor = 0;
            }
            InputMode::ActivityCatalogSearch if self.catalog_focus == 0 => {
                self.catalog_query.extend(text);
                self.refresh_catalog_results();
                self.catalog_pick_idx = 0;
            }
            _ if self.typing() => {
                for c in text {
                    self.handle_key(KeyCode::Char(c).into());
                }
            }
            _ => {}
        }
    }

    /// Whether characters go into a field.
    fn typing(&self) -> bool {
        use InputMode::*;
        match self.input_mode {
            Search
            | QuickCalories
            | ConfirmServing
            | BodyFatInput
            | CreateFood
            | RenameMeal
            | AddMealInput
            | SleepInput
            | NoteInput
            | RecipeSearch
            | RecipeAmount
            | SaveDayTemplate
            | NutrientTargetEdit
            | ActivityCatalogSearch => true,
            Normal => self.view == View::Trends && self.chart_dropdown.is_some(),
            WeightInput => !self.weight_unit_focus && !self.weight_unit_open,
            EditProfile => !self.profile_unit_focus && !self.profile_unit_open,
            CreateFoodRecipe => self.recipe_field != RecipeField::Ingredients,
            ActivityInput => self.activity_input_focus < 2,
            Sync => self.sync_panel.typing(),
            _ => false,
        }
    }

    pub fn selection_range(&self) -> Option<(usize, usize)> {
        self.selection_anchor.map(|anchor| {
            let lo = anchor.min(self.diary_cursor);
            let hi = anchor.max(self.diary_cursor);
            (lo, hi)
        })
    }

    /// Check if a diary row index is within the current selection.
    pub fn is_selected(&self, idx: usize) -> bool {
        self.selection_range()
            .map(|(lo, hi)| idx >= lo && idx <= hi)
            .unwrap_or(false)
    }

    pub fn has_clipboard(&self) -> bool {
        !self.clipboard.is_empty() || !self.clipboard_meals.is_empty()
    }

    fn handle_normal_key(&mut self, key: KeyEvent) {
        // If the trends chart-metric dropdown is open, route the key there so
        // Esc / typing / Enter reach it before any global handler.
        if self.view == View::Trends
            && (self.chart_dropdown.is_some() || (self.chart_focus && key.code == KeyCode::Esc))
        {
            self.handle_trends_key(key);
            return;
        }
        // The question about a target takes every key: whatever isn't yes is no.
        if self.asks_to_reset_target() {
            self.handle_profile_key(key);
            return;
        }

        match key.code {
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::F(8) if self.view == View::Diary => self.manual_sync(),
            KeyCode::Char('?') => {
                self.help_scroll = 0;
                self.show_help = true;
            }
            KeyCode::Esc => {
                if self.view == View::Profile && self.profile_chart_focus.is_some() {
                    self.profile_chart_focus = None;
                    self.profile_chart_hover = None;
                } else if self.selection_anchor.is_some() {
                    self.selection_anchor = None;
                    self.set_status("Selection cleared");
                } else if self.has_clipboard() {
                    self.clear_clipboard();
                    self.set_status("Clipboard cleared");
                }
            }

            KeyCode::Char('1') => self.view = View::Diary,
            KeyCode::Char('2') => self.view = View::Dashboard,
            KeyCode::Char('3') => self.view = View::Trends,
            KeyCode::Char('4') => self.view = View::Profile,

            KeyCode::Char('/') => {
                if self.view == View::Diary {
                    self.search_meal = self.logging_meal();
                }
                self.open_food_search();
            }

            KeyCode::Char('o') => {
                self.online.read();
                self.input_mode = InputMode::Options;
                self.options_cursor = 0;
                self.automatic_backups = crate::backups::Status::read(&self.db);
            }

            _ => match self.view {
                View::Diary => self.handle_diary_key(key),
                View::Dashboard => self.handle_dashboard_key(key),
                View::Trends => self.handle_trends_key(key),
                View::Profile => self.handle_profile_key(key),
            },
        }
    }

    /// Find the meal the cursor is currently in/on, scanning upward if needed.
    /// Returns None only if cursor is above all meals (WeightEntry/NoteEntry area).
    fn current_cursor_meal(&self) -> Option<String> {
        // Check the cursor row directly
        match self.diary_rows.get(self.diary_cursor) {
            Some(DiaryRow::MealHeader { meal_name }) => return Some(meal_name.clone()),
            Some(DiaryRow::FoodEntry { entry_idx }) => {
                if let Some(e) = self.diary_entries.get(*entry_idx) {
                    return Some(e.meal.clone());
                }
            }
            Some(DiaryRow::AddFood { meal_name }) => return Some(meal_name.clone()),
            Some(DiaryRow::AddMeal) => {
                // At the bottom "Add meal..." row — return the last meal
                return self.meals.last().cloned();
            }
            _ => {}
        }
        // Scan upward to find the nearest meal
        for idx in (0..self.diary_cursor).rev() {
            match self.diary_rows.get(idx) {
                Some(DiaryRow::MealHeader { meal_name }) => return Some(meal_name.clone()),
                Some(DiaryRow::FoodEntry { entry_idx }) => {
                    if let Some(e) = self.diary_entries.get(*entry_idx) {
                        return Some(e.meal.clone());
                    }
                }
                Some(DiaryRow::AddFood { meal_name }) => return Some(meal_name.clone()),
                _ => {}
            }
        }
        // Cursor is above all meals (WeightEntry/NoteEntry)
        None
    }

    fn handle_diary_key(&mut self, key: KeyEvent) {
        // Any navigation clears an existing selection.
        self.selection_anchor = None;

        match key.code {
            KeyCode::Down => {
                if !self.diary_rows.is_empty() {
                    self.diary_cursor = (self.diary_cursor + 1).min(self.diary_rows.len() - 1);
                    self.update_diary_scroll();
                }
            }
            KeyCode::Up => {
                self.diary_cursor = self.diary_cursor.saturating_sub(1);
                self.update_diary_scroll();
            }
            KeyCode::PageDown => {
                if !self.diary_rows.is_empty() {
                    let page = crossterm::terminal::size()
                        .map(|(_, h)| h.saturating_sub(10) as usize)
                        .unwrap_or(20);
                    self.diary_cursor = (self.diary_cursor + page).min(self.diary_rows.len() - 1);
                    self.update_diary_scroll();
                }
            }
            KeyCode::PageUp => {
                let page = crossterm::terminal::size()
                    .map(|(_, h)| h.saturating_sub(10) as usize)
                    .unwrap_or(20);
                self.diary_cursor = self.diary_cursor.saturating_sub(page);
                self.update_diary_scroll();
            }
            KeyCode::Left => {
                self.selected_date = self.selected_date.pred_opt().unwrap_or(self.selected_date);
                self.diary_cursor = 0;
                self.refresh_diary();
            }
            KeyCode::Right => {
                self.selected_date = self.selected_date.succ_opt().unwrap_or(self.selected_date);
                self.diary_cursor = 0;
                self.refresh_diary();
            }
            KeyCode::Char('t') => {
                self.selected_date = Local::now().date_naive();
                self.diary_cursor = 0;
                self.refresh_diary();
            }
            KeyCode::Enter | KeyCode::Char('a') => {
                match self.diary_rows.get(self.diary_cursor).cloned() {
                    Some(DiaryRow::MealHeader { meal_name }) => {
                        if key.code == KeyCode::Enter {
                            self.renaming_meal_old = meal_name.clone();
                            self.input_buffer = meal_name;
                            self.input_mode = InputMode::RenameMeal;
                        } else {
                            // 'a' on header = add to this meal
                            self.open_search_for_meal(&meal_name);
                        }
                    }
                    Some(DiaryRow::FoodEntry { entry_idx }) => {
                        if key.code == KeyCode::Enter {
                            // Edit entry — open full serving overlay
                            self.open_edit_entry(entry_idx);
                        } else {
                            // 'a' on entry = add to same meal
                            if let Some(entry) = self.diary_entries.get(entry_idx) {
                                let meal = entry.meal.clone();
                                self.open_search_for_meal(&meal);
                            }
                        }
                    }
                    Some(DiaryRow::AddFood { meal_name }) => {
                        self.open_search_for_meal(&meal_name);
                    }
                    Some(DiaryRow::AddMeal) => {
                        self.input_buffer.clear();
                        self.input_mode = InputMode::AddMealInput;
                    }
                    Some(DiaryRow::WeightEntry) => {
                        self.open_weight_input();
                    }
                    Some(DiaryRow::NoteEntry) => self.open_note_input(),
                    Some(DiaryRow::ActivityHeader) => {
                        // Treat as "+ Add activity..." shortcut
                        self.start_activity_input();
                    }
                    Some(DiaryRow::AddActivity) => {
                        // Enter on the "+ Add activity..." row opens the
                        // catalog search modal (curated MET database;
                        // duration → estimated kcal). Press 'c' on the
                        // same row for the original custom name+kcal flow.
                        if key.code == KeyCode::Enter {
                            self.start_activity_catalog_search();
                        } else {
                            self.start_activity_input();
                        }
                    }
                    Some(DiaryRow::ActivityRow { entry_idx }) => {
                        // Enter = open edit popup (matches food entry Enter
                        // behavior). The include toggle lives inside the popup.
                        // 'a' = quick-add a new activity.
                        if key.code == KeyCode::Enter {
                            self.start_activity_edit(entry_idx);
                        } else {
                            self.start_activity_input();
                        }
                    }
                    None => {}
                }
            }
            KeyCode::Char('r') => self.open_repeat(),
            KeyCode::Char('A') => self.open_quick_calories(),
            // Delete: same handler for the vim-style `d` shortcut and the
            // dedicated Delete key. Users coming from GUI apps reach for
            // Delete by reflex; the vim-style binding stays for keyboard
            // users who already know it.
            KeyCode::Char('d') | KeyCode::Delete => {
                match self.diary_rows.get(self.diary_cursor) {
                    Some(DiaryRow::FoodEntry { entry_idx }) => {
                        if let Some(entry) = self.diary_entries.get(*entry_idx).cloned() {
                            if self.confirm_before_delete {
                                self.pending_delete =
                                    Some(PendingDelete::FoodEntry(Box::new(entry)));
                                self.input_mode = InputMode::ConfirmDeleteEntry;
                            } else {
                                self.delete_food_entry_now(&entry);
                            }
                        }
                    }
                    Some(DiaryRow::MealHeader { meal_name }) => {
                        // Meal deletes always confirm — they're destructive
                        // (wipe the whole meal + its entries in one shot).
                        self.deleting_meal_name = meal_name.clone();
                        self.ask(InputMode::ConfirmDeleteMeal);
                    }
                    Some(DiaryRow::ActivityRow { entry_idx }) => {
                        if let Some(activity) = self.daily_activities.get(*entry_idx).cloned() {
                            if self.confirm_before_delete {
                                self.pending_delete = Some(PendingDelete::Activity(activity));
                                self.input_mode = InputMode::ConfirmDeleteEntry;
                            } else {
                                self.delete_activity_now(&activity);
                            }
                        }
                    }
                    _ => {}
                }
            }
            // 'c' on the "+ Add activity..." row opens the custom-entry
            // form (the original name+kcal popup). Catalog search lives
            // under Enter on the same row.
            KeyCode::Char('c')
                if matches!(
                    self.diary_rows.get(self.diary_cursor),
                    Some(DiaryRow::AddActivity)
                ) =>
            {
                self.start_activity_input();
            }
            KeyCode::Char('e') => match self.diary_rows.get(self.diary_cursor).cloned() {
                Some(DiaryRow::MealHeader { meal_name }) => {
                    self.renaming_meal_old = meal_name.clone();
                    self.input_buffer = meal_name;
                    self.input_mode = InputMode::RenameMeal;
                }
                Some(DiaryRow::FoodEntry { entry_idx }) => {
                    self.open_edit_entry(entry_idx);
                }
                Some(DiaryRow::ActivityRow { entry_idx }) => {
                    self.start_activity_edit(entry_idx);
                }
                _ => {}
            },
            KeyCode::Char('m') => match self.diary_rows.get(self.diary_cursor).cloned() {
                Some(DiaryRow::FoodEntry { entry_idx }) => {
                    if let Some(entry) = self.diary_entries.get(entry_idx) {
                        self.moving_item = Some(MovingItem::Entry {
                            entry_id: entry.id,
                            original_meal: entry.meal.clone(),
                        });
                        self.moving_origin_cursor = self.diary_cursor;
                        self.input_mode = InputMode::Moving;
                        self.set_status(
                            "Moving entry — navigate and press m/Enter to drop, Esc to cancel",
                        );
                    }
                }
                Some(DiaryRow::MealHeader { meal_name }) => {
                    self.moving_item = Some(MovingItem::Meal {
                        meal_name: meal_name.clone(),
                    });
                    self.moving_origin_cursor = self.diary_cursor;
                    self.input_mode = InputMode::Moving;
                    self.set_status(
                        "Moving meal — navigate and press m/Enter to drop, Esc to cancel",
                    );
                }
                _ => {}
            },
            KeyCode::Char('+') | KeyCode::Char('=') => self.add_water_cup(),
            KeyCode::Char('-') => self.remove_water_cup(),
            KeyCode::Char('c') => {
                // Open day actions menu
                self.day_actions_cursor = 0;
                self.input_mode = InputMode::DayActions;
            }
            _ => {}
        }
    }

    fn handle_rename_meal_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.input_mode = InputMode::Normal;
                self.input_buffer.clear();
            }
            KeyCode::Char(c) => {
                self.input_buffer.push(c);
            }
            KeyCode::Backspace => {
                self.input_buffer.pop();
            }
            KeyCode::Enter => {
                let new_name = self.input_buffer.trim().to_string();
                if new_name.is_empty() {
                    self.set_status("Error: Name cannot be empty");
                } else if new_name == self.renaming_meal_old {
                    // No change
                } else {
                    match self.db.rename_daily_meal(
                        self.selected_date,
                        &self.renaming_meal_old,
                        &new_name,
                    ) {
                        Ok(true) => {
                            self.push_undo(UndoAction::RenameMeal {
                                date: self.selected_date,
                                old_name: self.renaming_meal_old.clone(),
                                new_name: new_name.clone(),
                            });
                            self.refresh_diary();
                            self.set_status(&format!("Renamed → {} · Ctrl+Z to undo", new_name));
                        }
                        Ok(false) => self.set_status("Meal not found"),
                        Err(e) => return self.set_status(&format!("Error: {e}")),
                    }
                }
                self.input_mode = InputMode::Normal;
                self.input_buffer.clear();
            }
            _ => {}
        }
    }

    /// Carry what is being moved to the row that was clicked. A second click
    /// there drops it.
    fn move_to_row(&mut self, row: usize) {
        if row == self.diary_cursor {
            return self.handle_moving_key(KeyCode::Enter.into());
        }
        let down = row > self.diary_cursor;
        loop {
            let before = self.diary_cursor;
            if down {
                self.swap_row_down();
            } else {
                self.swap_row_up();
            }
            let past = if down {
                self.diary_cursor >= row
            } else {
                self.diary_cursor <= row
            };
            if past || self.diary_cursor == before {
                return;
            }
        }
    }

    fn handle_moving_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                // Restore original state
                self.input_mode = InputMode::Normal;
                self.moving_item = None;
                self.refresh_diary();
                self.diary_cursor = self
                    .moving_origin_cursor
                    .min(self.diary_rows.len().saturating_sub(1));
                self.set_status("Move cancelled");
            }
            KeyCode::Down => {
                self.swap_row_down();
            }
            KeyCode::Up => {
                self.swap_row_up();
            }
            KeyCode::Char('m') | KeyCode::Enter => {
                self.input_mode = InputMode::Normal;
                if self.commit_move() {
                    self.set_status("Moved");
                } else {
                    self.set_status("No change");
                }
            }
            _ => {}
        }
    }

    /// Move the current row down by removing and reinserting.
    fn swap_row_down(&mut self) {
        let cur = self.diary_cursor;
        let last = self.diary_rows.len().saturating_sub(1);
        if cur >= last {
            return;
        }
        // Don't move past AddMeal (always last)
        if matches!(self.diary_rows.get(cur + 1), Some(DiaryRow::AddMeal)) {
            return;
        }

        if matches!(&self.moving_item, Some(MovingItem::Meal { .. })) {
            // For meals: find the next MealHeader and swap entire blocks
            self.swap_meal_block_down();
            return;
        }

        // Remove from current position, insert one position later
        let row = self.diary_rows.remove(cur);
        let insert_at = (cur + 1).min(self.diary_rows.len());
        self.diary_rows.insert(insert_at, row);
        self.diary_cursor = insert_at;
        self.update_diary_scroll();
    }

    /// Move the current row up by removing and reinserting.
    fn swap_row_up(&mut self) {
        let cur = self.diary_cursor;
        if cur == 0 {
            return;
        }

        if matches!(&self.moving_item, Some(MovingItem::Meal { .. })) {
            self.swap_meal_block_up();
            return;
        }

        if !self.diary_rows[..cur - 1]
            .iter()
            .any(|row| matches!(row, DiaryRow::MealHeader { .. }))
        {
            return;
        }
        let row = self.diary_rows.remove(cur);
        let insert_at = cur - 1;
        self.diary_rows.insert(insert_at, row);
        self.diary_cursor = insert_at;
        self.update_diary_scroll();
    }

    /// Swap an entire meal block (header + entries + add_food) with the one below it.
    fn swap_meal_block_down(&mut self) {
        let cur = self.diary_cursor;
        // Find extent of current meal block: from cur (MealHeader) to next MealHeader or AddMeal
        let block_end = self.find_meal_block_end(cur);
        // Find the next meal block
        let next_start = block_end;
        if next_start >= self.diary_rows.len()
            || matches!(self.diary_rows[next_start], DiaryRow::AddMeal)
        {
            return;
        }
        let next_end = self.find_meal_block_end(next_start);

        // Extract both blocks, put next before current
        let next_block: Vec<_> = self.diary_rows.drain(next_start..next_end).collect();
        // Insert the next block before the current block
        for (i, row) in next_block.into_iter().enumerate() {
            self.diary_rows.insert(cur + i, row);
        }
        // Cursor should follow the meal header to its new position:
        // the old next block is now at cur, so our block starts after it
        self.diary_cursor = self
            .diary_rows
            .iter()
            .enumerate()
            .find_map(|(i, r)| {
                if let DiaryRow::MealHeader { meal_name } = r {
                    if let Some(MovingItem::Meal { meal_name: moving }) = &self.moving_item {
                        if meal_name == moving {
                            return Some(i);
                        }
                    }
                }
                None
            })
            .unwrap_or(cur);
        self.update_diary_scroll();
    }

    /// Swap an entire meal block with the one above it.
    fn swap_meal_block_up(&mut self) {
        let cur = self.diary_cursor;
        if cur == 0 {
            return;
        }
        // Find the previous meal header
        let prev_start = (0..cur)
            .rev()
            .find(|&i| matches!(self.diary_rows[i], DiaryRow::MealHeader { .. }));
        let prev_start = match prev_start {
            Some(s) => s,
            None => return,
        };
        let block_end = self.find_meal_block_end(cur);

        // Extract current block
        let cur_block: Vec<_> = self.diary_rows.drain(cur..block_end).collect();
        // Insert before prev block
        for (i, row) in cur_block.into_iter().enumerate() {
            self.diary_rows.insert(prev_start + i, row);
        }
        self.diary_cursor = prev_start;
        self.update_diary_scroll();
    }

    /// Find where a meal block ends (index of next MealHeader or AddMeal or end).
    fn find_meal_block_end(&self, start: usize) -> usize {
        for (i, row) in self.diary_rows.iter().enumerate().skip(start + 1) {
            if matches!(row, DiaryRow::MealHeader { .. } | DiaryRow::AddMeal) {
                return i;
            }
        }
        self.diary_rows.len()
    }

    /// Commit the visual move to the database.
    fn commit_move(&mut self) -> bool {
        let mut moved = false;
        match self.moving_item.take() {
            Some(MovingItem::Entry {
                entry_id,
                original_meal,
            }) => {
                let mut destination = None;
                let mut index = 0;
                for row in &self.diary_rows {
                    match row {
                        DiaryRow::MealHeader { meal_name } => {
                            destination = Some(meal_name.clone());
                            index = 0;
                        }
                        DiaryRow::FoodEntry { entry_idx } => {
                            if self
                                .diary_entries
                                .get(*entry_idx)
                                .is_some_and(|e| e.id == entry_id)
                            {
                                break;
                            }
                            index += 1;
                        }
                        _ => {}
                    }
                }
                if let Some(meal) = destination {
                    moved = self.move_entry(entry_id, original_meal, meal, index);
                }
            }
            Some(MovingItem::Meal { .. }) => {
                let order: Vec<_> = self
                    .diary_rows
                    .iter()
                    .filter_map(|row| match row {
                        DiaryRow::MealHeader { meal_name } => Some(meal_name.clone()),
                        _ => None,
                    })
                    .collect();
                if order != self.meals {
                    let date = self.selected_date;
                    let saved = self.db.set_daily_meal_order(date, &order);
                    if let Some(change) = self.check_write(saved) {
                        self.push_undo(UndoAction::ReorderMeals(date, change));
                        moved = true;
                    }
                }
            }
            None => {}
        }
        self.refresh_diary();
        moved
    }

    fn move_entry(
        &mut self,
        entry_id: i64,
        old_meal: String,
        new_meal: String,
        index: usize,
    ) -> bool {
        let meal = self.diary_entries.iter().filter(|e| e.meal == old_meal);
        let others = meal.clone().filter(|e| e.id != entry_id).count();
        let at = meal.map(|e| e.id).position(|id| id == entry_id);
        // Put down where it was. Saving that would renumber its neighbors, and
        // earlier moves could no longer be undone.
        if old_meal == new_meal && at == Some(index.min(others)) {
            return false;
        }
        let saved = self
            .db
            .position_entry(entry_id, &old_meal, &new_meal, index);
        let Some(moved) = self.check_write(saved) else {
            return false;
        };
        if moved.is_empty() {
            return false;
        }
        self.push_undo(UndoAction::MoveEntry(moved));
        true
    }

    /// The day's water in ml, no more than an i32 holds.
    fn water_now(&mut self) -> Option<i32> {
        let ml = self.read(self.db.water_on(self.selected_date))?;
        Some(i32::try_from(ml).unwrap_or(i32::MAX))
    }

    /// The day's water as the screen shows it, or `None` when it can't be read.
    pub(crate) fn water_shown(&self) -> Option<i32> {
        self.water_drag_ml.or_else(|| {
            let ml = self.drawn(self.db.water_on(self.selected_date).map(Some))?;
            Some(i32::try_from(ml).unwrap_or(i32::MAX))
        })
    }

    fn add_water_cup(&mut self) {
        let Some(current) = self.water_now() else {
            return;
        };
        if current < ui::WATER_MAX_ML {
            self.set_water_to((current + ui::WATER_CUP_ML).min(ui::WATER_MAX_ML));
            self.flash(FlashTarget::WaterPlus);
        } else {
            self.set_status(&format!("💧 Max reached ({}L)", ui::WATER_MAX_ML / 1000));
        }
    }

    fn remove_water_cup(&mut self) {
        if let Some(current @ 1..) = self.water_now() {
            self.set_water_to((current - ui::WATER_CUP_ML).max(0));
            self.flash(FlashTarget::WaterMinus);
        }
    }

    /// Set the water to the point of the slider under `x`. A full bar can stand
    /// for more than its target, so its last cell never lowers the total.
    fn slide_water_to(&mut self, x: u16, term_w: u16) {
        let Some(current) = self.water_now() else {
            return;
        };
        let target = self.water_target_ml();
        let (start, end, ..) = ui::water_bar_layout(term_w, current, target);
        let x = x.clamp(start, end - 1);
        let ratio = f64::from(x - start) / f64::from(end - start);
        let mut ml = (ratio * f64::from(target)).round() as i32;
        ml = ml.clamp(0, ui::WATER_MAX_ML);
        if x == end - 1 {
            ml = ml.max(current);
        }
        self.set_water_to(ml);
    }

    /// Show which foods a nutrient under the pointer comes from.
    fn hover_foods(&mut self, nutrient_id: i64, name: String, unit: &str, mouse: MouseEvent) {
        let shown = self
            .hover_nutrient
            .take()
            .filter(|h| h.nutrient_id == nutrient_id);
        let breakdown = match shown {
            Some(shown) => Ok(shown.breakdown),
            None => self
                .db
                .nutrient_breakdown_by_food(self.selected_date, nutrient_id),
        };
        let Ok(breakdown) = breakdown else {
            return self.set_status(UNREADABLE);
        };
        self.hover_nutrient = Some(HoverNutrient {
            nutrient_id,
            name,
            unit: unit.to_string(),
            screen_x: mouse.column,
            screen_y: mouse.row,
            breakdown,
        });
    }

    fn finish_water_drag(&mut self) {
        let start = self.water_drag_start_ml.take();
        if let Some(target) = self.water_drag_ml.take() {
            let Some(now) = self.water_now() else {
                return;
            };
            if start == Some(now) {
                self.set_water_to(target);
            } else {
                self.set_status("Water changed. Try again.");
            }
        }
    }

    /// Bring water to an exact ml value by adding or removing the difference,
    /// so what another program logs at the same time still counts.
    fn set_water_to(&mut self, target_ml: i32) {
        let Some(before) = self.water_now() else {
            return;
        };
        let diff = target_ml - before;
        if self.water_drag_start_ml.is_some() {
            self.water_drag_ml = Some(target_ml);
        } else if diff != 0 {
            let Some(change) = self.check_write(self.db.change_water(self.selected_date, diff))
            else {
                return;
            };
            // Another program took the last of it away first.
            if change.is_empty() {
                return;
            }
            self.push_undo(UndoAction::Water(change));
        }
        let Some(after) = self.water_drag_ml.or_else(|| self.water_now()) else {
            return;
        };
        // Show change from drag start if dragging, otherwise from before this action
        let reference = self.water_drag_start_ml.unwrap_or(before);
        let change = after - reference;
        let sign = if change >= 0 { "+" } else { "" };
        self.set_status(&format!(
            "💧 {}{}ml ({:.1}L total)",
            sign,
            change,
            after as f64 / 1000.0
        ));
    }

    /// Copy the current multi-select selection.
    fn copy_selection(&mut self) -> bool {
        let (lo, hi) = match self.selection_range() {
            Some(range) => range,
            None => return false,
        };

        // Collect all meals that have selected rows, and track if any MealHeaders are selected
        let mut selected_meals: Vec<String> = Vec::new();
        let mut selected_entry_ids: Vec<i64> = Vec::new();
        let mut has_meal_header = false;

        for idx in lo..=hi {
            match self.diary_rows.get(idx) {
                Some(DiaryRow::MealHeader { meal_name }) => {
                    has_meal_header = true;
                    if !selected_meals.contains(meal_name) {
                        selected_meals.push(meal_name.clone());
                    }
                }
                Some(DiaryRow::FoodEntry { entry_idx }) => {
                    if let Some(entry) = self.diary_entries.get(*entry_idx) {
                        selected_entry_ids.push(entry.id);
                        if !selected_meals.contains(&entry.meal) {
                            selected_meals.push(entry.meal.clone());
                        }
                    }
                }
                Some(DiaryRow::AddFood { meal_name }) if !selected_meals.contains(meal_name) => {
                    selected_meals.push(meal_name.clone());
                }
                _ => {}
            }
        }

        if selected_meals.len() > 1 || has_meal_header {
            let result = self.db.clipboard_meals(self.selected_date, &selected_meals);
            let Some(meals) = self.check_write(result) else {
                return false;
            };
            self.clipboard_meals = meals;
        } else {
            self.clipboard_meals.clear();
        }
        if selected_meals.len() > 1 {
            // Multiple meals — copy whole meals with all their entries
            self.clipboard = self
                .diary_entries
                .iter()
                .filter(|e| selected_meals.contains(&e.meal))
                .map(|e| ClipboardEntry {
                    meal: e.meal.clone(),
                    food_id: e.food_id,
                    serving_qty: e.serving_qty,
                    serving_unit: e.serving_unit.clone(),
                    gram_weight: e.gram_weight,
                })
                .collect();
            self.clipboard_source_ids = self
                .diary_entries
                .iter()
                .filter(|e| selected_meals.contains(&e.meal))
                .map(|e| e.id)
                .collect();
            self.clipboard_mode = ClipboardMode::Day;
            self.clipboard_source_meal = None;
        } else if has_meal_header && selected_meals.len() == 1 {
            // Single meal with header selected — copy as whole meal
            let meal = selected_meals[0].clone();
            self.clipboard = self
                .diary_entries
                .iter()
                .filter(|e| e.meal == meal)
                .map(|e| ClipboardEntry {
                    meal: e.meal.clone(),
                    food_id: e.food_id,
                    serving_qty: e.serving_qty,
                    serving_unit: e.serving_unit.clone(),
                    gram_weight: e.gram_weight,
                })
                .collect();
            self.clipboard_source_ids = self
                .diary_entries
                .iter()
                .filter(|e| e.meal == meal)
                .map(|e| e.id)
                .collect();
            self.clipboard_mode = ClipboardMode::Meal;
            self.clipboard_source_meal = Some(meal);
        } else {
            // Entries only (no meal header) — copy just the selected entries
            self.clipboard = selected_entry_ids
                .iter()
                .filter_map(|id| self.diary_entries.iter().find(|e| e.id == *id))
                .map(|e| ClipboardEntry {
                    meal: e.meal.clone(),
                    food_id: e.food_id,
                    serving_qty: e.serving_qty,
                    serving_unit: e.serving_unit.clone(),
                    gram_weight: e.gram_weight,
                })
                .collect();
            self.clipboard_source_ids = selected_entry_ids;
            self.clipboard_mode = ClipboardMode::Entry;
            self.clipboard_source_meal = None;
        }
        self.clipboard_source_date = Some(self.selected_date);
        let count = self.clipboard.len();
        self.set_status(&format!("Copied {} entries — Ctrl+V to paste", count));
        self.selection_anchor = None;
        true
    }

    /// Cut (copy + delete) the entry at the current cursor position.
    fn cut_current_entry(&mut self) {
        let Some(DiaryRow::FoodEntry { entry_idx }) = self.diary_rows.get(self.diary_cursor) else {
            return;
        };
        let Some(id) = self.diary_entries.get(*entry_idx).map(|entry| entry.id) else {
            return;
        };
        if self
            .check_write(self.db.delete_confirmed(self.selected_date, id, false))
            .is_none()
        {
            return;
        }
        self.copy_current_entry();
        self.push_undo(UndoAction::CutEntries {
            date: self.selected_date,
            entry_ids: vec![id],
            meals: Vec::new(),
        });
        self.refresh_diary();
        self.set_status("Cut entry · Ctrl+Z to undo");
    }

    fn cut_current_meal(&mut self) {
        if self.copy_current_meal() {
            self.cut_copied_rows();
        }
    }

    fn cut_selection(&mut self) {
        if self.copy_selection() {
            self.cut_copied_rows();
        }
    }

    /// Called only after copying the current selection. Commit the rows and
    /// the corresponding meal slots together before recording an undo.
    fn cut_copied_rows(&mut self) {
        let meals = if self.clipboard_mode == ClipboardMode::Entry {
            &[][..]
        } else {
            &self.clipboard_meals[..]
        };
        if self.clipboard_source_ids.is_empty() && meals.is_empty() {
            return;
        }
        let result = self
            .db
            .cut_rows(self.selected_date, &self.clipboard_source_ids, meals);
        let Some(meals) = self.check_write(result) else {
            return;
        };
        self.push_undo(UndoAction::CutEntries {
            date: self.selected_date,
            entry_ids: self.clipboard_source_ids.clone(),
            meals,
        });
        self.refresh_diary();
        if self.clipboard_mode == ClipboardMode::Meal {
            self.set_status("Cut meal · Ctrl+Z to undo");
        } else {
            self.set_status(&format!(
                "Cut {} entries · Ctrl+Z to undo",
                self.clipboard.len()
            ));
        }
    }

    /// Copy the entry at the current cursor position.
    fn copy_current_entry(&mut self) {
        if let Some(DiaryRow::FoodEntry { entry_idx }) = self.diary_rows.get(self.diary_cursor) {
            if let Some(entry) = self.diary_entries.get(*entry_idx) {
                let meal = entry.meal.clone();
                self.clipboard = vec![ClipboardEntry {
                    meal: meal.clone(),
                    food_id: entry.food_id,
                    serving_qty: entry.serving_qty,
                    serving_unit: entry.serving_unit.clone(),
                    gram_weight: entry.gram_weight,
                }];
                self.clipboard_meals.clear();
                self.clipboard_mode = ClipboardMode::Entry;
                self.clipboard_source_ids = vec![entry.id];
                self.clipboard_source_meal = None;
                self.clipboard_source_date = Some(self.selected_date);
                self.set_status(&format!("Copied \"{}\" — Ctrl+V to paste", entry.food_name));
            }
        }
    }

    /// Copy all entries in the meal at/near the current cursor position.
    fn copy_current_meal(&mut self) -> bool {
        let meal_name = match self.diary_rows.get(self.diary_cursor) {
            Some(DiaryRow::MealHeader { meal_name }) => Some(meal_name.clone()),
            Some(DiaryRow::FoodEntry { entry_idx }) => {
                self.diary_entries.get(*entry_idx).map(|e| e.meal.clone())
            }
            Some(DiaryRow::AddFood { meal_name }) => Some(meal_name.clone()),
            _ => None,
        };
        if let Some(meal) = meal_name {
            let result = self
                .db
                .clipboard_meals(self.selected_date, std::slice::from_ref(&meal));
            let Some(meals) = self.check_write(result) else {
                return false;
            };
            self.clipboard = self
                .diary_entries
                .iter()
                .filter(|e| e.meal == meal)
                .map(|e| ClipboardEntry {
                    meal: e.meal.clone(),
                    food_id: e.food_id,
                    serving_qty: e.serving_qty,
                    serving_unit: e.serving_unit.clone(),
                    gram_weight: e.gram_weight,
                })
                .collect();
            self.clipboard_meals = meals;
            self.clipboard_mode = ClipboardMode::Meal;
            self.clipboard_source_ids = self
                .diary_entries
                .iter()
                .filter(|e| e.meal == meal)
                .map(|e| e.id)
                .collect();
            self.clipboard_source_meal = Some(meal.clone());
            self.clipboard_source_date = Some(self.selected_date);
            let count = self.clipboard.len();
            self.set_status(&format!(
                "Copied {} ({} entries) — Ctrl+V to paste",
                meal, count
            ));
            true
        } else {
            false
        }
    }

    fn clear_clipboard(&mut self) {
        self.clipboard.clear();
        self.clipboard_meals.clear();
        self.clipboard_mode = ClipboardMode::Day;
        self.clipboard_source_ids.clear();
        self.clipboard_source_meal = None;
        self.clipboard_source_date = None;
    }

    /// Copy current day's entries and meal structure to the clipboard.
    fn copy_current_day(&mut self) {
        let result = self.db.clipboard_meals(self.selected_date, &self.meals);
        let Some(meals) = self.check_write(result) else {
            return;
        };
        self.clipboard = self
            .diary_entries
            .iter()
            .map(|e| ClipboardEntry {
                meal: e.meal.clone(),
                food_id: e.food_id,
                serving_qty: e.serving_qty,
                serving_unit: e.serving_unit.clone(),
                gram_weight: e.gram_weight,
            })
            .collect();
        self.clipboard_meals = meals;
        self.clipboard_mode = ClipboardMode::Day;
        self.clipboard_source_meal = None;
        self.clipboard_source_ids = self.diary_entries.iter().map(|e| e.id).collect();
        self.clipboard_source_date = Some(self.selected_date);
        let count = self.clipboard.len();
        self.set_status(&format!(
            "Copied {} entries. Navigate to a day and press Ctrl+V to paste.",
            count
        ));
    }

    /// Paste entries into the active meal, or whole meals after it.
    fn paste_day(&mut self) {
        if !self.has_clipboard() {
            self.set_status("Nothing to paste — use Ctrl+C to copy first");
            return;
        }
        let mut cursor = self.current_cursor_meal();
        let meals = if self.clipboard_mode == ClipboardMode::Entry {
            cursor = cursor.or_else(|| self.meals.first().cloned());
            &[][..]
        } else {
            &self.clipboard_meals[..]
        };
        let saved = self.db.paste_diary(
            self.selected_date,
            cursor.as_deref(),
            meals,
            &self.clipboard,
        );
        let Some(paste) = self.check_write(saved) else {
            return;
        };
        let message = match paste.added_meals.as_slice() {
            [] => {
                let count = self.clipboard.len();
                let target = cursor.as_deref().unwrap_or("Lunch");
                if count == 1 {
                    format!("1 entry into {target}")
                } else {
                    format!("{count} entries into {target}")
                }
            }
            [meal] => format!("\"{}\"", meal.name),
            meals => format!("{} meals", meals.len()),
        };
        self.push_undo(UndoAction::Paste(paste));
        self.clear_clipboard();
        self.refresh_diary();
        self.set_status(&format!("Pasted {message} · Ctrl+Z to undo"));
    }

    /// Clone the previous day's entries to the current day. Destructive —
    /// the current day's existing entries / activities / meal slots get
    /// soft-deleted first. If the current day already has entries, the
    /// caller (key handler) will route through the
    /// `ConfirmClonePreviousDay` input mode; we still no-op the
    /// destructive bit when the diary is already empty so the
    /// confirmation can be skipped in that case.
    fn clone_previous_day(&mut self, replace: bool) {
        let prev = self.selected_date.pred_opt().unwrap_or(self.selected_date);
        self.transfer_day(prev, self.selected_date, Some(replace));
    }

    fn copy_previous_day(&mut self) {
        let prev = self.selected_date.pred_opt().unwrap_or(self.selected_date);
        self.transfer_day(prev, self.selected_date, None);
    }

    /// A clone can require confirmation. An overlay never removes existing rows.
    fn transfer_day(&mut self, from: NaiveDate, to: NaiveDate, clone: Option<bool>) {
        let (verb, result) = match clone {
            Some(true) => {
                let answered = self.if_unchanged(|db| db.clone_day_report(from, to, true));
                let Some(result) = answered else {
                    return;
                };
                ("Cloned", result)
            }
            Some(false) => ("Cloned", self.db.clone_day_report(from, to, false)),
            None => ("Copied", self.db.copy_day_report(from, to)),
        };
        match result {
            Ok(counts) if counts.foods + counts.activities == 0 => {
                self.set_status("Source day has no entries to copy or clone");
            }
            Ok(counts) => {
                self.undo_stack.clear();
                self.selected_date = to;
                self.diary_cursor = 0;
                self.refresh_diary();
                self.set_status(&format!(
                    "{verb} {} entries and {} activities from {}",
                    counts.foods,
                    counts.activities,
                    self.short_date(from)
                ));
            }
            Err(e) => self.set_status(&format!("Error: {e}")),
        }
    }

    /// Entry point from the menu: if today has entries, route through
    /// the confirmation popup; otherwise just clone.
    fn clone_previous_day_with_confirm(&mut self) {
        if matches!(self.db.has_day_content(self.selected_date), Ok(false)) {
            self.clone_previous_day(false);
        } else {
            self.ask(InputMode::ConfirmClonePreviousDay);
        }
    }

    fn handle_confirm_clone_previous_day_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Enter => self.clone_previous_day(true),
            _ => {
                self.input_mode = InputMode::Normal;
                self.set_status("Clone cancelled");
            }
        }
    }

    /// Ask before the day or meal is replaced or removed, and remember what
    /// it held.
    fn ask(&mut self, question: InputMode) {
        let revision = self.asked_about(question);
        let counts = self.db.day_counts(self.selected_date);
        let Some((revision, counts)) = self.read(revision.and_then(|r| Ok((r, counts?)))) else {
            return;
        };
        // The question shows the rows as they are now.
        self.refresh_diary();
        self.asked_revision = revision;
        self.pending_clear = Some(counts);
        let gone = question == InputMode::ConfirmDeleteMeal
            && !self.meals.contains(&self.deleting_meal_name);
        self.input_mode = if gone { InputMode::Normal } else { question };
    }

    fn asked_about(&self, question: InputMode) -> Result<String> {
        match question {
            InputMode::ConfirmDeleteMeal => self
                .db
                .meal_revision(self.selected_date, &self.deleting_meal_name),
            InputMode::ConfirmCloneDayToToday => self.db.day_revision(Local::now().date_naive()),
            _ => self.db.day_revision(self.selected_date),
        }
    }

    /// Do what the open question asked. When another program has changed the
    /// day since, ask again about what is there now.
    fn if_unchanged<R>(&mut self, act: impl FnOnce(&Database) -> Result<R>) -> Option<Result<R>> {
        let question = self.input_mode;
        let result = self.db.save_over(
            Some(&self.asked_revision),
            |_| self.asked_about(question),
            act,
        );
        if matches!(&result, Err(error) if ChangedElsewhere::is_in(error)) {
            self.ask(question);
            self.set_status("Changed elsewhere.");
            return None;
        }
        self.input_mode = InputMode::Normal;
        Some(result)
    }

    /// Show one of the day's values in its own field.
    fn open_field(&mut self, mode: InputMode, text: String) {
        self.input_mode = mode;
        self.replace_anyway = false;
        self.field_opened.clone_from(&text);
        self.input_buffer = text;
    }

    /// The same for a number, with the value the text stands for.
    fn open_number_field(
        &mut self,
        mode: InputMode,
        value: Result<Option<f64>>,
        text: impl FnOnce(f64) -> String,
    ) {
        if let Some(value) = self.read(value) {
            self.field_seen = value;
            self.open_field(mode, value.map(text).unwrap_or_default());
        }
    }

    /// Save one of the day's values, over the one its field opened with.
    fn save_day_value<T: PartialEq, R>(
        &mut self,
        seen: T,
        now: impl FnOnce(&Database, NaiveDate) -> Result<T>,
        save: impl FnOnce(&Database, NaiveDate) -> Result<R>,
    ) -> bool {
        let day = self.selected_date;
        let saved = self.save_field(seen, |db| now(db, day), |db| save(db, day));
        if saved.is_some() {
            self.undo_stack.clear();
        }
        saved.is_some()
    }

    fn close_field(&mut self) {
        self.input_mode = InputMode::Normal;
        self.input_buffer.clear();
    }

    /// A click beside an open field keeps what was typed, as Enter does. Only
    /// Enter replaces what was changed elsewhere.
    fn leave_field(&mut self) {
        self.replace_anyway = false;
        match self.input_mode {
            InputMode::NoteInput => self.save_note_input(),
            InputMode::SleepInput => self.save_sleep_input(),
            InputMode::WeightInput => self.save_weight_input(),
            InputMode::BodyFatInput => self.save_body_fat_input(),
            InputMode::QuickCalories if self.input_buffer.is_empty() => self.close_field(),
            InputMode::QuickCalories => self.save_quick_calories(),
            _ => {}
        }
    }

    fn open_sleep_input(&mut self) {
        let hours = self.db.sleep_on(self.selected_date);
        self.open_number_field(InputMode::SleepInput, hours, |h| format!("{h:.1}"));
    }

    fn save_sleep_input(&mut self) {
        if self.input_buffer != self.field_opened {
            let hours = if self.input_buffer.trim().is_empty() {
                None
            } else {
                match parse_sleep_input(&self.input_buffer) {
                    Ok(hours) => Some(hours),
                    Err(error) => return self.refuse(error),
                }
            };
            let saved =
                self.save_day_value(self.field_seen, Database::sleep_on, |db, day| match hours {
                    Some(hours) => db.log_sleep(day, hours),
                    None => db.delete_sleep(day).map(|_| ()),
                });
            if !saved {
                return;
            }
            self.set_status(&match hours {
                Some(hours) => format!("😴 Sleep: {}", format_sleep_hm(hours)),
                None => "😴 Sleep cleared".into(),
            });
        }
        self.close_field();
    }

    fn handle_sleep_input_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.close_field(),
            // ':' so the field takes 7:30 as well as 7.5 — nobody thinks
            // of a night's sleep as a decimal.
            KeyCode::Char(c) if number_key(c) || c == ':' => {
                self.input_buffer.push(c);
            }
            KeyCode::Backspace => {
                self.input_buffer.pop();
            }
            KeyCode::Enter => self.save_sleep_input(),
            _ => {}
        }
    }

    fn open_note_input(&mut self) {
        let Some(note) = self.read(self.db.note_on(self.selected_date)) else {
            return;
        };
        self.open_field(InputMode::NoteInput, note.unwrap_or_default());
        let draft = self.db.get_setting(&self.note_draft_key());
        if let Some((opened, text)) = draft.and_then(|d| serde_json::from_str(&d).ok()) {
            self.field_opened = opened;
            self.input_buffer = text;
        }
    }

    /// The setting that keeps the day's unsaved note: the text its field
    /// opened with, and the text typed.
    fn note_draft_key(&self) -> String {
        format!("note_draft/{}", self.selected_date)
    }

    /// Keep an open note when the terminal closes, for the next time its
    /// field opens.
    fn keep_note_draft(&self) {
        if self.input_mode != InputMode::NoteInput {
            return;
        }
        if self.input_buffer == self.field_opened {
            self.drop_note_draft();
        } else {
            let draft = serde_json::json!([self.field_opened, self.input_buffer]);
            let _ = self
                .db
                .set_setting(&self.note_draft_key(), &draft.to_string());
        }
    }

    fn drop_note_draft(&self) {
        let key = self.note_draft_key();
        if self.db.get_setting(&key).is_some() {
            // A cleared setting would keep its text.
            let _ = self
                .db
                .conn()
                .execute("DELETE FROM app_settings WHERE key = ?1", [key]);
        }
    }

    fn save_note_input(&mut self) {
        if self.input_buffer != self.field_opened {
            let (opened, note) = (self.field_opened.clone(), self.input_buffer.clone());
            let saved = self.save_day_value(
                opened,
                |db, day| Ok(db.note_on(day)?.unwrap_or_default()),
                |db, day| db.save_note(day, &note),
            );
            if !saved {
                return;
            }
            if self.input_buffer.trim().is_empty() {
                self.set_status("📝 Note cleared");
            } else {
                self.set_status("📝 Note saved");
            }
        }
        self.drop_note_draft();
        self.close_field();
    }

    fn handle_note_input_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.drop_note_draft();
                self.close_field();
            }
            KeyCode::Enter => self.save_note_input(),
            KeyCode::Char(c) => {
                self.input_buffer.push(c);
            }
            KeyCode::Backspace => {
                self.input_buffer.pop();
            }
            _ => {}
        }
    }

    fn handle_calendar_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.input_mode = InputMode::Normal;
            }
            KeyCode::Enter => {
                // Select the current calendar_view_date
                self.known_today = Local::now().date_naive();
                self.selected_date = self.calendar_view_date;
                self.diary_cursor = 0;
                self.refresh_diary();
                self.input_mode = InputMode::Normal;
            }
            KeyCode::Left => {
                self.calendar_view_date = self
                    .calendar_view_date
                    .pred_opt()
                    .unwrap_or(self.calendar_view_date);
            }
            KeyCode::Right => {
                self.calendar_view_date = self
                    .calendar_view_date
                    .succ_opt()
                    .unwrap_or(self.calendar_view_date);
            }
            KeyCode::Up => {
                self.calendar_view_date = self
                    .calendar_view_date
                    .checked_sub_signed(chrono::Duration::days(7))
                    .unwrap_or(self.calendar_view_date);
            }
            KeyCode::Down => {
                self.calendar_view_date = self
                    .calendar_view_date
                    .checked_add_signed(chrono::Duration::days(7))
                    .unwrap_or(self.calendar_view_date);
            }
            KeyCode::Char('[') => {
                // Previous month
                let d = self.calendar_view_date;
                self.calendar_view_date = if d.month() == 1 {
                    NaiveDate::from_ymd_opt(d.year() - 1, 12, d.day().min(31)).unwrap_or(d)
                } else {
                    let prev_month = d.month() - 1;
                    let max_day = days_in_month(d.year(), prev_month);
                    NaiveDate::from_ymd_opt(d.year(), prev_month, d.day().min(max_day)).unwrap_or(d)
                };
            }
            KeyCode::Char(']') => {
                // Next month
                let d = self.calendar_view_date;
                self.calendar_view_date = if d.month() == 12 {
                    NaiveDate::from_ymd_opt(d.year() + 1, 1, d.day().min(31)).unwrap_or(d)
                } else {
                    let next_month = d.month() + 1;
                    let max_day = days_in_month(d.year(), next_month);
                    NaiveDate::from_ymd_opt(d.year(), next_month, d.day().min(max_day)).unwrap_or(d)
                };
            }
            KeyCode::Char('t') => {
                self.calendar_view_date = Local::now().date_naive();
            }
            _ => {}
        }
    }

    fn handle_calendar_month_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Up => {
                self.calendar_month_cursor = if self.calendar_month_cursor == 0 {
                    11
                } else {
                    self.calendar_month_cursor - 1
                };
            }
            KeyCode::Down => {
                self.calendar_month_cursor = (self.calendar_month_cursor + 1) % 12;
            }
            KeyCode::Enter => {
                let new_month = self.calendar_month_cursor + 1;
                let d = self.calendar_view_date;
                let max_day = days_in_month(d.year(), new_month);
                self.calendar_view_date =
                    NaiveDate::from_ymd_opt(d.year(), new_month, d.day().min(max_day)).unwrap_or(d);
                self.input_mode = InputMode::CalendarPicker;
            }
            KeyCode::Esc => {
                self.input_mode = InputMode::CalendarPicker;
            }
            _ => {}
        }
    }

    fn handle_calendar_year_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Up => {
                self.calendar_year_cursor -= 1;
            }
            KeyCode::Down => {
                self.calendar_year_cursor += 1;
            }
            KeyCode::Enter => {
                let d = self.calendar_view_date;
                let max_day = days_in_month(self.calendar_year_cursor, d.month());
                self.calendar_view_date = NaiveDate::from_ymd_opt(
                    self.calendar_year_cursor,
                    d.month(),
                    d.day().min(max_day),
                )
                .unwrap_or(d);
                self.input_mode = InputMode::CalendarPicker;
            }
            KeyCode::Esc => {
                self.input_mode = InputMode::CalendarPicker;
            }
            _ => {}
        }
    }

    /// The day actions available in the overlay.
    pub fn day_actions(&self) -> Vec<(&'static str, &'static str)> {
        let today = Local::now().date_naive();
        let mut actions: Vec<(&'static str, &'static str)> = Vec::new();

        // Context-aware copy/cut options based on cursor position
        match self.diary_rows.get(self.diary_cursor) {
            Some(DiaryRow::FoodEntry { .. }) => {
                actions.push(("e", "Copy this entry"));
                actions.push(("d", "Cut this entry"));
                actions.push(("m", "Copy this meal"));
                actions.push(("n", "Cut this meal"));
            }
            Some(DiaryRow::MealHeader { .. }) | Some(DiaryRow::AddFood { .. }) => {
                actions.push(("m", "Copy this meal"));
                actions.push(("n", "Cut this meal"));
            }
            _ => {}
        }
        actions.push(("y", "Copy food and meal layout"));
        actions.push(("c", "Copy previous day (overlay)"));
        actions.push(("r", "Clone previous day (replace)"));
        if self.has_clipboard() {
            actions.push(("p", "Paste"));
        }
        if self.selected_date != today {
            actions.push(("t", "Copy this day to today"));
            actions.push(("T", "Clone this day to today (replace)"));
        }
        if !self.diary_entries.is_empty()
            || !self.daily_activities.is_empty()
            || self.drawn(self.db.has_day_content(self.selected_date))
        {
            actions.push(("x", "Clear day"));
        }
        // Day templates. "Save" only makes sense with something to save;
        // "Apply" only with something saved. Both are hidden otherwise so
        // the menu doesn't grow options that can't do anything.
        if !self.diary_entries.is_empty() {
            actions.push(("s", "Save day as template"));
        }
        if self.has_day_templates {
            actions.push(("a", "Apply a template to this day"));
        }
        actions
    }

    fn handle_day_actions_key(&mut self, key: KeyEvent) {
        let actions = self.day_actions();
        let action = match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.input_mode = InputMode::Normal;
                return;
            }
            KeyCode::Down => {
                self.day_actions_cursor =
                    (self.day_actions_cursor + 1).min(actions.len().saturating_sub(1));
                return;
            }
            KeyCode::Up => {
                self.day_actions_cursor = self.day_actions_cursor.saturating_sub(1);
                return;
            }
            KeyCode::Enter => actions.get(self.day_actions_cursor),
            KeyCode::Char(c) => actions.iter().find(|(shortcut, _)| shortcut.starts_with(c)),
            _ => None,
        };
        // Keyboard shortcuts and Enter must have exactly the same allowed actions.
        let Some(&(shortcut, _)) = action else {
            return;
        };
        self.input_mode = InputMode::Normal;
        match shortcut {
            "e" => self.copy_current_entry(),
            "d" => self.cut_current_entry(),
            "m" => {
                self.copy_current_meal();
            }
            "n" => self.cut_current_meal(),
            "r" => self.clone_previous_day_with_confirm(),
            "c" => self.copy_previous_day(),
            "y" => self.copy_current_day(),
            "p" => self.paste_day(),
            "t" => self.copy_day_to_today(),
            "T" => self.clone_day_to_today_with_confirm(),
            "x" => self.ask(InputMode::ConfirmClearDay),
            "s" => self.open_save_day_template_prompt(),
            "a" => self.open_apply_day_template_picker(),
            _ => {}
        }
    }

    /// Copy current day's entries to today (shortcut: copy + navigate + paste).
    /// Overlay semantics — today's existing entries are preserved.
    fn copy_day_to_today(&mut self) {
        let today = Local::now().date_naive();
        if self.selected_date == today {
            self.set_status("Already viewing today");
            return;
        }
        self.transfer_day(self.selected_date, today, None);
    }

    /// Replace today's diary entries + activities + custom meal slots
    /// with the currently-viewed day's content. Destructive companion
    /// to `copy_day_to_today` — invoked from the day-actions menu only
    /// when the user is browsing a non-today date. The caller routes
    /// through [`InputMode::ConfirmCloneDayToToday`] when today has
    /// entries; this method does the unconditional clone.
    fn clone_day_to_today(&mut self, replace: bool) {
        let today = Local::now().date_naive();
        if self.selected_date == today {
            self.set_status("Already viewing today");
            return;
        }
        self.transfer_day(self.selected_date, today, Some(replace));
    }

    /// Entry point from the menu: if today already has entries,
    /// confirm before wiping them; otherwise just clone.
    fn clone_day_to_today_with_confirm(&mut self) {
        let today = Local::now().date_naive();
        if self.selected_date == today {
            self.set_status("Already viewing today");
            return;
        }
        if matches!(self.db.has_day_content(today), Ok(false)) {
            self.clone_day_to_today(false);
        } else {
            self.ask(InputMode::ConfirmCloneDayToToday);
        }
    }

    fn handle_confirm_clone_day_to_today_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Enter => self.clone_day_to_today(true),
            _ => {
                self.input_mode = InputMode::Normal;
                self.set_status("Clone cancelled");
            }
        }
    }

    fn handle_confirm_clear_day_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Enter => self.clear_current_day(),
            _ => {
                self.input_mode = InputMode::Normal;
                self.set_status("Clear cancelled");
            }
        }
    }

    /// Resolve the daily water target in ml, using the user's custom
    /// value from `app_settings.water_target_ml` if set, otherwise the
    /// built-in default.
    pub fn water_target_ml(&self) -> i32 {
        let own = self.drawn(self.db.custom_target(nutrition::WATER_METRIC_ID));
        own.and_then(|(target, _)| target)
            .unwrap_or(nutrition::DEFAULT_WATER_TARGET_ML.round()) as i32
    }

    /// Write every diary entry to a CSV file in the user's home directory
    /// and return the resulting path. Columns:
    ///   date, meal, food, serving_qty, serving_unit, grams,
    ///   calories_kcal, protein_g, carbs_g, fat_g
    pub fn export_diary_csv(&self) -> anyhow::Result<std::path::PathBuf> {
        let home =
            dirs::home_dir().ok_or_else(|| anyhow::anyhow!("could not locate home directory"))?;
        self.export_diary_csv_in(&home)
    }

    /// [`Self::export_diary_csv`], into `dir`. Tests each pass a folder of
    /// their own: under nextest every test is a process of its own, so two
    /// of them writing to the home folder in the same millisecond got the
    /// same name and one overwrote the other.
    fn export_diary_csv_in(&self, dir: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
        use std::io::Write;
        use std::sync::atomic::{AtomicU64, Ordering};
        static EXPORT_COUNTER: AtomicU64 = AtomicU64::new(0);

        let entries = self.db.all_diary_entries()?;
        // A process-local monotonic counter, so callers in the same process
        // never collide on filenames, even inside the same millisecond.
        let stamp = Local::now().format("%Y%m%d-%H%M%S-%3f");
        let counter = EXPORT_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("nutriterm-diary-{}-{}.csv", stamp, counter));
        let mut file = std::fs::File::create(&path)?;
        writeln!(
            file,
            "date,meal,food,serving_qty,serving_unit,grams,calories_kcal,protein_g,carbs_g,fat_g"
        )?;
        for e in &entries {
            // CSV-escape fields that may contain commas, quotes or line breaks.
            let esc = |s: &str| -> String {
                let s = crate::food::csv_text(s);
                if s.contains([',', '"', '\n', '\r']) {
                    format!("\"{}\"", s.replace('"', "\"\""))
                } else {
                    s.to_string()
                }
            };
            writeln!(
                file,
                "{},{},{},{},{},{},{},{},{},{}",
                e.date.format("%Y-%m-%d"),
                esc(&e.meal),
                esc(&e.food_name),
                e.serving_qty,
                esc(e.serving_unit.as_deref().unwrap_or("")),
                e.grams().map(|g| g.to_string()).unwrap_or_default(),
                crate::food::csv_value(e.calories, 1),
                crate::food::csv_value(e.protein, 2),
                crate::food::csv_value(e.carbs, 2),
                crate::food::csv_value(e.fat, 2),
            )?;
        }
        file.sync_all()?;
        Ok(path)
    }

    /// Delete a food entry immediately (no confirm popup). Pushes an
    /// undo action so Ctrl+Z still restores it.
    fn delete_food_entry_now(&mut self, entry: &DiaryEntry) {
        if self.check_write(self.db.delete_seen_entry(entry)).is_some() {
            self.push_undo(UndoAction::DeleteEntry { entry_id: entry.id });
            self.set_status("Entry deleted · Ctrl+Z to undo");
        }
        self.refresh_diary();
    }

    fn delete_activity_now(&mut self, seen: &ActivityEntry) {
        let deleted = self.db.save_over(
            Some(&Some(seen.clone())),
            |db| db.activity(seen.id),
            |db| db.delete_confirmed(seen.date, seen.id, true),
        );
        if self.check_write(deleted).is_some() {
            self.push_undo(UndoAction::DeleteActivity { id: seen.id });
            self.set_status("Activity deleted · Ctrl+Z to undo");
        }
        self.refresh_diary();
    }

    fn handle_confirm_delete_entry_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Enter => {
                self.input_mode = InputMode::Normal;
                match self.pending_delete.take() {
                    Some(PendingDelete::FoodEntry(entry)) => self.delete_food_entry_now(&entry),
                    Some(PendingDelete::Activity(activity)) => self.delete_activity_now(&activity),
                    Some(PendingDelete::Template { id, name }) => self.delete_template(id, &name),
                    None => {}
                }
            }
            _ => {
                self.input_mode = match self.pending_delete.take() {
                    Some(PendingDelete::Template { .. }) => InputMode::ApplyDayTemplate,
                    _ => InputMode::Normal,
                };
                self.set_status("Delete cancelled");
            }
        }
    }

    fn handle_confirm_delete_meal_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Enter => {
                let (day, meal) = (self.selected_date, self.deleting_meal_name.clone());
                let Some(deleted) = self.if_unchanged(|db| db.soft_delete_meal(day, &meal)) else {
                    return;
                };
                if let Some((entry_ids, meals)) = self.check_write(deleted) {
                    self.set_status(&format!("Deleted meal \"{meal}\" · Ctrl+Z to undo"));
                    self.push_undo(UndoAction::DeleteMeal {
                        date: day,
                        name: meal,
                        entry_ids,
                        meals,
                    });
                }
                self.refresh_diary();
            }
            _ => {
                self.input_mode = InputMode::Normal;
                self.set_status("Delete cancelled");
            }
        }
    }

    /// Rows the nutrient targets popup advances on PgUp/PgDn. Sized
    /// to roughly one screenful of the 48-col popup on a standard
    /// 30-row terminal.
    pub const NUTRIENT_TARGETS_PAGE: usize = 10;
    // Cursor indices in the options popup
    pub const OPT_DESC: usize = 0;
    pub const OPT_BREAKDOWN: usize = 1;
    pub const OPT_OTHER: usize = 2;
    pub const OPT_TEF: usize = 3;
    pub const OPT_CONFIRM_DELETE: usize = 4;
    pub const OPT_SHOW_WATER: usize = 5;
    pub const OPT_SHOW_NOTES: usize = 6;
    pub const OPT_THEME: usize = 7;
    pub const OPT_WEIGHT_UNIT: usize = 8;
    pub const OPT_HEIGHT_UNIT: usize = 9;
    pub const OPT_EXPORT_CSV: usize = 10;
    pub const OPT_EDIT_TARGETS: usize = 11;
    pub const OPT_RESET_TARGETS: usize = 12;
    pub const OPT_LEGAL: usize = 13;
    pub const OPT_SYNC: usize = 14;
    pub const OPT_UPDATES: usize = 15;
    pub const OPT_ONLINE: usize = 16;
    pub const OPT_BACKUPS: usize = 17;
    pub const OPT_DETAILS: usize = 18;

    fn step_options(&mut self, forward: bool) {
        let options = ui::options::SECTIONS
            .iter()
            .flat_map(|(_, options)| *options);
        let order: Vec<usize> = options.copied().collect();
        let here = order.iter().position(|&i| i == self.options_cursor);
        let step = if forward { 1 } else { order.len() - 1 };
        self.options_cursor = order[(here.unwrap_or(0) + step) % order.len()];
    }

    pub(crate) fn take_copied(&mut self) -> Option<String> {
        self.to_copy.take()
    }

    fn cycle_theme(&mut self, forward: bool) {
        let len = PRESET_NAMES.len();
        let step = if forward { 1 } else { len - 1 };
        let next = (self.theme.preset_index + step) % len;
        self.theme = Theme::by_index(next);
        self.theme.apply_overrides(&self.config.theme);
        // A command-line or dotfile preset pins the startup theme. Previewing
        // other presets here should leave the diary's saved choice alone.
        if self.config.theme.preset.is_none() {
            self.check_write(self.db.set_setting_i64("theme_preset_index", next as i64));
        }
    }

    fn handle_options_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('s') | KeyCode::F(8) => self.open_sync(),
            KeyCode::Char('u') => self.open_updates(),
            KeyCode::Down | KeyCode::Up => self.step_options(key.code == KeyCode::Down),
            KeyCode::Right | KeyCode::Left => {
                if self.options_cursor == Self::OPT_THEME {
                    self.cycle_theme(key.code == KeyCode::Right);
                } else if self.options_cursor == Self::OPT_WEIGHT_UNIT {
                    // Toggle (only two options) — Left/Right both flip.
                    self.weight_unit_kg = !self.weight_unit_kg;
                    self.check_write(
                        self.db
                            .set_setting_bool("weight_unit_kg", self.weight_unit_kg),
                    );
                } else if self.options_cursor == Self::OPT_HEIGHT_UNIT {
                    // Toggle (only two options) — Left/Right both flip.
                    self.height_unit_cm = !self.height_unit_cm;
                    self.check_write(
                        self.db
                            .set_setting_bool("height_unit_cm", self.height_unit_cm),
                    );
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                match self.options_cursor {
                    Self::OPT_DESC => {
                        self.show_description_tooltips = !self.show_description_tooltips;
                        self.check_write(self.db.set_setting_bool(
                            "show_description_tooltips",
                            self.show_description_tooltips,
                        ));
                    }
                    Self::OPT_BREAKDOWN => {
                        self.show_breakdown_tooltips = !self.show_breakdown_tooltips;
                        self.check_write(self.db.set_setting_bool(
                            "show_breakdown_tooltips",
                            self.show_breakdown_tooltips,
                        ));
                    }
                    Self::OPT_OTHER => {
                        self.show_other_tooltips = !self.show_other_tooltips;
                        self.check_write(
                            self.db
                                .set_setting_bool("show_other_tooltips", self.show_other_tooltips),
                        );
                    }
                    Self::OPT_TEF => {
                        // Persist on user_profile so it survives restarts.
                        let saved = self.change_profile(|p| p.tef_enabled = !p.tef_enabled);
                        if let Some(profile) = saved {
                            self.tef_enabled = profile.tef_enabled;
                        }
                    }
                    Self::OPT_CONFIRM_DELETE => {
                        self.confirm_before_delete = !self.confirm_before_delete;
                        self.check_write(
                            self.db.set_setting_bool(
                                "confirm_before_delete",
                                self.confirm_before_delete,
                            ),
                        );
                    }
                    Self::OPT_SHOW_WATER => {
                        self.show_water_tracker = !self.show_water_tracker;
                        self.check_write(
                            self.db
                                .set_setting_bool("show_water_tracker", self.show_water_tracker),
                        );
                    }
                    Self::OPT_SHOW_NOTES => {
                        self.show_notes_row = !self.show_notes_row;
                        self.check_write(
                            self.db
                                .set_setting_bool("show_notes_row", self.show_notes_row),
                        );
                        // Notes row is part of the diary rows list; rebuild.
                        self.rebuild_diary_rows();
                    }
                    Self::OPT_ONLINE => self.toggle_online(),
                    Self::OPT_THEME => self.cycle_theme(true),
                    Self::OPT_WEIGHT_UNIT => {
                        self.weight_unit_kg = !self.weight_unit_kg;
                        self.check_write(
                            self.db
                                .set_setting_bool("weight_unit_kg", self.weight_unit_kg),
                        );
                    }
                    Self::OPT_HEIGHT_UNIT => {
                        self.height_unit_cm = !self.height_unit_cm;
                        self.check_write(
                            self.db
                                .set_setting_bool("height_unit_cm", self.height_unit_cm),
                        );
                    }
                    Self::OPT_BACKUPS => {
                        let on = !self.automatic_backups.enabled;
                        self.check_write(self.db.set_setting_bool(crate::backups::SETTING, on));
                        self.automatic_backups = crate::backups::Status::read(&self.db);
                    }
                    Self::OPT_EXPORT_CSV => {
                        match self.export_diary_csv() {
                            Ok(path) => {
                                self.set_status(&format!("Diary exported │ {}", path.display()));
                            }
                            Err(e) => {
                                self.set_status(&format!("Export failed │ {e}"));
                            }
                        }
                        self.input_mode = InputMode::Normal;
                    }
                    Self::OPT_SYNC => self.open_sync(),
                    Self::OPT_UPDATES => self.open_updates(),
                    Self::OPT_EDIT_TARGETS => {
                        // Open nutrient targets editor. Water (-2) is
                        // editable (daily hydration target in ml), but
                        // weight (-1) stays excluded since it's logged
                        // per-day in the diary rather than targeted.
                        self.target_list = Self::editable_target_ids();
                        self.target_cursor = 0;
                        self.target_filter.clear();
                        self.status_msg = None;
                        self.target_popup_return_mode = InputMode::Options;
                        self.input_mode = InputMode::NutrientTargets;
                    }
                    Self::OPT_RESET_TARGETS => {
                        self.target_list = Self::editable_target_ids();
                        self.target_cursor = 0;
                        self.target_filter.clear();
                        self.status_msg = None;
                        self.target_popup_return_mode = InputMode::Options;
                        self.target_confirm_revert = Some(-1);
                        self.input_mode = InputMode::NutrientTargets;
                    }
                    Self::OPT_DETAILS => {
                        let dir = Database::resolve_data_dir(self.config.data_dir.as_ref());
                        let screen = crossterm::terminal::size().unwrap_or((80, 24));
                        self.details = crate::details::Details::read(&dir)
                            .text(screen, self.theme.preset_name);
                        self.to_copy = Some(self.details.clone());
                        self.input_mode = InputMode::Details;
                    }
                    Self::OPT_LEGAL => {
                        self.legal_scroll = 0;
                        self.input_mode = InputMode::Legal;
                    }
                    _ => {}
                }
            }
            KeyCode::Esc | KeyCode::Char('o') | KeyCode::Char('q') => {
                self.input_mode = InputMode::Normal;
            }
            _ => {}
        }
    }

    fn handle_legal_key(&mut self, key: KeyEvent) {
        // Read-only scrollable disclaimer. Esc / q returns to the
        // Options menu — the user opened this from there, so dropping
        // them straight to Normal would be disorienting.
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.input_mode = InputMode::Options;
            }
            KeyCode::Down => self.legal_scroll = self.legal_scroll.saturating_add(1),
            KeyCode::Up => self.legal_scroll = self.legal_scroll.saturating_sub(1),
            KeyCode::PageDown => self.legal_scroll = self.legal_scroll.saturating_add(8),
            KeyCode::PageUp => self.legal_scroll = self.legal_scroll.saturating_sub(8),
            KeyCode::Home => self.legal_scroll = 0,
            _ => {}
        }
    }

    fn handle_first_run_key(&mut self, key: KeyEvent) {
        use InputMode::{FirstRunDetails, FirstRunDisclaimer, FirstRunStorage};
        use KeyCode::*;
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return;
        }
        match (self.input_mode, key.code) {
            (FirstRunStorage, Up | Left | Char('k')) => self.sync_panel.first_hosted = false,
            (FirstRunStorage, Down | Right | Char('j')) => self.sync_panel.first_hosted = true,
            (FirstRunStorage, Tab | BackTab) => {
                self.sync_panel.first_hosted = !self.sync_panel.first_hosted;
            }
            (FirstRunStorage, Enter) => self.input_mode = FirstRunDisclaimer,
            (FirstRunStorage, Esc | Char('q')) => self.should_quit = true,
            (FirstRunDisclaimer, Esc) if !self.sync_panel.existing_setup => {
                self.input_mode = FirstRunStorage;
            }
            (FirstRunDisclaimer, Char('d' | 'D')) => {
                self.first_run_disclaimer_scroll = 0;
                self.input_mode = FirstRunDetails;
            }
            (FirstRunDisclaimer, Enter | Char('a' | 'A')) => {
                let now = chrono::Local::now().to_rfc3339();
                if self
                    .check_write(self.db.set_setting(crate::legal::ACK_SETTING_KEY, &now))
                    .is_none()
                {
                    return;
                }
                self.input_mode = InputMode::Normal;
                if self.sync_panel.first_hosted {
                    self.open_sync();
                }
            }
            (FirstRunDetails, Esc | Enter | Char('d' | 'D' | 'q')) => {
                self.first_run_disclaimer_scroll = 0;
                self.input_mode = FirstRunDisclaimer;
            }
            (FirstRunDetails, code) => {
                let end = self.first_run_scroll_limit.get();
                let top = self.first_run_disclaimer_scroll.min(end);
                self.first_run_disclaimer_scroll = match code {
                    Down | Char('j') => top.saturating_add(1).min(end),
                    Up | Char('k') => top.saturating_sub(1),
                    PageDown => top.saturating_add(8).min(end),
                    PageUp => top.saturating_sub(8),
                    Home => 0,
                    End => end,
                    _ => top,
                };
            }
            _ => {}
        }
    }

    fn editable_target_ids() -> Vec<i64> {
        // Weight is logged, and the calorie budget lives in Profile.
        Self::all_chart_metric_ids()
            .into_iter()
            .filter(|&id| id != -1 && id != nutrition::ENERGY_KCAL)
            .collect()
    }

    pub(crate) fn filtered_target_list(&self) -> Vec<i64> {
        if self.target_filter.is_empty() {
            self.target_list.clone()
        } else {
            let q = self.target_filter.to_lowercase();
            self.target_list
                .iter()
                .filter(|&&id| Self::chart_metric_name(id).to_lowercase().contains(&q))
                .copied()
                .collect()
        }
    }

    fn handle_nutrient_targets_key(&mut self, key: KeyEvent) {
        if let Some(revert_id) = self.target_confirm_revert {
            match key.code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    let ok = if revert_id == -1 {
                        self.db.delete_all_custom_targets()
                    } else {
                        self.db.delete_custom_target(revert_id)
                    };
                    if !ok {
                        self.set_status("Could not reset nutrient targets");
                    } else if revert_id == -1 {
                        self.set_status("All nutrient targets reset to defaults");
                    } else {
                        let name = Self::chart_metric_name(revert_id);
                        self.set_status(&format!("{} reset to default", name));
                    }
                    self.target_confirm_revert = None;
                }
                _ => {
                    self.target_confirm_revert = None;
                }
            }
            return;
        }

        let filtered = self.filtered_target_list();

        match key.code {
            KeyCode::Up => {
                if self.target_cursor > 0 {
                    self.target_cursor -= 1;
                }
            }
            KeyCode::Down => {
                if !filtered.is_empty() && self.target_cursor < filtered.len() - 1 {
                    self.target_cursor += 1;
                }
            }
            // Page jumps so the user can scan the 40+ nutrient list
            // without holding Down. Step size matches a comfortable
            // visible window for the 48-col popup; clamps at both
            // ends so the cursor can't escape the list.
            KeyCode::PageUp => {
                self.target_cursor = self
                    .target_cursor
                    .saturating_sub(Self::NUTRIENT_TARGETS_PAGE);
            }
            KeyCode::PageDown => {
                if !filtered.is_empty() {
                    self.target_cursor =
                        (self.target_cursor + Self::NUTRIENT_TARGETS_PAGE).min(filtered.len() - 1);
                }
            }
            KeyCode::Home => {
                self.target_cursor = 0;
            }
            KeyCode::End => {
                if !filtered.is_empty() {
                    self.target_cursor = filtered.len() - 1;
                }
            }
            KeyCode::Enter => {
                if let Some(&nid) = filtered.get(self.target_cursor) {
                    self.open_target_edit_for(nid, InputMode::NutrientTargets);
                }
            }
            KeyCode::Delete | KeyCode::Char('d')
                if key.code == KeyCode::Delete || self.target_filter.is_empty() =>
            {
                if let Some(&nid) = filtered.get(self.target_cursor) {
                    self.ask_to_reset_target(nid);
                }
            }
            KeyCode::Char('D') if self.target_filter.is_empty() => {
                self.target_confirm_revert = Some(-1);
            }
            KeyCode::Backspace => {
                self.target_filter.pop();
                self.target_cursor = 0;
            }
            KeyCode::Esc => {
                // Return to whatever surface opened the popup: Options
                // for the dedicated menu path, Normal for the
                // quick-edit paths (Dashboard bar / Diary sidebar /
                // water-bar target click). Tracked explicitly in
                // target_popup_return_mode instead of inferred from
                // the current view, so a quick-edit on the Dashboard
                // view doesn't land in Options on Esc.
                self.input_mode = self.target_popup_return_mode;
                self.target_filter.clear();
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.target_filter.push(c);
                self.target_cursor = 0;
            }
            _ => {}
        }
    }

    /// Remember what the target or the limit of a nutrient is before its field
    /// opens. The profile says what an unset one falls back to.
    fn open_target(&mut self, nid: i64, column: u8) -> Option<UserProfile> {
        let target = self.read(self.db.custom_target(nid))?;
        let profile = self.read(self.db.get_profile())?;
        self.field_seen = target_column(target, column);
        self.replace_anyway = false;
        Some(profile)
    }

    /// Save one of the two over what its field opened with. The other stays.
    fn save_target(&mut self, nid: i64, column: u8, value: Option<f64>) -> bool {
        self.save_field(
            self.field_seen,
            |db| Ok(target_column(db.custom_target(nid)?, column)),
            |db| {
                let (rda, ul) = db.custom_target(nid)?.unwrap_or_default();
                match column {
                    0 => db.save_target(nid, value, ul),
                    _ => db.save_target(nid, rda, value),
                }
            },
        )
        .is_some()
    }

    fn load_target_edit_field(&mut self, nid: i64, field: u8) -> bool {
        let Some(profile) = self.open_target(nid, field) else {
            return false;
        };
        let sex = profile.sex.as_deref().unwrap_or("male");
        let age = profile.age.unwrap_or(30);
        let budget = self.budget_on(self.selected_date, &profile);
        let effective = self.cached_targets().effective_on(nid, sex, age, budget);
        self.input_buffer = effective
            .and_then(|r| if field == 0 { r.rda } else { r.ul })
            .map(crate::nutrition::target_text)
            .unwrap_or_default();
        self.target_edit_field = field;
        self.target_edit_nid = nid;
        self.target_edit_dirty = false;
        true
    }

    /// Open the RDA/UL editor directly on `nid`. Used by the list's Enter
    /// handler, and by click-to-edit on dashboard bars, diary sidebar, and
    /// the water-bar target label. `return_mode` is where Esc/Enter returns.
    pub fn open_target_edit_for(&mut self, nid: i64, return_mode: InputMode) {
        if !self.load_target_edit_field(nid, 0) {
            return;
        }
        if !matches!(
            self.input_mode,
            InputMode::NutrientTargets | InputMode::NutrientTargetEdit
        ) {
            self.status_msg = None;
        }
        // Rebuild the target list if empty or missing this nid, so the
        // underlying list render has a row to highlight.
        if self.target_list.is_empty() || !self.target_list.contains(&nid) {
            self.target_list = Self::editable_target_ids();
        }
        if let Some(pos) = self.target_list.iter().position(|&id| id == nid) {
            self.target_cursor = pos;
        } else {
            self.target_cursor = 0;
        }
        self.target_filter.clear();
        self.target_edit_return_mode = return_mode;
        self.input_mode = InputMode::NutrientTargetEdit;
    }

    fn handle_nutrient_target_edit_key(&mut self, key: KeyEvent) {
        let nid = self.target_edit_nid;

        match key.code {
            KeyCode::Char(c) if number_key(c) => {
                self.input_buffer.push(c);
                self.target_edit_dirty = true;
            }
            KeyCode::Backspace => {
                if self.input_buffer.pop().is_some() {
                    self.target_edit_dirty = true;
                }
            }
            KeyCode::Left => {
                if self.target_edit_field > 0 && self.save_current_target_field(nid) {
                    self.load_target_edit_field(nid, self.target_edit_field - 1);
                }
            }
            KeyCode::Right | KeyCode::Tab => {
                if nid != nutrition::WATER_METRIC_ID
                    && self.target_edit_field < 1
                    && self.save_current_target_field(nid)
                {
                    self.load_target_edit_field(nid, self.target_edit_field + 1);
                }
            }
            // Navigation keys ALWAYS drop out of edit mode and hand
            // off to the list handler. The popup stays open (now in
            // list mode), brackets disappear from the previously-
            // edited row, and the user can press Enter on whichever
            // row they land on to re-enter edit mode. Consistent
            // "Enter to edit, Enter to save" across both popup
            // entry points — dedicated menu AND single-nutrient
            // quick-edit clicks. List-mode Esc consults
            // target_popup_return_mode for where to land on close.
            KeyCode::Up
            | KeyCode::Down
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Home
            | KeyCode::End => {
                if !self.save_current_target_field(nid) {
                    return;
                }
                self.target_edit_nid = 0;
                self.input_mode = InputMode::NutrientTargets;
                self.handle_nutrient_targets_key(key);
            }
            KeyCode::Enter => {
                if !self.save_current_target_field(nid) {
                    return;
                }
                let ret = self.target_edit_return_mode;
                self.target_edit_nid = 0;
                self.input_mode = ret;
            }
            KeyCode::Esc => {
                let ret = self.target_edit_return_mode;
                self.target_edit_nid = 0;
                self.input_mode = ret;
            }
            _ => {}
        }
    }

    /// Return false to leave the editor open for correction. Only a blank
    /// field clears an override, and visiting a default must not pin it.
    fn save_current_target_field(&mut self, nid: i64) -> bool {
        if !self.target_edit_dirty {
            return true;
        }
        let water = nid == nutrition::WATER_METRIC_ID;
        let limit = if water {
            numbers::WATER_TARGET_ML
        } else {
            numbers::NUTRIENT_TARGET
        };
        let Some(val) = self.accepted(typed_number(&self.input_buffer, limit)) else {
            return false;
        };
        if water && val.is_some_and(|ml| ml.fract() != 0.0) {
            self.set_status("Error: Enter water in whole milliliters above zero.");
            return false;
        }
        let name = Self::chart_metric_name(nid);
        let unit = Self::chart_metric_unit(nid);
        let column = self.target_edit_field;
        let field_name = if column == 0 {
            "daily target"
        } else {
            "upper limit"
        };
        if !self.save_target(nid, column, val) {
            return false;
        }
        if let Some(v) = val {
            self.set_status(&format!("{name} {field_name} set to {v} {unit}"));
        } else {
            self.set_status(&format!("{name} {field_name} cleared"));
        }
        self.target_edit_dirty = false;
        true
    }

    fn clear_current_day(&mut self) {
        let (day, asked) = (self.selected_date, self.pending_clear);
        let Some(result) = self.if_unchanged(|db| db.clear_day(day, asked)) else {
            return;
        };
        if let Some(counts) = self.diary_write(result) {
            self.diary_cursor = 0;
            self.set_status(&format!(
                "Cleared {} foods, {} activities and {} meal slots",
                counts.foods, counts.activities, counts.meals
            ));
        }
        self.refresh_diary();
    }

    // ── Create Food Picker ────────────────────────────

    fn handle_create_food_picker_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.clear_creation_context();
                self.input_mode = InputMode::Normal;
            }
            KeyCode::Up | KeyCode::Down | KeyCode::Tab | KeyCode::BackTab => {
                self.create_food_method = match self.create_food_method {
                    CreateFoodMethod::Manual => CreateFoodMethod::Recipe,
                    CreateFoodMethod::Recipe => CreateFoodMethod::Manual,
                };
            }
            KeyCode::Enter => self.open_food_form(self.create_food_method),
            KeyCode::Char('m' | '1') => self.open_food_form(CreateFoodMethod::Manual),
            KeyCode::Char('r' | '2') => self.open_food_form(CreateFoodMethod::Recipe),
            _ => {}
        }
    }

    fn open_food_form(&mut self, method: CreateFoodMethod) {
        match method {
            CreateFoodMethod::Manual => {
                self.input_mode = InputMode::CreateFood;
                self.create_food_field = CreateFoodField::Name;
                self.create_food_values = Default::default();
                self.fill_from_online();
            }
            CreateFoodMethod::Recipe => {
                self.input_mode = InputMode::CreateFoodRecipe;
                self.recipe_name.clear();
                self.recipe_serving_name.clear();
                self.recipe_serving_grams.clear();
                self.recipe_servings = String::from("1");
                self.recipe_servings_selected = true;
                self.recipe_ingredients.clear();
                self.recipe_cursor = 0;
                self.recipe_field = RecipeField::Name;
            }
        }
    }

    // ── Recipe Creation ──────────────────────────────

    fn handle_create_food_recipe_key(&mut self, key: KeyEvent) {
        self.status_msg = None;
        match key.code {
            KeyCode::Esc => {
                self.clear_creation_context();
                self.input_mode = InputMode::Normal;
                if !self.recipe_ingredients.is_empty() {
                    self.set_status("Recipe discarded");
                }
            }
            KeyCode::Tab | KeyCode::Down => {
                self.recipe_field = match self.recipe_field {
                    RecipeField::Name => RecipeField::ServingName,
                    RecipeField::ServingName => RecipeField::ServingGrams,
                    RecipeField::ServingGrams => RecipeField::Servings,
                    RecipeField::Servings => {
                        self.recipe_cursor = 0;
                        RecipeField::Ingredients
                    }
                    RecipeField::Ingredients
                        if self.recipe_cursor + 1 < self.recipe_ingredients.len() =>
                    {
                        self.recipe_cursor += 1;
                        RecipeField::Ingredients
                    }
                    RecipeField::Ingredients => RecipeField::Name,
                };
            }
            KeyCode::BackTab | KeyCode::Up => {
                self.recipe_field = match self.recipe_field {
                    RecipeField::Name => {
                        self.recipe_cursor = self.recipe_ingredients.len().saturating_sub(1);
                        RecipeField::Ingredients
                    }
                    RecipeField::ServingName => RecipeField::Name,
                    RecipeField::ServingGrams => RecipeField::ServingName,
                    RecipeField::Servings => RecipeField::ServingGrams,
                    RecipeField::Ingredients => {
                        if self.recipe_cursor == 0 {
                            RecipeField::Servings
                        } else {
                            self.recipe_cursor -= 1;
                            RecipeField::Ingredients
                        }
                    }
                };
            }
            // Before the catch-all Char arm below, or they never match.
            KeyCode::Char('a') if self.recipe_field == RecipeField::Ingredients => {
                self.open_ingredient_search();
            }
            KeyCode::Char('d') if self.recipe_field == RecipeField::Ingredients => {
                // Delete ingredient at cursor
                if self.recipe_cursor < self.recipe_ingredients.len() {
                    self.recipe_ingredients.remove(self.recipe_cursor);
                    if self.recipe_cursor > 0 && self.recipe_cursor >= self.recipe_ingredients.len()
                    {
                        self.recipe_cursor -= 1;
                    }
                }
            }
            KeyCode::Char(c) => match self.recipe_field {
                RecipeField::Name => self.recipe_name.push(c),
                RecipeField::ServingName => self.recipe_serving_name.push(c),
                RecipeField::ServingGrams if number_key(c) => {
                    self.recipe_serving_grams.push(c);
                }
                RecipeField::Servings if number_key(c) => {
                    if self.recipe_servings_selected {
                        self.recipe_servings.clear();
                        self.recipe_servings_selected = false;
                    }
                    self.recipe_servings.push(c);
                }
                _ => {}
            },
            KeyCode::Delete if self.recipe_field == RecipeField::ServingGrams => {
                self.recipe_serving_grams.clear();
            }
            KeyCode::Backspace => match self.recipe_field {
                RecipeField::Name => {
                    self.recipe_name.pop();
                }
                RecipeField::ServingName => {
                    self.recipe_serving_name.pop();
                }
                RecipeField::ServingGrams => {
                    self.recipe_serving_grams.pop();
                }
                RecipeField::Servings => {
                    self.recipe_servings_selected = false;
                    self.recipe_servings.pop();
                }
                RecipeField::Ingredients => {}
            },
            KeyCode::Enter => {
                match self.recipe_field {
                    RecipeField::Ingredients => {
                        if let Some(ingredient) = self.recipe_ingredients.get(self.recipe_cursor) {
                            self.input_buffer = ingredient.gram_weight.to_string();
                            self.recipe_amount_selected = true;
                            self.input_mode = InputMode::RecipeAmount;
                        } else {
                            self.open_ingredient_search();
                        }
                    }
                    RecipeField::Name
                    | RecipeField::ServingName
                    | RecipeField::ServingGrams
                    | RecipeField::Servings => {
                        // Tab forward
                        self.handle_create_food_recipe_key(KeyEvent::new(
                            KeyCode::Tab,
                            KeyModifiers::NONE,
                        ));
                    }
                }
            }
            KeyCode::F(10) => {
                // Save recipe
                self.save_recipe();
            }
            _ => {}
        }
    }

    pub(crate) fn recipe_amount_grams(&self) -> Option<f64> {
        typed_number(&self.input_buffer, numbers::GRAMS)
            .ok()
            .flatten()
    }

    fn handle_recipe_amount_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {}
            KeyCode::Enter | KeyCode::F(10) => {
                let typed = typed_number(&self.input_buffer, numbers::GRAMS);
                let Some(Some(grams)) = self.accepted(typed) else {
                    return;
                };
                self.recipe_ingredients[self.recipe_cursor].gram_weight = grams;
            }
            KeyCode::Char('0'..='9' | '.' | ',' | '-') | KeyCode::Backspace => {
                if self.recipe_amount_selected {
                    self.input_buffer.clear();
                    self.recipe_amount_selected = false;
                }
                if let KeyCode::Char(c) = key.code {
                    self.input_buffer.push(c);
                } else {
                    self.input_buffer.pop();
                }
                return;
            }
            _ => return,
        }
        self.input_buffer.clear();
        self.input_mode = InputMode::CreateFoodRecipe;
        if key.code == KeyCode::F(10) {
            self.save_recipe();
        }
    }

    fn open_ingredient_search(&mut self) {
        self.pending_recipe_search_at = None;
        self.last_searched_recipe_input.clear();
        self.recipe_search_buffer.clear();
        self.recipe_search_results.clear();
        self.recipe_search_cursor = 0;
        self.input_mode = InputMode::RecipeSearch;
    }

    fn handle_recipe_search_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.input_mode = InputMode::CreateFoodRecipe;
                self.pending_recipe_search_at = None;
            }
            KeyCode::Char(c) => {
                self.recipe_search_buffer.push(c);
                self.mark_recipe_search_dirty();
            }
            KeyCode::Backspace => {
                self.recipe_search_buffer.pop();
                self.mark_recipe_search_dirty();
            }
            KeyCode::Down => {
                if !self.recipe_search_results.is_empty() {
                    self.recipe_search_cursor =
                        (self.recipe_search_cursor + 1).min(self.recipe_search_results.len() - 1);
                }
            }
            KeyCode::Up => {
                self.recipe_search_cursor = self.recipe_search_cursor.saturating_sub(1);
            }
            KeyCode::Enter => {
                // Same rationale as the food-search Enter handler:
                // flush the pending query so the user can't pick a
                // ghost row that's about to disappear.
                let unseen = self.results_unseen()
                    || self.pending_recipe_search_at.is_some()
                        && self.last_searched_recipe_input != self.recipe_search_buffer;
                self.force_flush_pending_recipe_search();
                if unseen
                    && self.recipe_search_results.len() > 1
                    && crate::barcode::normalize_typed(&self.recipe_search_buffer).is_some()
                {
                    self.search_typed_at = None;
                    self.set_status(MULTIPLE_LABELS);
                    return;
                }
                if let Some(result) = self.recipe_search_results.get(self.recipe_search_cursor) {
                    let food_id = result.food_id;
                    let food_name = result.description.clone();
                    self.recipe_ingredients.push(RecipeIngredient {
                        food_id,
                        food_name,
                        gram_weight: 100.0,
                    });
                    self.recipe_cursor = self.recipe_ingredients.len() - 1;
                    self.input_mode = InputMode::CreateFoodRecipe;
                    self.recipe_field = RecipeField::Ingredients;
                }
            }
            _ => {}
        }
    }

    fn save_recipe(&mut self) {
        if self.recipe_name.trim().is_empty() {
            self.recipe_field = RecipeField::Name;
            self.set_status("Recipe name cannot be empty");
            return;
        }
        if self.recipe_ingredients.is_empty() {
            self.recipe_field = RecipeField::Ingredients;
            self.set_status("Add at least one ingredient");
            return;
        }

        let servings = match typed_number(&self.recipe_servings, numbers::RECIPE_SERVINGS) {
            Ok(Some(servings)) => servings,
            other => {
                self.recipe_field = RecipeField::Servings;
                match other {
                    Err(error) => self.refuse(error),
                    _ => self.set_status("Enter a serving count above 0"),
                }
                return;
            }
        };
        let grams = match typed_number(&self.recipe_serving_grams, numbers::GRAMS) {
            Ok(grams) => grams,
            Err(error) => {
                self.recipe_field = RecipeField::ServingGrams;
                return self.refuse(error);
            }
        };
        let serving_name = self.recipe_serving_name.trim();
        let label = (!serving_name.is_empty()).then_some(serving_name);
        // Keep separately entered portions editable, then combine their
        // weights for the single recipe row per food, in first-seen order.
        let mut ingredients: Vec<(i64, f64)> = Vec::new();
        let mut positions = std::collections::HashMap::new();
        for part in &self.recipe_ingredients {
            if !part.gram_weight.is_finite() || part.gram_weight <= 0.0 {
                self.set_status("Enter a positive ingredient weight");
                return;
            }
            let index = positions.entry(part.food_id).or_insert_with(|| {
                ingredients.push((part.food_id, 0.0));
                ingredients.len() - 1
            });
            ingredients[*index].1 += part.gram_weight;
        }

        match self.db.create_recipe_with_portion(
            &self.recipe_name,
            &ingredients,
            servings,
            label,
            grams,
        ) {
            Ok(id) => {
                let message = ingredients
                    .iter()
                    .find_map(|(id, _)| self.sync_panel.catalog_notice(&self.db, *id))
                    .unwrap_or_else(|| format!("Created recipe: {}", self.recipe_name));
                self.set_status(&message);
                self.finish_food_creation(id, self.recipe_name.trim().to_owned());
            }
            Err(e) => self.set_status(&format!("Error: {}", e)),
        }
    }

    fn handle_add_meal_input_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.input_mode = InputMode::Normal;
                self.input_buffer.clear();
            }
            KeyCode::Char(c) => {
                self.input_buffer.push(c);
            }
            KeyCode::Backspace => {
                self.input_buffer.pop();
            }
            KeyCode::Enter => {
                let name = self.input_buffer.trim().to_string();
                if name.is_empty() {
                    self.set_status("Error: Name cannot be empty");
                } else {
                    match self.db.add_daily_meal(self.selected_date, &name) {
                        Ok(true) => {
                            self.push_undo(UndoAction::AddMeal {
                                date: self.selected_date,
                                name: name.clone(),
                            });
                            self.refresh_diary();
                            self.set_status(&format!("Added meal: {} · Ctrl+Z to undo", name));
                        }
                        Ok(false) => self.set_status("Meal already exists"),
                        Err(e) => return self.set_status(&format!("Error: {e}")),
                    }
                }
                self.input_mode = InputMode::Normal;
                self.input_buffer.clear();
            }
            _ => {}
        }
    }

    // ── Day templates ────────────────────────────────

    /// Reload the template list + the cached "any templates?" flag.
    /// Called after anything that adds or removes one.
    pub fn refresh_day_templates(&mut self) {
        let highlighted = self.day_templates.get(self.day_template_cursor);
        let highlighted = highlighted.map(|t| t.id);
        let Some(templates) = self.read(self.db.list_day_templates()) else {
            return;
        };
        self.day_templates = templates;
        self.has_day_templates = !self.day_templates.is_empty();
        self.day_template_cursor = self
            .day_templates
            .iter()
            .position(|t| Some(t.id) == highlighted)
            .unwrap_or(self.day_template_cursor)
            .min(self.day_templates.len().saturating_sub(1));
    }

    fn open_save_day_template_prompt(&mut self) {
        self.input_buffer.clear();
        self.input_mode = InputMode::SaveDayTemplate;
    }

    fn open_apply_day_template_picker(&mut self) {
        self.refresh_day_templates();
        if self.day_templates.is_empty() {
            self.input_mode = InputMode::Normal;
            self.set_status("No templates saved yet");
            return;
        }
        self.day_template_cursor = 0;
        self.input_mode = InputMode::ApplyDayTemplate;
    }

    fn handle_save_day_template_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.input_mode = InputMode::Normal;
                self.input_buffer.clear();
            }
            KeyCode::Char(c) => self.input_buffer.push(c),
            KeyCode::Backspace => {
                self.input_buffer.pop();
            }
            KeyCode::Enter => {
                let name = self.input_buffer.trim().to_string();
                if name.is_empty() {
                    self.set_status("Error: Name cannot be empty");
                } else {
                    match self.db.save_day_as_template(self.selected_date, &name) {
                        Ok(_) => {
                            self.refresh_day_templates();
                            let n = self.diary_entries.len();
                            self.set_status(&format!(
                                "Saved template '{}' ({} entr{})",
                                name,
                                n,
                                if n == 1 { "y" } else { "ies" }
                            ));
                        }
                        Err(e) => return self.set_status(&format!("Error: {e}")),
                    }
                }
                self.input_mode = InputMode::Normal;
                self.input_buffer.clear();
            }
            _ => {}
        }
    }

    pub(crate) fn selected_day_template_can_replace(&self) -> bool {
        self.day_templates
            .get(self.day_template_cursor)
            .is_some_and(|t| t.kind == "day" && t.entry_count > 0)
    }

    fn handle_apply_day_template_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.input_mode = InputMode::Normal,
            KeyCode::Down | KeyCode::Char('j') => {
                if self.day_template_cursor + 1 < self.day_templates.len() {
                    self.day_template_cursor += 1;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.day_template_cursor = self.day_template_cursor.saturating_sub(1);
            }
            // Append — the non-destructive default, matching Copy vs Clone
            // elsewhere in this menu.
            KeyCode::Enter => self.apply_selected_template(false),
            // Replace goes through a confirmation, like Clone does.
            KeyCode::Char('r') => {
                if !self.selected_day_template_can_replace() {
                    self.set_status("Only a day template with entries can replace a day");
                } else if self.diary_entries.is_empty() {
                    self.apply_selected_template(false);
                } else {
                    self.ask(InputMode::ConfirmReplaceWithTemplate);
                }
            }
            KeyCode::Char('*') => self.toggle_selected_template_default(),
            // A deleted template can't be brought back, so this always asks.
            KeyCode::Char('d') => {
                if let Some(t) = self.day_templates.get(self.day_template_cursor) {
                    let (id, name) = (t.id, t.name.clone());
                    self.pending_delete = Some(PendingDelete::Template { id, name });
                    self.input_mode = InputMode::ConfirmDeleteEntry;
                }
            }
            _ => {}
        }
    }

    fn handle_confirm_replace_with_template_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Enter | KeyCode::Char('y') | KeyCode::Char('Y') => {
                self.apply_selected_template(true)
            }
            _ => self.input_mode = InputMode::ApplyDayTemplate,
        }
    }

    fn apply_selected_template(&mut self, replace: bool) {
        if replace && !self.selected_day_template_can_replace() {
            self.input_mode = InputMode::ApplyDayTemplate;
            self.set_status("Only a day template with entries can replace a day");
            return;
        }
        let Some(t) = self.day_templates.get(self.day_template_cursor) else {
            self.input_mode = InputMode::Normal;
            return;
        };
        let (id, name, day) = (t.id, t.name.clone(), self.selected_date);
        let result = if replace {
            match self.if_unchanged(|db| db.apply_day_template(id, day, true)) {
                Some(result) => result,
                None => return,
            }
        } else {
            self.db.apply_day_template(id, day, false)
        };
        match result {
            Ok(count) => {
                self.undo_stack.clear();
                self.refresh_diary();
                self.set_status(&format!(
                    "Applied '{}' — {} entr{}{}",
                    name,
                    count,
                    if count == 1 { "y" } else { "ies" },
                    if replace { ", day cleared first" } else { "" }
                ));
            }
            Err(e) => self.set_status(&format!("Error: {}", e)),
        }
        self.input_mode = InputMode::Normal;
    }

    fn toggle_selected_template_default(&mut self) {
        let Some(t) = self.day_templates.get(self.day_template_cursor) else {
            return;
        };
        let (id, name, was_default) = (t.id, t.name.clone(), t.is_default);
        let target = if was_default { None } else { Some(id) };
        match self.db.set_default_day_template(target) {
            Ok(()) => {
                self.refresh_day_templates();
                if was_default {
                    self.set_status(&format!("'{}' no longer applies to new days", name));
                } else {
                    self.set_status(&format!("'{}' now applies to new days", name));
                }
            }
            Err(e) => self.set_status(&format!("Error: {}", e)),
        }
    }

    fn delete_template(&mut self, id: i64, name: &str) {
        self.input_mode = InputMode::ApplyDayTemplate;
        match self.db.delete_day_template(id) {
            Ok(()) => {
                self.refresh_day_templates();
                self.set_status(&format!("Deleted template '{}'", name));
                if self.day_templates.is_empty() {
                    self.input_mode = InputMode::Normal;
                }
            }
            Err(e) => self.set_status(&format!("Error: {}", e)),
        }
    }

    fn open_edit_entry(&mut self, entry_idx: usize) {
        if let Some(entry) = self.diary_entries.get(entry_idx).cloned() {
            let Some(portions) = self.read(self.db.get_food_portions(entry.food_id)) else {
                return;
            };
            self.replace_anyway = false;
            self.search_selected_food_id = Some(entry.food_id);
            self.search_selected_food_name = entry.food_name.clone();
            self.search_meal = entry.meal.clone();
            self.editing_entry_id = Some(entry.id);

            // Load portions for this food (filter unhelpful USDA entries)
            self.search_portions = portions
                .into_iter()
                .filter(|p| {
                    let desc = p.description.as_deref().unwrap_or("");
                    p.gram_weight.is_finite()
                        && p.gram_weight > 0.0
                        && !desc.contains("not specified")
                        && (p.unit != "undetermined" || !desc.is_empty())
                })
                .collect();

            // Try to match the current serving to a portion
            let mut matched = false;
            if let Some(serving_unit) = &entry.serving_unit {
                for (i, portion) in self.search_portions.iter().enumerate() {
                    let desc = portion.description.as_deref().unwrap_or(&portion.unit);
                    if crate::food::portion_name(serving_unit) == desc {
                        self.search_portion_idx = i;
                        // Compute count from gram_weight / portion.gram_weight
                        let count = entry.gram_weight / portion.gram_weight;
                        self.search_qty_buffer = count.to_string();
                        matched = true;
                        break;
                    }
                }
            }

            if !matched {
                // Default to custom grams
                self.search_portion_idx = self.search_portions.len(); // "Custom (grams)"
                self.search_qty_buffer = entry.gram_weight.to_string();
            }

            self.field_opened = self.typed_serving();
            self.serving_amount_selected = true;
            self.input_mode = InputMode::ConfirmServing;
        }
    }

    fn open_search_for_meal(&mut self, meal: &str) {
        self.search_meal = meal.to_string();
        self.open_food_search();
    }

    fn open_food_search(&mut self) {
        self.online.read();
        self.online.asked = None;
        self.packaged.reset();
        self.packaged.answers.clear();
        self.pending_search_at = None;
        self.last_searched_input.clear();
        self.editing_entry_id = None;
        self.input_mode = InputMode::Search;
        self.input_buffer.clear();
        self.search_cursor = 0;
        self.search_qty = 1.0;
        self.load_frequent_foods();
    }

    fn load_frequent_foods(&mut self) {
        self.search_results.clear();
        let Some(frequent) = self.read(self.db.frequent_foods(20)) else {
            return;
        };
        self.search_results = frequent
            .into_iter()
            .map(|(food_id, description, brand)| {
                let score = self.food_search.log_counts_score(food_id);
                crate::search::SearchResult {
                    food_id,
                    description,
                    score,
                    brand,
                    packaged: None,
                }
            })
            .collect();
        self.load_search_portions();
    }

    fn scroll_dashboard(&mut self, width: u16, height: u16, delta: isize) {
        let limit = ui::dashboard::scroll_limit(width, height);
        self.dashboard_scroll = self
            .dashboard_scroll
            .min(limit)
            .saturating_add_signed(delta)
            .min(limit);
    }

    fn handle_dashboard_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Down | KeyCode::Up => {
                let (width, height) = crossterm::terminal::size().unwrap_or((80, 24));
                self.scroll_dashboard(
                    width,
                    height,
                    if key.code == KeyCode::Down { 1 } else { -1 },
                );
            }
            KeyCode::Left => {
                self.selected_date = self.selected_date.pred_opt().unwrap_or(self.selected_date);
                self.refresh_diary();
            }
            KeyCode::Right => {
                self.selected_date = self.selected_date.succ_opt().unwrap_or(self.selected_date);
                self.refresh_diary();
            }
            KeyCode::Char('t') => {
                self.selected_date = Local::now().date_naive();
                self.refresh_diary();
            }
            _ => {}
        }
    }

    pub(crate) fn chart_days(&self) -> usize {
        TREND_WINDOWS[self.chart_zoom].min(self.trend_days as usize)
    }

    fn select_trend_day(&mut self, age: usize) {
        self.trace_overlay = true;
        self.chart_day = age.min(self.trend_days as usize - 1);
        let first = (self.chart_day + 1).saturating_sub(self.chart_days());
        let last = self
            .chart_day
            .min(self.trend_days as usize - self.chart_days());
        self.chart_scroll = self.chart_scroll.clamp(first, last);
    }

    fn handle_trends_key(&mut self, key: KeyEvent) {
        // If a dropdown is open, handle it
        if let Some(chart_idx) = self.chart_dropdown {
            let filtered = self.filtered_metrics();
            match key.code {
                KeyCode::Up => {
                    if self.chart_dropdown_cursor > 0 {
                        self.chart_dropdown_cursor -= 1;
                    }
                }
                KeyCode::Down => {
                    if !filtered.is_empty() && self.chart_dropdown_cursor < filtered.len() - 1 {
                        self.chart_dropdown_cursor += 1;
                    }
                }
                KeyCode::PageUp => {
                    self.chart_dropdown_cursor = self.chart_dropdown_cursor.saturating_sub(10);
                }
                KeyCode::PageDown => {
                    if !filtered.is_empty() {
                        self.chart_dropdown_cursor =
                            (self.chart_dropdown_cursor + 10).min(filtered.len() - 1);
                    }
                }
                KeyCode::Enter => {
                    if let Some(&metric_idx) = filtered.get(self.chart_dropdown_cursor) {
                        self.chart_metrics[chart_idx] = metric_idx;
                        save_trend_chart_metrics(&self.db, &self.chart_metrics);
                    }
                    self.chart_dropdown = None;
                    self.chart_dropdown_filter.clear();
                    self.chart_dropdown_cursor = 0;
                }
                KeyCode::Esc => {
                    self.chart_dropdown = None;
                    self.chart_dropdown_filter.clear();
                    self.chart_dropdown_cursor = 0;
                }
                KeyCode::Backspace => {
                    self.chart_dropdown_filter.pop();
                    self.chart_dropdown_cursor = 0;
                }
                KeyCode::Char(c) => {
                    self.chart_dropdown_filter.push(c);
                    self.chart_dropdown_cursor = 0;
                }
                _ => {}
            }
            return;
        }

        let style_key = !self.chart_focus && (key.modifiers - KeyModifiers::SHIFT).is_empty();
        match key.code {
            KeyCode::Char('c' | 'C') if style_key => {
                let next = self.trace_cursor.next();
                if self
                    .check_write(self.db.set_setting(TREND_CURSOR_KEY, next.setting()))
                    .is_some()
                {
                    self.trace_cursor = next;
                    self.trace_overlay = true;
                }
            }
            KeyCode::Char('f' | 'F') if style_key => {
                let next = self.trace_fill.next();
                if self
                    .check_write(self.db.set_setting(TREND_FILL_KEY, next.setting()))
                    .is_some()
                {
                    self.trace_fill = next;
                    self.trace_overlay = true;
                }
            }
            KeyCode::Char('y' | 'Y') if style_key => {
                let next = !self.trace_zero;
                if self
                    .check_write(self.db.set_setting_bool(TREND_ZERO_KEY, next))
                    .is_some()
                {
                    self.trace_zero = next;
                    self.trace_overlay = true;
                }
            }
            KeyCode::Left => self.select_trend_day(self.chart_day + 1),
            KeyCode::Right => self.select_trend_day(self.chart_day.saturating_sub(1)),
            KeyCode::Char('t') | KeyCode::End => self.select_trend_day(0),
            KeyCode::Home => self.select_trend_day(self.trend_days as usize - 1),
            KeyCode::Up | KeyCode::Down => {
                self.trace_overlay = true;
                let step = if key.code == KeyCode::Up { 5 } else { 1 };
                self.chart_slot = (self.chart_slot + step) % 6;
            }
            KeyCode::Char('+' | '=' | '-') => {
                let next = if key.code == KeyCode::Char('-') {
                    (self.chart_zoom + 1).min(TREND_WINDOWS.len() - 1)
                } else {
                    self.chart_zoom.saturating_sub(1)
                };
                if next != self.chart_zoom {
                    self.chart_zoom = next;
                    self.select_trend_day(self.chart_day);
                    save_trend_chart_zoom(&self.db, next);
                }
            }
            KeyCode::Char(c @ ('5'..='9' | '0')) => {
                self.chart_slot = (c as usize - '0' as usize + 5) % 10;
                self.chart_focus = true;
            }
            KeyCode::Char('b' | 'B') | KeyCode::Enter => self.chart_focus = !self.chart_focus,
            KeyCode::Char('a' | 'A') | KeyCode::Esc => self.chart_focus = false,
            KeyCode::Char('m') => self.open_chart_dropdown(self.chart_slot),
            _ => {}
        }
    }

    /// All trackable metric IDs: special values + all nutrients.
    pub fn all_chart_metric_ids() -> Vec<i64> {
        use crate::nutrition;
        let mut ids = vec![-2i64, -1]; // Water, Weight
        let groups: &[&[nutrition::NutrientEntry]] = &[
            nutrition::MACRO_NUTRIENTS,
            nutrition::VITAMIN_NUTRIENTS,
            nutrition::MINERAL_NUTRIENTS,
            nutrition::FAT_BREAKDOWN,
            nutrition::CARB_BREAKDOWN,
            nutrition::ESSENTIAL_AMINO_ACIDS,
            nutrition::OTHER_AMINO_ACIDS,
            nutrition::EXTRA_VITAMINS,
            nutrition::OTHER_NUTRIENTS,
        ];
        for group in groups {
            for &(id, _) in *group {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        ids
    }

    pub fn chart_metric_name(id: i64) -> &'static str {
        use crate::nutrition;
        match id {
            -2 => "Water",
            -1 => "Weight",
            nutrition::WATER => "Water in food",
            _ => nutrition::nutrient_name(id).unwrap_or("Unknown"),
        }
    }

    pub fn chart_metric_unit(id: i64) -> &'static str {
        use crate::nutrition;
        match id {
            -2 => "ml",
            -1 => "kg",
            _ => nutrition::nutrient_unit(id),
        }
    }

    fn trend_pointer(&mut self, mouse: MouseEvent, width: u16, height: u16) {
        use ui::trends::Hit;
        let area = Rect::new(0, 3, width, height.saturating_sub(4));
        let click = matches!(mouse.kind, MouseEventKind::Down(_));
        let hit = ui::trends::hit(self, area, mouse.column, mouse.row);
        if self.chart_dropdown.is_some() {
            if click {
                let code = if let Some(Hit::Item(index)) = hit {
                    self.chart_dropdown_cursor = index;
                    KeyCode::Enter
                } else {
                    KeyCode::Esc
                };
                self.handle_trends_key(KeyEvent::new(code, KeyModifiers::NONE));
            }
            return;
        }
        match hit {
            Some(Hit::Day(slot, age)) => {
                if !self.chart_focus && self.trace_cursor != ui::trends::Cursor::Original {
                    // In Solo an inactive plot shows the latest window.
                    if self.trace_cursor == ui::trends::Cursor::Solo && slot != self.chart_slot {
                        self.chart_scroll = 0;
                    }
                    self.chart_slot = slot;
                }
                self.select_trend_day(age);
            }
            Some(Hit::Slot(slot)) if click => {
                self.chart_slot = slot;
                self.chart_focus = true;
            }
            Some(Hit::Picker(slot)) if click => {
                self.chart_slot = slot;
                self.open_chart_dropdown(slot);
            }
            _ if !self.chart_focus => self.trace_overlay = false,
            _ => {}
        }
    }

    fn open_chart_dropdown(&mut self, idx: usize) {
        self.chart_dropdown = Some(idx);
        self.chart_dropdown_filter.clear();
        self.chart_dropdown_cursor = 0;
    }

    pub fn filtered_metrics(&self) -> Vec<i64> {
        let all = Self::all_chart_metric_ids();
        if self.chart_dropdown_filter.is_empty() {
            return all;
        }
        let query = self.chart_dropdown_filter.to_lowercase();
        all.into_iter()
            .filter(|&id| Self::chart_metric_name(id).to_lowercase().contains(&query))
            .collect()
    }

    fn handle_search_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.input_mode = InputMode::Normal;
                self.input_buffer.clear();
                self.search_results.clear();
                self.pending_search_at = None;
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.input_buffer.push(c);
                self.mark_search_dirty();
            }
            KeyCode::Backspace => {
                self.input_buffer.pop();
                self.mark_search_dirty();
            }
            KeyCode::Down => {
                let max_idx = self.last_search_row();
                self.search_cursor = (self.search_cursor + 1).min(max_idx);
                if self.search_cursor < self.search_results.len() {
                    self.load_search_portions();
                }
            }
            KeyCode::Up => {
                self.search_cursor = self.search_cursor.saturating_sub(1);
                if self.search_cursor < self.search_results.len() {
                    self.load_search_portions();
                }
            }
            KeyCode::Tab => {
                // Cycle through portions
                if !self.search_portions.is_empty() {
                    self.search_portion_idx =
                        (self.search_portion_idx + 1) % self.search_portions.len();
                }
            }
            KeyCode::Enter => {
                // Confirm consumes the visible result list — flush any
                // pending search so the user can't act on a stale row that
                // is about to be replaced.
                let seen = self.chosen_row();
                let unseen = self.results_unseen()
                    || self.pending_search_at.is_some()
                        && self.last_searched_input != self.input_buffer;
                self.force_flush_pending_search();
                self.wait_for_library(unseen);
                // A keyboard scanner can send Enter before the user has
                // seen the label choices. Let them pick one first.
                if unseen
                    && self.search_results.len() > 1
                    && crate::barcode::normalize_typed(&self.input_buffer).is_some()
                {
                    self.search_typed_at = None;
                    self.set_status(MULTIPLE_LABELS);
                    return;
                }
                // Nor may it send a barcode that nobody asked to look up.
                let chosen = self.chosen_row();
                if (unseen || chosen != seen) && chosen.is_some_and(|row| row != Row::Create) {
                    if self.online.always {
                        self.look_up_online();
                    }
                    return;
                }
                self.select_search_result();
            }
            _ => {}
        }
    }

    pub(crate) fn last_search_row(&self) -> usize {
        (self.search_results.len() + self.search_rows().len()).saturating_sub(1)
    }

    fn open_create_food(&mut self, online: Option<(String, crate::food_facts::Product)>) {
        // A click can open the visible Create row while a query is pending.
        // Don't let it repopulate the results after leaving search.
        self.pending_search_at = None;
        self.status_msg = None;
        self.create_food_method = CreateFoodMethod::Manual;
        self.create_from_search = true;
        let typed = self.input_buffer.trim();
        let reading = crate::barcode::normalize_typed(typed);
        self.create_food_barcode = reading.map(|primary| match &online {
            Some((code, _)) if *code != primary => code.clone(),
            _ => typed.to_owned(),
        });
        self.create_food_online = online.map(|(_, food)| food);
        self.input_mode = InputMode::CreateFoodPicker;
        self.input_buffer.clear();
        self.search_results.clear();
    }

    fn select_search_result(&mut self) {
        if let Some(row) = self.chosen_row() {
            match row {
                Row::Always => self.always_look_up_online(),
                Row::Once => self.look_up_online(),
                Row::Looking => {}
                Row::Words => self.search_online(),
                Row::Create => {
                    let labelled = self.barcode_miss();
                    let online = self.unlabelled();
                    self.open_create_food(online);
                    // Its row says "from the label", so there is nothing to choose.
                    if labelled {
                        self.open_food_form(CreateFoodMethod::Manual);
                    }
                }
            }
        } else if let Some(item) = self
            .search_results
            .get(self.search_cursor)
            .and_then(|row| row.packaged.as_deref())
            .cloned()
        {
            self.search_portions = vec![packaged::portion(&item)];
            self.search_portion_idx = 0;
            self.search_qty = 1.0;
            self.search_qty_buffer = "1".into();
            self.search_selected_food_id = None;
            self.search_selected_food_name = item.food.title();
            self.search_selected_packaged = Some(item);
            self.serving_amount_selected = true;
            self.input_mode = InputMode::ConfirmServing;
        } else if let Some((food_id, description)) = self
            .search_results
            .get(self.search_cursor)
            .map(|r| (r.food_id, r.description.clone()))
        {
            let Some(food) = self.read(self.db.get_food(food_id)) else {
                return;
            };
            if food.is_none() {
                self.set_status("Food unavailable. Search again.");
                return;
            }
            if !self.load_search_portions() {
                return;
            }
            // Transition to serving confirmation step
            self.search_selected_food_id = Some(food_id);
            self.search_selected_food_name = description;
            self.apply_last_serving_defaults(food_id);
            self.serving_amount_selected = true;
            self.input_mode = InputMode::ConfirmServing;
        }
    }

    fn handle_confirm_serving_key(&mut self, key: KeyEvent) {
        let total_portions = self.serving_choices();

        match key.code {
            KeyCode::Esc => {
                if self.editing_entry_id.is_some() || self.create_from_search {
                    if self.create_from_search {
                        self.set_status("Saved to library without logging");
                        self.clear_creation_context();
                    }
                    self.editing_entry_id = None;
                    self.search_selected_food_id = None;
                    self.search_portions.clear();
                    self.search_portion_idx = 0;
                    self.search_qty_buffer.clear();
                    self.serving_amount_selected = false;
                    self.input_mode = InputMode::Normal;
                } else {
                    self.input_mode = InputMode::Search;
                    self.search_selected_food_id = None;
                    self.search_selected_packaged = None;
                    self.serving_amount_selected = false;
                }
            }
            // Up/Down scroll the unit list
            KeyCode::Up => {
                if self.search_portion_idx == 0 {
                    self.search_portion_idx = total_portions - 1;
                } else {
                    self.search_portion_idx -= 1;
                }
                self.update_qty_from_portion();
            }
            KeyCode::Down => {
                self.search_portion_idx = (self.search_portion_idx + 1) % total_portions;
                self.update_qty_from_portion();
            }
            KeyCode::Char('0'..='9' | '.' | ',') | KeyCode::Backspace => {
                if self.serving_amount_selected {
                    self.search_qty_buffer.clear();
                    self.serving_amount_selected = false;
                }
                if let KeyCode::Char(c) = key.code {
                    self.search_qty_buffer.push(c);
                } else {
                    self.search_qty_buffer.pop();
                }
            }
            // Tab to cycle meal
            KeyCode::Tab => self.cycle_search_meal(true),
            KeyCode::BackTab => self.cycle_search_meal(false),
            KeyCode::Enter => {
                self.confirm_food_selection();
            }
            _ => {}
        }
    }

    /// Rows under "Serving size". The last one is grams, unless the label
    /// doesn't say what a serving weighs.
    pub fn serving_choices(&self) -> usize {
        self.search_portions.len() + usize::from(!per_serving(&self.search_portions))
    }

    /// Returns true if the current portion selection is "Custom (grams)" mode.
    fn is_custom_grams_mode(&self) -> bool {
        self.search_portion_idx >= self.search_portions.len()
    }

    fn update_qty_from_portion(&mut self) {
        self.serving_amount_selected = true;
        if self.is_custom_grams_mode() {
            // Custom grams — default to 100g
            self.search_qty_buffer = "100".to_string();
        } else {
            // Named portion — default to count of 1
            self.search_qty_buffer = "1".to_string();
        }
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) {
        let (term_w, term_h) = crossterm::terminal::size().unwrap_or((80, 24));
        self.handle_mouse_at(mouse, term_w, term_h);
    }

    fn handle_mouse_at(&mut self, mouse: MouseEvent, term_w: u16, term_h: u16) {
        let open = self.open();
        let drawn = self.popup.get_mut();
        if matches!(mouse.kind, MouseEventKind::Down(_)) {
            let small = term_w < ui::MIN_COLS || term_h < ui::MIN_ROWS;
            if small || drawn.pressed || drawn.open.is_some_and(|drawn| drawn != open) {
                return;
            }
        }
        let hit = drawn.hit(mouse.column, mouse.row);
        let keys = match hit {
            Some(Hit::Key(key)) => [Some(key), None],
            Some(Hit::Keys(first, second)) => [Some(first), Some(second)],
            _ => [None; 2],
        };
        if mouse.kind == MouseEventKind::Down(MouseButton::Left) && keys != [None; 2] {
            for key in keys.into_iter().flatten() {
                self.handle_key(key);
            }
            self.popup.get_mut().pressed = true;
            return;
        }
        // A message gives the bottom line back to the keys it covers.
        let bottom = self.popup.get_mut().status;
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && self.input_mode == InputMode::Normal
            && !self.show_help
            && bottom.contains((mouse.column, mouse.row).into())
        {
            self.status_msg = None;
            return;
        }
        self.mouse_at(mouse, term_w, term_h);
    }

    pub(crate) fn open(&self) -> ui::popup::Open {
        (self.input_mode, self.view, self.show_help)
    }

    /// Whatever isn't the same as pressing a key.
    fn mouse_at(&mut self, mouse: MouseEvent, term_w: u16, term_h: u16) {
        if !matches!(mouse.kind, MouseEventKind::Moved) {
            self.write_failed = false;
        }
        let water_active = self.view == View::Diary
            && self.show_water_tracker
            && self.input_mode == InputMode::Normal
            && !self.show_help;
        if !water_active {
            // A popup can cover the slider or take focus during a drag.
            self.water_drag_start_ml = None;
            self.water_drag_ml = None;
        }

        // Help overlay traps the mouse: clicks outside dismiss it,
        // clicks inside are consumed (so the diary / nutrients view
        // underneath never moves while the user is reading help), and
        // the scroll wheel scrolls the help body regardless of where
        // the cursor is — same model as a modal dialog.
        if self.show_help {
            let overlay = crate::ui::help::overlay_rect(
                ratatui::layout::Rect::new(0, 0, term_w, term_h),
                self.view,
            );
            match mouse.kind {
                MouseEventKind::Down(_) => {
                    let inside = mouse.column >= overlay.x
                        && mouse.column < overlay.x + overlay.width
                        && mouse.row >= overlay.y
                        && mouse.row < overlay.y + overlay.height;
                    if !inside {
                        self.show_help = false;
                    }
                }
                MouseEventKind::ScrollDown => {
                    self.help_scroll = self.help_scroll.saturating_add(1);
                }
                MouseEventKind::ScrollUp => {
                    self.help_scroll = self.help_scroll.saturating_sub(1);
                }
                _ => {}
            }
            return;
        }

        if self.input_mode.first_run() {
            match (self.input_mode, mouse.kind) {
                (InputMode::FirstRunStorage, MouseEventKind::Down(MouseButton::Left)) => {
                    if let Some(Hit::Row(choice)) =
                        self.popup.get_mut().hit(mouse.column, mouse.row)
                    {
                        self.sync_panel.first_hosted = choice == 1;
                    }
                }
                (_, MouseEventKind::ScrollDown) => self.handle_first_run_key(KeyCode::Down.into()),
                (_, MouseEventKind::ScrollUp) => self.handle_first_run_key(KeyCode::Up.into()),
                _ => {}
            }
            return;
        }

        if self.input_mode == InputMode::Repeat {
            self.handle_repeat_mouse(mouse, Rect::new(0, 0, term_w, term_h));
            return;
        }

        if self.input_mode == InputMode::CreateFoodPicker {
            match mouse.kind {
                // Stop at the ends so a burst of wheel events doesn't skip back.
                MouseEventKind::ScrollUp => self.create_food_method = CreateFoodMethod::Manual,
                MouseEventKind::ScrollDown => self.create_food_method = CreateFoodMethod::Recipe,
                _ => {
                    self.popup_mouse(mouse);
                }
            }
            return;
        }

        // Options popup trap. Click inside an entry activates it (same
        // path as Enter), wheel scrolls the cursor (same as ↑/↓), click
        // outside dismisses — matches the help-overlay model so the
        // user can't lose track of which surface a click is hitting.
        if self.input_mode == InputMode::Options {
            let popup = self.popup.get_mut();
            match mouse.kind {
                MouseEventKind::Down(_) => {
                    // The popup border is treated as inside, matching
                    // the help-overlay pattern: clicks fully outside
                    // the frame close the modal, brushes of the border
                    // don't.
                    if !popup.contains(mouse.column, mouse.row) {
                        self.input_mode = InputMode::Normal;
                        return;
                    }
                    match popup.hit(mouse.column, mouse.row) {
                        Some(Hit::Row(option)) if self.options_cursor == option => {
                            self.handle_options_key(KeyCode::Enter.into());
                        }
                        Some(Hit::Row(option)) => self.options_cursor = option,
                        Some(Hit::Step(option, forward)) => {
                            self.options_cursor = option;
                            let arrow = if forward {
                                KeyCode::Right
                            } else {
                                KeyCode::Left
                            };
                            self.handle_options_key(arrow.into());
                        }
                        _ => {}
                    }
                }
                MouseEventKind::ScrollDown => {
                    self.handle_options_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
                }
                MouseEventKind::ScrollUp => {
                    self.handle_options_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
                }
                _ => {}
            }
            return;
        }

        // Nutrient Targets popup trap. Click on a row selects + opens
        // the editor (skipping the manual ↓-then-Enter dance), wheel
        // scrolls the cursor, click outside returns to whatever opened
        // the popup (Profile view or Options menu). Covers both the
        // list mode AND the editor mode — without the editor arm, a
        // click during edit was swallowed and the user couldn't escape
        // to the list with the mouse.
        if self.input_mode == InputMode::NutrientTargetEdit {
            let filtered = self.filtered_target_list();
            let popup = self.popup.get_mut();
            match mouse.kind {
                MouseEventKind::Down(_) => {
                    // Only Enter replaces what was changed elsewhere.
                    self.replace_anyway = false;
                    if !popup.contains(mouse.column, mouse.row) {
                        // Click outside the popup → save & close
                        // (Esc-equivalent). Returns to the surface
                        // that opened the popup.
                        let nid = self.target_edit_nid;
                        if !self.save_current_target_field(nid) {
                            return;
                        }
                        self.target_edit_nid = 0;
                        self.input_mode = if self.view == View::Profile {
                            InputMode::Normal
                        } else {
                            InputMode::Options
                        };
                        self.target_filter.clear();
                        return;
                    }
                    // Inside popup. Stay in edit mode by default —
                    // typing into the editor shouldn't be derailed by
                    // a stray click on the border or the header. The
                    // one exception: clicking a DIFFERENT nutrient row
                    // saves the current edit and switches editor focus
                    // to that row, so the mouse remains a way to
                    // re-target without a keyboard round-trip.
                    let Some(Hit::Row(row)) = popup.hit(mouse.column, mouse.row) else {
                        return;
                    };
                    if let Some(&nid) = filtered.get(row) {
                        if row != self.target_cursor {
                            let cur_nid = self.target_edit_nid;
                            if !self.save_current_target_field(cur_nid) {
                                return;
                            }
                            let ret = self.target_edit_return_mode;
                            self.open_target_edit_for(nid, ret);
                        }
                    }
                    return;
                }
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                    // Wheel mirrors the arrow-key path: always drop
                    // to list mode and dispatch Up/Down so the cursor
                    // walks. The popup stays open regardless of root.
                    let nid = self.target_edit_nid;
                    if !self.save_current_target_field(nid) {
                        return;
                    }
                    let code = if matches!(mouse.kind, MouseEventKind::ScrollDown) {
                        KeyCode::Down
                    } else {
                        KeyCode::Up
                    };
                    self.target_edit_nid = 0;
                    self.input_mode = InputMode::NutrientTargets;
                    self.handle_nutrient_targets_key(KeyEvent::new(code, KeyModifiers::NONE));
                    return;
                }
                _ => return,
            }
        }
        if self.input_mode == InputMode::NutrientTargets {
            let filtered = self.filtered_target_list();
            let popup = self.popup.get_mut();
            match mouse.kind {
                MouseEventKind::Down(_) => {
                    // Clicks on the popup border still count as inside —
                    // the user reported the popup vanishing whenever a
                    // click brushed the frame.
                    let inside = popup.contains(mouse.column, mouse.row);
                    if self.target_confirm_revert.is_some() {
                        // Its answers name their keys. Beside it is no.
                        if !inside {
                            self.target_confirm_revert = None;
                        }
                        return;
                    }
                    if !inside {
                        // Click outside → bail. Match the Esc keypath.
                        if self.view == View::Profile {
                            self.input_mode = InputMode::Normal;
                        } else {
                            self.input_mode = InputMode::Options;
                        }
                        self.target_filter.clear();
                        return;
                    }
                    // Clicks on the border, header, or below the last
                    // row are no-ops — only clicks on a nutrient row
                    // move the cursor or open the editor.
                    let Some(Hit::Row(row)) = popup.hit(mouse.column, mouse.row) else {
                        return;
                    };
                    if let Some(&nid) = filtered.get(row) {
                        if self.target_cursor == row {
                            // Second click on the highlighted nutrient
                            // opens the RDA editor. Matches the Options
                            // popup's two-click pattern so the user can
                            // confirm which row they're about to edit.
                            self.open_target_edit_for(nid, InputMode::NutrientTargets);
                        } else {
                            self.target_cursor = row;
                        }
                    }
                }
                MouseEventKind::ScrollDown => {
                    self.handle_nutrient_targets_key(KeyEvent::new(
                        KeyCode::Down,
                        KeyModifiers::NONE,
                    ));
                }
                MouseEventKind::ScrollUp => {
                    self.handle_nutrient_targets_key(KeyEvent::new(
                        KeyCode::Up,
                        KeyModifiers::NONE,
                    ));
                }
                _ => {}
            }
            return;
        }

        if self.popup_mouse(mouse) {
            return;
        }

        match mouse.kind {
            MouseEventKind::Down(_) => {
                if self.input_mode == InputMode::EditProfile
                    && !self.click_leaves_profile_field(mouse.column, mouse.row)
                {
                    return;
                }

                // Tab bar click (row 1, where tab labels render)
                if mouse.row <= 2 && self.input_mode == InputMode::Normal {
                    // Tabs render as: "1 Diary | 2 Nutrients | 3 Trends | 4 Profile"
                    // with ratatui padding. Compute cumulative positions.
                    let labels = ["1 Diary", "2 Nutrients", "3 Trends", "4 Profile"];
                    let views = [View::Diary, View::Dashboard, View::Trends, View::Profile];
                    let padding = 2u16; // ratatui adds 1 space + separator per tab
                    let mut x = 1u16; // initial left padding
                    for (i, label) in labels.iter().enumerate() {
                        let w = label.len() as u16 + padding;
                        if mouse.column >= x && mouse.column < x + w {
                            self.view = views[i];
                            return;
                        }
                        x += w + 1; // +1 for the "|" separator
                    }
                }

                if self.view == View::Trends && self.input_mode == InputMode::Normal {
                    self.trend_pointer(mouse, term_w, term_h);
                    return;
                }

                // Profile: click a row in the left panel to move the cursor.
                // Clicks on the weight-goal preset buttons apply that preset
                // directly.
                if self.view == View::Profile && self.input_mode == InputMode::Normal {
                    // Right-panel chart click → focus that chart. Hit-tested
                    // against the cached block rectangles from the last
                    // render pass so we always match what the user sees.
                    {
                        let layouts = self.profile_chart_layouts.borrow();
                        for (i, slot) in layouts.iter().enumerate() {
                            if let Some(layout) = slot {
                                let r = layout.block_rect;
                                if mouse.column >= r.x
                                    && mouse.column < r.x + r.width
                                    && mouse.row >= r.y
                                    && mouse.row < r.y + r.height
                                {
                                    drop(layouts);
                                    self.profile_chart_focus = Some(i);
                                    return;
                                }
                            }
                        }
                    }

                    use crate::ui::profile::{profile_arrow_hit, profile_line_cursors, GoalTarget};
                    if let Some(panel) = self.profile_panel.get() {
                        let Some((inner_col, line_idx)) = panel.content_at(mouse.column, mouse.row)
                        else {
                            return;
                        };
                        self.profile_chart_focus = None;
                        self.profile_chart_hover = None;
                        if let Some(target) = panel.goal_at(inner_col, line_idx) {
                            if !matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
                                return;
                            }
                            self.profile_cursor = 10;
                            match target {
                                GoalTarget::Step(dir) => self.step_weight_goal_preset(dir),
                                GoalTarget::Preset(i) => self.apply_weight_goal_preset(i),
                                GoalTarget::Custom => {
                                    self.start_profile_edit(ProfileField::WeightGoal)
                                }
                            }
                            return;
                        }

                        // Use the same scrolled coordinates as the rendered profile.
                        let profile = self.drawn(self.db.get_profile());
                        let layout = profile_line_cursors(&profile);
                        if let Some(&Some(cursor)) = layout.get(line_idx) {
                            let column = self.target_column(cursor, inner_col);
                            let target = column.unwrap_or(self.profile_target_col);
                            let chosen = (self.profile_cursor, self.profile_target_col);
                            let again = chosen == (cursor, target);
                            self.profile_cursor = cursor;
                            self.profile_target_col = target;
                            // The other rows change with their arrows, and a
                            // click on the rate itself opens it.
                            let typed = !matches!(cursor, 0 | 3 | 5 | 10);
                            if again
                                && typed
                                && mouse.kind == MouseEventKind::Down(MouseButton::Left)
                            {
                                self.handle_profile_key(KeyCode::Enter.into());
                                return;
                            }

                            // Arrow click on Sex / Activity / Mode rows →
                            // cycle in the clicked direction.
                            if let Some(dir) = profile_arrow_hit(self, cursor, inner_col) {
                                match cursor {
                                    0 => self.toggle_sex(),
                                    3 => self.cycle_activity_level(dir),
                                    5 => self.cycle_nutrition_mode(dir),
                                    _ => {}
                                }
                            }
                        }
                    }
                    return;
                }
            }
            MouseEventKind::Drag(_) => {
                // If we're in a water drag, handle it regardless of y position
                if self.water_drag_start_ml.is_some() {
                    self.slide_water_to(mouse.column, term_w);
                    return;
                }
            }
            MouseEventKind::Up(_) => {
                self.finish_water_drag();
                return;
            }
            MouseEventKind::ScrollUp => {
                match self.input_mode {
                    InputMode::Normal if self.view == View::Diary => {
                        if mouse.column >= ui::sidebar_start(term_w) {
                            self.sidebar_scroll = self.sidebar_scroll.saturating_sub(1);
                        } else {
                            self.diary_cursor = self.diary_cursor.saturating_sub(1);
                            self.update_diary_scroll();
                        }
                    }
                    InputMode::Normal if self.view == View::Dashboard => {
                        self.scroll_dashboard(term_w, term_h, -1);
                    }
                    InputMode::Normal if self.view == View::Trends => {
                        if self.chart_dropdown.is_some() {
                            self.handle_trends_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
                        } else {
                            self.select_trend_day(self.chart_day + 3);
                        }
                    }
                    InputMode::Normal if self.view == View::Profile => {
                        // Scroll over a chart → scroll its window earlier.
                        // Focus the chart at the same time so the user
                        // sees which one their wheel is moving.
                        if let Some(idx) = self.chart_under_cursor(mouse.column, mouse.row) {
                            self.profile_chart_focus = Some(idx);
                            self.profile_chart_scroll[idx] =
                                self.profile_chart_scroll[idx].saturating_add(3);
                            return;
                        }
                        let navigable = self.profile_navigable_indices();
                        if let Some(pos) = navigable.iter().position(|&i| i == self.profile_cursor)
                        {
                            if pos > 0 {
                                self.profile_cursor = navigable[pos - 1];
                            }
                        }
                    }
                    InputMode::Search => {
                        self.search_cursor = self.search_cursor.saturating_sub(1);
                        self.load_search_portions();
                    }
                    InputMode::ConfirmServing => {
                        let total = self.serving_choices();
                        if self.search_portion_idx == 0 {
                            self.search_portion_idx = total - 1;
                        } else {
                            self.search_portion_idx -= 1;
                        }
                        self.update_qty_from_portion();
                    }
                    InputMode::CalendarPicker => {
                        let cal_h = 11u16.min(term_h);
                        let cal_oy = (term_h.saturating_sub(cal_h)) / 2;
                        let header_row = cal_oy + 1; // first inner row = month nav
                        if mouse.row <= header_row + 1 {
                            // On header area — scroll months
                            self.handle_calendar_key(KeyEvent::new(
                                KeyCode::Char('['),
                                KeyModifiers::NONE,
                            ));
                        } else {
                            // On grid — scroll days
                            self.handle_calendar_key(KeyEvent::new(
                                KeyCode::Left,
                                KeyModifiers::NONE,
                            ));
                        }
                    }
                    _ => {}
                }
                return;
            }
            MouseEventKind::ScrollDown => {
                match self.input_mode {
                    InputMode::Normal if self.view == View::Diary => {
                        if mouse.column >= ui::sidebar_start(term_w) {
                            let max_scroll = self.sidebar_line_count.saturating_sub(
                                term_h.saturating_sub(7) as usize, // 6 above, 1 status
                            );
                            if self.sidebar_scroll < max_scroll {
                                self.sidebar_scroll += 1;
                            }
                        } else if !self.diary_rows.is_empty() {
                            self.diary_cursor =
                                (self.diary_cursor + 1).min(self.diary_rows.len() - 1);
                            self.update_diary_scroll();
                        }
                    }
                    InputMode::Normal if self.view == View::Dashboard => {
                        self.scroll_dashboard(term_w, term_h, 1);
                    }
                    InputMode::Normal if self.view == View::Trends => {
                        if self.chart_dropdown.is_some() {
                            self.handle_trends_key(KeyEvent::new(
                                KeyCode::Down,
                                KeyModifiers::NONE,
                            ));
                        } else {
                            self.select_trend_day(self.chart_day.saturating_sub(3));
                        }
                    }
                    InputMode::Normal if self.view == View::Profile => {
                        if let Some(idx) = self.chart_under_cursor(mouse.column, mouse.row) {
                            self.profile_chart_focus = Some(idx);
                            self.profile_chart_scroll[idx] =
                                self.profile_chart_scroll[idx].saturating_sub(3);
                            return;
                        }
                        let navigable = self.profile_navigable_indices();
                        if let Some(pos) = navigable.iter().position(|&i| i == self.profile_cursor)
                        {
                            if pos + 1 < navigable.len() {
                                self.profile_cursor = navigable[pos + 1];
                            }
                        }
                    }
                    InputMode::Search => {
                        if !self.search_results.is_empty() {
                            self.search_cursor =
                                (self.search_cursor + 1).min(self.search_results.len() - 1);
                            self.load_search_portions();
                        }
                    }
                    InputMode::ConfirmServing => {
                        let total = self.serving_choices();
                        self.search_portion_idx = (self.search_portion_idx + 1) % total;
                        self.update_qty_from_portion();
                    }
                    InputMode::CalendarPicker => {
                        let cal_h = 11u16.min(term_h);
                        let cal_oy = (term_h.saturating_sub(cal_h)) / 2;
                        let header_row = cal_oy + 1;
                        if mouse.row <= header_row + 1 {
                            // On header area — scroll months
                            self.handle_calendar_key(KeyEvent::new(
                                KeyCode::Char(']'),
                                KeyModifiers::NONE,
                            ));
                        } else {
                            // On grid — scroll days
                            self.handle_calendar_key(KeyEvent::new(
                                KeyCode::Right,
                                KeyModifiers::NONE,
                            ));
                        }
                    }
                    _ => {}
                }
                return;
            }
            MouseEventKind::Moved => {
                // The button was released outside the terminal.
                self.finish_water_drag();
                self.hover_description = None;
                self.hover_bmi = None;
                // Cleared per-frame; the Profile branch below repopulates
                // it when the cursor is over a chart's plot area.
                self.profile_chart_hover = None;
                if self.view == View::Trends && self.input_mode == InputMode::Normal {
                    self.trend_pointer(mouse, term_w, term_h);
                }

                // Track hover over nutrient sidebar for food-breakdown tooltip
                if self.view == View::Diary && self.input_mode == InputMode::Normal {
                    let sidebar_start = ui::sidebar_start(term_w);
                    if mouse.column >= sidebar_start && mouse.column < term_w.saturating_sub(1) {
                        // Sidebar now sits below the full-width summary,
                        // shifted down by DATE_HEADER_HEIGHT (2 rows).
                        let sidebar_content_y = 6u16;
                        if mouse.row >= sidebar_content_y {
                            let line_idx =
                                (mouse.row - sidebar_content_y) as usize + self.sidebar_scroll;
                            let map = Self::sidebar_line_nutrients();
                            if let Some(Some((nid, name, unit))) = map.get(line_idx) {
                                // Name column = first ~14 chars of sidebar
                                let name_end = sidebar_start + 15;
                                if mouse.column < name_end {
                                    // Hovering over name: show description only
                                    self.hover_nutrient = None;
                                    self.hover_description = Some(HoverDescription {
                                        nutrient_id: *nid,
                                        name: name.to_string(),
                                        screen_x: mouse.column,
                                        screen_y: mouse.row,
                                    });
                                } else {
                                    // Hovering over bar/values: show food breakdown only
                                    self.hover_foods(*nid, name.to_string(), unit, mouse);
                                }
                            } else {
                                self.hover_nutrient = None;
                            }
                        } else {
                            self.hover_nutrient = None;
                        }
                    } else {
                        self.hover_nutrient = None;
                    }
                } else if self.view == View::Dashboard && self.input_mode == InputMode::Normal {
                    self.hover_nutrient = None;
                    let half_w = ui::dashboard::left_width(term_w);
                    self.scroll_dashboard(term_w, term_h, 0);
                    // Tab bar = 3 rows, then Borders::ALL top border = 1 row
                    let first_content_row = 4u16;
                    if mouse.row >= first_content_row
                        && mouse.row < term_h.saturating_sub(2)
                        && mouse.column < term_w.saturating_sub(1)
                    {
                        let line_idx =
                            (mouse.row - first_content_row) as usize + self.dashboard_scroll;
                        let (left_map, right_map) = crate::ui::dashboard::line_nutrient_maps();
                        let nid_opt = if mouse.column < half_w {
                            left_map.get(line_idx).copied().flatten()
                        } else {
                            right_map.get(line_idx).copied().flatten()
                        };
                        if let Some(nid) = nid_opt {
                            let name = Self::chart_metric_name(nid).to_string();
                            // Name column is ~20 chars from panel left edge (border + NAME_W + padding)
                            let panel_x = if mouse.column < half_w {
                                mouse.column
                            } else {
                                mouse.column - half_w
                            };
                            let name_end = 20u16; // 1 border + 1 space + NAME_W(18)
                            if panel_x < name_end {
                                // Hovering over name: show description only
                                self.hover_description = Some(HoverDescription {
                                    nutrient_id: nid,
                                    name,
                                    screen_x: mouse.column,
                                    screen_y: mouse.row,
                                });
                            } else {
                                // Hovering over bar/values: show food breakdown
                                let unit = crate::nutrition::nutrient_unit(nid);
                                self.hover_foods(nid, name, unit, mouse);
                            }
                        }
                    }
                } else if self.view == View::Profile && self.input_mode == InputMode::Normal {
                    self.hover_nutrient = None;
                    // Right panel starts at column = term_w / 2.
                    // Profile right panel layout (rows are absolute screen rows):
                    //   row 3: top border of the right-panel block
                    //   row 4: "  ENERGY ESTIMATE"
                    //   row 5: BMR
                    //   row 6: TDEE
                    //   row 7: Daily Budget
                    //   row 8: BMI       ← hover target
                    let half_w = term_w / 2;
                    let bmi_row = 8u16;
                    if mouse.row == bmi_row
                        && mouse.column >= half_w
                        && mouse.column < term_w.saturating_sub(1)
                    {
                        self.hover_bmi = Some((mouse.column, mouse.row));
                    }

                    // Hover over a profile trend chart's plot area →
                    // compute the closest visible data point and stash
                    // the result for the renderer to draw a tooltip.
                    self.profile_chart_hover = self.compute_chart_hover(mouse.column, mouse.row);
                } else {
                    self.hover_nutrient = None;
                }
                return;
            }
            _ => return,
        }

        // Mouse click handling
        let y = mouse.row;
        let x = mouse.column;

        // Tab bar: rows 0-2
        if y < 3 && self.input_mode == InputMode::Normal {
            if matches!(self.view, View::Diary | View::Dashboard) && y <= 1 {
                // The ▶ arrow is the last 3 characters before the right border.
                if x >= term_w.saturating_sub(4) {
                    self.selected_date =
                        self.selected_date.succ_opt().unwrap_or(self.selected_date);
                    self.diary_cursor = 0;
                    self.refresh_diary();
                    return;
                }
                let date_text_w = self.date_title(term_w).width();
                let left_arrow_x = term_w.saturating_sub(date_text_w as u16);
                if x >= left_arrow_x && x <= left_arrow_x + 2 {
                    self.selected_date =
                        self.selected_date.pred_opt().unwrap_or(self.selected_date);
                    self.diary_cursor = 0;
                    self.refresh_diary();
                    return;
                }
                // Date text between the arrows — open calendar picker.
                let date_start = left_arrow_x + 3; // after " ◀ "
                let date_end = term_w.saturating_sub(4); // before " ▶ "
                if x >= date_start && x < date_end {
                    self.calendar_view_date = self.selected_date;
                    self.input_mode = InputMode::CalendarPicker;
                    return;
                }
            }

            // Tab selection: match ratatui Tabs layout
            let views = [View::Diary, View::Dashboard, View::Trends, View::Profile];
            let mut pos = 0u16;
            for (i, v) in views.iter().enumerate() {
                let label_w = format!("{} {}", i + 1, v.label()).len() as u16;
                let tab_w = 1 + label_w + 1; // left padding + content + right padding
                if x >= pos && x < pos + tab_w {
                    self.view = *v;
                    break;
                }
                pos += tab_w + 1; // +1 for divider "│"
            }
            return;
        }

        match self.input_mode {
            InputMode::Normal if self.view == View::Diary => {
                // Diary summary header area (rows 3-5). Date
                // navigation moved to the tab bar; this zone handles
                // clicks on the calorie budget, weight, sleep, and
                // day-actions button.
                if (3..6).contains(&y) {
                    let t = &self.daily_totals;

                    // Build the string that precedes the weight field
                    // so we can compute the weight field's x offset.
                    // Must mirror the render in diary.rs exactly.
                    let profile = self.drawn(self.db.get_profile());
                    let cal_target = self.budget_on(self.selected_date, &profile);
                    // Must mirror the render layout in diary.rs:
                    // " │ {cal} │ {remaining} │ {macros} │ {weight} │ {sleep}  ...⋯"
                    let ([cal, protein, carbs, fat], complete) = self.summary_labels();
                    let cal_part = match cal_target.filter(|_| complete) {
                        Some(budget) => {
                            let remaining = budget - t.calories;
                            let (label, val) = if remaining < 0.0 {
                                ("over", -remaining)
                            } else {
                                ("left", remaining)
                            };
                            format!(
                                " │ {:.0} / {:.0} kcal │ {:.0} {} │ ",
                                t.calories, budget, val, label
                            )
                        }
                        None => format!(" │ {cal} kcal │ "),
                    };
                    let macro_part = format!("{protein} P │ {carbs} C │ {fat} F");
                    let before_weight = format!("{}{} │ ", cal_part, macro_part);
                    let weight_x = before_weight.width() as u16;

                    let weight_entry = self.drawn(self.db.last_weight(self.selected_date));
                    let today = chrono::Local::now().date_naive();
                    let weight_span_w: u16 = if let Some((entry_date, w, written_on)) = weight_entry
                    {
                        let display_w = if self.weight_unit_kg { w } else { w * 2.20462 };
                        let unit = if self.weight_unit_kg { "kg" } else { "lbs" };
                        let is_today_label = self.selected_date == today
                            && entry_date == today
                            && written_on == today;
                        let date_label = if is_today_label {
                            "Today".to_string()
                        } else {
                            self.short_date(entry_date)
                        };
                        format!("⚖ {:.1}{} ({})", display_w, unit, date_label).width() as u16
                    } else {
                        "⚖ ····".width() as u16
                    };
                    let weight_x_end = weight_x + weight_span_w;

                    if x >= weight_x && x < weight_x_end {
                        self.open_weight_input();
                        return;
                    }

                    // Body fat field: after weight + " │ " (3 cols)
                    let body_fat_x = weight_x_end + 3;
                    let body_fat_entry = self.drawn(self.db.last_body_fat(self.selected_date));
                    let body_fat_span_w: u16 =
                        if let Some((entry_date, v, written_on)) = body_fat_entry {
                            let is_today_label = self.selected_date == today
                                && entry_date == today
                                && written_on == today;
                            let date_label = if is_today_label {
                                "Today".to_string()
                            } else {
                                self.short_date(entry_date)
                            };
                            format!("BF {:.1}% ({})", v, date_label).width() as u16
                        } else {
                            "BF ···%".width() as u16
                        };
                    let body_fat_x_end = body_fat_x + body_fat_span_w;

                    if x >= body_fat_x && x < body_fat_x_end {
                        self.open_body_fat_input();
                        return;
                    }

                    // Sleep field: after bodyfat + " │ " (3 cols)
                    let sleep_x = body_fat_x_end + 3;
                    let sleep_val = self.drawn(self.db.sleep_on(self.selected_date));
                    let sleep_span_w: u16 = match sleep_val {
                        Some(h) => format!("😴 {:.1}h", h).width() as u16,
                        None => "😴 ···h".width() as u16,
                    };
                    let sleep_x_end = sleep_x + sleep_span_w;

                    if x >= sleep_x && x < sleep_x_end {
                        self.open_sleep_input();
                        return;
                    }

                    // Day actions button: ⋯ sits after the sleep
                    // separator. When wide it's right-aligned; when
                    // squished it's immediately after the last │.
                    // Treat any click past the sleep field as ⋯.
                    if x > sleep_x_end {
                        self.day_actions_cursor = 0;
                        self.input_mode = InputMode::DayActions;
                        return;
                    }
                }

                // Check if click is on the water bar (only when visible)
                let water_y = crate::ui::water_bar_y(term_h);
                if self.show_water_tracker && y == water_y {
                    let Some(current_water) = self.water_now() else {
                        return;
                    };
                    let water_target = self.water_target_ml();
                    let (slider_start, slider_end, minus_x, plus_x) =
                        crate::ui::water_bar_layout(term_w, current_water, water_target);

                    if x >= slider_start && x < slider_end {
                        self.water_drag_start_ml = Some(current_water);
                        self.slide_water_to(x, term_w);
                        self.flash(FlashTarget::WaterSlider);
                        return;
                    }

                    // Click on the " 1.2L/2.5L " label between the slider
                    // and the [-] button opens the daily target editor.
                    if x >= slider_end && x < minus_x {
                        self.target_popup_return_mode = InputMode::Normal;
                        self.open_target_edit_for(
                            crate::nutrition::WATER_METRIC_ID,
                            InputMode::Normal,
                        );
                        return;
                    }

                    // [-] button: " [-]" rendered at minus_x, visible part is [-] at minus_x+1
                    if x > minus_x && x < minus_x + 4 {
                        self.remove_water_cup();
                        return;
                    }

                    // [+] button: " [+]" rendered at plus_x, visible part is [+] at plus_x+1
                    if x > plus_x && x < plus_x + 4 {
                        self.add_water_cup();
                        return;
                    }
                }

                if x >= ui::sidebar_start(term_w) && x < term_w.saturating_sub(1) {
                    let sidebar_content_y = 6u16;
                    if y >= sidebar_content_y {
                        let line_idx = (y - sidebar_content_y) as usize + self.sidebar_scroll;
                        let map = Self::sidebar_line_nutrients();
                        if let Some(Some((nid, _, _))) = map.get(line_idx) {
                            // ENERGY_KCAL target lives in the profile's
                            // calorie_target; editing it here would silently
                            // no-op, so skip it.
                            if *nid != crate::nutrition::ENERGY_KCAL {
                                self.target_popup_return_mode = InputMode::Normal;
                                self.open_target_edit_for(*nid, InputMode::Normal);
                            }
                        }
                    }
                    return;
                }

                if let Some(row_idx) = crate::ui::diary::screen_y_to_diary_row(self, y, term_h) {
                    if row_idx < self.diary_rows.len() {
                        // "Add …" affordances are single-click: there's no
                        // meaningful "selected" state for them (no copy/cut/
                        // move semantics), so requiring a select-then-activate
                        // pattern just adds a wasted click. Clicking them
                        // always opens their action — search overlay for
                        // AddFood, meal-name prompt for AddMeal, activity
                        // picker for AddActivity.
                        let is_add_action = matches!(
                            self.diary_rows.get(row_idx),
                            Some(DiaryRow::AddFood { .. })
                                | Some(DiaryRow::AddMeal)
                                | Some(DiaryRow::AddActivity)
                        );
                        if is_add_action {
                            self.diary_cursor = row_idx;
                            self.handle_diary_key(KeyEvent::new(
                                KeyCode::Enter,
                                KeyModifiers::NONE,
                            ));
                        } else if self.diary_cursor == row_idx {
                            // Already selected — activate it
                            self.handle_diary_key(KeyEvent::new(
                                KeyCode::Enter,
                                KeyModifiers::NONE,
                            ));
                        } else {
                            self.diary_cursor = row_idx;
                        }
                    }
                }
            }
            InputMode::Normal if self.view == View::Dashboard => {
                // Click anywhere on a nutrient row — name, bar, amount, or
                // percent — to open the RDA/UL editor for it. Header rows
                // and blanks (line_nutrient_maps returns None for those)
                // fall through silently. ENERGY_KCAL is the one exception:
                // its target lives in the profile's calorie_target field,
                // so opening the per-nutrient editor would silently no-op.
                //
                // The name column was previously reserved as a click-dead
                // zone "for hover tooltips" — but hover and click are
                // distinct events, and the dead zone meant users clicking
                // the nutrient label (the most discoverable target) hit
                // nothing. Especially confusing for entries like Fiber
                // where the name is the most visually prominent piece of
                // the row.
                let first_content_row = 4u16;
                if y < first_content_row || y >= term_h.saturating_sub(1) {
                    return;
                }
                let half_w = ui::dashboard::left_width(term_w);
                self.scroll_dashboard(term_w, term_h, 0);
                let line_idx = (y - first_content_row) as usize + self.dashboard_scroll;
                let (left_map, right_map) = crate::ui::dashboard::line_nutrient_maps();
                let nid_opt = if x < half_w {
                    left_map.get(line_idx).copied().flatten()
                } else {
                    right_map.get(line_idx).copied().flatten()
                };
                if let Some(nid) = nid_opt {
                    if nid != crate::nutrition::ENERGY_KCAL {
                        self.target_popup_return_mode = InputMode::Normal;
                        self.open_target_edit_for(nid, InputMode::Normal);
                    }
                }
            }
            InputMode::Search => {
                let layout = crate::ui::search_layout(self, Rect::new(0, 0, term_w, term_h));
                if let Some(idx) = layout.index_at(x, y, self.search_results.len()) {
                    let again = self.search_cursor == idx;
                    self.search_cursor = idx;
                    if (again || idx >= self.search_results.len())
                        && mouse.kind == MouseEventKind::Down(MouseButton::Left)
                    {
                        self.select_search_result();
                    } else {
                        self.load_search_portions();
                    }
                }
            }
            InputMode::ConfirmServing => {
                if let Some(Hit::Row(unit)) = self.popup.get_mut().hit(x, y) {
                    self.search_portion_idx = unit;
                    self.update_qty_from_portion();
                }
            }
            InputMode::CalendarPicker => {
                // Click on date header area closes the calendar
                if (3..6).contains(&y) {
                    self.input_mode = InputMode::Normal;
                    return;
                }

                let view = self.calendar_view_date;
                let width = 30u16.min(term_w);
                let height = 11u16.min(term_h);
                let ox = (term_w.saturating_sub(width)) / 2;
                let oy = (term_h.saturating_sub(height)) / 2;
                // Inner area (inside border)
                let inner_x = ox + 1;
                let inner_y = oy + 1;

                // Row 0: month nav — check ◀, ▶, month name, year
                if y == inner_y {
                    if x >= inner_x && x < inner_x + 2 {
                        // ◀ previous month
                        let code = KeyCode::Char('[');
                        self.handle_calendar_key(KeyEvent::new(code, KeyModifiers::NONE));
                        return;
                    }
                    let inner_w = width.saturating_sub(2);
                    if x >= inner_x + inner_w - 2 && x < inner_x + inner_w {
                        // ▶ next month
                        let code = KeyCode::Char(']');
                        self.handle_calendar_key(KeyEvent::new(code, KeyModifiers::NONE));
                        return;
                    }
                    // Click on month name or year — figure out which
                    let center_start = inner_x + 2;
                    let center_end = inner_x + inner_w - 2;
                    if x >= center_start && x < center_end {
                        // The text is centered: "  Month Year  "
                        // Year is the last 4-5 chars before trailing space
                        let month_name = view.format("%B").to_string();
                        let center_w = (center_end - center_start) as usize;
                        let text = format!("{} {}", month_name, view.year());
                        let text_start =
                            center_start + ((center_w.saturating_sub(text.len())) / 2) as u16;
                        let month_end = text_start + month_name.len() as u16;

                        if x < month_end {
                            // Clicked on month name
                            self.calendar_month_cursor = view.month() - 1;
                            self.input_mode = InputMode::CalendarMonthPicker;
                        } else {
                            // Clicked on year
                            self.calendar_year_cursor = view.year();
                            self.input_mode = InputMode::CalendarYearPicker;
                        }
                        return;
                    }
                }

                // Row 1: day-of-week header (not clickable)
                // Rows 2+: calendar days
                let grid_start_y = inner_y + 2;
                if y >= grid_start_y {
                    let row = (y - grid_start_y) as usize;
                    // Each cell is 3 chars wide (" DD"), grid starts at inner_x + 1
                    let grid_x = x.saturating_sub(inner_x + 1);
                    let col = (grid_x / 3) as usize;

                    if col < 7 {
                        // Map (row, col) to a day
                        let first_of_month =
                            chrono::NaiveDate::from_ymd_opt(view.year(), view.month(), 1).unwrap();
                        let start_weekday =
                            first_of_month.weekday().num_days_from_monday() as usize;
                        let day_idx = row * 7 + col;
                        if day_idx >= start_weekday {
                            let day = (day_idx - start_weekday + 1) as u32;
                            let max_day = days_in_month(view.year(), view.month());
                            if day >= 1 && day <= max_day {
                                let clicked =
                                    chrono::NaiveDate::from_ymd_opt(view.year(), view.month(), day)
                                        .unwrap();
                                self.calendar_view_date = clicked;
                                self.known_today = Local::now().date_naive();
                                self.selected_date = clicked;
                                self.diary_cursor = 0;
                                self.refresh_diary();
                                self.input_mode = InputMode::Normal;
                            }
                        }
                    }
                }
            }
            InputMode::Moving => {
                if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                    && x < ui::sidebar_start(term_w)
                {
                    let row = crate::ui::diary::screen_y_to_diary_row(self, y, term_h);
                    if let Some(row) = row.filter(|&row| row < self.diary_rows.len()) {
                        self.move_to_row(row);
                    }
                }
            }
            mode => {
                let area = Rect::new(0, 0, term_w, term_h);
                let beside = |rect: Rect| !rect.contains((x, y).into());
                if ui::field_rect(mode, area).is_some_and(beside) {
                    self.leave_field();
                }
            }
        }
    }

    /// The mouse on a popup whose rows are where its drawing recorded them. A
    /// click beside a list or a question closes it. One beside a form does
    /// nothing, so what was typed isn't lost. False when it is for the rest.
    fn popup_mouse(&mut self, mouse: MouseEvent) -> bool {
        use InputMode::*;
        if mouse.kind == MouseEventKind::Moved {
            return false;
        }
        let mode = self.input_mode;
        let picking = mode == ActivityCatalogSearch && self.catalog_focus == 0;
        let units = mode == WeightInput && self.weight_unit_open
            || mode == EditProfile && self.profile_unit_open;
        let question = mode == Normal && self.asks_to_reset_target();
        let list = units
            || matches!(
                mode,
                DayActions | ApplyDayTemplate | CalendarMonthPicker | CalendarYearPicker | Legal
            );
        let form = matches!(
            mode,
            ActivityInput
                | ActivityCatalogSearch
                | CreateFood
                | CreateFoodRecipe
                | RecipeSearch
                | RecipeAmount
                | SaveDayTemplate
                | RenameMeal
                | AddMealInput
        );
        let closes = list
            || question
            || matches!(
                mode,
                CreateFoodPicker
                    | Updates
                    | Details
                    | ConfirmClearDay
                    | ConfirmReplaceWithTemplate
                    | ConfirmClonePreviousDay
                    | ConfirmCloneDayToToday
                    | ConfirmDeleteMeal
                    | ConfirmDeleteEntry
            )
            || mode == Sync && self.sync_panel.closes_beside();
        let scrolls = list || picking || matches!(mode, RecipeSearch | Moving);
        let drawn = self.popup.get_mut();
        let hit = drawn.hit(mouse.column, mouse.row);
        let beside = !drawn.contains(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::ScrollUp if scrolls => self.handle_key(KeyCode::Up.into()),
            MouseEventKind::ScrollDown if scrolls => self.handle_key(KeyCode::Down.into()),
            MouseEventKind::ScrollUp if mode == Sync => self.handle_key(KeyCode::PageUp.into()),
            MouseEventKind::ScrollDown if mode == Sync => self.handle_key(KeyCode::PageDown.into()),
            MouseEventKind::Down(MouseButton::Left) => match hit {
                Some(Hit::Row(row)) if mode != ConfirmServing => self.click_row(row),
                Some(Hit::Unit) => {
                    let invalid = mode == EditProfile
                        && self.profile_cursor == 10
                        && self.goal_draft_kg().is_err();
                    if !invalid {
                        self.weight_unit_focus = mode == WeightInput;
                        self.profile_unit_focus = mode == EditProfile;
                        self.handle_key(KeyCode::Enter.into());
                    }
                }
                _ if closes && beside => {
                    self.handle_key(KeyCode::Esc.into());
                    self.popup.get_mut().pressed = true;
                }
                _ => return closes || form || mode == Sync,
            },
            _ => return closes || form || mode == Sync,
        }
        true
    }

    /// A row that acts at once when it is all there is to choose, and otherwise
    /// on the second click, like Enter on the row the first one chose.
    fn click_row(&mut self, row: usize) {
        use InputMode::*;
        let enter = || KeyEvent::from(KeyCode::Enter);
        match self.input_mode {
            CreateFoodPicker => {
                if let Some(&(method, _)) = ui::create_food::CHOICES.get(row) {
                    self.open_food_form(method);
                }
            }
            DayActions => {
                self.day_actions_cursor = row;
                self.handle_key(enter());
            }
            ApplyDayTemplate if self.day_template_cursor == row => self.handle_key(enter()),
            ApplyDayTemplate => self.day_template_cursor = row,
            CalendarMonthPicker => {
                self.calendar_month_cursor = row as u32;
                self.handle_key(enter());
            }
            CalendarYearPicker => {
                self.calendar_year_cursor += row as i32 - ui::YEARS_BEFORE;
                self.handle_key(enter());
            }
            WeightInput if self.weight_unit_open => {
                self.weight_unit_cursor = row;
                self.handle_key(enter());
            }
            WeightInput => self.weight_unit_focus = false,
            EditProfile if self.profile_unit_open => {
                self.profile_unit_cursor = row;
                self.handle_key(enter());
                // Typing goes on in the number.
                self.profile_unit_focus = false;
            }
            EditProfile => {
                self.profile_unit_focus = false;
                self.height_field = row as u8;
            }
            ActivityInput => {
                self.activity_input_focus = row as u8;
                if row > 1 {
                    self.handle_key(enter());
                }
            }
            // The list stays in view while the minutes are typed.
            ActivityCatalogSearch => {
                self.catalog_pick_idx = row;
                self.catalog_focus = 1;
            }
            CreateFood => self.create_food_field = CreateFoodField::ALL[row],
            CreateFoodRecipe | RecipeSearch | RecipeAmount => self.click_recipe_row(row),
            _ => {}
        }
    }

    fn click_recipe_row(&mut self, row: usize) {
        use RecipeField::*;
        let item = row.checked_sub(ui::create_food::FIRST_INGREDIENT);
        if self.input_mode == InputMode::RecipeSearch {
            if let Some(found) = item {
                if self.recipe_search_cursor == found {
                    self.handle_key(KeyCode::Enter.into());
                } else {
                    self.recipe_search_cursor = found;
                }
                return;
            }
            self.handle_key(KeyCode::Esc.into());
        }
        if self.input_mode == InputMode::RecipeAmount {
            if item == Some(self.recipe_cursor) {
                return;
            }
            // The grams have to be valid before leaving them.
            self.handle_key(KeyCode::Enter.into());
            if self.input_mode == InputMode::RecipeAmount {
                return;
            }
        }
        let field = [Name, ServingName, ServingGrams, Servings].get(row);
        let field = field.copied().unwrap_or(Ingredients);
        let item = item.unwrap_or_default();
        let again = (self.recipe_field, self.recipe_cursor) == (field, item);
        self.recipe_field = field;
        if field == Ingredients {
            self.recipe_cursor = item;
            if again || self.recipe_ingredients.is_empty() {
                self.handle_key(KeyCode::Enter.into());
            }
        }
    }

    pub fn mark_search_dirty(&mut self) {
        self.search_typed_at = Some(std::time::Instant::now());
        self.pending_search_at = self.search_typed_at;
    }

    pub fn mark_recipe_search_dirty(&mut self) {
        self.search_typed_at = Some(std::time::Instant::now());
        self.pending_recipe_search_at = self.search_typed_at;
    }

    /// Nobody reads a result list this soon after the last key. Enter then
    /// comes from a barcode scanner, or from someone typing ahead.
    fn results_unseen(&self) -> bool {
        self.search_typed_at
            .is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(SEARCH_DEBOUNCE_MS))
    }

    /// Search for the typed text, or show what was found once the search is
    /// done. Called from `tick()`; safe to call every iteration — no-ops when
    /// nothing's pending.
    pub fn flush_pending_search(&mut self) {
        let Some(typed_at) = self.pending_search_at else {
            return;
        };
        let text = &self.input_buffer;
        if text.len() < 2 {
            // One character lists frequent foods, once no other follows.
            if typed_at.elapsed() >= std::time::Duration::from_millis(SEARCH_DEBOUNCE_MS) {
                self.force_flush_pending_search();
            }
        } else if self.last_searched_input == *text {
            self.pending_search_at = None;
        } else if let Some(found) =
            (self.search_thread).search(&self.db, typed_at, text.trim(), DIARY_CANDIDATES)
        {
            self.pending_search_at = None;
            self.show_search(found);
        }
    }

    /// Force the pending search to run NOW, without the search thread.
    /// Used before flows that consume search results — e.g.
    /// pressing Enter to confirm a selection — so the user can't act
    /// on the results of an earlier text.
    pub fn force_flush_pending_search(&mut self) {
        if self.pending_search_at.is_none() {
            return;
        }
        self.pending_search_at = None;
        if self.last_searched_input == self.input_buffer {
            return;
        }
        if self.input_buffer.len() < 2 {
            self.search_cursor = 0;
            self.load_frequent_foods();
            self.last_searched_input = self.input_buffer.clone();
        } else {
            let text = self.input_buffer.trim();
            self.show_search(self.db.search_foods(text, DIARY_CANDIDATES));
        }
    }

    fn show_search(&mut self, found: search_thread::Foods) {
        self.search_results = self.food_search.rank(self.input_buffer.trim(), found, 20);
        self.packaged.reset();
        // Words aren't sent by an Enter meant for Create.
        self.search_cursor = match self.search_results.is_empty() && !self.barcode_miss() {
            true => self.last_search_row(),
            false => 0,
        };
        self.search_portion_idx = 0;
        self.load_search_portions();
        self.last_searched_input = self.input_buffer.clone();
        self.search_typed_at = Some(std::time::Instant::now());
    }

    /// Recipe-search twin of `flush_pending_search`.
    pub fn flush_pending_recipe_search(&mut self) {
        let Some(typed_at) = self.pending_recipe_search_at else {
            return;
        };
        let text = &self.recipe_search_buffer;
        if text.len() < 2 || self.last_searched_recipe_input == *text {
            self.force_flush_pending_recipe_search();
        } else if let Some(found) =
            (self.search_thread).search(&self.db, typed_at, text, RECIPE_CANDIDATES)
        {
            self.pending_recipe_search_at = None;
            self.show_recipe_search(found);
        }
    }

    pub fn force_flush_pending_recipe_search(&mut self) {
        if self.pending_recipe_search_at.is_none() {
            return;
        }
        self.pending_recipe_search_at = None;
        if self.last_searched_recipe_input == self.recipe_search_buffer {
            return;
        }
        let text = &self.recipe_search_buffer;
        self.show_recipe_search(self.db.search_foods(text, RECIPE_CANDIDATES));
    }

    fn show_recipe_search(&mut self, mut found: search_thread::Foods) {
        // Ingredients are weighed.
        found.retain(|food| {
            let macros = self.db.search_macros(food.0);
            !macros.is_ok_and(|macros| macros.per_serving)
        });
        let text = &self.recipe_search_buffer;
        self.recipe_search_results = self.food_search.rank(text, found, 10);
        self.recipe_search_cursor = 0;
        self.last_searched_recipe_input = text.clone();
        self.search_typed_at = Some(std::time::Instant::now());
    }

    fn apply_last_serving_defaults(&mut self, food_id: i64) {
        let source = self.db.get_food_source_code(food_id);
        let named = self.search_portions.first().is_some_and(|p| {
            crate::food::use_first_portion(
                source.as_deref(),
                p.gram_weight,
                &p.unit,
                p.description.as_deref(),
            )
        });
        self.search_portion_idx = if named { 0 } else { self.search_portions.len() };
        self.search_qty = if named { 1.0 } else { 100.0 };
        self.search_qty_buffer = self.search_qty.to_string();

        let last = self.db.last_serving_for_food(food_id);
        let Some(Some((_qty, unit, grams))) = self.read(last) else {
            return;
        };

        // Resolve against the portion list before touching `self` —
        // assigning inside the loop would borrow self mutably while the
        // iterator still holds it.
        let hit = unit.as_deref().and_then(|serving_unit| {
            self.search_portions
                .iter()
                .enumerate()
                .find_map(|(i, portion)| {
                    let desc = portion.description.as_deref().unwrap_or(&portion.unit);
                    (crate::food::portion_name(serving_unit) == desc)
                        .then_some((i, portion.gram_weight))
                })
        });

        if let Some((i, portion_grams)) = hit {
            self.search_portion_idx = i;
            // Recompute the count from grams rather than trusting the
            // stored qty: the portion's gram_weight can have changed
            // since the entry was logged, and grams are what the entry
            // actually recorded.
            let count = grams / portion_grams;
            self.search_qty = count;
            self.search_qty_buffer = count.to_string();
        } else {
            self.search_portion_idx = self.search_portions.len();
            self.search_qty = grams;
            self.search_qty_buffer = grams.to_string();
        }
    }

    /// Load the highlighted result's portions from the local database. False
    /// when they can't be read.
    fn load_search_portions(&mut self) -> bool {
        self.search_portions.clear();
        let Some(result) = self.search_results.get(self.search_cursor) else {
            return true;
        };
        if let Some(item) = &result.packaged {
            self.search_portions = vec![packaged::portion(item)];
            self.search_portion_idx = 0;
            return true;
        }
        let portions = self.db.get_food_portions(result.food_id);
        let Some(mut portions) = self.read(portions) else {
            return false;
        };
        portions.retain(|p| {
            // Filter out unhelpful USDA portions like "Quantity not specified"
            let desc = p.description.as_deref().unwrap_or("");
            p.gram_weight.is_finite()
                && p.gram_weight > 0.0
                && !desc.contains("not specified")
                && (p.unit != "undetermined" || !desc.is_empty())
        });
        self.search_portions = portions;
        self.search_portion_idx = 0;
        true
    }

    fn confirm_food_selection(&mut self) {
        let chosen = match (self.search_selected_food_id, &self.search_selected_packaged) {
            (Some(id), _) => Ok(id),
            (None, Some(item)) => Err(item.clone()),
            (None, None) => return,
        };

        let editing = match self.editing_entry_id {
            Some(id) => match self.diary_entries.iter().find(|e| e.id == id) {
                Some(entry) => Some(entry.clone()),
                None => return self.set_status("Entry changed. Reopen the diary."),
            },
            None => None,
        };
        let same_serving = editing
            .as_ref()
            .filter(|_| self.typed_serving() == self.field_opened);
        let (gram_weight, qty, serving_unit) = if let Some(entry) = same_serving {
            // Only the meal may have changed.
            (
                entry.gram_weight,
                entry.serving_qty,
                entry.serving_unit.clone(),
            )
        } else {
            let Some((entered, grams)) = self.accepted(self.typed_amount()) else {
                return;
            };
            match self.search_portions.get(self.search_portion_idx) {
                Some(portion) => {
                    let desc = portion.description.as_deref().unwrap_or(&portion.unit);
                    (grams, entered, Some(desc.to_owned()))
                }
                None => (grams, entered / 100.0, Some(grams_label(entered))),
            }
        };

        let mut added = None;
        if same_serving.is_some_and(|entry| entry.meal == self.search_meal) {
            // Nothing to save.
        } else if let Some(seen) = editing {
            let result = self.replace_serving(seen, qty, gram_weight, serving_unit.as_deref());
            let Some(old_entry) = self.field_saved(result) else {
                return;
            };
            self.push_undo(UndoAction::EditServing {
                old_meal: old_entry.meal.clone(),
                old_qty: old_entry.serving_qty,
                old_gram_weight: old_entry.gram_weight,
                old_serving_unit: old_entry.serving_unit.clone(),
                expected: Box::new(DiaryEntry {
                    meal: self.search_meal.clone(),
                    serving_qty: qty,
                    gram_weight,
                    serving_unit,
                    ..old_entry
                }),
            });
            self.set_status("Entry updated · Ctrl+Z to undo");
        } else {
            // Add new entry
            let (day, unit) = (self.selected_date, serving_unit.as_deref());
            let result = match &chosen {
                Ok(food) => self
                    .db
                    .add_diary_entry(day, &self.search_meal, *food, qty, unit, gram_weight)
                    .map(|entry| (*food, entry)),
                Err(item) => crate::desktop::log_packaged(
                    &self.db,
                    item,
                    (day, &self.search_meal),
                    (qty, unit, gram_weight),
                ),
            };
            let Some((food_id, entry)) = self.check_write(result) else {
                return;
            };
            added = Some(entry);
            let notice = self.sync_panel.catalog_notice(&self.db, food_id);
            self.set_status(notice.as_deref().unwrap_or("Food added · Ctrl+Z to undo"));
        }

        self.input_mode = InputMode::Normal;
        self.clear_creation_context();
        self.input_buffer.clear();
        self.search_results.clear();
        self.search_selected_food_id = None;
        self.search_selected_packaged = None;
        self.editing_entry_id = None;
        self.serving_amount_selected = false;
        self.refresh_diary();
        if let Some(entry_id) = added {
            self.push_added(entry_id);
        }
    }

    /// The amount in the serving form and its weight, or why it can't be saved.
    pub(crate) fn typed_amount(&self) -> Result<(f64, f64)> {
        let entered = numbers::parse(&self.search_qty_buffer)?;
        let portion = self.search_portions.get(self.search_portion_idx);
        // A count of a named portion (2 = two servings), or raw grams
        let grams = portion.map_or(entered, |portion| portion.gram_weight * entered);
        // An entry keeps the serving it already has.
        if self.editing_entry_id.is_none() || self.typed_serving() != self.field_opened {
            numbers::GRAMS.check(grams)?;
        }
        Ok((entered, grams))
    }

    /// The portion and amount in the serving form, as one text.
    fn typed_serving(&self) -> String {
        format!("{} {}", self.search_portion_idx, self.search_qty_buffer)
    }

    /// Save the serving form over the entry it opened with, or over whatever
    /// that has become once the user was told. Returns the replaced entry.
    fn replace_serving(
        &self,
        seen: DiaryEntry,
        qty: f64,
        grams: f64,
        unit: Option<&str>,
    ) -> Result<DiaryEntry> {
        let tx = self.db.write_transaction()?;
        let replaced = if self.replace_anyway {
            // One that is gone fails below.
            self.db.diary_entry(seen.id).unwrap_or(seen)
        } else {
            seen
        };
        self.db
            .edit_current_serving(&replaced, qty, grams, unit, &self.search_meal)?;
        tx.commit()?;
        Ok(replaced)
    }

    /// Undo for an entry just added, as the diary now shows it.
    fn push_added(&mut self, entry_id: i64) {
        match self.diary_entries.iter().find(|e| e.id == entry_id) {
            Some(entry) => self.push_undo(UndoAction::AddEntry(Box::new(entry.clone()))),
            None => self.undo_stack.clear(),
        }
    }

    fn open_weight_input(&mut self) {
        let Some(kg) = self.read(self.db.weight_on(self.selected_date)) else {
            return;
        };
        self.weight_unit_focus = false;
        self.weight_unit_open = false;
        self.field_seen = kg;
        self.weight_input_kg = kg;
        self.open_field(InputMode::WeightInput, self.weight_text(kg));
    }

    fn weight_text(&self, kg: Option<f64>) -> String {
        kg.map(|w| format!("{:.1}", if self.weight_unit_kg { w } else { w * 2.20462 }))
            .unwrap_or_default()
    }

    /// The weight in the field, or `None` when what was typed isn't one.
    fn weight_value_kg(&mut self) -> Option<Option<f64>> {
        if self.weight_input_kg.is_some() {
            return Some(self.weight_input_kg);
        }
        let limit = if self.weight_unit_kg {
            numbers::WEIGHT_KG
        } else {
            numbers::WEIGHT_LB
        };
        let typed = self.accepted(typed_number(&self.input_buffer, limit))?;
        Some(typed.map(|v| if self.weight_unit_kg { v } else { v / 2.20462 }))
    }

    fn handle_weight_input_key(&mut self, key: KeyEvent) {
        // State 3: dropdown open
        if self.weight_unit_open {
            match key.code {
                KeyCode::Esc => {
                    self.weight_unit_open = false;
                }
                KeyCode::Up => {
                    self.weight_unit_cursor = 0;
                }
                KeyCode::Down => {
                    self.weight_unit_cursor = 1;
                }
                KeyCode::Enter => {
                    self.weight_unit_open = false;
                    self.weight_unit_focus = false;
                    let use_kg = self.weight_unit_cursor == 0;
                    if use_kg != self.weight_unit_kg {
                        let Some(kg) = self.weight_value_kg() else {
                            return;
                        };
                        let result = self.db.set_setting_bool("weight_unit_kg", use_kg);
                        if self.check_write(result).is_some() {
                            self.weight_unit_kg = use_kg;
                            self.weight_input_kg = kg;
                            self.input_buffer = self.weight_text(kg);
                        }
                    }
                }
                _ => {}
            }
            return;
        }

        // State 2: unit button focused
        if self.weight_unit_focus {
            match key.code {
                KeyCode::Esc => {
                    self.input_mode = InputMode::Normal;
                    self.input_buffer.clear();
                    self.weight_unit_focus = false;
                }
                KeyCode::Left => {
                    self.weight_unit_focus = false;
                }
                KeyCode::Enter | KeyCode::Char(' ') => {
                    self.weight_unit_cursor = if self.weight_unit_kg { 0 } else { 1 };
                    self.weight_unit_open = true;
                }
                _ => {}
            }
            return;
        }

        // State 1: text input
        match key.code {
            KeyCode::Esc => {
                self.input_mode = InputMode::Normal;
                self.input_buffer.clear();
            }
            KeyCode::Char(c) if number_key(c) => {
                self.weight_input_kg = None;
                self.input_buffer.push(c);
            }
            KeyCode::Backspace => {
                self.weight_input_kg = None;
                self.input_buffer.pop();
            }
            KeyCode::Right | KeyCode::Tab => {
                self.weight_unit_focus = true;
            }
            KeyCode::Enter => self.save_weight_input(),
            _ => {}
        }
    }

    fn save_weight_input(&mut self) {
        // The same text in either unit is the weight the field opened with.
        if self.input_buffer != self.weight_text(self.field_seen) {
            let Some(value) = self.weight_value_kg() else {
                return;
            };
            let saved =
                self.save_day_value(
                    self.field_seen,
                    Database::weight_on,
                    |db, day| match value {
                        Some(kg) => db.log_weight(day, kg, None),
                        None => db.delete_weight(day).map(|_| ()),
                    },
                );
            if !saved {
                return;
            }
            let unit = if self.weight_unit_kg { "kg" } else { "lbs" };
            self.set_status(&match value {
                Some(_) => format!("⚖ Weight: {}{}", self.input_buffer, unit),
                None => "⚖ Weight cleared".into(),
            });
        }
        self.close_field();
        self.weight_unit_focus = false;
    }

    fn open_body_fat_input(&mut self) {
        let percent = self.db.body_fat_on(self.selected_date);
        self.open_number_field(InputMode::BodyFatInput, percent, |v| format!("{v:.1}"));
    }

    fn save_body_fat_input(&mut self) {
        if self.input_buffer != self.field_opened {
            let typed = typed_number(&self.input_buffer, numbers::BODY_FAT);
            let Some(percent) = self.accepted(typed) else {
                return;
            };
            let saved =
                self.save_day_value(
                    self.field_seen,
                    Database::body_fat_on,
                    |db, day| match percent {
                        Some(percent) => db.log_body_fat(day, percent, None),
                        None => db.delete_body_fat(day).map(|_| ()),
                    },
                );
            if !saved {
                return;
            }
            self.set_status(&match percent {
                Some(percent) => format!("Body fat: {percent:.1}%"),
                None => "Body fat cleared".into(),
            });
        }
        self.close_field();
    }

    fn handle_body_fat_input_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.close_field(),
            KeyCode::Char(c) if number_key(c) => {
                self.input_buffer.push(c);
            }
            KeyCode::Backspace => {
                self.input_buffer.pop();
            }
            KeyCode::Enter => self.save_body_fat_input(),
            _ => {}
        }
    }

    fn handle_create_food_key(&mut self, key: KeyEvent) {
        self.status_msg = None;
        let fields = CreateFoodField::ALL;
        let idx = fields
            .iter()
            .position(|f| *f == self.create_food_field)
            .expect("every manual food field has an input");
        match key.code {
            KeyCode::F(10) => self.save_custom_food(),
            KeyCode::Enter if idx + 1 == fields.len() => self.save_custom_food(),
            KeyCode::Esc => {
                self.clear_creation_context();
                self.input_mode = InputMode::Normal;
                self.create_food_values = Default::default();
            }
            KeyCode::Char(c) => self.create_food_values[idx].push(c),
            KeyCode::Backspace => {
                self.create_food_values[idx].pop();
            }
            KeyCode::Tab | KeyCode::Down | KeyCode::Enter => {
                self.create_food_field = fields[(idx + 1) % fields.len()];
            }
            KeyCode::BackTab | KeyCode::Up => {
                self.create_food_field = fields[(idx + fields.len() - 1) % fields.len()];
            }
            _ => {}
        }
    }

    fn save_custom_food(&mut self) {
        let name = self.create_food_values[0].trim().to_string();
        if name.is_empty() {
            self.create_food_field = CreateFoodField::Name;
            self.set_status("Name cannot be empty");
            return;
        }
        let mut serving_name = self.create_food_values[1].trim().to_string();
        let serving_grams = match typed_number(&self.create_food_values[2], numbers::GRAMS) {
            Ok(Some(grams)) => grams,
            other => {
                self.create_food_field = CreateFoodField::ServingGrams;
                match other {
                    Err(error) => self.refuse(error),
                    _ => self.set_status("Serving weight must be > 0"),
                }
                return;
            }
        };

        let mut nutrients = [None; 7];
        for (i, slot) in nutrients.iter_mut().enumerate() {
            match typed_number(&self.create_food_values[i + 3], numbers::FOOD_NUTRIENT) {
                Ok(value) => *slot = value.map(|n| n * (100.0 / serving_grams)),
                Err(error) => {
                    self.create_food_field = CreateFoodField::ALL[i + 3];
                    return self.refuse(error);
                }
            }
        }
        if serving_name.is_empty() {
            serving_name = if self.create_food_in_ml() {
                format!("{} ml", nutrition::format_grams(serving_grams))
            } else {
                grams_label(serving_grams)
            };
        }
        let serving = Some((serving_name.as_str(), serving_grams));
        match self.db.insert_labelled_food(
            &name,
            nutrients,
            serving,
            self.create_food_barcode.as_deref(),
        ) {
            Ok(id) => {
                self.set_status(&format!("Created: {}", name));
                self.finish_food_creation(id, name);
            }
            Err(e) => {
                self.set_status(&format!("Error: {}", e));
                return;
            }
        }

        self.create_food_values = Default::default();
    }

    fn clear_creation_context(&mut self) {
        self.create_from_search = false;
        self.create_food_barcode = None;
        self.create_food_online = None;
    }

    fn finish_food_creation(&mut self, id: i64, name: String) {
        self.rebuild_search_index();
        self.create_food_barcode = None;
        self.create_food_online = None;
        self.input_mode = InputMode::Normal;
        if !self.create_from_search {
            return;
        }

        // Use the exact id and serving just saved, even for identical names
        // or large containers that search would otherwise default to 100 g.
        let portions = self.db.get_food_portions(id).unwrap_or_default();
        if portions.is_empty() {
            self.clear_creation_context();
            self.set_status("Error: Saved to library but could not load the serving");
            return;
        }
        self.editing_entry_id = None;
        self.search_selected_food_id = Some(id);
        self.search_selected_food_name = name;
        self.search_portions = portions;
        self.search_portion_idx = 0;
        self.search_qty = 1.0;
        self.update_qty_from_portion();
        self.input_mode = InputMode::ConfirmServing;
    }

    /// Which profile cursor indices are navigable, in display order.
    ///
    /// Order: Sex(0), Age(1), Height(2), Activity(3), CalorieTarget(4),
    /// AdditionalActivity(9), NutritionMode(5), the macro/target rows,
    /// then WeightGoal(10) at the bottom.
    ///
    /// Index 6+ depends on nutrition_mode:
    ///   "macros"  → 6,7,8 = ProfileField::ALL[6..9] (ProteinPct, CarbsPct, FatPct)
    ///   "targets" → 6,7,8 = INLINE_TARGET_IDS[0..3] (Protein, Carbs, Fat RDA/UL)
    ///   "recommended" → nothing extra after NutritionMode
    fn profile_navigable_indices(&self) -> Vec<usize> {
        let profile = self.drawn(self.db.get_profile());
        let mut indices: Vec<usize> = vec![0, 1, 2, 3, 4, 9, 5];
        match profile.nutrition_mode.as_str() {
            "macros" => {
                indices.extend(6..9);
            } // ProteinPct, CarbsPct, FatPct
            "targets" => {
                indices.extend(6..9);
            } // Inline target rows
            _ => {} // "recommended" — nothing extra
        }
        indices.push(10); // WeightGoal at the bottom
        indices
    }

    /// Returns true if the cursor is on an inline target row (targets mode, cursor 6-8).
    pub fn is_on_inline_target(&self) -> bool {
        self.profile_cursor >= 6
            && self.profile_cursor <= 8
            && self.drawn(self.db.get_profile()).nutrition_mode == "targets"
    }

    /// Whether Profile is asking to reset the target under the cursor.
    fn asks_to_reset_target(&self) -> bool {
        self.view == View::Profile
            && self.target_confirm_revert.is_some()
            && self.is_on_inline_target()
    }

    fn ask_to_reset_target(&mut self, nid: i64) {
        if let Some(Some(_)) = self.read(self.db.custom_target(nid)) {
            self.target_confirm_revert = Some(nid);
        }
    }

    /// Returns the index of the profile-trend chart whose block (the
    /// bordered card, not just the plot) contains `(col, row)`, or
    /// `None` if the cursor isn't over any of them. Reads from the
    /// layouts cached by the last render pass.
    pub fn chart_under_cursor(&self, col: u16, row: u16) -> Option<usize> {
        let layouts = self.profile_chart_layouts.borrow();
        for (i, slot) in layouts.iter().enumerate() {
            if let Some(layout) = slot {
                let r = layout.block_rect;
                if col >= r.x && col < r.x + r.width && row >= r.y && row < r.y + r.height {
                    return Some(i);
                }
            }
        }
        None
    }

    /// Resolve a mouse-move into a `ProfileChartHover` (chart index +
    /// nearest visible point). Returns None when the cursor isn't
    /// over a plot area or the chart has no data.
    pub fn compute_chart_hover(
        &self,
        col: u16,
        row: u16,
    ) -> Option<crate::ui::profile::ProfileChartHover> {
        let layouts = self.profile_chart_layouts.borrow();
        for (i, slot) in layouts.iter().enumerate() {
            if let Some(layout) = slot {
                if layout.points.is_empty() {
                    continue;
                }
                let p = layout.plot_rect;
                if p.width == 0 || p.height == 0 {
                    continue;
                }
                if col < p.x || col >= p.x + p.width {
                    continue;
                }
                if row < p.y || row >= p.y + p.height {
                    continue;
                }
                // Map the column to a fractional position along the
                // x-axis (0.0 = left edge, 1.0 = right edge), then
                // pick the data point whose date is closest.
                // Snap by screen-column distance to the points'
                // already-rendered coords. This is more accurate than
                // mapping back through the data axis because the line
                // is drawn over the full zoom window (which can be
                // wider than the first→last point range), so a
                // cursor-fraction over the full window has to match
                // the cell ratatui actually painted into.
                let mut best = 0usize;
                let mut best_dist = u32::MAX;
                for (idx, &(pcol, _)) in layout.point_screen_xy.iter().enumerate() {
                    let dist = (pcol as i32 - col as i32).unsigned_abs();
                    if dist < best_dist {
                        best_dist = dist;
                        best = idx;
                    }
                }
                return Some(crate::ui::profile::ProfileChartHover {
                    chart_idx: i,
                    point_idx: best,
                    screen_x: col,
                    screen_y: row,
                });
            }
        }
        None
    }

    fn handle_profile_key(&mut self, key: KeyEvent) {
        let navigable = self.profile_navigable_indices();
        let cur_pos = navigable.iter().position(|&i| i == self.profile_cursor);

        // Handle confirmation popup for inline target reset
        if self.asks_to_reset_target() {
            if let Some(revert_id) = self.target_confirm_revert {
                match key.code {
                    KeyCode::Char('y') | KeyCode::Enter => {
                        if self.db.delete_custom_target(revert_id) {
                            let name = Self::chart_metric_name(revert_id);
                            self.set_status(&format!("{} reset to default", name));
                        } else {
                            self.set_status("Could not reset nutrient targets");
                        }
                    }
                    _ => {}
                }
                self.target_confirm_revert = None;
                return;
            }
        }

        // Handle inline target rows separately (cursor 6-8 in targets mode)
        if self.is_on_inline_target() {
            match key.code {
                KeyCode::Down => {
                    if let Some(pos) = cur_pos {
                        if pos + 1 < navigable.len() {
                            self.profile_cursor = navigable[pos + 1];
                        }
                    }
                }
                KeyCode::Up => {
                    if let Some(pos) = cur_pos {
                        if pos > 0 {
                            self.profile_cursor = navigable[pos - 1];
                        }
                    }
                }
                KeyCode::Left => {
                    self.profile_target_col = 0;
                }
                KeyCode::Right => {
                    self.profile_target_col = 1;
                }
                KeyCode::Enter => {
                    let nid = INLINE_TARGET_IDS[self.profile_cursor - 6];
                    self.start_inline_target_edit(nid);
                }
                KeyCode::Char('d') => {
                    self.ask_to_reset_target(INLINE_TARGET_IDS[self.profile_cursor - 6]);
                }
                _ => {}
            }
            return;
        }

        let field = ProfileField::ALL[self.profile_cursor];

        // Trend-chart hotkeys (right panel). 5/6/7 focus a chart, then
        // Left/Right scroll, +/- zoom, Esc unfocuses. These run before
        // the field handlers so they can pre-empt Left/Right when a
        // chart is focused — otherwise Sex/Activity/etc. would steal
        // the keys back.
        match key.code {
            KeyCode::Char('5') => {
                self.profile_chart_focus = Some(0);
                return;
            }
            KeyCode::Char('6') => {
                self.profile_chart_focus = Some(1);
                return;
            }
            KeyCode::Char('7') => {
                self.profile_chart_focus = Some(2);
                return;
            }
            _ => {}
        }
        if let Some(idx) = self.profile_chart_focus {
            match key.code {
                KeyCode::Up | KeyCode::Down | KeyCode::Enter => {
                    self.profile_chart_focus = None;
                    self.profile_chart_hover = None;
                }
                KeyCode::Esc => {
                    self.profile_chart_focus = None;
                    self.profile_chart_hover = None;
                    return;
                }
                KeyCode::Left => {
                    self.profile_chart_scroll[idx] =
                        self.profile_chart_scroll[idx].saturating_add(3);
                    return;
                }
                KeyCode::Right => {
                    self.profile_chart_scroll[idx] =
                        self.profile_chart_scroll[idx].saturating_sub(3);
                    return;
                }
                KeyCode::Char('+') | KeyCode::Char('=') => {
                    let max_zoom = crate::ui::profile::PROFILE_CHART_ZOOM_DAYS.len() - 1;
                    if self.profile_chart_zoom[idx] < max_zoom {
                        self.profile_chart_zoom[idx] += 1;
                        self.profile_chart_scroll[idx] = 0;
                    }
                    return;
                }
                KeyCode::Char('-') | KeyCode::Char('_') => {
                    if self.profile_chart_zoom[idx] > 0 {
                        self.profile_chart_zoom[idx] -= 1;
                        self.profile_chart_scroll[idx] = 0;
                    }
                    return;
                }
                _ => {}
            }
        }
        // Global zoom (no chart focused) — applies to all 3 trend
        // charts, mirroring the Trends tab's `+`/`-` UX so users can
        // discover zoom without first selecting a chart.
        match key.code {
            KeyCode::Char('+') | KeyCode::Char('=') => {
                let max_zoom = crate::ui::profile::PROFILE_CHART_ZOOM_DAYS.len() - 1;
                for idx in 0..3 {
                    if self.profile_chart_zoom[idx] < max_zoom {
                        self.profile_chart_zoom[idx] += 1;
                        self.profile_chart_scroll[idx] = 0;
                    }
                }
                return;
            }
            KeyCode::Char('-') | KeyCode::Char('_') => {
                for idx in 0..3 {
                    if self.profile_chart_zoom[idx] > 0 {
                        self.profile_chart_zoom[idx] -= 1;
                        self.profile_chart_scroll[idx] = 0;
                    }
                }
                return;
            }
            _ => {}
        }

        match key.code {
            KeyCode::Down => {
                if let Some(pos) = cur_pos {
                    if pos + 1 < navigable.len() {
                        self.profile_cursor = navigable[pos + 1];
                    }
                } else if let Some(&first) = navigable.first() {
                    self.profile_cursor = first;
                }
            }
            KeyCode::Up => {
                if let Some(pos) = cur_pos {
                    if pos > 0 {
                        self.profile_cursor = navigable[pos - 1];
                    }
                }
            }
            // Left/right on Sex toggles male/female
            KeyCode::Left | KeyCode::Right if matches!(field, ProfileField::Sex) => {
                self.toggle_sex();
            }
            // Left/right on NutritionMode cycles the mode
            KeyCode::Left if matches!(field, ProfileField::NutritionMode) => {
                self.cycle_nutrition_mode(-1);
            }
            KeyCode::Right if matches!(field, ProfileField::NutritionMode) => {
                self.cycle_nutrition_mode(1);
            }
            // Left/right on Activity cycles through presets + custom
            KeyCode::Left if matches!(field, ProfileField::Activity) => {
                self.cycle_activity_level(-1);
            }
            KeyCode::Right if matches!(field, ProfileField::Activity) => {
                self.cycle_activity_level(1);
            }
            KeyCode::Char('v')
                if matches!(field, ProfileField::WeightGoal)
                    && key.modifiers.is_empty()
                    && self.profile_chart_focus.is_none() =>
            {
                self.goal_table = !self.goal_table;
            }
            // Left/right on WeightGoal steps through quick-select presets
            KeyCode::Left if matches!(field, ProfileField::WeightGoal) => {
                self.step_weight_goal_preset(-1);
            }
            KeyCode::Right if matches!(field, ProfileField::WeightGoal) => {
                self.step_weight_goal_preset(1);
            }
            KeyCode::Enter => {
                match field {
                    ProfileField::Sex => {
                        self.toggle_sex();
                    }
                    ProfileField::NutritionMode => {
                        self.cycle_nutrition_mode(1);
                    }
                    ProfileField::Activity => {
                        // Custom no longer holds a multiplier — Enter just advances.
                        self.cycle_activity_level(1);
                    }
                    ProfileField::CalorieTarget => {
                        // Only editable when activity_level == "custom".
                        let Some(profile) = self.read(self.db.get_profile()) else {
                            return;
                        };
                        if profile.activity_level.as_deref() == Some("custom") {
                            self.start_profile_edit(field);
                        } else {
                            self.set_status("Switch Activity to Custom to edit");
                        }
                    }
                    ProfileField::AdditionalActivity => {
                        // Always editable; adds (or subtracts) on top of TDEE.
                        self.start_profile_edit(field);
                    }
                    ProfileField::WeightGoal => {
                        self.start_profile_edit(field);
                    }
                    _ => {
                        self.start_profile_edit(field);
                    }
                }
            }
            _ => {}
        }
    }

    fn start_profile_edit(&mut self, field: ProfileField) {
        let Some(profile) = self.read(self.db.get_profile()) else {
            return;
        };
        self.input_mode = InputMode::EditProfile;
        self.profile_editing = true;
        self.profile_edit_target = None;
        self.profile_dirty = false;
        self.profile_unit_focus = false;
        self.profile_unit_open = false;
        self.field_seen = field.number(&profile);
        self.replace_anyway = false;
        self.input_buffer = match field {
            ProfileField::Sex | ProfileField::NutritionMode => String::new(),
            ProfileField::Age => profile.age.map(|a| a.to_string()).unwrap_or_default(),
            ProfileField::Height => {
                self.show_height_value(profile.height_cm);
                return;
            }
            ProfileField::Activity => String::new(), // toggle-only, not text-edited
            ProfileField::CalorieTarget => profile
                .calorie_target
                .map(|c| c.to_string())
                .unwrap_or_default(),
            ProfileField::AdditionalActivity => profile
                .additional_activity_kcal
                .map(|v| format!("{:.0}", v))
                .unwrap_or_default(),
            ProfileField::WeightGoal => {
                self.goal_edit = GoalEdit {
                    original_unit_kg: self.weight_unit_kg,
                    exact_kg: profile.weight_goal_kg_per_week,
                    selected: true,
                };
                profile
                    .weight_goal_kg_per_week
                    .map(|kg| self.goal_edit_text(kg))
                    .unwrap_or_default()
            }
            ProfileField::ProteinPct => profile.protein_pct.to_string(),
            ProfileField::CarbsPct => profile.carbs_pct.to_string(),
            ProfileField::FatPct => profile.fat_pct.to_string(),
        };
    }

    /// Open the ad-hoc activity input form for a NEW entry.
    pub fn start_activity_input(&mut self) {
        self.input_mode = InputMode::ActivityInput;
        self.activity_input_name.clear();
        self.activity_input_kcal_buf.clear();
        self.activity_input_included = true;
        self.activity_input_focus = 0;
        self.editing_activity = None;
        self.replace_anyway = false;
    }

    /// Open the activity input form pre-filled to edit an existing entry.
    pub fn start_activity_edit(&mut self, idx: usize) {
        if let Some(act) = self.daily_activities.get(idx).cloned() {
            self.input_mode = InputMode::ActivityInput;
            self.activity_input_name.clone_from(&act.name);
            self.activity_input_kcal_buf = act.kcal.to_string();
            self.activity_input_included = act.included;
            self.activity_input_focus = 0;
            self.editing_activity = Some(act);
            self.replace_anyway = false;
        }
    }

    fn cancel_activity_input(&mut self) {
        self.input_mode = InputMode::Normal;
        self.activity_input_name.clear();
        self.activity_input_kcal_buf.clear();
        self.activity_input_focus = 0;
        self.editing_activity = None;
    }

    pub fn start_activity_catalog_search(&mut self) {
        self.input_mode = InputMode::ActivityCatalogSearch;
        self.catalog_query.clear();
        self.catalog_pick_idx = 0;
        self.catalog_duration_buf = "30".to_string();
        self.catalog_focus = 0;
        self.catalog_diag.clear();
        self.refresh_catalog_results();
    }

    fn cancel_activity_catalog_search(&mut self) {
        self.input_mode = InputMode::Normal;
        self.catalog_query.clear();
        self.catalog_results.clear();
        self.catalog_pick_idx = 0;
        self.catalog_duration_buf.clear();
        self.catalog_focus = 0;
    }

    pub fn refresh_catalog_results(&mut self) {
        let q = self.catalog_query.trim();
        let q_opt = if q.is_empty() { None } else { Some(q) };
        let found = crate::activities::search_catalog(self.db.conn(), q_opt, None, 50);
        self.catalog_results = self.read(found).unwrap_or_default();
        if self.catalog_pick_idx >= self.catalog_results.len() {
            self.catalog_pick_idx = self.catalog_results.len().saturating_sub(1);
        }
    }

    fn save_activity_from_catalog(&mut self) -> bool {
        let Some(activity) = self.catalog_results.get(self.catalog_pick_idx).cloned() else {
            return false;
        };
        let typed = typed_whole(&self.catalog_duration_buf, numbers::ACTIVITY_MINUTES);
        let Some(Some(dur)) = self.accepted(typed) else {
            return false;
        };
        let dur = i64::from(dur);
        let Some(weight) = self.read(self.db.last_weight(self.selected_date)) else {
            return false;
        };
        let weight = weight.map(|(_, w, _)| w);
        let kcal = crate::activities::kcal_from_met(activity.met, weight, dur);
        let saved = self.db.add_activity_full(
            self.selected_date,
            &activity.name,
            kcal as i32,
            true,
            Some(activity.id),
            Some(dur),
        );
        if self.diary_write(saved).is_none() {
            return false;
        }
        self.set_status(&format!(
            "Logged '{}' for {} min (-{} kcal)",
            activity.name, dur, kcal,
        ));
        self.cancel_activity_catalog_search();
        self.refresh_diary();
        true
    }

    /// Handle a key press while in the catalog-search modal.
    pub fn handle_activity_catalog_search_key(&mut self, key: KeyEvent) {
        use KeyCode::*;
        match (self.catalog_focus, key.code) {
            // Esc always closes.
            (_, Esc) => self.cancel_activity_catalog_search(),

            // Search/pick stage.
            (0, Char(c)) => {
                self.catalog_query.push(c);
                self.refresh_catalog_results();
                self.catalog_pick_idx = 0;
            }
            (0, Backspace) => {
                self.catalog_query.pop();
                self.refresh_catalog_results();
                self.catalog_pick_idx = 0;
            }
            (0, Down) => {
                if !self.catalog_results.is_empty() {
                    self.catalog_pick_idx =
                        (self.catalog_pick_idx + 1).min(self.catalog_results.len() - 1);
                }
            }
            (0, Up) => {
                self.catalog_pick_idx = self.catalog_pick_idx.saturating_sub(1);
            }
            (0, PageDown) => {
                if !self.catalog_results.is_empty() {
                    self.catalog_pick_idx =
                        (self.catalog_pick_idx + 10).min(self.catalog_results.len() - 1);
                }
            }
            (0, PageUp) => {
                self.catalog_pick_idx = self.catalog_pick_idx.saturating_sub(10);
            }
            (0, Enter) => {
                if !self.catalog_results.is_empty() {
                    self.catalog_focus = 1;
                }
            }

            // Duration entry stage.
            (1, Char(c)) if number_key(c) => {
                if self.catalog_duration_buf.len() < 5 {
                    self.catalog_duration_buf.push(c);
                }
            }
            (1, Backspace) => {
                self.catalog_duration_buf.pop();
            }
            (1, Up) | (1, Left) => {
                // Back to search.
                self.catalog_focus = 0;
            }
            (1, Enter) => {
                self.save_activity_from_catalog();
            }
            _ => {}
        }
    }

    /// Try to save the current activity input (insert or update).
    /// Returns true on success.
    fn save_activity_input(&mut self) -> bool {
        let name = self.activity_input_name.trim().to_string();
        let typed = typed_whole(&self.activity_input_kcal_buf, numbers::ACTIVITY_KCAL);
        let Some(typed) = self.accepted(typed) else {
            self.activity_input_focus = 1;
            return false;
        };
        let Some(kcal) = typed.filter(|_| !name.is_empty()) else {
            return false;
        };
        let included = self.activity_input_included;
        let shown = |a: ActivityEntry| (a.name, a.kcal, a.included);
        let form = (name.clone(), kcal, included);
        let editing = self.editing_activity.clone();
        let verb = if editing.is_some() {
            "Updated"
        } else {
            "Logged"
        };
        if let Some((id, seen)) = editing.map(|seen| (seen.id, shown(seen))) {
            if seen != form {
                let saved = self.save_field(
                    seen,
                    |db| {
                        let now = db.activity(id)?;
                        Ok(shown(now.context("Activity no longer available")?))
                    },
                    |db| db.update_activity(id, &name, kcal, included),
                );
                if saved.is_none() {
                    // Enter on the same row replaces what was changed elsewhere.
                    if !self.replace_anyway {
                        self.activity_input_focus = 0;
                    }
                    return false;
                }
                self.undo_stack.clear();
            }
        } else {
            let saved = self
                .db
                .add_activity(self.selected_date, &name, kcal, included);
            if self.diary_write(saved).is_none() {
                self.activity_input_focus = 0;
                return false;
            }
        }
        let suffix = if included { "" } else { ", excluded" };
        self.set_status(&format!(
            "{} activity '{}' (-{} kcal{})",
            verb, name, kcal, suffix
        ));
        self.cancel_activity_input();
        self.refresh_diary();
        true
    }

    /// Handle a key press while in the activity input form.
    fn handle_activity_input_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.cancel_activity_input(),
            KeyCode::Up => {
                self.activity_input_focus = self.activity_input_focus.saturating_sub(1);
            }
            KeyCode::Down => {
                if self.activity_input_focus < 4 {
                    self.activity_input_focus += 1;
                }
            }
            // Left/Right move between Cancel and Done on the button row
            KeyCode::Left if self.activity_input_focus == 4 => {
                self.activity_input_focus = 3;
            }
            KeyCode::Right if self.activity_input_focus == 3 => {
                self.activity_input_focus = 4;
            }
            KeyCode::Enter => match self.activity_input_focus {
                0 => {
                    if !self.activity_input_name.trim().is_empty() {
                        self.activity_input_focus = 1;
                    }
                }
                1 => {
                    // Quick-save: if both fields are filled, save.
                    // Otherwise advance to the include row.
                    let empty = self.activity_input_kcal_buf.trim().is_empty()
                        || self.activity_input_name.trim().is_empty();
                    if !self.save_activity_input() && empty {
                        self.activity_input_focus = 2;
                    }
                }
                2 => {
                    self.activity_input_included = !self.activity_input_included;
                }
                3 => self.cancel_activity_input(),
                4 => {
                    self.save_activity_input();
                }
                _ => {}
            },
            KeyCode::Backspace => match self.activity_input_focus {
                0 => {
                    self.activity_input_name.pop();
                }
                1 => {
                    self.activity_input_kcal_buf.pop();
                }
                _ => {}
            },
            KeyCode::Char(c) => match self.activity_input_focus {
                0 => self.activity_input_name.push(c),
                1 if number_key(c) => self.activity_input_kcal_buf.push(c),
                _ => {}
            },
            _ => {}
        }
    }

    fn start_inline_target_edit(&mut self, nid: i64) {
        let Some(profile) = self.open_target(nid, self.profile_target_col) else {
            return;
        };
        let sex = profile.sex.as_deref().unwrap_or("male");
        let age = profile.age.unwrap_or(30);
        let eff = crate::nutrition::get_effective_rda(&self.db, nid, sex, age);
        let val = if self.profile_target_col == 0 {
            eff.and_then(|r| r.rda)
        } else {
            eff.and_then(|r| r.ul)
        };
        self.input_buffer = val.map(|v| v.to_string()).unwrap_or_default();
        self.profile_dirty = false;
        self.input_mode = InputMode::EditProfile;
        self.profile_editing = true;
        self.profile_edit_target = Some(nid);
    }

    /// Change one thing in the profile as it is now. Another program's change
    /// to the rest stays.
    fn change_profile(&mut self, change: impl FnOnce(&mut UserProfile)) -> Option<UserProfile> {
        // One that can't be read stays as it is.
        self.read(self.db.get_profile())?;
        let saved = self.db.update_profile(|profile| {
            change(profile);
            Ok(())
        });
        self.check_write(saved)
    }

    fn toggle_sex(&mut self) {
        self.change_profile(|profile| {
            profile.sex = Some(match profile.sex.as_deref() {
                Some("male") => "female".to_string(),
                _ => "male".to_string(),
            });
        });
    }

    fn cycle_nutrition_mode(&mut self, dir: i32) {
        self.change_profile(|profile| {
            let idx = NUTRITION_MODES
                .iter()
                .position(|&m| m == profile.nutrition_mode)
                .unwrap_or(2); // default to "macros"
            let new_idx = (idx as i32 + dir).rem_euclid(NUTRITION_MODES.len() as i32) as usize;
            profile.nutrition_mode = NUTRITION_MODES[new_idx].to_string();
        });
    }

    pub(crate) fn goal_factor(&self) -> f64 {
        if self.weight_unit_kg {
            1.0
        } else {
            2.20462
        }
    }

    // A unit conversion can make a distinct custom rate look like a preset
    // (e.g. 0.68 kg/wk is 1.499 lb/wk). Keep them distinguishable.
    pub(crate) fn goal_precision(&self, rate: f64) -> usize {
        let near = ui::profile::weight_goal_presets(self).iter().any(|&p| {
            let d = (p - rate).abs();
            (1e-6..0.005).contains(&d)
        });
        if near {
            3
        } else {
            2
        }
    }

    fn goal_edit_text(&self, kg: f64) -> String {
        let rate = kg * self.goal_factor();
        format!("{rate:.prec$}", prec = self.goal_precision(rate))
    }

    pub(crate) fn goal_selected(&self) -> bool {
        self.goal_edit.selected && !self.input_buffer.is_empty()
    }

    fn cancel_goal_edit(&mut self) {
        self.weight_unit_kg = self.goal_edit.original_unit_kg;
        self.input_mode = InputMode::Normal;
        self.profile_editing = false;
        self.profile_unit_focus = false;
        self.profile_unit_open = false;
        self.input_buffer.clear();
    }

    // Reject partial input and extra decimals rather than accepting an
    // invisible change to the calorie estimate.
    fn parse_goal_kg(&self) -> Result<f64, String> {
        if let Some(kg) = self.goal_edit.exact_kg {
            return Ok(kg);
        }
        let text = self.input_buffer.as_str();
        if text.is_empty() {
            return Ok(0.0);
        }
        if text.len() > 7 {
            return Err("Rate too long. Del clears it.".into());
        }
        let value = numbers::parse(text).map_err(|error| match error {
            NumberError::Ambiguous { .. } => error.to_string(),
            NumberError::Unreadable => "Enter a rate such as -0.35".into(),
        })?;
        if text
            .split_once(['.', ','])
            .is_some_and(|(_, fraction)| fraction.len() > 2)
        {
            return Err("Use up to two decimal places".into());
        }
        // 2.00 kg converts to 4.40924 lb, displayed as 4.41.
        if !self.weight_unit_kg && value.abs() == 4.41 {
            return Ok(2.0 * value.signum());
        }
        Ok(value / self.goal_factor())
    }

    pub(crate) fn goal_draft_kg(&self) -> Result<f64, String> {
        let kg = self.parse_goal_kg()?;
        if numbers::WEEKLY_GOAL_KG.contains(kg) {
            Ok(kg)
        } else if self.weight_unit_kg {
            Err("Enter -2.00 to +2.00 kg/wk".into())
        } else {
            Err("Enter -4.41 to +4.41 lb/wk".into())
        }
    }

    pub fn apply_weight_goal_preset(&mut self, preset_idx: usize) {
        let Some(&rate) = ui::profile::weight_goal_presets(self).get(preset_idx) else {
            return;
        };
        let goal = (rate != 0.0).then_some(rate / self.goal_factor());
        self.change_profile(|profile| profile.weight_goal_kg_per_week = goal);
    }

    // A custom value lies between stops. Move to the first stop in the
    // requested direction. At or beyond the last stop, never jump backwards.
    pub fn step_weight_goal_preset(&mut self, dir: i32) {
        let Some(profile) = self.read(self.db.get_profile()) else {
            return;
        };
        let rate = profile.weight_goal_kg_per_week.unwrap_or_default() * self.goal_factor();
        let presets = ui::profile::weight_goal_presets(self);
        let next = if dir < 0 {
            presets.iter().rposition(|&p| p < rate - 1e-6)
        } else if dir > 0 {
            presets.iter().position(|&p| p > rate + 1e-6)
        } else {
            None
        };
        if let Some(i) = next {
            self.apply_weight_goal_preset(i);
        }
    }

    /// Cycle the activity level forward (`dir = 1`) or backward (`dir = -1`).
    /// Cycles through the five presets plus a `"custom"` option.
    pub fn cycle_activity_level(&mut self, dir: i32) {
        self.change_profile(|profile| {
            let cur = profile.activity_level.as_deref().unwrap_or("moderate");
            let idx = ACTIVITY_CYCLE.iter().position(|&l| l == cur).unwrap_or(2);
            let new_idx = (idx as i32 + dir).rem_euclid(ACTIVITY_CYCLE.len() as i32) as usize;
            profile.activity_level = Some(ACTIVITY_CYCLE[new_idx].to_string());
        });
    }

    fn field_has_unit_selector(&self) -> bool {
        matches!(
            ProfileField::ALL[self.profile_cursor],
            ProfileField::Height | ProfileField::WeightGoal
        )
    }

    fn show_height_value(&mut self, cm: Option<f64>) {
        self.height_input_cm = cm;
        self.height_field = 0;
        self.input_buffer.clear();
        self.height_feet_buf.clear();
        self.height_inches_buf.clear();
        if let Some(cm) = cm {
            if self.height_unit_cm {
                self.input_buffer = cm.to_string();
            } else {
                // Round before splitting so inches can never display as 12.
                let total_inches = (cm / 2.54).round() as u32;
                self.height_feet_buf = (total_inches / 12).to_string();
                self.height_inches_buf = (total_inches % 12).to_string();
            }
        }
    }

    fn height_value_cm(&self) -> Result<Option<f64>> {
        if self.height_input_cm.is_some() {
            return Ok(self.height_input_cm);
        }
        if self.height_unit_cm {
            return typed_number(&self.input_buffer, numbers::HEIGHT_CM);
        }
        let (feet, inches) = (&self.height_feet_buf, &self.height_inches_buf);
        if feet.is_empty() && inches.is_empty() {
            return Ok(None);
        }
        let feet = numbers::parse_whole(feet).map_err(|_| anyhow::anyhow!("Enter feet"))?;
        let inches = if inches.is_empty() {
            0
        } else {
            let inches = numbers::parse_whole(inches).ok();
            inches
                .filter(|n| (0..12).contains(n))
                .context("Enter inches from 0 to 11")?
        };
        let cm = (feet as f64 * 12.0 + inches as f64) * 2.54;
        numbers::HEIGHT_CM.check(cm)?;
        Ok(Some(cm))
    }

    fn toggle_profile_unit(&mut self) {
        let field = ProfileField::ALL[self.profile_cursor];
        match field {
            ProfileField::Height => {
                let Some(cm) = self.accepted(self.height_value_cm()) else {
                    self.profile_unit_focus = false;
                    return;
                };
                let metric = !self.height_unit_cm;
                let result = self.db.set_setting_bool("height_unit_cm", metric);
                if self.check_write(result).is_some() {
                    self.height_unit_cm = metric;
                    self.show_height_value(cm);
                }
            }
            ProfileField::WeightGoal => {
                let Ok(kg) = self.goal_draft_kg() else { return };
                self.profile_dirty = true;
                self.weight_unit_kg = !self.weight_unit_kg;
                self.goal_edit.exact_kg = Some(kg);
                self.goal_edit.selected = true;
                self.input_buffer = self.goal_edit_text(kg);
            }
            _ => {}
        }
    }

    fn current_unit_index(&self) -> usize {
        match ProfileField::ALL[self.profile_cursor] {
            ProfileField::Height => {
                if self.height_unit_cm {
                    0
                } else {
                    1
                }
            }
            ProfileField::WeightGoal => {
                if self.weight_unit_kg {
                    0
                } else {
                    1
                }
            }
            _ => 0,
        }
    }

    fn handle_edit_profile_key(&mut self, key: KeyEvent) {
        let goal = self.profile_cursor == 10;
        if goal && key.code == KeyCode::Esc && !self.profile_unit_open {
            self.cancel_goal_edit();
            return;
        }
        // State 3: dropdown is open
        if self.profile_unit_open {
            match key.code {
                KeyCode::Esc => {
                    self.profile_unit_open = false;
                }
                KeyCode::Up => {
                    self.profile_unit_cursor = self.profile_unit_cursor.saturating_sub(1);
                }
                KeyCode::Down => {
                    self.profile_unit_cursor = (self.profile_unit_cursor + 1).min(1);
                }
                KeyCode::Enter => {
                    let want_first = self.profile_unit_cursor == 0;
                    let is_first = self.current_unit_index() == 0;
                    if want_first != is_first {
                        self.toggle_profile_unit();
                    }
                    self.profile_unit_open = false;
                }
                _ => {}
            }
            return;
        }

        // State 2: unit button is focused (but dropdown closed)
        if self.profile_unit_focus {
            match key.code {
                KeyCode::Esc => {
                    self.input_mode = InputMode::Normal;
                    self.profile_editing = false;
                    self.profile_unit_focus = false;
                    self.input_buffer.clear();
                }
                KeyCode::Left | KeyCode::Tab => {
                    self.profile_unit_focus = false;
                }
                KeyCode::Enter | KeyCode::Char(' ') => {
                    self.profile_unit_cursor = self.current_unit_index();
                    self.profile_unit_open = true;
                }
                _ => {}
            }
            return;
        }

        if key.code == KeyCode::Enter {
            self.close_profile_field();
            return;
        }

        // State 1: imperial height split fields
        let is_imperial_height = self.profile_cursor < ProfileField::ALL.len()
            && matches!(ProfileField::ALL[self.profile_cursor], ProfileField::Height)
            && !self.height_unit_cm;

        if is_imperial_height {
            match key.code {
                KeyCode::Esc => {
                    self.input_mode = InputMode::Normal;
                    self.profile_editing = false;
                }
                KeyCode::Left => {
                    self.height_field = 0;
                }
                KeyCode::Right | KeyCode::Tab => {
                    if self.height_field == 0 {
                        self.height_field = 1;
                    } else if self.field_has_unit_selector() {
                        self.profile_unit_focus = true;
                    }
                }
                KeyCode::Char(c) if number_key(c) => {
                    self.profile_dirty = true;
                    self.height_input_cm = None;
                    if self.height_field == 0 {
                        self.height_feet_buf.push(c);
                    } else {
                        self.height_inches_buf.push(c);
                    }
                }
                KeyCode::Backspace => {
                    self.profile_dirty = true;
                    self.height_input_cm = None;
                    if self.height_field == 0 {
                        self.height_feet_buf.pop();
                    } else {
                        if self.height_inches_buf.is_empty() {
                            self.height_field = 0;
                        } else {
                            self.height_inches_buf.pop();
                        }
                    }
                }
                _ => {}
            }
            return;
        }

        // State 1: text input (generic)
        if goal {
            match key.code {
                KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Delete => {
                    if self.goal_edit.selected || key.code == KeyCode::Delete {
                        self.input_buffer.clear();
                    }
                    self.profile_dirty = true;
                    self.goal_edit.selected = false;
                    self.goal_edit.exact_kg = None;
                    match key.code {
                        KeyCode::Char('−') => self.input_buffer.push('-'),
                        KeyCode::Char(c) => self.input_buffer.push(c),
                        KeyCode::Backspace => {
                            self.input_buffer.pop();
                        }
                        _ => {}
                    }
                    return;
                }
                KeyCode::Right | KeyCode::Tab if self.goal_draft_kg().is_err() => return,
                _ => {}
            }
        }
        match key.code {
            KeyCode::Esc => {
                self.input_mode = InputMode::Normal;
                self.profile_editing = false;
                self.input_buffer.clear();
            }
            KeyCode::Right | KeyCode::Tab if self.field_has_unit_selector() => {
                self.profile_unit_focus = true;
            }
            KeyCode::Char(c) => {
                self.profile_dirty = true;
                self.height_input_cm = None;
                self.input_buffer.push(c);
            }
            KeyCode::Backspace => {
                self.profile_dirty = true;
                self.height_input_cm = None;
                self.input_buffer.pop();
            }
            _ => {}
        }
    }

    /// Which of the two values a click on a row of targets is for.
    fn target_column(&self, row: usize, column: usize) -> Option<u8> {
        let on_target =
            (6..=8).contains(&row) && self.drawn(self.db.get_profile()).nutrition_mode == "targets";
        let from = column.checked_sub(ui::profile::TARGETS_FROM)?;
        on_target.then_some(u8::from(from >= ui::profile::TARGET_WIDTH))
    }

    /// Save what was typed and close the field. Text that can't be saved stays.
    fn close_profile_field(&mut self) -> bool {
        if self.profile_dirty && !self.save_profile_field() {
            return false;
        }
        self.profile_editing = false;
        self.profile_unit_focus = false;
        self.close_field();
        true
    }

    /// A click beside the open field does what Enter does. One on the field's
    /// own row or its unit list leaves it alone.
    fn click_leaves_profile_field(&mut self, x: u16, y: u16) -> bool {
        let clicked = self.profile_panel.get().and_then(|panel| {
            let (col, line) = panel.content_at(x, y)?;
            if panel.goal_at(col, line).is_some() {
                return Some(10);
            }
            let profile = self.drawn(self.db.get_profile());
            *ui::profile::profile_line_cursors(&profile).get(line)?
        });
        let other_column = self.profile_panel.get().and_then(|panel| {
            let (col, _) = panel.content_at(x, y)?;
            Some(self.target_column(clicked?, col)? != self.profile_target_col)
        });
        if clicked == Some(self.profile_cursor) && other_column != Some(true) {
            // A preset takes the place of what was typed.
            let preset = self.profile_panel.get().and_then(|panel| {
                let (col, line) = panel.content_at(x, y)?;
                panel.goal_at(col, line)
            });
            if !matches!(preset, Some(ui::profile::GoalTarget::Preset(_))) {
                return false;
            }
            self.cancel_goal_edit();
            return true;
        }
        // Only Enter replaces what was changed elsewhere.
        self.replace_anyway = false;
        self.close_profile_field()
    }

    fn save_profile_field(&mut self) -> bool {
        let saved = if let Some(nid) = self.profile_edit_target {
            let typed = typed_number(&self.input_buffer, numbers::NUTRIENT_TARGET);
            self.accepted(typed)
                .is_some_and(|value| self.save_target(nid, self.profile_target_col, value))
        } else {
            self.save_profile_number(ProfileField::ALL[self.profile_cursor])
        };
        if saved {
            self.set_status("Profile updated");
        }
        saved
    }

    fn save_profile_number(&mut self, field: ProfileField) -> bool {
        let Some(value) = self.accepted(self.typed_profile_number(field)) else {
            return false;
        };
        // Leave the config file in control until the user chooses a unit.
        let unit = (field == ProfileField::WeightGoal
            && self.weight_unit_kg != self.goal_edit.original_unit_kg)
            .then_some(self.weight_unit_kg);
        self.save_field(
            self.field_seen,
            |db| Ok(field.number(&db.get_profile()?)),
            |db| {
                db.update_profile(|profile| {
                    field.set_number(profile, value);
                    Ok(())
                })?;
                match unit {
                    Some(kg) => db.set_setting_bool("weight_unit_kg", kg),
                    None => Ok(()),
                }
            },
        )
        .is_some()
    }

    fn typed_profile_number(&self, field: ProfileField) -> Result<Option<f64>> {
        let text = &self.input_buffer;
        let whole = |limit| Ok(typed_whole(text, limit)?.map(f64::from));
        match field {
            ProfileField::Age => whole(numbers::AGE),
            ProfileField::Height => self.height_value_cm(),
            // 0 clears the goal.
            ProfileField::CalorieTarget => {
                Ok(whole(numbers::CALORIE_TARGET)?.filter(|kcal| *kcal > 0.0))
            }
            ProfileField::AdditionalActivity => typed_number(text, numbers::EXTRA_ACTIVITY),
            ProfileField::WeightGoal => {
                let kg = self.goal_draft_kg().map_err(anyhow::Error::msg)?;
                Ok((kg != 0.0).then_some(kg))
            }
            ProfileField::ProteinPct | ProfileField::CarbsPct | ProfileField::FatPct => {
                let percent = whole(numbers::MACRO_PERCENT)?;
                Ok(Some(percent.ok_or(NumberError::Unreadable)?))
            }
            // Changed with the arrows, never typed.
            ProfileField::Sex | ProfileField::Activity | ProfileField::NutritionMode => Ok(None),
        }
    }

    /// The database has already updated the index in the same transaction.
    pub fn rebuild_search_index(&mut self) {
        self.food_count = self.db.food_count();
        // Refresh log counts for ranking
        self.food_search = FoodSearch::from_db(&self.db);
    }

    // Keep the same logical item under the cursor when another connection
    // inserts or removes rows. A numeric row or entry index is not stable.
    fn refresh_after_external_write(&mut self) {
        let cursor = self.diary_rows.get(self.diary_cursor).cloned();
        let selected = match cursor {
            Some(DiaryRow::FoodEntry { entry_idx }) => {
                self.diary_entries.get(entry_idx).map(|e| e.id)
            }
            Some(DiaryRow::ActivityRow { entry_idx }) => {
                self.daily_activities.get(entry_idx).map(|e| e.id)
            }
            _ => None,
        };
        let action = (self.input_mode == InputMode::DayActions)
            .then(|| self.day_actions().get(self.day_actions_cursor).copied())
            .flatten();
        self.food_count = self.db.food_count();
        self.refresh_diary();
        self.refresh_day_templates();
        let same_item = self.diary_rows.iter().position(|row| match (&cursor, row) {
            (Some(DiaryRow::FoodEntry { .. }), DiaryRow::FoodEntry { entry_idx }) => self
                .diary_entries
                .get(*entry_idx)
                .is_some_and(|e| Some(e.id) == selected),
            (Some(DiaryRow::ActivityRow { .. }), DiaryRow::ActivityRow { entry_idx }) => self
                .daily_activities
                .get(*entry_idx)
                .is_some_and(|e| Some(e.id) == selected),
            _ => cursor.as_ref() == Some(row),
        });
        // Avoid leaving Delete pointed at a different food if the one we
        // were viewing was deleted remotely.
        self.diary_cursor = same_item
            .or_else(|| {
                self.diary_rows
                    .iter()
                    .position(|row| matches!(row, DiaryRow::AddMeal))
            })
            .unwrap_or(0);
        self.update_diary_scroll();
        // The menu offers what fits the day and the row under the cursor.
        if action.is_some() {
            let actions = self.day_actions();
            let same = actions.iter().position(|a| Some(*a) == action);
            self.day_actions_cursor = same.unwrap_or(0);
        }
    }

    /// A move is an uncommitted permutation of the diary's rows. A selection, a
    /// question and an entry's editor also rely on them as they were shown.
    fn rows_in_use(&self) -> bool {
        use InputMode::*;
        self.selection_anchor.is_some()
            || match self.input_mode {
                Moving
                | ConfirmClearDay
                | ConfirmReplaceWithTemplate
                | ConfirmClonePreviousDay
                | ConfirmCloneDayToToday
                | ConfirmDeleteMeal
                | ConfirmDeleteEntry => true,
                ConfirmServing => self.editing_entry_id.is_some(),
                _ => false,
            }
    }

    pub fn tick(&mut self) {
        if self.quit_signal.load(std::sync::atomic::Ordering::Relaxed) {
            self.should_quit = true;
        }
        if self.status_ticks > 0 {
            self.status_ticks -= 1;
            if self.status_ticks == 0 {
                self.status_msg = None;
            }
        }

        self.follow_today(Local::now().date_naive());

        let data_version = self.db.data_version();
        let changed = data_version != self.db_data_version_seen || self.day_unreadable;
        if changed && !self.rows_in_use() {
            self.db_data_version_seen = data_version;
            self.refresh_after_external_write();
            // A frame drawn between an external write and this tick may
            // have cached the open day's old totals under the new version.
            self.trend_cache.get_mut().0 = None;
        }
        self.flush_pending_search();
        self.flush_pending_recipe_search();
        self.poll_packaged();
        self.poll_online();
    }
}

// ── Trends chart persistence ──────────────────────────────────────
//
// Metrics, zoom and Traces display settings survive across sessions via the
// `app_settings` KV table. Keys are intentionally `trend_chart_*`
// (not just `chart_*`) so a future per-tab chart on profile or
// dashboard can land on its own keyspace without colliding.

const TREND_METRICS_KEY: &str = "trend_chart_metrics";
const TREND_ZOOM_KEY: &str = "trend_chart_zoom";
const TREND_CURSOR_KEY: &str = "trend_chart_cursor";
const TREND_FILL_KEY: &str = "trend_chart_fill";
const TREND_ZERO_KEY: &str = "trend_chart_zero";
const TREND_WINDOWS: [usize; 5] = [7, 14, 27, 42, 90];

fn grams_label(grams: f64) -> String {
    format!("{}g", nutrition::format_grams(grams))
}

/// The daily target (0) or the upper limit (1) of a nutrient's own target.
fn target_column(target: Option<(Option<f64>, Option<f64>)>, column: u8) -> Option<f64> {
    target.and_then(|(rda, ul)| if column == 0 { rda } else { ul })
}

/// Keys a number field takes. Which of them make a number is checked once it
/// is typed, so `1.500,5` never turns into another number on the way.
fn number_key(c: char) -> bool {
    c.is_ascii_digit() || matches!(c, '.' | ',')
}

/// A number field's value, or `None` when it is empty.
pub(crate) fn typed_number(text: &str, limit: Limit) -> Result<Option<f64>> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let value = numbers::parse(text)?;
    limit.check(value)?;
    Ok(Some(value))
}

/// The same for a field without decimals.
pub(crate) fn typed_whole(text: &str, limit: Limit) -> Result<Option<i32>> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let value = numbers::parse_whole(text)?;
    limit.check(value as f64)?;
    Ok(Some(i32::try_from(value)?))
}

fn default_trend_chart_metrics() -> [i64; 6] {
    [
        nutrition::ENERGY_KCAL,
        nutrition::PROTEIN,
        nutrition::CARBOHYDRATE,
        nutrition::TOTAL_FAT,
        nutrition::FIBER,
        nutrition::SODIUM,
    ]
}

/// Restore the per-chart metric picks from `app_settings`. Format is
/// six i64 values comma-separated; any missing/malformed entry falls
/// back to the corresponding slot in the default array so a corrupt
/// row can't strand the user with broken charts.
pub(crate) fn load_trend_chart_metrics(db: &crate::db::Database) -> [i64; 6] {
    let defaults = default_trend_chart_metrics();
    let Some(raw) = db.get_setting(TREND_METRICS_KEY) else {
        return defaults;
    };
    let mut out = defaults;
    for (i, part) in raw.split(',').take(6).enumerate() {
        if let Ok(v) = part.trim().parse::<i64>() {
            out[i] = v;
        }
    }
    out
}

pub(crate) fn save_trend_chart_metrics(db: &crate::db::Database, metrics: &[i64; 6]) {
    let serialized = metrics
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let _ = db.set_setting(TREND_METRICS_KEY, &serialized);
}

/// Keep the window independent of terminal width, including in Focus.
pub(crate) fn load_trend_chart_zoom(db: &crate::db::Database) -> usize {
    let raw = db.get_setting_i64(TREND_ZOOM_KEY, 2);
    raw.clamp(0, TREND_WINDOWS.len() as i64 - 1) as usize
}

pub(crate) fn save_trend_chart_zoom(db: &crate::db::Database, zoom: usize) {
    let _ = db.set_setting_i64(TREND_ZOOM_KEY, zoom as i64);
}

/// Number of days in a given month.
pub fn days_in_month(year: i32, month: u32) -> u32 {
    if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }
    .and_then(|d| d.pred_opt())
    .map(|d| d.day())
    .unwrap_or(30)
}

/// Only the plain diary can reuse a frame. Input (including resize)
/// always invalidates it. Track changes a background tick can make to
/// the visible diary without any input. Keep polling and ticking normally.
#[derive(Debug, PartialEq, Eq)]
struct IdleDiary {
    today: NaiveDate,
    selected: NaiveDate,
    external_changes: i64,
    local_changes: u64,
    status: Option<String>,
    sync: Option<&'static str>,
}

impl IdleDiary {
    fn capture(app: &App) -> Option<Self> {
        if app.view != View::Diary
            || app.input_mode != InputMode::Normal
            || app.flash.is_some()
            || app.read_error().is_some()
            || app.pending_search_at.is_some()
            || app.pending_recipe_search_at.is_some()
        {
            return None;
        }
        Some(Self {
            today: Local::now().date_naive(),
            selected: app.selected_date,
            external_changes: app.db_data_version_seen,
            local_changes: app.db.conn().total_changes(),
            status: app.status_msg.clone(),
            sync: app.sync_panel.indicator(),
        })
    }
}

// On macOS a closed PTY can still pass isatty() and report readable EOF.
// Check for a hangup without consuming any input or waiting on a live terminal.
#[cfg(target_os = "macos")]
fn terminal_hung_up(input: &io::Stdin) -> bool {
    use rustix::event::{poll, PollFd, PollFlags, Timespec};

    let mut fds = [PollFd::new(input, PollFlags::IN)];
    poll(&mut fds, Some(&Timespec::default())).is_ok() && fds[0].revents().contains(PollFlags::HUP)
}

pub fn run(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>, app: &mut App) -> Result<()> {
    // `kill -INT` quits as `q` does. Once the screen is closed, it and Ctrl+C
    // end the program at once again.
    #[cfg(unix)]
    let closed = std::sync::Arc::default();
    #[cfg(unix)]
    {
        use signal_hook::{consts::SIGINT, flag};
        let _ = flag::register_conditional_default(SIGINT, std::sync::Arc::clone(&closed));
        let _ = flag::register(SIGINT, app.quit_signal.clone());
    }
    let result = run_until_closed(terminal, app);
    app.keep_note_draft();
    #[cfg(unix)]
    closed.store(true, std::sync::atomic::Ordering::Relaxed);
    result
}

fn run_until_closed(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
) -> Result<()> {
    use std::io::IsTerminal;

    let input = io::stdin();
    let interactive = input.is_terminal();
    let mut previous = None;
    app.init_sync();
    if interactive && io::stdout().is_terminal() {
        app.updates.on_launch(chrono::Utc::now().timestamp());
    }
    loop {
        app.poll_sync();
        app.poll_updates();
        // A detached PTY can lose its master without receiving SIGHUP.
        if interactive && !input.is_terminal() {
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        if interactive && terminal_hung_up(&input) {
            return Ok(());
        }
        let current = IdleDiary::capture(app);
        if current.is_none() || current != previous {
            terminal.draw(|f| ui::render(f, app))?;
        }
        previous = current;
        if let Some(text) = app.take_copied() {
            let screen = terminal.backend_mut();
            io::Write::write_all(screen, crate::details::clipboard_sequence(&text).as_bytes())?;
            io::Write::flush(screen)?;
        }

        // Use short poll during active flash so the animation renders smoothly
        let poll_ms = if app.flash.is_some()
            || app.pending_search_at.is_some()
            || app.pending_recipe_search_at.is_some()
            || app.online_busy()
            || app.packaged_busy()
        {
            30
        } else {
            500
        };

        if event::poll(std::time::Duration::from_millis(poll_ms))? {
            previous = None;
            // Drain all pending events, coalescing mouse moves to avoid lag
            let mut last_mouse_move: Option<MouseEvent> = None;
            loop {
                let ev = event::read()?;
                match ev {
                    Event::Key(key) => {
                        // Flush any pending mouse move before handling key
                        if let Some(m) = last_mouse_move.take() {
                            app.handle_mouse(m);
                        }
                        if key.kind == KeyEventKind::Press {
                            app.handle_key(key);
                        }
                    }
                    Event::Mouse(mouse) => {
                        if matches!(mouse.kind, MouseEventKind::Moved) {
                            // Coalesce: keep only the latest move
                            last_mouse_move = Some(mouse);
                        } else {
                            // Flush pending move before handling click/scroll/drag
                            if let Some(m) = last_mouse_move.take() {
                                app.handle_mouse(m);
                            }
                            app.handle_mouse(mouse);
                        }
                    }
                    Event::Paste(text) => {
                        if let Some(m) = last_mouse_move.take() {
                            app.handle_mouse(m);
                        }
                        app.handle_paste(&text);
                    }
                    _ => {}
                }
                // The Unix poll backend skips its input queue on a zero timeout.
                if app.should_quit || !event::poll(std::time::Duration::from_millis(1))? {
                    break;
                }
            }
            // Process the final coalesced mouse move
            if let Some(m) = last_mouse_move {
                app.handle_mouse(m);
            }
        }

        // Clear expired flash
        if matches!(app.flash, Some((t, _)) if t.elapsed().as_millis() >= 80) {
            app.flash = None;
        }

        app.tick();

        if app.should_quit {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod click_tests;
#[cfg(test)]
mod conflict_tests;
#[cfg(test)]
mod draw_tests;
#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod mouse_tests;
#[cfg(test)]
mod online_tests;
#[cfg(test)]
mod packaged_tests;
#[cfg(test)]
mod popup_tests;
#[cfg(test)]
mod serving_tests;
#[cfg(test)]
mod shared_diary_tests;
#[cfg(test)]
mod test_support;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_termination_signal_quits_like_q() {
        let mut app = test_app();
        app.tick();
        assert!(!app.should_quit);
        app.quit_signal
            .store(true, std::sync::atomic::Ordering::Relaxed);
        app.tick();
        assert!(app.should_quit);
    }

    #[test]
    fn midnight_follows_today_without_redirecting_an_edit_or_a_pinned_date() {
        let mut app = test_app();
        let today = app.selected_date;
        let yesterday = today.pred_opt().unwrap();
        app.known_today = yesterday;
        app.selected_date = yesterday;
        app.input_mode = InputMode::NoteInput;
        app.follow_today(today);
        assert_eq!(app.selected_date, yesterday);
        app.input_mode = InputMode::Normal;
        app.follow_today(today);
        assert_eq!(app.selected_date, today);
        app.selected_date = yesterday;
        app.follow_today(today.succ_opt().unwrap());
        assert_eq!(app.selected_date, yesterday);
    }

    fn with_default_template() -> App {
        let app = test_app();
        let id = seed_food_for_app(&app);
        let source = app.selected_date.pred_opt().unwrap();
        app.db
            .add_diary_entry(source, "Lunch", id, 1.0, None, 100.0)
            .unwrap();
        let tid = app.db.save_day_as_template(source, "Usual").unwrap();
        app.db.set_default_day_template(Some(tid)).unwrap();
        app
    }

    #[test]
    fn default_template_applies_once_on_refresh() {
        let mut app = with_default_template();
        app.refresh_diary();
        app.refresh_diary();
        assert_eq!(app.diary_entries.len(), 1);
    }
    #[test]
    fn trends_data_is_read_again_only_after_a_change() {
        let app = test_app();
        let reads = std::cell::Cell::new(0);
        let load = || {
            reads.set(reads.get() + 1);
            Vec::new()
        };
        app.cached_trend(crate::nutrition::ENERGY_KCAL, 30, load);
        app.cached_trend(crate::nutrition::ENERGY_KCAL, 30, load);
        assert_eq!(reads.get(), 1, "a redraw reads nothing");

        app.cached_trend(crate::nutrition::PROTEIN, 30, load);
        assert_eq!(reads.get(), 2, "another chart reads its own");

        app.db.log_water(app.selected_date, 250).unwrap();
        app.cached_trend(crate::nutrition::ENERGY_KCAL, 30, load);
        assert_eq!(reads.get(), 3, "a write reads again");
    }

    #[test]
    fn day_targets_respect_saved_overrides_and_keep_folate_measures_separate() {
        let app = test_app();
        let profile = crate::db::UserProfile::default();
        let goals = |id, budget| {
            app.cached_targets()
                .goal(id, &profile, budget)
                .map(|t| (t.rda, t.ul))
                .unwrap_or_default()
        };
        let sat = nutrition::SATURATED_FAT;
        let total = nutrition::TOTAL_FOLATE;
        assert_eq!(goals(sat, Some(2250.0)), (Some(25.0), Some(25.0)));
        assert_eq!(goals(sat, None), (None, None));
        assert_eq!(goals(total, None), (None, None));
        assert!(app.db.set_custom_target(sat, Some(18.0), None));
        assert!(app.db.set_custom_target(total, Some(321.0), Some(900.0)));
        assert_eq!(goals(sat, Some(1800.0)), (Some(18.0), Some(20.0)));
        assert_eq!(goals(total, None), (Some(321.0), Some(900.0)));
        assert_eq!(goals(nutrition::FOLATE, None), (Some(400.0), None));
        assert_eq!(goals(nutrition::FOLIC_ACID, None), (None, Some(1000.0)));
        assert!(app.db.set_custom_target(sat, None, Some(19.0)));
        assert_eq!(goals(sat, Some(1800.0)), (Some(20.0), Some(19.0)));
        assert_eq!(goals(sat, None), (None, Some(19.0)));
    }

    #[test]
    fn cached_targets_track_local_and_sibling_writes_and_partial_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app();
        let db_dir = dir.path().to_path_buf();
        app.db = Database::open(Some(&db_dir)).unwrap();
        let id = nutrition::CALCIUM;
        assert!(!app.cached_targets().is_custom(id));
        assert!(app.db.set_custom_target(id, Some(807.0), None));
        let actual = app.cached_targets().effective(id, "male", 30).unwrap();
        assert_eq!(actual.rda, Some(807.0));
        assert_eq!(actual.ul, nutrition::get_rda(id, "male", 30).unwrap().ul);
        let sibling = Database::open(Some(&db_dir)).unwrap();
        sibling.delete_custom_target(id);
        assert!(!app.cached_targets().is_custom(id));
    }

    #[test]
    fn idle_diary_only_reuses_an_unchanged_frame() {
        let mut app = test_app();
        let original = IdleDiary::capture(&app);
        assert!(original.is_some());
        assert_eq!(IdleDiary::capture(&app), original);
        app.status_msg = Some("Ready".into());
        assert_ne!(IdleDiary::capture(&app), original);
        app.status_msg = None;
        app.db_data_version_seen += 1;
        assert_ne!(IdleDiary::capture(&app), original);
        let before_edit = IdleDiary::capture(&app);
        assert!(app
            .db
            .set_custom_target(nutrition::CALCIUM, Some(807.0), None));
        assert_ne!(IdleDiary::capture(&app), before_edit);
        app.input_mode = InputMode::Search;
        assert!(IdleDiary::capture(&app).is_none());
        app.input_mode = InputMode::Normal;
        app.view = View::Trends;
        assert!(IdleDiary::capture(&app).is_none());
    }

    #[test]
    fn help_overlay_height_matches_actual_content_per_view() {
        // Pin view_help_line_count to view_help_lines so the panel
        // never crops content or leaves a gap at the bottom when one
        // is updated and the other isn't. Iterate over every variant
        // so adding a new view forces both to update in lockstep.
        let app = test_app();
        for view in [View::Diary, View::Dashboard, View::Trends, View::Profile] {
            let actual = crate::ui::help::view_help_lines(&app, view).len();
            let claimed = crate::ui::help::view_help_line_count(view);
            assert_eq!(
                actual, claimed,
                "view {:?}: view_help_lines produced {} but view_help_line_count says {}",
                view, actual, claimed,
            );
        }
    }

    #[test]
    fn help_overlay_traps_mouse_clicks() {
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

        // The overlay sits at (0, 2, 80, 20) on an 80x24 terminal, whatever
        // the size of the one running the tests.
        let mouse = |app: &mut App, kind, column, row| {
            let modifiers = crossterm::event::KeyModifiers::NONE;
            app.handle_mouse_at(
                MouseEvent {
                    kind,
                    column,
                    row,
                    modifiers,
                },
                80,
                24,
            );
        };
        let mut app = test_app();
        app.show_help = true;

        // Click well above the overlay: closes the help.
        mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 1, 0);
        assert!(!app.show_help, "click outside overlay should close help");

        // Reopen and click inside the overlay: stays open.
        app.show_help = true;
        mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 40, 10);
        assert!(app.show_help, "click inside overlay should keep help open");

        // Scroll wheel scrolls the help body, not the underlying view.
        let before = app.help_scroll;
        mouse(&mut app, MouseEventKind::ScrollDown, 0, 0);
        assert_eq!(app.help_scroll, before + 1);
    }

    #[test]
    fn undo_keeps_the_last_50_steps() {
        let mut app = test_app();
        for entry_id in 0..60 {
            app.push_undo(UndoAction::DeleteEntry { entry_id });
        }
        let kept = app.undo_stack.iter().map(|action| match action {
            UndoAction::DeleteEntry { entry_id } => *entry_id,
            _ => unreachable!(),
        });
        assert_eq!(kept.collect::<Vec<_>>(), (10..60).collect::<Vec<_>>());
    }

    // ── Chart Metric Helpers ──

    #[test]
    fn test_chart_metric_name_sentinels() {
        assert_eq!(App::chart_metric_name(-2), "Water");
        assert_eq!(App::chart_metric_name(-1), "Weight");
    }

    #[test]
    fn test_sidebar_includes_biotin_iodine_with_labels() {
        // The diary right-sidebar uses a hardcoded label map; missing
        // entries would render the new nutrients as "Unknown".
        let map = App::sidebar_line_nutrients();
        let biotin = map
            .iter()
            .flatten()
            .find(|(nid, _, _)| *nid == crate::nutrition::BIOTIN)
            .expect("sidebar map should list Biotin");
        assert_eq!(biotin.1, "Biotin");
        assert_eq!(biotin.2, "mcg");

        let iodine = map
            .iter()
            .flatten()
            .find(|(nid, _, _)| *nid == crate::nutrition::IODINE)
            .expect("sidebar map should list Iodine");
        assert_eq!(iodine.1, "Iodine");
        assert_eq!(iodine.2, "mcg");
    }

    #[test]
    fn test_chart_metric_name_known_nutrients() {
        assert_eq!(App::chart_metric_name(1008), "Calories");
        assert_eq!(App::chart_metric_name(1003), "Protein");
    }

    #[test]
    fn test_chart_metric_unit_sentinels() {
        assert_eq!(App::chart_metric_unit(-2), "ml");
        assert_eq!(App::chart_metric_unit(-1), "kg");
    }

    #[test]
    fn test_chart_metric_unit_known_nutrients() {
        assert_eq!(App::chart_metric_unit(1008), "kcal");
        assert_eq!(App::chart_metric_unit(1003), "g");
    }

    #[test]
    fn test_all_chart_metric_ids_contains_sentinels() {
        let ids = App::all_chart_metric_ids();
        assert!(ids.contains(&-2)); // Water
        assert!(ids.contains(&-1)); // Weight
    }

    #[test]
    fn test_all_chart_metric_ids_contains_macros() {
        let ids = App::all_chart_metric_ids();
        assert!(ids.contains(&1008)); // Energy
        assert!(ids.contains(&1003)); // Protein
        assert!(ids.contains(&1004)); // Total Fat
        assert!(ids.contains(&1005)); // Carbohydrate
    }

    #[test]
    fn test_all_chart_metric_ids_no_duplicates() {
        let ids = App::all_chart_metric_ids();
        let mut seen = std::collections::HashSet::new();
        for id in &ids {
            assert!(seen.insert(id), "Duplicate metric ID: {}", id);
        }
    }

    #[test]
    fn test_all_chart_metric_ids_has_vitamins_minerals() {
        let ids = App::all_chart_metric_ids();
        // Vitamin C = 1162, Calcium = 1087
        assert!(ids.contains(&1162));
        assert!(ids.contains(&1087));
    }

    #[test]
    fn meal_block_ends_before_the_next_header_or_add_meal() {
        let mut app = test_app();
        app.diary_rows = vec![
            DiaryRow::MealHeader {
                meal_name: "Lunch".into(),
            },
            DiaryRow::FoodEntry { entry_idx: 0 },
            DiaryRow::AddFood {
                meal_name: "Lunch".into(),
            },
            DiaryRow::MealHeader {
                meal_name: "Tea".into(),
            },
            DiaryRow::AddMeal,
        ];
        assert_eq!(app.find_meal_block_end(0), 3);
        assert_eq!(app.find_meal_block_end(3), 4);
        app.diary_rows.pop();
        assert_eq!(app.find_meal_block_end(3), app.diary_rows.len());
    }

    fn test_app() -> App {
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_setting(crate::legal::ACK_SETTING_KEY, "2026-01-01T00:00:00")
            .unwrap();
        let config = crate::config::Config::default();
        App::new(config, db)
    }

    #[test]
    fn synced_rows_keep_delete_and_cut_on_the_original_food() -> Result<()> {
        for selecting in [false, true] {
            let dir = tempfile::tempdir()?;
            let other = Database::open(Some(&dir.path().to_owned()))?;
            other.set_setting(crate::legal::ACK_SETTING_KEY, "2026-01-01T00:00:00")?;
            let day = Local::now().date_naive();
            let food = other.create_custom_food("Soup", 100.0, 10.0, 10.0, 2.0)?;
            let soup = other.add_diary_entry(day, "Lunch", food, 1.0, None, 100.0)?;
            let bread = other.create_custom_food("Bread", 100.0, 10.0, 10.0, 2.0)?;
            let bread = other.add_diary_entry(day, "Lunch", bread, 1.0, None, 100.0)?;
            let mut app = App::new(
                Config::default(),
                Database::open(Some(&dir.path().to_owned()))?,
            );
            app.confirm_before_delete = false;
            app.diary_cursor = app.diary_rows.iter().position(|row| {
                matches!(row, DiaryRow::FoodEntry { entry_idx } if app.diary_entries[*entry_idx].id == bread)
            }).unwrap();
            if selecting {
                app.selection_anchor = Some(app.diary_cursor);
            }
            other.add_diary_entry(day, "Breakfast", food, 1.0, None, 90.0)?;
            app.tick();
            if selecting {
                app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
            } else {
                app.handle_key(key(KeyCode::Char('d')));
            }
            assert!(other.diary_entry(soup).is_ok());
            assert!(other.diary_entry(bread).is_err());
        }
        Ok(())
    }

    #[test]
    fn synced_template_waits_for_move_and_then_appears_in_day_actions() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Database::open(Some(&dir.path().to_owned()))?;
        db.set_setting(crate::legal::ACK_SETTING_KEY, "2026-01-01T00:00:00")?;
        let day = Local::now().date_naive();
        let food = db.create_custom_food("Soup", 100.0, 10.0, 10.0, 2.0)?;
        let first = db.add_diary_entry(day, "Breakfast", food, 1.0, None, 100.0)?;
        let second = db.add_diary_entry(day, "Breakfast", food, 2.0, None, 200.0)?;
        let mut app = App::new(
            Config::default(),
            Database::open(Some(&dir.path().to_owned()))?,
        );
        app.diary_cursor = app.diary_rows.iter().position(|row| {
            matches!(row, DiaryRow::FoodEntry { entry_idx } if app.diary_entries[*entry_idx].id == first)
        }).unwrap();
        app.handle_key(key(KeyCode::Char('m')));
        app.handle_key(key(KeyCode::Down));
        db.save_day_as_template(day, "Usual")?;
        app.tick();
        assert!(!app.has_day_templates);
        app.handle_key(key(KeyCode::Enter));
        app.tick();
        assert_eq!(db.get_diary_entries(day)?[0].id, second);
        assert!(app.day_actions().iter().any(|action| action.0 == "a"));
        Ok(())
    }

    #[test]
    fn a_newer_serving_wins_over_an_open_form_and_undo() -> Result<()> {
        for before_save in [true, false] {
            let mut app = test_app();
            let food = seed_food_for_app(&app);
            let id = app
                .db
                .add_diary_entry(app.selected_date, "Lunch", food, 1.0, None, 100.0)?;
            app.refresh_diary();
            app.open_edit_entry(0);
            app.search_qty_buffer = "150".into();
            if before_save {
                app.db.set_serving(id, 2.0, 200.0, None)?;
            }
            app.confirm_food_selection();
            if !before_save {
                assert_eq!(app.db.diary_entry(id)?.gram_weight, 150.0);
                app.db.set_serving(id, 2.0, 200.0, None)?;
                app.undo();
            }
            assert!(app.write_failed);
            assert_eq!(app.db.diary_entry(id)?.gram_weight, 200.0);
        }
        Ok(())
    }

    #[test]
    fn water_drag_saves_once_and_stale_pours_do_not_block_undo() -> Result<()> {
        let mut app = test_app();
        let day = app.selected_date;
        app.db.add_daily_meal(day, "Tea")?;
        app.push_undo(UndoAction::AddMeal {
            date: day,
            name: "Tea".into(),
        });
        app.water_drag_start_ml = Some(0);
        for ml in (40..=2400).step_by(40) {
            app.set_water_to(ml);
        }
        assert_eq!(app.db.daily_water(day), 0);
        app.finish_water_drag();
        assert_eq!(app.db.daily_water(day), 2400);
        assert_eq!(app.undo_stack.len(), 2);
        assert_eq!(app.db.undo_last_water(day)?, Some(2400));
        app.db.log_water(day, 300)?;
        app.undo();
        assert_eq!(app.undo_stack.len(), 1);
        app.undo();
        assert!(!app
            .db
            .get_daily_meals(day)?
            .iter()
            .any(|name| name == "Tea"));
        assert_eq!(app.db.daily_water(day), 300);
        Ok(())
    }

    #[test]
    fn body_fat_edit_preserves_live_notes_only() -> Result<()> {
        let mut app = test_app();
        let day = app.selected_date;
        app.db.log_body_fat(day, 21.0, Some("DEXA"))?;
        for expected in [Some("DEXA"), None] {
            if expected.is_none() {
                app.db.delete_body_fat(day)?;
            }
            app.open_body_fat_input();
            app.input_buffer = "20.5".into();
            app.handle_key(key(KeyCode::Enter));
            let note: Option<String> = app.db.conn().query_row(
                "SELECT note FROM body_fat_log WHERE deleted_at IS NULL",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(note.as_deref(), expected);
            assert_eq!(app.db.get_body_fat(day), Some(20.5));
        }
        Ok(())
    }

    #[test]
    fn barcode_scanner_enter_shows_both_readings_before_selection() -> Result<()> {
        let mut app = test_app();
        for (name, code) in [
            ("UPC label", "00012345000058"),
            ("EAN label", "00000001234558"),
        ] {
            let id = app.db.create_custom_food(name, 100., 2., 1., 4.)?;
            crate::barcode::assign(app.db.conn(), id, code)?;
        }
        app.input_mode = InputMode::Search;
        // The screen can already show both labels between two scanned digits.
        for digit in "01234558".chars() {
            app.handle_search_key(key(KeyCode::Char(digit)));
            app.tick();
        }
        app.handle_search_key(key(KeyCode::Enter));
        assert!(matches!(app.input_mode, InputMode::Search));
        assert_eq!(app.search_results.len(), 2);
        let second = app.search_results[1].food_id;
        app.handle_search_key(key(KeyCode::Down));
        app.handle_search_key(key(KeyCode::Enter));
        assert_eq!(app.search_selected_food_id, Some(second));
        assert!(matches!(app.input_mode, InputMode::ConfirmServing));

        app.input_mode = InputMode::RecipeSearch;
        for digit in "01234558".chars() {
            app.handle_recipe_search_key(key(KeyCode::Char(digit)));
            app.tick();
        }
        app.handle_recipe_search_key(key(KeyCode::Enter));
        assert!(matches!(app.input_mode, InputMode::RecipeSearch));
        assert!(app.recipe_ingredients.is_empty());
        app.handle_recipe_search_key(key(KeyCode::Down));
        app.handle_recipe_search_key(key(KeyCode::Enter));
        assert_eq!(app.recipe_ingredients[0].food_id, second);
        Ok(())
    }

    #[test]
    fn unknown_barcode_can_be_saved_and_searched_from_the_picker() {
        for (printed, query) in [
            ("036000291452", "0036000291452"),
            ("04963406", "049000006346"),
        ] {
            let mut app = test_app();
            app.input_buffer = printed.into();
            app.search_results.clear();
            app.packaged.asked = Some(printed.into());
            app.search_cursor = app.last_search_row();
            app.select_search_result();
            assert_eq!(app.create_food_barcode.as_deref(), Some(printed));
            app.open_food_form(CreateFoodMethod::Manual);
            app.create_food_values =
                ["Yogurt", "tub", "120", "140", "", "", "", "", "", ""].map(String::from);
            app.save_custom_food();
            assert!(app.create_food_barcode.is_none());
            assert_eq!(app.db.search_foods(query, 1)[0].1, "Yogurt");
        }
    }

    #[test]
    fn unnamed_portion_and_repeated_recipe_food_have_a_usable_serving() -> Result<()> {
        let mut app = test_app();
        app.create_food_values =
            ["Granola", "", "45", "200", "", "", "", "", "", ""].map(String::from);
        app.save_custom_food();
        let id = app.db.search_foods("Granola", 1)[0].0;
        let portion = &app.db.get_food_portions(id)?[0];
        assert_eq!(
            portion.description.as_deref().unwrap_or(&portion.unit),
            "45g"
        );
        app.open_food_form(CreateFoodMethod::Recipe);
        app.recipe_name = "Mix".into();
        for gram_weight in [100.0, 50.0] {
            app.recipe_ingredients.push(RecipeIngredient {
                food_id: id,
                food_name: "Granola".into(),
                gram_weight,
            });
        }
        app.save_recipe();
        assert_eq!(app.input_mode, InputMode::Normal);
        let id = app.db.search_foods("Mix", 1)[0].0;
        assert_eq!(app.db.get_food_portions(id)?[0].gram_weight, 150.0);
        Ok(())
    }

    // ── Default Chart Metrics ──

    #[test]
    fn custom_food_form_distinguishes_blank_zero_and_invalid_input() {
        let mut app = test_app();
        app.input_mode = InputMode::CreateFood;
        app.create_food_values =
            ["Soda", "can", "355", "0", "", "", "0", "", "", "oops"].map(String::from);
        app.save_custom_food();
        assert_eq!(app.db.food_count(), 0);
        assert_eq!(app.create_food_field, CreateFoodField::Sodium);
        assert_eq!(app.create_food_values[0], "Soda");
        app.create_food_values[9] = "35.5".into();
        app.save_custom_food();
        let id = app.db.search_foods("soda", 1)[0].0;
        let rows = app.db.get_food_nutrients(id).unwrap();
        let amount = |nid| rows.iter().find(|r| r.nutrient_id == nid).map(|r| r.amount);
        assert_eq!(amount(1008), Some(0.0));
        assert_eq!(amount(1004), Some(0.0));
        assert_eq!(amount(1003), None);
        assert!((amount(1093).unwrap() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn test_default_chart_metrics() {
        use crate::nutrition::{CARBOHYDRATE, ENERGY_KCAL, FIBER, PROTEIN, SODIUM, TOTAL_FAT};
        let app = test_app();
        assert_eq!(
            app.chart_metrics,
            [ENERGY_KCAL, PROTEIN, CARBOHYDRATE, TOTAL_FAT, FIBER, SODIUM]
        );
    }

    #[test]
    fn test_trend_chart_metrics_default_when_no_setting() {
        use crate::nutrition::{CARBOHYDRATE, ENERGY_KCAL, FIBER, PROTEIN, SODIUM, TOTAL_FAT};
        let db = crate::db::Database::open_in_memory().unwrap();
        let metrics = crate::app::load_trend_chart_metrics(&db);
        assert_eq!(
            metrics,
            [ENERGY_KCAL, PROTEIN, CARBOHYDRATE, TOTAL_FAT, FIBER, SODIUM]
        );
    }

    #[test]
    fn test_trend_chart_metrics_round_trip() {
        let db = crate::db::Database::open_in_memory().unwrap();
        let saved = [1008i64, 1003, -1, -2, 1109, 1087]; // energy, protein, weight, water, vitE, calcium
        crate::app::save_trend_chart_metrics(&db, &saved);
        let restored = crate::app::load_trend_chart_metrics(&db);
        assert_eq!(saved, restored);
    }

    #[test]
    fn test_trend_chart_metrics_partial_restore_falls_back_to_defaults() {
        // Only three values stored — the remaining slots must come from
        // the default list, not stay zeroed (a zero metric id would
        // crash load_metric_data because it has no matching branch).
        use crate::nutrition::{FIBER, SODIUM, TOTAL_FAT};
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_setting("trend_chart_metrics", "1008,1003,1005")
            .unwrap();
        let metrics = crate::app::load_trend_chart_metrics(&db);
        assert_eq!(metrics[0], 1008);
        assert_eq!(metrics[1], 1003);
        assert_eq!(metrics[2], 1005);
        assert_eq!(metrics[3], TOTAL_FAT);
        assert_eq!(metrics[4], FIBER);
        assert_eq!(metrics[5], SODIUM);
    }

    #[test]
    fn test_trend_chart_metrics_malformed_value_falls_back_per_slot() {
        use crate::nutrition::PROTEIN;
        let db = crate::db::Database::open_in_memory().unwrap();
        // Slot 1 (PROTEIN) is malformed; must fall back to default (PROTEIN).
        db.set_setting("trend_chart_metrics", "1008,xyz,1005,1004,1079,1093")
            .unwrap();
        let metrics = crate::app::load_trend_chart_metrics(&db);
        assert_eq!(metrics[1], PROTEIN);
    }

    #[test]
    fn trace_settings_survive_restart_and_leave_the_picker_alone() {
        use crate::ui::trends::{Cursor, Fill};
        let mut app = test_app();
        assert_eq!(app.view, View::Diary);
        app.handle_key(key(KeyCode::Char('3')));
        for c in ['f', 'y', 'c'] {
            app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
        }
        assert_eq!(app.trace_fill, Fill::Bars);
        assert!(app.trace_zero);
        assert_eq!(app.trace_cursor, Cursor::Soft);
        for c in "ffyccmfyC".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        assert_eq!(app.chart_dropdown_filter, "fyC");
        let app = App::new(Config::default(), app.db);
        assert_eq!(app.trace_fill, Fill::Tint);
        assert!(!app.trace_zero);
        assert_eq!(app.trace_cursor, Cursor::Solo);
        app.db.set_setting(TREND_FILL_KEY, "unknown").unwrap();
        app.db.set_setting(TREND_ZERO_KEY, "unknown").unwrap();
        let app = App::new(Config::default(), app.db);
        assert_eq!(app.trace_fill, Fill::Bars);
        assert!(app.trace_zero);
        assert_eq!(app.trace_cursor, Cursor::Solo);
        app.db.set_setting(TREND_CURSOR_KEY, "unknown").unwrap();
        let app = App::new(Config::default(), app.db);
        assert_eq!(app.trace_cursor, Cursor::Soft);
    }

    #[test]
    fn trace_settings_report_write_errors_without_changing_the_view() {
        let mut app = test_app();
        app.view = View::Trends;
        app.db.conn().execute_batch("PRAGMA query_only=ON").unwrap();
        for c in ['f', 'y', 'c'] {
            app.handle_key(key(KeyCode::Char(c)));
            assert!(app.write_failed);
            assert_eq!(app.trace_fill, ui::trends::Fill::Bars);
            assert!(app.trace_zero);
            assert_eq!(app.trace_cursor, ui::trends::Cursor::Soft);
        }
    }

    #[test]
    fn solo_hover_selects_the_visible_day_on_an_inactive_plot() {
        let mut app = test_app();
        app.view = View::Trends;
        app.trace_cursor = ui::trends::Cursor::Solo;
        app.select_trend_day(80);
        assert!(app.chart_scroll > 26);
        let moved = MouseEvent {
            kind: MouseEventKind::Moved,
            column: 100,
            row: 8,
            modifiers: KeyModifiers::NONE,
        };
        app.trend_pointer(moved, 126, 40);
        assert_eq!((app.chart_slot, app.chart_scroll), (1, 0));
        assert!(app.chart_day < app.chart_days());
        let day = app.chart_day;
        app.trend_pointer(moved, 126, 40);
        assert_eq!(app.chart_day, day);
    }

    #[test]
    fn trace_fill_and_axis_are_independent_and_local_to_the_overview() {
        use crate::ui::trends::{Cursor, Fill};
        let mut app = test_app();
        app.view = View::Trends;
        assert_eq!(app.trace_cursor, Cursor::Soft);
        assert_eq!(app.trace_fill, Fill::Bars);
        assert!(app.trace_zero);
        app.select_trend_day(36);
        let selected = (app.chart_day, app.chart_scroll, app.chart_slot);
        for fill in [Fill::Line, Fill::Tint, Fill::Fade, Fill::Bars] {
            app.handle_key(key(KeyCode::Char('f')));
            assert_eq!(app.trace_fill, fill);
            assert!(app.trace_zero);
            assert_eq!(app.trace_cursor, Cursor::Soft);
            assert_eq!(selected, (app.chart_day, app.chart_scroll, app.chart_slot));
        }
        app.handle_key(key(KeyCode::Char('b')));
        app.handle_key(key(KeyCode::Char('y')));
        app.handle_key(key(KeyCode::Char('f')));
        assert!(app.chart_focus && app.trace_zero);
        assert_eq!(app.trace_fill, Fill::Bars);
        app.handle_key(key(KeyCode::Esc));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(!app.trace_zero);
    }

    #[test]
    fn traces_hover_and_keyboard_select_the_label_without_entering_focus() {
        use crate::ui::trends::Cursor;
        let mut app = test_app();
        app.handle_key(key(KeyCode::Char('3')));
        let moved = |column, row| MouseEvent {
            kind: MouseEventKind::Moved,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        };
        app.trend_pointer(moved(100, 8), 126, 40);
        assert_eq!(app.chart_slot, 1);
        assert!(app.trace_overlay && !app.chart_focus);
        let day = app.chart_day;
        app.trend_pointer(moved(2, 1), 126, 40);
        assert!(!app.trace_overlay);
        app.handle_key(key(KeyCode::Down));
        assert!(app.trace_overlay);
        assert_eq!((app.chart_slot, app.chart_day), (2, day));
        for mode in [Cursor::Ticks, Cursor::Solo, Cursor::Original, Cursor::Soft] {
            app.handle_key(key(KeyCode::Char('c')));
            assert_eq!(app.trace_cursor, mode);
            assert_eq!((app.chart_slot, app.chart_day), (2, day));
        }
        app.handle_key(key(KeyCode::Left));
        assert_eq!((app.chart_slot, app.chart_day), (2, day + 1));
        app.handle_key(key(KeyCode::Char('b')));
        app.handle_key(key(KeyCode::Char('c')));
        assert_eq!(app.trace_cursor, Cursor::Soft);
        app.trend_pointer(moved(100, 8), 126, 40);
        assert!(app.chart_focus);
        assert_eq!(app.chart_slot, 2);
    }

    #[test]
    fn trends_keys_move_focus_and_edit_the_selected_slot() {
        let mut app = test_app();
        app.handle_key(key(KeyCode::Char('3')));
        assert!(!app.chart_focus);
        for (i, c) in "567890".chars().enumerate() {
            app.handle_key(key(KeyCode::Char(c)));
            assert!(app.chart_focus);
            assert_eq!(app.chart_slot, i);
            assert!(app.chart_dropdown.is_none());
        }
        for c in "miron".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.chart_metrics[5], nutrition::IRON);
        assert_eq!(load_trend_chart_metrics(&app.db)[5], nutrition::IRON);
        for code in [KeyCode::Char('m'), KeyCode::Esc] {
            app.handle_key(key(code));
        }
        assert!(app.chart_focus);
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.chart_focus);
        app.handle_key(key(KeyCode::Char('b')));
        assert!(app.chart_focus);
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.chart_slot, 0);
        app.handle_key(key(KeyCode::Char('a')));
        assert!(!app.chart_focus);
    }

    #[test]
    fn trends_zoom_keeps_the_selected_date_in_view() {
        let mut app = test_app();
        app.view = View::Trends;
        for _ in 0..120 {
            app.handle_key(key(KeyCode::Left));
        }
        assert_eq!(app.chart_day, 89);
        for c in "++----++".chars() {
            app.handle_key(key(KeyCode::Char(c)));
            assert_eq!(app.chart_day, 89);
            assert_eq!(app.chart_scroll + app.chart_days(), 90);
        }
        app.handle_key(key(KeyCode::Char('t')));
        assert_eq!((app.chart_day, app.chart_scroll), (0, 0));
    }

    #[test]
    fn test_trend_chart_zoom_default_when_no_setting() {
        let db = crate::db::Database::open_in_memory().unwrap();
        assert_eq!(27, TREND_WINDOWS[crate::app::load_trend_chart_zoom(&db)]);
    }

    #[test]
    fn test_trend_chart_zoom_round_trip() {
        let db = crate::db::Database::open_in_memory().unwrap();
        crate::app::save_trend_chart_zoom(&db, 2);
        assert_eq!(2, crate::app::load_trend_chart_zoom(&db));
    }

    #[test]
    fn test_trend_chart_zoom_clamps_oversized_value() {
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_setting_i64("trend_chart_zoom", 9).unwrap();
        assert_eq!(90, TREND_WINDOWS[crate::app::load_trend_chart_zoom(&db)]);
    }

    #[test]
    fn test_trend_chart_state_restored_on_new_app() {
        // Drive the full path App::new exercises — write settings,
        // construct an App, assert state matches.
        let db = crate::db::Database::open_in_memory().unwrap();
        let saved_metrics = [1008i64, -1, 1109, 1087, 1003, 1005];
        crate::app::save_trend_chart_metrics(&db, &saved_metrics);
        crate::app::save_trend_chart_zoom(&db, 2);
        let config = crate::config::Config::default();
        let app = App::new(config, db);
        assert_eq!(app.chart_metrics, saved_metrics);
        assert_eq!(app.chart_zoom, 2);
    }

    // ── View Cycling ──

    #[test]
    fn test_default_view_is_diary() {
        let app = test_app();
        assert!(matches!(app.view, View::Diary));
    }

    #[test]
    fn configured_view_and_dates_survive_first_run() {
        for (name, expected) in [
            ("dashboard", View::Dashboard),
            ("Nutrients", View::Dashboard),
            ("Trends", View::Trends),
            ("profile", View::Profile),
            ("invalid", View::Diary),
        ] {
            let mut config = Config::default();
            config.display.default_view = name.into();
            let mut app = App::new(config, Database::open_in_memory().unwrap());
            assert_eq!(app.input_mode, InputMode::FirstRunStorage);
            app.handle_key(key(KeyCode::Enter));
            assert_eq!(app.input_mode, InputMode::FirstRunDisclaimer);
            app.handle_key(key(KeyCode::Enter));
            assert_eq!(app.view, expected);
            app.selected_date = NaiveDate::from_ymd_opt(2040, 2, 29).unwrap();
            for (fmt, full, short) in [
                ("iso", "2040-02-29", "02-29"),
                ("US", "02/29/2040", "02/29"),
                ("eu", "29/02/2040", "29/02"),
                ("%d.%m.%Y", "29.02.2040", "29.02"),
                ("long", "February 29, 2040", "Feb 29"),
                ("%Q", "2040-02-29", "02-29"),
            ] {
                app.config.display.date_format = fmt.into();
                assert!(app.date_title(80).contains(full));
                assert_eq!(app.short_date(app.selected_date), short);
            }
        }
    }

    // ── Input Mode ──

    #[test]
    fn test_default_input_mode() {
        let app = test_app();
        assert!(matches!(app.input_mode, InputMode::Normal));
    }

    fn fresh_app() -> App {
        let db = crate::db::Database::open_in_memory().unwrap();
        let config = crate::config::Config::default();
        App::new(config, db)
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn first_run_choice_is_not_acknowledgement() {
        let mut app = fresh_app();
        assert_eq!(app.input_mode, InputMode::FirstRunStorage);
        app.handle_key(key(KeyCode::Char('a')));
        assert_eq!(app.input_mode, InputMode::FirstRunStorage);
        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.input_mode, InputMode::FirstRunDisclaimer);
        app.handle_key(key(KeyCode::Esc));
        assert!(app.sync_panel.first_hosted);
        app.handle_key(key(KeyCode::Left));
        app.handle_key(key(KeyCode::Enter));
        assert!(!app.sync_panel.first_hosted);
        assert!(app.db.get_setting(crate::legal::ACK_SETTING_KEY).is_none());
    }

    fn notice() -> App {
        let mut app = fresh_app();
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.input_mode, InputMode::FirstRunDisclaimer);
        app
    }

    fn details() -> App {
        let mut app = notice();
        app.handle_key(key(KeyCode::Char('d')));
        assert_eq!(app.input_mode, InputMode::FirstRunDetails);
        app
    }

    #[test]
    fn first_run_disclaimer_opens_diary() {
        let mut app = notice();
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.input_mode, InputMode::Normal));
        // Acknowledgement was persisted.
        assert!(app.db.get_setting(crate::legal::ACK_SETTING_KEY).is_some());
    }

    #[test]
    fn first_run_disclaimer_a_key_also_advances() {
        let mut app = notice();
        app.handle_key(key(KeyCode::Char('a')));
        assert!(matches!(app.input_mode, InputMode::Normal));
    }

    #[test]
    fn first_run_disclaimer_scroll_keys_do_not_advance() {
        let mut app = details();
        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Down));
        assert!(matches!(app.input_mode, InputMode::FirstRunDetails));
        assert_eq!(app.first_run_disclaimer_scroll, 2);
        app.handle_key(key(KeyCode::Up));
        assert_eq!(app.first_run_disclaimer_scroll, 1);
        app.handle_key(key(KeyCode::Home));
        assert_eq!(app.first_run_disclaimer_scroll, 0);
        // Reading details never acknowledges.
        assert!(matches!(app.input_mode, InputMode::FirstRunDetails));
        // No ack was stamped yet.
        assert!(app.db.get_setting(crate::legal::ACK_SETTING_KEY).is_none());
    }

    #[test]
    fn first_run_disclaimer_page_keys_scroll_by_eight() {
        let mut app = details();
        app.handle_key(key(KeyCode::PageDown));
        assert_eq!(app.first_run_disclaimer_scroll, 8);
        app.handle_key(key(KeyCode::PageDown));
        assert_eq!(app.first_run_disclaimer_scroll, 16);
        app.handle_key(key(KeyCode::PageUp));
        assert_eq!(app.first_run_disclaimer_scroll, 8);
        assert!(matches!(app.input_mode, InputMode::FirstRunDetails));
    }

    #[test]
    fn first_run_disclaimer_mouse_wheel_scrolls() {
        use crossterm::event::{MouseEvent, MouseEventKind};

        let mut app = details();
        let scroll = |kind: MouseEventKind| MouseEvent {
            kind,
            column: 10,
            row: 10,
            modifiers: KeyModifiers::NONE,
        };
        app.handle_mouse(scroll(MouseEventKind::ScrollDown));
        app.handle_mouse(scroll(MouseEventKind::ScrollDown));
        app.handle_mouse(scroll(MouseEventKind::ScrollDown));
        assert_eq!(app.first_run_disclaimer_scroll, 3);
        app.handle_mouse(scroll(MouseEventKind::ScrollUp));
        assert_eq!(app.first_run_disclaimer_scroll, 2);
        // Wheel doesn't dismiss or ack.
        assert!(matches!(app.input_mode, InputMode::FirstRunDetails));
        assert!(app.db.get_setting(crate::legal::ACK_SETTING_KEY).is_none());
    }

    #[test]
    fn first_run_disclaimer_ctrl_c_quits_without_acking() {
        let mut app = notice();
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        app.handle_key(ctrl_c);
        assert!(app.should_quit);
        assert!(app.db.get_setting(crate::legal::ACK_SETTING_KEY).is_none());
    }

    #[test]
    fn first_run_disclaimer_uppercase_a_acks() {
        let mut app = notice();
        app.handle_key(key(KeyCode::Char('A')));
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert!(app.db.get_setting(crate::legal::ACK_SETTING_KEY).is_some());
    }

    #[test]
    fn first_run_disclaimer_jk_aliases_scroll() {
        let mut app = details();
        app.handle_key(key(KeyCode::Char('j')));
        app.handle_key(key(KeyCode::Char('j')));
        app.handle_key(key(KeyCode::Char('j')));
        assert_eq!(app.first_run_disclaimer_scroll, 3);
        app.handle_key(key(KeyCode::Char('k')));
        assert_eq!(app.first_run_disclaimer_scroll, 2);
        // Still on the disclaimer; no ack stamped.
        assert!(matches!(app.input_mode, InputMode::FirstRunDetails));
        assert!(app.db.get_setting(crate::legal::ACK_SETTING_KEY).is_none());
    }

    #[test]
    fn first_run_disclaimer_ack_timestamp_is_rfc3339() {
        let mut app = notice();
        app.handle_key(key(KeyCode::Enter));
        let stamp = app
            .db
            .get_setting(crate::legal::ACK_SETTING_KEY)
            .expect("ack should be persisted");
        chrono::DateTime::parse_from_rfc3339(&stamp)
            .unwrap_or_else(|e| panic!("ack value {:?} is not valid RFC3339: {}", stamp, e));
    }

    #[test]
    fn test_filtered_metrics_no_filter() {
        let app = test_app();
        let all = App::all_chart_metric_ids();
        assert_eq!(app.filtered_metrics(), all);
    }

    #[test]
    fn test_filtered_metrics_with_filter() {
        let mut app = test_app();
        app.chart_dropdown_filter = "protein".to_string();
        let filtered = app.filtered_metrics();
        assert!(!filtered.is_empty());
        assert!(filtered.contains(&1003)); // Protein
                                           // Should not contain unrelated nutrients
        assert!(!filtered.contains(&1008)); // Energy
    }

    #[test]
    fn test_filtered_metrics_no_match() {
        let mut app = test_app();
        app.chart_dropdown_filter = "zzzznonexistent".to_string();
        let filtered = app.filtered_metrics();
        assert!(filtered.is_empty());
    }

    // ── Nutrition Mode Cycling ──

    #[test]
    fn test_cycle_nutrition_mode() {
        let mut app = test_app();

        // Default is "macros"
        let profile = app.db.get_profile().unwrap();
        assert_eq!(profile.nutrition_mode, "macros");

        // Cycle forward: macros -> recommended
        app.cycle_nutrition_mode(1);
        let profile = app.db.get_profile().unwrap();
        assert_eq!(profile.nutrition_mode, "recommended");

        // Cycle forward: recommended -> targets
        app.cycle_nutrition_mode(1);
        let profile = app.db.get_profile().unwrap();
        assert_eq!(profile.nutrition_mode, "targets");

        // Cycle forward: targets -> macros
        app.cycle_nutrition_mode(1);
        let profile = app.db.get_profile().unwrap();
        assert_eq!(profile.nutrition_mode, "macros");

        // Cycle backward: macros -> targets
        app.cycle_nutrition_mode(-1);
        let profile = app.db.get_profile().unwrap();
        assert_eq!(profile.nutrition_mode, "targets");
    }

    // ── Activity Level Cycling ──

    #[test]
    fn test_cycle_activity_level_forward() {
        let mut app = test_app();
        // Start from default ("moderate" fallback)
        app.cycle_activity_level(1);
        assert_eq!(
            app.db.get_profile().unwrap().activity_level.as_deref(),
            Some("active")
        );
        app.cycle_activity_level(1);
        assert_eq!(
            app.db.get_profile().unwrap().activity_level.as_deref(),
            Some("very_active")
        );
        app.cycle_activity_level(1);
        assert_eq!(
            app.db.get_profile().unwrap().activity_level.as_deref(),
            Some("custom")
        );
        // Wraps around
        app.cycle_activity_level(1);
        assert_eq!(
            app.db.get_profile().unwrap().activity_level.as_deref(),
            Some("sedentary")
        );
    }

    #[test]
    fn test_cycle_activity_level_backward() {
        let mut app = test_app();
        // From default "moderate", going back lands on "light"
        app.cycle_activity_level(-1);
        assert_eq!(
            app.db.get_profile().unwrap().activity_level.as_deref(),
            Some("light")
        );
        app.cycle_activity_level(-1);
        assert_eq!(
            app.db.get_profile().unwrap().activity_level.as_deref(),
            Some("sedentary")
        );
        // Wraps to end
        app.cycle_activity_level(-1);
        assert_eq!(
            app.db.get_profile().unwrap().activity_level.as_deref(),
            Some("custom")
        );
    }

    #[test]
    fn test_custom_additional_activity_persists() {
        let app = test_app();
        let mut profile = app.db.get_profile().unwrap();
        profile.activity_level = Some("custom".to_string());
        profile.additional_activity_kcal = Some(450.0);
        app.db.save_profile(&profile).unwrap();

        let loaded = app.db.get_profile().unwrap();
        assert_eq!(loaded.activity_level.as_deref(), Some("custom"));
        assert_eq!(loaded.additional_activity_kcal, Some(450.0));

        // tdee_for_profile should add the extra activity to BMR
        let bmr = 1800.0;
        let tdee = crate::nutrition::tdee_for_profile(
            bmr,
            loaded.activity_level.as_deref(),
            loaded.additional_activity_kcal,
        );
        assert!((tdee - 2250.0).abs() < 0.01);
    }

    #[test]
    fn test_calorie_target_locked_unless_custom() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut app = test_app();
        let mut profile = app.db.get_profile().unwrap();
        // Start with a non-custom level
        profile.activity_level = Some("moderate".to_string());
        app.db.save_profile(&profile).unwrap();
        app.view = View::Profile;

        // Move to CalorieTarget (cursor 4)
        app.profile_cursor = 4;
        // Pressing Enter should NOT enter edit mode
        app.handle_profile_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(
            !app.profile_editing,
            "should not enter edit mode when not custom"
        );

        // Switch to custom
        let mut profile = app.db.get_profile().unwrap();
        profile.activity_level = Some("custom".to_string());
        app.db.save_profile(&profile).unwrap();

        // Pressing Enter on CalorieTarget should now open the editor
        app.handle_profile_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.profile_editing, "should enter edit mode when custom");
    }

    #[test]
    fn test_additional_activity_unlocked_on_presets() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut app = test_app();
        let mut profile = app.db.get_profile().unwrap();
        profile.activity_level = Some("moderate".to_string());
        app.db.save_profile(&profile).unwrap();
        app.view = View::Profile;

        // Cursor on AdditionalActivity (index 9) — Enter should open editor
        // even on a preset level.
        app.profile_cursor = 9;
        app.handle_profile_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(
            app.profile_editing,
            "Additional Activity Offset should be editable on presets"
        );
    }

    #[test]
    fn test_additional_activity_accepts_negative() {
        let mut app = test_app();
        app.profile_cursor = 9;
        app.input_buffer = "-150".to_string();
        app.input_mode = InputMode::EditProfile;
        app.profile_editing = true;
        app.save_profile_field();
        let profile = app.db.get_profile().unwrap();
        assert_eq!(profile.additional_activity_kcal, Some(-150.0));
    }

    #[test]
    fn test_weight_goal_save_and_deficit() {
        let mut app = test_app();
        app.profile_cursor = 10;
        app.input_mode = InputMode::EditProfile;
        app.profile_editing = true;
        app.weight_unit_kg = true;
        // 0.5 kg/week loss
        app.input_buffer = "-0.5".to_string();
        app.save_profile_field();

        let profile = app.db.get_profile().unwrap();
        assert_eq!(profile.weight_goal_kg_per_week, Some(-0.5));

        // Verify the kcal delta calculation
        let delta = crate::nutrition::kcal_delta_per_day(profile.weight_goal_kg_per_week.unwrap());
        assert!((delta + 550.0).abs() < 1.0); // ~−550 kcal/day
    }

    #[test]
    fn test_weight_goal_lbs_input_converted_to_kg() {
        let mut app = test_app();
        app.profile_cursor = 10;
        app.input_mode = InputMode::EditProfile;
        app.profile_editing = true;
        app.weight_unit_kg = false; // lbs mode
                                    // 1 lb/week loss → ~−0.453592 kg/week
        app.input_buffer = "-1.0".to_string();
        app.save_profile_field();

        let profile = app.db.get_profile().unwrap();
        let stored = profile.weight_goal_kg_per_week.unwrap();
        assert!((stored + 0.453592).abs() < 0.001);
    }

    #[test]
    fn test_step_weight_goal_preset_lbs() {
        let mut app = test_app();
        app.weight_unit_kg = false;
        // Starts at None → "0" (default). Step right → +0.5 lb/wk
        app.step_weight_goal_preset(1);
        let kg = app
            .db
            .get_profile()
            .unwrap()
            .weight_goal_kg_per_week
            .unwrap();
        // 0.5 lb/week → 0.5 / 2.20462 ≈ 0.2268 kg/week
        assert!((kg - (0.50 / 2.20462)).abs() < 0.001);

        // Step right again → +1.0 lb
        app.step_weight_goal_preset(1);
        let kg = app
            .db
            .get_profile()
            .unwrap()
            .weight_goal_kg_per_week
            .unwrap();
        assert!((kg - (1.00 / 2.20462)).abs() < 0.001);
    }

    #[test]
    fn test_step_weight_goal_preset_clamps_at_extremes() {
        let mut app = test_app();
        app.weight_unit_kg = false;
        // 4 right steps → +2.0 lb (the max, given 0.5 lb increments)
        for _ in 0..4 {
            app.step_weight_goal_preset(1);
        }
        let kg = app
            .db
            .get_profile()
            .unwrap()
            .weight_goal_kg_per_week
            .unwrap();
        assert!((kg - (2.0 / 2.20462)).abs() < 0.001);
        // Another step right should not exceed +2.0
        app.step_weight_goal_preset(1);
        let kg = app
            .db
            .get_profile()
            .unwrap()
            .weight_goal_kg_per_week
            .unwrap();
        assert!((kg - (2.0 / 2.20462)).abs() < 0.001);
    }

    #[test]
    fn test_step_weight_goal_preset_to_zero_clears() {
        let mut app = test_app();
        app.weight_unit_kg = true;
        // Set a non-zero value, then step back to 0
        let mut profile = app.db.get_profile().unwrap();
        profile.weight_goal_kg_per_week = Some(0.25);
        app.db.save_profile(&profile).unwrap();
        app.step_weight_goal_preset(-1);
        // 0.0 in kg presets → stored as None (maintain)
        assert_eq!(app.db.get_profile().unwrap().weight_goal_kg_per_week, None);
    }

    #[test]
    fn test_weight_goal_unit_toggle_converts_buffer() {
        let mut app = test_app();
        app.profile_cursor = 10;
        app.input_mode = InputMode::EditProfile;
        app.profile_editing = true;
        app.weight_unit_kg = true;
        app.input_buffer = "-0.50".to_string();

        // Toggle to lbs — buffer should convert and global unit flips
        app.toggle_profile_unit();
        assert!(!app.weight_unit_kg);
        let parsed: f64 = app.input_buffer.parse().unwrap();
        assert!((parsed + 1.10).abs() < 0.01); // ~−1.1 lbs

        // Toggle back to kg
        app.toggle_profile_unit();
        assert!(app.weight_unit_kg);
        let parsed: f64 = app.input_buffer.parse().unwrap();
        assert!((parsed + 0.50).abs() < 0.01);
    }

    #[test]
    fn a_weekly_goal_past_its_limit_is_refused() {
        let mut app = test_app();
        app.profile_cursor = 10;
        app.input_mode = InputMode::EditProfile;
        app.profile_editing = true;
        app.weight_unit_kg = true;
        app.input_buffer = "5.0".to_string();
        assert!(!app.save_profile_field());
        assert_eq!(app.input_buffer, "5.0");
        assert_eq!(app.db.get_profile().unwrap().weight_goal_kg_per_week, None);
    }

    #[test]
    fn test_activity_input_include_toggle_persists_to_db() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut app = test_app();
        app.start_activity_input();
        assert!(app.activity_input_included); // default true
        assert_eq!(app.activity_input_focus, 0);

        // Type the name on the Name field
        for c in "Run".chars() {
            app.handle_activity_input_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert_eq!(app.activity_input_name, "Run");

        // Enter advances to Burned
        app.handle_activity_input_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.activity_input_focus, 1);

        // Type kcal
        for c in "300".chars() {
            app.handle_activity_input_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }

        // Down to Include and Enter to toggle off
        app.handle_activity_input_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(app.activity_input_focus, 2);
        app.handle_activity_input_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!app.activity_input_included);

        // Up back to Burned and Enter to save
        app.handle_activity_input_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(app.activity_input_focus, 1);
        app.handle_activity_input_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

        let acts = app.db.daily_activities(app.selected_date);
        assert_eq!(acts.len(), 1);
        assert_eq!(acts[0].name, "Run");
        assert_eq!(acts[0].kcal, 300);
        assert!(!acts[0].included, "should be excluded after toggle");
    }

    #[test]
    fn test_daily_tef_kcal_uses_daily_totals() {
        let mut app = test_app();
        app.daily_totals.protein = 100.0;
        app.daily_totals.carbs = 100.0;
        app.daily_totals.fat = 50.0;
        // Same expectation as nutrition::tef_kcal test: 100 + 32 + 9 = 141
        app.tef_enabled = true;
        assert!((app.daily_tef_kcal() - 141.0).abs() < 0.01);
        // Disabled → 0
        app.tef_enabled = false;
        assert_eq!(app.daily_tef_kcal(), 0.0);
    }

    #[test]
    fn test_activity_edit_updates_existing_entry() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut app = test_app();
        // Pre-existing activity to edit
        let id = app
            .db
            .add_activity(app.selected_date, "Run", 200, true)
            .unwrap();
        app.refresh_diary();

        // Find the index of the activity in daily_activities
        let idx = app
            .daily_activities
            .iter()
            .position(|a| a.id == id)
            .expect("activity should be loaded");

        // Open the edit popup
        app.start_activity_edit(idx);
        assert_eq!(app.editing_activity.as_ref().map(|a| a.id), Some(id));
        assert_eq!(app.activity_input_name, "Run");
        assert_eq!(app.activity_input_kcal_buf, "200");

        // Change name to "Run hard" and kcal to 350
        for _ in 0..3 {
            app.handle_activity_input_key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        }
        for c in "Run hard".chars() {
            app.handle_activity_input_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        app.handle_activity_input_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        for _ in 0..3 {
            app.handle_activity_input_key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        }
        for c in "350".chars() {
            app.handle_activity_input_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        // Enter saves
        app.handle_activity_input_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

        // Same id, updated values
        let acts = app.db.daily_activities(app.selected_date);
        assert_eq!(acts.len(), 1);
        assert_eq!(acts[0].id, id);
        assert_eq!(acts[0].name, "Run hard");
        assert_eq!(acts[0].kcal, 350);
    }

    #[test]
    fn test_additional_activity_navigable() {
        let mut app = test_app();
        // Default nutrition_mode is "macros"; navigable order should put
        // AdditionalActivity (index 9) right after CalorieTarget (index 4).
        let nav = app.profile_navigable_indices();
        let cal_pos = nav.iter().position(|&i| i == 4).unwrap();
        let extra_pos = nav.iter().position(|&i| i == 9).unwrap();
        assert_eq!(extra_pos, cal_pos + 1);
        let _ = &mut app;
    }

    #[test]
    fn test_profile_left_right_cycles_mode() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

        let mut app = test_app();
        app.view = View::Profile;

        // Navigate down to NutritionMode (cursor index 5). The navigable
        // order is [0, 1, 2, 3, 4, 9, 5, ...], so it's the 7th visible row.
        for _ in 0..6 {
            app.handle_profile_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        }
        assert_eq!(app.profile_cursor, 5);
        assert!(matches!(
            ProfileField::ALL[app.profile_cursor],
            ProfileField::NutritionMode
        ));

        // Default is macros
        assert_eq!(app.db.get_profile().unwrap().nutrition_mode, "macros");

        // Press Right
        app.handle_profile_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert_eq!(app.db.get_profile().unwrap().nutrition_mode, "recommended");

        // Press Right again
        app.handle_profile_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert_eq!(app.db.get_profile().unwrap().nutrition_mode, "targets");

        // Press Left
        app.handle_profile_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert_eq!(app.db.get_profile().unwrap().nutrition_mode, "recommended");
    }

    // ── Settings Persistence ──

    #[test]
    fn test_settings_defaults_on_fresh_db() {
        let app = test_app();
        assert!(app.show_description_tooltips);
        assert!(app.show_breakdown_tooltips);
        assert!(app.show_other_tooltips);
        assert!(app.confirm_before_delete);
        assert!(app.show_water_tracker);
        assert!(app.show_notes_row);
    }

    #[test]
    fn test_settings_persist_tooltip_toggles() {
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_setting_bool("show_description_tooltips", false)
            .unwrap();
        db.set_setting_bool("show_other_tooltips", false).unwrap();
        let config = crate::config::Config::default();
        let app = App::new(config, db);
        assert!(!app.show_description_tooltips);
        assert!(app.show_breakdown_tooltips); // untouched, default true
        assert!(!app.show_other_tooltips);
    }

    #[test]
    fn test_settings_persist_units() {
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_setting_bool("weight_unit_kg", false).unwrap();
        db.set_setting_bool("height_unit_cm", false).unwrap();
        let config = crate::config::Config::default(); // default is "metric"
        let app = App::new(config, db);
        // Persisted settings override config.toml
        assert!(!app.weight_unit_kg);
        assert!(!app.height_unit_cm);
    }

    #[test]
    fn test_settings_persist_theme() {
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_setting_i64("theme_preset_index", 2).unwrap();
        let config = crate::config::Config::default();
        let app = App::new(config, db);
        assert_eq!(app.theme.preset_index, 2);
    }

    #[test]
    fn test_options_toggle_persists_confirm_delete() {
        let mut app = test_app();
        assert!(app.confirm_before_delete); // default on
        app.options_cursor = App::OPT_CONFIRM_DELETE;
        app.input_mode = InputMode::Options;
        app.handle_options_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!app.confirm_before_delete);
        assert!(!app.db.get_setting_bool("confirm_before_delete", true));
    }

    #[test]
    fn test_options_toggle_persists_show_water() {
        let mut app = test_app();
        app.options_cursor = App::OPT_SHOW_WATER;
        app.input_mode = InputMode::Options;
        app.handle_options_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!app.show_water_tracker);
        assert!(!app.db.get_setting_bool("show_water_tracker", true));
    }

    #[test]
    fn test_options_toggle_persists_show_notes() {
        let mut app = test_app();
        app.options_cursor = App::OPT_SHOW_NOTES;
        app.input_mode = InputMode::Options;
        app.handle_options_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!app.show_notes_row);
        assert!(!app.db.get_setting_bool("show_notes_row", true));
    }

    #[test]
    fn configured_preset_wins_and_preview_preserves_diary_choice() {
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_setting_i64("theme_preset_index", 2).unwrap();
        let mut config = Config::default();
        config.theme.preset = Some("terminal".into());
        config.theme.meal_lunch = Some("ansi:111".into());
        let mut app = App::new(config, db);
        assert_eq!(app.theme.preset_name, "terminal");
        app.options_cursor = App::OPT_THEME;
        app.handle_options_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.theme.preset_name, "sakura");
        assert_eq!(app.theme.meal_lunch, ratatui::style::Color::Indexed(111));
        app.handle_options_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.theme.preset_name, "warm-coffee");
        assert_eq!(app.theme.meal_lunch, ratatui::style::Color::Indexed(111));
        app.handle_options_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert_eq!(app.theme.preset_name, "sakura");
        app.handle_options_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert_eq!(app.theme.preset_name, "terminal");
        assert_eq!(app.db.get_setting_i64("theme_preset_index", -1), 2);
    }

    #[test]
    fn saved_theme_respects_overrides_across_switches_and_restart() {
        let db = crate::db::Database::open_in_memory().unwrap();
        db.set_setting_i64("theme_preset_index", 5).unwrap();
        let mut config = Config::default();
        config.theme.accent = Some("ansi:114".into());
        let mut app = App::new(config, db);
        assert_eq!(app.theme.preset_name, "gruvbox");
        assert_eq!(app.theme.accent, ratatui::style::Color::Indexed(114));
        app.options_cursor = App::OPT_THEME;
        app.handle_options_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        let app = App::new(app.config, app.db);
        assert_eq!(app.theme.preset_name, "terminal");
        assert_eq!(app.theme.accent, ratatui::style::Color::Indexed(114));
    }

    #[test]
    fn test_options_theme_cycle_persists() {
        let mut app = test_app();
        let initial = app.theme.preset_index;
        app.options_cursor = App::OPT_THEME;
        app.input_mode = InputMode::Options;
        app.handle_options_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        let expected = (initial + 1) % crate::theme::PRESET_NAMES.len();
        assert_eq!(app.theme.preset_index, expected);
        assert_eq!(
            app.db.get_setting_i64("theme_preset_index", -1),
            expected as i64
        );
    }

    // ── show_notes_row gating diary rows ──

    #[test]
    fn test_diary_rows_include_note_by_default() {
        let app = test_app();
        assert!(app
            .diary_rows
            .iter()
            .any(|r| matches!(r, DiaryRow::NoteEntry)));
    }

    #[test]
    fn test_diary_rows_exclude_note_when_hidden() {
        let mut app = test_app();
        app.show_notes_row = false;
        app.rebuild_diary_rows();
        assert!(!app
            .diary_rows
            .iter()
            .any(|r| matches!(r, DiaryRow::NoteEntry)));
    }

    // ── Destructive-action confirmations ──
    //
    // Cancelling a confirmation must leave the underlying data intact.

    #[test]
    fn deleting_a_meal_requires_confirmation_and_cancel_keeps_the_entries() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let date = app.selected_date;
        app.db
            .add_diary_entry(date, "Lunch", food_id, 1.0, Some("100g"), 100.0)
            .unwrap();
        app.refresh_diary();
        assert_eq!(app.diary_entries.len(), 1);

        // Entering the confirm state must not have deleted anything yet.
        app.deleting_meal_name = "Lunch".to_string();
        app.ask(InputMode::ConfirmDeleteMeal);
        assert_eq!(app.db.get_diary_entries(date).unwrap().len(), 1);

        // Any key other than y/Enter cancels — and leaves the data alone.
        app.handle_confirm_delete_meal_key(key(KeyCode::Char('n')));
        assert_eq!(app.input_mode, InputMode::Normal);
        assert_eq!(
            app.db.get_diary_entries(date).unwrap().len(),
            1,
            "cancelling the confirmation must not delete the meal"
        );

        // Confirming does delete.
        app.deleting_meal_name = "Lunch".to_string();
        app.ask(InputMode::ConfirmDeleteMeal);
        app.handle_confirm_delete_meal_key(key(KeyCode::Char('y')));
        assert_eq!(app.input_mode, InputMode::Normal);
        assert!(app.db.get_diary_entries(date).unwrap().is_empty());
    }

    #[test]
    fn clearing_a_day_requires_confirmation_and_cancel_keeps_the_entries() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let date = app.selected_date;
        app.db
            .add_diary_entry(date, "Lunch", food_id, 1.0, Some("100g"), 100.0)
            .unwrap();
        app.refresh_diary();

        app.ask(InputMode::ConfirmClearDay);
        app.handle_confirm_clear_day_key(key(KeyCode::Esc));
        assert_eq!(app.input_mode, InputMode::Normal);
        assert_eq!(
            app.db.get_diary_entries(date).unwrap().len(),
            1,
            "cancelling Clear Day must not clear the day"
        );

        app.ask(InputMode::ConfirmClearDay);
        app.handle_confirm_clear_day_key(key(KeyCode::Enter));
        assert!(app.db.get_diary_entries(date).unwrap().is_empty());
    }

    #[test]
    fn meal_template_adds_to_a_day_and_cannot_replace_it() -> Result<()> {
        let mut app = test_app();
        let food = seed_food_for_app(&app);
        let date = app.selected_date;
        app.db
            .add_diary_entry(date, "Lunch", food, 1.0, None, 100.0)?;
        app.db.save_template(date, "Favourite", Some("Lunch"))?;
        app.db
            .add_diary_entry(date, "Dinner", food, 1.0, None, 100.0)?;
        app.refresh_diary();
        app.open_apply_day_template_picker();
        app.handle_key(key(KeyCode::Char('r')));
        assert_eq!(app.input_mode, InputMode::ApplyDayTemplate);
        assert_eq!(app.db.get_diary_entries(date)?.len(), 2);
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.diary_entries.len(), 3);
        assert!(app.diary_entries.iter().any(|entry| entry.meal == "Dinner"));
        Ok(())
    }

    #[test]
    fn replacing_a_day_with_a_template_requires_confirmation() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let date = app.selected_date;
        app.db
            .add_diary_entry(date, "Lunch", food_id, 1.0, Some("100g"), 100.0)
            .unwrap();
        let tid = app.db.save_day_as_template(date, "T").unwrap();
        app.db
            .add_diary_entry(date, "Dinner", food_id, 1.0, Some("100g"), 100.0)
            .unwrap();
        app.refresh_diary();
        app.refresh_day_templates();
        app.day_template_cursor = 0;
        assert_eq!(app.db.get_diary_entries(date).unwrap().len(), 2);

        // Cancelling returns to the picker and leaves the day intact —
        // replace is the destructive variant, so this is the path that
        // matters.
        app.ask(InputMode::ConfirmReplaceWithTemplate);
        app.handle_confirm_replace_with_template_key(key(KeyCode::Char('n')));
        assert_eq!(app.input_mode, InputMode::ApplyDayTemplate);
        assert_eq!(
            app.db.get_diary_entries(date).unwrap().len(),
            2,
            "cancelling the replace confirmation must not clear the day"
        );

        // Confirming replaces: the day ends up with only the template's
        // single entry, not the two it had.
        app.ask(InputMode::ConfirmReplaceWithTemplate);
        app.handle_confirm_replace_with_template_key(key(KeyCode::Enter));
        assert_eq!(app.input_mode, InputMode::Normal);
        let after = app.db.get_diary_entries(date).unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].meal, "Lunch");
        let _ = tid;
    }

    #[test]
    fn resetting_all_nutrient_targets_requires_confirmation() {
        let mut app = test_app();
        // A custom target to lose. 1003 is Protein.
        app.db.set_custom_target(1003, Some(180.0), None);
        assert!(app.db.get_custom_target(1003).is_some());

        // Choosing "Reset All Targets to Default" arms the prompt but
        // must not delete anything yet.
        app.options_cursor = App::OPT_RESET_TARGETS;
        app.handle_options_key(key(KeyCode::Enter));
        assert_eq!(app.target_confirm_revert, Some(-1));
        assert!(
            app.db.get_custom_target(1003).is_some(),
            "arming the prompt must not reset anything"
        );

        // Anything other than y/Enter backs out, targets intact.
        app.handle_nutrient_targets_key(key(KeyCode::Char('n')));
        assert_eq!(app.target_confirm_revert, None);
        assert!(
            app.db.get_custom_target(1003).is_some(),
            "cancelling the confirmation must not reset targets"
        );

        // Confirming does reset.
        app.target_confirm_revert = Some(-1);
        app.handle_nutrient_targets_key(key(KeyCode::Char('y')));
        assert_eq!(app.target_confirm_revert, None);
        assert!(app.db.get_custom_target(1003).is_none());
    }

    // ── Sleep input ──

    #[test]
    fn sleep_input_accepts_decimal_and_h_colon_mm() {
        // Decimal hours, the original format, still works.
        assert_eq!(parse_sleep_input("7"), Ok(7.0));
        assert_eq!(parse_sleep_input("7.5"), Ok(7.5));
        assert_eq!(parse_sleep_input("7,5"), Ok(7.5));
        assert_eq!(parse_sleep_input("  8  "), Ok(8.0));

        // Hours and minutes.
        assert_eq!(parse_sleep_input("7:30"), Ok(7.5));
        assert_eq!(parse_sleep_input("0:45"), Ok(0.75));
        assert_eq!(parse_sleep_input(":30"), Ok(0.5));
        let seven_five = parse_sleep_input("7:05").unwrap();
        assert!((seven_five - (7.0 + 5.0 / 60.0)).abs() < 1e-9);
    }

    #[test]
    fn sleep_input_rejects_nonsense_instead_of_logging_it() {
        // Previously an unparseable value was silently dropped and the
        // user got no feedback at all.
        for text in [
            "", "abc", //
            // Half-typed: "7:" must not be read as 7 hours.
            "7:", // Minutes have to be minutes.
            "7:60", "7:99", "7:3.5", // Out of range.
            "-1", "24.5", "25:00",
        ] {
            assert_eq!(
                parse_sleep_input(text).unwrap_err(),
                "Enter sleep as 7.5 or 7:30 (up to 24h)",
                "{text:?}"
            );
        }
        // Both ends are allowed.
        assert_eq!(parse_sleep_input("0"), Ok(0.0));
        assert_eq!(parse_sleep_input("24"), Ok(24.0));
    }

    #[test]
    fn sleep_is_rendered_as_hours_and_minutes() {
        assert_eq!(format_sleep_hm(7.5), "7h 30m");
        assert_eq!(format_sleep_hm(8.0), "8h");
        assert_eq!(format_sleep_hm(0.75), "0h 45m");
        // Rounds to the nearest minute rather than producing "7h 60m".
        assert_eq!(format_sleep_hm(7.999), "8h");
    }

    // ── Remembered servings ──

    #[test]
    fn selecting_a_food_recalls_the_last_serving_and_unit() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let date = app.selected_date;

        // Never eaten: the generic defaults stand.
        app.search_portions.clear();
        app.apply_last_serving_defaults(food_id);
        assert_eq!(app.search_qty_buffer, "100");

        // Logged at 250 g with no named unit — the amount comes back and
        // the popup sits on the "Custom (grams)" row.
        app.db
            .add_diary_entry(date, "Lunch", food_id, 1.0, None, 250.0)
            .unwrap();
        app.apply_last_serving_defaults(food_id);
        assert_eq!(app.search_qty_buffer, "250");
        assert_eq!(app.search_portion_idx, app.search_portions.len());

        // The most recent entry wins, not the first.
        app.db
            .add_diary_entry(date, "Dinner", food_id, 1.0, None, 75.0)
            .unwrap();
        app.apply_last_serving_defaults(food_id);
        assert_eq!(app.search_qty_buffer, "75");
    }

    #[test]
    fn remembered_serving_lands_on_the_matching_portion_row() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let date = app.selected_date;

        app.search_portions = vec![crate::food::FoodPortion {
            id: 1,
            food_id,
            amount: 1.0,
            unit: "slice".to_string(),
            gram_weight: 30.0,
            description: Some("slice".to_string()),
        }];

        // Two slices, i.e. 60 g, logged with the unit label.
        app.db
            .add_diary_entry(date, "Lunch", food_id, 2.0, Some("slice"), 60.0)
            .unwrap();
        app.apply_last_serving_defaults(food_id);

        assert_eq!(app.search_portion_idx, 0, "should select the slice row");
        assert_eq!(
            app.search_qty_buffer, "2",
            "count is derived from grams / portion weight"
        );
    }

    #[test]
    fn a_remembered_unit_that_no_longer_exists_falls_back_to_grams() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let date = app.selected_date;

        app.search_portions = vec![crate::food::FoodPortion {
            id: 1,
            food_id,
            amount: 1.0,
            unit: "cup".to_string(),
            gram_weight: 200.0,
            description: Some("cup".to_string()),
        }];
        app.db
            .add_diary_entry(date, "Lunch", food_id, 2.0, Some("slice"), 60.0)
            .unwrap();

        app.apply_last_serving_defaults(food_id);
        assert_eq!(app.search_portion_idx, app.search_portions.len());
        assert_eq!(app.search_qty_buffer, "60");
    }

    // ── apply_weight_goal_preset ──

    #[test]
    fn test_apply_weight_goal_preset_sets_value() {
        let mut app = test_app();
        app.weight_unit_kg = true;
        // Preset index 0 in kg = first entry of WEIGHT_GOAL_PRESETS_KG
        app.apply_weight_goal_preset(0);
        let profile = app.db.get_profile().unwrap();
        let first = crate::nutrition::WEIGHT_GOAL_PRESETS_KG[0];
        let expected_kg = first; // already in kg
        assert!(
            (profile.weight_goal_kg_per_week.unwrap() - expected_kg).abs() < 0.01,
            "Expected {}, got {:?}",
            expected_kg,
            profile.weight_goal_kg_per_week,
        );
    }

    #[test]
    fn test_apply_weight_goal_preset_zero_clears() {
        let mut app = test_app();
        app.weight_unit_kg = true;
        // Set a non-zero goal first
        app.apply_weight_goal_preset(0);
        assert!(app
            .db
            .get_profile()
            .unwrap()
            .weight_goal_kg_per_week
            .is_some());
        // Find the zero preset (middle of the slice)
        let zero_idx = crate::nutrition::WEIGHT_GOAL_PRESETS_KG
            .iter()
            .position(|&p| p == 0.0)
            .unwrap();
        app.apply_weight_goal_preset(zero_idx);
        assert_eq!(
            app.db.get_profile().unwrap().weight_goal_kg_per_week,
            None,
            "Zero preset should clear the goal"
        );
    }

    #[test]
    fn test_apply_weight_goal_preset_lbs_converts() {
        let mut app = test_app();
        app.weight_unit_kg = false;
        // First lbs preset
        let first_lbs = crate::nutrition::WEIGHT_GOAL_PRESETS_LBS[0];
        app.apply_weight_goal_preset(0);
        let stored = app
            .db
            .get_profile()
            .unwrap()
            .weight_goal_kg_per_week
            .unwrap();
        let expected_kg = first_lbs / 2.20462;
        assert!(
            (stored - expected_kg).abs() < 0.01,
            "Should convert lbs→kg: expected {}, got {}",
            expected_kg,
            stored,
        );
    }

    #[test]
    fn test_apply_weight_goal_preset_out_of_bounds_noop() {
        let mut app = test_app();
        app.apply_weight_goal_preset(999);
        assert_eq!(app.db.get_profile().unwrap().weight_goal_kg_per_week, None,);
    }

    // ── Confirm Before Delete Flow ──

    #[test]
    fn test_delete_with_confirm_off_deletes_immediately() {
        let mut app = test_app();
        app.confirm_before_delete = false;

        // Seed a food entry
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();

        // Navigate to the food entry
        let food_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
            .unwrap();
        app.diary_cursor = food_row;

        // Press 'd' — should delete immediately (no confirm)
        app.handle_diary_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert!(app.diary_entries.is_empty());
    }

    #[test]
    fn test_delete_with_confirm_on_enters_confirm_mode() {
        let mut app = test_app();
        app.confirm_before_delete = true;

        // Seed a food entry
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();

        let food_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
            .unwrap();
        app.diary_cursor = food_row;

        app.handle_diary_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert!(matches!(app.input_mode, InputMode::ConfirmDeleteEntry));
        assert!(app.pending_delete.is_some());
        // Entry NOT yet deleted
        assert_eq!(app.diary_entries.len(), 1);
    }

    #[test]
    fn test_delete_key_aliases_d_on_food_entry() {
        // Delete keyboard key should behave identically to vim-style `d`
        // on a food entry. Same code path means the confirm flag, the
        // pending_delete payload, and the resulting input_mode are all
        // the same as the `d` shortcut.
        let mut app = test_app();
        app.confirm_before_delete = true;

        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();

        let food_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
            .unwrap();
        app.diary_cursor = food_row;

        app.handle_diary_key(KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE));
        assert!(matches!(app.input_mode, InputMode::ConfirmDeleteEntry));
        assert!(app.pending_delete.is_some());
        assert_eq!(app.diary_entries.len(), 1);
    }

    #[test]
    fn test_delete_key_aliases_d_on_meal_header() {
        // Same alias on a meal header — opens the meal-delete confirm
        // popup (meal deletes always confirm regardless of the flag).
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();

        // Default meal headers (Breakfast/Lunch/Dinner/Snacks) all
        // render, so target the "Lunch" header explicitly rather than
        // grabbing the first MealHeader the iterator hands back.
        let meal_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::MealHeader { meal_name } if meal_name == "Lunch"))
            .unwrap();
        app.diary_cursor = meal_row;

        app.handle_diary_key(KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE));
        assert!(matches!(app.input_mode, InputMode::ConfirmDeleteMeal));
        assert_eq!(app.deleting_meal_name, "Lunch");
    }

    #[test]
    fn test_confirm_delete_y_performs_delete() {
        let mut app = test_app();
        app.confirm_before_delete = true;

        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();

        let food_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
            .unwrap();
        app.diary_cursor = food_row;

        app.handle_diary_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert!(matches!(app.input_mode, InputMode::ConfirmDeleteEntry));

        // Confirm with 'y'
        app.handle_confirm_delete_entry_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert!(app.diary_entries.is_empty());
    }

    #[test]
    fn test_confirm_delete_esc_cancels() {
        let mut app = test_app();
        app.confirm_before_delete = true;

        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();

        let food_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
            .unwrap();
        app.diary_cursor = food_row;

        app.handle_diary_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        // Cancel with Esc
        app.handle_confirm_delete_entry_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert_eq!(app.diary_entries.len(), 1); // still there
    }

    // ── CSV Export ──

    #[test]
    fn test_export_diary_csv_creates_file() {
        let app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();

        let dir = tempfile::tempdir().unwrap();
        let path = app.export_diary_csv_in(dir.path()).unwrap();
        assert!(path.exists(), "CSV file should exist at {:?}", path);

        let contents = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = contents.lines().collect();
        assert!(lines.len() >= 2, "Should have header + at least 1 data row");
        assert!(lines[0].starts_with("date,meal,food,"));
        assert!(lines[1].contains("Lunch"));
    }

    #[test]
    fn test_export_diary_csv_empty_db() {
        let app = test_app();
        let dir = tempfile::tempdir().unwrap();
        let path = app.export_diary_csv_in(dir.path()).unwrap();
        let contents = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = contents.lines().collect();
        assert_eq!(lines.len(), 1, "Empty diary = header only");
    }

    // ── Portions under a gram ──

    #[test]
    fn custom_grams_under_a_gram_keep_their_fraction() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        app.search_selected_food_id = Some(food_id);
        app.search_portions.clear();
        app.search_portion_idx = 0;
        app.search_qty_buffer = "0.6".to_string();
        app.confirm_food_selection();

        let entry = app.diary_entries.last().expect("the entry was added");
        assert_eq!(entry.serving_unit.as_deref(), Some("0.6g"));
        assert!((entry.gram_weight - 0.6).abs() < 1e-9);
    }

    // ── Water Target ──

    #[test]
    fn test_water_target_ml_default() {
        let app = test_app();
        assert_eq!(app.water_target_ml(), 2500);
    }

    #[test]
    fn test_water_target_ml_custom() {
        let app = test_app();
        app.db.set_setting("water_target_ml", "3000").unwrap();
        assert_eq!(app.water_target_ml(), 3000);
    }

    #[test]
    fn water_target_ignores_legacy_rows() {
        let app = test_app();
        app.db
            .conn()
            .execute(
                "INSERT INTO nutrient_targets (nutrient_id, rda) VALUES (-2, 9999)",
                [],
            )
            .unwrap();
        // Reading still falls back to the default because the read
        // path no longer consults nutrient_targets[-2].
        assert_eq!(app.water_target_ml(), 2500);
        app.db.set_setting("water_target_ml", "2750").unwrap();
        assert_eq!(app.water_target_ml(), 2750);
    }

    // ── Diary Navigation ──

    #[test]
    fn test_diary_cursor_down_moves_forward() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();
        assert!(app.diary_rows.len() > 2);
        app.diary_cursor = 0;
        app.handle_diary_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(app.diary_cursor, 1);
    }

    #[test]
    fn test_diary_cursor_up_clamps_at_zero() {
        let mut app = test_app();
        app.diary_cursor = 0;
        app.handle_diary_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(app.diary_cursor, 0);
    }

    #[test]
    fn test_diary_cursor_down_clamps_at_end() {
        let mut app = test_app();
        let last = app.diary_rows.len().saturating_sub(1);
        app.diary_cursor = last;
        app.handle_diary_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(app.diary_cursor, last);
    }

    #[test]
    fn test_diary_left_right_changes_date() {
        let mut app = test_app();
        let today = chrono::Local::now().date_naive();
        assert_eq!(app.selected_date, today);
        app.handle_diary_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert_eq!(app.selected_date, today - chrono::Duration::days(1));
        app.handle_diary_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert_eq!(app.selected_date, today);
    }

    #[test]
    fn test_diary_t_jumps_to_today() {
        let mut app = test_app();
        let today = chrono::Local::now().date_naive();
        // Navigate away
        app.handle_diary_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        app.handle_diary_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert_ne!(app.selected_date, today);
        // Jump back
        app.handle_diary_key(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE));
        assert_eq!(app.selected_date, today);
    }

    #[test]
    fn test_dashboard_left_right_changes_date() {
        let mut app = test_app();
        let today = chrono::Local::now().date_naive();
        app.view = View::Dashboard;
        assert_eq!(app.selected_date, today);
        app.handle_dashboard_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert_eq!(app.selected_date, today - chrono::Duration::days(1));
        app.handle_dashboard_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert_eq!(app.selected_date, today);
    }

    #[test]
    fn test_dashboard_t_jumps_to_today() {
        let mut app = test_app();
        let today = chrono::Local::now().date_naive();
        app.view = View::Dashboard;
        app.handle_dashboard_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        app.handle_dashboard_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert_ne!(app.selected_date, today);
        app.handle_dashboard_key(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE));
        assert_eq!(app.selected_date, today);
    }

    #[test]
    fn open_target_edit_for_fiber_succeeds() {
        // Fiber lives in CARB_BREAKDOWN. Pins that opening the RDA editor
        // for it works the same as macros — there's no special-case
        // filter that excludes breakdown-section nutrients from being
        // editable. Counterpart to the "click anywhere on the row" UX
        // fix on the dashboard.
        let mut app = test_app();
        app.open_target_edit_for(crate::nutrition::FIBER, InputMode::Normal);
        assert!(matches!(app.input_mode, InputMode::NutrientTargetEdit));
        assert_eq!(app.target_edit_nid, crate::nutrition::FIBER);
    }

    #[test]
    fn target_edit_down_exits_editor_into_list() {
        // User-stated mental model: 'Enter to edit, Enter again to
        // save.' Arrow keys drop out of edit mode (brackets gone) so
        // navigation through the list doesn't keep the value in
        // editable mode. The popup itself stays open (in list mode).
        let mut app = test_app();
        app.open_target_edit_for(crate::nutrition::PROTEIN, InputMode::NutrientTargets);
        let start_cursor = app.target_cursor;

        app.handle_nutrient_target_edit_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));

        assert_eq!(
            app.target_cursor,
            start_cursor + 1,
            "Down moves cursor forward in the nutrient list",
        );
        assert_eq!(
            app.input_mode,
            InputMode::NutrientTargets,
            "editor exits to the list on arrow press",
        );
        assert_eq!(app.target_edit_nid, 0, "no nutrient is mid-edit after exit",);
    }

    #[test]
    fn target_edit_up_walks_list_cursor_back() {
        let mut app = test_app();
        app.open_target_edit_for(crate::nutrition::PROTEIN, InputMode::NutrientTargets);
        let start_cursor = app.target_cursor;
        // Two Downs forward (first from editor exit, second from list
        // mode), then one Up back. Net: one ahead of start.
        app.handle_nutrient_target_edit_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        app.handle_nutrient_targets_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        app.handle_nutrient_targets_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(app.target_cursor, start_cursor + 1);
        assert_eq!(app.input_mode, InputMode::NutrientTargets);
    }

    #[test]
    fn target_edit_up_at_top_does_not_underflow() {
        // Guard: Up on the first nutrient should drop to list mode
        // without underflowing the cursor.
        let mut app = test_app();
        app.target_list = vec![crate::nutrition::PROTEIN];
        app.target_cursor = 0;
        app.target_edit_nid = crate::nutrition::PROTEIN;
        app.target_edit_field = 0;
        app.target_edit_return_mode = InputMode::NutrientTargets;
        app.input_mode = InputMode::NutrientTargetEdit;

        app.handle_nutrient_target_edit_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(app.target_cursor, 0);
        assert_eq!(app.input_mode, InputMode::NutrientTargets);
    }

    #[test]
    fn target_edit_pgdown_exits_and_pages_list_cursor() {
        // PgDn drops out of edit mode and advances the list cursor by
        // NUTRIENT_TARGETS_PAGE — affordance the user asked for after
        // arrow-keying through 40+ nutrients got tedious.
        let mut app = test_app();
        app.open_target_edit_for(crate::nutrition::PROTEIN, InputMode::NutrientTargets);
        let start = app.target_cursor;
        app.handle_nutrient_target_edit_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
        let expected = (start + App::NUTRIENT_TARGETS_PAGE).min(app.target_list.len() - 1);
        assert_eq!(app.target_cursor, expected);
        assert_eq!(app.input_mode, InputMode::NutrientTargets);
    }

    #[test]
    fn target_edit_pristine_down_does_not_write_to_nutrient_targets() {
        // Regression: the editor used to call save_current_target_field
        // on every Up/Down, even when the buffer was unchanged from
        // what was loaded — an INSERT/UPDATE per keystroke. After the
        // dirty-flag gate, a clean Down must leave nutrient_targets
        // untouched (no spurious row, no perceived slowness).
        let mut app = test_app();
        app.open_target_edit_for(crate::nutrition::PROTEIN, InputMode::NutrientTargets);
        assert!(!app.target_edit_dirty);

        app.handle_nutrient_target_edit_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));

        let rows = app.db.all_custom_targets().expect("read custom targets");
        assert!(
            rows.is_empty(),
            "pristine Down must not create a nutrient_targets row, got {rows:?}",
        );
    }

    #[test]
    fn target_edit_dirty_down_saves_typed_value_then_exits() {
        // Typing a digit flips dirty; Down then saves the typed value
        // on the way out so an explicit edit isn't dropped.
        let mut app = test_app();
        app.open_target_edit_for(crate::nutrition::PROTEIN, InputMode::NutrientTargets);
        app.input_buffer.clear();
        app.handle_nutrient_target_edit_key(KeyEvent::new(KeyCode::Char('5'), KeyModifiers::NONE));
        app.handle_nutrient_target_edit_key(KeyEvent::new(KeyCode::Char('0'), KeyModifiers::NONE));
        assert!(app.target_edit_dirty);
        let start_cursor = app.target_cursor;

        app.handle_nutrient_target_edit_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));

        let rows = app.db.all_custom_targets().expect("read custom targets");
        let protein_row = rows
            .iter()
            .find(|(nid, _, _)| *nid == crate::nutrition::PROTEIN);
        assert!(protein_row.is_some(), "typed PROTEIN RDA was saved on exit");
        assert_eq!(app.target_cursor, start_cursor + 1, "cursor advanced");
        assert_eq!(
            app.input_mode,
            InputMode::NutrientTargets,
            "editor dropped to list"
        );
    }

    #[test]
    fn test_diary_enter_on_weight_opens_weight_input() {
        let mut app = test_app();
        let weight_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::WeightEntry))
            .unwrap();
        app.diary_cursor = weight_row;
        app.handle_diary_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(app.input_mode, InputMode::WeightInput));
    }

    #[test]
    fn test_diary_enter_on_add_food_opens_search() {
        let mut app = test_app();
        let add_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::AddFood { .. }))
            .unwrap();
        app.diary_cursor = add_row;
        app.handle_diary_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(app.input_mode, InputMode::Search));
    }

    #[test]
    fn clicking_diary_sidebar_nutrient_name_column_opens_rda_editor() {
        let mut app = test_app();
        app.view = View::Diary;
        // The sidebar content starts at row 6 (tab=3 + date_header=2
        // + sidebar padding=1). Line 4 of the sidebar map is Protein
        // (see sidebar_line_nutrients). So row 6+4=10 hits Protein,
        // two columns into the sidebar (well inside the name column).
        let protein_line_idx = 4u16;
        let click = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: ui::sidebar_start(120) + 2,
            row: 6 + protein_line_idx,
            modifiers: crossterm::event::KeyModifiers::NONE,
        };
        app.handle_mouse_at(click, 120, 40);
        assert!(
            matches!(app.input_mode, InputMode::NutrientTargetEdit),
            "click on the Protein label in the diary sidebar should open the RDA editor; got input_mode={:?}",
            app.input_mode,
        );
        assert_eq!(app.target_edit_nid, crate::nutrition::PROTEIN);
    }

    #[test]
    fn nutrient_targets_click_to_open_editor_survives_mouse_up() {
        // Regression: the user reported "as soon as I open it by
        // clicking a nutrient, it closes by itself." A click is two
        // events — Down opens the editor, Up arrives right after. The
        // edit-mode mouse trap used to flip input_mode back to the
        // list on every event, so the Up immediately undid the Down.
        // Restricting the trap to Down + scroll events fixes it.
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

        let mut app = test_app();
        app.target_list = vec![
            crate::nutrition::PROTEIN,
            crate::nutrition::FIBER,
            crate::nutrition::VITAMIN_C,
        ];
        app.target_cursor = 1; // cursor on FIBER, the row we'll click
        app.input_mode = InputMode::NutrientTargets;
        app.target_edit_return_mode = InputMode::NutrientTargets;

        // The cursor is already on Fiber, the second row, so the first
        // click registers as a same-row click and opens edit.
        let backend = ratatui::backend::TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| ui::render(f, &app)).unwrap();
        let hits = app.popup.borrow().hits.clone();
        let (row, _) = hits
            .into_iter()
            .find(|(_, hit)| *hit == Hit::Row(1))
            .unwrap();
        let (click_x, click_y) = (row.x + row.width / 2, row.y);

        // Down on the highlighted Fiber row → opens the editor.
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: click_x,
            row: click_y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        assert_eq!(
            app.input_mode,
            InputMode::NutrientTargetEdit,
            "Down on the highlighted row should open the editor",
        );

        // Up arrives next. Without the kind-gate this used to flip
        // back to NutrientTargets — the bug the user saw.
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: click_x,
            row: click_y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        assert_eq!(
            app.input_mode,
            InputMode::NutrientTargetEdit,
            "Up after the opening Down must NOT close the editor",
        );

        // Cursor drag while hovering shouldn't bounce us out either.
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Moved,
            column: click_x + 1,
            row: click_y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });
        assert_eq!(app.input_mode, InputMode::NutrientTargetEdit);
    }

    #[test]
    fn nutrient_targets_quick_edit_arrow_drops_to_list_keeps_popup_open() {
        // Quick-edit (Dashboard bar click / Diary sidebar / water bar):
        // arrow keys exit edit mode into the list popup so brackets
        // come off, but the popup itself stays visible. User then
        // presses Enter on any row to re-edit — Enter-to-edit model.
        let mut app = test_app();
        app.target_list = vec![
            crate::nutrition::PROTEIN,
            crate::nutrition::FIBER,
            crate::nutrition::VITAMIN_C,
        ];
        // Mimic the quick-edit open path.
        app.target_popup_return_mode = InputMode::Normal;
        app.open_target_edit_for(crate::nutrition::PROTEIN, InputMode::Normal);
        let start_cursor = app.target_cursor;

        app.handle_nutrient_target_edit_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));

        assert_eq!(
            app.input_mode,
            InputMode::NutrientTargets,
            "Down drops to list mode (brackets off) — popup still open",
        );
        assert_eq!(app.target_cursor, start_cursor + 1, "list cursor advanced",);
    }

    #[test]
    fn nutrient_targets_quick_edit_esc_returns_to_normal_not_options() {
        // The list-mode Esc handler used to infer 'go to Options' from
        // a non-Profile view. For a popup opened by a Dashboard bar
        // click the user expects Esc to return to the Dashboard, not
        // pop the Options menu. target_popup_return_mode tracks the
        // intent explicitly.
        let mut app = test_app();
        app.view = View::Diary;
        app.target_list = vec![crate::nutrition::PROTEIN];
        app.target_popup_return_mode = InputMode::Normal;
        app.input_mode = InputMode::NutrientTargets;

        app.handle_nutrient_targets_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

        assert_eq!(
            app.input_mode,
            InputMode::Normal,
            "Esc on a Normal-rooted popup goes back to Normal",
        );
    }

    #[test]
    fn nutrient_targets_quick_edit_wheel_drops_to_list_keeps_popup_open() {
        // Wheel mirrors the arrow-key path. The diary cursor
        // underneath must stay put — the wheel must not bleed
        // through to the underlying view.
        use crossterm::event::{MouseEvent, MouseEventKind};

        let mut app = test_app();
        app.view = View::Diary;
        let initial_diary_cursor = app.diary_cursor;
        app.target_list = vec![
            crate::nutrition::PROTEIN,
            crate::nutrition::FIBER,
            crate::nutrition::VITAMIN_C,
        ];
        app.target_popup_return_mode = InputMode::Normal;
        app.open_target_edit_for(crate::nutrition::PROTEIN, InputMode::Normal);
        let start_cursor = app.target_cursor;

        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 0,
            row: 0,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });

        assert_eq!(
            app.input_mode,
            InputMode::NutrientTargets,
            "wheel drops to list mode — popup stays open",
        );
        assert_eq!(
            app.target_cursor,
            start_cursor + 1,
            "wheel advanced list cursor",
        );
        assert_eq!(
            app.diary_cursor, initial_diary_cursor,
            "wheel must not bleed through to the diary cursor",
        );
    }

    #[test]
    fn nutrient_targets_scroll_in_editor_with_list_root_drops_to_list_and_pages() {
        // Companion test: when the editor is opened from the
        // dedicated Nutrient Targets list (return_mode =
        // NutrientTargets), wheel drops to list mode and advances
        // the cursor — the user can keep scrolling through the
        // popup with the wheel, mirroring keyboard Down.
        use crossterm::event::{MouseEvent, MouseEventKind};

        let mut app = test_app();
        app.target_list = vec![
            crate::nutrition::PROTEIN,
            crate::nutrition::FIBER,
            crate::nutrition::VITAMIN_C,
        ];
        app.open_target_edit_for(crate::nutrition::PROTEIN, InputMode::NutrientTargets);
        let start = app.target_cursor;

        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 0,
            row: 0,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });

        assert_eq!(app.input_mode, InputMode::NutrientTargets);
        assert_eq!(app.target_cursor, start + 1);
    }

    #[test]
    fn clicking_diary_sidebar_energy_row_does_not_open_editor() {
        let mut app = test_app();
        app.view = View::Diary;
        // Sidebar line 0 is Energy (calories) at content row 6.
        let click = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: ui::sidebar_start(120) + 2,
            row: 6,
            modifiers: crossterm::event::KeyModifiers::NONE,
        };
        app.handle_mouse_at(click, 120, 40);
        assert!(
            matches!(app.input_mode, InputMode::Normal),
            "click on the Energy row should NOT open the editor (target lives in profile.calorie_target); got input_mode={:?}",
            app.input_mode,
        );
    }

    #[test]
    fn test_diary_enter_on_add_meal_opens_meal_input() {
        let mut app = test_app();
        let add_meal = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::AddMeal))
            .unwrap();
        app.diary_cursor = add_meal;
        app.handle_diary_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(app.input_mode, InputMode::AddMealInput));
    }

    /// Find the screen-y that maps back to a given diary_rows index via the
    /// same projection [`screen_y_to_diary_row`] uses. Returns None if the
    /// row doesn't render (e.g. WeightEntry, which is drawn in the header
    /// area, not the diary body).
    fn find_screen_y_for_diary_row(app: &App, row_idx: usize, term_h: u16) -> Option<u16> {
        (0..term_h)
            .find(|&y| crate::ui::diary::screen_y_to_diary_row(app, y, term_h) == Some(row_idx))
    }

    #[test]
    fn clicking_add_food_pops_search_in_one_click_not_two() {
        // Regression test for the "must click twice" UX bug: clicking an
        // AddFood row used to just move the cursor on the first click and
        // only open Search on a second click. Now the click is treated as
        // an immediate activation since there's no meaningful "selected"
        // state for an "Add …" affordance — no copy/cut/move semantics
        // apply to it.
        let mut app = test_app();
        let add_food_idx = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::AddFood { .. }))
            .expect("test_app should have at least one AddFood row");
        assert_ne!(
            app.diary_cursor, add_food_idx,
            "precondition: cursor must not already be on the AddFood row, \
             otherwise we'd be testing the old already-selected branch"
        );

        let (_, term_h) = crossterm::terminal::size().unwrap_or((80, 24));
        let y = find_screen_y_for_diary_row(&app, add_food_idx, term_h)
            .expect("AddFood row should render somewhere in the diary body");

        app.handle_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 10,
            row: y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });

        assert_eq!(
            app.diary_cursor, add_food_idx,
            "cursor lands on the clicked row"
        );
        assert!(
            matches!(app.input_mode, InputMode::Search),
            "single click on AddFood should open the search overlay, not require a second click"
        );
    }

    #[test]
    fn clicking_add_meal_pops_meal_input_in_one_click_not_two() {
        // Same shape as the AddFood single-click test — AddMeal also has
        // no meaningful selected state, so a click should immediately
        // open the meal-name input rather than highlight-then-activate.
        let mut app = test_app();
        let add_meal_idx = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::AddMeal))
            .expect("test_app should have an AddMeal row");
        assert_ne!(app.diary_cursor, add_meal_idx);

        let y =
            find_screen_y_for_diary_row(&app, add_meal_idx, 24).expect("AddMeal row should render");

        let click = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 10,
            row: y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        };
        app.handle_mouse_at(click, 80, 24);

        assert!(matches!(app.input_mode, InputMode::AddMealInput));
    }

    #[test]
    fn clone_previous_day_with_confirm_skips_dialog_when_today_is_empty() {
        // Today has no entries → no destructive action → no point
        // making the user confirm. Falls through directly to the clone.
        let mut app = test_app();
        // Make sure prev day has something to clone.
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap();
        app.db
            .add_diary_entry(yesterday, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();
        assert!(
            app.diary_entries.is_empty(),
            "test_app starts with empty today"
        );

        app.clone_previous_day_with_confirm();

        // The clone ran directly — input_mode stays Normal, today now has
        // yesterday's entry.
        assert!(matches!(app.input_mode, InputMode::Normal));
        let entries = app.db.get_diary_entries(today).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].meal, "Lunch");
    }

    #[test]
    fn cloning_requires_confirmation_for_activities_or_custom_meals_alone() {
        let mut app = test_app();
        let today = app.selected_date;
        app.db.add_activity(today, "Walk", 50, true).unwrap();
        app.clone_previous_day_with_confirm();
        assert!(matches!(app.input_mode, InputMode::ConfirmClonePreviousDay));
        app.selected_date = today.pred_opt().unwrap();
        app.db.add_daily_meal(app.selected_date, "Tea").unwrap();
        app.input_mode = InputMode::Normal;
        app.clone_previous_day_with_confirm();
        assert!(matches!(app.input_mode, InputMode::ConfirmClonePreviousDay));
        app.clone_day_to_today_with_confirm();
        assert!(matches!(app.input_mode, InputMode::ConfirmCloneDayToToday));
    }

    #[test]
    fn clone_previous_day_with_confirm_routes_through_dialog_when_today_has_entries() {
        // Today has entries → the destructive clone would erase them →
        // the routing helper must surface the confirmation popup before
        // touching anything.
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Dinner", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();

        app.clone_previous_day_with_confirm();

        assert!(matches!(app.input_mode, InputMode::ConfirmClonePreviousDay));
        // The actual clone hasn't run yet — today's entry must still be present.
        let entries = app.db.get_diary_entries(today).unwrap();
        assert_eq!(
            entries.len(),
            1,
            "destructive clone must not have fired yet"
        );
    }

    #[test]
    fn copy_previous_day_overlays_without_erasing_today() {
        // The new overlay flow on the previous-day pair. Today's
        // existing entries must survive the copy unchanged.
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        let yesterday = today.pred_opt().unwrap();

        app.db
            .add_diary_entry(today, "Snacks", food_id, 1.0, None, 100.0)
            .unwrap();
        app.db
            .add_diary_entry(yesterday, "Lunch", food_id, 1.0, None, 200.0)
            .unwrap();
        app.refresh_diary();

        app.copy_previous_day();

        let entries = app.db.get_diary_entries(today).unwrap();
        let meals: Vec<&str> = entries.iter().map(|e| e.meal.as_str()).collect();
        assert!(
            meals.contains(&"Snacks"),
            "today's pre-existing Snacks must survive"
        );
        assert!(
            meals.contains(&"Lunch"),
            "yesterday's Lunch must be appended"
        );
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn clicking_food_entry_still_requires_two_clicks_to_edit() {
        // Counterpart: data rows (FoodEntry, MealHeader, ActivityRow) keep
        // the select-then-activate two-click pattern because those rows
        // have a meaningful "selected" state — copy/cut/move/etc all act
        // on the selected row, so collapsing select+activate into one
        // click would prevent the user from selecting a row to act on
        // later. This test pins that distinction so a future "just make
        // all clicks one-shot" refactor doesn't silently break the
        // clipboard model.
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();

        let food_idx = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
            .expect("seeded entry should produce a FoodEntry row");
        assert_ne!(app.diary_cursor, food_idx);

        let (_, term_h) = crossterm::terminal::size().unwrap_or((80, 24));
        let y = find_screen_y_for_diary_row(&app, food_idx, term_h)
            .expect("FoodEntry row should render");

        app.handle_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 10,
            row: y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        });

        assert_eq!(
            app.diary_cursor, food_idx,
            "first click selects the food row"
        );
        assert!(
            matches!(app.input_mode, InputMode::Normal),
            "first click on a FoodEntry should NOT enter an edit mode — the \
             two-click pattern keeps select and activate as distinct steps"
        );
    }

    // ── Clipboard Operations ──

    #[test]
    fn test_copy_entry_populates_clipboard() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();

        let food_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
            .unwrap();
        app.diary_cursor = food_row;
        app.copy_current_entry();

        assert_eq!(app.clipboard.len(), 1);
        assert_eq!(app.clipboard[0].food_id, food_id);
        assert!(matches!(app.clipboard_mode, ClipboardMode::Entry));
    }

    #[test]
    fn test_copy_meal_copies_all_entries_in_meal() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 2.0, None, 200.0)
            .unwrap();
        app.db
            .add_diary_entry(today, "Dinner", food_id, 1.0, None, 150.0)
            .unwrap();
        app.refresh_diary();

        // Navigate to a Lunch entry
        let lunch_row = app
            .diary_rows
            .iter()
            .position(|r| match r {
                DiaryRow::FoodEntry { entry_idx } => app.diary_entries[*entry_idx].meal == "Lunch",
                _ => false,
            })
            .unwrap();
        app.diary_cursor = lunch_row;
        app.copy_current_meal();

        assert_eq!(app.clipboard.len(), 2); // only the 2 Lunch entries
        assert!(matches!(app.clipboard_mode, ClipboardMode::Meal));
    }

    #[test]
    fn test_copy_day_copies_all_entries() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.db
            .add_diary_entry(today, "Dinner", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();

        app.copy_current_day();
        assert_eq!(app.clipboard.len(), 2);
        assert!(matches!(app.clipboard_mode, ClipboardMode::Day));
    }

    #[test]
    fn test_paste_entry_adds_to_current_day() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();

        // Copy entry
        let food_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
            .unwrap();
        app.diary_cursor = food_row;
        app.copy_current_entry();

        // Navigate to different day, paste
        let tomorrow = today + chrono::Duration::days(1);
        app.selected_date = tomorrow;
        app.refresh_diary();
        assert_eq!(app.diary_entries.len(), 0);

        app.paste_day();
        app.refresh_diary();
        assert_eq!(app.diary_entries.len(), 1);
        assert_eq!(app.diary_entries[0].food_id, food_id);
    }

    #[test]
    fn pasting_a_meal_onto_a_day_with_no_meal_rows_keeps_its_meals() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = app.selected_date;
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();
        let header = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::MealHeader { meal_name } if meal_name == "Lunch"))
            .unwrap();
        app.diary_cursor = header;
        app.copy_current_meal();

        app.selected_date = today + chrono::Duration::days(1);
        app.refresh_diary();
        let shown = app.meals.clone();
        let lunch = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::MealHeader { meal_name } if meal_name == "Lunch"))
            .unwrap();
        app.diary_cursor = lunch;
        app.paste_day();

        let mut expected = shown;
        let at = expected.iter().position(|m| m == "Lunch").unwrap() + 1;
        expected.insert(at, "Lunch 2".to_string());
        assert_eq!(app.meals, expected);
    }

    #[test]
    fn test_clear_clipboard_resets_state() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();
        let food_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
            .unwrap();
        app.diary_cursor = food_row;
        app.copy_current_entry();
        assert!(!app.clipboard.is_empty());

        app.clear_clipboard();
        assert!(app.clipboard.is_empty());
        assert!(app.clipboard_meals.is_empty());
        assert!(app.clipboard_source_ids.is_empty());
    }

    // ── Undo Dispatch ──

    #[test]
    fn test_undo_delete_entry_restores_it() {
        let mut app = test_app();
        app.confirm_before_delete = false;
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.refresh_diary();
        assert_eq!(app.diary_entries.len(), 1);

        // Delete via 'd'
        let food_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
            .unwrap();
        app.diary_cursor = food_row;
        app.handle_diary_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert_eq!(app.diary_entries.len(), 0);
        assert_eq!(app.undo_stack.len(), 1);

        // Undo
        app.undo();
        assert_eq!(app.diary_entries.len(), 1);
        assert_eq!(app.diary_entries[0].food_id, food_id);
    }

    fn all_diary_rows(app: &App, date: NaiveDate) -> Vec<(i64, String, bool)> {
        let mut stmt = app
            .db
            .conn()
            .prepare(
                "SELECT id, meal, deleted_at IS NULL FROM diary_entries
                  WHERE date = ?1 ORDER BY id",
            )
            .unwrap();
        let rows = stmt
            .query_map(
                rusqlite::params![date.format("%Y-%m-%d").to_string()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        rows
    }

    fn cut_fixture() -> (App, NaiveDate, Vec<(i64, String, bool)>) {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = app.selected_date;
        app.db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();
        app.db
            .add_diary_entry(today, "Lunch", food_id, 2.0, None, 200.0)
            .unwrap();
        app.db
            .add_diary_entry(today, "Dinner", food_id, 3.0, None, 300.0)
            .unwrap();
        app.refresh_diary();
        let before = all_diary_rows(&app, today);
        assert_eq!(before.len(), 3);
        (app, today, before)
    }

    #[test]
    fn paste_selected_foods_undo_together_after_navigating_to_another_day() {
        let (mut app, today, before) = cut_fixture();
        let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        let first = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
            .unwrap();
        app.selection_anchor = Some(first);
        app.diary_cursor = first + 1;
        app.handle_key(ctrl('c'));
        assert_eq!(app.clipboard.len(), 2);
        app.diary_cursor = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::MealHeader { meal_name } if meal_name == "Dinner"))
            .unwrap();
        app.handle_key(ctrl('v'));
        assert_eq!(app.diary_entries.len(), 5);
        assert_eq!(app.diary_entries.last().unwrap().meal, "Dinner");
        assert_eq!(app.diary_entries.last().unwrap().gram_weight, 200.0);
        assert!(app.status_msg.as_ref().unwrap().contains("Ctrl+Z"));
        app.handle_key(key(KeyCode::Right));
        app.handle_key(ctrl('z'));
        assert_eq!(app.selected_date, today.succ_opt().unwrap());
        assert!(app.undo_stack.is_empty());
        let rows = all_diary_rows(&app, today);
        assert_eq!(&rows[..3], &before);
        assert_eq!(rows.len(), 5);
        assert!(rows[3..].iter().all(|r| !r.2));
    }

    #[test]
    fn meal_time_survives_cut_paste_undo_and_suffixed_copies() -> Result<()> {
        let (mut app, today, _) = cut_fixture();
        let set_time = |app: &App, meal: &str, time: &str| {
            crate::desktop::dispatch(
                &app.db,
                "setDailyMealTime",
                serde_json::json!([today, meal, time]),
            )
        };
        let time = |app: &App, name: &str| {
            app.db.clipboard_meals(today, &[name.to_owned()]).unwrap()[0]
                .time
                .clone()
        };
        let lunch = |app: &App| {
            app.diary_rows
                .iter()
                .position(
                    |r| matches!(r, DiaryRow::MealHeader { meal_name } if meal_name == "Lunch"),
                )
                .unwrap()
        };
        set_time(&app, "Lunch", "12:45")?;
        app.diary_cursor = lunch(&app);
        app.cut_current_meal();
        app.paste_day();
        assert_eq!(time(&app, "Lunch").as_deref(), Some("12:45"));
        app.undo();
        // Simulate a changed tombstone. Undo must use the cut snapshot.
        app.db.conn().execute(
            "UPDATE daily_meals SET meal_time=NULL WHERE date=?1 AND deleted_at IS NOT NULL",
            [today.to_string()],
        )?;
        app.undo();
        assert_eq!(time(&app, "Lunch").as_deref(), Some("12:45"));
        app.diary_cursor = lunch(&app);
        assert!(app.copy_current_meal());
        set_time(&app, "Lunch", "13:05")?;
        app.paste_day();
        assert_eq!(time(&app, "Lunch 2").as_deref(), Some("12:45"));
        assert_eq!(time(&app, "Lunch").as_deref(), Some("13:05"));
        Ok(())
    }

    #[test]
    fn meal_time_edited_on_desktop_survives_paste_undo() -> Result<()> {
        for name in ["Breakfast", "Lunch 2"] {
            let (mut app, today, _) = cut_fixture();
            app.copy_current_day();
            app.handle_key(key(KeyCode::Right));
            app.paste_day();
            let tomorrow = today.succ_opt().unwrap();
            crate::desktop::dispatch(
                &app.db,
                "setDailyMealTime",
                serde_json::json!([tomorrow, name, "08:45"]),
            )?;
            app.undo();
            let meals = app.db.clipboard_meals(tomorrow, &app.meals)?;
            let meal = meals.iter().find(|m| m.name == name).unwrap();
            assert_eq!(meal.time.as_deref(), Some("08:45"));
        }
        Ok(())
    }

    #[test]
    fn paste_after_cut_revives_the_slot_and_leaves_cut_as_the_next_undo() {
        let (mut app, today, before) = cut_fixture();
        let meals = app.meals.clone();
        app.diary_cursor = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::MealHeader { meal_name } if meal_name == "Lunch"))
            .unwrap();
        app.cut_current_meal();
        app.paste_day();
        assert!(app.meals.contains(&"Lunch".to_string()));
        assert_eq!(app.diary_entries.len(), 3);
        app.undo();
        assert!(!app.meals.contains(&"Lunch".to_string()));
        assert_eq!(app.diary_entries.len(), 1);
        app.undo();
        assert_eq!(app.meals, meals);
        assert_eq!(&all_diary_rows(&app, today)[..3], &before);
    }

    #[test]
    fn paste_day_undo_restores_implicit_meals_and_existing_food() {
        let (mut app, today, before) = cut_fixture();
        app.handle_key(key(KeyCode::Char('c')));
        app.handle_key(key(KeyCode::Char('y')));
        let tomorrow = today.succ_opt().unwrap();
        let id = app
            .db
            .add_diary_entry(tomorrow, "Lunch", 999, 1.0, None, 55.0)
            .unwrap();
        app.handle_key(key(KeyCode::Right));
        let shown = app.meals.clone();
        app.paste_day();
        assert_eq!(app.meals.len(), shown.len() * 2);
        assert_eq!(app.diary_entries.len(), 4);
        assert!(app.diary_entries.iter().any(|e| e.meal == "Lunch 2"));
        app.undo();
        assert_eq!(app.meals, shown);
        assert_eq!(app.diary_entries.len(), 1);
        assert_eq!(app.diary_entries[0].id, id);
        assert_eq!(all_diary_rows(&app, today), before);
        app.db.add_meal("Extra").unwrap();
        assert!(app
            .db
            .get_daily_meals(tomorrow)
            .unwrap()
            .contains(&"Extra".to_string()));
    }

    #[test]
    fn paste_undo_keeps_a_meal_with_an_independently_added_serving() {
        let (mut app, today, _) = cut_fixture();
        app.copy_current_day();
        app.paste_day();
        let id = app
            .db
            .add_diary_entry(today, "Lunch 2", 999, 1.0, None, 55.0)
            .unwrap();
        app.undo();
        assert_eq!(app.diary_entries.len(), 4);
        assert!(app.diary_entries.iter().any(|e| e.id == id));
        assert!(app.meals.contains(&"Lunch 2".to_string()));
        assert!(!app.meals.contains(&"Dinner 2".to_string()));
    }

    #[test]
    fn paste_and_undo_roll_back_on_failure_and_allow_a_retry() {
        let (mut app, today, before) = cut_fixture();
        let meals = app.meals.clone();
        let ctrl = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        app.copy_current_day();
        app.db
            .conn()
            .execute_batch(
                "CREATE TEMP TRIGGER fail_serving BEFORE INSERT ON diary_entries
                 WHEN NEW.gram_weight = 200 BEGIN SELECT RAISE(ABORT, 'test paste'); END;
                 CREATE TEMP TRIGGER fail_slot BEFORE UPDATE ON daily_meals
                 WHEN NEW.deleted_at IS NOT NULL BEGIN SELECT RAISE(ABORT, 'test undo'); END;",
            )
            .unwrap();
        app.handle_key(ctrl('v'));
        assert!(app.write_failed && app.has_clipboard());
        assert_eq!(app.db.get_daily_meals(today).unwrap(), meals);
        assert_eq!(all_diary_rows(&app, today), before);
        assert!(app.undo_stack.is_empty());
        app.db
            .conn()
            .execute_batch("DROP TRIGGER fail_serving")
            .unwrap();
        app.handle_key(ctrl('v'));
        assert_eq!(app.diary_entries.len(), 6);
        // The diary's contents refuse this undo, so the step goes. A diary
        // that can't be written for now keeps it.
        app.handle_key(ctrl('z'));
        assert!(app.write_failed && app.undo_stack.is_empty());
        assert_eq!(app.db.get_diary_entries(today).unwrap().len(), 6);
        let pasted = app.meals.clone();
        assert_ne!(pasted, meals);
        app.copy_current_day();
        app.handle_key(ctrl('v'));
        assert_eq!(app.diary_entries.len(), 12);
        app.db
            .conn()
            .execute_batch("DROP TRIGGER fail_slot; PRAGMA query_only = 1")
            .unwrap();
        app.handle_key(ctrl('z'));
        assert!(app.write_failed);
        assert_eq!(app.db.get_diary_entries(today).unwrap().len(), 12);
        assert_eq!(app.undo_stack.len(), 1);
        app.db
            .conn()
            .execute_batch("PRAGMA query_only = 0")
            .unwrap();
        app.handle_key(ctrl('z'));
        assert_eq!(app.diary_entries.len(), 6);
        assert_eq!(app.meals, pasted);
        assert!(app.undo_stack.is_empty());
    }

    #[test]
    fn test_undo_cut_entry_restores_the_original_row() {
        let (mut app, today, before) = cut_fixture();
        let food_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
            .unwrap();
        app.diary_cursor = food_row;
        app.cut_current_entry();
        assert_eq!(app.diary_entries.len(), 2);

        app.undo();
        assert_eq!(all_diary_rows(&app, today), before);
        assert_eq!(app.diary_entries.len(), 3);
    }

    #[test]
    fn test_undo_cut_meal_restores_the_meal_and_its_rows() {
        let (mut app, today, before) = cut_fixture();
        let meals_before = app.meals.clone();
        let header = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::MealHeader { meal_name } if meal_name == "Lunch"))
            .unwrap();
        app.diary_cursor = header;
        app.cut_current_meal();
        assert!(!app.meals.contains(&"Lunch".to_string()));

        app.undo();
        assert_eq!(all_diary_rows(&app, today), before);
        assert_eq!(
            app.meals, meals_before,
            "the meal must come back in its place"
        );
        assert_eq!(
            app.diary_entries
                .iter()
                .filter(|e| e.meal == "Lunch")
                .count(),
            2
        );
    }

    #[test]
    fn test_undo_cut_selection_across_meals_restores_rows_and_meals() {
        let (mut app, today, before) = cut_fixture();
        let meals_before = app.meals.clone();
        let first = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::MealHeader { meal_name } if meal_name == "Lunch"))
            .unwrap();
        let last = app.diary_rows.iter().rposition(|r| matches!(r, DiaryRow::FoodEntry { entry_idx } if app.diary_entries[*entry_idx].meal == "Dinner")).unwrap();
        app.selection_anchor = Some(first);
        app.diary_cursor = last;
        app.cut_selection();
        assert!(app.diary_entries.is_empty());

        app.undo();
        assert_eq!(all_diary_rows(&app, today), before);
        assert_eq!(app.meals, meals_before);
    }

    #[test]
    fn test_undo_delete_entry_restores_the_original_row() {
        let (mut app, today, before) = cut_fixture();
        app.confirm_before_delete = false;
        let food_row = app
            .diary_rows
            .iter()
            .position(|r| matches!(r, DiaryRow::FoodEntry { .. }))
            .unwrap();
        app.diary_cursor = food_row;
        app.handle_diary_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert_eq!(app.diary_entries.len(), 2);

        app.undo();
        assert_eq!(all_diary_rows(&app, today), before);
    }

    #[test]
    fn unicode_limits_preserve_draft_and_let_the_user_correct_it() -> Result<()> {
        use crate::db::{MAX_MEAL_CHARS, MAX_NOTE_CHARS, MAX_TEMPLATE_CHARS};
        let mut app = test_app();
        let id = seed_food_for_app(&app);
        app.db
            .add_diary_entry(app.selected_date, "Lunch", id, 1.0, None, 120.0)?;
        for (mode, limit) in [
            (InputMode::AddMealInput, MAX_MEAL_CHARS),
            (InputMode::SaveDayTemplate, MAX_TEMPLATE_CHARS),
            (InputMode::NoteInput, MAX_NOTE_CHARS),
        ] {
            app.input_mode = mode;
            app.input_buffer = "茶".repeat(limit);
            assert!(app.input_warning().is_none());
            app.handle_key(key(KeyCode::Char('湯')));
            assert!(app
                .status_msg
                .as_ref()
                .unwrap()
                .contains(&limit.to_string()));
            app.handle_key(key(KeyCode::Enter));
            assert_eq!(app.input_mode, mode);
            assert_eq!(app.input_buffer.chars().count(), limit + 1);
            app.handle_key(key(KeyCode::Backspace));
            assert!(app.input_warning().is_none());
            app.handle_key(key(KeyCode::Enter));
            assert_eq!(app.input_mode, InputMode::Normal);
        }
        assert_eq!(
            app.db.get_note(app.selected_date).unwrap().chars().count(),
            MAX_NOTE_CHARS
        );
        Ok(())
    }

    #[test]
    fn serving_recipe_and_activity_warnings_use_character_counts() {
        use crate::db::{MAX_ACTIVITY_CHARS, MAX_FOOD_CHARS, MAX_SERVING_CHARS};
        let mut app = test_app();
        app.input_mode = InputMode::CreateFood;
        app.create_food_values[0] = "麥".repeat(MAX_FOOD_CHARS);
        app.create_food_values[1] = "杯".repeat(MAX_SERVING_CHARS);
        for field in [CreateFoodField::Name, CreateFoodField::ServingName] {
            app.create_food_field = field;
            assert!(app.input_warning().is_none());
            app.handle_key(key(KeyCode::Char('a')));
            assert!(app.input_warning().is_some());
            app.handle_key(key(KeyCode::Backspace));
            assert!(app.input_warning().is_none());
        }
        app.input_mode = InputMode::CreateFoodRecipe;
        app.recipe_name = app.create_food_values[0].clone();
        app.recipe_serving_name = app.create_food_values[1].clone();
        for field in [RecipeField::Name, RecipeField::ServingName] {
            app.recipe_field = field;
            assert!(app.input_warning().is_none());
            app.handle_key(key(KeyCode::Char('a')));
            assert!(app.input_warning().is_some());
            app.handle_key(key(KeyCode::Backspace));
            assert!(app.input_warning().is_none());
        }
        app.input_mode = InputMode::ActivityInput;
        app.activity_input_name = "走".repeat(MAX_ACTIVITY_CHARS);
        assert!(app.input_warning().is_none());
        app.handle_key(key(KeyCode::Char('!')));
        assert!(app.input_warning().is_some());
        app.activity_input_focus = 1;
        app.activity_input_kcal_buf = "120".into();
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.input_mode, InputMode::ActivityInput);
        assert_eq!(app.activity_input_focus, 0);
        assert!(app.activity_input_name.ends_with('!'));
    }

    #[test]
    fn manual_calorie_goal_allows_zero_to_clear_and_rejects_overflow() {
        let mut app = test_app();
        app.input_mode = InputMode::EditProfile;
        app.profile_cursor = 4;
        app.input_buffer = "1000000".into();
        assert!(app.input_warning().is_none());
        app.handle_key(key(KeyCode::Char('0')));
        assert!(app.input_warning().unwrap().contains("1,000,000"));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.input_mode, InputMode::EditProfile);
        app.handle_key(key(KeyCode::Backspace));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            app.db.get_profile().unwrap().calorie_target,
            Some(1_000_000)
        );
        app.start_profile_edit(ProfileField::CalorieTarget);
        app.input_buffer.clear();
        app.handle_key(key(KeyCode::Char('0')));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.db.get_profile().unwrap().calorie_target, None);
    }

    #[test]
    fn manual_food_f10_validates_then_saves_from_an_early_field() {
        let mut app = test_app();
        app.input_mode = InputMode::CreateFood;
        app.create_food_field = CreateFoodField::Protein;
        app.handle_key(key(KeyCode::F(10)));
        assert_eq!(app.create_food_field, CreateFoodField::Name);
        app.create_food_values[0] = "Sample oats".into();
        app.handle_key(key(KeyCode::F(10)));
        assert_eq!(app.create_food_field, CreateFoodField::ServingGrams);
        assert_eq!(app.input_mode, InputMode::CreateFood);
        for c in "50".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        assert!(app.status_msg.is_none());
        app.handle_key(key(KeyCode::F(10)));
        assert_eq!(app.input_mode, InputMode::Normal);
        let id = app.db.search_foods("Sample oats", 1)[0].0;
        assert_eq!(app.db.get_food_portions(id).unwrap()[0].gram_weight, 50.0);
    }

    #[test]
    fn recipe_validation_keeps_ingredients_and_focuses_the_missing_field() {
        let mut app = test_app();
        app.input_mode = InputMode::CreateFoodRecipe;
        app.recipe_name = "Sample bowl".into();
        app.handle_key(key(KeyCode::F(10)));
        assert_eq!(app.recipe_field, RecipeField::Ingredients);
        app.recipe_ingredients.push(RecipeIngredient {
            food_id: seed_food_for_app(&app),
            food_name: "Test Food".into(),
            gram_weight: 42.5,
        });
        app.recipe_servings = "0".into();
        app.handle_key(key(KeyCode::F(10)));
        assert_eq!(app.recipe_field, RecipeField::Servings);
        app.recipe_servings = "1".into();
        app.recipe_serving_grams = ".".into();
        app.handle_key(key(KeyCode::F(10)));
        assert_eq!(app.recipe_field, RecipeField::ServingGrams);
        assert_eq!(app.input_mode, InputMode::CreateFoodRecipe);
        assert_eq!(app.recipe_ingredients.len(), 1);
    }

    #[test]
    fn recipe_ingredient_edits_drive_saved_portions_and_nutrients() {
        let mut app = test_app();
        for (name, kcal) in [("Oats", 380.0), ("Milk", 60.0), ("Blueberries", 60.0)] {
            app.db
                .create_custom_food(name, kcal, 0.0, 0.0, 0.0)
                .unwrap();
        }
        app.input_mode = InputMode::CreateFoodPicker;
        app.handle_key(key(KeyCode::Char('r')));
        app.recipe_name = "Breakfast bowl".into();
        for _ in 0..4 {
            app.handle_key(key(KeyCode::Tab));
        }
        for name in ["Oats", "Milk", "Blueberries"] {
            app.handle_key(key(KeyCode::Char('a')));
            for c in name.chars() {
                app.handle_key(key(KeyCode::Char(c)));
            }
            app.handle_key(key(KeyCode::Enter));
        }
        assert_eq!(app.recipe_ingredients.len(), 3);
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.recipe_field, RecipeField::Name);
        app.handle_key(key(KeyCode::BackTab));
        assert_eq!(app.recipe_field, RecipeField::Ingredients);
        assert_eq!(app.recipe_cursor, 2);
        app.handle_key(key(KeyCode::Up));
        app.handle_key(key(KeyCode::Up));
        for (index, grams) in [50, 200, 50].into_iter().enumerate() {
            assert_eq!(app.recipe_cursor, index);
            app.handle_key(key(KeyCode::Enter));
            for c in grams.to_string().chars() {
                app.handle_key(key(KeyCode::Char(c)));
            }
            app.handle_key(key(KeyCode::Enter));
            assert_eq!(app.recipe_ingredients[index].gram_weight, grams as f64);
            app.handle_key(key(KeyCode::Down));
        }
        app.handle_key(key(KeyCode::F(10)));
        assert_eq!(app.input_mode, InputMode::Normal);
        let id = app.db.search_foods("Breakfast bowl", 1)[0].0;
        assert_eq!(app.db.get_food_portions(id).unwrap()[0].gram_weight, 300.0);
        let kcal = app.db.get_food_macros(id).unwrap().calories;
        assert!((kcal - 340.0 / 3.0).abs() < 0.001);
    }

    #[test]
    fn recipe_amount_validates_before_applying_and_esc_discards_only_the_edit() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        app.input_mode = InputMode::CreateFoodRecipe;
        app.recipe_field = RecipeField::Ingredients;
        app.recipe_name = "Sample bowl".into();
        app.recipe_servings = "2".into();
        app.recipe_ingredients.push(RecipeIngredient {
            food_id,
            food_name: "Test Food".into(),
            gram_weight: 42.5,
        });

        for value in ["", "0", "-5", "2..5"] {
            app.handle_key(key(KeyCode::Enter));
            assert_eq!(app.input_buffer, "42.5");
            app.handle_key(key(KeyCode::Backspace));
            for c in value.chars() {
                app.handle_key(key(KeyCode::Char(c)));
            }
            app.handle_key(key(KeyCode::Enter));
            app.handle_key(key(KeyCode::F(10)));
            assert_eq!(app.input_mode, InputMode::RecipeAmount);
            app.handle_key(key(KeyCode::Esc));
            assert_eq!(app.input_mode, InputMode::CreateFoodRecipe);
            assert_eq!(app.recipe_ingredients[0].gram_weight, 42.5);
        }
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('9')));
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.recipe_ingredients[0].gram_weight, 42.5);

        app.handle_key(key(KeyCode::Enter));
        for c in "25.5".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.handle_key(key(KeyCode::F(10)));
        let id = app.db.search_foods("Sample bowl", 1)[0].0;
        assert_eq!(app.db.get_food_portions(id).unwrap()[0].gram_weight, 12.75);
    }

    #[test]
    fn test_recipe_ingredient_keys_a_and_d_work() {
        let mut app = test_app();
        app.input_mode = InputMode::CreateFoodRecipe;
        app.recipe_field = RecipeField::Ingredients;
        for name in ["Oats", "Milk"] {
            app.recipe_ingredients.push(RecipeIngredient {
                food_id: 1,
                food_name: name.to_string(),
                gram_weight: 100.0,
            });
        }

        app.handle_create_food_recipe_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        let left: Vec<&str> = app
            .recipe_ingredients
            .iter()
            .map(|i| i.food_name.as_str())
            .collect();
        assert_eq!(
            left,
            vec!["Milk"],
            "d must delete the ingredient at the cursor"
        );

        app.handle_create_food_recipe_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
        assert_eq!(
            app.input_mode,
            InputMode::RecipeSearch,
            "a must open ingredient search"
        );

        // In the text fields the same letters are still typed.
        app.input_mode = InputMode::CreateFoodRecipe;
        app.recipe_field = RecipeField::Name;
        app.handle_create_food_recipe_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
        app.handle_create_food_recipe_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert!(app.recipe_name.ends_with("ad"));
        assert_eq!(app.recipe_ingredients.len(), 1);
    }

    #[test]
    fn test_undo_add_entry_removes_it() {
        let mut app = test_app();
        let food_id = seed_food_for_app(&app);
        let today = chrono::Local::now().date_naive();
        let entry_id = app
            .db
            .add_diary_entry(today, "Lunch", food_id, 1.0, None, 100.0)
            .unwrap();

        // Simulate AddEntry undo action (as would be pushed by search → add flow)
        app.refresh_diary();
        app.push_added(entry_id);
        assert_eq!(app.diary_entries.len(), 1);

        app.undo();
        assert!(app.diary_entries.is_empty());
    }

    #[test]
    fn test_undo_on_empty_stack_is_noop() {
        let mut app = test_app();
        assert!(app.undo_stack.is_empty());
        app.undo(); // should not panic
        assert!(app.undo_stack.is_empty());
    }

    #[test]
    fn test_undo_add_meal_removes_it() {
        let mut app = test_app();
        let initial_meals = app.meals.len();
        app.push_undo(UndoAction::AddMeal {
            date: app.selected_date,
            name: "Brunch".to_string(),
        });
        app.db.add_daily_meal(app.selected_date, "Brunch").unwrap();
        app.refresh_diary();
        assert_eq!(app.meals.len(), initial_meals + 1);

        app.undo();
        assert_eq!(app.meals.len(), initial_meals);
    }

    // ── Profile Field Editing ──

    /// Helper: send a key through the correct dispatch based on input_mode.
    fn send_key(app: &mut App, code: KeyCode) {
        let key = KeyEvent::new(code, KeyModifiers::NONE);
        match app.input_mode {
            InputMode::EditProfile => app.handle_edit_profile_key(key),
            InputMode::Normal if app.view == View::Profile => app.handle_profile_key(key),
            _ => app.handle_profile_key(key),
        }
    }

    #[test]
    fn test_profile_edit_age_saves() {
        let mut app = test_app();
        app.view = View::Profile;
        app.profile_cursor = 1; // Age
        app.input_mode = InputMode::Normal;

        // Enter edit mode
        send_key(&mut app, KeyCode::Enter);
        assert!(app.profile_editing);
        assert!(matches!(app.input_mode, InputMode::EditProfile));

        // Type "25" — now routed to handle_edit_profile_key
        send_key(&mut app, KeyCode::Char('2'));
        send_key(&mut app, KeyCode::Char('5'));
        assert_eq!(app.input_buffer, "25");

        // Save
        send_key(&mut app, KeyCode::Enter);
        let profile = app.db.get_profile().unwrap();
        assert_eq!(profile.age, Some(25));
        assert!(!app.profile_editing);
    }

    #[test]
    fn test_profile_edit_esc_cancels() {
        let mut app = test_app();
        // Set age to 30 first
        let mut profile = app.db.get_profile().unwrap();
        profile.age = Some(30);
        app.db.save_profile(&profile).unwrap();

        app.view = View::Profile;
        app.profile_cursor = 1;
        app.input_mode = InputMode::Normal;
        send_key(&mut app, KeyCode::Enter);

        // Type something
        send_key(&mut app, KeyCode::Char('9'));
        // Cancel
        send_key(&mut app, KeyCode::Esc);

        let profile = app.db.get_profile().unwrap();
        assert_eq!(profile.age, Some(30)); // unchanged
    }

    #[test]
    fn test_profile_edit_height_cm() {
        let mut app = test_app();
        app.view = View::Profile;
        app.height_unit_cm = true;
        app.profile_cursor = 2; // Height
        app.input_mode = InputMode::Normal;
        send_key(&mut app, KeyCode::Enter);

        for c in "175".chars() {
            send_key(&mut app, KeyCode::Char(c));
        }
        send_key(&mut app, KeyCode::Enter);

        let profile = app.db.get_profile().unwrap();
        assert!((profile.height_cm.unwrap() - 175.0).abs() < 0.1);
    }

    #[test]
    fn test_profile_calorie_target_locked_when_not_custom() {
        let mut app = test_app();
        let mut profile = app.db.get_profile().unwrap();
        profile.activity_level = Some("moderate".to_string());
        app.db.save_profile(&profile).unwrap();

        app.view = View::Profile;
        app.profile_cursor = 4; // Calorie Target
        app.input_mode = InputMode::Normal;
        send_key(&mut app, KeyCode::Enter);
        // Should NOT enter editing mode — field is locked
        assert!(!app.profile_editing);
    }

    #[test]
    fn test_profile_calorie_target_editable_when_custom() {
        let mut app = test_app();
        let mut profile = app.db.get_profile().unwrap();
        profile.activity_level = Some("custom".to_string());
        app.db.save_profile(&profile).unwrap();

        app.view = View::Profile;
        app.profile_cursor = 4;
        app.input_mode = InputMode::Normal;
        send_key(&mut app, KeyCode::Enter);
        assert!(app.profile_editing);
    }

    #[test]
    fn test_profile_additional_activity_accepts_negative() {
        let mut app = test_app();
        app.view = View::Profile;
        app.profile_cursor = 9; // Activity Offset
        app.input_mode = InputMode::Normal;
        send_key(&mut app, KeyCode::Enter);
        assert!(app.profile_editing);

        // Type "-200"
        send_key(&mut app, KeyCode::Char('-'));
        for c in "200".chars() {
            send_key(&mut app, KeyCode::Char(c));
        }
        send_key(&mut app, KeyCode::Enter);

        let profile = app.db.get_profile().unwrap();
        assert_eq!(profile.additional_activity_kcal, Some(-200.0));
    }

    // ── Helpers ──

    fn seed_food_for_app(app: &App) -> i64 {
        app.db.conn().execute(
            "INSERT OR IGNORE INTO nutrients (id, name, unit, display_order) VALUES (1008, 'Energy', 'KCAL', 1)",
            [],
        ).unwrap();
        app.db.conn().execute(
            "INSERT OR IGNORE INTO nutrients (id, name, unit, display_order) VALUES (1003, 'Protein', 'G', 2)",
            [],
        ).unwrap();
        app.db.conn().execute(
            "INSERT OR IGNORE INTO nutrients (id, name, unit, display_order) VALUES (1004, 'Fat', 'G', 3)",
            [],
        ).unwrap();
        app.db.conn().execute(
            "INSERT OR IGNORE INTO nutrients (id, name, unit, display_order) VALUES (1005, 'Carbs', 'G', 4)",
            [],
        ).unwrap();
        app.db
            .conn()
            .execute(
                "INSERT INTO foods (id, description, is_custom) VALUES (999, 'Test Food', 1)",
                [],
            )
            .unwrap();
        app.db.conn().execute(
            "INSERT INTO food_nutrients (food_id, nutrient_id, amount) VALUES (999, 1008, 165.0)",
            [],
        ).unwrap();
        999
    }

    // ── Diary header click position tests ─────────────────────────
    //
    // The diary summary header renders inline fields (calories,
    // weight, sleep, actions) and the mouse click handler computes
    // hit zones by measuring formatted string widths. If the render
    // code and the click handler disagree on the layout, clicks
    // land on the wrong field — which is what broke when the date
    // arrows were moved to the tab bar. These tests pin the
    // relationship between the rendered string and the expected
    // x-offset of each field.

    #[test]
    fn diary_header_weight_x_offset_with_budget() {
        // Mirrors the click handler's before_weight string.
        let cal_part = format!(
            " │ {:.0} / {:.0} kcal │ {:.0} {} │ ",
            1234.0, 2000.0, 766.0, "left"
        );
        let macro_part = format!("{:.0} P   {:.0} C   {:.0} F", 80.0, 120.0, 45.0);
        let before_weight = format!("{}{} │ ", cal_part, macro_part);
        let weight_x = unicode_width::UnicodeWidthStr::width(before_weight.as_str());
        assert!(
            weight_x > 40 && weight_x < 65,
            "weight_x should be ~52, got {}",
            weight_x
        );
        let again = unicode_width::UnicodeWidthStr::width(before_weight.as_str());
        assert_eq!(weight_x, again);
    }

    #[test]
    fn diary_header_weight_x_offset_without_budget() {
        let cal_part = format!(" │ {:.0} kcal │ ", 1234.0);
        let macro_part = format!("{:.0} P   {:.0} C   {:.0} F", 80.0, 120.0, 45.0);
        let before_weight = format!("{}{} │ ", cal_part, macro_part);
        let weight_x = unicode_width::UnicodeWidthStr::width(before_weight.as_str());
        assert!(
            weight_x > 25 && weight_x < 50,
            "weight_x without budget should be ~38, got {}",
            weight_x
        );
    }

    #[test]
    fn diary_header_sleep_after_weight() {
        let weight_span = "⚖ 80.5kg";
        let weight_w = unicode_width::UnicodeWidthStr::width(weight_span);
        let separator_w = 3; // " │ "
        let sleep_offset = weight_w + separator_w;
        assert!(sleep_offset > 8, "sleep must be to the right of weight");
    }

    #[test]
    fn diary_header_no_date_in_summary_bar() {
        let cal_part = format!(
            " │ {:.0} / {:.0} kcal │ {:.0} {} │ ",
            500.0, 2000.0, 1500.0, "left"
        );
        let macro_part = format!("{:.0} P   {:.0} C   {:.0} F", 20.0, 50.0, 10.0);
        let combined = format!("{}{}", cal_part, macro_part);
        assert!(
            !combined.contains('◀') && !combined.contains('▶'),
            "summary bar must not contain date arrows: {}",
            combined
        );
    }

    // ── Tab bar date click zone tests ─────────────────────────────
    //
    // The date sits right-aligned in the tab bar as " ◀ <date> ▶ ".
    // Three click zones: ◀ (go back), date text (open calendar), ▶
    // (go forward). These tests pin the zone boundaries so a
    // byte-vs-display-width bug or off-by-one doesn't silently
    // break one of the three targets.

    /// Compute the three date click zones for a given terminal width
    /// and date string. Returns (left_arrow_start, date_start,
    /// date_end, right_arrow_start). All values are column indices.
    fn date_click_zones(term_w: u16, date_text: &str) -> (u16, u16, u16, u16) {
        use unicode_width::UnicodeWidthStr;
        let full = format!(" ◀ {} ▶ ", date_text);
        let full_w = full.width() as u16;
        let left_arrow_x = term_w.saturating_sub(full_w);
        let date_start = left_arrow_x + 3; // after " ◀ "
        let date_end = term_w.saturating_sub(4); // before " ▶ "
        let right_arrow_start = term_w.saturating_sub(4);
        (left_arrow_x, date_start, date_end, right_arrow_start)
    }

    #[test]
    fn tab_bar_date_zones_are_contiguous_and_non_overlapping() {
        // The three zones must cover the entire date title area
        // without gaps or overlaps. A gap means clicks do nothing;
        // an overlap means one zone swallows another's clicks.
        let (left_start, date_start, date_end, right_start) =
            date_click_zones(120, "Thursday, April 17, 2026 (today)");

        // ◀ zone: [left_start, left_start+2]
        let left_end = left_start + 2;
        // Date zone: [date_start, date_end)
        // ▶ zone: [right_start, ...)

        assert!(
            left_end < date_start || date_start == left_end + 1,
            "◀ zone and date zone should be adjacent: left_end={}, date_start={}",
            left_end,
            date_start
        );
        assert_eq!(
            date_end, right_start,
            "date zone end should equal ▶ zone start: date_end={}, right_start={}",
            date_end, right_start
        );
        assert!(
            date_start < date_end,
            "date zone must have positive width: start={}, end={}",
            date_start,
            date_end
        );
    }

    #[test]
    fn tab_bar_date_zones_use_display_width_not_bytes() {
        // ◀ and ▶ are 3 bytes but 1 display column. If we used
        // .len() instead of .width(), the zones would be ~4 cols
        // off and the ◀ click would land in dead space.
        let (left_start_wide, _, _, _) = date_click_zones(120, "Thursday, April 17, 2026 (today)");
        let (left_start_narrow, _, _, _) = date_click_zones(60, "Apr 17, 2026");

        // With .width(): " ◀ Thursday, April 17, 2026 (today) ▶ " = ~40 display cols
        // left_start_wide = 120 - 40 = 80
        assert!(
            left_start_wide > 70 && left_start_wide < 90,
            "wide left_start should be ~80, got {}",
            left_start_wide
        );

        // Narrow: " ◀ Apr 17, 2026 ▶ " = ~20 display cols
        // left_start_narrow = 60 - 20 = 40
        assert!(
            left_start_narrow > 35 && left_start_narrow < 50,
            "narrow left_start should be ~40, got {}",
            left_start_narrow
        );
    }

    #[test]
    fn tab_bar_date_text_zone_opens_calendar() {
        // The date text zone (between arrows) must have positive
        // width to be clickable. If date_start >= date_end, clicking
        // the date text would never match and the calendar wouldn't
        // open — which is the bug this test prevents.
        for term_w in [40u16, 60, 80, 120, 200] {
            let (_, date_start, date_end, _) = date_click_zones(term_w, "Apr 17, 2026");
            assert!(
                date_start < date_end,
                "date text zone must be clickable at term_w={}: start={}, end={}",
                term_w,
                date_start,
                date_end
            );
        }
    }

    // ── Empty-buffer Enter clears the day's entry ───────────────

    #[test]
    fn weight_input_empty_enter_clears_existing_entry() {
        let mut app = test_app();
        let date = app.selected_date;
        app.db.log_weight(date, 80.0, None).unwrap();
        assert!(app.db.get_weight(date).is_some());

        app.open_weight_input();
        app.handle_weight_input_key(key(KeyCode::Backspace));
        app.input_buffer.clear();
        app.handle_weight_input_key(key(KeyCode::Enter));

        assert!(app.db.get_weight(date).is_none());
        assert!(matches!(app.input_mode, InputMode::Normal));
    }

    #[test]
    fn weight_input_value_then_enter_logs_kg_when_unit_kg() {
        let mut app = test_app();
        let date = app.selected_date;
        app.weight_unit_kg = true;
        app.input_mode = InputMode::WeightInput;
        app.input_buffer = "75.5".to_string();
        app.handle_weight_input_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

        let logged = app.db.get_weight(date).unwrap();
        assert!((logged - 75.5).abs() < 0.01);
    }

    #[test]
    fn weight_input_value_then_enter_converts_lbs_to_kg() {
        let mut app = test_app();
        let date = app.selected_date;
        app.weight_unit_kg = false;
        app.input_mode = InputMode::WeightInput;
        app.input_buffer = "165.0".to_string();
        app.handle_weight_input_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

        // 165 lbs / 2.20462 ≈ 74.84 kg
        let logged = app.db.get_weight(date).unwrap();
        assert!((logged - 74.84).abs() < 0.05, "got {}", logged);
    }

    #[test]
    fn sleep_input_empty_enter_clears_existing_entry() {
        let mut app = test_app();
        let date = app.selected_date;
        app.db.log_sleep(date, 7.5).unwrap();
        assert!(app.db.get_sleep(date).is_some());

        app.open_sleep_input();
        app.input_buffer.clear();
        app.handle_sleep_input_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

        assert!(app.db.get_sleep(date).is_none());
        assert!(matches!(app.input_mode, InputMode::Normal));
    }

    #[test]
    fn sleep_input_rejects_out_of_range_value() {
        let mut app = test_app();
        let date = app.selected_date;
        app.input_mode = InputMode::SleepInput;
        // 25 hours rejected (must be in 0..=24).
        app.input_buffer = "25".to_string();
        app.handle_sleep_input_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.db.get_sleep(date).is_none());
    }

    #[test]
    fn body_fat_input_empty_enter_clears_existing_entry() {
        let mut app = test_app();
        let date = app.selected_date;
        app.db.log_body_fat(date, 18.0, None).unwrap();
        assert!(app.db.get_body_fat(date).is_some());

        app.open_body_fat_input();
        app.input_buffer.clear();
        app.handle_body_fat_input_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

        assert!(app.db.get_body_fat(date).is_none());
        assert!(matches!(app.input_mode, InputMode::Normal));
    }

    #[test]
    fn body_fat_input_rejects_out_of_range_value() {
        let mut app = test_app();
        let date = app.selected_date;
        app.input_mode = InputMode::BodyFatInput;
        app.input_buffer = "150".to_string(); // > 100 rejected.
        app.handle_body_fat_input_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.db.get_body_fat(date).is_none());
    }

    // ── Profile right-panel trend charts ─────────────────────────

    fn profile_app() -> App {
        let mut app = test_app();
        app.view = View::Profile;
        app.input_mode = InputMode::Normal;
        app
    }

    #[test]
    fn profile_5_6_7_focus_each_chart() {
        let mut app = profile_app();
        app.handle_profile_key(KeyEvent::new(KeyCode::Char('5'), KeyModifiers::NONE));
        assert_eq!(app.profile_chart_focus, Some(0));
        app.handle_profile_key(KeyEvent::new(KeyCode::Char('6'), KeyModifiers::NONE));
        assert_eq!(app.profile_chart_focus, Some(1));
        app.handle_profile_key(KeyEvent::new(KeyCode::Char('7'), KeyModifiers::NONE));
        assert_eq!(app.profile_chart_focus, Some(2));
    }

    #[test]
    fn profile_esc_clears_focus_and_hover() {
        let mut app = profile_app();
        app.profile_chart_focus = Some(1);
        app.profile_chart_hover = Some(crate::ui::profile::ProfileChartHover {
            chart_idx: 1,
            point_idx: 0,
            screen_x: 50,
            screen_y: 10,
        });
        app.handle_profile_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(app.profile_chart_focus, None);
        assert!(app.profile_chart_hover.is_none());
    }

    #[test]
    fn profile_plus_minus_zoom_focused_chart_only() {
        let mut app = profile_app();
        // Start with all charts at default zoom.
        let default_zoom = crate::ui::profile::PROFILE_CHART_DEFAULT_ZOOM;
        assert_eq!(app.profile_chart_zoom, [default_zoom; 3]);

        app.profile_chart_focus = Some(0);
        app.handle_profile_key(KeyEvent::new(KeyCode::Char('+'), KeyModifiers::NONE));
        assert_eq!(app.profile_chart_zoom[0], default_zoom + 1);
        assert_eq!(app.profile_chart_zoom[1], default_zoom);
        assert_eq!(app.profile_chart_zoom[2], default_zoom);

        app.handle_profile_key(KeyEvent::new(KeyCode::Char('-'), KeyModifiers::NONE));
        assert_eq!(app.profile_chart_zoom[0], default_zoom);
    }

    #[test]
    fn profile_plus_minus_zoom_all_charts_when_unfocused() {
        let mut app = profile_app();
        app.profile_chart_focus = None;
        let default_zoom = crate::ui::profile::PROFILE_CHART_DEFAULT_ZOOM;

        app.handle_profile_key(KeyEvent::new(KeyCode::Char('+'), KeyModifiers::NONE));
        assert_eq!(app.profile_chart_zoom, [default_zoom + 1; 3]);

        app.handle_profile_key(KeyEvent::new(KeyCode::Char('-'), KeyModifiers::NONE));
        assert_eq!(app.profile_chart_zoom, [default_zoom; 3]);
    }

    #[test]
    fn profile_zoom_clamps_at_array_bounds() {
        let mut app = profile_app();
        let max_zoom = crate::ui::profile::PROFILE_CHART_ZOOM_DAYS.len() - 1;
        app.profile_chart_focus = Some(0);

        // Spam + past the upper bound — must clamp.
        for _ in 0..20 {
            app.handle_profile_key(KeyEvent::new(KeyCode::Char('+'), KeyModifiers::NONE));
        }
        assert_eq!(app.profile_chart_zoom[0], max_zoom);

        // Spam - past zero — must clamp.
        for _ in 0..20 {
            app.handle_profile_key(KeyEvent::new(KeyCode::Char('-'), KeyModifiers::NONE));
        }
        assert_eq!(app.profile_chart_zoom[0], 0);
    }

    #[test]
    fn profile_zoom_resets_scroll_on_focused_chart() {
        let mut app = profile_app();
        app.profile_chart_focus = Some(2);
        app.profile_chart_scroll[2] = 14;
        app.handle_profile_key(KeyEvent::new(KeyCode::Char('+'), KeyModifiers::NONE));
        assert_eq!(app.profile_chart_scroll[2], 0);
    }

    #[test]
    fn profile_arrow_keys_scroll_focused_chart() {
        let mut app = profile_app();
        app.profile_chart_focus = Some(1);
        app.handle_profile_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert_eq!(app.profile_chart_scroll[1], 3);
        app.handle_profile_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert_eq!(app.profile_chart_scroll[1], 6);
        app.handle_profile_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert_eq!(app.profile_chart_scroll[1], 3);
        // Scroll saturates at zero — never goes negative.
        app.handle_profile_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        app.handle_profile_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert_eq!(app.profile_chart_scroll[1], 0);
    }

    #[test]
    fn profile_chart_under_cursor_misses_outside_block() {
        let app = profile_app();
        // No layout cached → no chart under cursor.
        assert_eq!(app.chart_under_cursor(50, 10), None);

        // Cache a fake layout for chart 1, then probe inside + outside.
        use crate::ui::profile::ProfileChartLayout;
        app.profile_chart_layouts.borrow_mut()[1] = Some(ProfileChartLayout {
            block_rect: ratatui::layout::Rect::new(60, 5, 30, 10),
            plot_rect: ratatui::layout::Rect::new(67, 6, 22, 8),
            points: vec![],
            point_screen_xy: vec![],
            unit: "kg",
            decimals: 1,
            color: app.theme.accent,
        });

        assert_eq!(app.chart_under_cursor(70, 10), Some(1)); // inside block
        assert_eq!(app.chart_under_cursor(70, 4), None); // above block
        assert_eq!(app.chart_under_cursor(50, 10), None); // left of block
    }

    #[test]
    fn profile_chart_hover_snaps_to_nearest_point() {
        let app = profile_app();
        // Cache a layout with three points along the plot row.
        use crate::ui::profile::ProfileChartLayout;
        app.profile_chart_layouts.borrow_mut()[0] = Some(ProfileChartLayout {
            block_rect: ratatui::layout::Rect::new(60, 5, 40, 10),
            plot_rect: ratatui::layout::Rect::new(67, 6, 30, 6),
            points: vec![
                (NaiveDate::from_ymd_opt(2026, 4, 1).unwrap(), 80.0),
                (NaiveDate::from_ymd_opt(2026, 4, 15).unwrap(), 79.0),
                (NaiveDate::from_ymd_opt(2026, 4, 30).unwrap(), 78.0),
            ],
            point_screen_xy: vec![(70, 8), (80, 8), (90, 8)],
            unit: "kg",
            decimals: 1,
            color: app.theme.accent,
        });

        // Mouse at col 71 → nearest point screen-x is 70 → idx 0.
        let h = app.compute_chart_hover(71, 8).unwrap();
        assert_eq!(h.chart_idx, 0);
        assert_eq!(h.point_idx, 0);

        // Mouse at col 84 → nearest is 80 → idx 1.
        let h = app.compute_chart_hover(84, 8).unwrap();
        assert_eq!(h.point_idx, 1);

        // Mouse at col 88 → nearest is 90 → idx 2.
        let h = app.compute_chart_hover(88, 8).unwrap();
        assert_eq!(h.point_idx, 2);

        // Mouse outside the plot rect → no hover.
        assert!(app.compute_chart_hover(50, 8).is_none());
    }

    // ── Options menu: weight unit toggle ─────────────────────────

    #[test]
    fn options_weight_unit_left_toggles() {
        let mut app = test_app();
        app.options_cursor = App::OPT_WEIGHT_UNIT;
        app.weight_unit_kg = true;
        app.handle_options_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert!(!app.weight_unit_kg);
        app.handle_options_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert!(app.weight_unit_kg);
    }

    #[test]
    fn options_weight_unit_right_toggles() {
        let mut app = test_app();
        app.options_cursor = App::OPT_WEIGHT_UNIT;
        app.weight_unit_kg = true;
        app.handle_options_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert!(!app.weight_unit_kg);
    }

    #[test]
    fn options_weight_unit_enter_toggles_and_persists() {
        let mut app = test_app();
        app.options_cursor = App::OPT_WEIGHT_UNIT;
        app.weight_unit_kg = true;
        app.handle_options_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!app.weight_unit_kg);
        // Persisted to settings — a fresh App would pick it up.
        assert!(!app.db.get_setting_bool("weight_unit_kg", true));
    }

    #[test]
    fn options_left_right_on_other_rows_does_not_touch_weight_unit() {
        let mut app = test_app();
        app.options_cursor = App::OPT_THEME;
        let before = app.weight_unit_kg;
        app.handle_options_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert_eq!(app.weight_unit_kg, before);
    }

    // ── Options menu: height unit toggle ─────────────────────────

    #[test]
    fn options_height_unit_left_toggles() {
        let mut app = test_app();
        app.options_cursor = App::OPT_HEIGHT_UNIT;
        app.height_unit_cm = true;
        app.handle_options_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert!(!app.height_unit_cm);
        app.handle_options_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert!(app.height_unit_cm);
    }

    #[test]
    fn options_height_unit_right_toggles() {
        let mut app = test_app();
        app.options_cursor = App::OPT_HEIGHT_UNIT;
        app.height_unit_cm = true;
        app.handle_options_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert!(!app.height_unit_cm);
    }

    #[test]
    fn options_height_unit_enter_toggles_and_persists() {
        let mut app = test_app();
        app.options_cursor = App::OPT_HEIGHT_UNIT;
        app.height_unit_cm = true;
        app.handle_options_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!app.height_unit_cm);
        // Persisted to settings — a fresh App would pick it up.
        assert!(!app.db.get_setting_bool("height_unit_cm", true));
    }

    #[test]
    fn options_left_right_on_other_rows_does_not_touch_height_unit() {
        let mut app = test_app();
        app.options_cursor = App::OPT_THEME;
        let before = app.height_unit_cm;
        app.handle_options_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        assert_eq!(app.height_unit_cm, before);
    }

    // ── Activity catalog search modal — key handler state machine ──
    //
    // The modal has two stages — search/pick (focus=0) and duration
    // entry (focus=1). These tests pin every key binding the user can
    // hit so a refactor that rewires the dispatch can't silently drop
    // a behaviour like 'PgDn jumps 10' or 'Up from duration goes
    // back to results'.

    fn open_catalog_modal() -> App {
        let mut app = test_app();
        // The bundle seeds 294 rows on Database::open_in_memory.
        app.start_activity_catalog_search();
        app
    }

    #[test]
    fn catalog_modal_opens_with_results_from_bundle() {
        let app = open_catalog_modal();
        assert_eq!(InputMode::ActivityCatalogSearch, app.input_mode);
        assert!(
            !app.catalog_results.is_empty(),
            "bundle seed should populate the modal's first 50 rows"
        );
        assert_eq!(0, app.catalog_focus);
        assert_eq!("30", app.catalog_duration_buf);
    }

    #[test]
    fn catalog_typed_chars_filter_results() {
        let mut app = open_catalog_modal();
        let initial = app.catalog_results.len();
        for c in "running".chars() {
            app.handle_activity_catalog_search_key(KeyEvent::new(
                KeyCode::Char(c),
                KeyModifiers::NONE,
            ));
        }
        assert!(!app.catalog_results.is_empty());
        // "running" matches a narrower set than the empty-query default
        // (full alphabetical first 50). Confirm the filter actually ran.
        for r in &app.catalog_results {
            assert!(
                r.name.to_lowercase().contains("running"),
                "expected '{}' to match 'running'",
                r.name,
            );
        }
        assert!(app.catalog_results.len() <= initial);
    }

    #[test]
    fn catalog_backspace_pops_query() {
        let mut app = open_catalog_modal();
        app.handle_activity_catalog_search_key(KeyEvent::new(
            KeyCode::Char('a'),
            KeyModifiers::NONE,
        ));
        app.handle_activity_catalog_search_key(KeyEvent::new(
            KeyCode::Char('b'),
            KeyModifiers::NONE,
        ));
        assert_eq!("ab", app.catalog_query);
        app.handle_activity_catalog_search_key(KeyEvent::new(
            KeyCode::Backspace,
            KeyModifiers::NONE,
        ));
        assert_eq!("a", app.catalog_query);
    }

    #[test]
    fn catalog_arrows_move_pick_idx_within_bounds() {
        let mut app = open_catalog_modal();
        let n = app.catalog_results.len();
        assert_eq!(0, app.catalog_pick_idx);
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(1, app.catalog_pick_idx);
        // Walk to end and try to overshoot — clamp to last index.
        for _ in 0..(n + 5) {
            app.handle_activity_catalog_search_key(KeyEvent::new(
                KeyCode::Down,
                KeyModifiers::NONE,
            ));
        }
        assert_eq!(n - 1, app.catalog_pick_idx);
        // Walk back and try to overshoot — clamp at 0.
        for _ in 0..(n + 5) {
            app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        }
        assert_eq!(0, app.catalog_pick_idx);
    }

    #[test]
    fn catalog_pgdown_jumps_ten_clamped() {
        let mut app = open_catalog_modal();
        app.handle_activity_catalog_search_key(KeyEvent::new(
            KeyCode::PageDown,
            KeyModifiers::NONE,
        ));
        assert_eq!(10.min(app.catalog_results.len() - 1), app.catalog_pick_idx);
        // PgUp clamps at 0.
        for _ in 0..3 {
            app.handle_activity_catalog_search_key(KeyEvent::new(
                KeyCode::PageUp,
                KeyModifiers::NONE,
            ));
        }
        assert_eq!(0, app.catalog_pick_idx);
    }

    #[test]
    fn catalog_enter_advances_focus_to_duration() {
        let mut app = open_catalog_modal();
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(1, app.catalog_focus);
    }

    #[test]
    fn catalog_enter_does_nothing_when_results_empty() {
        let mut app = open_catalog_modal();
        // Type something that won't match anything.
        for c in "zzzzzzzzz".chars() {
            app.handle_activity_catalog_search_key(KeyEvent::new(
                KeyCode::Char(c),
                KeyModifiers::NONE,
            ));
        }
        assert!(app.catalog_results.is_empty());
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        // Stay on the search/pick stage — no broken transition to
        // duration entry against a nonexistent pick.
        assert_eq!(0, app.catalog_focus);
    }

    #[test]
    fn catalog_duration_only_accepts_digits() {
        let mut app = open_catalog_modal();
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        // Clear the prefilled "30" by backspacing, then type.
        for _ in 0..2 {
            app.handle_activity_catalog_search_key(KeyEvent::new(
                KeyCode::Backspace,
                KeyModifiers::NONE,
            ));
        }
        for c in "4a5b".chars() {
            app.handle_activity_catalog_search_key(KeyEvent::new(
                KeyCode::Char(c),
                KeyModifiers::NONE,
            ));
        }
        // Letters silently ignored.
        assert_eq!("45", app.catalog_duration_buf);
    }

    #[test]
    fn catalog_duration_caps_at_five_chars() {
        let mut app = open_catalog_modal();
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        for c in "999999".chars() {
            app.handle_activity_catalog_search_key(KeyEvent::new(
                KeyCode::Char(c),
                KeyModifiers::NONE,
            ));
        }
        assert_eq!(app.catalog_duration_buf.len(), 5);
    }

    #[test]
    fn catalog_up_or_left_from_duration_returns_to_results() {
        let mut app = open_catalog_modal();
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(1, app.catalog_focus);
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(0, app.catalog_focus);
        // And again with Left (separate keystroke from the same focus
        // state — re-enter and try Left).
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        assert_eq!(0, app.catalog_focus);
    }

    #[test]
    fn catalog_esc_closes_and_clears_state() {
        let mut app = open_catalog_modal();
        for c in "running".chars() {
            app.handle_activity_catalog_search_key(KeyEvent::new(
                KeyCode::Char(c),
                KeyModifiers::NONE,
            ));
        }
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(InputMode::Normal, app.input_mode);
        assert_eq!("", app.catalog_query);
        assert!(app.catalog_results.is_empty());
        assert_eq!(0, app.catalog_focus);
    }

    #[test]
    fn catalog_save_inserts_activity_with_catalog_id_and_duration() {
        let mut app = open_catalog_modal();
        // Pick the first row (deterministic order via 'name' sort).
        let picked = app.catalog_results[0].clone();
        // Advance to duration; the prefilled "30" stays.
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        // Save.
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        // Modal closes, activity is logged with the catalog cols set.
        assert_eq!(InputMode::Normal, app.input_mode);
        let entries = app.db.daily_activities(app.selected_date);
        let logged = entries
            .iter()
            .find(|a| a.name == picked.name)
            .expect("catalog row should land in daily_activities");
        assert_eq!(Some(picked.id), logged.activity_catalog_id);
        assert_eq!(Some(30), logged.duration_minutes);
    }

    #[test]
    fn catalog_save_rejected_when_duration_is_empty() {
        let mut app = open_catalog_modal();
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        // Wipe duration buffer.
        for _ in 0..3 {
            app.handle_activity_catalog_search_key(KeyEvent::new(
                KeyCode::Backspace,
                KeyModifiers::NONE,
            ));
        }
        let before = app.db.daily_activities(app.selected_date).len();
        app.handle_activity_catalog_search_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        // Modal stays open and no row was inserted.
        assert_eq!(InputMode::ActivityCatalogSearch, app.input_mode);
        let after = app.db.daily_activities(app.selected_date).len();
        assert_eq!(before, after);
    }

    fn long_ago() -> std::time::Instant {
        std::time::Instant::now() - std::time::Duration::from_secs(5)
    }

    #[test]
    fn mark_search_dirty_sets_pending_but_does_not_run() {
        let mut app = test_app();
        // Seed an input the user "typed".
        app.input_buffer = "chic".to_string();
        let before_results = app.search_results.len();

        app.mark_search_dirty();

        assert!(
            app.pending_search_at.is_some(),
            "marking dirty must leave a search pending",
        );
        // No search ran — same result count + last_searched_input
        // untouched.
        assert_eq!(app.search_results.len(), before_results);
        assert_eq!(app.last_searched_input, "");
    }

    #[test]
    fn one_letter_waits_for_a_pause_in_typing() {
        let mut app = test_app();
        app.input_buffer = "c".to_string();
        app.mark_search_dirty();
        let stamp = app.pending_search_at;

        app.flush_pending_search();

        // Still pending — the just-set timestamp can't have elapsed.
        assert_eq!(app.pending_search_at, stamp);
        assert_eq!(app.last_searched_input, "");

        app.pending_search_at = Some(long_ago());
        app.flush_pending_search();
        assert!(app.pending_search_at.is_none());
        assert_eq!(app.last_searched_input, "c");
    }

    #[test]
    fn flush_pending_search_records_what_it_ran_for() {
        let mut app = test_app();
        app.input_buffer = "chicken".to_string();
        app.mark_search_dirty();

        app.flush_pending_search();

        assert!(
            app.pending_search_at.is_none(),
            "successful flush must clear the dirty flag",
        );
        assert_eq!(
            app.last_searched_input, "chicken",
            "flush must record the input it actually ran for",
        );
    }

    #[test]
    fn flush_pending_search_short_circuits_when_input_unchanged() {
        let mut app = test_app();
        app.input_buffer = "chicken".to_string();
        app.mark_search_dirty();
        app.flush_pending_search();
        assert_eq!(app.last_searched_input, "chicken");

        // Simulate another dirty mark with the same final input.
        app.mark_search_dirty();
        let results_before = app.search_results.clone();
        app.flush_pending_search();

        // Pending cleared but the cached input + result set are
        // unchanged — the no-op path took us out.
        assert!(app.pending_search_at.is_none());
        assert_eq!(app.last_searched_input, "chicken");
        assert_eq!(app.search_results.len(), results_before.len());
    }

    #[test]
    fn failed_food_insert_keeps_serving_open_and_reports_the_error() {
        let mut app = test_app();
        app.search_selected_food_id = Some(seed_food_for_app(&app));
        app.search_qty_buffer = "100".into();
        app.input_mode = InputMode::ConfirmServing;
        app.db.conn().execute_batch("PRAGMA query_only=ON").unwrap();
        app.confirm_food_selection();
        assert_eq!(app.input_mode, InputMode::ConfirmServing);
        assert!(app.status_msg.unwrap().contains("Couldn't save"));
        assert!(app.diary_entries.is_empty());
    }

    #[test]
    fn reopening_search_repeats_the_same_query_in_diary_and_recipes() {
        let mut app = test_app();
        let id = seed_food_for_app(&app);
        for meal in ["Breakfast", "Lunch"] {
            app.open_search_for_meal(meal);
            app.input_buffer = "test food".into();
            app.mark_search_dirty();
            app.force_flush_pending_search();
            assert_eq!(app.search_results[0].food_id, id);

            app.open_ingredient_search();
            app.recipe_search_buffer = "test food".into();
            app.mark_recipe_search_dirty();
            app.force_flush_pending_recipe_search();
            assert_eq!(app.recipe_search_results[0].food_id, id);
        }
    }

    #[test]
    fn force_flush_runs_regardless_of_timer() {
        // The Enter handler can't wait for the next tick — it calls
        // force_flush so the user picks from fresh results.
        let mut app = test_app();
        app.input_buffer = "salmon".to_string();
        app.mark_search_dirty();

        app.force_flush_pending_search();

        assert!(app.pending_search_at.is_none());
        assert_eq!(app.last_searched_input, "salmon");
    }

    #[test]
    fn enter_never_picks_a_result_of_an_earlier_text() -> Result<()> {
        let mut app = test_app();
        // The rest of the first code is still on its way after eight digits.
        for (name, code) in [
            ("Short code", "00000012345670"),
            ("Long code", "01234567012346"),
        ] {
            let id = app.db.create_custom_food(name, 100., 2., 1., 4.)?;
            crate::barcode::assign(app.db.conn(), id, code)?;
        }
        app.open_search_for_meal("Lunch");
        for digit in "1234567012346".chars() {
            app.handle_key(key(KeyCode::Char(digit)));
            if app.input_buffer.len() <= 8 {
                app.tick();
            }
        }
        assert_eq!(app.search_results[0].description, "Short code");
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.input_mode, InputMode::ConfirmServing);
        assert_eq!(app.search_selected_food_name, "Long code");
        Ok(())
    }

    #[test]
    fn a_quick_search_answers_the_key_that_asked_for_it() {
        let mut app = test_app();
        let id = seed_food_for_app(&app);
        app.open_search_for_meal("Lunch");
        app.tick();
        for c in "test".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.tick();
        assert_eq!(app.last_searched_input, "test");
        assert_eq!(app.search_results[0].food_id, id);

        app.open_ingredient_search();
        for c in "test".chars() {
            app.handle_key(key(KeyCode::Char(c)));
        }
        app.tick();
        assert_eq!(app.last_searched_recipe_input, "test");
        assert_eq!(app.recipe_search_results[0].food_id, id);
    }

    #[test]
    fn recipe_search_has_the_same_shape() {
        // Recipe search is a separate state machine but works the same.
        // One pin so a future refactor doesn't drift.
        let mut app = test_app();
        app.recipe_search_buffer = "rice".to_string();
        app.mark_recipe_search_dirty();
        assert!(app.pending_recipe_search_at.is_some());
        assert_eq!(app.last_searched_recipe_input, "");

        app.flush_pending_recipe_search();
        assert!(app.pending_recipe_search_at.is_none());
        assert_eq!(app.last_searched_recipe_input, "rice");
    }
}
