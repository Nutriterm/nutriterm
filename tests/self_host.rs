//! Run with NUTRITERM_TEST_SERVER=/absolute/path/to/nutriterm-sync
//! cargo test --locked --test self_host -- --ignored
#![cfg(unix)]
use anyhow::{ensure, Context, Result};
use nutriterm::{connection, db::Database, desktop};
use serde_json::{json, Value};
use std::{
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command},
    time::Duration,
};

struct Host {
    binary: PathBuf,
    data: PathBuf,
    address: String,
    child: Option<Child>,
}

impl Host {
    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.binary);
        cmd.env("NUTRITERM_SYNC_DATA", &self.data)
            .env("NUTRITERM_SYNC_LISTEN", &self.address);
        cmd
    }

    fn start(&mut self) -> Result<()> {
        self.child = Some(self.command().arg("serve").spawn()?);
        for _ in 0..1500 {
            if let Some(status) = self.child.as_mut().unwrap().try_wait()? {
                anyhow::bail!("Test server exited during startup: {status}");
            }
            if TcpStream::connect(&self.address).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        anyhow::bail!("Test server did not start")
    }

    fn stop(&mut self) -> Result<()> {
        if let Some(mut child) = self.child.take() {
            ensure!(Command::new("kill")
                .args(["-TERM", &child.id().to_string()])
                .status()?
                .success());
            child.wait()?;
        }
        Ok(())
    }

    fn pair(&self, dir: &Path, name: &str) -> Result<()> {
        let key = dir.join("device.token");
        ensure!(self
            .command()
            .args(["pair", name])
            .arg(&key)
            .status()?
            .success());
        cli(
            dir,
            &[
                "sync",
                "connect",
                "--server",
                &format!("http://{}", self.address),
                "--token-file",
                key.to_str().unwrap(),
            ],
        )?;
        Ok(())
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn cli(dir: &Path, args: &[&str]) -> Result<Value> {
    let result = Command::new(env!("CARGO_BIN_EXE_nutriterm"))
        .arg("--config")
        .arg(dir.join("empty.toml"))
        .arg("--json")
        .args(args)
        .env("NUTRITERM_DATA_DIR", dir)
        .output()?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(serde_json::from_slice(&result.stdout)?)
}

fn status(dir: &Path) -> Result<String> {
    let result = Command::new(env!("CARGO_BIN_EXE_nutriterm"))
        .arg("--config")
        .arg(dir.join("empty.toml"))
        .args(["sync", "status"])
        .env("NUTRITERM_DATA_DIR", dir)
        .output()?;
    Ok(String::from_utf8(result.stdout)?)
}

fn apply(dir: &Path) -> Result<()> {
    let plan = cli(dir, &["sync", "preview"])?;
    assert_eq!(plan["applied"], false);
    assert_eq!(plan["conflicts"], json!([]));
    let id = plan["preview_id"].as_str().unwrap();
    let mut args = vec!["sync", "apply", "--preview", id];
    if plan["removed_local"] != 0 || plan["removed_remote"] != 0 {
        assert!(cli(dir, &args).is_err());
        args.push("--confirm-removals");
    }
    assert_eq!(cli(dir, &args)?["applied"], true);
    Ok(())
}

#[test]
#[ignore = "requires a compiled Go server"]
fn desktop_to_terminal_offline_edits_recovery_and_revocation() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let a = tmp.path().join("desktop");
    let b = tmp.path().join("terminal");
    let db = Database::open(Some(&a))?;
    let other = Database::open(Some(&b))?;
    let day = "2042-06-10";
    let date = day.parse()?;
    desktop::initialize(&db)?;
    let food = &desktop::dispatch(&db, "search", json!(["apple", 5]))?[0]["id"];
    desktop::dispatch(
        &db,
        "addDiaryEntry",
        json!([{
            "date":day, "meal":"Lunch", "food_id":food, "serving_qty":80,
            "serving_unit":"g", "gram_weight":80
        }]),
    )?;
    desktop::dispatch(&db, "setDailyMealTime", json!([day, "Lunch", "12:45"]))?;
    assert_eq!(cli(&a, &["sync", "status"])?["connected"], false);
    let mut host = Host {
        binary: std::env::var_os("NUTRITERM_TEST_SERVER")
            .context("Missing server path")?
            .into(),
        data: tmp.path().join("first"),
        address: TcpListener::bind("127.0.0.1:0")?.local_addr()?.to_string(),
        child: None,
    };
    host.start()?;
    host.pair(&a, "desktop")?;
    host.pair(&b, "terminal")?;
    let original = connection::pairing_id(&b)?.unwrap();
    assert!(connection::exchange_paired(&other, &b, &original).is_err());
    assert!(cli(&a, &["sync", "now"]).is_err());
    let first = "before the first transfer";
    assert!(status(&a)?.contains(first));
    apply(&a)?;
    apply(&b)?;
    assert!(!status(&a)?.contains(first));
    let stored: Value = serde_json::from_slice(&std::fs::read(host.data.join("diary.json"))?)?;
    assert_eq!(stored["schema"], 3);
    let timed_meal = |database| -> Result<Value> {
        let view = desktop::dispatch(database, "day", json!([day]))?;
        Ok(view["tables"]["daily_meals"]
            .as_array()
            .unwrap()
            .iter()
            .find(|meal| meal["meal_name"] == "Lunch")
            .unwrap()["meal_time"]
            .clone())
    };
    assert_eq!(timed_meal(&other)?, "12:45");
    let entry = other.get_diary_entries(date)?[0].id.to_string();
    host.stop()?;
    cli(&b, &["edit", &entry, "--grams", "147"])?;
    assert!(cli(&b, &["sync", "now"]).is_err());
    host.start()?;
    cli(&b, &["sync", "now"])?;
    assert_eq!(cli(&b, &["sync", "now"])?["uploaded"], 0);
    connection::exchange(&db, &a, true, None, None)?;
    connection::exchange(&db, &a, true, None, None)?;
    let view = desktop::dispatch(&db, "day", json!([day]))?;
    let rows = view["tables"]["diary_entries"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["gram_weight"], 147.);
    assert_eq!(timed_meal(&db)?, "12:45");
    let totals = |database| desktop::dispatch(database, "history", json!([day, day]));
    assert_eq!(totals(&db)?, totals(&other)?);

    let stale = cli(&b, &["sync", "preview"])?;
    cli(&b, &["sync", "disconnect"])?;
    let address = format!("http://{}", host.address);
    connection::connect(&b, &address, &b.join("device.token"))?;
    assert!(connection::exchange_paired(&other, &b, &original).is_err());
    assert!(cli(&b, &["sync", "now"]).is_err());
    let old = stale["preview_id"].as_str().unwrap();
    assert!(cli(&b, &["sync", "apply", "--preview", old]).is_err());
    apply(&b)?;
    let stale = cli(&b, &["sync", "preview"])?;
    db.save_note(date, "test edit")?;
    cli(&a, &["sync", "now"])?;
    assert!(cli(
        &b,
        &[
            "sync",
            "apply",
            "--preview",
            stale["preview_id"].as_str().unwrap()
        ]
    )
    .is_err());
    other.save_note(date, "other test edit")?;
    assert!(cli(&b, &["sync", "now"]).is_err());
    let plan = cli(&b, &["sync", "preview"])?;
    assert_eq!(plan["conflicts"].as_array().unwrap().len(), 1);
    let preview = Command::new(env!("CARGO_BIN_EXE_nutriterm"))
        .arg("--config")
        .arg(b.join("empty.toml"))
        .args(["sync", "preview"])
        .env("NUTRITERM_DATA_DIR", &b)
        .output()?;
    assert!(preview.status.success());
    let text = String::from_utf8(preview.stdout)?;
    assert!(text.contains("sync preview --prefer local"));
    assert!(text.contains("sync preview --prefer remote"));
    assert!(!text.contains("sync apply") && !text.contains("0 removed"));
    cli(
        &b,
        &[
            "sync",
            "apply",
            "--preview",
            plan["preview_id"].as_str().unwrap(),
            "--prefer",
            "remote",
        ],
    )?;
    assert_eq!(db.get_note(date), other.get_note(date));

    // Auto sync can merge unrelated records, but must stop on conflicting
    // edits. The user can choose a different side for each disputed day.
    let next = date.succ_opt().unwrap();
    db.save_note(date, "first day on desktop")?;
    db.save_note(next, "second day on desktop")?;
    cli(&a, &["sync", "now"])?;
    other.save_note(date, "first day on terminal")?;
    other.save_note(next, "second day on terminal")?;
    let pairing = connection::pairing_id(&b)?.unwrap();
    let conflict = connection::exchange_paired(&other, &b, &pairing)?;
    assert!(!conflict.applied);
    assert_eq!(conflict.conflicts.len(), 2);
    let choices = serde_json::from_value(json!({
        format!("note/{date}"): "local",
        format!("note/{next}"): "remote"
    }))?;
    let applied =
        connection::exchange_choices(&other, &b, true, Some(choices), Some(&conflict.preview_id))?;
    assert!(applied.applied);
    assert_eq!(
        connection::exchange_paired(&other, &b, &pairing)?.uploaded,
        0
    );
    cli(&a, &["sync", "now"])?;
    assert_eq!(db.get_note(date).as_deref(), Some("first day on terminal"));
    assert_eq!(db.get_note(next).as_deref(), Some("second day on desktop"));
    assert_eq!(other.get_note(next), db.get_note(next));

    cli(&b, &["delete", &entry])?;
    assert!(cli(&b, &["sync", "now"]).is_err());
    assert_eq!(cli(&b, &["sync", "preview"])?["removed_remote"], 1);
    apply(&b)?;
    cli(&a, &["sync", "disconnect"])?;
    let next_addr = TcpListener::bind("127.0.0.1:0")?.local_addr()?.to_string();
    host.stop()?;
    host.address = next_addr;
    host.start()?;
    let alias = format!("http://{}", host.address);
    connection::connect(&a, &alias, &a.join("device.token"))?;
    apply(&a)?;
    assert!(db.get_diary_entries(date)?.is_empty());
    let snapshot = tmp.path().join("recovery.json");
    assert!(host
        .command()
        .arg("backup")
        .arg(&snapshot)
        .status()?
        .success());
    assert!(!host
        .command()
        .arg("restore")
        .arg(&snapshot)
        .output()?
        .status
        .success());
    host.stop()?;
    host.data = tmp.path().join("recovered");
    assert!(host
        .command()
        .arg("restore")
        .arg(&snapshot)
        .status()?
        .success());
    host.start()?;
    assert!(cli(&a, &["sync", "now"]).is_err());
    let previous = db
        .conn()
        .query_row("SELECT diary_id FROM sync_diaries", [], |row| {
            row.get::<_, String>(0)
        })?;
    let restored: Value = serde_json::from_slice(&std::fs::read(host.data.join("diary.json"))?)?;
    assert_ne!(restored["diary_id"], previous);
    assert_eq!(restored["schema"], 3);
    let c = tmp.path().join("new");
    let recovered = Database::open(Some(&c))?;
    host.pair(&c, "replacement")?;
    apply(&c)?;
    assert_eq!(db.get_note(date), recovered.get_note(date));
    assert!(host
        .command()
        .args(["revoke", "replacement"])
        .status()?
        .success());
    assert!(cli(&c, &["sync", "now"]).is_err());
    cli(&c, &["sync", "disconnect"])?;
    assert!(connection::server(&c)?.is_none());
    assert_eq!(db.get_note(date), recovered.get_note(date));
    Ok(())
}
