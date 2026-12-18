use nutriterm::{app, config, db, food, import, import_csv, nutrition, search, ui};

use std::io;
use std::path::PathBuf;

use anyhow::{anyhow, bail, Context, Result};
use chrono::NaiveDate;
use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::Shell;
use crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use crate::config::Config;
use crate::db::Database;

#[derive(Parser)]
#[command(
    name = "nutriterm",
    about = "A terminal-based TUI calorie and nutrition tracker",
    version
)]
struct Cli {
    /// Path to config file
    #[arg(short, long, global = true)]
    config: Option<PathBuf>,

    /// Open the TUI with this preset for one session
    #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(
        nutriterm::theme::PRESET_NAMES.iter().copied()
    ))]
    theme: Option<String>,

    /// Emit machine-readable JSON instead of human-readable text on
    /// every command that supports it. Designed for programmatic /
    /// AI-agent use.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    // ── Food logging ─────────────────────────────────────────────────
    /// Quick-add a food from the command line
    Log {
        /// Food name to search for (ignored when --id is set)
        #[arg(default_value = "")]
        food: String,
        /// Exact food id (bypasses name search; preferred for scripts).
        /// Use `--id=-1` form for negative (custom-food) ids.
        #[arg(long, allow_hyphen_values = true)]
        id: Option<i64>,
        /// Meal name, including custom meals. Use the exact spelling if ambiguous.
        #[arg(long, default_value = "snacks")]
        meal: String,
        /// Serving quantity multiplier
        #[arg(long, default_value = "1.0", value_parser = positive_number)]
        qty: f64,
        /// Gram weight override. When omitted, uses the food's default
        /// portion × qty.
        #[arg(long, value_parser = positive_number)]
        grams: Option<f64>,
        /// Date (YYYY-MM-DD). Defaults to today.
        #[arg(long)]
        date: Option<String>,
    },
    /// Preview search results for a food query without logging anything
    Search {
        /// Food name to search for
        food: String,
        /// Maximum results to show
        #[arg(long, default_value = "10")]
        limit: usize,
    },
    /// List today's (or another day's) diary entries with IDs
    List {
        /// Date (YYYY-MM-DD). Defaults to today.
        #[arg(long)]
        date: Option<String>,
    },
    /// Delete a diary or activity entry by ID
    Delete {
        /// ID of the entry to delete (from `nutriterm list`)
        id: i64,
        /// Treat the ID as an activity entry instead of a diary entry
        #[arg(long)]
        activity: bool,
    },
    /// Edit a diary entry's serving quantity / gram weight
    Edit {
        /// ID of the entry to edit
        id: i64,
        /// New serving quantity multiplier
        #[arg(long, value_parser = positive_number)]
        qty: Option<f64>,
        /// New total gram weight. Overrides the portion and resets the count to one unless --qty is given.
        #[arg(long, value_parser = positive_number)]
        grams: Option<f64>,
    },
    /// Move a diary entry to a different meal
    Move {
        /// ID of the entry to move
        id: i64,
        /// Destination meal name
        #[arg(long)]
        meal: String,
    },
    /// Duplicate a diary entry within its meal and date
    Duplicate {
        /// ID of the entry to duplicate
        id: i64,
    },
    /// Move a diary entry up or down within its meal
    Reorder {
        /// ID of the entry to reorder
        id: i64,
        /// Move up (swap with previous entry in the meal)
        #[arg(long, conflicts_with = "down")]
        up: bool,
        /// Move down (swap with next entry in the meal)
        #[arg(long, conflicts_with = "up")]
        down: bool,
    },

    // ── Daily metrics ────────────────────────────────────────────────
    /// Log a weight measurement
    Weight {
        /// Weight in kilograms
        #[arg(value_parser = positive_number)]
        value: f64,
        /// Date (YYYY-MM-DD). Defaults to today.
        #[arg(long)]
        date: Option<String>,
        /// Optional note attached to the weight entry
        #[arg(long)]
        note: Option<String>,
    },
    /// Log a body-fat percentage
    #[command(name = "bodyfat")]
    BodyFat {
        /// Body fat percentage (0-100)
        #[arg(value_parser = finite_number)]
        value: f64,
        /// Date (YYYY-MM-DD). Defaults to today.
        #[arg(long)]
        date: Option<String>,
        /// Optional note attached to the body-fat entry
        #[arg(long)]
        note: Option<String>,
    },
    /// Add water intake (ml), or undo the last entry with --undo
    Water {
        /// Milliliters consumed (ignored when --undo is set)
        #[arg(default_value = "0")]
        amount_ml: i32,
        /// Date (YYYY-MM-DD). Defaults to today.
        #[arg(long)]
        date: Option<String>,
        /// Remove the most recent water entry on this date
        #[arg(long, conflicts_with = "amount_ml")]
        undo: bool,
    },
    /// Log sleep hours
    Sleep {
        /// Hours of sleep (e.g. 7.5)
        #[arg(value_parser = finite_number)]
        hours: f64,
        /// Date (YYYY-MM-DD). Defaults to today.
        #[arg(long)]
        date: Option<String>,
    },
    /// Save or update a daily note
    Note {
        /// Note body. Pass an empty string to clear.
        text: String,
        /// Date (YYYY-MM-DD). Defaults to today.
        #[arg(long)]
        date: Option<String>,
    },
    /// Add an activity / exercise entry
    Activity {
        /// Activity name (e.g. "Running")
        name: String,
        /// Calories burned
        #[arg(long)]
        kcal: i32,
        /// Date (YYYY-MM-DD). Defaults to today.
        #[arg(long)]
        date: Option<String>,
        /// Don't include this activity in the daily calorie budget
        #[arg(long)]
        excluded: bool,
    },

    // ── Reporting ────────────────────────────────────────────────────
    /// Print calorie and macro summary
    Summary {
        /// Show today's summary (default)
        #[arg(long)]
        today: bool,
        /// Show this week's summary
        #[arg(long)]
        week: bool,
        /// Show this month's summary
        #[arg(long)]
        month: bool,
        /// Summary for a specific date (YYYY-MM-DD). Overrides --today.
        #[arg(long)]
        date: Option<String>,
    },
    /// Save a complete SQLite snapshot in a new directory
    Backup { directory: PathBuf },
    /// Print the disclaimer
    Legal,
    /// Export diary data as CSV or JSON (last 31 days by default)
    Export {
        /// Export as CSV (default)
        #[arg(long)]
        csv: bool,
        /// Export as JSON
        #[arg(long)]
        json: bool,
        /// Start date (YYYY-MM-DD). Defaults to 30 days before today
        #[arg(long)]
        from: Option<String>,
        /// End date (YYYY-MM-DD). Defaults to today
        #[arg(long)]
        to: Option<String>,
    },

    // ── Food database management ─────────────────────────────────────
    /// Import food database from file or directory
    Import {
        /// Path to CSV directory or zip file
        path: PathBuf,
        /// Database source: sr-legacy, branded, fndds, off, dsld
        #[arg(long, short, default_value = "sr-legacy")]
        source: String,
    },
    /// Download a food database
    Download {
        /// Database to download: sr-legacy, branded, fndds, dsld, supplements
        source: String,
    },
    /// List imported food databases
    Sources,

    // ── Richer reporting ─────────────────────────────────────────────
    /// Full nutrient breakdown for a date (macros + all tracked nutrients)
    Nutrients {
        #[arg(long)]
        date: Option<String>,
    },
    /// Detail for a specific food by id (nutrients per 100g + portions)
    Food {
        /// Food id (from `nutriterm search --json`). Can be negative
        /// for custom foods — pass `-- -1` to disambiguate.
        #[arg(allow_hyphen_values = true)]
        id: i64,
    },
    /// Time-series trend for a metric
    Trends {
        /// One of: calories, protein, carbs, fat, water, weight, sleep
        metric: String,
        /// Number of days back to include
        #[arg(long, default_value = "30")]
        days: u32,
    },

    // ── Activity editing ─────────────────────────────────────────────
    /// Edit an existing activity entry
    ActivityEdit {
        /// Activity id (from `nutriterm list`)
        id: i64,
        /// New name
        #[arg(long)]
        name: Option<String>,
        /// New kcal
        #[arg(long)]
        kcal: Option<i32>,
        /// Include in the calorie budget
        #[arg(long, conflicts_with = "exclude")]
        include: bool,
        /// Exclude from the calorie budget
        #[arg(long, conflicts_with = "include")]
        exclude: bool,
    },

    // ── Day actions / meals / custom foods ───────────────────────────
    /// Day-level operations (clone previous, copy between days, clear)
    Day {
        #[command(subcommand)]
        action: DayAction,
    },
    /// Day templates (save a day, apply it to another, set a default)
    Template {
        #[command(subcommand)]
        action: TemplateAction,
    },
    /// Manage the daily meal structure (custom names, order)
    Meals {
        #[command(subcommand)]
        action: MealsAction,
    },
    /// Create a custom food with manual macros
    CustomFood {
        #[command(subcommand)]
        action: CustomFoodAction,
    },
    /// Create a recipe (composite food built from ingredients)
    Recipe {
        #[command(subcommand)]
        action: RecipeAction,
    },
    /// Show the active data directory and food counts
    Info,
    /// Dump the canonical schema (nutrient ids, meals, activity
    /// levels, nutrition modes) — primarily for AI agents and
    /// scripts that need to discover valid values without hard-
    /// coding them. Always JSON; the `--json` flag is implied.
    Schema,
    /// Print a shell-completion script for the given shell.
    /// Add to your shell's rc to get tab-completion for every
    /// nutriterm subcommand and flag.
    Completions {
        /// Shell to generate for: bash, zsh, fish, powershell, elvish
        #[arg(value_enum)]
        shell: Shell,
    },

    // ── Profile / settings / nutrient targets ───────────────────────
    /// Show or update the user profile (age, sex, macros, etc.)
    Profile {
        #[command(subcommand)]
        action: ProfileAction,
    },
    /// Show or edit app settings (key/value)
    Settings {
        #[command(subcommand)]
        action: SettingsAction,
    },
    /// Show or edit custom nutrient targets (RDA / UL overrides)
    Targets {
        #[command(subcommand)]
        action: TargetsAction,
    },

    // ── Bulk import (Cronometer / MFP) ───────────────────────────────
    /// Import a Cronometer, MyFitnessPal or Lose It! CSV export from a directory
    #[command(name = "import-data")]
    ImportData {
        /// Directory containing the source CSVs. Source (Cronometer
        /// or MFP) is detected from filenames; pass --source to
        /// override.
        path: PathBuf,
        /// Force a specific source (cronometer | mfp | loseit).
        /// Defaults to auto-detect.
        #[arg(long)]
        source: Option<String>,
        /// Skip existing rows (default), replace prior imports for supplied
        /// categories and dates only, or append. Back up before replacing.
        #[arg(long, default_value = "skip")]
        mode: String,
        /// Preview counts and compare earlier imports without saving any rows
        #[arg(long)]
        dry_run: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let json = cli.json;
    match dispatch(cli) {
        Ok(()) => Ok(()),
        Err(e) if json => {
            // In JSON mode, errors must be parseable too. Emit on
            // stderr (where errors traditionally go) so a `--json`
            // pipeline through `jq` on stdout still works for the
            // success path, while a script can pull the error frame
            // off stderr without needing to special-case text.
            let payload = serde_json::json!({
                "schema_version": SCHEMA_VERSION,
                "ok": false,
                "error": format!("{:#}", e),
            });
            // serde_json::to_string_pretty can only fail for non-UTF-8
            // strings (impossible here) — but if it ever did, fall back
            // to text so the user still sees something.
            match serde_json::to_string_pretty(&payload) {
                Ok(s) => eprintln!("{}", s),
                Err(_) => eprintln!("{:#}", e),
            }
            std::process::exit(1);
        }
        Err(e) => Err(e),
    }
}

