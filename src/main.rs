// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
use nutriterm::backups::{self, Keeper};
use nutriterm::numbers::{self, Limit, NumberError};
use nutriterm::packaged::{self, Packaged};
use nutriterm::{
    app, barcode_library, config, db, desktop, food, food_facts, import, import_csv, mcp,
    nutrition, search, ui,
};

use std::collections::HashSet;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, ensure, Context, Result};
use chrono::NaiveDate;
use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::Shell;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use unicode_width::UnicodeWidthStr;

use crate::barcode_library::Library;
use crate::config::Config;
use crate::db::Database;

/// Commands print through these two. The standard ones panic when the text
/// can't be written, which can be after the diary was changed.
macro_rules! println {
    () => { print_line(format_args!(""))? };
    ($($arg:tt)*) => { print_line(format_args!($($arg)*))? };
}
macro_rules! eprintln {
    ($($arg:tt)*) => {{ let _ = writeln!(io::stderr(), $($arg)*); }};
}

fn print_line(line: std::fmt::Arguments) -> Result<()> {
    written(writeln!(io::stdout(), "{line}"))
}

/// A reader that closed the pipe, as `head` does, has what it wanted.
fn written(result: io::Result<()>) -> Result<()> {
    match result {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        result => result.context("Can't write the output"),
    }
}

#[derive(Parser)]
#[command(
    name = "nutriterm",
    about = "A terminal-based TUI calorie and nutrition tracker",
    after_help = "Copyright 2026 Richly Labs Inc. and contributors. GNU AGPLv3 only. Redistribution permitted under LICENSE. No warranty.",
    version
)]
struct Cli {
    /// Path to config file
    #[arg(short, long, global = true)]
    config: Option<PathBuf>,

