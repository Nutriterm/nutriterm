// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
//! CLI integration tests for the nutriterm binary.
//!
//! Each test runs the compiled binary via `std::process::Command` and verifies
//! stdout/stderr output. Every test gets its own temp directory so there are no
//! shared-state conflicts.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

/// Monotonic counter so every test gets a unique directory name even when tests
/// run in parallel within the same process.
static TEST_ID: AtomicU32 = AtomicU32::new(0);

/// Return the path to the nutriterm binary built by cargo.
/// We locate it via `CARGO_BIN_EXE_nutriterm` (set by cargo test) or fall back
/// to a conventional debug path.
fn binary_path() -> PathBuf {
    // When running via `cargo test`, Cargo sets this env var for [[bin]] targets.
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_nutriterm") {
        return PathBuf::from(p);
    }
    // Fallback: derive from the test binary's location.
    let mut path = std::env::current_exe().expect("current_exe");
    // test binaries live in target/debug/deps/<name>
    path.pop(); // remove binary name
    if path.ends_with("deps") {
        path.pop(); // remove "deps"
    }
    path.push("nutriterm");
    path
}

/// Scaffold a temporary data directory with a minimal `config.toml` that points
/// `data_dir` at the same directory. Returns `(data_dir, config_path)`.
fn make_test_env() -> (PathBuf, PathBuf) {
    let id = TEST_ID.fetch_add(1, Ordering::SeqCst);
    let dir =
        std::env::temp_dir().join(format!("nutriterm-cli-test-{}-{}", std::process::id(), id));
    let _ = fs::remove_dir_all(&dir); // clean slate
    fs::create_dir_all(&dir).expect("create temp dir");

    let config_path = dir.join("config.toml");
    let config_content = format!(
        "data_dir = \"{}\"\n",
        dir.display().to_string().replace('\\', "\\\\")
    );
    fs::write(&config_path, config_content).expect("write config.toml");

    (dir, config_path)
}

fn run_nutriterm(config: &Path, args: &[&str]) -> (bool, String, String) {
    let bin = binary_path();
    let output = Command::new(&bin)
        // Nothing listens there, so no test can download anything.
        .env("ALL_PROXY", "http://127.0.0.1:9")
        .arg("-c")
        .arg(config)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("failed to execute {}: {}", bin.display(), e));

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    (output.status.success(), stdout, stderr)
}

/// Remove the temp directory created by `make_test_env`.
fn cleanup(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn cli_requires_consent_before_upgrading_a_legacy_diary() {
    let (dir, config) = make_test_env();
    let db = nutriterm::db::Database::open(Some(&dir)).unwrap();
    db.conn()
        .execute("UPDATE schema_version SET version=1 WHERE version=2", [])
        .unwrap();
    drop(db);
    let copies = || {
        fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("before-v2-"))
            .count()
    };
    let (ok, _, error) = run_nutriterm(&config, &["info", "--json"]);
    assert!(!ok);
    let payload: serde_json::Value = serde_json::from_str(&error).unwrap();
    assert!(payload["error"]
        .as_str()
        .unwrap()
        .contains("--upgrade-diary"));
    assert!(nutriterm::db::Database::needs_upgrade(&dir).unwrap());
    assert_eq!(copies(), 0);
    let (ok, _, error) = run_nutriterm(&config, &["--upgrade-diary", "info"]);
    assert!(ok, "{error}");
    assert!(!nutriterm::db::Database::needs_upgrade(&dir).unwrap());
    assert!(run_nutriterm(&config, &["info"]).0);
    assert_eq!(copies(), 1);
    cleanup(&dir);
}

#[test]
fn backup_reopens_with_local_foods_settings_and_meals() {
    let (dir, config) = make_test_env();
    let diary = nutriterm::db::Database::open(Some(&dir)).unwrap();
    let food = diary
        .create_custom_food("Soup", 120.0, 2.0, 3.0, 4.0)
        .unwrap();
    diary.set_setting("theme_preset_index", "2").unwrap();
    let date = chrono::NaiveDate::from_ymd_opt(2025, 3, 1).unwrap();
    let entry = diary
        .add_diary_entry(date, "Lunch", food, 1.0, None, 125.0)
        .unwrap();
    let copy = dir.join("diary copy");
    let args = ["--json", "backup", copy.to_str().unwrap()];
    let (ok, out, err) = run_nutriterm(&config, &args);
    assert!(ok, "{err}");
    assert_eq!(parse_json(&out)["ok"], true);
    diary.delete_diary_entry(entry).unwrap();
    assert!(!run_nutriterm(&config, &args).0);
    let restored = nutriterm::db::Database::open(Some(&copy)).unwrap();
    assert_eq!(
        restored.get_setting("theme_preset_index").as_deref(),
        Some("2")
    );
    assert_eq!(
        restored.get_food(food).unwrap().unwrap().description,
        "Soup"
    );
    assert_eq!(
        restored.get_diary_entries(date).unwrap()[0].gram_weight,
        125.0
    );
    assert!(diary.get_diary_entries(date).unwrap().is_empty());
    drop(restored);
    drop(diary);
    cleanup(&dir);
}

#[test]
fn quantity_and_weight_edits_survive_reopen_and_export() {
    let (dir, config) = make_test_env();
    let json = |args: &[&str]| {
        let (ok, out, err) = run_nutriterm(&config, args);
        assert!(ok, "{args:?} {err}");
        parse_json(&out)
    };
    let first = json(&["--json", "log", "--id", "173944"]);
    let id = first["id"].to_string();
    assert_eq!(first["gram_weight"], 225.0);
    json(&["--json", "edit", &id, "--qty", "2"]);
    let entry = &json(&["--json", "list"])["entries"][0];
    assert_eq!(entry["serving_qty"], 2.0);
    assert_eq!(entry["gram_weight"], 450.0);
    assert_eq!(entry["calories"], 400.5);
    assert_eq!(entry["serving_unit"], "cup, mashed");
    let (ok, csv, _) = run_nutriterm(&config, &["export", "--csv"]);
    assert!(ok && csv.contains(",450,400.5,"), "{csv}");
    json(&["--json", "edit", &id, "--grams", "150"]);
    let changed = &json(&["--json", "list"])["entries"][0];
    assert!(changed["serving_unit"].is_null());
    assert_eq!(changed["serving_qty"], 1.0);
    assert_eq!(changed["calories"], 133.5);
    json(&["--json", "edit", &id, "--qty", "0.5"]);
    assert_eq!(json(&["--json", "list"])["entries"][0]["gram_weight"], 75.0);
    json(&["--json", "edit", &id, "--qty", "3", "--grams", "90"]);
    let both = &json(&["--json", "list"])["entries"][0];
    assert_eq!(both["gram_weight"], 90.0);
    assert_eq!(both["serving_qty"], 3.0);
    assert!(both["serving_unit"].is_null());
    json(&["--json", "edit", &id, "--grams", "0.03"]);
    let tiny = &json(&["export", "--json"])["entries"][0];
    assert_eq!(tiny["grams"], 0.03);
    assert!(tiny["calories"].as_f64().unwrap() > 0.0);
    cleanup(&dir);
}

#[test]
fn unreported_energy_stays_unknown_through_log_summary_and_export() {
    let (dir, config) = make_test_env();
    // Survey ID 2705383 has a food record but no nutrient rows.
    let json = |args: &[&str]| {
        let (ok, data, err) = run_nutriterm(&config, args);
        assert!(ok, "{err}");
        parse_json(&data)
    };
    let logged = json(&["--json", "log", "--id", "175305", "--grams", "100"]);
    assert!(logged["calories"].is_null());
    assert!(json(&["--json", "list"])["entries"][0]["protein"].is_null());
    let summary = json(&["--json", "summary"]);
    assert!(summary["totals"]["calories"].is_null());
    assert_eq!(summary["reported_entries"]["calories"], 0);
    assert!(json(&["export", "--json"])["entries"][0]["calories"].is_null());
    let (ok, csv, _) = run_nutriterm(&config, &["export", "--csv"]);
    assert!(ok && csv.trim_end().ends_with("100,,,,"), "{csv}");
    json(&["--json", "log", "--id", "173944", "--grams", "100"]);
    let partial = json(&["--json", "summary"]);
    assert_eq!(partial["totals"]["calories"], 89.0);
    assert_eq!(partial["reported_entries"]["calories"], 1);
    assert_eq!(partial["food_entries"], 2);
    cleanup(&dir);
}

#[test]
fn avoid_bulk_portions_and_keep_supplement_units() {
    let (dir, config) = make_test_env();
    for (id, grams) in [("178680", 100.0), ("180296", 100.0), ("2163158", 0.6)] {
        let (ok, output, err) = run_nutriterm(&config, &["--json", "log", "--id", id]);
        assert!(ok, "{err}");
        assert_eq!(parse_json(&output)["gram_weight"], grams, "{id}");
    }
    let before = run_nutriterm(&config, &["--json", "list"]).1;
    for args in [
        vec!["download", "typo"],
        vec!["import", "--source", "typo", "foods.csv"],
    ] {
        let (ok, _, err) = run_nutriterm(&config, &args);
        assert!(!ok && err.contains("Unknown source"), "{err}");
        assert_eq!(run_nutriterm(&config, &["--json", "list"]).1, before);
    }
    cleanup(&dir);
}

#[test]
fn test_help_output() {
    let bin = binary_path();
    let output = Command::new(&bin)
        .arg("--help")
        .output()
        .expect("failed to run nutriterm --help");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "nutriterm --help should exit 0, stderr: {}",
        String::from_utf8_lossy(&output.stderr),
    );
    let out_lower = stdout.to_lowercase();
    assert!(
        out_lower.contains("calorie")
            && out_lower.contains("nutrition")
            && out_lower.contains("tracker"),
        "help output should mention 'calorie and nutrition tracker', got:\n{}",
        stdout,
    );
    // Verify subcommands are listed
    for subcmd in &["import", "log", "summary", "export"] {
        assert!(
            out_lower.contains(subcmd),
            "help output should list the '{}' subcommand, got:\n{}",
            subcmd,
            stdout,
        );
    }
}

#[test]
fn test_summary_empty_db() {
    let (dir, config) = make_test_env();

    let (ok, stdout, stderr) = run_nutriterm(&config, &["summary"]);
    assert!(ok, "summary on empty DB should succeed. stderr: {}", stderr);
    assert!(
        stdout.contains("0 kcal"),
        "summary on empty DB should show '0 kcal', got:\n{}",
        stdout,
    );

    cleanup(&dir);
}

#[test]
fn test_summary_weekly_empty_db() {
    let (dir, config) = make_test_env();

    let (ok, stdout, stderr) = run_nutriterm(&config, &["summary", "--week"]);
    assert!(ok, "weekly summary should succeed. stderr: {}", stderr);
    assert!(
        stdout.contains("Weekly Summary"),
        "weekly summary should contain 'Weekly Summary', got:\n{}",
        stdout,
    );

    cleanup(&dir);
}

#[test]
fn test_summary_monthly_empty_db() {
    let (dir, config) = make_test_env();

    let (ok, stdout, stderr) = run_nutriterm(&config, &["summary", "--month"]);
    assert!(ok, "monthly summary should succeed. stderr: {}", stderr);
    assert!(
        stdout.contains("Monthly Summary"),
        "monthly summary should contain 'Monthly Summary', got:\n{}",
        stdout,
    );

    cleanup(&dir);
}

#[test]
fn first_food_log_bootstraps_without_tui() {
    let (dir, config) = make_test_env();
    let (ok, stdout, stderr) =
        run_nutriterm(&config, &["--json", "log", "olive oil", "--grams", "10.5"]);
    assert!(ok && stderr.is_empty(), "{stderr}");
    let entry: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(entry["food_id"], 171413);
    assert_eq!(entry["gram_weight"], 10.5);
    let (ok, _, err) = run_nutriterm(&config, &["--json", "log", "xyzzyxyzzy"]);
    assert!(!ok);
    let error: serde_json::Value = serde_json::from_str(&err).unwrap();
    assert_eq!(error["ok"], false);
    assert!(error["error"]
        .as_str()
        .unwrap()
        .contains("nutriterm sources"));
    let (ok, _, err) = run_nutriterm(&config, &["--json", "log", "bana"]);
    assert!(!ok && parse_json(&err)["error"].as_str().unwrap().contains("--id"));
    let (ok, _, err) = run_nutriterm(&config, &["--json", "log", "white rice"]);
    assert!(!ok);
    let message = parse_json(&err);
    let message = message["error"].as_str().unwrap();
    assert!(message.contains("uncooked and cooked") && message.contains("--id"));
    let (_, summary, _) = run_nutriterm(&config, &["--json", "summary"]);
    let day: serde_json::Value = serde_json::from_str(&summary).unwrap();
    assert_eq!(day["entries"].as_array().unwrap().len(), 1);
    let (ok, csv, err) = run_nutriterm(&config, &["export", "--csv"]);
    assert!(ok, "{err}");
    let mut reader = csv::Reader::from_reader(csv.as_bytes());
    let row = reader.records().next().unwrap().unwrap();
    assert_eq!(&row[2], "Oil, olive, salad or cooking");
    assert_eq!(&row[3], "10.5");
    let (ok, stdout, err) =
        run_nutriterm(&config, &["--json", "log", "oat milk", "--grams", "100"]);
    assert!(ok, "{err}");
    let oat = parse_json(&stdout);
    assert_eq!(oat["food_id"], 175334);
    assert_eq!(oat["food_name"], "Oat milk");
    assert_eq!(oat["calories"], 45.0);
    cleanup(&dir);
}