fn dispatch(cli: Cli) -> Result<()> {
    let mut config = config::load_config(cli.config.clone())?;
    if let Some(theme) = cli.theme {
        if cli.command.is_some() {
            bail!("--theme is only available when opening the TUI");
        }
        config.theme.preset = Some(theme);
    }

    match cli.command {
        None => run_tui(config),

        // Food logging
        Some(Command::Log {
            food,
            id,
            meal,
            qty,
            grams,
            date,
        }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            if id.is_some_and(|id| id > 0) || (id.is_none() && !food.is_empty()) {
                import::ensure_bundled(db.conn(), cli.json)?;
            }
            cmd_log(&db, &food, id, &meal, qty, grams, date.as_deref(), cli.json)?;
            Ok(())
        }
        Some(Command::Search { food, limit }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            import::ensure_bundled(db.conn(), cli.json)?;
            cmd_search(&db, &food, limit, cli.json)
        }
        Some(Command::List { date }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_list(&db, date.as_deref(), cli.json)
        }
        Some(Command::Delete { id, activity }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_delete(&db, id, activity, cli.json)?;
            Ok(())
        }
        Some(Command::Edit { id, qty, grams }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_edit(&db, id, qty, grams, cli.json)?;
            Ok(())
        }
        Some(Command::Move { id, meal }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_move(&db, id, &meal, cli.json)?;
            Ok(())
        }
        Some(Command::Duplicate { id }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_duplicate(&db, id, cli.json)?;
            Ok(())
        }
        Some(Command::Reorder { id, up, down }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            let direction = if up {
                ReorderDir::Up
            } else if down {
                ReorderDir::Down
            } else {
                return Err(anyhow!("Pass --up or --down."));
            };
            cmd_reorder(&db, id, direction, cli.json)?;
            Ok(())
        }

        // Daily metrics
        Some(Command::Weight { value, date, note }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_weight(&db, value, date.as_deref(), note.as_deref(), cli.json)?;
            Ok(())
        }
        Some(Command::BodyFat { value, date, note }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_body_fat(&db, value, date.as_deref(), note.as_deref(), cli.json)?;
            Ok(())
        }
        Some(Command::Water {
            amount_ml,
            date,
            undo,
        }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_water(&db, amount_ml, date.as_deref(), undo, cli.json)?;
            Ok(())
        }
        Some(Command::Sleep { hours, date }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_sleep(&db, hours, date.as_deref(), cli.json)?;
            Ok(())
        }
        Some(Command::Note { text, date }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_note(&db, &text, date.as_deref(), cli.json)?;
            Ok(())
        }
        Some(Command::Activity {
            name,
            kcal,
            date,
            excluded,
        }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_activity(&db, &name, kcal, date.as_deref(), !excluded, cli.json)?;
            Ok(())
        }

        // Reporting
        Some(Command::Summary {
            today,
            week,
            month,
            date,
        }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_summary(&db, today, week, month, date.as_deref(), cli.json)
        }
        Some(Command::Backup { directory }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            let path = db.backup(&directory)?;
            if cli.json {
                print_json(serde_json::json!({"ok": true, "path": path}))?;
            } else {
                println!("Saved diary to {}", path.display());
            }
            Ok(())
        }
        Some(Command::Legal) => {
            let text = nutriterm::legal::LEGAL_PANEL_LINES.join("\n");
            if cli.json {
                print_json(serde_json::json!({"disclaimer": text}))
            } else {
                println!("{text}");
                Ok(())
            }
        }
        Some(Command::Export {
            csv,
            json: local_json,
            from,
            to,
        }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            // Global --json wins if specified
            cmd_export(
                &db,
                csv,
                local_json || cli.json,
                from.as_deref(),
                to.as_deref(),
            )
        }

        // Food DB management
        Some(Command::Import { path, source }) => cmd_import(&config, &path, &source, cli.json),
        Some(Command::Download { source }) => cmd_download(&config, &source, cli.json),
        Some(Command::Sources) => cmd_sources(&config, cli.json),

        // Richer reporting
        Some(Command::Nutrients { date }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_nutrients(&db, date.as_deref(), cli.json)
        }
        Some(Command::Food { id }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            if id > 0 {
                import::ensure_bundled(db.conn(), cli.json)?;
            }
            cmd_food(&db, id, cli.json)
        }
        Some(Command::Trends { metric, days }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_trends(&db, &metric, days, cli.json)
        }

        // Activity editing
        Some(Command::ActivityEdit {
            id,
            name,
            kcal,
            include,
            exclude,
        }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            let included_override = if include {
                Some(true)
            } else if exclude {
                Some(false)
            } else {
                None
            };
            cmd_activity_edit(&db, id, name.as_deref(), kcal, included_override, cli.json)?;
            Ok(())
        }

        // Day / meals / custom-food
        Some(Command::Template { action }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_template(&db, action, cli.json)?;
            Ok(())
        }
        Some(Command::Day { action }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_day(&db, action, cli.json)?;
            Ok(())
        }
        Some(Command::Meals { action }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_meals(&db, action, cli.json)
        }
        Some(Command::CustomFood { action }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_custom_food(&db, action, cli.json)?;
            Ok(())
        }
        Some(Command::Recipe { action }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_recipe(&db, action, cli.json)?;
            Ok(())
        }
        Some(Command::Info) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_info(&config, &db, cli.json, config::config_path(cli.config))
        }
        Some(Command::Schema) => cmd_schema(),
        Some(Command::Completions { shell }) => {
            let mut cmd = Cli::command();
            let bin_name = match std::env::args_os().next().map(PathBuf::from) {
                Some(path) if path.file_stem().is_some_and(|name| name == "nutriterm-tui") => {
                    "nutriterm-tui"
                }
                _ => "nutriterm",
            };
            clap_complete::generate(shell, &mut cmd, bin_name, &mut io::stdout());
            Ok(())
        }

        // Profile / settings / targets
        Some(Command::Profile { action }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_profile(&db, action, cli.json)
        }
        Some(Command::Settings { action }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_settings(&db, action, cli.json)
        }
        Some(Command::Targets { action }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            cmd_targets(&db, action, cli.json)
        }

        Some(Command::ImportData {
            path,
            source,
            mode,
            dry_run,
        }) => {
            let mut db = Database::open(config.data_dir.as_ref())?;
            cmd_import_user_data(&mut db, &path, source.as_deref(), &mode, dry_run, cli.json)?;
            Ok(())
        }
    }
}

#[derive(Copy, Clone)]
enum ReorderDir {
    Up,
    Down,
}

#[derive(Subcommand)]
enum DayAction {
    /// Clone the previous day into an empty date (defaults to today)
    ClonePrevious {
        /// Target date for the cloned entries
        #[arg(long)]
        date: Option<String>,
        /// Replace the target's food entries, activities and meal slots
        #[arg(long)]
        replace: bool,
    },
    /// Copy an entire day's entries into today
    CopyToToday {
        /// Source date to copy from
        from: String,
    },
    /// Copy a source day into an explicit target day
    Copy {
        /// Source date
        from: String,
        /// Target date
        to: String,
    },
    /// Soft-delete every diary entry for a date
    Clear {
        /// Date to clear (defaults to today)
        #[arg(long)]
        date: Option<String>,
    },
}

/// Day templates — a saved day shape that can be stamped onto any date.
#[derive(Subcommand, Debug)]
enum TemplateAction {
    /// Save a day's entries as a reusable template
    Save {
        /// Name for the template
        name: String,
        /// Day to capture (defaults to today)
        #[arg(long)]
        date: Option<String>,
    },
    /// List saved templates
    List,
    /// Apply a template to a date
    Apply {
        /// Template id (see `template list`)
        id: i64,
        /// Target date (defaults to today)
        #[arg(long)]
        date: Option<String>,
        /// Clear the day's existing entries first instead of appending
        #[arg(long)]
        replace: bool,
    },
    /// Delete a template
    Delete {
        /// Template id
        id: i64,
    },
    /// Set (or clear) the template applied automatically to new days
    Default {
        /// Template id; omit with --clear to unset
        id: Option<i64>,
        /// Unset the current default
        #[arg(long)]
        clear: bool,
    },
}

#[derive(Subcommand)]
enum MealsAction {
    /// List meals configured for a date
    List {
        #[arg(long)]
        date: Option<String>,
    },
    /// Add a custom meal name for a date
    Add {
        /// Meal name to add
        name: String,
        #[arg(long)]
        date: Option<String>,
    },
    /// Rename a meal on a specific date
    Rename {
        /// Existing meal name
        old: String,
        /// New meal name
        new: String,
        #[arg(long)]
        date: Option<String>,
    },
    /// Remove a meal (only if it's empty — entries block removal)
    Remove {
        /// Meal name to remove
        name: String,
        #[arg(long)]
        date: Option<String>,
    },
    /// Reorder the day's meals. Pass the full desired order as a
    /// comma-separated list: "Breakfast,Lunch,Snacks,Dinner".
    Reorder {
        /// Comma-separated meal names in the desired order
        order: String,
        #[arg(long)]
        date: Option<String>,
    },
}

#[derive(Subcommand)]
enum CustomFoodAction {
    /// Create a new custom food with macros per 100g
    Create {
        /// Food name
        name: String,
        /// Calories per 100g
        #[arg(long, value_parser = non_negative_number)]
        kcal: f64,
        /// Protein per 100g (grams)
        #[arg(long, value_parser = non_negative_number)]
        protein: f64,
        /// Carbs per 100g (grams)
        #[arg(long, value_parser = non_negative_number)]
        carbs: f64,
        /// Fat per 100g (grams)
        #[arg(long, value_parser = non_negative_number)]
        fat: f64,
        /// Fiber per 100g (grams)
        #[arg(long, value_parser = non_negative_number)]
        fiber: Option<f64>,
        /// Sugar per 100g (grams)
        #[arg(long, value_parser = non_negative_number)]
        sugar: Option<f64>,
        /// Sodium per 100g (mg)
        #[arg(long, value_parser = non_negative_number)]
        sodium: Option<f64>,
        /// Serving name (e.g. "slice", "cup"). Defaults to "100g".
        #[arg(long = "serving-name")]
        serving_name: Option<String>,
        /// Gram weight of one serving. Defaults to 100g.
        #[arg(long = "serving-grams", value_parser = positive_number)]
        serving_grams: Option<f64>,
    },
    /// Remove a custom food from search while keeping past diary entries
    Delete {
        /// Custom food id (negative integer — see `nutriterm search` with --json)
        #[arg(allow_hyphen_values = true)]
        id: i64,
    },
}

#[derive(Subcommand)]
enum RecipeAction {
    /// Retire a saved recipe from search while keeping its diary history
    Delete {
        #[arg(allow_hyphen_values = true)]
        id: i64,
    },
    /// Create a recipe from ingredient food ids + gram weights.
    /// Pass --ingredient multiple times.
    Create {
        /// Recipe name
        name: String,
        /// Number of servings this recipe yields
        #[arg(long, default_value = "1", value_parser = positive_number)]
        servings: f64,
        /// Ingredient in the form "FOOD_ID:GRAMS" (e.g. "1234:150"
        /// or "-1:30" for custom foods). Repeat for each ingredient.
        #[arg(long = "ingredient", required = true, allow_hyphen_values = true)]
        ingredients: Vec<String>,
    },
}

#[derive(Subcommand)]
enum ProfileAction {
    /// Print the current profile
    Show,
    /// Update one or more profile fields. Pass only the flags you
    /// want to change.
    Set {
        #[arg(long)]
        age: Option<u32>,
        /// "male" or "female"
        #[arg(long)]
        sex: Option<String>,
        #[arg(long = "height-cm", value_parser = finite_number)]
        height_cm: Option<f64>,
        /// sedentary | light | moderate | active | very_active | custom
        #[arg(long)]
        activity: Option<String>,
        /// Weight-change goal in kg/week. Negative = loss, positive = gain.
        #[arg(long = "weight-goal", value_parser = finite_number, allow_negative_numbers = true)]
        weight_goal_kg_per_week: Option<f64>,
        /// Set the base daily calorie budget and switch activity to custom.
        #[arg(long = "calorie-target")]
        calorie_target: Option<i32>,
        /// Nutrition mode: macros | targets | recommended
        #[arg(long = "nutrition-mode")]
        nutrition_mode: Option<String>,
        /// Protein %
        #[arg(long = "protein-pct")]
        protein_pct: Option<i32>,
        /// Carbs %
        #[arg(long = "carbs-pct")]
        carbs_pct: Option<i32>,
        /// Fat %
        #[arg(long = "fat-pct")]
        fat_pct: Option<i32>,
        /// Extra daily activity calories (can be negative).
        #[arg(long = "additional-activity-kcal", value_parser = finite_number, allow_negative_numbers = true)]
        additional_activity_kcal: Option<f64>,
        /// Enable TEF contribution to the calorie budget
        #[arg(long = "tef", conflicts_with = "no_tef")]
        tef: bool,
        /// Disable TEF contribution
        #[arg(long = "no-tef", conflicts_with = "tef")]
        no_tef: bool,
    },
}

#[derive(Subcommand)]
enum SettingsAction {
    /// List all key/value pairs
    List,
    /// Print the value for a single key
    Get { key: String },
    /// Set (or update) a key
    Set { key: String, value: String },
    /// Delete a key
    Delete { key: String },
}

#[derive(Subcommand)]
enum TargetsAction {
    /// List all custom nutrient targets
    Show,
    /// Set a custom RDA / UL for a nutrient id (see nutrition.rs for ids)
    Set {
        /// USDA nutrient id (e.g. 1003 = protein), or -2 for water in ml
        #[arg(allow_negative_numbers = true)]
        nutrient_id: i64,
        /// RDA override (in the nutrient's native unit, e.g. g for macros)
        #[arg(long, value_parser = non_negative_number)]
        rda: Option<f64>,
        /// Upper-limit override
        #[arg(long, value_parser = non_negative_number)]
        ul: Option<f64>,
    },
    /// Reset one or all custom targets back to defaults
    Reset {
        /// Nutrient id to reset. Omit with --all for a full reset.
        #[arg(allow_negative_numbers = true)]
        nutrient_id: Option<i64>,
        /// Reset every custom target
        #[arg(long)]
        all: bool,
    },
}

