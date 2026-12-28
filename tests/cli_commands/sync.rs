//! The sync commands. Most need the compiled Go server. Run them with
//! NUTRITERM_TEST_SERVER=/absolute/path/to/nutriterm-sync
//! cargo test --locked --test cli_commands -- --ignored
#![cfg(unix)]
use crate::support::{run, Diary, DAY};
use serde_json::{json, Value};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Server {
    root: tempfile::TempDir,
    address: String,
    running: Option<Child>,
}

impl Server {
    fn start() -> Self {
        let address = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let mut server = Self {
            root: tempfile::tempdir().unwrap(),
            address: address.to_string(),
            running: None,
        };
        server.resume();
        server
    }

    fn command(&self) -> Command {
        let binary = std::env::var_os("NUTRITERM_TEST_SERVER").expect("NUTRITERM_TEST_SERVER");
        let mut command = Command::new(PathBuf::from(binary));
        command
            .env("NUTRITERM_SYNC_DATA", self.root.path().join("data"))
            .env("NUTRITERM_SYNC_LISTEN", &self.address)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    fn resume(&mut self) {
        self.running = Some(self.command().arg("serve").spawn().unwrap());
        for _ in 0..1500 {
            if TcpStream::connect(&self.address).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the test server did not start");
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.running.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    fn pair(&self, diary: &Diary, name: &str) {
        let key = diary.root().join("device.token");
        assert!(self
            .command()
            .args(["pair", name])
            .arg(&key)
            .status()
            .unwrap()
            .success());
        let text = diary.ok(&[
            "sync",
            "connect",
            "--server",
            &self.url(),
            "--token-file",
            key.to_str().unwrap(),
        ]);
        assert!(
            text.contains(&self.url()) && text.contains("sync preview"),
            "{text}"
        );
        let status = diary.json(&["sync", "status"]);
        assert_eq!(
            (&status["connected"], &status["server"]),
            (&json!(true), &json!(self.url()))
        );
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The command a preview prints is the one to run next.
fn printed(preview: &str) -> Vec<String> {
    let line = preview
        .lines()
        .find(|line| line.starts_with("nutriterm sync apply"))
        .unwrap_or_else(|| panic!("{preview}"));
    line.split(' ').skip(1).map(str::to_owned).collect()
}

fn weight(diary: &Diary) -> Value {
    diary.json(&["summary", "--date", DAY])["weight_kg"].clone()
}

/// Two devices that agree on the sample day.
fn pair_of_devices(server: &Server) -> (Diary, Diary) {
    // Copies of one diary know each other's records.
    let (laptop, desk) = (Diary::sample(), Diary::sample());
    server.pair(&laptop, "laptop");
    server.pair(&desk, "desk");
    for diary in [&laptop, &desk] {
        let before = diary.records();
        let preview = diary.ok(&["sync", "preview"]);
        assert_eq!(before, diary.records(), "a preview changes nothing");
        let done = diary.ok(&printed(&preview));
        assert!(done.starts_with("Synced"), "{done}");
    }
    laptop.ok(&["sync", "now"]);
    (laptop, desk)
}

#[test]
#[ignore = "requires a compiled Go server"]
fn preview_apply_and_every_choice() {
    let server = Server::start();
    let (laptop, desk) = pair_of_devices(&server);
    let report = laptop.json(&["sync", "now"]);
    assert_eq!(
        (
            &report["applied"],
            &report["uploaded"],
            &report["downloaded"]
        ),
        (&json!(true), &json!(0), &json!(0))
    );

    // The same weight, corrected differently on both.
    for (choice, there, here, kept) in [
        ("local", "90.5", "70.5", 70.5),
        ("remote", "91.5", "71.5", 91.5),
    ] {
        laptop.ok(&["weight", there, "--date", DAY]);
        laptop.ok(&["sync", "now"]);
        desk.ok(&["weight", here, "--date", DAY]);
        let error = desk.fails(&["sync", "now"]);
        assert!(
            error.contains("1 conflicting") && error.contains("sync preview"),
            "{error}"
        );
        let unresolved = desk.ok(&["sync", "preview"]);
        let values = format!("This device {here} · Server {there}");
        assert!(unresolved.contains(&values), "{unresolved}");
        assert!(
            unresolved.contains("--prefer local") && unresolved.contains("--prefer remote"),
            "{unresolved}"
        );
        let plan = desk.json(&["sync", "preview"]);
        assert_eq!(plan["applied"], false);
        assert_eq!(plan["conflicts"].as_array().unwrap().len(), 1);
        // Without a side, applying must not guess.
        let id = plan["preview_id"].as_str().unwrap();
        desk.fails(&["sync", "apply", "--preview", id]);
        assert_eq!(weight(&desk).to_string(), here);
        let command = printed(&desk.ok(&["sync", "preview", "--prefer", choice]));
        assert!(command.windows(2).any(|pair| pair == ["--prefer", choice]));
        desk.ok(&command);
        laptop.ok(&["sync", "now"]);
        assert_eq!(
            (weight(&desk), weight(&laptop)),
            (json!(kept), json!(kept)),
            "{choice}"
        );
        // A used preview is spent.
        desk.fails(&command);
    }
}

/// Pasted into a shell, a printed command has to reach the same diary.
#[test]
#[ignore = "requires a compiled Go server"]
fn a_printed_command_keeps_the_config_file() {
    let server = Server::start();
    let diary = Diary::sample();
    server.pair(&diary, "laptop");
    let config = diary.root().join("laptop.toml");
    std::fs::write(&config, format!("data_dir = {:?}\n", diary.path())).unwrap();
    let config = config.to_str().unwrap();
    // Without the file these would mean the diary in the default folder.
    let elsewhere =
        |args: &[String]| run(diary.command().env_remove("NUTRITERM_DATA_DIR").args(args));
    let preview = ["sync", "preview", "--config", config].map(str::to_owned);
    let command = printed(&elsewhere(&preview).stdout);
    assert!(
        command.windows(2).any(|pair| pair == ["--config", config]),
        "{command:?}"
    );
    let done = elsewhere(&command);
    assert!(done.stdout.starts_with("Synced"), "{}", done.stderr);
}

#[test]
#[ignore = "requires a compiled Go server"]
fn removals_need_a_confirmation() {
    let server = Server::start();
    let (laptop, desk) = pair_of_devices(&server);
    laptop.ok(&["delete", "3"]);
    let error = laptop.fails(&["sync", "now"]);
    assert!(
        error.contains("0 removals here and 1 on the server"),
        "{error}"
    );
    let plan = laptop.json(&["sync", "preview"]);
    assert_eq!(
        (&plan["removed_local"], &plan["removed_remote"]),
        (&json!(0), &json!(1))
    );
    let id = plan["preview_id"].as_str().unwrap();
    let error = laptop.fails(&["sync", "apply", "--preview", id]);
    assert!(error.contains("--confirm-removals"), "{error}");
    let command = printed(&laptop.ok(&["sync", "preview"]));
    assert_eq!(command.last().unwrap(), "--confirm-removals");
    laptop.ok(&command);

    // The other device is asked before it loses the entry.
    let error = desk.fails(&["sync", "now"]);
    assert!(error.contains("1 removals here"), "{error}");
    desk.ok(&printed(&desk.ok(&["sync", "preview"])));
    let entries = desk.json(&["list", "--date", DAY])["entries"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(entries, 2);
}

#[test]
#[ignore = "requires a compiled Go server"]
fn a_stale_preview_a_wrong_key_and_a_stopped_server_change_nothing() {
    let mut server = Server::start();
    let (laptop, desk) = pair_of_devices(&server);
    laptop.ok(&["water", "111", "--date", DAY]);
    let command = printed(&laptop.ok(&["sync", "preview"]));
    // An edit after the review, here or there.
    laptop.ok(&["water", "222", "--date", DAY]);
    let error = laptop.fails(&command);
    assert!(error.contains("preview"), "{error}");
    let command = printed(&laptop.ok(&["sync", "preview"]));
    desk.ok(&["water", "333", "--date", DAY]);
    desk.ok(&["sync", "now"]);
    laptop.fails(&command);

    server.stop();
    for args in [&["sync", "now"][..], &["sync", "preview"]] {
        let error = laptop.fails(args);
        assert!(
            error.to_lowercase().contains("server") || error.contains("connect"),
            "{error}"
        );
        let error: Value =
            serde_json::from_str(&laptop.fails(&[&["--json"][..], args].concat())).unwrap();
        assert_eq!(error["ok"], false);
    }
    // Offline edits wait for the server.
    laptop.ok(&["water", "444", "--date", DAY]);
    server.resume();
    laptop.ok(&["sync", "now"]);
    desk.ok(&["sync", "now"]);
    let total = |diary: &Diary| diary.json(&["summary", "--date", DAY])["water_ml"].clone();
    assert_eq!((total(&laptop), total(&desk)), (json!(1860), json!(1860)));

    let key = desk.root().join("wrong.token");
    std::fs::write(&key, "cd".repeat(32)).unwrap();
    desk.ok(&["sync", "disconnect"]);
    desk.ok(&[
        "sync",
        "connect",
        "--server",
        &server.url(),
        "--token-file",
        key.to_str().unwrap(),
    ]);
    let error = desk.fails(&["sync", "preview"]);
    assert!(error.contains("key") || error.contains("device"), "{error}");
    assert!(
        !error.contains(&"cd".repeat(8)),
        "the key must not be printed"
    );

    // Standalone again. The diary stays, the key goes.
    let before = desk.records();
    let text = desk.ok(&["sync", "disconnect"]);
    assert!(text.contains("Standalone"), "{text}");
    assert_eq!(before, desk.records());
    assert_eq!(desk.json(&["sync", "status"])["connected"], false);
    assert!(desk.fails(&["sync", "now"]).contains("Standalone"));
}

#[test]
#[ignore = "requires a compiled Go server"]
fn optional_foods_become_custom_copies_only_when_asked() {
    let server = Server::start();
    let (laptop, desk) = pair_of_devices(&server);
    let db = laptop.open();
    let source = db
        .get_or_create_source("branded", "USDA Branded", None)
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO foods (id, description, brand, source_id, source_food_id) VALUES (900001, 'Cacao bar 🍫', 'Example', ?1, '900001')",
            [source],
        )
        .unwrap();
    db.conn()
        .execute("INSERT INTO food_nutrients (food_id, nutrient_id, amount) VALUES (900001, 1008, 512.5)", [])
        .unwrap();
    drop(db);
    let entry =
        laptop.json(&["log", "--id", "900001", "--grams", "40", "--date", DAY])["id"].clone();
    let preview = laptop.ok(&["sync", "preview"]);
    assert!(
        preview.contains("Optional catalog foods 1") && preview.contains("sync portable"),
        "{preview}"
    );

    let before = laptop.records();
    let text = laptop.ok(&["sync", "portable"]);
    assert!(
        text.contains("Cacao bar") && text.contains("Nothing saved"),
        "{text}"
    );
    assert_eq!(laptop.json(&["sync", "portable"])["applied"], false);
    assert_eq!(before, laptop.records());
    let day = laptop.json(&["summary", "--date", DAY]);
    let copied = laptop.json(&["sync", "portable", "--apply"]);
    assert_eq!(
        (&copied["applied"], &copied["entries"]),
        (&json!(true), &json!(1))
    );
    let after = laptop.json(&["summary", "--date", DAY]);
    assert_eq!(day["totals"], after["totals"]);
    let food = |day: &Value| {
        let entries = day["entries"].as_array().unwrap().clone();
        entries.into_iter().find(|e| e["id"] == entry).unwrap()["food_id"]
            .as_i64()
            .unwrap()
    };
    assert_eq!(food(&day), 900_001);
    assert!(food(&after) < 0);
    laptop.ok(&["sync", "now"]);
    desk.ok(&["sync", "now"]);
    assert_eq!(
        desk.json(&["summary", "--date", DAY])["totals"],
        after["totals"]
    );
}

/// Not a sync server: a router's sign-in page, say.
#[test]
fn an_unrelated_server_changes_nothing() {
    use std::io::{Read, Write};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 13\r\nConnection: close\r\n\r\n<html></html>",
            );
        }
    });
    let diary = Diary::sample();
    let key = diary.root().join("device.token");
    std::fs::write(&key, "ab".repeat(32)).unwrap();
    diary.ok(&[
        "sync",
        "connect",
        "--server",
        &url,
        "--token-file",
        key.to_str().unwrap(),
    ]);
    for args in [&["sync", "preview"][..], &["sync", "now"]] {
        diary.fails(args);
    }
}