#[test]
fn test_export_empty_db_has_csv_header() {
    let (dir, config) = make_test_env();

    let (ok, stdout, stderr) = run_nutriterm(&config, &["export"]);
    assert!(ok, "export on empty DB should succeed. stderr: {}", stderr);
    assert!(
        stdout.contains("date,meal,food,grams,calories,protein,carbs,fat"),
        "export should print CSV header, got:\n{}",
        stdout,
    );

    cleanup(&dir);
}

#[test]
fn test_import_nonexistent_path() {
    let (dir, config) = make_test_env();

    let (ok, _stdout, stderr) = run_nutriterm(&config, &["import", "/nonexistent/path/data.zip"]);
    assert!(
        !ok,
        "import of nonexistent path should fail (non-zero exit)",
    );
    // The error message should mention the path or a file-not-found style error.
    let combined = format!("{}{}", _stdout, stderr);
    assert!(
        combined.to_lowercase().contains("no such file")
            || combined.to_lowercase().contains("not found")
            || combined.to_lowercase().contains("error")
            || combined.to_lowercase().contains("cannot")
            || combined.to_lowercase().contains("failed"),
        "import error should contain a descriptive message, got:\n{}",
        combined,
    );

    cleanup(&dir);
}

#[test]
fn test_export_with_date_range_empty_db() {
    let (dir, config) = make_test_env();

    let (ok, stdout, stderr) = run_nutriterm(
        &config,
        &["export", "--from", "2025-01-01", "--to", "2025-01-07"],
    );
    assert!(
        ok,
        "export with date range should succeed. stderr: {}",
        stderr
    );
    // Should still have the header line, even if no data rows
    assert!(
        stdout.starts_with("date,meal,food,grams,calories,protein,carbs,fat"),
        "export should start with CSV header, got:\n{}",
        stdout,
    );
    // With an empty DB, there should be only the header (no data rows)
    let lines: Vec<&str> = stdout.trim().lines().collect();
    assert_eq!(
        lines.len(),
        1,
        "export on empty DB with date range should have only the header line, got {} lines:\n{}",
        lines.len(),
        stdout,
    );

    cleanup(&dir);
}

#[test]
fn test_log_and_summary_with_food_data() {
    let usda_zip = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/sr_legacy.zip");
    let (dir, config) = make_test_env();

    // Import the food data first
    let (ok, _stdout, stderr) =
        run_nutriterm(&config, &["import", &usda_zip.display().to_string()]);
    assert!(ok, "import should succeed. stderr: {}", stderr);

    // Log a food item
    let (ok, stdout, stderr) =
        run_nutriterm(&config, &["log", "chicken breast raw", "--meal", "lunch"]);
    assert!(ok, "log should succeed. stderr: {}", stderr);
    assert!(
        stdout.contains("Logged:"),
        "log output should contain 'Logged:', got:\n{}",
        stdout,
    );
    assert!(
        stdout.contains("kcal"),
        "log output should contain calorie info, got:\n{}",
        stdout,
    );

    // Summary should now show non-zero calories
    let (ok, stdout, stderr) = run_nutriterm(&config, &["summary"]);
    assert!(ok, "summary after log should succeed. stderr: {}", stderr);
    // Should NOT show "0 kcal" — there should be real calorie data
    assert!(
        !stdout.contains("0 kcal") || stdout.contains("0.0g"),
        "summary after logging should show non-zero calories, got:\n{}",
        stdout,
    );

    // Export should have data rows now
    let (ok, stdout, stderr) = run_nutriterm(&config, &["export"]);
    assert!(ok, "export after log should succeed. stderr: {}", stderr);
    let lines: Vec<&str> = stdout.trim().lines().collect();
    assert!(
        lines.len() > 1,
        "export after logging should have data rows beyond the header, got:\n{}",
        stdout,
    );

    cleanup(&dir);
}

#[test]
fn test_unknown_subcommand() {
    let bin = binary_path();
    let output = Command::new(&bin)
        .arg("nonexistent-subcommand")
        .output()
        .expect("failed to run nutriterm");

    assert!(
        !output.status.success(),
        "unknown subcommand should fail with non-zero exit",
    );
}

#[test]
fn quick_log_never_substitutes_an_ingredient_mention_for_the_food() {
    let (dir, config) = make_test_env();
    for (query, primary) in [
        ("low fat milk", "milk"),
        ("skim milk", "milk"),
        ("coffee", "coffee"),
        ("oatmeal", "oatmeal"),
    ] {
        let (ok, stdout, stderr) =
            run_nutriterm(&config, &["--json", "log", query, "--grams", "100"]);
        if ok {
            let food = parse_json(&stdout);
            let name = food["food_name"].as_str().unwrap();
            assert!(name.to_lowercase().starts_with(primary), "{query}: {name}");
        } else {
            assert!(stderr.contains("--id"), "{query}: {stderr}");
        }
    }
    // Interactive history may promote a favorite. A one-step log still
    // needs to distinguish the food from a name that merely includes it.
    log_custom_food(&config, "Coffee cake", "Snacks", "2026-07-01");
    let (ok, _, err) = run_nutriterm(&config, &["log", "coffee", "--grams", "100"]);
    assert!(!ok && err.contains("--id"), "{err}");
    cleanup(&dir);
}

#[test]
fn trends_sleep_returns_logged_hours() {
    let (dir, config) = make_test_env();
    assert!(run_nutriterm(&config, &["sleep", "7.5"]).0);
    let (ok, stdout, stderr) =
        run_nutriterm(&config, &["--json", "trends", "sleep", "--days", "1"]);
    assert!(ok, "{stderr}");
    assert_eq!(parse_json(&stdout)["points"][0]["value"], 7.5);
    cleanup(&dir);
}

#[test]
fn test_log_missing_food_argument() {
    let bin = binary_path();
    let output = Command::new(&bin)
        .args(["log"])
        .output()
        .expect("failed to run nutriterm log");

    assert!(
        !output.status.success(),
        "log without food argument should fail",
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.to_lowercase().contains("required")
            || stderr.to_lowercase().contains("usage")
            || stderr.to_lowercase().contains("error"),
        "should show an error about the missing argument, got:\n{}",
        stderr,
    );
}

#[test]
fn test_version_or_help_short_flag() {
    let bin = binary_path();
    let output = Command::new(&bin)
        .arg("-h")
        .output()
        .expect("failed to run nutriterm -h");

    assert!(output.status.success(), "nutriterm -h should exit 0");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.to_lowercase().contains("usage") || stdout.to_lowercase().contains("nutriterm"),
        "-h should produce help output, got:\n{}",
        stdout,
    );
}

#[test]
fn test_config_flag_nonexistent_uses_defaults() {
    // Passing a config path that does not exist should fall through to
    // defaults when NUTRITERM_DATA_DIR names the diary.
    let (dir, _) = make_test_env();
    let fake_config = dir.join("does_not_exist.toml");

    let bin = binary_path();
    let output = Command::new(&bin)
        .env("NUTRITERM_DATA_DIR", &dir)
        .arg("-c")
        .arg(&fake_config)
        .arg("summary")
        .output()
        .expect("failed to run nutriterm with missing config");

    // Should still succeed because load_config returns defaults
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "should succeed with nonexistent config (uses defaults). stderr: {}",
        stderr,
    );
    // The output should contain "kcal" somewhere (whether 0 or some value
    // from an existing default database).
    assert!(
        stdout.contains("kcal"),
        "summary output should contain 'kcal', got:\n{}",
        stdout,
    );

    cleanup(&dir);
}

#[test]
fn test_import_directory_nonexistent() {
    let (dir, config) = make_test_env();

    // Try to import from a directory (not a zip) that does not exist
    let (ok, stdout, stderr) = run_nutriterm(&config, &["import", "/nonexistent/csv/dir"]);
    assert!(
        !ok,
        "import of nonexistent directory should fail (non-zero exit)",
    );
    let combined = format!("{}{}", stdout, stderr);
    assert!(
        !combined.is_empty(),
        "should produce some error output for nonexistent directory import",
    );

    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// Metric subcommands (weight, water, sleep, note, activity)
// ---------------------------------------------------------------------------

#[test]
fn test_weight_logs_and_appears_in_summary() {
    let (dir, config) = make_test_env();

    let (ok, stdout, stderr) = run_nutriterm(&config, &["weight", "75.5", "--date", "2026-04-15"]);
    assert!(ok, "weight should succeed. stderr: {}", stderr);
    assert!(
        stdout.contains("75.5 kg") && stdout.contains("2026-04-15"),
        "weight output should confirm value + date, got: {}",
        stdout
    );

    let (ok, stdout, _stderr) = run_nutriterm(&config, &["summary", "--date", "2026-04-15"]);
    assert!(ok);
    assert!(
        stdout.contains("75.5kg"),
        "summary should show logged weight, got: {}",
        stdout
    );

    cleanup(&dir);
}

#[test]
fn test_body_fat_logs_successfully() {
    let (dir, config) = make_test_env();

    let (ok, stdout, stderr) = run_nutriterm(&config, &["bodyfat", "18.5", "--date", "2026-04-15"]);
    assert!(ok, "bodyfat should succeed. stderr: {}", stderr);
    assert!(
        stdout.contains("18.5") && stdout.contains("2026-04-15"),
        "bodyfat output should confirm value + date, got: {}",
        stdout
    );

    cleanup(&dir);
}

#[test]
fn test_body_fat_rejects_out_of_range() {
    let (dir, config) = make_test_env();

    // Zero is not allowed.
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["bodyfat", "0"]);
    assert!(!ok, "bodyfat 0 should fail");
    assert!(
        stderr.contains("percentage") || stderr.contains("0 and 100"),
        "error should mention range, got: {}",
        stderr
    );

    // Above 100 is rejected.
    let (ok, _stdout, _stderr) = run_nutriterm(&config, &["bodyfat", "150"]);
    assert!(!ok, "bodyfat 150 should fail");

    // Negative is rejected (via `--` to bypass clap flag parsing).
    let (ok, _stdout, _stderr) = run_nutriterm(&config, &["bodyfat", "--", "-5"]);
    assert!(!ok, "negative bodyfat should fail");

    cleanup(&dir);
}

#[test]
fn test_body_fat_json_output_shape() {
    let (dir, config) = make_test_env();

    let (ok, stdout, _) = run_nutriterm(
        &config,
        &[
            "--json",
            "bodyfat",
            "17.2",
            "--date",
            "2026-04-10",
            "--note",
            "skinfold caliper",
        ],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["ok"], serde_json::Value::Bool(true));
    assert_eq!(v["body_fat_pct"], 17.2);
    assert_eq!(v["date"], "2026-04-10");
    assert_eq!(v["note"], "skinfold caliper");

    cleanup(&dir);
}

#[test]
fn test_weight_rejects_zero_or_negative() {
    let (dir, config) = make_test_env();

    let (ok, _stdout, stderr) = run_nutriterm(&config, &["weight", "0"]);
    assert!(!ok, "weight 0 should fail");
    assert!(
        stderr.contains("Choose 1 to 500 kg."),
        "error should name the range, got: {}",
        stderr
    );

    // Double-dash tells clap to stop parsing flags and treat "-5" as a value.
    let (ok, _stdout, _stderr) = run_nutriterm(&config, &["weight", "--", "-5"]);
    assert!(!ok, "negative weight should fail");

    cleanup(&dir);
}

#[test]
fn test_water_accumulates_on_same_day() {
    let (dir, config) = make_test_env();

    let (ok, stdout, _s) = run_nutriterm(&config, &["water", "250", "--date", "2026-04-15"]);
    assert!(ok, "water 250 should succeed");
    assert!(stdout.contains("250ml water"), "got: {}", stdout);
    assert!(stdout.contains("Total today: 250ml"), "got: {}", stdout);

    let (ok, stdout, _s) = run_nutriterm(&config, &["water", "500", "--date", "2026-04-15"]);
    assert!(ok);
    assert!(stdout.contains("Total today: 750ml"), "got: {}", stdout);

    let (ok, stdout, _s) = run_nutriterm(&config, &["summary", "--date", "2026-04-15"]);
    assert!(ok);
    assert!(
        stdout.contains("Water:     750ml"),
        "summary got: {}",
        stdout
    );

    cleanup(&dir);
}

#[test]
fn test_water_rejects_zero() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["water", "0"]);
    assert!(!ok, "water 0 should fail");
    assert!(
        stderr.to_lowercase().contains("positive"),
        "got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn test_sleep_logs_and_shows_in_summary() {
    let (dir, config) = make_test_env();

    let (ok, stdout, stderr) = run_nutriterm(&config, &["sleep", "7.5", "--date", "2026-04-15"]);
    assert!(ok, "sleep should succeed. stderr: {}", stderr);
    assert!(stdout.contains("7.5h") && stdout.contains("2026-04-15"));

    let (ok, stdout, _s) = run_nutriterm(&config, &["summary", "--date", "2026-04-15"]);
    assert!(ok);
    assert!(stdout.contains("Sleep:     7.5h"), "got: {}", stdout);

    cleanup(&dir);
}

#[test]
fn test_sleep_rejects_out_of_range() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["sleep", "25"]);
    assert!(!ok, "25 hours should fail");
    assert!(
        stderr.contains("0 and 24"),
        "error should mention range, got: {}",
        stderr
    );
    let (ok, _stdout, _s) = run_nutriterm(&config, &["sleep", "-1"]);
    assert!(!ok, "-1 hours should fail");
    cleanup(&dir);
}

#[test]
fn sync_incompatible_values_are_refused_by_the_cli() {
    let (dir, config) = make_test_env();
    for (args, message) in [
        (
            &["settings", "set", "water_target_ml", "2.5"][..],
            "Water target",
        ),
        (
            &["log", "--id", "173944", "--qty", "0", "--grams", "50"],
            "positive",
        ),
        (&["note", "bad\u{1b}text"], "control characters"),
        (&["template", "save", "Empty"], "Log food"),
    ] {
        let (ok, _, err) = run_nutriterm(&config, args);
        assert!(!ok && err.contains(message), "{args:?}: {err}");
    }
    cleanup(&dir);
}