// ─────────────────────────────────────────────────────────────────────
// Number arguments
// ─────────────────────────────────────────────────────────────────────

fn finite_number(s: &str) -> std::result::Result<f64, String> {
    let v: f64 = s
        .trim()
        .parse()
        .map_err(|_| format!("'{s}' isn't a number"))?;
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("'{s}' isn't a finite number"))
    }
}

/// A finite number above zero: an amount, a weight.
fn positive_number(s: &str) -> std::result::Result<f64, String> {
    let v = finite_number(s)?;
    if v > 0.0 {
        Ok(v)
    } else {
        Err("must be a positive number".to_string())
    }
}

/// A finite number that can't be negative: a nutrient amount.
fn non_negative_number(s: &str) -> std::result::Result<f64, String> {
    let v = finite_number(s)?;
    if v >= 0.0 {
        Ok(v)
    } else {
        Err("can't be negative".to_string())
    }
}

// ─────────────────────────────────────────────────────────────────────
// TUI launch
// ─────────────────────────────────────────────────────────────────────

fn run_tui(config: Config) -> Result<()> {
    let db = Database::open(config.data_dir.as_ref())?;

    if let Err(e) = import::ensure_bundled(db.conn(), false) {
        eprintln!("Could not initialize the built-in foods: {e:#}");
        eprintln!("Press Enter to continue without food data, or Ctrl+C to quit.");
        let _ = io::stdin().read_line(&mut String::new());
    }
    let mut app = app::App::new(config, db);
    // Leave the terminal as it was found however the TUI ends. A panic
    // on this thread: the hook, set before raw mode so no step is left
    // out. An error out of any step below: the guard. SIGTERM or SIGHUP:
    // they quit the loop as `q` does.
    let ui_thread = std::thread::current().id();
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        if std::thread::current().id() == ui_thread {
            restore_terminal();
        }
        original_hook(panic_info);
    }));
    #[cfg(unix)]
    for signal in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGHUP] {
        let _ = signal_hook::flag::register(signal, app.quit_signal.clone());
    }

    enable_raw_mode()?;
    let restore = TerminalGuard;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.hide_cursor()?;

    let result = app::run(&mut terminal, &mut app);

    while let Ok(true) = crossterm::event::poll(std::time::Duration::ZERO) {
        if crossterm::event::read().is_err() {
            break;
        }
    }

    // Before the exit below, which skips destructors.
    drop(restore);

    match result {
        Ok(()) => std::process::exit(0),
        Err(e) => {
            // A disconnected terminal can also close stderr.
            use std::io::Write;
            let _ = writeln!(io::stderr(), "{e}");
            std::process::exit(1);
        }
    }
}

/// Put the terminal back: cooked mode, the main screen, no mouse
/// capture, a visible cursor. Each step is best effort, and running it
/// twice is harmless.
fn restore_terminal() {
    let _ = disable_raw_mode();
    let _ = execute!(
        io::stdout(),
        LeaveAlternateScreen,
        DisableMouseCapture,
        crossterm::cursor::Show
    );
}

/// Restores the terminal when dropped, so a `?` out of the TUI's setup
/// or teardown can't leave it in raw mode on the alternate screen.
struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

// ─────────────────────────────────────────────────────────────────────
// Helpers
// ─────────────────────────────────────────────────────────────────────

/// Version of the JSON output schema. Bumped when the shape of
/// `--json` output changes in a backwards-incompatible way. Stamped
/// into every JSON response (including errors) so AI agents and
/// scripts can pin against it.
pub const SCHEMA_VERSION: u32 = 1;

/// Round to 1 decimal place. Use for kcal, grams, mL, percentages —
/// values where 1 decimal matches what the TUI renders and trims the
/// floating-point trailing-9s noise (`160.79999999999998` → `160.8`).
fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Round to 2 decimal places. Use for nutrient amounts (mg/mcg/g
/// micros) where 1 decimal would lose meaningful precision.
fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Pretty-print a JSON value as a CLI response, stamping
/// `schema_version` into the top-level object so AI agents and
/// scripts can pin against it. For non-object payloads (rare;
/// usually arrays) the value is wrapped in `{"schema_version": ...,
/// "data": ...}` — but most call sites should pass an object that
/// names the payload (`results`, `entries`, etc.).
fn print_json(mut value: serde_json::Value) -> Result<()> {
    if let serde_json::Value::Object(ref mut map) = value {
        map.insert("schema_version".into(), serde_json::json!(SCHEMA_VERSION));
    } else {
        value = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "data": value,
        });
    }
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

/// Parse a YYYY-MM-DD date string, falling back to today when None.
fn parse_date_or_today(date: Option<&str>) -> Result<NaiveDate> {
    match date {
        None => Ok(chrono::Local::now().date_naive()),
        Some(s) => NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .with_context(|| format!("invalid date '{}'; expected YYYY-MM-DD", s)),
    }
}

/// Match the day's spelling, including custom headings. Keep accepting
/// free-form meal names, which the diary lists after its configured slots.
fn canonical_meal_name(db: &Database, date: NaiveDate, meal: &str) -> Result<String> {
    let trimmed = meal.trim();
    let name = if trimmed.is_empty() {
        "Snacks"
    } else {
        trimmed
    };
    let meals = db.get_daily_meals(date)?;
    if meals.iter().any(|m| m == name) {
        return Ok(name.to_owned());
    }
    let folded = name.to_lowercase();
    let mut matches = meals.into_iter().filter(|m| m.to_lowercase() == folded);
    let first = matches.next();
    if matches.next().is_some() {
        return Err(anyhow!("Ambiguous meal '{name}'. Use the exact spelling."));
    }
    Ok(first.unwrap_or_else(|| name.to_owned()))
}

fn missing_food_hint(db: &Database) -> &'static str {
    if db.has_source("fndds") {
        "Run `nutriterm sources` for other databases."
    } else {
        "For more foods, run `nutriterm download fndds` (USDA, about 3 MB)."
    }
}

#[allow(clippy::too_many_arguments, reason = "one argument per `log` CLI flag")]
fn cmd_log(
    db: &Database,
    food: &str,
    id: Option<i64>,
    meal: &str,
    qty: f64,
    grams: Option<f64>,
    date: Option<&str>,
    json: bool,
) -> Result<()> {
    let date = parse_date_or_today(date)?;
    let meal_name = canonical_meal_name(db, date, meal)?;

    // Resolve the food: explicit id beats name search.
    let (food_id, description) = if let Some(fid) = id {
        let food = db
            .get_food(fid)?
            .ok_or_else(|| anyhow!("Food id {} not found.", fid))?;
        (fid, food.description)
    } else {
        if food.is_empty() {
            return Err(anyhow!(
                "Pass a food name or --id. Example: nutriterm log \"banana\""
            ));
        }
        let candidates = db.search_foods(food, 50);
        let search_engine = search::FoodSearch::from_db(db);
        let results = search_engine.rank(food, candidates, 50);
        let result = results
            .first()
            .ok_or_else(|| anyhow!("No food found matching '{food}'. {}", missing_food_hint(db)))?;
        if !search::complete_match(food, result) {
            bail!("Only a partial match for '{food}'. Use `nutriterm search` and log with --id.");
        }
        if let Some(other) = search::other_preparation(food, &results) {
            bail!(
                "Both raw and cooked foods match '{food}'. Specify the preparation or log with --id.\n#{} {}\n#{} {}",
                result.food_id,
                result.description,
                other.food_id,
                other.description
            );
        }
        if !search::names_food(food, &result.description) {
            bail!(
                "Cannot confidently match '{food}' to #{} {}. Check `nutriterm search` and log with --id.",
                result.food_id, result.description
            );
        }
        (result.food_id, result.description.clone())
    };

    let default = db.search_details(&[food_id])?.remove(0);
    let gram_weight = grams.unwrap_or(default.default_portion_g.unwrap_or(100.0) * qty);
    if !gram_weight.is_finite() || gram_weight <= 0.0 {
        bail!("Invalid serving weight");
    }
    let serving_desc = grams
        .is_none()
        .then_some(default.default_portion_label)
        .flatten();

    let entry_id = db.add_diary_entry(
        date,
        &meal_name,
        food_id,
        qty,
        serving_desc.as_deref(),
        gram_weight,
    )?;

    let macros = db.search_macros(food_id)?;
    let scale = gram_weight / 100.0;

    if json {
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true,
            "id": entry_id,
            "food_id": food_id,
            "food_name": description,
            "date": date.to_string(),
            "meal": meal_name,
            "serving_qty": r2(qty),
            "gram_weight": r1(gram_weight),
            "calories": macros.kcal.map(|v| r1(v * scale)),
            "protein": macros.protein.map(|v| r2(v * scale)),
            "carbs": macros.carbs.map(|v| r2(v * scale)),
            "fat": macros.fat.map(|v| r2(v * scale)),
        });
        print_json(out)?;
    } else {
        println!(
            "Logged: {} ({}g) → {} on {}",
            description,
            nutrition::format_grams(gram_weight),
            meal_name,
            date
        );
        println!(
            "  {} kcal  {}g P  {}g C  {}g F",
            food::display_value(macros.kcal.map(|v| v * scale), 0),
            food::display_value(macros.protein.map(|v| v * scale), 1),
            food::display_value(macros.carbs.map(|v| v * scale), 1),
            food::display_value(macros.fat.map(|v| v * scale), 1),
        );
    }
    Ok(())
}

fn cmd_search(db: &Database, food: &str, limit: usize, json: bool) -> Result<()> {
    let candidates = db.search_foods(food, limit.max(50));
    let search_engine = search::FoodSearch::from_db(db);
    let results = search_engine.rank(food, candidates, limit);
    let ids: Vec<_> = results.iter().map(|r| r.food_id).collect();
    let details = db.search_details(&ids)?;

    if json {
        let rows: Vec<serde_json::Value> = results
            .iter()
            .zip(details)
            .map(|(r, details)| {
                serde_json::json!({
                    "food_id": r.food_id,
                    "description": r.description,
                    "brand": r.brand,
                    "source": details.source,
                    "calories_per_100g": details.calories_per_100g.map(r1),
                    "default_portion_g": details.default_portion_g.map(r1),
                    "default_portion_label": details.default_portion_label,
                })
            })
            .collect();
        print_json(serde_json::json!({
            "query": food,
            "results": rows,
        }))?;
        return Ok(());
    }

    if results.is_empty() {
        println!(
            "No foods found matching '{food}'. {}",
            missing_food_hint(db)
        );
        return Ok(());
    }

    println!(
        "Top {} result{} for \"{}\":",
        results.len(),
        if results.len() == 1 { "" } else { "s" },
        food
    );
    for (r, detail) in results.iter().zip(details) {
        let brand = r
            .brand
            .as_deref()
            .map(|b| format!(" [{}]", b))
            .unwrap_or_default();
        let grams = detail.default_portion_g.unwrap_or(100.0);
        let weight = format!("{grams}g");
        let label = match detail.default_portion_label {
            Some(label) if !label.is_empty() && label != weight => format!("{label}, {weight}"),
            _ => weight,
        };
        println!(
            "  #{:<10} {}{}  (default {label})",
            r.food_id, r.description, brand
        );
    }
    println!();
    println!("Choose a food and weight with: nutriterm log --id <number> --grams <weight>");
    Ok(())
}