    /// Back up and upgrade an older diary. Version 0.6.1 will need the backup.
    #[arg(long, global = true)]
    upgrade_diary: bool,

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
    /// Connect this diary to an optional self-hosted server
    Sync {
        #[command(subcommand)]
        action: SyncCommand,
    },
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
        #[arg(long, value_parser = within(numbers::GRAMS))]
        grams: Option<f64>,
        /// Date (YYYY-MM-DD). Defaults to today.
        #[arg(long)]
        date: Option<String>,
        /// Ask Open Food Facts about a barcode that isn't found here. Sends only the barcode.
        #[arg(long, conflicts_with = "id")]
        online: bool,
    },
    /// Preview search results for a food query without logging anything
    Search {
        /// Food name to search for
        food: String,
        /// Maximum foods to show, and as many packaged foods
        #[arg(long, default_value = "10")]
        limit: usize,
        /// Also search Open Food Facts. Sends only these words.
        #[arg(long)]
        online: bool,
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
        #[arg(long, value_parser = within(numbers::GRAMS))]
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
        #[arg(value_parser = within(numbers::WEIGHT_KG))]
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
        #[arg(value_parser = number)]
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
        #[arg(default_value = "0", value_parser = whole_number)]
        amount_ml: i64,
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
        #[arg(value_parser = number)]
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
        #[arg(long, value_parser = whole_number)]
        kcal: i64,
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
        #[arg(long, conflicts_with_all = ["week", "month"])]
        today: bool,
        /// Show this week's summary
        #[arg(long, conflicts_with = "month")]
        week: bool,
        /// Show this month's summary
        #[arg(long)]
        month: bool,
        /// Summary for a specific date (YYYY-MM-DD). Overrides --today.
        #[arg(long, conflicts_with_all = ["week", "month"])]
        date: Option<String>,
    },
    /// Save a complete SQLite snapshot in a new directory
    Backup { directory: PathBuf },
    /// List the automatic backups, or restore one into a new directory
    Restore {
        /// Date of an automatic backup, or any backup's directory
        #[arg(requires = "directory")]
        backup: Option<String>,
        /// New directory for the restored diary
        directory: Option<PathBuf>,
    },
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
        #[arg(long, value_parser = whole_number)]
        kcal: Option<i64>,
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

    /// Connect an AI assistant on this computer (MCP over standard input and output)
    Mcp {
        /// Only let it read the diary
        #[arg(long)]
        read_only: bool,
    },

    /// Import food, activity or measurement CSVs from a tracker or a custom spreadsheet
    #[command(name = "import-data")]
    ImportData {
        /// Folder of unzipped UTF-8 CSV files (64 MiB total). See docs/import.md.
        path: PathBuf,
        /// Source (cronometer, mfp, loseit, opennutritracker, sparkyfitness, opencalory, yazio [experimental] or csv).
        /// Defaults to auto-detect.
        #[arg(long)]
        source: Option<String>,
        /// Skip existing rows (default), replace prior imports for supplied
        /// categories and dates only, or append. Back up before replacing.
        #[arg(long, default_value = "skip")]
        mode: String,
        /// Unit of the weights in a Lose It! or MyFitnessPal export, which
        /// doesn't name it. Defaults to the unit you chose for your weight,
        /// or lb.
        #[arg(long, value_parser = ["lb", "kg"])]
        weight_unit: Option<String>,
        /// Preview counts and compare earlier imports without saving any rows
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum SyncCommand {
    /// Save a private device file locally without sending any data
    Connect {
        #[arg(long)]
        server: String,
        #[arg(long)]
        token_file: PathBuf,
    },
    /// Show the configured server without making a network request
    Status,
    /// Compare changes without transferring local edits to the server
    Preview {
        /// Rehearse selecting a side, including any resulting removals
        #[arg(long, value_enum)]
        prefer: Option<Preference>,
    },
    /// Apply a reviewed preview, optionally resolving all listed conflicts
    Apply {
        #[arg(long)]
        preview: String,
        /// Confirm the removal counts shown by the preview
        #[arg(long)]
        confirm_removals: bool,
        #[arg(long, value_enum)]
        prefer: Option<Preference>,
    },
    /// Sync an already paired diary, stopping on any conflicts
    Now,
    /// List the optional catalog foods in this diary, or copy them to custom foods
    Portable {
        /// Use custom copies with the same nutrients, which sync to every device
        #[arg(long)]
        apply: bool,
    },
    /// Forget the device key here and keep the local diary
    Disconnect,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Preference {
    Local,
    Remote,
}

/// The `--config` this command was given, for a printed command that has to
/// reach the same diary when it is pasted into a shell.
fn same_config(given: Option<&Path>) -> String {
    let Some(path) = given else {
        return String::new();
    };
    let path = path.display().to_string();
    let plain = |c: char| c.is_alphanumeric() || "/._-".contains(c);
    if path.chars().all(plain) {
        format!(" --config {path}")
    } else {
        format!(" --config '{}'", path.replace('\'', r"'\''"))
    }
}

fn cmd_sync(config: &Config, given: Option<&Path>, action: SyncCommand, json: bool) -> Result<()> {
    use nutriterm::{connection, sync::Resolution};
    let same_config = same_config(given);
    let dir = Database::resolve_data_dir(config.data_dir.as_ref());
    match action {
        SyncCommand::Status => (),
        SyncCommand::Connect { server, token_file } => {
            Database::open(Some(&dir))?;
            connection::connect(&dir, &server, &token_file)?;
        }
        SyncCommand::Disconnect => connection::disconnect(&dir)?,
        SyncCommand::Portable { apply } => {
            let db = Database::open(Some(&dir))?;
            let result = nutriterm::sync::make_portable(&db, apply)?;
            if json {
                return print_json(serde_json::to_value(&result)?);
            }
            if result.foods.is_empty() {
                println!("This diary uses no foods from optional catalogs.");
                return Ok(());
            }
            println!(
                "Optional foods {} · Diary entries {} · Template items {} · Recipe ingredients {}",
                result.foods.len(),
                result.entries,
                result.template_items,
                result.ingredients
            );
            for food in &result.foods {
                println!(
                    "  {} ({} {})",
                    food.name.escape_debug(),
                    food.source.escape_debug(),
                    food.id.escape_debug()
                );
            }
            if result.applied {
                println!("Now custom foods with the same nutrients. Amounts are unchanged. Run nutriterm sync preview to share them.");
            } else {
                println!("Nothing saved. Back up first, then run nutriterm sync portable --apply to use custom copies.");
            }
            return Ok(());
        }
        transfer => {
            let (apply, preview, prefer, confirmed) = match transfer {
                SyncCommand::Preview { prefer } => (false, None, prefer, false),
                SyncCommand::Apply {
                    preview,
                    prefer,
                    confirm_removals,
                } => (true, Some(preview), prefer, confirm_removals),
                SyncCommand::Now => (true, None, None, false),
                _ => unreachable!(),
            };
            let db = Database::open(Some(&dir))?;
            import::ensure_bundled(db.conn(), true)?;
            let choice = prefer.map(|p| match p {
                Preference::Local => Resolution::Local,
                Preference::Remote => Resolution::Remote,
            });
            if let Some(id) = preview.as_deref().filter(|_| !confirmed) {
                let plan = connection::preview_choices(
                    &db,
                    &dir,
                    choice.map(nutriterm::sync::Choices::All),
                    id,
                )?;
                if plan.removed_local + plan.removed_remote > 0 {
                    bail!("This would remove {} records here and {} on the server. Review with sync preview and repeat with --confirm-removals.",plan.removed_local,plan.removed_remote);
                }
            }
            let report = connection::exchange(&db, &dir, apply, choice, preview.as_deref())?;
            if apply && !report.applied {
                if report.removed_local + report.removed_remote > 0 {
                    bail!("Sync paused. {} removals here and {} on the server. Run nutriterm sync preview.",report.removed_local,report.removed_remote);
                }
                bail!(
                    "{} conflicting records. Run nutriterm sync preview to review them.",
                    report.conflicts.len()
                );
            }
            if json {
                return print_json(serde_json::to_value(&report)?);
            }
            let unresolved = !report.applied && !report.conflicts.is_empty() && choice.is_none();
            if unresolved {
                println!("Preview · revision {} · choose a side to calculate transfer and removal counts", report.revision);
            } else {
                println!(
                    "{} · revision {} · {} to server · {} to device (including deletions)",
                    if report.applied { "Synced" } else { "Preview" },
                    report.revision,
                    report.uploaded,
                    report.downloaded
                );
            }
            if report.optional_foods > 0 {
                println!(
                    "Optional catalog foods {} · Every device needs the same catalog and phones pause. Review custom copies with nutriterm sync portable.",
                    report.optional_foods
                );
            }
            if !report.applied {
                if !unresolved {
                    println!(
                        "{} removed here · {} removed on server · {} merged automatically",
                        report.removed_local, report.removed_remote, report.auto_merged
                    );
                }
                for key in &report.conflicts {
                    let title = report.titles.get(key).unwrap_or(key);
                    println!("Conflict: {}", title.escape_debug());
                    for field in report.differences.get(key).into_iter().flatten() {
                        println!(
                            "  {} · This device {} · Server {}",
                            field.field,
                            field.local.escape_debug(),
                            field.remote.escape_debug()
                        );
                    }
                }
                if unresolved {
                    println!("Back up first. Preview one side for all conflicts or choose each record in the TUI.");
                    println!("nutriterm sync preview --prefer local{same_config}");
                    println!("nutriterm sync preview --prefer remote{same_config}");
                    return Ok(());
                }
                let preference = match choice {
                    Some(Resolution::Local) => " --prefer local",
                    Some(Resolution::Remote) => " --prefer remote",
                    None => "",
                };
                let confirm = if report.removed_local + report.removed_remote > 0 {
                    " --confirm-removals"
                } else {
                    ""
                };
                println!(
                    "nutriterm sync apply --preview {}{preference}{confirm}{same_config}",
                    report.preview_id
                );
            }
            return Ok(());
        }
    }
    let server = connection::server(&dir)?;
    if json {
        return print_json(serde_json::json!({"server": server, "connected": server.is_some()}));
    }
    if let Some(url) = server {
        println!("Self-hosted · {url}");
        if !connection::has_synced(&Database::open(Some(&dir))?, &dir)? {
            println!("Run nutriterm sync preview before the first transfer.");
        }
    } else {
        println!("Standalone · data stays on this device.");
    }
    Ok(())
}

fn main() -> Result<()> {
    let (json, result) = match Cli::try_parse() {
        Ok(cli) => (cli.json, dispatch(cli)),
        // The text for --help or --version.
        Err(e) if !e.use_stderr() => (false, written(e.print())),
        Err(e) => {
            let json = std::env::args_os()
                .take_while(|arg| arg != "--")
                .any(|arg| arg == "--json");
            if json {
                print_json_error(&usage_error(&e));
                std::process::exit(2);
            }
            e.exit();
        }
    };
    match result.map_err(plain_if_busy) {
        Err(e) if json => {
            print_json_error(&format!("{e:#}"));
            std::process::exit(1);
        }
        result => result,
    }
}

/// SQLite calls it "database is locked", which sounds like a password.
fn plain_if_busy(error: anyhow::Error) -> anyhow::Error {
    use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
    let busy = error.chain().any(|cause| {
        let code = cause
            .downcast_ref::<rusqlite::Error>()
            .and_then(rusqlite::Error::sqlite_error_code);
        matches!(code, Some(DatabaseBusy | DatabaseLocked))
    });
    if busy {
        return anyhow!("Diary in use by another program.");
    }
    error
}

/// In JSON mode, errors must be parseable too. Emit on stderr (where errors
/// traditionally go) so a `--json` pipeline through `jq` on stdout still
/// works for the success path, while a script can pull the error frame off
/// stderr without needing to special-case text.
fn print_json_error(error: &str) {
    let payload = serde_json::json!({
        "schema_version": SCHEMA_VERSION,
        "ok": false,
        "error": error,
    });
    eprintln!("{payload:#}");
}

/// What was wrong with the arguments, without the usage text that follows.
fn usage_error(error: &clap::Error) -> String {
    use clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand;
    let text = error.render().to_string();
    let part = if error.kind() == DisplayHelpOnMissingArgumentOrSubcommand {
        text.lines().find(|line| line.starts_with("Usage:"))
    } else {
        text.split("\n\n").next()
    };
    let part = part.unwrap_or(&text).trim();
    part.strip_prefix("error: ").unwrap_or(part).to_owned()
}

/// `NUTRITERM_DATA_DIR`, also when it isn't valid text. A relative path
/// would start another diary in whatever folder the command runs in.
fn data_dir_from_environment() -> Result<Option<PathBuf>> {
    let dir = std::env::var_os("NUTRITERM_DATA_DIR")
        .filter(|dir| !dir.to_string_lossy().trim().is_empty())
        .map(PathBuf::from);
    if let Some(dir) = &dir {
        ensure!(
            dir.is_absolute(),
            "NUTRITERM_DATA_DIR isn't an absolute path: {}",
            dir.display()
        );
    }
    Ok(dir)
}

fn dispatch(cli: Cli) -> Result<()> {
    // With --json there is one result and no progress.
    let protocol = matches!(cli.command, Some(Command::Mcp { .. }));
    import::set_quiet(cli.json || protocol);
    // These two answer even when the config file can't be read.
    if let Some(Command::Legal | Command::Completions { .. }) = cli.command {
        return run_command(cli, Config::default());
    }
    let mut config = config::load_config(cli.config.clone())?;
    if config.data_dir.is_none() {
        config.data_dir = data_dir_from_environment()?;
    }
    // A mistyped path would open the usual diary in place of the one that
    // file names. With the variable set, the diary was chosen there.
    if let (None, Some(path)) = (&config.data_dir, &cli.config) {
        ensure!(path.exists(), "Config file not found: {}", path.display());
    }
    let unknown = config.unknown_keys();
    let note = (!unknown.is_empty()).then(|| {
        let path = config::config_path(cli.config.clone());
        format!("Ignored in {}: {}", path.display(), unknown.join(", "))
    });
    // With --json a failure leaves nothing but its JSON error on stderr.
    let (before, after) = if cli.json { (None, note) } else { (note, None) };
    if let Some(note) = before {
        eprintln!("{note}");
    }
    run_command(cli, config)?;
    if let Some(note) = after {
        eprintln!("{note}");
    }
    Ok(())
}

fn run_command(cli: Cli, mut config: Config) -> Result<()> {
    if let Some(theme) = cli.theme {
        if cli.command.is_some() {
            bail!("--theme is only available when opening the TUI");
        }
        config.theme.preset = Some(theme);
    }

    if !matches!(
        &cli.command,
        Some(Command::Legal | Command::Completions { .. })
    ) {
        use std::io::IsTerminal;
        let dir = Database::resolve_data_dir(config.data_dir.as_ref());
        let interactive = cli.command.is_none()
            && !cli.json
            && io::stdin().is_terminal()
            && io::stderr().is_terminal();
        if (cli.upgrade_diary || interactive) && Database::needs_upgrade(&dir)? {
            if !cli.upgrade_diary {
                eprintln!("Older versions, including Nutriterm 0.6.1, cannot open this diary after upgrading. Close them first.");
                eprint!("Type upgrade to save a backup beside the diary and upgrade it, or press Enter to quit: ");
                io::stderr().flush()?;
                let mut answer = String::new();
                io::stdin().read_line(&mut answer)?;
                if answer.trim() != "upgrade" {
                    return Ok(());
                }
            }
            Database::upgrade_diary(&dir)?;
        }
    }
    match cli.command {
        None => run_tui(config),
        Some(Command::Sync { action }) => {
            cmd_sync(&config, cli.config.as_deref(), action, cli.json)
        }

        // Food logging
        Some(Command::Log {
            food,
            id,
            meal,
            qty,
            grams,
            date,
            online,
        }) => {
            let db = Database::open(config.data_dir.as_ref())?;
            if id.is_some_and(|id| id > 0) || (id.is_none() && !food.is_empty()) {
                import::ensure_bundled(db.conn(), cli.json)?;
            }
            let date = date.as_deref();
            cmd_log(&db, &food, id, &meal, qty, grams, date, online, cli.json)?;
            Ok(())
        }
        Some(Command::Search {
            food,
            limit,
            online,
        }) => {
            ensure!(!food.trim().is_empty(), "Pass a food name.");
            ensure!(limit > 0, "--limit must be at least 1.");
            let db = Database::open(config.data_dir.as_ref())?;
            import::ensure_bundled(db.conn(), cli.json)?;
            cmd_search(&db, &food, limit, online, cli.json)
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
        Some(Command::Restore { backup, directory }) => {
            let dir = Database::resolve_data_dir(config.data_dir.as_ref());
            match (backup, directory) {
                (Some(backup), Some(directory)) => cmd_restore(&dir, &backup, &directory, cli.json),
                _ => cmd_backups(&dir, cli.json),
            }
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
        Some(Command::Mcp { read_only }) => cmd_mcp(&config, read_only),
        Some(Command::Completions { shell }) => {
            let mut cmd = Cli::command();
            let bin_name = match std::env::args_os().next().map(PathBuf::from) {
                Some(path) if path.file_stem().is_some_and(|name| name == "nutriterm-tui") => {
                    "nutriterm-tui"
                }
                _ => "nutriterm",
            };
            // Writing straight to stdout would panic when it is closed.
            let mut script = Vec::new();
            clap_complete::generate(shell, &mut cmd, bin_name, &mut script);
            let mut out = io::stdout().lock();
            written(out.write_all(&script).and_then(|()| out.flush()))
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
            weight_unit,
            dry_run,
        }) => {
            let mut db = Database::open(config.data_dir.as_ref())?;
            cmd_import_user_data(
                &mut db,
                &path,
                source.as_deref(),
                &mode,
                weight_unit.as_deref(),
                dry_run,
                cli.json,
            )?;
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
        /// Clear existing entries first (day templates only)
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
        #[arg(required_unless_present = "meals")]
        order: Option<String>,
        /// One meal name, for names with a comma. Repeat in the desired order.
        #[arg(long = "meal", conflicts_with = "order")]
        meals: Vec<String>,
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
        #[arg(long, value_parser = within(numbers::FOOD_NUTRIENT))]
        kcal: f64,
        /// Protein per 100g (grams)
        #[arg(long, value_parser = within(numbers::FOOD_NUTRIENT))]
        protein: f64,
        /// Carbs per 100g (grams)
        #[arg(long, value_parser = within(numbers::FOOD_NUTRIENT))]
        carbs: f64,
        /// Fat per 100g (grams)
        #[arg(long, value_parser = within(numbers::FOOD_NUTRIENT))]
        fat: f64,
        /// Fiber per 100g (grams)
        #[arg(long, value_parser = within(numbers::FOOD_NUTRIENT))]
        fiber: Option<f64>,
        /// Sugar per 100g (grams)
        #[arg(long, value_parser = within(numbers::FOOD_NUTRIENT))]
        sugar: Option<f64>,
        /// Sodium per 100g (mg)
        #[arg(long, value_parser = within(numbers::FOOD_NUTRIENT))]
        sodium: Option<f64>,
        /// Serving name (e.g. "slice", "cup"). Defaults to "100g".
        #[arg(long = "serving-name")]
        serving_name: Option<String>,
        /// Gram weight of one serving. Defaults to 100g.
        #[arg(long = "serving-grams", value_parser = within(numbers::GRAMS))]
        serving_grams: Option<f64>,
        /// UPC, EAN or GTIN on the label, including leading zeroes
        #[arg(long)]
        barcode: Option<String>,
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
        #[arg(long, default_value = "1", value_parser = within(numbers::RECIPE_SERVINGS))]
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
        #[arg(long, value_parser = whole_within::<u32>(numbers::AGE))]
        age: Option<u32>,
        /// "male" or "female"
        #[arg(long)]
        sex: Option<String>,
        #[arg(long = "height-cm", value_parser = number)]
        height_cm: Option<f64>,
        /// sedentary | light | moderate | active | very_active | custom
        #[arg(long)]
        activity: Option<String>,
        /// Weight-change goal in kg/week. Negative = loss, positive = gain.
        #[arg(long = "weight-goal", value_parser = number, allow_hyphen_values = true)]
        weight_goal_kg_per_week: Option<f64>,
        /// Set a custom daily calorie budget. Use 0 to clear the manual goal.
        #[arg(long = "calorie-target", value_parser = whole_within::<i32>(numbers::CALORIE_TARGET))]
        calorie_target: Option<i32>,
        /// Nutrition mode: macros | targets | recommended
        #[arg(long = "nutrition-mode")]
        nutrition_mode: Option<String>,
        /// Protein %
        #[arg(long = "protein-pct", value_parser = whole_number)]
        protein_pct: Option<i64>,
        /// Carbs %
        #[arg(long = "carbs-pct", value_parser = whole_number)]
        carbs_pct: Option<i64>,
        /// Fat %
        #[arg(long = "fat-pct", value_parser = whole_number)]
        fat_pct: Option<i64>,
        /// Extra daily activity calories (can be negative).
        #[arg(long = "additional-activity-kcal", value_parser = within(numbers::EXTRA_ACTIVITY), allow_hyphen_values = true)]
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

/// A point or a comma marks the decimals, as in every form. A script may
/// also have written `5e-05`.
fn number(text: &str) -> Result<f64, NumberError> {
    numbers::parse(text).or_else(|error| {
        let exponent = text.trim().parse().ok().filter(|n: &f64| n.is_finite());
        exponent.ok_or(error)
    })
}

/// A finite number above zero, for a count of portions.
fn positive_number(text: &str) -> Result<f64> {
    let value = number(text)?;
    ensure!(value > 0.0, "must be a positive number");
    Ok(value)
}

/// A finite number that can't be negative: a nutrient target.
fn non_negative_number(text: &str) -> Result<f64> {
    let value = number(text)?;
    ensure!(value >= 0.0, "can't be negative");
    Ok(value)
}

fn within(limit: Limit) -> impl Fn(&str) -> Result<f64> + Clone + Send + Sync + 'static {
    move |text| {
        let value = number(text)?;
        limit.check(value)?;
        Ok(value)
    }
}

fn whole_number(text: &str) -> Result<i64> {
    match numbers::parse_whole(text) {
        Err(NumberError::Unreadable) => bail!("Enter a whole number"),
        read => Ok(read?),
    }
}

fn whole_within<T: TryFrom<i64> + 'static>(
    limit: Limit,
) -> impl Fn(&str) -> Result<T> + Clone + Send + Sync + 'static {
    move |text| {
        let value = whole_number(text)?;
        limit.check(value as f64)?;
        T::try_from(value).ok().context("Enter a whole number")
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
    let backups = Keeper::start(
        Database::resolve_data_dir(config.data_dir.as_ref()),
        Duration::from_secs(1),
    );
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
    // An old Windows console can't mark pastes, and works without.
    let _ = execute!(stdout, EnableBracketedPaste);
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
    if let Some(notice) = app.sync_exit_notice() {
        eprintln!("{notice}");
    }
    let updated = app.finish_updates();
    // Closing the diary puts its latest changes in its one file. A new
    // version also needs it closed.
    drop(backups);
    drop(app);

    match result {
        #[cfg(unix)]
        Ok(()) if updated.is_some() => {
            use std::os::unix::process::CommandExt;
            let program = updated.unwrap_or_default();
            let error = std::process::Command::new(&program)
                .args(std::env::args_os().skip(1))
                .exec();
            eprintln!("Nutriterm is updated. Open it again to continue. {error}");
            std::process::exit(1);
        }
        Ok(()) => std::process::exit(0),
        Err(e) => {
            // A disconnected terminal can also close stderr.
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// Put the terminal back: cooked mode, the main screen, no mouse
/// capture, a visible cursor, plain pastes. Each step is best effort,
/// and running it twice is harmless.
fn restore_terminal() {
    let _ = disable_raw_mode();
    let _ = execute!(
        io::stdout(),
        LeaveAlternateScreen,
        DisableMouseCapture,
        crossterm::cursor::Show
    );
    let _ = execute!(io::stdout(), DisableBracketedPaste);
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

const NO_LABEL_WEIGHT: &str =
    "This food is counted in servings and has no weight. Use --qty with the number of servings.";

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
        Some(s) => parse_date(s, "date"),
    }
}

/// Four digits for the year, or `26-12-23` would be a day in the year 26.
fn parse_date(s: &str, what: &str) -> Result<NaiveDate> {
    let error = || format!("invalid {what} '{s}'; expected YYYY-MM-DD");
    let year = s.split('-').next().unwrap_or_default();
    ensure!(
        year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit()),
        error()
    );
    NaiveDate::parse_from_str(s, "%Y-%m-%d").with_context(error)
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
    online: bool,
    json: bool,
) -> Result<()> {
    let date = parse_date_or_today(date)?;
    let meal_name = canonical_meal_name(db, date, meal)?;
    let barcode = nutriterm::normalize_barcode(food).is_some();
    ensure!(
        barcode || !online,
        "--online needs a barcode. Find one with `nutriterm search --online`."
    );

    // Resolve the food: explicit id beats name search.
    let (food_id, description, others) = if let Some(fid) = id {
        let food = db
            .get_food(fid)?
            .ok_or_else(|| anyhow!("Food id {} not found.", fid))?;
        (fid, food.description, Vec::new())
    } else {
        if food.is_empty() {
            return Err(anyhow!(
                "Pass a food name or --id. Example: nutriterm log \"banana\""
            ));
        }
        let candidates = db.search_foods(food, 50);
        let search_engine = search::FoodSearch::from_db(db);
        let results = search_engine.rank(food, candidates, 50);
        if barcode && results.is_empty() {
            let (mut found, _) = packaged_labels(db, food, online)?;
            if found.len() > 1 {
                let codes = found
                    .iter()
                    .map(|item| format!("{} {}", item.gtin, item.food.title()))
                    .collect::<Vec<_>>()
                    .join("\n");
                bail!("Several foods match this barcode. Check the label and use all 14 digits.\n{codes}");
            }
            if let Some(item) = found.pop() {
                let (portion, weight) = item.portion();
                let unit = grams.is_none().then_some(portion);
                let grams = grams.unwrap_or(weight * qty);
                numbers::GRAMS.check(grams)?;
                let amount = (qty, unit.as_deref(), grams);
                let (id, entry) = desktop::log_packaged(db, &item, (date, &meal_name), amount)?;
                let logged = Logged {
                    entry,
                    food: (id, &item.food.title()),
                    amount,
                    per_serving: false,
                    macros: item.macros(),
                    others: &[],
                };
                return report_logged(&logged, date, &meal_name, json);
            }
        }
        let Some(result) = results.first() else {
            let hint = match barcode {
                true => "To ask Open Food Facts, add --online.",
                false => missing_food_hint(db),
            };
            bail!("No food found matching '{food}'. {hint}");
        };
        // A scanned code may have several matching labels. Never silently
        // choose between them, even if one was recently used.
        if barcode && results.len() != 1 {
            let ids = results
                .iter()
                .map(|item| format!("#{} {}", item.food_id, item.description))
                .collect::<Vec<_>>()
                .join("\n");
            bail!("Several foods match this barcode. Check the label and log with --id.\n{ids}");
        }
        if !barcode && !search::complete_match(food, result) {
            bail!("Only a partial match for '{food}'. Use `nutriterm search` and log with --id.");
        }
        if let Some(other) = search::other_preparation(food, &results) {
            bail!(
                "Both uncooked and cooked foods match '{food}'. Specify the preparation or log with --id.\n#{} {}\n#{} {}",
                result.food_id,
                result.description,
                other.food_id,
                other.description
            );
        }
        if !barcode && !search::names_food(food, &result.description) {
            bail!(
                "Cannot confidently match '{food}' to #{} {}. Check `nutriterm search` and log with --id.",
                result.food_id, result.description
            );
        }
        // A name that isn't the food's own may have meant another one.
        let words = |name: &str| {
            name.split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .map(str::to_lowercase)
                .collect::<Vec<_>>()
        };
        let others = if words(food) == words(&result.description) {
            Vec::new()
        } else {
            results[1..].iter().take(3).cloned().collect()
        };
        (result.food_id, result.description.clone(), others)
    };

    let default = db.search_details(&[food_id])?.remove(0);
    if default.per_serving && grams.is_some() {
        bail!(NO_LABEL_WEIGHT);
    }
    let gram_weight = grams.unwrap_or(default.default_portion_g.unwrap_or(100.0) * qty);
    numbers::GRAMS.check(gram_weight)?;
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

    let logged = Logged {
        entry: entry_id,
        food: (food_id, &description),
        amount: (qty, serving_desc.as_deref(), gram_weight),
        per_serving: default.per_serving,
        macros: db.search_macros(food_id)?,
        others: &others,
    };
    report_logged(&logged, date, &meal_name, json)
}

/// The labels for a barcode that the diary doesn't have: from the downloaded
/// library, or else online if that was asked for, and whether it was.
fn packaged_labels(db: &Database, barcode: &str, online: bool) -> Result<(Vec<Packaged>, bool)> {
    let library = Library::beside(db, false);
    let found = library.map_or(Ok(Vec::new()), |library| library.find_typed(barcode))?;
    if found.is_empty() && online {
        return Ok((labels_online(barcode)?, true));
    }
    Ok((found, false))
}

/// What Open Food Facts has for each reading of the digits. A label without
/// calories can't be logged as it is.
fn labels_online(barcode: &str) -> Result<Vec<Packaged>> {
    let (mut found, mut known) = (Vec::new(), false);
    for gtin in nutriterm::barcode_readings(barcode) {
        let Some(food) = food_facts::look_up(&gtin).map_err(online_error)? else {
            continue;
        };
        known = true;
        if food.nutrients.contains_key(&nutrition::ENERGY_KCAL) {
            found.push(Packaged {
                gtin,
                food,
                country: None,
            });
        }
    }
    if found.is_empty() {
        bail!(match known {
            true => "Open Food Facts has no nutrition facts for this product.",
            false => "Open Food Facts doesn't have this product.",
        });
    }
    Ok(found)
}

fn online_error(error: anyhow::Error) -> anyhow::Error {
    if error.is::<food_facts::Limited>() {
        return error;
    }
    anyhow!("Couldn't reach Open Food Facts. Check your connection.")
}

/// What `log` added to the diary.
struct Logged<'a> {
    entry: i64,
    food: (i64, &'a str),
    amount: (f64, Option<&'a str>, f64),
    per_serving: bool,
    macros: search::RowMacros,
    others: &'a [search::SearchResult],
}

fn report_logged(logged: &Logged, date: NaiveDate, meal_name: &str, json: bool) -> Result<()> {
    let Logged {
        entry: entry_id,
        food: (food_id, description),
        amount: (qty, serving_desc, gram_weight),
        per_serving,
        macros,
        others,
    } = logged;
    let (qty, gram_weight) = (*qty, *gram_weight);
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
            "serving_unit": serving_desc,
            "gram_weight": (!per_serving).then(|| r1(gram_weight)),
            "calories": macros.kcal.map(|v| r1(v * scale)),
            "protein": macros.protein.map(|v| r2(v * scale)),
            "carbs": macros.carbs.map(|v| r2(v * scale)),
            "fat": macros.fat.map(|v| r2(v * scale)),
            "other_matches": others.iter().map(|other| serde_json::json!({
                "food_id": other.food_id,
                "food_name": other.description,
            })).collect::<Vec<_>>(),
        });
        print_json(out)?;
    } else {
        let weight = format!("{}g", nutrition::format_grams(gram_weight));
        let serving = ui::diary::format_serving_label(qty, *serving_desc, gram_weight);
        let amount = if serving == weight || *per_serving {
            serving
        } else {
            format!("{serving}, {weight}")
        };
        println!("Logged: {description} ({amount}) → {meal_name} on {date}");
        println!(
            "  {} kcal  {}g P  {}g C  {}g F",
            food::display_value(macros.kcal.map(|v| v * scale), 0),
            food::display_value(macros.protein.map(|v| v * scale), 1),
            food::display_value(macros.carbs.map(|v| v * scale), 1),
            food::display_value(macros.fat.map(|v| v * scale), 1),
        );
        // As many as fit in 80 columns, the best one first.
        let mut line = String::from("  Other matches: ");
        for (i, other) in others.iter().enumerate() {
            let name = ui::truncate_str(&other.description, 39);
            let gap = if i > 0 { " · " } else { "" };
            let next = format!("{line}{gap}#{} {name}", other.food_id);
            if i > 0 && next.width() > 80 {
                break;
            }
            line = next;
        }
        if !others.is_empty() {
            println!("{line}");
        }
    }
    Ok(())
}

/// Packaged foods for a name, without those the diary's own search lists. What
/// was found online comes first, and its number is returned with them.
fn packaged_foods(
    db: &Database,
    food: &str,
    online: bool,
    json: bool,
) -> Result<(usize, Vec<Packaged>)> {
    let mut found = match online {
        true => food_facts::search(food).map_err(online_error)?,
        false => Vec::new(),
    };
    let asked = found.len();
    if let Some(library) = Library::beside(db, false) {
        let region = packaged::local_region();
        let mut names = library.search(food, region.as_deref())?;
        if names.preparing {
            if !json {
                eprintln!("Preparing packaged foods for search...");
            }
            names = library.search_now(food, region.as_deref())?;
        }
        found.extend(names.foods);
    }
    let codes: Vec<&str> = found.iter().map(|item| item.gtin.as_str()).collect();
    let mut listed: HashSet<String> = db.held_barcodes(&codes)?.into_iter().collect();
    let library = found.split_off(asked);
    found.retain(|item| listed.insert(item.gtin.clone()));
    let asked = found.len();
    let library = library.into_iter();
    found.extend(library.filter(|item| listed.insert(item.gtin.clone())));
    Ok((asked, found))
}

fn print_packaged(items: &[Packaged], width: usize) -> Result<()> {
    for item in items {
        let brand = match item.food.brand.is_empty() {
            true => String::new(),
            false => format!(" [{}]", item.food.brand),
        };
        let (portion, grams) = item.portion();
        let weight = format!("{grams}g");
        let label = match portion.as_str() {
            "serving" => format!("serving, {weight}"),
            "100 g" => weight,
            _ => portion,
        };
        let (gtin, name) = (&item.gtin, &item.food.name);
        println!("  {gtin:<width$} {name}{brand}  (default {label})");
    }
    Ok(())
}

fn cmd_search(db: &Database, food: &str, limit: usize, online: bool, json: bool) -> Result<()> {
    if online {
        ensure!(
            nutriterm::normalize_barcode(food).is_some() || food_facts::searchable(food).is_some(),
            "--online needs a barcode or two letters or more."
        );
    }
    let candidates = db.search_foods(food, limit.max(50));
    let search_engine = search::FoodSearch::from_db(db);
    let results = search_engine.rank(food, candidates, limit);
    let ids: Vec<_> = results.iter().map(|r| r.food_id).collect();
    let details = db.search_details(&ids)?;
    let (from_online, mut packaged) = if nutriterm::normalize_barcode(food).is_none() {
        packaged_foods(db, food, online, json)?
    } else if results.is_empty() {
        let (found, online) = packaged_labels(db, food, online)?;
        (if online { found.len() } else { 0 }, found)
    } else {
        (0, Vec::new())
    };
    packaged.truncate(limit);
    let from_online = from_online.min(limit);

    if json {
        let rows: Vec<serde_json::Value> = results
            .iter()
            .zip(details)
            .map(|(r, details)| {
                let calories = details.calories_per_100g.map(r1);
                serde_json::json!({
                    "food_id": r.food_id,
                    "description": r.description,
                    "brand": r.brand,
                    "source": details.source,
                    "gtin": details.gtin,
                    "calories_per_100g": calories.filter(|_| !details.per_serving),
                    "calories_per_serving": calories.filter(|_| details.per_serving),
                    "default_portion_g": details.default_portion_g
                        .filter(|_| !details.per_serving)
                        .map(r1),
                    "default_portion_label": details.default_portion_label,
                })
            })
            .collect();
        let packaged: Vec<serde_json::Value> = packaged
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let (portion, grams) = item.portion();
                let macros = item.macros();
                serde_json::json!({
                    "gtin": item.gtin,
                    "description": item.food.name,
                    "brand": item.food.brand,
                    "source": "off",
                    "online": i < from_online,
                    "calories_per_100g": macros.kcal.map(r1),
                    "default_portion_g": r1(grams),
                    "default_portion_label": portion,
                })
            })
            .collect();
        print_json(serde_json::json!({
            "query": food,
            "results": rows,
            "packaged": packaged,
        }))?;
        return Ok(());
    }

    if results.is_empty() && packaged.is_empty() {
        println!(
            "No foods found matching '{food}'. {}",
            missing_food_hint(db)
        );
        return Ok(());
    }

    let count = results.len() + packaged.len();
    println!(
        "Top {count} result{} for \"{food}\":",
        if count == 1 { "" } else { "s" },
    );
    // Barcodes are longer than the numbers of the diary's own foods.
    let width = if packaged.is_empty() { 11 } else { 14 };
    // In the same order as the terminal shows them.
    let names = results.iter().map(|r| (r.food_id, r.description.as_str()));
    let lead = packaged::lead(food, names);
    print_packaged(&packaged[..from_online], width)?;
    for (i, (r, detail)) in results.iter().zip(details).enumerate() {
        if i == lead {
            print_packaged(&packaged[from_online..], width)?;
        }
        let brand = r
            .brand
            .as_deref()
            .map(|b| format!(" [{}]", b))
            .unwrap_or_default();
        let grams = detail.default_portion_g.unwrap_or(100.0);
        let weight = format!("{grams}g");
        let label = match detail.default_portion_label {
            Some(label) if detail.per_serving => label,
            Some(label) if !label.is_empty() && label != weight => format!("{label}, {weight}"),
            _ => weight,
        };
        let id = format!("#{}", r.food_id);
        println!("  {id:<width$} {}{brand}  (default {label})", r.description);
    }
    if lead >= results.len() {
        print_packaged(&packaged[from_online..], width)?;
    }
    println!();
    if !results.is_empty() {
        println!("Choose a food and weight with: nutriterm log --id <number> --grams <weight>");
    }
    if !packaged.is_empty() {
        let online = if from_online > 0 { " --online" } else { "" };
        println!(
            "Packaged foods (Open Food Facts): nutriterm log <barcode>{online} --grams <weight>"
        );
    }
    Ok(())
}

fn cmd_list(db: &Database, date: Option<&str>, json: bool) -> Result<()> {
    let date = parse_date_or_today(date)?;

    let entries = db.get_diary_entries(date)?;
    let activities = db.activities_on(date)?;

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
                    "gram_weight": e.grams().map(r1),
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
                "  {:<8} {:<11} {:<40} {:>6} {:>6}",
                e.id,
                e.meal,
                name,
                e.grams().map_or("-".into(), |g| format!("{g:.0}")),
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

fn activity_with_id(db: &Database, id: i64) -> Result<db::ActivityEntry> {
    db.activity(id)?
        .ok_or_else(|| anyhow!("Activity #{id} not found."))
}

fn cmd_delete(db: &Database, id: i64, activity: bool, json: bool) -> Result<()> {
    // Name what goes, since the CLI can't bring it back.
    let tx = db.write_transaction()?;
    let (what, kind, field, name, date) = if activity {
        let seen = activity_with_id(db, id)?;
        db.delete_activity(id)?;
        ("activity", "activity", "name", seen.name, seen.date)
    } else {
        let seen = db.diary_entry(id)?;
        db.delete_diary_entry(id)?;
        let name = seen.food_name;
        ("entry", "diary_entry", "food_name", name, seen.date)
    };
    tx.commit()?;
    if json {
        print_json(serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true, "id": id, "kind": kind, field: name, "date": date.to_string(),
        }))?;
    } else {
        println!("Deleted {what} #{id}: {name} on {date}.");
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

    let tx = db.write_transaction()?;
    let entry = db.diary_entry(id)?;
    if entry.per_serving && grams.is_some() {
        bail!(NO_LABEL_WEIGHT);
    }
    // The desktop keeps 40 g as a count of 40, and the terminal as 0.4.
    let counted = matches!(entry.serving_unit.as_deref(), None | Some("100 g" | "100g"));
    if grams.is_none() && !counted && entry.by_weight() {
        bail!("Entry #{id} was logged by weight. Use --grams with the new total.");
    }

    // Explicit grams are the total weight, even when a count is given.
    // Otherwise scale the actual saved serving, including custom portions.
    let new_qty = qty.unwrap_or(1.0);
    let new_grams = grams.unwrap_or(entry.gram_weight / entry.serving_qty * new_qty);
    numbers::GRAMS.check(new_grams)?;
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
    tx.commit()?;
    if json {
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "ok": true,
            "id": id,
            "serving_qty": r2(new_qty),
            "gram_weight": entry.grams().map(|_| r1(new_grams)),
            "previous": {
                "serving_qty": r2(entry.serving_qty),
                "gram_weight": entry.grams().map(r1),
            }
        });
        print_json(out)?;
    } else if entry.per_serving {
        let serving =
            |qty| ui::diary::format_serving_label(qty, entry.serving_unit.as_deref(), new_grams);
        println!(
            "Updated entry #{id}: {} (was {})",
            serving(new_qty),
            serving(entry.serving_qty)
        );
    } else {
        println!(
            "Updated entry #{}: {} × {:.1}g (was {} × {:.1}g)",
            id, new_qty, new_grams, entry.serving_qty, entry.gram_weight
        );
    }
    Ok(())
}