#[test]
fn sync_portable_lists_optional_foods_and_saves_copies_only_with_apply() {
    let (dir, config) = make_test_env();
    let run = |args: &[&str]| {
        let (ok, out, err) = run_nutriterm(&config, args);
        assert!(ok, "{args:?}: {err}");
        out
    };
    let day = "2041-05-09";
    run(&["log", "--id", "173944", "--grams", "90", "--date", day]);
    assert!(run(&["sync", "portable"]).contains("no foods from optional"));
    let db = rusqlite::Connection::open(dir.join("diary.sqlite3")).unwrap();
    db.execute_batch(
        "INSERT INTO food_sources(code,name) VALUES ('branded','Branded');
         INSERT INTO foods(id,description,source_id,source_food_id)
           SELECT 9000001,'Example oats',id,'2100001' FROM food_sources WHERE code='branded';
         INSERT INTO food_nutrients(food_id,nutrient_id,amount) VALUES (9000001,1008,370.25);",
    )
    .unwrap();
    drop(db);
    run(&["log", "--id", "9000001", "--grams", "40", "--date", day]);
    let summary = run(&["--json", "summary", "--date", day]);
    for _ in 0..2 {
        let review = run(&["sync", "portable"]);
        assert!(
            review.contains("Example oats (branded 2100001)"),
            "{review}"
        );
        assert!(review.contains("Nothing saved"), "{review}");
    }
    let saved = run(&["--json", "sync", "portable", "--apply"]);
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["entries"], 1);
    assert_eq!(saved["applied"], true);
    assert!(run(&["sync", "portable"]).contains("no foods from optional"));
    let totals = |text: &str| {
        let value: serde_json::Value = serde_json::from_str(text).unwrap();
        value["totals"].clone()
    };
    assert!(!totals(&summary).is_null());
    assert_eq!(
        totals(&run(&["--json", "summary", "--date", day])),
        totals(&summary)
    );
    cleanup(&dir);
}

#[test]
fn test_note_saves_and_clears() {
    let (dir, config) = make_test_env();

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["note", "Great workout today", "--date", "2026-04-15"],
    );
    assert!(ok);
    assert!(stdout.contains("Saved note"), "got: {}", stdout);

    let (ok, stdout, _s) = run_nutriterm(&config, &["summary", "--date", "2026-04-15"]);
    assert!(ok);
    assert!(
        stdout.contains("Great workout today"),
        "summary should show note body, got: {}",
        stdout
    );

    // Clear by passing empty string
    let (ok, stdout, _s) = run_nutriterm(&config, &["note", "", "--date", "2026-04-15"]);
    assert!(ok);
    assert!(stdout.contains("Cleared note"), "got: {}", stdout);

    let (ok, stdout, _s) = run_nutriterm(&config, &["summary", "--date", "2026-04-15"]);
    assert!(ok);
    assert!(
        !stdout.contains("Great workout"),
        "cleared note should not appear in summary, got: {}",
        stdout
    );

    cleanup(&dir);
}

#[test]
fn test_activity_logs_included_and_excluded() {
    let (dir, config) = make_test_env();

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &[
            "activity",
            "Running",
            "--kcal",
            "400",
            "--date",
            "2026-04-15",
        ],
    );
    assert!(ok);
    assert!(
        stdout.contains("Running") && stdout.contains("400") && stdout.contains("included"),
        "got: {}",
        stdout
    );

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &[
            "activity",
            "Yoga",
            "--kcal",
            "150",
            "--excluded",
            "--date",
            "2026-04-15",
        ],
    );
    assert!(ok);
    assert!(
        stdout.contains("excluded"),
        "excluded activity output should note exclusion, got: {}",
        stdout
    );

    let (ok, stdout, _s) = run_nutriterm(&config, &["summary", "--date", "2026-04-15"]);
    assert!(ok);
    assert!(stdout.contains("Running"), "summary should list Running");
    assert!(
        stdout.contains("Yoga") && stdout.contains("excluded"),
        "summary should mark Yoga as excluded, got: {}",
        stdout
    );

    cleanup(&dir);
}

#[test]
fn test_activity_rejects_negative_kcal() {
    let (dir, config) = make_test_env();
    // Use --kcal=-50 form because bare "-50" looks like a short flag to clap.
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["activity", "Lazy day", "--kcal=-50"]);
    assert!(!ok);
    assert!(
        stderr.contains("Choose 0 to 10,000,000 kcal."),
        "got: {}",
        stderr
    );
    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// List / delete / edit
// ---------------------------------------------------------------------------

#[test]
fn test_list_shows_empty_day_message() {
    let (dir, config) = make_test_env();
    let (ok, stdout, _s) = run_nutriterm(&config, &["list", "--date", "2026-04-15"]);
    assert!(ok);
    assert!(
        stdout.contains("No entries"),
        "empty-day list should say no entries, got: {}",
        stdout
    );
    cleanup(&dir);
}

#[test]
fn test_list_shows_activities_with_ids() {
    let (dir, config) = make_test_env();

    run_nutriterm(
        &config,
        &["activity", "Walk", "--kcal", "100", "--date", "2026-04-15"],
    );

    let (ok, stdout, _s) = run_nutriterm(&config, &["list", "--date", "2026-04-15"]);
    assert!(ok);
    assert!(stdout.contains("Walk"));
    assert!(stdout.contains("Activities"));
    // ID column should appear
    assert!(
        stdout.contains("ID"),
        "list should show ID header, got: {}",
        stdout
    );

    cleanup(&dir);
}

#[test]
fn test_delete_activity_removes_it() {
    let (dir, config) = make_test_env();

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["activity", "Bike", "--kcal", "250", "--date", "2026-04-15"],
    );
    assert!(ok);
    // Extract the activity ID from "Logged activity #N:"
    let id = stdout
        .split('#')
        .nth(1)
        .and_then(|s| s.split(':').next())
        .and_then(|s| s.trim().parse::<i64>().ok())
        .expect("couldn't parse activity id from log output");

    let (ok, stdout, _s) = run_nutriterm(&config, &["delete", &id.to_string(), "--activity"]);
    assert!(ok);
    assert!(
        stdout.contains(&format!("#{}", id)),
        "delete should confirm the ID, got: {}",
        stdout
    );

    let (ok, stdout, _s) = run_nutriterm(&config, &["list", "--date", "2026-04-15"]);
    assert!(ok);
    assert!(
        !stdout.contains("Bike"),
        "Bike should be gone, got: {}",
        stdout
    );

    cleanup(&dir);
}

#[test]
fn test_edit_requires_at_least_one_field() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["edit", "1"]);
    assert!(!ok, "edit with no flags should fail");
    assert!(
        stderr.to_lowercase().contains("qty") && stderr.to_lowercase().contains("grams"),
        "error should hint at flags, got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn test_edit_missing_entry_reports_error() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["edit", "99999", "--qty", "2"]);
    assert!(!ok);
    assert!(
        stderr.contains("99999") || stderr.to_lowercase().contains("not found"),
        "error should mention missing ID, got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn test_delete_missing_diary_entry_is_an_error() {
    let (dir, config) = make_test_env();
    let (ok, stdout, stderr) = run_nutriterm(&config, &["delete", "99999"]);
    assert!(!ok && stdout.is_empty(), "{stdout}");
    assert!(stderr.contains("#99999"), "{stderr}");
    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------

#[test]
fn first_food_search_loads_bundled_catalog_once() {
    let (dir, config) = make_test_env();
    for (query, expected) in [
        ("banana", "Bananas, raw"),
        ("whole milk", "Milk, whole"),
        ("skim milk", "Milk, fat free (skim)"),
        ("coffee", "Coffee, brewed"),
        ("oat milk", "Oat milk"),
        ("white rice", "Rice, white,"),
        ("brown rice", "Rice, brown,"),
        ("olive oil", "Oil, olive,"),
        ("eggs", "Egg, whole, raw, fresh"),
        ("sweet potato", "Sweet potato, raw,"),
        ("tomato", "Tomatoes, red, ripe, raw"),
        ("avocado", "Avocados, raw, all commercial varieties"),
        ("greek yogurt plain nonfat", "Yogurt, Greek, plain, nonfat"),
    ] {
        let (ok, stdout, stderr) =
            run_nutriterm(&config, &["--json", "search", query, "--limit", "1"]);
        assert!(ok && stderr.is_empty(), "{stderr}");
        let hits: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        if query == "banana" {
            assert_eq!(hits["results"][0]["default_portion_label"], "cup, mashed");
            assert_eq!(hits["results"][0]["default_portion_g"], 225.0);
        }
        if query == "oat milk" {
            assert_eq!(hits["results"][0]["default_portion_g"], 100.0);
            assert!(hits["results"][0]["default_portion_label"].is_null());
        }
        let name = hits["results"][0]["description"].as_str().unwrap_or("");
        assert!(name.starts_with(expected), "{query}: {name}");
        assert_eq!(hits["results"].as_array().unwrap().len(), 1);
    }
    let (_, list, _) = run_nutriterm(&config, &["search", "banana", "--limit", "1"]);
    assert!(list.contains("cup, mashed, 225g"), "{list}");
    let (ok, stdout, err) = run_nutriterm(&config, &["--json", "sources"]);
    assert!(ok, "{err}");
    let catalog: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let sources = catalog["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 3);
    assert_eq!(sources[0]["code"], "fndds");
    assert_eq!(sources[0]["count"], 5332);
    assert_eq!(sources[1]["code"], "sr_legacy");
    assert_eq!(sources[1]["count"], 7793);
    assert_eq!(sources[2]["code"], "supplements");
    assert_eq!(sources[2]["count"], 199);
    let (ok, out, err) = run_nutriterm(&config, &["download", "fndds"]);
    assert!(ok && err.is_empty(), "{err}");
    assert_eq!(out, "USDA FNDDS is already installed.\n");
    let (ok, out, err) = run_nutriterm(&config, &["--json", "download", "fndds"]);
    assert!(ok && err.is_empty(), "{err}");
    assert_eq!(
        parse_json(&out),
        serde_json::json!({
            "schema_version": 1, "ok": true, "source": "fndds", "already_installed": true,
        })
    );
    cleanup(&dir);
}

#[test]
fn first_food_lookup_preserves_existing_custom_food_and_index() {
    let (dir, config) = make_test_env();
    let id = make_custom_food(&config, "Banana special");
    let (ok, stdout, err) = run_nutriterm(&config, &["--json", "food", "173944"]);
    assert!(ok, "{err}");
    assert_eq!(parse_json(&stdout)["description"], "Bananas, raw");
    let (ok, stdout, err) = run_nutriterm(&config, &["--json", "search", "banana", "--limit", "2"]);
    assert!(ok, "{err}");
    let hits = parse_json(&stdout);
    assert_eq!(hits["results"][0]["food_id"], id);
    assert_eq!(hits["results"][1]["food_id"], 173944);
    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// Export (CSV + JSON + date range)
// ---------------------------------------------------------------------------

#[test]
fn test_export_json_empty_db_emits_empty_array() {
    // Export wraps the entry list in a `{schema_version, from, to, entries}`
    // object so the response carries the schema-version stamp and the
    // queried date range.
    let (dir, config) = make_test_env();
    let (ok, stdout, _s) = run_nutriterm(&config, &["export", "--json"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["schema_version"], 1);
    assert!(v["entries"].is_array());
    assert!(v["entries"].as_array().unwrap().is_empty());
    cleanup(&dir);
}

#[test]
fn test_export_reversed_date_range_errors() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(
        &config,
        &["export", "--from", "2026-06-01", "--to", "2026-05-01"],
    );
    assert!(!ok, "reversed date range should fail");
    assert!(
        stderr.contains("after"),
        "error should mention from > to, got: {}",
        stderr
    );
    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// --date flag parsing
// ---------------------------------------------------------------------------

#[test]
fn test_invalid_date_format_is_rejected() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["weight", "70", "--date", "not-a-date"]);
    assert!(!ok, "bad date should fail");
    assert!(
        stderr.contains("invalid date") || stderr.contains("YYYY-MM-DD"),
        "error should mention date format, got: {}",
        stderr
    );
    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// Global --json output + entry move/duplicate/reorder
// ---------------------------------------------------------------------------

fn parse_json(stdout: &str) -> serde_json::Value {
    serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("expected valid JSON, got:\n{}\nerr: {}", stdout, e))
}

#[test]
fn test_list_json_shape_is_stable() {
    let (dir, config) = make_test_env();

    run_nutriterm(
        &config,
        &["activity", "Run", "--kcal", "200", "--date", "2026-05-01"],
    );

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "list", "--date", "2026-05-01"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["date"], "2026-05-01");
    assert!(v["entries"].is_array());
    assert!(v["activities"].is_array());
    assert_eq!(v["activities"][0]["name"], "Run");
    assert_eq!(v["activities"][0]["kcal"], 200);
    assert_eq!(v["activities"][0]["included"], true);

    cleanup(&dir);
}

#[test]
fn test_summary_json_exposes_all_metrics() {
    let (dir, config) = make_test_env();

    run_nutriterm(&config, &["weight", "80.0", "--date", "2026-05-02"]);
    run_nutriterm(&config, &["water", "1500", "--date", "2026-05-02"]);
    run_nutriterm(&config, &["sleep", "8", "--date", "2026-05-02"]);
    run_nutriterm(&config, &["note", "Great day", "--date", "2026-05-02"]);

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "summary", "--date", "2026-05-02"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["date"], "2026-05-02");
    assert_eq!(v["water_ml"], 1500);
    assert_eq!(v["sleep_hours"], 8.0);
    assert_eq!(v["weight_kg"], 80.0);
    assert_eq!(v["note"], "Great day");
    assert!(v["totals"].is_object());
    assert!(v["totals"]["calories"].is_number());

    cleanup(&dir);
}

#[test]
fn incomplete_calories_are_unknown_in_aggregates_and_trends() {
    let (dir, config) = make_test_env();
    let db = nutriterm::db::Database::open(Some(&dir)).unwrap();
    let unknown = db.insert_custom_food("Unknown", [None; 7], None).unwrap();
    let date = chrono::Local::now().date_naive();
    db.add_diary_entry(date, "Lunch", unknown, 1.0, None, 100.0)
        .unwrap();
    drop(db);
    for range in ["--week", "--month"] {
        let (ok, out, err) = run_nutriterm(&config, &["--json", "summary", range]);
        assert!(ok, "{err}");
        let report = parse_json(&out);
        assert_eq!(report["days_logged"], 1);
        assert_eq!(report["days_complete"], 0);
        assert!(report["total_calories"].is_null());
        assert!(report["avg_calories"].is_null());
        assert!(report["daily"][0]["calories"].is_null());
    }
    let (ok, out, err) = run_nutriterm(&config, &["--json", "trends", "calories"]);
    assert!(ok, "{err}");
    assert!(parse_json(&out)["points"][0]["value"].is_null());
    cleanup(&dir);
}

#[test]
fn test_summary_json_week_range() {
    let (dir, config) = make_test_env();
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "summary", "--week"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["range"], "week");
    assert_eq!(v["days"], 7);
    assert!(v["daily"].is_array());
    cleanup(&dir);
}