fn cmd_list(db: &Database, date: Option<&str>, json: bool) -> Result<()> {
    let date = parse_date_or_today(date)?;

    let entries = db.get_diary_entries(date)?;
    let activities = db.daily_activities(date);

    if json {
        let entry_rows: Vec<serde_json::Value> = entries
            .iter()
            .map(|e| {
                serde_json::json!({
                    "id": e.id,
                    "meal": e.meal,
                    "food_id": e.food_id,
                    "food_name": e.food_name,
                    "serving_qty": r2(e.serving_qty),
                    "serving_unit": e.serving_unit,
                    "gram_weight": r1(e.gram_weight),
                    "calories": e.calories.map(r1),
                    "protein": e.protein.map(r2),
                    "carbs": e.carbs.map(r2),
                    "fat": e.fat.map(r2),
                    "sort_order": e.sort_order,
                })
            })
            .collect();
        let activity_rows: Vec<serde_json::Value> = activities
            .iter()
            .map(|a| {
                serde_json::json!({
                    "id": a.id,
                    "name": a.name,
                    "kcal": a.kcal,
                    "included": a.included,
                    "sort_order": a.sort_order,
                })
            })
            .collect();
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "date": date.to_string(),
            "entries": entry_rows,
            "activities": activity_rows,
        });
        print_json(out)?;
        return Ok(());
    }

    if entries.is_empty() && activities.is_empty() {
        println!("No entries for {}.", date);
        return Ok(());
    }

    println!("Diary for {}:", date);
    if !entries.is_empty() {
        println!();
        println!(
            "  {:<8} {:<11} {:<40} {:>6} {:>6}",
            "ID", "MEAL", "FOOD", "GRAMS", "KCAL"
        );
        println!("  {}", "-".repeat(75));
        for e in &entries {
            let name = ui::truncate_str(&e.food_name, 39);
            println!(
                "  {:<8} {:<11} {:<40} {:>6.0} {:>6}",
                e.id,
                e.meal,
                name,
                e.gram_weight,
                food::display_value(e.calories, 0)
            );
        }
    }
    if !activities.is_empty() {
        println!();
        println!("  Activities:");
        println!(
            "  {:<8} {:<30} {:>6} {:<8}",
            "ID", "NAME", "KCAL", "INCLUDED"
        );
        println!("  {}", "-".repeat(60));
        for a in &activities {
            println!(
                "  {:<8} {:<30} {:>6} {:<8}",
                a.id,
                a.name,
                a.kcal,
                if a.included { "yes" } else { "no" }
            );
        }
        println!();
        println!("Use `nutriterm delete --activity <id>` to remove an activity.");
    }
    Ok(())
}

fn cmd_delete(db: &Database, id: i64, activity: bool, json: bool) -> Result<()> {
    if activity {
        db.delete_activity(id)?;
    } else {
        db.delete_diary_entry(id)?;
    }
    if json {
        print_json(serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true, "id": id, "kind": if activity { "activity" } else { "diary_entry" },
        }))?;
    } else if activity {
        println!("Deleted activity #{}.", id);
    } else {
        println!("Deleted entry #{}.", id);
    }
    Ok(())
}

fn cmd_edit(
    db: &Database,
    id: i64,
    qty: Option<f64>,
    grams: Option<f64>,
    json: bool,
) -> Result<()> {
    if qty.is_none() && grams.is_none() {
        return Err(anyhow!("Nothing to change. Pass --qty and/or --grams."));
    }

    let entry = db.diary_entry(id)?;

    // Explicit grams are the total weight, even when a count is given.
    // Otherwise scale the actual saved serving, including custom portions.
    let new_qty = qty.unwrap_or(1.0);
    let new_grams = grams.unwrap_or_else(|| entry.gram_weight / entry.serving_qty * new_qty);
    let unit = entry
        .serving_unit
        .as_deref()
        .map(food::portion_name)
        .filter(|label| {
            grams.is_none()
                && label
                    .strip_suffix('g')
                    .is_none_or(|n| n.trim().parse::<f64>().is_err())
        });
    db.set_serving(id, new_qty, new_grams, unit)?;
    if json {
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true,
            "id": id,
            "serving_qty": r2(new_qty),
            "gram_weight": r1(new_grams),
            "previous": {
                "serving_qty": r2(entry.serving_qty),
                "gram_weight": r1(entry.gram_weight),
            }
        });
        print_json(out)?;
    } else {
        println!(
            "Updated entry #{}: {} × {:.1}g (was {} × {:.1}g)",
            id, new_qty, new_grams, entry.serving_qty, entry.gram_weight
        );
    }
    Ok(())
}

fn cmd_move(db: &Database, id: i64, new_meal: &str, json: bool) -> Result<()> {
    let entry = db.diary_entry(id)?;
    let meal = canonical_meal_name(db, entry.date, new_meal)?;
    let old_meal = entry.meal.clone();

    db.move_diary_entry(id, &meal)?;
    if json {
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true,
            "id": id,
            "meal": meal,
            "previous_meal": old_meal,
        });
        print_json(out)?;
    } else {
        println!("Moved entry #{} from {} to {}.", id, old_meal, meal);
    }
    Ok(())
}

fn cmd_duplicate(db: &Database, id: i64, json: bool) -> Result<()> {
    let entry = db.diary_entry(id)?;

    let new_id = db.add_diary_entry(
        entry.date,
        &entry.meal,
        entry.food_id,
        entry.serving_qty,
        entry.serving_unit.as_deref(),
        entry.gram_weight,
    )?;

    if json {
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true,
            "id": new_id,
            "duplicated_from": id,
            "date": entry.date.to_string(),
            "meal": entry.meal,
        });
        print_json(out)?;
    } else {
        println!(
            "Duplicated entry #{} → #{} ({} on {}).",
            id, new_id, entry.meal, entry.date
        );
    }
    Ok(())
}

fn cmd_reorder(db: &Database, id: i64, dir: ReorderDir, json: bool) -> Result<()> {
    // Find the entry + its same-meal siblings on the same date so we
    // can pick a neighbor to swap sort_order with.
    let entry = db.diary_entry(id)?;

    let mut siblings: Vec<_> = db
        .get_diary_entries(entry.date)?
        .into_iter()
        .filter(|e| e.meal == entry.meal)
        .collect();
    siblings.sort_by_key(|e| e.sort_order);

    let idx = siblings
        .iter()
        .position(|e| e.id == id)
        .ok_or_else(|| anyhow!("Internal: entry not in sibling list"))?;

    let swap_idx = match dir {
        ReorderDir::Up => {
            if idx == 0 {
                return Err(anyhow!("Entry #{} is already first in {}.", id, entry.meal));
            }
            idx - 1
        }
        ReorderDir::Down => {
            if idx + 1 >= siblings.len() {
                return Err(anyhow!("Entry #{} is already last in {}.", id, entry.meal));
            }
            idx + 1
        }
    };
    let neighbor = &siblings[swap_idx];
    db.swap_diary_sort_order(entry.id, neighbor.id)?;

    if json {
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true,
            "id": id,
            "direction": match dir { ReorderDir::Up => "up", ReorderDir::Down => "down" },
            "swapped_with": neighbor.id,
        });
        print_json(out)?;
    } else {
        let dir_str = match dir {
            ReorderDir::Up => "up",
            ReorderDir::Down => "down",
        };
        println!(
            "Moved entry #{} {} (swapped with #{}).",
            id, dir_str, neighbor.id
        );
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────
// Metric handlers
// ─────────────────────────────────────────────────────────────────────

fn cmd_weight(
    db: &Database,
    value: f64,
    date: Option<&str>,
    note: Option<&str>,
    json: bool,
) -> Result<()> {
    if value <= 0.0 {
        return Err(anyhow!("Weight must be a positive number of kilograms."));
    }
    let date = parse_date_or_today(date)?;
    db.log_weight(date, value, note)?;
    if json {
        print_json(serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true, "date": date.to_string(), "weight_kg": r2(value), "note": note,
        }))?;
    } else {
        println!("Logged weight: {:.1} kg on {}", value, date);
    }
    Ok(())
}

fn cmd_body_fat(
    db: &Database,
    value: f64,
    date: Option<&str>,
    note: Option<&str>,
    json: bool,
) -> Result<()> {
    if !(value > 0.0 && value <= 100.0) {
        return Err(anyhow!("Body fat must be a percentage between 0 and 100."));
    }
    let date = parse_date_or_today(date)?;
    db.log_body_fat(date, value, note)?;
    if json {
        print_json(serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true, "date": date.to_string(), "body_fat_pct": r2(value), "note": note,
        }))?;
    } else {
        println!("Logged body fat: {:.1}% on {}", value, date);
    }
    Ok(())
}

fn cmd_water(
    db: &Database,
    amount_ml: i32,
    date: Option<&str>,
    undo: bool,
    json: bool,
) -> Result<()> {
    let date = parse_date_or_today(date)?;

    if undo {
        let removed = db
            .undo_last_water(date)?
            .ok_or_else(|| anyhow!("No water entry to undo on {}.", date))?;
        let total = db.daily_water(date);
        if json {
            print_json(serde_json::json!({
                "schema_version": SCHEMA_VERSION,
                "ok": true, "undone_ml": removed, "total_ml": total, "date": date.to_string(),
            }))?;
        } else {
            println!(
                "Removed {}ml water from {}. Total now: {}ml.",
                removed, date, total
            );
        }
        return Ok(());
    }

    if amount_ml <= 0 {
        return Err(anyhow!(
            "Water amount must be positive (ml). Pass --undo to reverse the last entry."
        ));
    }
    db.log_water(date, amount_ml)?;
    let total = db.daily_water(date);
    if json {
        print_json(serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true, "added_ml": amount_ml, "total_ml": total, "date": date.to_string(),
        }))?;
    } else {
        println!(
            "Added {}ml water on {}. Total today: {}ml.",
            amount_ml, date, total
        );
    }
    Ok(())
}

fn cmd_sleep(db: &Database, hours: f64, date: Option<&str>, json: bool) -> Result<()> {
    if !(0.0..=24.0).contains(&hours) {
        return Err(anyhow!("Sleep hours must be between 0 and 24."));
    }
    let date = parse_date_or_today(date)?;
    db.log_sleep(date, hours)?;
    if json {
        print_json(serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true, "date": date.to_string(), "hours": r2(hours),
        }))?;
    } else {
        println!("Logged sleep: {:.1}h on {}", hours, date);
    }
    Ok(())
}

fn cmd_note(db: &Database, text: &str, date: Option<&str>, json: bool) -> Result<()> {
    let date = parse_date_or_today(date)?;
    db.save_note(date, text)?;
    let cleared = text.trim().is_empty();
    if json {
        print_json(serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true, "date": date.to_string(), "note": text, "cleared": cleared,
        }))?;
    } else if cleared {
        println!("Cleared note for {}.", date);
    } else {
        println!("Saved note for {}.", date);
    }
    Ok(())
}

fn cmd_activity(
    db: &Database,
    name: &str,
    kcal: i32,
    date: Option<&str>,
    included: bool,
    json: bool,
) -> Result<()> {
    if kcal < 0 {
        return Err(anyhow!("Activity kcal cannot be negative."));
    }
    let date = parse_date_or_today(date)?;
    let id = db.add_activity(date, name, kcal, included)?;
    if json {
        print_json(serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true, "id": id, "date": date.to_string(),
            "name": name, "kcal": kcal, "included": included,
        }))?;
    } else {
        println!(
            "Logged activity #{}: {} ({} kcal, {}) on {}",
            id,
            name,
            kcal,
            if included { "included" } else { "excluded" },
            date,
        );
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────
// Reporting handlers
// ─────────────────────────────────────────────────────────────────────

fn cmd_summary(
    db: &Database,
    _today: bool,
    week: bool,
    month: bool,
    date: Option<&str>,
    json: bool,
) -> Result<()> {
    if week || month {
        let days = if week { 7 } else { 30 };
        let data = db.nutrient_days(nutrition::ENERGY_KCAL, days)?;
        let complete = data.iter().filter(|(_, amount)| amount.is_some()).count();
        let total: Option<f64> = data.iter().map(|(_, amount)| *amount).sum();
        let avg = total
            .filter(|_| !data.is_empty())
            .map(|v| v / data.len() as f64);
        if json {
            print_json(serde_json::json!({
                "schema_version": SCHEMA_VERSION,
                "range": if week { "week" } else { "month" },
                "days": days,
                "days_logged": data.len(),
                "days_complete": complete,
                "avg_calories": avg.map(r1),
                "total_calories": total.map(r1),
                "daily": data.iter().map(|(d, c)| serde_json::json!({
                    "date": d.to_string(),
                    "calories": c.map(r1),
                })).collect::<Vec<_>>(),
            }))?;
        } else {
            let period = if week { "Weekly" } else { "Monthly" };
            println!("{period} Summary (last {days} days):");
            println!("  Days logged: {}", data.len());
            match avg {
                Some(value) => println!("  Avg calories: {value:.0} kcal"),
                None if data.is_empty() => println!("  No food entries."),
                None => println!(
                    "  Avg calories: ? ({complete}/{} days complete)",
                    data.len()
                ),
            }
            if week {
                for (date, calories) in data {
                    let amount = calories.map_or_else(|| "?".to_string(), |v| format!("{v:.0}"));
                    println!("    {date}  {amount} kcal");
                }
            }
        }
        return Ok(());
    }

    let date = parse_date_or_today(date)?;
    let report = db.nutrient_report(date)?;
    let total = |id| {
        if report.entries == 0 {
            Some(0.0)
        } else {
            report.amount(id)
        }
    };
    let water = db.daily_water(date);
    let sleep = db.get_sleep(date);
    let weight = db.get_weight(date);
    let entries = db.get_diary_entries(date)?;
    let activities = db.daily_activities(date);
    let note = db.get_note(date);

    if json {
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "date": date.to_string(),
            "food_entries": report.entries,
            "reported_entries": {
                "calories": report.reported(nutrition::ENERGY_KCAL),
                "protein": report.reported(nutrition::PROTEIN),
                "carbs": report.reported(nutrition::CARBOHYDRATE),
                "fat": report.reported(nutrition::TOTAL_FAT),
                "fiber": report.reported(nutrition::FIBER),
            },
            "totals": {
                "calories": total(nutrition::ENERGY_KCAL).map(r1),
                "protein": total(nutrition::PROTEIN).map(r2),
                "carbs": total(nutrition::CARBOHYDRATE).map(r2),
                "fat": total(nutrition::TOTAL_FAT).map(r2),
                "fiber": total(nutrition::FIBER).map(r2),
            },
            "water_ml": water,
            "sleep_hours": sleep.map(r2),
            "weight_kg": weight.map(r2),
            "note": note,
            "entries": entries.iter().map(|e| serde_json::json!({
                "id": e.id,
                "meal": e.meal,
                "food_id": e.food_id,
                "food_name": e.food_name,
                "gram_weight": r1(e.gram_weight),
                "calories": e.calories.map(r1),
                "protein": e.protein.map(r2),
                "carbs": e.carbs.map(r2),
                "fat": e.fat.map(r2),
            })).collect::<Vec<_>>(),
            "activities": activities.iter().map(|a| serde_json::json!({
                "id": a.id,
                "name": a.name,
                "kcal": a.kcal,
                "included": a.included,
            })).collect::<Vec<_>>(),
        });
        print_json(out)?;
        return Ok(());
    }

    println!("Summary for {}:", date);
    for (label, id, unit, precision) in [
        ("Calories:", nutrition::ENERGY_KCAL, " kcal", 0),
        ("Protein:", nutrition::PROTEIN, "g", 1),
        ("Carbs:", nutrition::CARBOHYDRATE, "g", 1),
        ("Fat:", nutrition::TOTAL_FAT, "g", 1),
        ("Fiber:", nutrition::FIBER, "g", 1),
    ] {
        let count = report.reported(id);
        let coverage = if count < report.entries {
            format!(" ({count}/{} entries)", report.entries)
        } else {
            String::new()
        };
        let value = food::display_value(total(id), precision);
        println!("  {label:<11}{value}{unit}{coverage}");
    }

    if water > 0 {
        println!("  Water:     {}ml", water);
    }
    if let Some(s) = sleep {
        println!("  Sleep:     {:.1}h", s);
    }
    if let Some(w) = weight {
        println!("  Weight:    {:.1}kg", w);
    }

    if !entries.is_empty() {
        println!("\n  Entries:");
        for e in &entries {
            println!(
                "    [{}] {} ({}g) — {} kcal",
                e.meal,
                e.food_name,
                nutrition::format_grams(e.gram_weight),
                food::display_value(e.calories, 0)
            );
        }
    }

    if !activities.is_empty() {
        println!("\n  Activities:");
        for a in &activities {
            let marker = if a.included { "" } else { " (excluded)" };
            println!("    {} — {} kcal{}", a.name, a.kcal, marker);
        }
    }

    if let Some(n) = note {
        println!("\n  Note: {}", n);
    }

    Ok(())
}