fn cmd_move(db: &Database, id: i64, new_meal: &str, json: bool) -> Result<()> {
    let tx = db.write_transaction()?;
    let entry = db.diary_entry(id)?;
    let meal = canonical_meal_name(db, entry.date, new_meal)?;
    let old_meal = entry.meal.clone();

    db.move_diary_entry(id, &meal)?;
    tx.commit()?;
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
    let tx = db.write_transaction()?;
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
    tx.commit()?;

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

/// The note kept with the day's measurement, which stays when a later
/// reading comes without one.
fn measurement_note(db: &Database, table: &'static str, date: NaiveDate) -> Result<Option<String>> {
    Ok(db.conn().query_row(
        &format!("SELECT note FROM {table} WHERE date = ?1"),
        [date.to_string()],
        |row| row.get(0),
    )?)
}

fn cmd_weight(
    db: &Database,
    value: f64,
    date: Option<&str>,
    note: Option<&str>,
    json: bool,
) -> Result<()> {
    let date = parse_date_or_today(date)?;
    let tx = db.write_transaction()?;
    db.log_weight(date, value, note)?;
    let note = measurement_note(db, "weight_log", date)?;
    tx.commit()?;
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
    ensure!(
        value > 0.0 && numbers::BODY_FAT.contains(value),
        "Body fat must be a percentage between 0 and 100."
    );
    let date = parse_date_or_today(date)?;
    let tx = db.write_transaction()?;
    db.log_body_fat(date, value, note)?;
    let note = measurement_note(db, "body_fat_log", date)?;
    tx.commit()?;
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
    amount_ml: i64,
    date: Option<&str>,
    undo: bool,
    json: bool,
) -> Result<()> {
    let date = parse_date_or_today(date)?;
    let tx = db.write_transaction()?;

    if undo {
        let removed = db
            .undo_last_water(date)?
            .ok_or_else(|| anyhow!("No water entry to undo on {}.", date))?;
        let total = db.water_on(date)?;
        tx.commit()?;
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
    let logged = db.water_on(date)?;
    let total = logged.saturating_add(amount_ml);
    numbers::WATER_DAY_ML
        .check(total as f64)
        .map_err(|limit| anyhow!("{limit} Already logged: {logged}ml."))?;
    db.log_water(date, i32::try_from(amount_ml)?)?;
    tx.commit()?;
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
    ensure!(
        numbers::SLEEP_HOURS.contains(hours),
        "Sleep hours must be between 0 and 24."
    );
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
    kcal: i64,
    date: Option<&str>,
    included: bool,
    json: bool,
) -> Result<()> {
    numbers::ACTIVITY_KCAL.check(kcal as f64)?;
    let date = parse_date_or_today(date)?;
    let id = db.add_activity(date, name, i32::try_from(kcal)?, included)?;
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
    let water = db.water_on(date)?;
    let sleep = db.sleep_on(date)?;
    let weight = db.weight_on(date)?;
    let entries = db.get_diary_entries(date)?;
    let activities = db.activities_on(date)?;
    let note = db.note_on(date)?;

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
                "gram_weight": e.grams().map(r1),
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
            let unit = e.serving_unit.as_deref().filter(|_| e.per_serving);
            println!(
                "    [{}] {} ({}) — {} kcal",
                e.meal,
                e.food_name,
                ui::diary::format_serving_label(e.serving_qty, unit, e.gram_weight),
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
        Some(s) => parse_date(s, "--from date")?,
    };
    let to_date = match to {
        None => today,
        Some(s) => parse_date(s, "--to date")?,
    };

    if from_date > to_date {
        return Err(anyhow!(
            "--from ({}) is after --to ({})",
            from_date,
            to_date
        ));
    }

    let entries = db.diary_entries_between(from_date, to_date)?;
    if json {
        let rows: Vec<serde_json::Value> = entries
            .iter()
            .map(|e| {
                serde_json::json!({
                    "date": e.date.to_string(),
                    "id": e.id,
                    "meal": e.meal,
                    "food_id": e.food_id,
                    "food": e.food_name,
                    "grams": e.grams(),
                    "calories": e.calories,
                    "protein": e.protein,
                    "carbs": e.carbs,
                    "fat": e.fat,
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
        written(io::stdout().write_all(&csv_text(&entries)?))?;
    }
    Ok(())
}

fn csv_text(entries: &[food::DiaryEntry]) -> Result<Vec<u8>> {
    let mut text = Vec::new();
    let mut writer = csv::Writer::from_writer(&mut text);
    writer.write_record("date,meal,food,grams,calories,protein,carbs,fat".split(','))?;
    for e in entries {
        writer.write_record([
            &e.date.to_string(),
            &food::csv_text(&e.meal).into_owned(),
            &food::csv_text(&e.food_name).into_owned(),
            &e.grams().map(|g| g.to_string()).unwrap_or_default(),
            &food::csv_value(e.calories, 1),
            &food::csv_value(e.protein, 1),
            &food::csv_value(e.carbs, 1),
            &food::csv_value(e.fat, 1),
        ])?;
    }
    writer.flush()?;
    drop(writer);
    Ok(text)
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

/// The result of every other source. In text the importers have said it.
fn report_catalog(source: &str, already_installed: bool, json: bool) -> Result<()> {
    if json {
        return print_json(serde_json::json!({
            "ok": true, "source": source, "already_installed": already_installed,
        }));
    }
    if already_installed {
        let name = match source {
            "fndds" => "USDA FNDDS",
            "off" => "Open Food Facts",
            _ => "SR Legacy",
        };
        println!("{name} is already installed.");
    }
    Ok(())
}

fn cmd_import(config: &Config, path: &Path, source: &str, json: bool) -> Result<()> {
    let db = Database::open(config.data_dir.as_ref())?;
    if source == "sr-legacy" && db.has_source("sr_legacy") {
        return report_catalog(source, true, json);
    }
    if matches!(source, "sr-legacy" | "branded" | "fndds" | "off" | "dsld") {
        ensure!(path.exists(), "Not found: {}", path.display());
        if source != "sr-legacy" {
            import::ensure_bundled(db.conn(), true)?;
        }
    }
    match source {
        "sr-legacy" => {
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
        "dsld" => return report_dsld(import::dsld::import_from_file(db.conn(), path)?, json),
        other => bail!(
            "Unknown source: {}. Available: sr-legacy, branded, fndds, off, dsld",
            other
        ),
    }
    report_catalog(source, false, json)
}

fn cmd_download(config: &Config, source: &str, json: bool) -> Result<()> {
    let db = Database::open(config.data_dir.as_ref())?;
    if matches!(
        source,
        "sr-legacy" | "branded" | "fndds" | "dsld" | "supplements"
    ) {
        import::ensure_bundled(db.conn(), true)?;
    }
    match source {
        "sr-legacy" if db.has_source("sr_legacy") => return report_catalog(source, true, json),
        "sr-legacy" => import::sr_legacy::download_and_import(db.conn())?,
        "branded" => import::branded::download_and_import(db.conn())?,
        "fndds" if import::fndds::is_installed(db.conn())? => {
            return report_catalog(source, true, json)
        }
        "fndds" => import::fndds::download_and_import(db.conn())?,
        "off" => {
            let library = Library::beside(&db, true).context("No diary folder")?;
            if library.installed()? {
                return report_catalog(source, true, json);
            }
            download_library(&library, json)?;
        }
        "dsld" => return report_dsld(import::dsld::download_and_import(db.conn())?, json),
        "supplements" => import::supplements::import_builtin(db.conn())?,
        other => bail!(
            "Unknown source: {}. Available: sr-legacy, branded, fndds, supplements, off, dsld",
            other
        ),
    }
    report_catalog(source, false, json)
}

fn download_library(library: &Library, json: bool) -> Result<()> {
    const MB: u64 = 1_000_000;
    let size = barcode_library::SIZE / MB;
    let live = !json && io::stderr().is_terminal();
    if !json {
        eprintln!("Downloading packaged foods from Open Food Facts ({size} MB)...");
    }
    let mut shown = 0;
    let done = library.download(|bytes| {
        if live && bytes / MB != shown {
            shown = bytes / MB;
            let _ = write!(io::stderr(), "\r  {shown} of {size} MB");
        }
    });
    if shown > 0 {
        eprintln!();
    }
    done.context("Failed to download Open Food Facts. Try again.")?;
    if !json {
        eprintln!("Packaged foods are ready.");
    }
    Ok(())
}

fn cmd_sources(config: &Config, json: bool) -> Result<()> {
    let db = Database::open(config.data_dir.as_ref())?;
    import::ensure_bundled(db.conn(), json)?;
    let mut sources = db.list_sources()?;
    let library = Library::listed(&db);
    let packaged = library.is_some();
    sources.extend(library);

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
        ("off", "Open Food Facts (~520K)", "nutriterm download off"),
        (
            "supplements",
            "Built-in Supplements (~200)",
            "nutriterm download supplements",
        ),
        (
            "dsld",
            "NIH DSLD Supplements (~64K)",
            "nutriterm download dsld",
        ),
    ];
    for (code, name, cmd) in &available {
        let db_code = code.replace("-", "_");
        let here = imported.contains(&db_code) || packaged && *code == "off";
        if !here {
            println!("  {:<12} {:<30} {}", code, name, cmd);
        }
    }
    Ok(())
}

/// Import the same CSV folders supported by desktop.
fn cmd_import_user_data(
    db: &mut Database,
    path: &std::path::Path,
    source: Option<&str>,
    mode: &str,
    weight_unit: Option<&str>,
    dry_run: bool,
    json: bool,
) -> Result<()> {
    use import_csv::{parse_import, persist::run_import, persist::ImportMode, ImportSource};

    let files = import_csv::read_folder(path)?;
    let resolved_source: ImportSource = match source {
        Some(name) => serde_json::from_value(serde_json::json!(name.to_ascii_lowercase()))
            .with_context(|| format!("Unknown source '{name}'. See nutriterm import-data --help."))?,
        None => import_csv::detect_export(&files).context(
            "Could not detect a single CSV source. Use a separate folder per export or --source csv for a custom spreadsheet."
        )?,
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

    let mut parsed = parse_import(resolved_source, files);
    match weight_unit {
        Some(unit) => parsed.read_weights(unit == "kg"),
        None => import_csv::persist::expect_weight_unit(db, &mut parsed)?,
    }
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
            "source": resolved_source,
            "dry_run": dry_run,
            "counts": result.counts,
            "parsed": result.parsed,
            "replaced": result.replaced,
            "kept": result.kept,
            "legacy_batches": result.legacy,
            "differing_skipped": result.differing_skipped,
            "weight_unit": parsed.weights_read().map(|(unit, _)| unit),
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
    println!("Source: {resolved_source:?}");
    println!(
        "{:<20} {:>8} {:>8} {:>8} {:>8}",
        "Category", "Parsed", "Written", "Skipped", "Replaced"
    );
    type Count = fn(&import_csv::persist::PersistCounts) -> usize;
    let categories: [(&str, Count); 7] = [
        ("Custom foods", |c| c.custom_foods),
        ("Diary entries", |c| c.diary_entries),
        ("Daily meals", |c| c.daily_meals),
        ("Weight entries", |c| c.weight_log),
        ("Body fat entries", |c| c.body_fat_log),
        ("Activities", |c| c.activity_entries),
        ("Daily notes", |c| c.daily_notes),
    ];
    for (category, count) in categories {
        let (parsed, written) = (count(&result.parsed), count(&result.counts));
        let kept = match count(&result.kept) {
            0 => String::new(),
            1 => "  kept 1 corrected row".to_owned(),
            rows => format!("  kept {rows} corrected rows"),
        };
        println!(
            "{category:<20} {parsed:>8} {written:>8} {:>8} {:>8}{kept}",
            parsed.saturating_sub(written),
            count(&result.replaced)
        );
    }
    if let Some((unit, text)) = parsed.weights_read() {
        let other = if unit == "lb" { "kg" } else { "lb" };
        println!("{text}. If that's wrong, use --weight-unit {other}.");
    }
    for h in &parsed.unknown_headers {
        println!("  ! {} — ignored columns: {}", h.file, h.headers.join(", "));
    }
    if !parsed.files_skipped.is_empty() {
        let names: Vec<_> = parsed.files_skipped.iter().map(|s| &*s.file).collect();
        let files = if names.len() == 1 { "file" } else { "files" };
        println!("  ! {} {files} skipped: {}", names.len(), names.join(", "));
    }
    if result.differing_skipped > 0 {
        println!(
            "  ! {} previously imported entries differ. Skip mode keeps the saved values.",
            result.differing_skipped
        );
        if resolved_source != ImportSource::Csv {
            println!(
                "{}",
                if result.synced {
                    "Another computer imported them. Replace them there."
                } else {
                    "Back up and preview --mode replace before changing them."
                }
            );
        }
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
    let per_serving = food::per_serving(&portions);

    if json {
        let amounts = nutrients.iter().map(|n| {
            serde_json::json!({
                "nutrient_id": n.nutrient_id,
                "nutrient_name": n.nutrient_name,
                "alias": crate::nutrition::nutrient_alias(n.nutrient_id),
                "unit": n.unit,
                "amount": r2(n.amount),
            })
        });
        let amounts = Some(amounts.collect::<Vec<_>>());
        let out = serde_json::json!({
            "schema_version": SCHEMA_VERSION,
            "id": food.id,
            "description": food.description,
            "category": food.category,
            "is_custom": food.is_custom,
            "is_recipe": food.is_recipe,
            "nutrients_per_100g": amounts.as_ref().filter(|_| !per_serving),
            "nutrients_per_serving": amounts.as_ref().filter(|_| per_serving),
            "portions": portions.iter().map(|p| serde_json::json!({
                "description": p.description,
                "gram_weight": (!per_serving).then(|| r1(p.gram_weight)),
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
            if per_serving {
                println!("    {desc}");
            } else {
                println!("    {:<20} {:.1}g", desc, p.gram_weight);
            }
        }
    }
    let basis = if per_serving { "serving" } else { "100g" };
    println!("\n  Nutrients (per {basis}):");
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
    kcal: Option<i64>,
    included_override: Option<bool>,
    json: bool,
) -> Result<()> {
    if name.is_none() && kcal.is_none() && included_override.is_none() {
        return Err(anyhow!(
            "Nothing to change. Pass --name, --kcal, --include, or --exclude."
        ));
    }

    let tx = db.write_transaction()?;
    let old = activity_with_id(db, id)?;
    let new_name = name.unwrap_or(&old.name).to_string();
    let new_kcal = match kcal {
        Some(kcal) => {
            numbers::ACTIVITY_KCAL.check(kcal as f64)?;
            i32::try_from(kcal)?
        }
        None => old.kcal,
    };
    let new_included = included_override.unwrap_or(old.included);

    db.update_activity(id, &new_name, new_kcal, new_included)?;
    tx.commit()?;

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
                            "id": t.id, "name": t.name, "kind": t.kind,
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
                        "{:>3}  {:<4}  {:<24} {:>3} entr{}{}",
                        t.id,
                        t.kind,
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
            let Some(template) = db.list_day_templates()?.into_iter().find(|t| t.id == id) else {
                bail!("no template with id {} (see `nutriterm template list`)", id);
            };
            if replace && template.kind != "day" {
                bail!(
                    "Meal templates only add entries. Omit --replace to keep the rest of the day."
                );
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
                if e.is::<rusqlite::Error>() {
                    return e;
                }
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
            let source = parse_date(&from, "date")?;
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
            let source = parse_date(&from, "source date")?;
            let target = parse_date(&to, "target date")?;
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
            let name = name.trim();
            let added = db.add_daily_meal(date, name)?;
            if json {
                print_json(serde_json::json!({
                    "ok": true, "added": added, "date": date.to_string(), "name": name,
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
            let (old, new) = (old.trim(), new.trim());
            let renamed = db.rename_daily_meal(date, old, new)?;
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
        MealsAction::Reorder { order, meals, date } => {
            let date = parse_date_or_today(date.as_deref())?;
            let meals: Vec<String> = order
                .iter()
                .flat_map(|order| order.split(','))
                .chain(meals.iter().map(String::as_str))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if meals.is_empty() {
                return Err(anyhow!("Order list must be non-empty."));
            }
            let tx = db.write_transaction()?;
            let mut expected = db.get_daily_meals(date)?;
            let mut proposed = meals.clone();
            expected.sort();
            proposed.sort();
            if expected != proposed {
                bail!("Include each of the day's meals exactly once. See `nutriterm meals list`.");
            }
            db.set_daily_meal_order(date, &meals)?;
            tx.commit()?;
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
            let mut parsed: Vec<(i64, f64)> = Vec::with_capacity(ingredients.len());
            for raw in &ingredients {
                let (id_str, grams_str) = raw
                    .split_once(':')
                    .ok_or_else(|| anyhow!("Bad --ingredient '{}': expected FOOD_ID:GRAMS", raw))?;
                let food_id: i64 = id_str
                    .trim()
                    .parse()
                    .with_context(|| format!("invalid food id in '{}'", raw))?;
                let grams = within(numbers::GRAMS)(grams_str)
                    .map_err(|e| anyhow!("--ingredient '{raw}': {e}"))?;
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
                if food::per_serving(&db.get_food_portions(food_id)?) {
                    bail!("--ingredient '{raw}': this food has no weight.");
                }
                parsed.push((food_id, grams));
            }
            let total: f64 = parsed.iter().map(|(_, grams)| grams).sum();
            for (what, grams) in [("Recipe", total), ("One serving", total / servings)] {
                numbers::GRAMS
                    .check(grams)
                    .map_err(|limit| anyhow!("{what}: {limit}"))?;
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

/// Barcodes that aren't in the diary are looked up online only if that switch
/// is on in Options, as in the app.
fn cmd_mcp(config: &Config, read_only: bool) -> Result<()> {
    let dir = Database::resolve_data_dir(config.data_dir.as_ref());
    let db = Database::open(config.data_dir.as_ref())?;
    let library = Library::beside(&db, false).map(Arc::new);
    let look_up = mcp::packages(library, move |code| {
        let args = serde_json::json!([code, "always"]);
        food_facts::Client::Terminal.call(&dir, "barcodeOnlineLookup", &args)
    });
    let today = || chrono::Local::now().date_naive();
    let tools = mcp::Tools::new(db, !read_only, today, look_up)?;
    written(mcp::stdio::serve(tools, io::stdin().lock(), io::stdout()))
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
        "trend_metrics": ["calories", "protein", "carbs", "fat", "water", "weight", "sleep"],
    }))?;
    Ok(())
}

/// Never opens the diary itself, which may be the damaged one.
fn cmd_backups(dir: &Path, json: bool) -> Result<()> {
    let days = backups::days(dir);
    let found = days.iter().map(|day| {
        let folder = backups::folder(dir, *day);
        let entries = backups::inspect(&folder).map(|copy| copy.entries).ok();
        (day, folder, entries)
    });
    if json {
        let backups: Vec<_> = found
            .map(|(date, path, entries)| serde_json::json!({"date": date, "entries": entries, "path": path}))
            .collect();
        return print_json(serde_json::json!({ "backups": backups }));
    }
    if days.is_empty() {
        println!("No automatic backups in {}.", dir.display());
        return Ok(());
    }
    for (date, _, entries) in found {
        match entries {
            Some(entries) => println!("  {date}  {entries} food entries"),
            None => println!("  {date}  can't be read"),
        }
    }
    println!("Restore one with: nutriterm restore {} NEW-FOLDER", days[0]);
    Ok(())
}

fn cmd_restore(dir: &Path, backup: &str, directory: &Path, json: bool) -> Result<()> {
    let day = backup.parse().ok().map(|day| backups::folder(dir, day));
    let folder = day.unwrap_or_else(|| backup.into());
    ensure!(
        folder.is_dir(),
        "No backup {backup}. List them with: nutriterm restore"
    );
    let path = backups::restore_to(&backups::inspect(&folder)?, directory)?;
    let config = path.join("restore.toml");
    if json {
        return print_json(serde_json::json!({"ok": true, "path": path, "config": config}));
    }
    println!(
        "Restored to {}. Your current diary hasn't changed.",
        path.display()
    );
    println!("Open it with: nutriterm --config \"{}\"", config.display());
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
            barcode,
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
            let id = db.insert_labelled_food(&name, nutrients, serving, barcode.as_deref())?;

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
            let given = age.is_some()
                || sex.is_some()
                || height_cm.is_some()
                || activity.is_some()
                || weight_goal_kg_per_week.is_some()
                || calorie_target.is_some()
                || nutrition_mode.is_some()
                || protein_pct.is_some()
                || carbs_pct.is_some()
                || fat_pct.is_some()
                || additional_activity_kcal.is_some()
                || tef
                || no_tef;
            ensure!(given, "Nothing to change. Pass at least one option.");
            let tx = db.write_transaction()?;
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
                ensure!(
                    numbers::HEIGHT_CM.contains(v),
                    "--height-cm must be between 40 and 300"
                );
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
                if calorie_target.is_some_and(|v| v > 0) && lower != "custom" {
                    return Err(anyhow!(
                        "Use --calorie-target with --activity custom or omit --activity."
                    ));
                }
                p.activity_level = Some(lower);
            }
            if let Some(v) = weight_goal_kg_per_week {
                ensure!(
                    numbers::WEEKLY_GOAL_KG.contains(v),
                    "--weight-goal must be between -2.0 and 2.0 kg/week"
                );
                p.weight_goal_kg_per_week = Some(v);
            }
            if let Some(v) = calorie_target {
                if v > 0 {
                    p.activity_level = Some("custom".to_string());
                }
                p.calorie_target = (v > 0).then_some(v);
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
                for (given, share) in [
                    (protein_pct, &mut p.protein_pct),
                    (carbs_pct, &mut p.carbs_pct),
                    (fat_pct, &mut p.fat_pct),
                ] {
                    let percent = given.unwrap_or_else(|| i64::from(*share));
                    ensure!(
                        numbers::MACRO_PERCENT.contains(percent as f64),
                        "Each macro percentage must be between 0 and 100"
                    );
                    *share = i32::try_from(percent)?;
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
            tx.commit()?;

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
            let mut rows = db.all_settings()?;
            // Unsaved notes of the terminal app and marks of the web host.
            let own = ["note_draft/", "web_request/"];
            rows.retain(|(key, _)| !own.iter().any(|prefix| key.starts_with(prefix)));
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
            let v = db.setting(&key)?;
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
            let deleted = db.delete_setting(&key)?;
            if json {
                let out = serde_json::json!({ "ok": true, "key": key, "deleted": deleted });
                print_json(out)?;
            } else if deleted {
                println!("Deleted {}.", key);
            } else {
                println!("{key} isn't set.");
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
            let water = nutrient_id == nutrition::WATER_METRIC_ID;
            if water && (ul.is_some() || !rda.is_some_and(|ml| ml.fract() == 0.0 && ml > 0.0)) {
                return Err(anyhow!(
                    "Water requires --rda in whole milliliters above zero and has no --ul."
                ));
            }
            let limit = if water {
                numbers::WATER_TARGET_ML
            } else {
                numbers::NUTRIENT_TARGET
            };
            for value in [rda, ul].into_iter().flatten() {
                limit.check(value)?;
            }
            // An installed catalog can know more nutrients than `schema` lists.
            let known = water
                || nutrition::ALL_TRACKED_NUTRIENTS.contains(&nutrient_id)
                || db.conn().query_row(
                    "SELECT EXISTS(SELECT 1 FROM nutrients WHERE id = ?1)",
                    [nutrient_id],
                    |row| row.get(0),
                )?;
            ensure!(
                known,
                "Unknown nutrient id {nutrient_id}. See `nutriterm schema`."
            );
            let tx = db.write_transaction()?;
            let (old_rda, old_ul) = db.custom_target(nutrient_id)?.unwrap_or_default();
            let rda = rda.or(old_rda);
            let ul = ul.or(old_ul);
            db.save_target(nutrient_id, rda, ul)?;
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
                let values: Vec<String> = [("rda", rda), ("ul", ul)]
                    .into_iter()
                    .filter_map(|(name, value)| Some(format!("{name} {}", value?)))
                    .collect();
                println!(
                    "Set target for nutrient {nutrient_id} ({})",
                    values.join(", ")
                );
            }
            Ok(())
        }
        TargetsAction::Reset { nutrient_id, all } => {
            if all {
                let tx = db.write_transaction()?;
                ensure!(
                    db.delete_all_custom_targets(),
                    "Failed to reset custom nutrient targets"
                );
                tx.commit()?;
                if json {
                    print_json(serde_json::json!({"ok": true, "reset_all": true}))?;
                } else {
                    println!("Reset all custom nutrient targets.");
                }
                return Ok(());
            }
            let id = nutrient_id
                .ok_or_else(|| anyhow!("Pass a nutrient id, or --all to reset everything."))?;
            let reset = db.clear_target(id)?;
            if json {
                print_json(serde_json::json!({
                    "ok": true,
                    "nutrient_id": id,
                    "reset": reset,
                }))?;
            } else if reset {
                println!("Reset target for nutrient {}.", id);
            } else {
                println!("Nutrient {id} has no custom target.");
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_printed_config_path_is_quoted_for_a_shell() {
        let same = |path: &str| same_config(Some(Path::new(path)));
        assert_eq!(same_config(None), "");
        assert_eq!(same("/tmp/a-b_2.toml"), " --config /tmp/a-b_2.toml");
        assert_eq!(same("/tmp/a b.toml"), " --config '/tmp/a b.toml'");
        assert_eq!(same("/tmp/a's $1"), r" --config '/tmp/a'\''s $1'");
    }
}