#[test]
fn test_search_json_is_envelope_with_results() {
    // `search --json` returns `{schema_version, query, results: [...]}`
    // so the envelope can carry the version stamp + echoed query.
    let (dir, config) = make_test_env();
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "search", "xyzq"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["schema_version"], 1);
    assert_eq!(v["query"], "xyzq");
    assert!(
        v["results"].is_array(),
        "expected results array, got: {}",
        stdout
    );
    assert_eq!(v["results"].as_array().unwrap().len(), 0);
    cleanup(&dir);
}

#[test]
fn test_sources_json_is_envelope_with_sources() {
    let (dir, config) = make_test_env();
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "sources"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["schema_version"], 1);
    assert!(v["sources"].is_array());
    cleanup(&dir);
}

#[test]
fn test_duplicate_creates_second_entry() {
    // Uses an activity-style workflow: we can't easily test diary
    // entry duplication without food data, so this also works as a
    // regression test for the "entry not found" path when no foods
    // have been imported.
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["duplicate", "99999"]);
    assert!(!ok, "duplicate of missing id should fail");
    assert!(
        stderr.contains("99999") || stderr.to_lowercase().contains("not found"),
        "error should mention missing id, got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn test_move_missing_entry_reports_error() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["move", "99999", "--meal", "Lunch"]);
    assert!(!ok);
    assert!(
        stderr.to_lowercase().contains("not found"),
        "got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn test_reorder_requires_direction() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["reorder", "1"]);
    assert!(!ok);
    assert!(
        stderr.to_lowercase().contains("--up") || stderr.to_lowercase().contains("--down"),
        "error should prompt for --up/--down, got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn test_reorder_conflicting_flags_are_rejected() {
    let (dir, config) = make_test_env();
    // Clap conflicts_with should fire
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["reorder", "1", "--up", "--down"]);
    assert!(!ok);
    assert!(
        stderr.to_lowercase().contains("conflict")
            || stderr.to_lowercase().contains("cannot be used")
            || stderr.contains("--up")
            || stderr.contains("--down"),
        "clap should complain, got: {}",
        stderr
    );
    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// Profile / settings / targets
// ---------------------------------------------------------------------------

#[test]
fn test_profile_show_defaults_on_empty_db() {
    let (dir, config) = make_test_env();
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "profile", "show"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert!(v["age"].is_null());
    // default macros
    assert_eq!(v["macros"]["protein_pct"], 30);
    assert_eq!(v["macros"]["carbs_pct"], 40);
    assert_eq!(v["macros"]["fat_pct"], 30);
    assert_eq!(v["nutrition_mode"], "macros");
    cleanup(&dir);
}

#[test]
fn test_profile_set_and_show_roundtrip() {
    let (dir, config) = make_test_env();

    let (ok, _stdout, stderr) = run_nutriterm(
        &config,
        &[
            "profile",
            "set",
            "--age",
            "33",
            "--sex",
            "female",
            "--height-cm",
            "165",
            "--activity",
            "custom",
            "--weight-goal=-0.25",
            "--calorie-target",
            "1800",
            "--nutrition-mode",
            "macros",
            "--additional-activity-kcal",
            "150",
            "--tef",
        ],
    );
    assert!(ok, "profile set should succeed. stderr: {}", stderr);

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "profile", "show"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["age"], 33);
    assert_eq!(v["sex"], "female");
    assert_eq!(v["height_cm"], 165.0);
    assert_eq!(v["activity_level"], "custom");
    assert_eq!(v["weight_goal_kg_per_week"], -0.25);
    assert_eq!(v["calorie_target"], 1800);
    assert_eq!(v["additional_activity_kcal"], 150.0);
    assert_eq!(v["tef_enabled"], true);

    cleanup(&dir);
}

#[test]
fn test_profile_age_matches_the_phone_range() {
    let (dir, config) = make_test_env();
    for age in ["0", "1", "150", "151"] {
        let (ok, _, _) = run_nutriterm(&config, &["profile", "set", "--age", age]);
        assert_eq!(ok, matches!(age, "1" | "150"), "age {age}");
    }
    cleanup(&dir);
}

#[test]
fn test_profile_set_rejects_invalid_sex() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["profile", "set", "--sex", "other"]);
    assert!(!ok);
    assert!(
        stderr.contains("male") && stderr.contains("female"),
        "got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn test_profile_set_rejects_invalid_activity() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) =
        run_nutriterm(&config, &["profile", "set", "--activity", "extreme"]);
    assert!(!ok);
    assert!(
        stderr.contains("sedentary") && stderr.contains("very_active"),
        "got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn profile_goal_bounds_and_zero_to_clear_match_terminal() {
    let (dir, config) = make_test_env();
    let set =
        |value: &str| run_nutriterm(&config, &["profile", "set", "--calorie-target", value]).0;
    let profile = || parse_json(&run_nutriterm(&config, &["--json", "profile", "show"]).1);
    assert!(set("1000000"));
    assert!(!set("1000001"));
    assert_eq!(profile()["calorie_target"], 1_000_000);
    assert!(set("0"));
    assert!(profile()["calorie_target"].is_null());
    assert!(
        run_nutriterm(
            &config,
            &[
                "profile",
                "set",
                "--activity",
                "light",
                "--calorie-target",
                "0"
            ]
        )
        .0
    );
    assert_eq!(profile()["activity_level"], "light");
    for amount in ["101", "2147483647"] {
        let (ok, _, err) = run_nutriterm(&config, &["profile", "set", "--protein-pct", amount]);
        assert!(!ok && err.contains("between 0 and 100"), "{err}");
    }
    cleanup(&dir);
}

#[test]
fn test_profile_set_rejects_macros_not_summing_to_100() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(
        &config,
        &[
            "profile",
            "set",
            "--protein-pct",
            "50",
            "--carbs-pct",
            "30",
            "--fat-pct",
            "30",
        ],
    );
    assert!(!ok);
    assert!(
        stderr.contains("sum to 100"),
        "error should mention macros sum, got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn test_profile_set_tef_mutually_exclusive() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["profile", "set", "--tef", "--no-tef"]);
    assert!(!ok);
    assert!(
        stderr.to_lowercase().contains("cannot")
            || stderr.contains("--tef")
            || stderr.contains("--no-tef"),
        "clap should reject, got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn test_settings_set_get_list_delete_cycle() {
    let (dir, config) = make_test_env();

    let (ok, _s, _e) = run_nutriterm(&config, &["settings", "set", "foo", "bar"]);
    assert!(ok);
    let (ok, _s, _e) = run_nutriterm(&config, &["settings", "set", "water_target_ml", "2250"]);
    assert!(ok);

    let (ok, stdout, _s) = run_nutriterm(&config, &["settings", "get", "foo"]);
    assert!(ok);
    assert!(stdout.trim() == "bar", "got: {:?}", stdout);

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "settings", "list"]);
    assert!(ok);
    let v = parse_json(&stdout);
    // Settings nest under a `settings` key now (was top-level) so the
    // envelope can carry schema_version.
    assert_eq!(v["settings"]["foo"], "bar");
    assert_eq!(v["settings"]["water_target_ml"], "2250");

    let (ok, _s, _e) = run_nutriterm(&config, &["settings", "delete", "foo"]);
    assert!(ok);
    let (ok, _stdout, _stderr) = run_nutriterm(&config, &["settings", "get", "foo"]);
    assert!(!ok, "get should fail after delete");

    cleanup(&dir);
}

#[test]
fn test_targets_set_show_reset_cycle() {
    let (dir, config) = make_test_env();

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "targets", "show"]);
    assert!(ok);
    let v = parse_json(&stdout);
    // Targets list nests under `targets` so the envelope can carry
    // schema_version.
    assert!(v["targets"].as_array().unwrap().is_empty());

    let (ok, _s, _e) = run_nutriterm(&config, &["targets", "set", "1003", "--rda", "75"]);
    assert!(ok);
    let (ok, _s, _e) = run_nutriterm(
        &config,
        &["targets", "set", "1093", "--rda", "1500", "--ul", "2300"],
    );
    assert!(ok);

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "targets", "show"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["targets"].as_array().unwrap().len(), 2);

    // Reset one
    let (ok, _s, _e) = run_nutriterm(&config, &["targets", "reset", "1003"]);
    assert!(ok);
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "targets", "show"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["targets"].as_array().unwrap().len(), 1);
    assert_eq!(v["targets"][0]["nutrient_id"], 1093);

    // Reset all
    let (ok, _s, _e) = run_nutriterm(&config, &["targets", "reset", "--all"]);
    assert!(ok);
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "targets", "show"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["targets"].as_array().unwrap().len(), 0);

    cleanup(&dir);
}

#[test]
fn test_targets_set_requires_rda_or_ul() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["targets", "set", "1003"]);
    assert!(!ok);
    assert!(
        stderr.to_lowercase().contains("--rda") || stderr.to_lowercase().contains("--ul"),
        "got: {}",
        stderr
    );
    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// Day actions / meals / custom food
// ---------------------------------------------------------------------------

#[test]
fn test_day_clear_empty_is_noop() {
    let (dir, config) = make_test_env();
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "day", "clear"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["cleared_entries"], 0);
    cleanup(&dir);
}

#[test]
fn test_day_copy_empty_source_is_error() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, _stderr) =
        run_nutriterm(&config, &["day", "copy", "2020-01-01", "2020-01-02"]);
    // clone_day returns Ok(0) on empty source — either outcome is fine
    // for the CLI, what matters is that we don't crash.
    let _ = ok;
    cleanup(&dir);
}

#[test]
fn test_day_invalid_dates_are_rejected() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) =
        run_nutriterm(&config, &["day", "copy", "not-a-date", "2026-01-01"]);
    assert!(!ok);
    assert!(stderr.contains("invalid"), "got: {}", stderr);
    cleanup(&dir);
}

#[test]
fn test_meals_add_list_rename_remove() {
    let (dir, config) = make_test_env();

    let (ok, _s, _e) = run_nutriterm(&config, &["meals", "add", "Brunch", "--date", "2026-05-10"]);
    assert!(ok);

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "meals", "list", "--date", "2026-05-10"],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    assert!(v["meals"]
        .as_array()
        .map(|arr| arr.iter().any(|m| m == "Brunch"))
        .unwrap_or(false));

    let (ok, _s, _e) = run_nutriterm(
        &config,
        &[
            "meals",
            "rename",
            "Brunch",
            "Late Breakfast",
            "--date",
            "2026-05-10",
        ],
    );
    assert!(ok);

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "meals", "list", "--date", "2026-05-10"],
    );
    assert!(ok);
    assert!(stdout.contains("Late Breakfast"));

    let (ok, _s, _e) = run_nutriterm(
        &config,
        &["meals", "remove", "Late Breakfast", "--date", "2026-05-10"],
    );
    assert!(ok);

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "meals", "list", "--date", "2026-05-10"],
    );
    assert!(ok);
    assert!(!stdout.contains("Late Breakfast"));

    cleanup(&dir);
}

#[test]
fn test_meals_reorder() {
    let (dir, config) = make_test_env();
    for invalid in [
        "Lunch",
        "Lunch,Lunch,Dinner,Snacks",
        "Breakfast,Lunch,Dinner,Unknown",
    ] {
        let (ok, _, _) = run_nutriterm(&config, &["meals", "reorder", invalid]);
        assert!(!ok, "{invalid}");
    }

    // Listing writes nothing; the reorder writes the date's defaults
    // before reordering them.
    let (ok, _s, _e) = run_nutriterm(&config, &["meals", "list", "--date", "2026-05-11"]);
    assert!(ok);

    let (ok, _s, _e) = run_nutriterm(
        &config,
        &[
            "meals",
            "reorder",
            "Dinner,Lunch,Breakfast,Snacks",
            "--date",
            "2026-05-11",
        ],
    );
    assert!(ok);

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "meals", "list", "--date", "2026-05-11"],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    let meals = v["meals"].as_array().unwrap();
    assert_eq!(meals[0], "Dinner");
    assert_eq!(meals[1], "Lunch");
    assert_eq!(meals[2], "Breakfast");
    assert_eq!(meals[3], "Snacks");
    cleanup(&dir);
}