fn cmd_export(
    db: &Database,
    _csv: bool,
    json: bool,
    from: Option<&str>,
    to: Option<&str>,
) -> Result<()> {
    let today = chrono::Local::now().date_naive();
    let from_date = match from {
        None => today - chrono::Duration::days(30),
        Some(s) => NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .with_context(|| format!("invalid --from date '{}'", s))?,
    };
    let to_date = match to {
        None => today,
        Some(s) => NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .with_context(|| format!("invalid --to date '{}'", s))?,
    };

    if from_date > to_date {
        return Err(anyhow!(
            "--from ({}) is after --to ({})",
            from_date,
            to_date
        ));
    }

    let mut all_entries: Vec<(chrono::NaiveDate, crate::food::DiaryEntry)> = Vec::new();
    let mut date = from_date;
    while date <= to_date {
        let entries = db.get_diary_entries(date)?;
        for e in entries {
            all_entries.push((date, e));
        }
        date = match date.succ_opt() {
            Some(d) => d,
            None => break,
        };
    }

    if json {
        let rows: Vec<serde_json::Value> = all_entries
            .iter()
            .map(|(d, e)| {
                serde_json::json!({
                    "date": d.to_string(),
                    "id": e.id,
                    "meal": e.meal,
                    "food_id": e.food_id,
                    "food": e.food_name,
                    "grams": r1(e.gram_weight),
                    "calories": e.calories.map(r1),
                    "protein": e.protein.map(r2),
                    "carbs": e.carbs.map(r2),
                    "fat": e.fat.map(r2),
                })
            })
            .collect();
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "from": from_date.to_string(),
            "to": to_date.to_string(),
            "entries": rows,
        });
        print_json(out)?;
    } else {
        let mut writer = csv::Writer::from_writer(io::stdout().lock());
        writer.write_record("date,meal,food,grams,calories,protein,carbs,fat".split(','))?;
        for (d, e) in &all_entries {
            writer.write_record([
                &d.to_string(),
                &e.meal,
                &e.food_name,
                &e.gram_weight.to_string(),
                &food::csv_value(e.calories, 1),
                &food::csv_value(e.protein, 1),
                &food::csv_value(e.carbs, 1),
                &food::csv_value(e.fat, 1),
            ])?;
        }
        writer.flush()?;
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────
// Food DB management
// ─────────────────────────────────────────────────────────────────────

fn report_dsld(report: import::dsld::ImportReport, json: bool) -> Result<()> {
    if json {
        return print_json(serde_json::json!({
            "source": "dsld",
            "imported": report.imported,
            "skipped_labels": report.skipped_labels,
            "skipped_nutrients": report.skipped_nutrients,
        }));
    }
    eprintln!(
        "Imported {} supplements. Skipped {} labels and {} nutrient rows with missing quantities, unsupported units or unavailable catalog entries.",
        report.imported, report.skipped_labels, report.skipped_nutrients
    );
    Ok(())
}

fn cmd_import(config: &Config, path: &std::path::Path, source: &str, json: bool) -> Result<()> {
    let db = Database::open(config.data_dir.as_ref())?;
    if matches!(source, "branded" | "fndds" | "off" | "dsld") && path.exists() {
        import::ensure_bundled(db.conn(), true)?;
    }
    match source {
        "sr-legacy" => {
            if db.has_source("sr_legacy") {
                eprintln!("SR Legacy is already installed.");
                return Ok(());
            }
            if path.extension().map(|e| e == "zip").unwrap_or(false) {
                let file = std::fs::File::open(path)?;
                import::sr_legacy::import_from_zip(db.conn(), file)?;
            } else {
                import::sr_legacy::import_from_dir(db.conn(), path)?;
            }
        }
        "branded" => {
            if path.extension().map(|e| e == "zip").unwrap_or(false) {
                let file = std::fs::File::open(path)?;
                import::branded::import_from_zip(db.conn(), file)?;
            } else {
                import::branded::import_from_dir(db.conn(), path)?;
            }
        }
        "fndds" => {
            if path.extension().map(|e| e == "zip").unwrap_or(false) {
                let file = std::fs::File::open(path)?;
                import::fndds::import_from_zip(db.conn(), file)?;
            } else {
                import::fndds::import_from_dir(db.conn(), path)?;
            }
        }
        "off" => import::off::import_from_file(db.conn(), path)?,
        "dsld" => report_dsld(import::dsld::import_from_cache(db.conn(), path)?, json)?,
        other => bail!(
            "Unknown source: {}. Available: sr-legacy, branded, fndds, off, dsld",
            other
        ),
    }
    Ok(())
}

fn cmd_download(config: &Config, source: &str, json: bool) -> Result<()> {
    let db = Database::open(config.data_dir.as_ref())?;
    if matches!(source, "branded" | "fndds" | "dsld" | "supplements") {
        import::ensure_bundled(db.conn(), true)?;
    }
    match source {
        "sr-legacy" => import::sr_legacy::download_and_import(db.conn())?,
        "branded" => import::branded::download_and_import(db.conn())?,
        "fndds" => import::fndds::download_and_import(db.conn())?,
        "off" => {
            eprintln!("Open Food Facts is too large for direct download (~9 GB).");
            eprintln!("Please download manually from:");
            eprintln!(
                "  https://static.openfoodfacts.org/data/en.openfoodfacts.org.products.csv.gz"
            );
            eprintln!("Then import with:");
            eprintln!("  nutriterm import --source off <path-to-csv>");
        }
        "dsld" => report_dsld(import::dsld::download_and_import(db.conn())?, json)?,
        "supplements" => import::supplements::import_builtin(db.conn())?,
        other => bail!(
            "Unknown source: {}. Available: sr-legacy, branded, fndds, supplements, off, dsld",
            other
        ),
    }
    Ok(())
}

fn cmd_sources(config: &Config, json: bool) -> Result<()> {
    let db = Database::open(config.data_dir.as_ref())?;
    import::ensure_bundled(db.conn(), json)?;
    let sources = db.list_sources()?;

    if json {
        let rows: Vec<serde_json::Value> = sources
            .iter()
            .map(|(code, name, count)| {
                serde_json::json!({
                    "code": code,
                    "name": name,
                    "count": count,
                })
            })
            .collect();
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "sources": rows,
        });
        print_json(out)?;
        return Ok(());
    }

    if sources.is_empty() {
        println!("No food databases imported yet.");
        println!("\nAvailable databases:");
    } else {
        println!("Imported food databases:");
        for (code, name, count) in &sources {
            println!("  {:<12} {:<30} {:>8} foods", code, name, count);
        }
        println!();
        println!("Additional databases:");
    }
    let imported: std::collections::HashSet<String> =
        sources.iter().map(|(c, _, _)| c.clone()).collect();
    let available = [
        (
            "sr-legacy",
            "USDA SR Legacy",
            "nutriterm download sr-legacy",
        ),
        (
            "branded",
            "USDA Branded Foods (~500K)",
            "nutriterm download branded",
        ),
        ("fndds", "USDA FNDDS (~5.5K)", "nutriterm download fndds"),
        (
            "off",
            "Open Food Facts (~4M)",
            "download CSV then: nutriterm import -s off <file>",
        ),
        (
            "supplements",
            "Built-in Supplements (~200)",
            "nutriterm download supplements",
        ),
        (
            "dsld",
            "NIH DSLD Supplements (~214K)",
            "nutriterm download dsld",
        ),
    ];
    for (code, name, cmd) in &available {
        let db_code = code.replace("-", "_");
        if !imported.contains(&db_code) {
            println!("  {:<12} {:<30} {}", code, name, cmd);
        }
    }
    Ok(())
}