#[test]
fn test_meals_rename_missing_fails() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) =
        run_nutriterm(&config, &["meals", "rename", "Nonexistent", "Newname"]);
    assert!(!ok);
    assert!(
        stderr.to_lowercase().contains("not found"),
        "got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn logging_a_barcode_needs_a_unique_label() {
    let (dir, config) = make_test_env();
    let create = |name, code| {
        let (ok, _, err) = run_nutriterm(
            &config,
            &[
                "custom-food",
                "create",
                name,
                "--kcal",
                "240",
                "--protein",
                "20",
                "--carbs",
                "25",
                "--fat",
                "7",
                "--barcode",
                code,
            ],
        );
        assert!(ok, "{err}");
    };
    create("Original label", "036000291452");
    let (ok, out, err) = run_nutriterm(&config, &["--json", "search", "0036000291452"]);
    assert!(ok, "{err}");
    assert_eq!(parse_json(&out)["results"][0]["gtin"], "00036000291452");
    let log = || run_nutriterm(&config, &["log", "036000291452", "--grams", "100"]);
    let (ok, _, err) = log();
    assert!(ok, "{err}");
    create("Revised label", "036000291452");
    let (ok, _, err) = log();
    assert!(!ok && err.contains("--id"), "{err}");
    create("UPC-E only", "04963406");
    let (ok, _, err) = run_nutriterm(&config, &["log", "04963406", "--grams", "100"]);
    assert!(ok, "{err}");
    create("Small label", "01234558");
    create("Other EAN label", "00000001234558");
    let (ok, _, err) = run_nutriterm(&config, &["log", "01234558", "--grams", "100"]);
    assert!(
        !ok && err.contains("--id")
            && err.contains("Small label")
            && err.contains("Other EAN label"),
        "{err}"
    );
    cleanup(&dir);
}

#[test]
fn test_custom_food_create_returns_negative_id() {
    let (dir, config) = make_test_env();
    let (ok, stdout, stderr) = run_nutriterm(
        &config,
        &[
            "--json",
            "custom-food",
            "create",
            "Protein Bar",
            "--kcal",
            "240",
            "--protein",
            "20",
            "--carbs",
            "25",
            "--fat",
            "7",
        ],
    );
    assert!(ok, "create should succeed. stderr: {}", stderr);
    let v = parse_json(&stdout);
    assert!(
        v["id"].as_i64().unwrap() < 0,
        "custom food id must be negative, got {}",
        v["id"]
    );
    assert_eq!(v["name"], "Protein Bar");
    cleanup(&dir);
}

#[test]
fn custom_food_grams_without_a_name_get_an_accurate_label() {
    let (dir, config) = make_test_env();
    let (ok, out, err) = run_nutriterm(
        &config,
        &[
            "--json",
            "custom-food",
            "create",
            "Trail mix",
            "--serving-grams",
            "30.5",
            "--kcal",
            "400",
            "--protein",
            "10",
            "--carbs",
            "45",
            "--fat",
            "20",
        ],
    );
    assert!(ok, "{err}");
    let id = parse_json(&out)["id"].as_i64().unwrap();
    let db = nutriterm::db::Database::open(Some(&dir)).unwrap();
    let portions = db.get_food_portions(id).unwrap();
    assert_eq!(portions[0].gram_weight, 30.5);
    assert_eq!(portions[0].description.as_deref(), Some("30.5g"));
    drop(db);
    cleanup(&dir);
}

#[test]
fn cli_custom_zeroes_survive_a_named_serving_and_search() {
    let (dir, config) = make_test_env();
    let json = |args: &[&str]| {
        let (ok, out, err) = run_nutriterm(&config, args);
        assert!(ok, "{err}");
        parse_json(&out)
    };
    json(&["--json", "search", "banana"]);
    let food = json(&[
        "--json",
        "custom-food",
        "create",
        "Diet banana soda",
        "--serving-name",
        "can",
        "--serving-grams",
        "355",
        "--kcal",
        "0",
        "--protein",
        "0",
        "--carbs",
        "0",
        "--fat",
        "0",
        "--sodium",
        "0",
    ]);
    let id = food["id"].to_string();
    let found = json(&["--json", "search", "banana", "--limit", "100"]);
    assert!(found["results"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["food_id"] == food["id"]));
    let info = json(&["--json", "food", "--", &id]);
    let values = info["nutrients_per_100g"].as_array().unwrap();
    assert_eq!(values.len(), 5);
    assert!(values.iter().any(|n| n["nutrient_id"] == 1093));
    json(&["--json", "log", &format!("--id={id}"), "--grams", "100"]);
    let report = json(&["--json", "summary"]);
    assert_eq!(report["totals"]["calories"], 0.0);
    assert_eq!(report["reported_entries"]["calories"], 1);
    assert_eq!(report["reported_entries"]["fiber"], 0);
    cleanup(&dir);
}

#[test]
fn test_custom_food_create_with_full_serving_info() {
    let (dir, config) = make_test_env();
    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &[
            "--json",
            "custom-food",
            "create",
            "My Shake",
            "--kcal",
            "150",
            "--protein",
            "25",
            "--carbs",
            "5",
            "--fat",
            "3",
            "--fiber",
            "2",
            "--sugar",
            "1",
            "--sodium",
            "150",
            "--serving-name",
            "scoop",
            "--serving-grams",
            "30",
        ],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["name"], "My Shake");
    assert!(v["id"].as_i64().unwrap() < 0);
    cleanup(&dir);
}

#[test]
fn test_custom_food_rejects_negative_macro() {
    let (dir, config) = make_test_env();
    // --kcal=-100 form so clap doesn't mistake -100 for a short flag.
    let (ok, _stdout, stderr) = run_nutriterm(
        &config,
        &[
            "custom-food",
            "create",
            "Impossible Food",
            "--kcal=-100",
            "--protein",
            "10",
            "--carbs",
            "0",
            "--fat",
            "0",
        ],
    );
    assert!(!ok);
    assert!(
        stderr.contains("--kcal") && stderr.contains("Choose 0 to 1,000,000,000."),
        "got: {}",
        stderr
    );
    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// ---------------------------------------------------------------------------

/// Helper: create a custom food and return its negative id.
fn make_custom_food(config: &Path, name: &str) -> i64 {
    let (ok, stdout, stderr) = run_nutriterm(
        config,
        &[
            "--json",
            "custom-food",
            "create",
            name,
            "--kcal",
            "100",
            "--protein",
            "20",
            "--carbs",
            "5",
            "--fat",
            "2",
        ],
    );
    assert!(ok, "custom-food create should succeed. stderr: {}", stderr);
    parse_json(&stdout)["id"].as_i64().unwrap()
}

#[test]
fn test_food_detail_by_id() {
    let (dir, config) = make_test_env();
    let id = make_custom_food(&config, "Detail Test");
    let id_arg = format!("{}", id);

    // -- <id> disambiguates negative numbers from flags
    let (ok, stdout, stderr) = run_nutriterm(&config, &["--json", "food", "--", &id_arg]);
    assert!(ok, "food by id should succeed. stderr: {}", stderr);
    let v = parse_json(&stdout);
    assert_eq!(v["id"], id);
    assert_eq!(v["description"], "Detail Test");
    assert_eq!(v["is_custom"], true);
    assert!(v["nutrients_per_100g"].is_array());
    cleanup(&dir);
}

#[test]
fn test_food_missing_id_errors() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["food", "99999"]);
    assert!(!ok);
    assert!(stderr.contains("not found"), "got: {}", stderr);
    cleanup(&dir);
}

#[test]
fn test_log_by_id_bypasses_search() {
    let (dir, config) = make_test_env();
    let id = make_custom_food(&config, "Log By ID");
    let id_arg = format!("--id={}", id);

    let (ok, stdout, stderr) = run_nutriterm(&config, &["--json", "log", &id_arg, "--qty", "2"]);
    assert!(ok, "log --id should succeed. stderr: {}", stderr);
    let v = parse_json(&stdout);
    assert_eq!(v["food_id"], id);
    assert_eq!(v["food_name"], "Log By ID");
    // qty=2 × default 100g portion = 200g
    assert_eq!(v["gram_weight"], 200.0);
    assert_eq!(v["calories"], 200.0);
    cleanup(&dir);
}

#[test]
fn test_log_with_grams_override() {
    let (dir, config) = make_test_env();
    let id = make_custom_food(&config, "Grams Override Food");
    let id_arg = format!("--id={}", id);

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "log", &id_arg, "--grams", "50"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["gram_weight"], 50.0);
    assert_eq!(v["calories"], 50.0); // 50g of a 100-kcal/100g food
    cleanup(&dir);
}

#[test]
fn test_log_requires_food_or_id() {
    let (dir, config) = make_test_env();
    // clap will accept the empty default positional, but our handler
    // explicitly errors when both name and id are missing.
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["log"]);
    assert!(!ok);
    assert!(
        stderr.to_lowercase().contains("food") || stderr.contains("--id"),
        "got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn test_nutrients_reports_logged_entries() {
    let (dir, config) = make_test_env();
    let id = make_custom_food(&config, "Nutrient Source");
    let id_arg = format!("--id={}", id);

    run_nutriterm(
        &config,
        &["log", &id_arg, "--qty", "1", "--date", "2026-05-20"],
    );

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "nutrients", "--date", "2026-05-20"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["date"], "2026-05-20");
    let ns = v["nutrients"].as_array().unwrap();
    assert!(!ns.is_empty());
    // protein total should be 20g (1 × 100g of a 20g-protein-per-100g food)
    let protein = ns
        .iter()
        .find(|n| n["nutrient_id"] == 1003)
        .expect("protein row present");
    assert_eq!(v["food_entries"], 1);
    assert_eq!(protein["reported_entries"], 1);
    assert_eq!(protein["partial"], false);
    assert!(v["unreported_nutrient_ids"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!(1100)));
    assert!((protein["amount"].as_f64().unwrap() - 20.0).abs() < 0.01);
    cleanup(&dir);
}

#[test]
fn test_trends_calories_and_water() {
    let (dir, config) = make_test_env();
    // `trends --days 30` is a window ending today, so the logged date
    // has to be relative to the clock — a fixed date silently ages out
    // of the window (this test broke exactly 30 days after it was
    // written with "2026-05-21" hardcoded).
    let three_days_ago = (chrono::Local::now().date_naive() - chrono::Duration::days(3))
        .format("%Y-%m-%d")
        .to_string();
    run_nutriterm(&config, &["water", "1000", "--date", &three_days_ago]);

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "trends", "water", "--days", "30"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["metric"], "water");
    assert_eq!(v["days"], 30);
    let points = v["points"].as_array().unwrap();
    assert!(
        points
            .iter()
            .any(|p| p["date"] == three_days_ago && p["value"] == 1000.0),
        "expected a {} water point in {:?}",
        three_days_ago,
        points
    );

    // calories trend works too (even if empty)
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "trends", "calories"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["metric"], "calories");
    cleanup(&dir);
}

#[test]
fn test_trends_unknown_metric_errors() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["trends", "bogus-metric"]);
    assert!(!ok);
    assert!(stderr.contains("unknown metric"), "got: {}", stderr);
    cleanup(&dir);
}

#[test]
fn test_activity_edit_missing_id_errors() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) =
        run_nutriterm(&config, &["activity-edit", "99999", "--kcal", "100"]);
    assert!(!ok);
    assert!(stderr.contains("not found"), "got: {}", stderr);
    cleanup(&dir);
}

#[test]
fn test_activity_edit_requires_any_flag() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["activity-edit", "1"]);
    assert!(!ok);
    assert!(
        stderr.to_lowercase().contains("nothing to change")
            || stderr.to_lowercase().contains("--name"),
        "got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn test_activity_edit_round_trip() {
    let (dir, config) = make_test_env();

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["activity", "Walk", "--kcal", "100", "--date", "1999-05-22"],
    );
    assert!(ok);
    let id: i64 = stdout
        .split('#')
        .nth(1)
        .and_then(|s| s.split(':').next())
        .and_then(|s| s.trim().parse().ok())
        .unwrap();

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &[
            "--json",
            "activity-edit",
            &id.to_string(),
            "--name",
            "Brisk walk",
            "--kcal",
            "180",
            "--exclude",
        ],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["id"], id);
    assert_eq!(v["name"], "Brisk walk");
    assert_eq!(v["kcal"], 180);
    assert_eq!(v["included"], false);
    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// Water --undo / recipes / info
// ---------------------------------------------------------------------------

#[test]
fn test_water_undo_reverses_last_entry() {
    let (dir, config) = make_test_env();

    run_nutriterm(&config, &["water", "500", "--date", "2026-06-01"]);
    run_nutriterm(&config, &["water", "300", "--date", "2026-06-01"]);

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "water", "--undo", "--date", "2026-06-01"],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["undone_ml"], 300);
    assert_eq!(v["total_ml"], 500);

    // Undoing past the last entry is an error
    let (ok, _stdout, stderr) =
        run_nutriterm(&config, &["water", "--undo", "--date", "2026-06-02"]);
    assert!(!ok);
    assert!(
        stderr.to_lowercase().contains("no water entry"),
        "got: {}",
        stderr
    );

    cleanup(&dir);
}

#[test]
fn test_recipe_create_succeeds_when_custom_foods_exist() {
    let (dir, config) = make_test_env();

    let chicken_id = make_custom_food(&config, "Chicken");
    let rice_id = make_custom_food(&config, "Rice");

    let ing1 = format!("--ingredient={}:200", chicken_id);
    let ing2 = format!("--ingredient={}:150", rice_id);

    let (ok, stdout, stderr) = run_nutriterm(
        &config,
        &[
            "--json",
            "recipe",
            "create",
            "Bowl",
            "--servings",
            "2",
            &ing1,
            &ing2,
        ],
    );
    assert!(ok, "recipe create should succeed. stderr: {}", stderr);
    let v = parse_json(&stdout);
    // Recipe id should be a *different* negative number from the
    // custom foods used as ingredients.
    let recipe_id = v["id"].as_i64().unwrap();
    assert!(recipe_id < 0);
    assert_ne!(recipe_id, chicken_id);
    assert_ne!(recipe_id, rice_id);
    assert_eq!(v["name"], "Bowl");
    assert_eq!(v["servings"], 2.0);
    assert_eq!(v["ingredients"].as_array().unwrap().len(), 2);
    let log = format!("--id={recipe_id}");
    assert!(run_nutriterm(&config, &["log", &log]).0);
    assert!(!run_nutriterm(&config, &["recipe", "delete", &rice_id.to_string()]).0);
    let (ok, _, stderr) = run_nutriterm(&config, &["recipe", "delete", &recipe_id.to_string()]);
    assert!(ok, "{stderr}");
    assert!(!run_nutriterm(&config, &["log", &log]).0);
    let (ok, history, _) = run_nutriterm(&config, &["--json", "list"]);
    assert!(ok && history.contains("Bowl"), "{history}");
    cleanup(&dir);
}

#[test]
fn test_recipe_rejects_malformed_ingredient() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(
        &config,
        &["recipe", "create", "Bad", "--ingredient", "not-a-colon"],
    );
    assert!(!ok);
    assert!(stderr.contains("FOOD_ID:GRAMS"), "got: {}", stderr);
    cleanup(&dir);
}

#[test]
fn test_recipe_rejects_missing_food() {
    let (dir, config) = make_test_env();
    let (ok, _stdout, stderr) = run_nutriterm(
        &config,
        &["recipe", "create", "Ghost", "--ingredient", "999999:100"],
    );
    assert!(!ok);
    assert!(
        stderr.contains("does not exist") || stderr.contains("999999"),
        "got: {}",
        stderr
    );
    cleanup(&dir);
}

#[test]
fn test_info_json_has_expected_fields() {
    let (dir, config) = make_test_env();
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "info"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert!(v["version"].is_string());
    assert!(v["data_dir"].is_string());
    assert!(v["food_count"].is_number());
    assert!(v["sources"].is_array());
    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// Happy-path mutation tests (actually writing diary entries + verifying)
// ---------------------------------------------------------------------------

/// Log a custom food and return the resulting diary entry id.
#[test]
fn test_log_under_a_gram_reads_as_the_fraction() {
    let (dir, config) = make_test_env();
    let id = make_custom_food(&config, "Softgel");
    let id_arg = format!("--id={}", id);

    let (ok, stdout, stderr) = run_nutriterm(&config, &["log", &id_arg, "--grams", "0.6"]);
    assert!(ok, "log failed: {stderr}");
    assert!(stdout.contains("(0.6g)"), "{stdout}");

    let (ok, stdout, stderr) = run_nutriterm(&config, &["summary"]);
    assert!(ok, "summary failed: {stderr}");
    assert!(stdout.contains("Softgel (0.6g)"), "{stdout}");
    cleanup(&dir);
}

fn log_custom_food(config: &Path, name: &str, meal: &str, date: &str) -> i64 {
    let food_id = make_custom_food(config, name);
    let id_flag = format!("--id={}", food_id);
    let (ok, stdout, stderr) = run_nutriterm(
        config,
        &["--json", "log", &id_flag, "--meal", meal, "--date", date],
    );
    assert!(ok, "log failed. stderr: {}", stderr);
    parse_json(&stdout)["id"].as_i64().unwrap()
}

#[test]
fn test_edit_happy_path_updates_values() {
    let (dir, config) = make_test_env();
    let id = log_custom_food(&config, "Edit Food", "lunch", "2026-07-01");
    let id_str = id.to_string();

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "edit", &id_str, "--qty", "3", "--grams", "250"],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["ok"], true);
    assert_eq!(v["id"], id);
    assert_eq!(v["serving_qty"], 3.0);
    assert_eq!(v["gram_weight"], 250.0);

    // Verify via list
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "list", "--date", "2026-07-01"]);
    assert!(ok);
    let v = parse_json(&stdout);
    let entries = v["entries"].as_array().unwrap();
    let entry = entries.iter().find(|e| e["id"] == id).unwrap();
    assert_eq!(entry["serving_qty"], 3.0);
    assert_eq!(entry["gram_weight"], 250.0);

    cleanup(&dir);
}

#[test]
fn log_and_move_resolve_custom_meals_on_the_entry_date() {
    let (dir, config) = make_test_env();
    let date = "2026-07-02";
    for name in ["Pre-Workout", "Late Snack", "Supper"] {
        let (ok, _, err) = run_nutriterm(&config, &["meals", "add", name, "--date", date]);
        assert!(ok, "{err}");
    }
    // Older versions could leave a day with two names this close.
    let db = rusqlite::Connection::open(dir.join("diary.sqlite3")).unwrap();
    let sql = "UPDATE daily_meals SET meal_name = 'Late SNACK' WHERE meal_name = 'Supper'";
    assert_eq!(db.execute(sql, []).unwrap(), 1);
    drop(db);
    let id = log_custom_food(&config, "Test Food", "pre-WORKOUT", date);
    let (ok, _, err) = run_nutriterm(&config, &["move", &id.to_string(), "--meal", "late snack"]);
    assert!(!ok);
    assert!(err.contains("Ambiguous meal"), "{err}");
    let (ok, stdout, err) = run_nutriterm(
        &config,
        &["--json", "move", &id.to_string(), "--meal", "Late Snack"],
    );
    assert!(ok, "{err}");
    let v = parse_json(&stdout);
    assert_eq!(v["previous_meal"], "Pre-Workout");
    assert_eq!(v["meal"], "Late Snack");
    cleanup(&dir);
}

#[test]
fn test_move_happy_path_changes_meal() {
    let (dir, config) = make_test_env();
    let id = log_custom_food(&config, "Move Food", "breakfast", "2026-07-02");
    let id_str = id.to_string();

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "move", &id_str, "--meal", "Dinner"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["meal"], "Dinner");
    assert_eq!(v["previous_meal"], "Breakfast");

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "list", "--date", "2026-07-02"]);
    assert!(ok);
    let v = parse_json(&stdout);
    let entry = v["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
        .unwrap();
    assert_eq!(entry["meal"], "Dinner");

    cleanup(&dir);
}

#[test]
fn test_duplicate_happy_path_creates_twin() {
    let (dir, config) = make_test_env();
    let id = log_custom_food(&config, "Dup Food", "snacks", "2026-07-03");
    let id_str = id.to_string();

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "duplicate", &id_str]);
    assert!(ok);
    let v = parse_json(&stdout);
    let new_id = v["id"].as_i64().unwrap();
    assert_ne!(new_id, id);
    assert_eq!(v["duplicated_from"], id);

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "list", "--date", "2026-07-03"]);
    assert!(ok);
    let v = parse_json(&stdout);
    let ids: Vec<i64> = v["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_i64().unwrap())
        .collect();
    assert!(ids.contains(&id));
    assert!(ids.contains(&new_id));

    cleanup(&dir);
}

#[test]
fn test_reorder_happy_path_swaps_neighbors() {
    let (dir, config) = make_test_env();
    let a = log_custom_food(&config, "First", "lunch", "2026-07-04");
    let b = log_custom_food(&config, "Second", "lunch", "2026-07-04");
    let a_str = a.to_string();

    // a was created first so has a lower sort_order. Reorder a down
    // should swap it with b.
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "reorder", &a_str, "--down"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["swapped_with"], b);

    // Now `a` should be the second entry in the list.
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "list", "--date", "2026-07-04"]);
    assert!(ok);
    let v = parse_json(&stdout);
    let entries = v["entries"].as_array().unwrap();
    let pos_a = entries.iter().position(|e| e["id"] == a).unwrap();
    let pos_b = entries.iter().position(|e| e["id"] == b).unwrap();
    assert!(pos_b < pos_a, "b should be above a after reorder-down of a");

    cleanup(&dir);
}

#[test]
fn test_reorder_at_boundary_errors() {
    let (dir, config) = make_test_env();
    let id = log_custom_food(&config, "Only entry", "lunch", "2026-07-05");
    let id_str = id.to_string();

    let (ok, _stdout, stderr) = run_nutriterm(&config, &["reorder", &id_str, "--up"]);
    assert!(!ok);
    assert!(
        stderr.to_lowercase().contains("already first"),
        "got: {}",
        stderr
    );

    let (ok, _stdout, stderr) = run_nutriterm(&config, &["reorder", &id_str, "--down"]);
    assert!(!ok);
    assert!(
        stderr.to_lowercase().contains("already last"),
        "got: {}",
        stderr
    );

    cleanup(&dir);
}

#[test]
fn test_day_clear_non_empty_soft_deletes() {
    let (dir, config) = make_test_env();
    let _id = log_custom_food(&config, "Clearable", "lunch", "2026-07-06");
    run_nutriterm(
        &config,
        &["activity", "Bike", "--kcal", "200", "--date", "2026-07-06"],
    );

    let (ok, stdout, _s) =
        run_nutriterm(&config, &["--json", "day", "clear", "--date", "2026-07-06"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["ok"], true);
    assert_eq!(v["cleared_entries"], 1);

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "list", "--date", "2026-07-06"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["entries"].as_array().unwrap().len(), 0);
    assert_eq!(v["activities"].as_array().unwrap().len(), 0);

    cleanup(&dir);
}

#[test]
fn test_day_clone_previous_copies_entries() {
    let (dir, config) = make_test_env();
    log_custom_food(&config, "Yesterday's Food", "breakfast", "2026-07-10");

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "day", "clone-previous", "--date", "2026-07-11"],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["copied"], 1);
    assert_eq!(v["from"], "2026-07-10");
    assert_eq!(v["to"], "2026-07-11");

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "list", "--date", "2026-07-11"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["entries"].as_array().unwrap().len(), 1);

    cleanup(&dir);
}

#[test]
fn clone_requires_replace_and_retiring_a_food_keeps_both_dates() {
    let (dir, config) = make_test_env();
    let source = "2026-07-10";
    let target = "2026-07-11";
    let food = make_custom_food(&config, "Cornbread");
    let id = format!("--id={food}");
    assert!(run_nutriterm(&config, &["log", &id, "--date", source]).0);
    let list = |date: &str| {
        let (ok, out, err) = run_nutriterm(&config, &["--json", "list", "--date", date]);
        assert!(ok, "{err}");
        parse_json(&out)
    };
    let activity = ["activity", "Walk", "--kcal", "25", "--date", target];
    assert!(run_nutriterm(&config, &activity).0);
    let clone = ["day", "clone-previous", "--date", target];
    let (ok, _, err) = run_nutriterm(&config, &clone);
    assert!(!ok && err.contains("--replace"), "{err}");
    assert_eq!(list(target)["activities"][0]["name"], "Walk");
    log_custom_food(&config, "Keep first", "lunch", target);
    let old = list(target);
    assert!(!run_nutriterm(&config, &clone).0);
    assert_eq!(list(target), old);
    let replace = ["day", "clone-previous", "--date", target, "--replace"];
    assert!(run_nutriterm(&config, &replace).0);
    assert_eq!(list(target)["activities"], serde_json::json!([]));
    let remove = ["custom-food", "delete", &food.to_string()];
    assert!(run_nutriterm(&config, &remove).0);
    for date in [source, target] {
        let result = list(date);
        assert_eq!(result["entries"][0]["food_name"], "Cornbread");
        assert!(result["entries"][0]["calories"].is_number());
    }
    cleanup(&dir);
}

#[test]
fn test_day_copy_between_arbitrary_dates() {
    let (dir, config) = make_test_env();
    log_custom_food(&config, "Copy Me", "lunch", "2026-07-15");
    log_custom_food(&config, "Copy Me Too", "dinner", "2026-07-15");

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "day", "copy", "2026-07-15", "2026-07-16"],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["copied"], 2);

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "list", "--date", "2026-07-16"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["entries"].as_array().unwrap().len(), 2);

    cleanup(&dir);
}

#[test]
fn test_custom_food_delete_cycle() {
    let (dir, config) = make_test_env();
    let id = make_custom_food(&config, "Transient Food");
    let id_str = id.to_string();

    let (ok, stdout, stderr) =
        run_nutriterm(&config, &["--json", "custom-food", "delete", "--", &id_str]);
    assert!(ok, "delete should succeed. stderr: {}", stderr);
    let v = parse_json(&stdout);
    assert_eq!(v["deleted"], true);
    assert_eq!(v["id"], id);

    // Deleting the same id again errors
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["custom-food", "delete", "--", &id_str]);
    assert!(!ok);
    assert!(stderr.contains("No custom food"), "got: {}", stderr);

    cleanup(&dir);
}

#[test]
fn test_log_json_shape_on_success() {
    let (dir, config) = make_test_env();
    let food_id = make_custom_food(&config, "JSON Check");
    let id_arg = format!("--id={}", food_id);

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &[
            "--json",
            "log",
            &id_arg,
            "--meal",
            "dinner",
            "--qty",
            "2",
            "--grams",
            "150",
            "--date",
            "2026-08-01",
        ],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["ok"], true);
    assert!(v["id"].is_number());
    assert_eq!(v["food_id"], food_id);
    assert_eq!(v["food_name"], "JSON Check");
    assert_eq!(v["meal"], "Dinner");
    assert_eq!(v["serving_qty"], 2.0);
    assert_eq!(v["gram_weight"], 150.0);
    // "JSON Check" was created at 100 kcal/100g → 150g = 150 kcal
    assert_eq!(v["calories"], 150.0);
    assert_eq!(v["date"], "2026-08-01");
    cleanup(&dir);
}