/// Bulk-import a Cronometer or MyFitnessPal export. The directory
/// contains the source's CSV files (Cronometer's 7 or MFP's 3); the
/// source is auto-detected from filenames unless `source` overrides.
fn cmd_import_user_data(
    db: &mut Database,
    path: &PathBuf,
    source: Option<&str>,
    mode: &str,
    dry_run: bool,
    json: bool,
) -> Result<()> {
    use import_csv::{
        detect_source, parse_import, persist::run_import, persist::ImportMode, ImportSource,
    };

    let mut files = std::collections::HashMap::new();
    for entry in
        std::fs::read_dir(path).with_context(|| format!("read import dir {}", path.display()))?
    {
        let entry = entry?;
        let p = entry.path();
        if !p
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("csv"))
        {
            continue;
        }
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        files.insert(name, std::fs::read_to_string(&p)?);
    }
    if files.is_empty() {
        return Err(anyhow!("No .csv files in {}", path.display()));
    }

    let resolved_source = match source {
        Some("cronometer") => ImportSource::Cronometer,
        Some("mfp") => ImportSource::Mfp,
        Some("loseit") => ImportSource::Loseit,
        Some(other) => {
            return Err(anyhow!(
                "Unknown source '{}' (expected 'cronometer', 'mfp', or 'loseit')",
                other
            ))
        }
        None => {
            let names: Vec<String> = files.keys().cloned().collect();
            detect_source(&names).ok_or_else(|| {
                anyhow!(
                    "Could not detect a supported CSV export. Check filenames or specify --source cronometer, mfp or loseit."
                )
            })?
        }
    };

    let resolved_mode = match mode {
        "skip" => ImportMode::Skip,
        "replace" => ImportMode::Replace,
        "append" => ImportMode::Append,
        other => {
            return Err(anyhow!(
                "Unknown mode '{}' (expected 'skip', 'replace', or 'append')",
                other
            ))
        }
    };

    let parsed = parse_import(resolved_source, files);
    if parsed.files_processed.is_empty()
        && parsed.errors.is_empty()
        && parsed.files_skipped.iter().all(|s| s.is_expected())
    {
        bail!("No importable files. Include diary or measurement records in this directory.");
    }
    let result = run_import(db, resolved_source, resolved_mode, &parsed, dry_run)?;

    if json {
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "batch_id": (!dry_run).then_some(result.batch_id),
            "dry_run": dry_run,
            "counts": result.counts,
            "parsed": result.parsed,
            "replaced": result.replaced,
            "legacy_batches": result.legacy,
            "differing_skipped": result.differing_skipped,
            "unknown_headers": parsed.unknown_headers,
            "files_processed": parsed.files_processed,
            "files_skipped": parsed.files_skipped,
            "warnings": parsed.warnings,
        });
        print_json(out)?;
        return Ok(());
    }

    if dry_run {
        println!("Preview only. No rows saved.");
    } else {
        println!(
            "Imported from {} (batch {})",
            path.display(),
            result.batch_id
        );
    }
    let (p, w, r) = (&result.parsed, &result.counts, &result.replaced);
    println!(
        "{:<20} {:>8} {:>8} {:>8} {:>8}",
        "Category", "Parsed", "Written", "Skipped", "Replaced"
    );
    for (category, parsed, written, replaced) in [
        (
            "Custom foods",
            p.custom_foods,
            w.custom_foods,
            r.custom_foods,
        ),
        (
            "Diary entries",
            p.diary_entries,
            w.diary_entries,
            r.diary_entries,
        ),
        ("Daily meals", p.daily_meals, w.daily_meals, r.daily_meals),
        ("Weight entries", p.weight_log, w.weight_log, r.weight_log),
        (
            "Body fat entries",
            p.body_fat_log,
            w.body_fat_log,
            r.body_fat_log,
        ),
        (
            "Activities",
            p.activity_entries,
            w.activity_entries,
            r.activity_entries,
        ),
        ("Daily notes", p.daily_notes, w.daily_notes, r.daily_notes),
    ] {
        println!(
            "{category:<20} {parsed:>8} {written:>8} {:>8} {replaced:>8}",
            parsed.saturating_sub(written)
        );
    }
    for h in &parsed.unknown_headers {
        println!("  ! {} — ignored columns: {}", h.file, h.headers.join(", "));
    }
    for s in &parsed.files_skipped {
        println!("  ! {} — {}", s.file, s.reason);
    }
    if result.differing_skipped > 0 {
        println!("  ! {} previously imported entries differ. Skip mode keeps the saved values. Back up and preview --mode replace before changing them.", result.differing_skipped);
    }
    for b in &result.legacy {
        println!("  ! Earlier batch {} — {} matched foods, {} with differing grams or nutrients, {} invalid dates.",b.id,b.matching_entries,b.differing_entries,b.malformed_dates);
    }
    if !result.legacy.is_empty() {
        println!("Earlier imports may have missing nutrients or incorrect units. Back up your diary and compare against the original files in a separate data directory before repairing it.");
    }
    if !parsed.warnings.is_empty() {
        println!("\n{} warning(s):", parsed.warnings.len());
        for w in &parsed.warnings {
            println!("  ! {}:{} — {}", w.file, w.row, w.message);
        }
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────
// Richer reporting handlers
// ─────────────────────────────────────────────────────────────────────

fn cmd_nutrients(db: &Database, date: Option<&str>, json: bool) -> Result<()> {
    let date = parse_date_or_today(date)?;
    let report = db.nutrient_report(date)?;
    let totals = &report.totals;

    // Apply custom RDA overrides when computing percentages.
    let custom_targets: std::collections::HashMap<i64, (Option<f64>, Option<f64>)> = db
        .all_custom_targets()?
        .into_iter()
        .map(|(id, rda, ul)| (id, (rda, ul)))
        .collect();

    if json {
        let rows: Vec<serde_json::Value> = totals
            .iter()
            .map(|nv| {
                let (rda, ul) = custom_targets
                    .get(&nv.nutrient_id)
                    .copied()
                    .unwrap_or((None, None));
                serde_json::json!({
                    "nutrient_id": nv.nutrient_id,
                    "nutrient_name": nv.nutrient_name,
                    "alias": crate::nutrition::nutrient_alias(nv.nutrient_id),
                    "unit": nv.unit,
                    "amount": r2(nv.amount),
                    "reported_entries": report.reported(nv.nutrient_id),
                    "partial": report.reported(nv.nutrient_id) < report.entries,
                    "rda_override": rda.map(r2),
                    "ul_override": ul.map(r2),
                })
            })
            .collect();
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "date": date.to_string(),
            "food_entries": report.entries,
            "unreported_nutrient_ids": nutrition::ALL_TRACKED_NUTRIENTS.iter()
                .filter(|&&id| report.entries > 0 && report.reported(id) == 0)
                .collect::<Vec<_>>(),
            "nutrients": rows,
        });
        print_json(out)?;
        return Ok(());
    }

    println!("Nutrient totals for {}:", date);
    if report.entries == 0 {
        println!("  (no entries logged)");
        return Ok(());
    }
    println!("  Unlisted values are unknown. Coverage counts diary entries with data.");
    println!(
        "  {:<30} {:>10} {:<6} COVERAGE",
        "NUTRIENT", "AMOUNT", "UNIT"
    );
    for nv in totals {
        println!(
            "  {:<30} {:>10.2} {:<6} {}/{}",
            nv.nutrient_name,
            nv.amount,
            nv.unit,
            report.reported(nv.nutrient_id),
            report.entries
        );
    }
    Ok(())
}

fn cmd_food(db: &Database, id: i64, json: bool) -> Result<()> {
    let food = db
        .get_food(id)?
        .ok_or_else(|| anyhow!("Food id {} not found.", id))?;
    let nutrients = db.get_food_nutrients(id)?;
    let portions = db.get_food_portions(id)?;

    if json {
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "id": food.id,
            "description": food.description,
            "category": food.category,
            "is_custom": food.is_custom,
            "is_recipe": food.is_recipe,
            "nutrients_per_100g": nutrients.iter().map(|n| serde_json::json!({
                "nutrient_id": n.nutrient_id,
                "nutrient_name": n.nutrient_name,
                "alias": crate::nutrition::nutrient_alias(n.nutrient_id),
                "unit": n.unit,
                "amount": r2(n.amount),
            })).collect::<Vec<_>>(),
            "portions": portions.iter().map(|p| serde_json::json!({
                "description": p.description,
                "gram_weight": r1(p.gram_weight),
            })).collect::<Vec<_>>(),
        });
        print_json(out)?;
        return Ok(());
    }

    println!("Food #{}: {}", food.id, food.description);
    if let Some(c) = &food.category {
        println!("  Category: {}", c);
    }
    if food.is_custom {
        println!("  (custom food)");
    }
    if food.is_recipe {
        println!("  (recipe)");
    }
    if !portions.is_empty() {
        println!("\n  Portions:");
        for p in &portions {
            let desc = p.description.as_deref().unwrap_or("-");
            println!("    {:<20} {:.1}g", desc, p.gram_weight);
        }
    }
    println!("\n  Nutrients (per 100g):");
    for n in &nutrients {
        println!("    {:<30} {:>10.2} {}", n.nutrient_name, n.amount, n.unit);
    }
    Ok(())
}

fn cmd_trends(db: &Database, metric: &str, days: u32, json: bool) -> Result<()> {
    let metric = metric.to_lowercase();
    let series: Vec<(chrono::NaiveDate, Option<f64>)> = match metric.as_str() {
        "calories" => db.nutrient_days(nutrition::ENERGY_KCAL, days)?,
        "protein" => db.nutrient_days(nutrition::PROTEIN, days)?,
        "carbs" => db.nutrient_days(nutrition::CARBOHYDRATE, days)?,
        "fat" => db.nutrient_days(nutrition::TOTAL_FAT, days)?,
        "water" => db
            .daily_water_trend(days)?
            .into_iter()
            .map(|(d, v)| (d, Some(v as f64)))
            .collect(),
        "weight" => db
            .weight_entries(days)?
            .into_iter()
            .map(|(d, v)| (d, Some(v)))
            .collect(),
        "sleep" => db
            .sleep_entries(days)?
            .into_iter()
            .map(|(d, v)| (d, Some(v)))
            .collect(),
        other => {
            return Err(anyhow!(
                "unknown metric '{}'. Valid: calories, protein, carbs, fat, water, weight, sleep",
                other
            ));
        }
    };

    if json {
        // Calories want 1 decimal; nutrient grams + weight want 2.
        // Water is integer mL so rounding is a no-op but harmless.
        let round = |v: f64| -> f64 {
            match metric.as_str() {
                "calories" => r1(v),
                "water" => v,
                _ => r2(v),
            }
        };
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "metric": metric,
            "days": days,
            "points": series.iter().map(|(d, v)| serde_json::json!({
                "date": d,
                "value": v.map(round),
            })).collect::<Vec<_>>(),
        });
        print_json(out)?;
        return Ok(());
    }

    println!("Trend: {} (last {} days)", metric, days);
    if series.is_empty() {
        println!("  (no data)");
        return Ok(());
    }
    for (d, v) in &series {
        match v {
            Some(value) => println!("  {d}  {value:>10.2}"),
            None => println!("  {d}           ?"),
        }
    }
    Ok(())
}