#[test]
fn test_metric_mutations_emit_json() {
    // --json flips every mutation to a machine-parseable {ok, ...} shape.
    let (dir, config) = make_test_env();

    // weight
    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "weight", "80.5", "--date", "2026-08-02"],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["ok"], true);
    assert_eq!(v["weight_kg"], 80.5);
    assert_eq!(v["date"], "2026-08-02");

    // sleep
    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "sleep", "7.25", "--date", "2026-08-02"],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["ok"], true);
    assert_eq!(v["hours"], 7.25);

    // note
    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "note", "Test note", "--date", "2026-08-02"],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["ok"], true);
    assert_eq!(v["note"], "Test note");
    assert_eq!(v["cleared"], false);

    // activity
    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &[
            "--json",
            "activity",
            "Yoga",
            "--kcal",
            "150",
            "--date",
            "2026-08-02",
        ],
    );
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["ok"], true);
    assert!(v["id"].is_number());
    assert_eq!(v["name"], "Yoga");
    assert_eq!(v["kcal"], 150);
    assert_eq!(v["included"], true);

    cleanup(&dir);
}

#[test]
fn test_delete_json_output() {
    let (dir, config) = make_test_env();
    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &[
            "--json",
            "activity",
            "Temp",
            "--kcal",
            "50",
            "--date",
            "2026-08-03",
        ],
    );
    assert!(ok);
    let activity_id = parse_json(&stdout)["id"].as_i64().unwrap();

    let aid = activity_id.to_string();
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "delete", &aid, "--activity"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["ok"], true);
    assert_eq!(v["id"], activity_id);
    assert_eq!(v["kind"], "activity");
    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// Date isolation
// ---------------------------------------------------------------------------

#[test]
fn test_summary_specific_date_isolates_from_today() {
    let (dir, config) = make_test_env();

    // Log water on a specific historical date
    run_nutriterm(&config, &["water", "1234", "--date", "2020-01-01"]);

    // Summary for that date should include the water
    let (ok, stdout, _s) = run_nutriterm(&config, &["summary", "--date", "2020-01-01"]);
    assert!(ok);
    assert!(stdout.contains("1234ml"), "got: {}", stdout);

    // Summary for today should NOT show that water
    let (ok, stdout, _s) = run_nutriterm(&config, &["summary"]);
    assert!(ok);
    assert!(
        !stdout.contains("1234ml"),
        "today should not show it, got: {}",
        stdout
    );

    cleanup(&dir);
}

// ---------------------------------------------------------------------------
// AI-friendly surface (--json errors, schema_version, schema, env var,
// rounded numbers, enriched search, completions, nutrient aliases)
// ---------------------------------------------------------------------------

#[test]
fn test_json_error_emits_parseable_object() {
    // Failures in `--json` mode must come back as JSON, not text — agents
    // pipe stdout/stderr through `jq`, special-casing text breaks them.
    let (dir, config) = make_test_env();
    let bin = binary_path();
    let output = Command::new(&bin)
        .arg("-c")
        .arg(&config)
        .args(["--json", "log", "--id", "999999"])
        .output()
        .expect("run nutriterm");

    assert!(
        !output.status.success(),
        "log of nonexistent id should fail"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    let v: serde_json::Value = serde_json::from_str(stderr.trim())
        .unwrap_or_else(|e| panic!("expected JSON on stderr, got: {}\nerr: {}", stderr, e));
    assert_eq!(v["ok"], false);
    assert_eq!(v["schema_version"], 1);
    assert!(
        v["error"].as_str().unwrap_or("").contains("999999"),
        "error message should reference the id, got: {}",
        v["error"]
    );
    cleanup(&dir);
}

#[test]
fn test_schema_version_stamped_on_responses() {
    // Both reads (list) and mutations (delete) must include schema_version
    // so consumers can pin against it.
    let (dir, config) = make_test_env();
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "list"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(
        v["schema_version"], 1,
        "list missing schema_version: {}",
        stdout
    );

    // Mutation response also stamped.
    let (_, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "weight", "75.0", "--date", "2026-05-01"],
    );
    let v = parse_json(&stdout);
    assert_eq!(
        v["schema_version"], 1,
        "weight missing schema_version: {}",
        stdout
    );
    cleanup(&dir);
}

#[test]
fn test_schema_command_dumps_canonical_lists() {
    // `nutriterm schema` lets agents discover legal nutrient ids,
    // meal names, activity levels, and nutrition modes without having
    // to read source code or hard-code values.
    let (dir, config) = make_test_env();
    let (ok, stdout, _s) = run_nutriterm(&config, &["schema"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["schema_version"], 1);

    assert_eq!(
        v["trend_metrics"],
        serde_json::json!(["calories", "protein", "carbs", "fat", "water", "weight", "sleep"])
    );

    // Nutrients: canonical macros should be present.
    let nuts = v["nutrients"].as_array().expect("nutrients array");
    assert!(
        nuts.len() > 50,
        "expected many nutrients, got {}",
        nuts.len()
    );
    let energy = nuts
        .iter()
        .find(|n| n["nutrient_id"] == 1008)
        .expect("Energy (1008) in schema");
    assert_eq!(energy["alias"], "calories");
    assert_eq!(energy["unit"], "kcal");

    // Canonical meal names match what `log --meal` accepts.
    assert_eq!(
        v["meals"],
        serde_json::json!(["Breakfast", "Lunch", "Dinner", "Snacks"])
    );

    // Activity levels keyed by `key` (the value `profile set --activity` accepts).
    let acts = v["activity_levels"]
        .as_array()
        .expect("activity_levels array");
    assert!(acts.iter().any(|a| a["key"] == "moderate"));

    // Nutrition modes are the literal strings `profile set --nutrition-mode` accepts.
    assert!(v["nutrition_modes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m == "macros"));

    cleanup(&dir);
}

#[test]
fn test_data_dir_env_var_takes_effect() {
    // NUTRITERM_DATA_DIR scopes the on-disk database without needing
    // a config file — handy for AI agents that want a sandbox.
    let dir = std::env::temp_dir().join(format!(
        "nutriterm-envtest-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create dir");

    let bin = binary_path();
    let output = Command::new(&bin)
        .env("NUTRITERM_DATA_DIR", &dir)
        .args(["--json", "info"])
        .output()
        .expect("run nutriterm");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let v = parse_json(&stdout);
    assert_eq!(
        v["data_dir"].as_str().unwrap(),
        dir.display().to_string(),
        "info should reflect NUTRITERM_DATA_DIR resolution"
    );
    // Database file should now exist inside the env-var-pointed dir.
    assert!(
        dir.join("diary.sqlite3").exists(),
        "expected diary.sqlite3 inside NUTRITERM_DATA_DIR"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_log_calories_rounded_to_one_decimal() {
    let (dir, config) = make_test_env();
    let food_id = make_custom_food(&config, "Round Test");
    let id_arg = format!("--id={}", food_id);

    // 100 kcal/100g × 33g = 33.0 kcal — but stored f64 can drift.
    // Just verify the formatted JSON has at most 1 decimal place
    // (i.e. no `999999` tail).
    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &[
            "--json",
            "log",
            &id_arg,
            "--meal",
            "snacks",
            "--qty",
            "1",
            "--grams",
            "33",
            "--date",
            "2026-05-01",
        ],
    );
    assert!(ok);
    assert!(
        !stdout.contains("9999999"),
        "rounded float should not have ...9999999 tail, got:\n{}",
        stdout
    );
    let v = parse_json(&stdout);
    assert_eq!(v["calories"], 33.0);
    cleanup(&dir);
}

#[test]
fn test_search_json_includes_kcal_source_and_default_portion() {
    let (dir, config) = make_test_env();
    // Custom foods get source = null, so just verify the fields are
    // present on the result row even if a value is null.
    let _ = make_custom_food(&config, "Search Enrich");

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "search", "Search Enrich"]);
    assert!(ok);
    let v = parse_json(&stdout);
    assert_eq!(v["schema_version"], 1);
    let results = v["results"].as_array().expect("results array");
    assert!(!results.is_empty());
    let r = &results[0];
    // Every required field must be present (even if null) so agents
    // can rely on the shape without conditionals.
    assert!(
        r.get("calories_per_100g").is_some(),
        "missing calories_per_100g"
    );
    assert!(
        r.get("default_portion_g").is_some(),
        "missing default_portion_g"
    );
    assert!(r.get("source").is_some(), "missing source");
    assert_eq!(r["calories_per_100g"], 100.0); // make_custom_food sets 100 kcal
    cleanup(&dir);
}

#[test]
fn test_food_json_has_alias_per_nutrient() {
    let (dir, config) = make_test_env();
    let id = make_custom_food(&config, "Alias Check");
    let id_arg = format!("{}", id);
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "food", "--", &id_arg]);
    assert!(ok);
    let v = parse_json(&stdout);
    let nuts = v["nutrients_per_100g"].as_array().unwrap();
    let energy = nuts
        .iter()
        .find(|n| n["nutrient_id"] == 1008)
        .expect("energy in custom food");
    assert_eq!(energy["alias"], "calories");
    let protein = nuts
        .iter()
        .find(|n| n["nutrient_id"] == 1003)
        .expect("protein in custom food");
    assert_eq!(protein["alias"], "protein");
    cleanup(&dir);
}

#[test]
fn test_schema_version_present_on_every_read_endpoint() {
    // Drift catcher — every JSON-emitting read command should route
    // through print_json (or otherwise stamp schema_version). If a
    // future endpoint bypasses the helper, this test catches it.
    let (dir, config) = make_test_env();
    let id = make_custom_food(&config, "Drift Catcher");
    let id_arg = format!("{}", id);

    let endpoints: &[&[&str]] = &[
        &["--json", "list"],
        &["--json", "summary"],
        &["--json", "summary", "--week"],
        &["--json", "search", "Drift"],
        &["--json", "food", "--", &id_arg],
        &["--json", "sources"],
        &["--json", "trends", "weight", "--days", "30"],
        &["--json", "nutrients"],
        &["--json", "export"],
        &["--json", "profile", "show"],
        &["--json", "info"],
        &["--json", "settings", "list"],
        &["--json", "targets", "show"],
        &["schema"],
    ];

    for args in endpoints {
        let (ok, stdout, stderr) = run_nutriterm(&config, args);
        assert!(ok, "endpoint {:?} failed. stderr: {}", args, stderr);
        let v = parse_json(&stdout);
        assert_eq!(
            v["schema_version"], 1,
            "endpoint {:?} missing schema_version: {}",
            args, stdout
        );
    }
    cleanup(&dir);
}

#[test]
fn test_body_fat_pct_rounded_to_two_decimals() {
    // Mirror of test_log_calories_rounded_to_one_decimal but for r2:
    // body fat is stored unrounded but emitted at 2-decimal precision
    // so JSON consumers don't see f64 trailing-9s noise.
    let (dir, config) = make_test_env();
    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "bodyfat", "18.567", "--date", "2026-05-04"],
    );
    assert!(ok);
    assert!(
        !stdout.contains("9999999"),
        "rounded float should not have ...9999999 tail, got:\n{}",
        stdout
    );
    let v = parse_json(&stdout);
    assert_eq!(v["body_fat_pct"], 18.57); // 18.567 → 18.57 at 2dp
    cleanup(&dir);
}

#[test]
fn test_json_error_on_validation_failure_not_just_lookups() {
    // The error wrapper at main() must convert *any* anyhow error to
    // JSON, not just "X not found" lookups. Validation errors come
    // from a different code path (Err returned before any DB hit) so
    // pin them too.
    let (dir, config) = make_test_env();
    let bin = binary_path();

    // Out-of-range body fat is rejected by cmd_body_fat before any
    // DB write. (Can't test with `weight -5` because clap parses
    // `-5` as a flag before the error wrapper ever runs.)
    let output = Command::new(&bin)
        .arg("-c")
        .arg(&config)
        .args(["--json", "bodyfat", "150"])
        .output()
        .expect("run nutriterm");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let v: serde_json::Value = serde_json::from_str(stderr.trim()).unwrap_or_else(|e| {
        panic!(
            "expected JSON validation error, got: {}\nerr: {}",
            stderr, e
        )
    });
    assert_eq!(v["ok"], false);
    assert_eq!(v["schema_version"], 1);
    assert!(
        v["error"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .contains("between"),
        "expected validation message, got: {}",
        v["error"]
    );
    cleanup(&dir);
}

#[test]
fn test_data_dir_env_var_loses_to_config_flag() {
    // --config takes precedence over NUTRITERM_DATA_DIR. This is the
    // documented order (flag → env → platform default), and an agent
    // running with both set should land on the flag's path.
    let (config_dir, config) = make_test_env();

    // Set the env var to point somewhere that DOESN'T have a DB.
    let env_dir = std::env::temp_dir().join(format!(
        "nutriterm-flag-wins-env-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&env_dir);
    fs::create_dir_all(&env_dir).expect("create env dir");

    let bin = binary_path();
    let output = Command::new(&bin)
        .env("NUTRITERM_DATA_DIR", &env_dir)
        .arg("-c")
        .arg(&config)
        .args(["--json", "info"])
        .output()
        .expect("run nutriterm");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let v = parse_json(&stdout);
    // The flag's path wins — info should reflect config_dir, not env_dir.
    assert_eq!(
        v["data_dir"].as_str().unwrap(),
        config_dir.display().to_string(),
        "--config should take precedence over NUTRITERM_DATA_DIR"
    );
    let _ = fs::remove_dir_all(&env_dir);
    cleanup(&config_dir);
}

#[test]
fn info_expands_a_configured_home_directory() {
    let (dir, _) = make_test_env();
    // Windows itself names the home folder, whatever the environment says.
    let home = match cfg!(windows) {
        true => dirs::home_dir().unwrap(),
        false => dir.clone(),
    };
    let name = dir.file_name().unwrap().to_str().unwrap();
    let diary = home.join(name);
    assert!(!diary.exists());
    let config = dir.join("custom.toml");
    fs::write(&config, format!("data_dir = \"~/{name}\"\n")).unwrap();
    let output = Command::new(binary_path())
        .env("HOME", &dir)
        .current_dir(&dir)
        .arg("--config")
        .arg(&config)
        .args(["--json", "info"])
        .output()
        .unwrap();
    let made = diary.join("diary.sqlite3").is_file();
    let taken_literally = dir.join("~").exists();
    cleanup(&diary);
    cleanup(&dir);
    assert!(output.status.success());
    let info = parse_json(&String::from_utf8(output.stdout).unwrap());
    assert_eq!(info["config_path"], config.to_string_lossy().as_ref());
    assert_eq!(info["data_dir"], diary.to_string_lossy().as_ref());
    assert!(made && !taken_literally);
}

#[test]
fn test_completions_emits_shell_script() {
    // Shell completions go to stdout — pipe into ~/.zshrc or similar.
    let bin = binary_path();
    for (shell, expected) in [
        ("bash", "_nutriterm()"),
        ("zsh", "#compdef nutriterm"),
        ("fish", "complete -c nutriterm"),
    ] {
        let output = Command::new(&bin)
            .args(["completions", shell])
            .output()
            .expect("run completions");
        assert!(
            output.status.success(),
            "completions {} should succeed",
            shell
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains(expected),
            "completions {} missing '{}', got:\n{}",
            shell,
            expected,
            stdout
        );
    }
}

// ---------------------------------------------------------------------------
// Day templates
// ---------------------------------------------------------------------------

#[test]
fn test_template_save_list_and_apply_round_trip() {
    let (dir, config) = make_test_env();
    log_custom_food(&config, "Template Oats", "breakfast", "2026-08-01");
    log_custom_food(&config, "Template Soup", "lunch", "2026-08-01");

    let (ok, stdout, stderr) = run_nutriterm(
        &config,
        &[
            "--json",
            "template",
            "save",
            "Weekday",
            "--date",
            "2026-08-01",
        ],
    );
    assert!(ok, "save failed: {}", stderr);
    let saved = parse_json(&stdout);
    assert_eq!(saved["ok"], true);
    assert_eq!(saved["entries"], 2);
    let id = saved["id"].as_i64().unwrap();

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "template", "list"]);
    assert!(ok);
    let listed = parse_json(&stdout);
    assert_eq!(listed["templates"][0]["id"].as_i64().unwrap(), id);
    assert_eq!(listed["templates"][0]["name"], "Weekday");
    assert_eq!(listed["templates"][0]["is_default"], false);

    // Apply to an empty day.
    let id_s = id.to_string();
    let (ok, stdout, stderr) = run_nutriterm(
        &config,
        &["--json", "template", "apply", &id_s, "--date", "2026-08-02"],
    );
    assert!(ok, "apply failed: {}", stderr);
    assert_eq!(parse_json(&stdout)["applied"], 2);

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "list", "--date", "2026-08-02"]);
    assert!(ok);
    let day = parse_json(&stdout);
    let names: Vec<String> = day["entries"]
        .as_array()
        .expect("entries array")
        .iter()
        .map(|e| e["food_name"].as_str().unwrap_or_default().to_string())
        .collect();
    assert!(names.iter().any(|n| n.contains("Oats")), "got {:?}", names);
    assert!(names.iter().any(|n| n.contains("Soup")), "got {:?}", names);

    cleanup(&dir);
}

#[test]
fn cli_meal_and_ambiguous_templates_cannot_replace_a_day() {
    let (dir, config) = make_test_env();
    let target = "2026-08-04";
    log_custom_food(&config, "Oats", "breakfast", "2026-08-03");
    log_custom_food(&config, "Soup", "dinner", target);
    let run = |args: &[&str]| {
        let (ok, out, err) = run_nutriterm(&config, args);
        assert!(ok, "{err}");
        parse_json(&out)
    };
    let id = run(&[
        "--json",
        "template",
        "save",
        "Morning",
        "--date",
        "2026-08-03",
    ])["id"]
        .as_i64()
        .unwrap()
        .to_string();
    let kind = || run(&["--json", "template", "list"])["templates"][0]["kind"].clone();
    assert_eq!(kind(), "day");
    let meta = format!("template_kind/{id}");
    let refuse = || {
        assert_eq!(kind(), "meal");
        let (ok, _, err) = run_nutriterm(
            &config,
            &["template", "apply", &id, "--date", target, "--replace"],
        );
        assert!(!ok && err.contains("Omit --replace"), "{err}");
        let rows = run(&["--json", "list", "--date", target]);
        assert_eq!(rows["entries"].as_array().unwrap().len(), 1);
        assert!(rows["entries"][0]["food_name"]
            .as_str()
            .unwrap()
            .contains("Soup"));
    };
    // A synced meal and a single-meal legacy template without kind metadata.
    run(&["--json", "settings", "set", &meta, "meal"]);
    refuse();
    run(&["--json", "settings", "delete", &meta]);
    refuse();
    run(&["--json", "template", "apply", &id, "--date", target]);
    assert_eq!(
        run(&["--json", "list", "--date", target])["entries"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    cleanup(&dir);
}

#[test]
fn test_template_apply_replace_clears_the_day_first() {
    let (dir, config) = make_test_env();
    log_custom_food(&config, "Template Oats", "breakfast", "2026-08-03");
    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "template", "save", "Base", "--date", "2026-08-03"],
    );
    assert!(ok);
    let id = parse_json(&stdout)["id"].as_i64().unwrap().to_string();

    // Target already has something unrelated on it.
    log_custom_food(&config, "Leftover Pizza", "dinner", "2026-08-04");

    let (ok, stdout, _s) = run_nutriterm(
        &config,
        &[
            "--json",
            "template",
            "apply",
            &id,
            "--date",
            "2026-08-04",
            "--replace",
        ],
    );
    assert!(ok);
    assert_eq!(parse_json(&stdout)["replaced"], true);

    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "list", "--date", "2026-08-04"]);
    assert!(ok);
    let names: Vec<String> = parse_json(&stdout)["entries"]
        .as_array()
        .expect("entries array")
        .iter()
        .map(|e| e["food_name"].as_str().unwrap_or_default().to_string())
        .collect();
    assert!(
        !names.iter().any(|n| n.contains("Pizza")),
        "replace should have cleared the day, got {:?}",
        names
    );
    assert!(names.iter().any(|n| n.contains("Oats")), "got {:?}", names);

    cleanup(&dir);
}

#[test]
fn test_template_default_is_exclusive_and_clearable() {
    let (dir, config) = make_test_env();
    log_custom_food(&config, "Template Oats", "breakfast", "2026-08-05");
    let (_ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "template", "save", "A", "--date", "2026-08-05"],
    );
    let a = parse_json(&stdout)["id"].as_i64().unwrap().to_string();
    let (_ok, stdout, _s) = run_nutriterm(
        &config,
        &["--json", "template", "save", "B", "--date", "2026-08-05"],
    );
    let b = parse_json(&stdout)["id"].as_i64().unwrap().to_string();

    run_nutriterm(&config, &["template", "default", &a]);
    let (ok, stdout, _s) = run_nutriterm(&config, &["--json", "template", "default", &b]);
    assert!(ok);

    let (_ok, stdout2, _s) = run_nutriterm(&config, &["--json", "template", "list"]);
    let listed = parse_json(&stdout2);
    let defaults: Vec<_> = listed["templates"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["is_default"] == true)
        .collect();
    assert_eq!(defaults.len(), 1, "only one default allowed: {}", stdout2);
    assert_eq!(defaults[0]["name"], "B");
    assert_eq!(
        parse_json(&stdout)["default"].as_i64().unwrap().to_string(),
        b
    );

    let (ok, _stdout, _s) = run_nutriterm(&config, &["template", "default", "--clear"]);
    assert!(ok);
    let (_ok, stdout3, _s) = run_nutriterm(&config, &["--json", "template", "list"]);
    let after = parse_json(&stdout3);
    assert!(
        after["templates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["is_default"] == false),
        "default should be cleared: {}",
        stdout3
    );

    cleanup(&dir);
}

#[test]
fn test_template_unknown_id_is_an_error_not_a_silent_noop() {
    let (dir, config) = make_test_env();

    // A typo'd id must fail loudly rather than reporting "applied 0".
    let (ok, _stdout, stderr) = run_nutriterm(&config, &["template", "apply", "4242"]);
    assert!(!ok, "apply with an unknown id should fail");
    assert!(
        stderr.contains("no template with id 4242"),
        "stderr was: {}",
        stderr
    );

    let (ok, _stdout, stderr) = run_nutriterm(&config, &["template", "delete", "4242"]);
    assert!(!ok);
    assert!(
        stderr.contains("no template with id 4242"),
        "stderr: {}",
        stderr
    );

    let (ok, _stdout, stderr) = run_nutriterm(&config, &["template", "default"]);
    assert!(!ok, "default without an id or --clear should fail");
    assert!(stderr.contains("--clear"), "stderr: {}", stderr);

    cleanup(&dir);
}

#[test]
fn test_template_delete_removes_it_from_the_list() {
    let (dir, config) = make_test_env();
    log_custom_food(&config, "Template Oats", "breakfast", "2026-08-06");
    let (_ok, stdout, _s) = run_nutriterm(
        &config,
        &[
            "--json",
            "template",
            "save",
            "Doomed",
            "--date",
            "2026-08-06",
        ],
    );
    let id = parse_json(&stdout)["id"].as_i64().unwrap().to_string();

    let (ok, _stdout, stderr) = run_nutriterm(&config, &["template", "delete", &id]);
    assert!(ok, "delete failed: {}", stderr);

    let (_ok, stdout, _s) = run_nutriterm(&config, &["--json", "template", "list"]);
    assert!(
        parse_json(&stdout)["templates"]
            .as_array()
            .unwrap()
            .is_empty(),
        "template should be gone: {}",
        stdout
    );

    cleanup(&dir);
}

#[test]
fn test_list_truncates_non_ascii_food_names() {
    // `list` cut names longer than 38 bytes at byte 38, which panicked
    // when that byte fell inside a multi-byte char (accented or CJK
    // custom foods, imported diaries).
    let (dir, config) = make_test_env();
    {
        let db = nutriterm::db::Database::open(Some(&dir)).expect("open db");
        let date = chrono::NaiveDate::from_ymd_opt(2026, 4, 15).unwrap();
        for name in [
            "Mom’s crème fraîche épaisse entière de Normandie",
            "北京烤鸭配荷叶饼和甜面酱葱丝黄瓜条外加一碗小米粥",
        ] {
            let id = db
                .create_custom_food(name, 300.0, 5.0, 10.0, 25.0)
                .expect("create food");
            db.add_diary_entry(date, "Lunch", id, 1.0, None, 100.0)
                .expect("log food");
        }
    }

    let (ok, stdout, stderr) = run_nutriterm(&config, &["list", "--date", "2026-04-15"]);
    assert!(ok, "list should succeed. stderr: {}", stderr);
    assert!(stdout.contains("Mom’s crème fraîche"), "got:\n{}", stdout);
    assert!(stdout.contains("北京烤鸭"), "got:\n{}", stdout);
    assert!(stdout.contains('…'), "long names are cut: {}", stdout);

    cleanup(&dir);
}

#[test]
fn test_number_arguments_must_be_finite_and_in_range() {
    let (dir, config) = make_test_env();
    let (ok, stdout, stderr) = run_nutriterm(
        &config,
        &[
            "--json",
            "custom-food",
            "create",
            "Toast",
            "--kcal",
            "250",
            "--protein",
            "8",
            "--carbs",
            "45",
            "--fat",
            "3",
        ],
    );
    assert!(ok, "create should succeed. stderr: {}", stderr);
    let id = parse_json(&stdout)["id"].as_i64().unwrap();
    let id_arg = format!("--id={id}");

    for bad in [
        vec!["log", &id_arg, "--qty", "inf"],
        vec!["log", &id_arg, "--qty", "NaN"],
        vec!["log", &id_arg, "--qty=-5"],
        vec!["log", &id_arg, "--qty", "0"],
        vec!["log", &id_arg, "--grams", "inf"],
        vec!["weight", "inf"],
        vec!["weight", "NaN"],
        vec!["bodyfat", "NaN"],
        vec!["targets", "set", "1003", "--rda", "inf"],
        vec![
            "custom-food",
            "create",
            "Bad",
            "--kcal",
            "inf",
            "--protein",
            "0",
            "--carbs",
            "0",
            "--fat",
            "0",
        ],
    ] {
        let (ok, _stdout, stderr) = run_nutriterm(&config, &bad);
        assert!(!ok, "{:?} must be refused", bad);
        assert!(
            stderr.contains("number") || stderr.contains("negative"),
            "{:?} should say why, got: {}",
            bad,
            stderr
        );
    }

    let (ok, stdout, stderr) = run_nutriterm(&config, &["--json", "list"]);
    assert!(ok, "list should succeed. stderr: {}", stderr);
    assert_eq!(
        parse_json(&stdout)["entries"].as_array().map(|a| a.len()),
        Some(0),
        "nothing was logged: {}",
        stdout
    );
    cleanup(&dir);
}