fn cmd_activity_edit(
    db: &Database,
    id: i64,
    name: Option<&str>,
    kcal: Option<i32>,
    included_override: Option<bool>,
    json: bool,
) -> Result<()> {
    if name.is_none() && kcal.is_none() && included_override.is_none() {
        return Err(anyhow!(
            "Nothing to change. Pass --name, --kcal, --include, or --exclude."
        ));
    }

    let (old_name, old_kcal, old_included): (String, i32, bool) = db
        .conn()
        .query_row(
            "SELECT name, kcal, included FROM activity_entries WHERE id=?1 AND deleted_at IS NULL",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .with_context(|| format!("Activity id {id} not found."))?;
    let new_name = name.unwrap_or(&old_name).to_string();
    let new_kcal = kcal.unwrap_or(old_kcal);
    let new_included = included_override.unwrap_or(old_included);

    if new_kcal < 0 {
        return Err(anyhow!("--kcal cannot be negative."));
    }

    db.update_activity(id, &new_name, new_kcal, new_included)?;

    if json {
        print_json(serde_json::json!({
            "ok": true,
            "id": id,
            "name": new_name,
            "kcal": new_kcal,
            "included": new_included,
        }))?;
    } else {
        println!(
            "Updated activity #{}: \"{}\" · {} kcal · {}",
            id,
            new_name,
            new_kcal,
            if new_included { "included" } else { "excluded" }
        );
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────
// Day / meals / custom-food handlers
// ─────────────────────────────────────────────────────────────────────

fn cmd_template(db: &Database, action: TemplateAction, json: bool) -> Result<()> {
    match action {
        TemplateAction::Save { name, date } => {
            let day = parse_date_or_today(date.as_deref())?;
            let id = db.save_day_as_template(day, &name)?;
            let count = db
                .list_day_templates()?
                .into_iter()
                .find(|t| t.id == id)
                .map(|t| t.entry_count)
                .unwrap_or(0);
            if json {
                print_json(serde_json::json!({
                    "ok": true, "id": id, "name": name,
                    "from": day.to_string(), "entries": count,
                }))?;
            } else {
                println!(
                    "Saved template #{} '{}' from {} ({} entr{}).",
                    id,
                    name,
                    day,
                    count,
                    if count == 1 { "y" } else { "ies" }
                );
            }
            Ok(())
        }
        TemplateAction::List => {
            let templates = db.list_day_templates()?;
            if json {
                let rows: Vec<_> = templates
                    .iter()
                    .map(|t| {
                        serde_json::json!({
                            "id": t.id, "name": t.name,
                            "is_default": t.is_default, "entries": t.entry_count,
                        })
                    })
                    .collect();
                print_json(serde_json::json!({ "ok": true, "templates": rows }))?;
            } else if templates.is_empty() {
                println!("No templates yet. Save one with `nutriterm template save <name>`.");
            } else {
                for t in &templates {
                    println!(
                        "{:>3}  {:<24} {:>3} entr{}{}",
                        t.id,
                        t.name,
                        t.entry_count,
                        if t.entry_count == 1 { "y" } else { "ies" },
                        if t.is_default { "  (default)" } else { "" }
                    );
                }
            }
            Ok(())
        }
        TemplateAction::Apply { id, date, replace } => {
            let day = parse_date_or_today(date.as_deref())?;
            // Fail loudly on an unknown id rather than reporting a
            // cheerful "applied 0 entries" — a typo'd id is a mistake,
            // not an empty template.
            if !db.list_day_templates()?.iter().any(|t| t.id == id) {
                bail!("no template with id {} (see `nutriterm template list`)", id);
            }
            let count = db.apply_day_template(id, day, replace)?;
            if json {
                print_json(serde_json::json!({
                    "ok": true, "id": id, "date": day.to_string(),
                    "applied": count, "replaced": replace,
                }))?;
            } else {
                println!(
                    "Applied template #{} to {} ({} entr{}{}).",
                    id,
                    day,
                    count,
                    if count == 1 { "y" } else { "ies" },
                    if replace { ", day cleared first" } else { "" }
                );
            }
            Ok(())
        }
        TemplateAction::Delete { id } => {
            if !db.list_day_templates()?.iter().any(|t| t.id == id) {
                bail!("no template with id {} (see `nutriterm template list`)", id);
            }
            db.delete_day_template(id)?;
            if json {
                print_json(serde_json::json!({ "ok": true, "id": id }))?;
            } else {
                println!("Deleted template #{}.", id);
            }
            Ok(())
        }
        TemplateAction::Default { id, clear } => {
            let target = if clear {
                None
            } else {
                match id {
                    Some(i) => {
                        if !db.list_day_templates()?.iter().any(|t| t.id == i) {
                            bail!("no template with id {} (see `nutriterm template list`)", i);
                        }
                        Some(i)
                    }
                    None => bail!("pass a template id, or --clear to unset the default"),
                }
            };
            db.set_default_day_template(target)?;
            if json {
                print_json(serde_json::json!({ "ok": true, "default": target }))?;
            } else {
                match target {
                    Some(i) => println!("Template #{} now applies to new days.", i),
                    None => println!("Cleared the default template."),
                }
            }
            Ok(())
        }
    }
}

fn cmd_day(db: &Database, action: DayAction, json: bool) -> Result<()> {
    match action {
        DayAction::ClonePrevious { date, replace } => {
            let target = parse_date_or_today(date.as_deref())?;
            let source = target
                .pred_opt()
                .ok_or_else(|| anyhow!("No previous day"))?;
            let count = db.clone_day_report(source, target, replace).map_err(|e| {
                anyhow!("{e} Use --replace to overwrite the target or day copy to append.")
            })?;
            if json {
                print_json(serde_json::json!({
                    "ok": true, "from": source.to_string(), "to": target.to_string(), "copied": count.foods, "activities": count.activities,
                }))?;
            } else {
                println!(
                    "Cloned {} food entries and {} activities from {source} to {target}.",
                    count.foods, count.activities
                );
            }
            Ok(())
        }
        DayAction::CopyToToday { from } => {
            let source = NaiveDate::parse_from_str(&from, "%Y-%m-%d")
                .with_context(|| format!("invalid date '{}'", from))?;
            let target = chrono::Local::now().date_naive();
            // CopyToToday is the overlay variant — append source onto
            // today without erasing what's already there. Use clone_day
            // (destructive) via the `nutriterm day clone` subcommand
            // when you want a true mirror.
            let count = db.copy_day_report(source, target)?;
            if json {
                print_json(serde_json::json!({
                    "ok": true, "from": source.to_string(), "to": target.to_string(), "copied": count.foods, "activities": count.activities,
                }))?;
            } else {
                println!(
                    "Copied {} entr{} and {} activities from {} to today ({}).",
                    count.foods,
                    if count.foods == 1 { "y" } else { "ies" },
                    count.activities,
                    source,
                    target
                );
            }
            Ok(())
        }
        DayAction::Copy { from, to } => {
            let source = NaiveDate::parse_from_str(&from, "%Y-%m-%d")
                .with_context(|| format!("invalid source date '{}'", from))?;
            let target = NaiveDate::parse_from_str(&to, "%Y-%m-%d")
                .with_context(|| format!("invalid target date '{}'", to))?;
            // Overlay semantics — see CopyToToday for rationale.
            let count = db.copy_day_report(source, target)?;
            if json {
                print_json(serde_json::json!({
                    "ok": true, "from": source.to_string(), "to": target.to_string(), "copied": count.foods, "activities": count.activities,
                }))?;
            } else {
                println!(
                    "Copied {} entr{} and {} activities from {} to {}.",
                    count.foods,
                    if count.foods == 1 { "y" } else { "ies" },
                    count.activities,
                    source,
                    target
                );
            }
            Ok(())
        }
        DayAction::Clear { date } => {
            let date = parse_date_or_today(date.as_deref())?;
            let count = db.clear_day(date, None)?;
            if json {
                print_json(serde_json::json!({
                    "ok": true, "date": date.to_string(), "cleared_entries": count.foods,
                    "cleared_activities": count.activities,
                }))?;
            } else {
                println!(
                    "Cleared {} food entries and {} activities on {date}.",
                    count.foods, count.activities
                );
            }
            Ok(())
        }
    }
}

fn cmd_meals(db: &Database, action: MealsAction, json: bool) -> Result<()> {
    match action {
        MealsAction::List { date } => {
            let date = parse_date_or_today(date.as_deref())?;
            let meals = db.get_daily_meals(date)?;
            if json {
                let out = serde_json::json!({
                    "date": date.to_string(),
                    "meals": meals,
                });
                print_json(out)?;
                return Ok(());
            }
            if meals.is_empty() {
                println!("No meals configured for {} (using defaults).", date);
            } else {
                println!("Meals on {}:", date);
                for (i, m) in meals.iter().enumerate() {
                    println!("  {}. {}", i + 1, m);
                }
            }
            Ok(())
        }
        MealsAction::Add { name, date } => {
            let date = parse_date_or_today(date.as_deref())?;
            let added = db.add_daily_meal(date, &name)?;
            if json {
                print_json(serde_json::json!({
                    "ok": added, "date": date.to_string(), "name": name,
                }))?;
            } else if added {
                println!("Added meal \"{}\" on {}.", name, date);
            } else {
                println!("Meal \"{}\" already exists on {}.", name, date);
            }
            Ok(())
        }
        MealsAction::Rename { old, new, date } => {
            let date = parse_date_or_today(date.as_deref())?;
            let renamed = db.rename_daily_meal(date, &old, &new)?;
            if !renamed {
                return Err(anyhow!("Meal \"{}\" not found on {}.", old, date));
            }
            if json {
                print_json(serde_json::json!({
                    "ok": true, "date": date.to_string(), "from": old, "to": new,
                }))?;
            } else {
                println!("Renamed \"{}\" to \"{}\" on {}.", old, new, date);
            }
            Ok(())
        }
        MealsAction::Remove { name, date } => {
            let date = parse_date_or_today(date.as_deref())?;
            let removed = db.remove_daily_meal(date, &name)?;
            if !removed {
                return Err(anyhow!(
                    "Could not remove \"{}\" on {} — it may not exist or still has entries.",
                    name,
                    date
                ));
            }
            if json {
                print_json(serde_json::json!({
                    "ok": true, "date": date.to_string(), "removed": name,
                }))?;
            } else {
                println!("Removed meal \"{}\" from {}.", name, date);
            }
            Ok(())
        }
        MealsAction::Reorder { order, date } => {
            let date = parse_date_or_today(date.as_deref())?;
            let meals: Vec<String> = order
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if meals.is_empty() {
                return Err(anyhow!("Order list must be non-empty."));
            }
            let mut expected = db.get_daily_meals(date)?;
            let mut proposed = meals.clone();
            expected.sort();
            proposed.sort();
            if expected != proposed {
                bail!("Include each of the day's meals exactly once. See `nutriterm meals list`.");
            }
            db.set_daily_meal_order(date, &meals)?;
            if json {
                print_json(serde_json::json!({
                    "ok": true, "date": date.to_string(), "order": meals,
                }))?;
            } else {
                println!("Reordered meals on {}: {}", date, meals.join(", "));
            }
            Ok(())
        }
    }
}

fn cmd_recipe(db: &Database, action: RecipeAction, json: bool) -> Result<()> {
    match action {
        RecipeAction::Delete { id } => {
            if !db.delete_recipe(id)? {
                bail!("No recipe with id {id}.");
            }
            if json {
                print_json(serde_json::json!({"ok":true, "id":id, "deleted":true}))?;
            } else {
                println!("Retired recipe #{id}. Existing entries were kept.");
            }
            Ok(())
        }
        RecipeAction::Create {
            name,
            servings,
            ingredients,
        } => {
            if ingredients.is_empty() {
                return Err(anyhow!(
                    "At least one --ingredient FOOD_ID:GRAMS is required."
                ));
            }
            if servings <= 0.0 {
                return Err(anyhow!("--servings must be positive."));
            }
            let mut parsed: Vec<(i64, f64)> = Vec::with_capacity(ingredients.len());
            for raw in &ingredients {
                let (id_str, grams_str) = raw
                    .split_once(':')
                    .ok_or_else(|| anyhow!("Bad --ingredient '{}': expected FOOD_ID:GRAMS", raw))?;
                let food_id: i64 = id_str
                    .trim()
                    .parse()
                    .with_context(|| format!("invalid food id in '{}'", raw))?;
                let grams: f64 = grams_str
                    .trim()
                    .parse()
                    .with_context(|| format!("invalid gram weight in '{}'", raw))?;
                if !(grams.is_finite() && grams > 0.0) {
                    return Err(anyhow!("--ingredient '{}': grams must be positive", raw));
                }
                if food_id > 0 {
                    import::ensure_bundled(db.conn(), json)?;
                }
                // Verify the food exists so users get a fast error
                // rather than a later FK violation.
                if db.get_food(food_id)?.is_none() {
                    return Err(anyhow!(
                        "--ingredient '{}': food id {} does not exist",
                        raw,
                        food_id
                    ));
                }
                parsed.push((food_id, grams));
            }

            let id = db.create_recipe(&name, &parsed, servings)?;
            if json {
                print_json(serde_json::json!({
                    "ok": true,
                    "id": id,
                    "name": name,
                    "servings": servings,
                    "ingredients": parsed.iter().map(|(fid, g)| serde_json::json!({
                        "food_id": fid,
                        "gram_weight": g,
                    })).collect::<Vec<_>>(),
                }))?;
            } else {
                println!(
                    "Created recipe #{}: {} — {} ingredient{}, {} serving{}.",
                    id,
                    name,
                    parsed.len(),
                    if parsed.len() == 1 { "" } else { "s" },
                    servings,
                    if (servings - 1.0).abs() < f64::EPSILON {
                        ""
                    } else {
                        "s"
                    },
                );
            }
            Ok(())
        }
    }
}

/// Dump the canonical schema for AI agents and scripts. Lists every
/// nutrient the app knows about (id, USDA name, alias, unit), plus
/// the canonical meal names, activity-level keys, and nutrition-mode
/// keys. Always emitted as JSON regardless of the `--json` flag —
/// the command exists specifically for machine consumption.
fn cmd_schema() -> Result<()> {
    let nutrients: Vec<serde_json::Value> = nutrition::ALL_TRACKED_NUTRIENTS
        .iter()
        .map(|&id| {
            serde_json::json!({
                "nutrient_id": id,
                "name": nutrition::nutrient_name(id),
                "alias": nutrition::nutrient_alias(id),
                "unit": nutrition::nutrient_unit(id),
            })
        })
        .collect();

    let activity_levels: Vec<serde_json::Value> = nutrition::ACTIVITY_LEVELS
        .iter()
        .map(|(key, label, desc, mult)| {
            serde_json::json!({
                "key": key,
                "label": label,
                "description": desc,
                "multiplier": mult,
            })
        })
        .collect();

    print_json(serde_json::json!({
        "nutrients": nutrients,
        "meals": food::DEFAULT_MEALS,
        "activity_levels": activity_levels,
        "nutrition_modes": app::NUTRITION_MODES,
        "trend_metrics": ["calories", "protein", "carbs", "fat", "water", "weight"],
    }))?;
    Ok(())
}

fn cmd_info(config: &Config, db: &Database, json: bool, config_path: PathBuf) -> Result<()> {
    let version = env!("CARGO_PKG_VERSION");
    // Resolved path is more useful than "(system default)" — agents
    // and scripts that set NUTRITERM_DATA_DIR want to see where it
    // actually landed, and humans want to know the real on-disk
    // location, not a placeholder.
    let data_dir = Database::resolve_data_dir(config.data_dir.as_ref())
        .display()
        .to_string();
    let food_count = db.food_count();
    let sources = db.list_sources().unwrap_or_default();

    if json {
        let out = serde_json::json!({
            "version": version,
            "data_dir": data_dir,
            "config_path": config_path.display().to_string(),
            "food_count": food_count,
            "sources": sources.iter().map(|(code, name, count)| serde_json::json!({
                "code": code,
                "name": name,
                "count": count,
            })).collect::<Vec<_>>(),
        });
        print_json(out)?;
        return Ok(());
    }

    println!("nutriterm {}", version);
    println!("  config file:       {}", config_path.display());
    println!("  data dir:          {}", data_dir);
    println!("  foods indexed:     {}", food_count);
    println!("  sources imported:  {}", sources.len());
    for (code, name, count) in &sources {
        println!("    {:<12} {:<30} {:>8} foods", code, name, count);
    }
    Ok(())
}

fn cmd_custom_food(db: &Database, action: CustomFoodAction, json: bool) -> Result<()> {
    match action {
        CustomFoodAction::Create {
            name,
            kcal,
            protein,
            carbs,
            fat,
            fiber,
            sugar,
            sodium,
            serving_name,
            serving_grams,
        } => {
            let serving_name = serving_name
                .filter(|name| !name.trim().is_empty())
                .or_else(|| serving_grams.map(|grams| format!("{grams}g")));
            let serving = serving_name
                .as_deref()
                .map(|name| (name, serving_grams.unwrap_or(100.0)));
            let nutrients = [
                Some(kcal),
                Some(protein),
                Some(carbs),
                Some(fat),
                fiber,
                sugar,
                sodium,
            ];
            let id = db.insert_custom_food(&name, nutrients, serving)?;

            if json {
                print_json(serde_json::json!({
                    "ok": true, "id": id, "name": name,
                    "kcal": kcal, "protein": protein, "carbs": carbs, "fat": fat,
                }))?;
            } else {
                println!(
                    "Created custom food #{}: {} ({:.0} kcal, {:.1}/{:.1}/{:.1} g P/C/F per 100g)",
                    id, name, kcal, protein, carbs, fat
                );
            }
            Ok(())
        }
        CustomFoodAction::Delete { id } => {
            let deleted = db.delete_custom_food(id)?;
            if !deleted {
                return Err(anyhow!("No custom food with id {}.", id));
            }
            if json {
                print_json(serde_json::json!({
                    "ok": true, "id": id, "deleted": true,
                }))?;
            } else {
                println!("Deleted custom food #{}.", id);
            }
            Ok(())
        }
    }
}

// ─────────────────────────────────────────────────────────────────────
// Profile / settings / targets handlers
// ─────────────────────────────────────────────────────────────────────

fn profile_to_json(p: &db::UserProfile) -> serde_json::Value {
    serde_json::json!({
        "age": p.age,
        "sex": p.sex,
        "height_cm": p.height_cm,
        "weight_kg": p.weight_kg,
        "activity_level": p.activity_level,
        "calorie_target": p.calorie_target,
        "macros": {
            "protein_pct": p.protein_pct,
            "carbs_pct": p.carbs_pct,
            "fat_pct": p.fat_pct,
        },
        "nutrition_mode": p.nutrition_mode,
        "additional_activity_kcal": p.additional_activity_kcal,
        "weight_goal_kg_per_week": p.weight_goal_kg_per_week,
        "tef_enabled": p.tef_enabled,
    })
}

fn cmd_profile(db: &Database, action: ProfileAction, json: bool) -> Result<()> {
    match action {
        ProfileAction::Show => {
            let p = db.get_profile()?;
            if json {
                print_json(profile_to_json(&p))?;
                return Ok(());
            }
            println!("User profile:");
            println!(
                "  Age:                    {}",
                p.age.map(|v| v.to_string()).unwrap_or_else(|| "—".into())
            );
            println!(
                "  Sex:                    {}",
                p.sex.as_deref().unwrap_or("—")
            );
            println!(
                "  Height:                 {}",
                p.height_cm
                    .map(|v| format!("{:.1}cm", v))
                    .unwrap_or_else(|| "—".into())
            );
            println!(
                "  Activity level:         {}",
                p.activity_level.as_deref().unwrap_or("—")
            );
            println!(
                "  Weight goal:            {}",
                p.weight_goal_kg_per_week
                    .map(|v| format!("{:+.2} kg/week", v))
                    .unwrap_or_else(|| "—".into())
            );
            println!(
                "  Calorie target:         {}",
                p.calorie_target
                    .map(|v| format!("{} kcal", v))
                    .unwrap_or_else(|| "TDEE-based".into())
            );
            println!(
                "  Macros (P/C/F):         {}% / {}% / {}%",
                p.protein_pct, p.carbs_pct, p.fat_pct
            );
            println!("  Nutrition mode:         {}", p.nutrition_mode);
            println!(
                "  Additional activity:    {}",
                p.additional_activity_kcal
                    .map(|v| format!("{:+.0} kcal", v))
                    .unwrap_or_else(|| "—".into())
            );
            println!(
                "  TEF enabled:            {}",
                if p.tef_enabled { "yes" } else { "no" }
            );
            Ok(())
        }
        ProfileAction::Set {
            age,
            sex,
            height_cm,
            activity,
            weight_goal_kg_per_week,
            calorie_target,
            nutrition_mode,
            protein_pct,
            carbs_pct,
            fat_pct,
            additional_activity_kcal,
            tef,
            no_tef,
        } => {
            let mut p = db.get_profile()?;

            if let Some(v) = age {
                p.age = Some(v);
            }
            if let Some(v) = sex {
                let lower = v.to_lowercase();
                if !matches!(lower.as_str(), "male" | "female") {
                    return Err(anyhow!("--sex must be 'male' or 'female'"));
                }
                p.sex = Some(lower);
            }
            if let Some(v) = height_cm {
                if !(50.0..=300.0).contains(&v) {
                    return Err(anyhow!("--height-cm must be between 50 and 300"));
                }
                p.height_cm = Some(v);
            }
            if let Some(v) = activity {
                let lower = v.to_lowercase();
                if !matches!(
                    lower.as_str(),
                    "sedentary" | "light" | "moderate" | "active" | "very_active" | "custom"
                ) {
                    return Err(anyhow!(
                        "--activity must be one of: sedentary, light, moderate, active, very_active, custom"
                    ));
                }
                if calorie_target.is_some() && lower != "custom" {
                    return Err(anyhow!(
                        "Use --calorie-target with --activity custom or omit --activity."
                    ));
                }
                p.activity_level = Some(lower);
            }
            if let Some(v) = weight_goal_kg_per_week {
                if !(-2.0..=2.0).contains(&v) {
                    return Err(anyhow!(
                        "--weight-goal must be between -2.0 and 2.0 kg/week"
                    ));
                }
                p.weight_goal_kg_per_week = Some(v);
            }
            if let Some(v) = calorie_target {
                if v <= 0 {
                    return Err(anyhow!("--calorie-target must be positive"));
                }
                p.activity_level = Some("custom".to_string());
                p.calorie_target = Some(v);
            }
            if let Some(v) = nutrition_mode {
                let lower = v.to_lowercase();
                if !matches!(lower.as_str(), "macros" | "targets" | "recommended") {
                    return Err(anyhow!(
                        "--nutrition-mode must be one of: macros, targets, recommended"
                    ));
                }
                p.nutrition_mode = lower;
            }
            // Macro split: if any of the three is set, require the sum to
            // stay at 100 after applying them so we don't leave the user
            // in an inconsistent state.
            if protein_pct.is_some() || carbs_pct.is_some() || fat_pct.is_some() {
                if let Some(v) = protein_pct {
                    p.protein_pct = v;
                }
                if let Some(v) = carbs_pct {
                    p.carbs_pct = v;
                }
                if let Some(v) = fat_pct {
                    p.fat_pct = v;
                }
                if p.protein_pct + p.carbs_pct + p.fat_pct != 100 {
                    return Err(anyhow!(
                        "macros must sum to 100 (got P={} C={} F={}, total {})",
                        p.protein_pct,
                        p.carbs_pct,
                        p.fat_pct,
                        p.protein_pct + p.carbs_pct + p.fat_pct
                    ));
                }
            }
            if let Some(v) = additional_activity_kcal {
                p.additional_activity_kcal = Some(v);
            }
            if tef {
                p.tef_enabled = true;
            }
            if no_tef {
                p.tef_enabled = false;
            }

            db.save_profile(&p)?;

            if json {
                print_json(profile_to_json(&p))?;
            } else {
                println!("Profile saved.");
            }
            Ok(())
        }
    }
}

fn cmd_settings(db: &Database, action: SettingsAction, json: bool) -> Result<()> {
    match action {
        SettingsAction::List => {
            let rows = db.all_settings()?;
            if json {
                let obj: serde_json::Map<String, serde_json::Value> = rows
                    .into_iter()
                    .map(|(k, v)| (k, serde_json::Value::String(v)))
                    .collect();
                print_json(serde_json::json!({ "settings": serde_json::Value::Object(obj) }))?;
                return Ok(());
            }
            if rows.is_empty() {
                println!("(no settings)");
                return Ok(());
            }
            for (k, v) in &rows {
                println!("  {:<32} {}", k, v);
            }
            Ok(())
        }
        SettingsAction::Get { key } => {
            let v = db.get_setting(&key);
            if json {
                let out = serde_json::json!({ "key": key, "value": v });
                print_json(out)?;
                return Ok(());
            }
            match v {
                Some(val) => println!("{}", val),
                None => {
                    eprintln!("(unset)");
                    std::process::exit(1);
                }
            }
            Ok(())
        }
        SettingsAction::Set { key, value } => {
            db.set_setting(&key, &value)?;
            if json {
                let out = serde_json::json!({ "ok": true, "key": key, "value": value });
                print_json(out)?;
            } else {
                println!("Set {} = {}", key, value);
            }
            Ok(())
        }
        SettingsAction::Delete { key } => {
            db.conn().execute(
                "UPDATE app_settings
                    SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                  WHERE key = ?1 AND deleted_at IS NULL",
                rusqlite::params![key],
            )?;
            if json {
                let out = serde_json::json!({ "ok": true, "key": key, "deleted": true });
                print_json(out)?;
            } else {
                println!("Deleted {}.", key);
            }
            Ok(())
        }
    }
}

fn cmd_targets(db: &Database, action: TargetsAction, json: bool) -> Result<()> {
    match action {
        TargetsAction::Show => {
            let rows = db.all_custom_targets()?;
            if json {
                let arr: Vec<serde_json::Value> = rows
                    .iter()
                    .map(|(id, rda, ul)| {
                        serde_json::json!({
                            "nutrient_id": id,
                            "alias": crate::nutrition::nutrient_alias(*id),
                            "rda": rda.map(r2),
                            "ul": ul.map(r2),
                        })
                    })
                    .collect();
                print_json(serde_json::json!({ "targets": arr }))?;
                return Ok(());
            }
            if rows.is_empty() {
                println!("No custom nutrient targets. All nutrients use defaults.");
                return Ok(());
            }
            println!("Custom nutrient targets:");
            println!("  {:<14} {:>10} {:>10}", "NUTRIENT_ID", "RDA", "UL");
            for (id, rda, ul) in &rows {
                let rda_s = rda
                    .map(|v| format!("{:.2}", v))
                    .unwrap_or_else(|| "—".into());
                let ul_s = ul
                    .map(|v| format!("{:.2}", v))
                    .unwrap_or_else(|| "—".into());
                println!("  {:<14} {:>10} {:>10}", id, rda_s, ul_s);
            }
            Ok(())
        }
        TargetsAction::Set {
            nutrient_id,
            rda,
            ul,
        } => {
            if rda.is_none() && ul.is_none() {
                return Err(anyhow!("Pass --rda and/or --ul."));
            }
            if nutrient_id == nutrition::ENERGY_KCAL {
                return Err(anyhow!(
                    "Set the calorie budget with 'nutriterm profile set --calorie-target KCAL'."
                ));
            }
            if nutrient_id == nutrition::WATER_METRIC_ID
                && (ul.is_some()
                    || !rda.is_some_and(|ml| {
                        ml.fract() == 0.0 && (1.0..=i32::MAX as f64).contains(&ml)
                    }))
            {
                return Err(anyhow!(
                    "Water requires --rda in whole milliliters above zero and has no --ul."
                ));
            }
            let tx = db.conn().unchecked_transaction()?;
            let (old_rda, old_ul) = db.get_custom_target(nutrient_id).unwrap_or_default();
            let rda = rda.or(old_rda);
            let ul = ul.or(old_ul);
            let ok = db.set_custom_target(nutrient_id, rda, ul);
            if !ok {
                return Err(anyhow!("Failed to set target for nutrient {}", nutrient_id));
            }
            tx.commit()?;
            if json {
                let out = serde_json::json!({
                    "ok": true,
                    "nutrient_id": nutrient_id,
                    "rda": rda,
                    "ul": ul,
                });
                print_json(out)?;
            } else {
                println!(
                    "Set target for nutrient {} (rda={:?}, ul={:?})",
                    nutrient_id, rda, ul
                );
            }
            Ok(())
        }
        TargetsAction::Reset { nutrient_id, all } => {
            if all {
                if !db.delete_all_custom_targets() {
                    return Err(anyhow!("Failed to reset custom nutrient targets"));
                }
                if json {
                    print_json(serde_json::json!({"ok": true, "reset_all": true}))?;
                } else {
                    println!("Reset all custom nutrient targets.");
                }
                return Ok(());
            }
            let id = nutrient_id
                .ok_or_else(|| anyhow!("Pass a nutrient id, or --all to reset everything."))?;
            if !db.delete_custom_target(id) {
                return Err(anyhow!("Failed to reset target for nutrient {id}"));
            }
            if json {
                print_json(serde_json::json!({
                    "ok": true,
                    "nutrient_id": id,
                    "reset": true,
                }))?;
            } else {
                println!("Reset target for nutrient {}.", id);
            }
            Ok(())
        }
    }
}
