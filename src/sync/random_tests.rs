//! Several devices share one server while people edit, lose their connection,
//! restore backups and answer conflicts in a random but repeatable order.
//! Whatever a person entered must survive until a person removes or replaces
//! it, every diary must end up the same, and no device may get stuck.
//!
//! NUTRITERM_SYNC_SEEDS=0..5000 cargo test --release --lib random_devices
//! runs longer, and 7,1857 only those two. NUTRITERM_SYNC_LOG=1 prints every
//! step of a run.
use super::*;
use crate::connection;
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex};

mod actions;
mod apart;
mod cases;
pub(super) mod ids;
mod later;
mod oracle;
mod phone;
mod probes;
mod server;

use actions::{Done, Person, Rng, Undo};
use oracle::{Answers, Choice, Oracle, Restored, Seen, View};
use phone::Phone;
use server::{Fault, Gate, Server};

/// The catalog that the phone knows, if one takes part.
fn shared_catalog() -> Option<&'static (tempfile::TempDir, Vec<i64>)> {
    static CATALOG: std::sync::OnceLock<Option<(tempfile::TempDir, Vec<i64>)>> =
        std::sync::OnceLock::new();
    let load = || std::env::var_os("NUTRITERM_TEST_PHONE").map(|_| phone::catalog().unwrap());
    CATALOG.get_or_init(load).as_ref()
}

/// Something else that happens while a transfer waits for the server.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Meanwhile {
    EditDuringDownload,
    EditDuringUpload,
    OtherDevice,
}

#[derive(Clone)]
enum How {
    Auto,
    Preview,
    Rehearse(Choices, String),
    Apply(Option<Choices>, String),
}

/// A backup from the app, with what the test knew about the diary then.
struct Backup {
    dir: tempfile::TempDir,
    /// The file that a phone exports, instead of a folder.
    phone: Option<Value>,
    /// The diary at that time.
    view: View,
    synced: View,
    since: Seen,
    bound: bool,
    pairings: usize,
    known: Known,
    restored: Option<Restored>,
    at: Seen,
}

/// Diaries that a device already shares a history with.
type Known = BTreeMap<String, Shared>;

/// A device can recognize the revision it synced last, and its own uploads
/// that arrived since. One can arrive before any sync was completed.
#[derive(Clone, Default)]
struct Shared {
    completed: bool,
    revisions: Vec<String>,
}

impl Backup {
    /// The restored diary has everything that this one had, and nothing else.
    fn returned(&self, restored: &View) -> Result<()> {
        let lacks = |cell: &str| {
            self.phone.is_some() && phone::NOT_IN_A_FILE.contains(&oracle::record(cell))
        };
        let had = |cell: &str| self.view.get(cell).filter(|_| !lacks(cell));
        let cells = self.view.keys().chain(restored.keys());
        let mut wrong = cells.collect::<BTreeSet<_>>();
        wrong.retain(|cell| had(cell) != restored.get(*cell));
        let wrong: Vec<_> = wrong
            .into_iter()
            .map(|cell| {
                let (had, has) = (had(cell), restored.get(cell));
                format!("\n    {cell} was {had:?} and is {has:?}")
            })
            .collect();
        ensure!(
            wrong.is_empty(),
            "The restored backup isn't the diary it was made of:{}",
            wrong.concat()
        );
        Ok(())
    }
}

struct Device {
    dir: tempfile::TempDir,
    /// The open window. Like the apps, a sync uses another connection.
    window: Arc<Mutex<Option<Database>>>,
    /// The phone app instead of a window. It has a diary of its own.
    phone: Option<Arc<Phone>>,
    undo: Vec<Undo>,
    synced: View,
    since: Seen,
    paired: bool,
    /// The current pairing has completed a sync.
    bound: bool,
    pairings: usize,
    known: Known,
    /// Until this copy completes its first sync.
    restored: Option<Restored>,
    backup: Option<Backup>,
}

fn folder() -> Result<tempfile::TempDir> {
    // Thousands of small commits. Skip the disk where possible.
    let memory = std::path::Path::new("/dev/shm");
    Ok(if memory.is_dir() {
        tempfile::tempdir_in(memory)?
    } else {
        tempfile::tempdir()?
    })
}

fn open(dir: &std::path::Path) -> Result<Database> {
    let db = Database::open(Some(&dir.to_path_buf()))?;
    // Nothing here is about a power cut, and flushing takes most of the time
    // where the folder is on a disk.
    db.conn.execute_batch("PRAGMA synchronous=OFF")?;
    ids::connect(&db.conn)?;
    Ok(db)
}

impl Device {
    fn new() -> Result<Self> {
        if let Some((catalog, _)) = shared_catalog() {
            let (dir, db) = cases::copy(catalog.path())?;
            return Ok(Self::with(dir, Some(db), None));
        }
        let dir = folder()?;
        let db = open(dir.path())?;
        db.ensure_core_macro_nutrients()?;
        let source = db.get_or_create_source("sr_legacy", "Test catalog", None)?;
        for n in 1..=3 {
            db.conn.execute(
                "INSERT INTO foods(id,description,source_id,source_food_id) VALUES (?1,?2,?3,?4)",
                params![
                    n,
                    format!("Catalog food {n}"),
                    source,
                    format!("{}", 1000 + n)
                ],
            )?;
            db.conn.execute(
                "INSERT INTO food_nutrients(food_id,nutrient_id,amount) VALUES (?1,1008,?2)",
                params![n, n as f64 * 33.3],
            )?;
        }
        // The terminal keeps an unsaved note here. The server never gets it.
        let day = chrono::Local::now().date_naive();
        db.set_setting(&format!("note_draft/{day}"), r#"["","Not saved yet"]"#)?;
        Ok(Self::with(dir, Some(db), None))
    }

    fn phone() -> Result<Self> {
        let phone = Some(Arc::new(Phone::start()?));
        Ok(Self::with(folder()?, None, phone))
    }

    fn with(dir: tempfile::TempDir, db: Option<Database>, phone: Option<Arc<Phone>>) -> Self {
        Self {
            dir,
            window: Arc::new(Mutex::new(db)),
            phone,
            undo: Vec::new(),
            synced: View::new(),
            since: Seen::default(),
            paired: false,
            bound: false,
            pairings: 0,
            known: Known::new(),
            restored: None,
            backup: None,
        }
    }

    /// The records as sync has them.
    fn records(&self) -> Result<Value> {
        if let Some(phone) = &self.phone {
            return phone.records();
        }
        let window = self.window.lock().unwrap();
        let db = window.as_ref().context("window")?;
        Ok(serde_json::to_value(store::read(&db.conn)?)?)
    }

    fn view(&self) -> Result<View> {
        if let Some(phone) = &self.phone {
            return Ok(oracle::wire(&phone.records()?));
        }
        let window = self.window.lock().unwrap();
        oracle::local(&window.as_ref().context("window")?.conn)
    }

    /// Put a backup in place of the diary, as the README describes. The
    /// pairing is a separate file and stays.
    fn restore(&mut self, backup: &Backup) -> Result<()> {
        if let (Some(phone), Some(copy)) = (&self.phone, &backup.phone) {
            phone.call("restore", json!({"text": copy["text"]}))?;
            (self.paired, self.bound) = (false, false);
            self.synced = backup.synced.clone();
            self.since = backup.since;
            self.known = backup.known.clone();
            return Ok(());
        }
        *self.window.lock().unwrap() = None;
        for suffix in ["", "-wal", "-shm"] {
            let name = format!("diary.sqlite3{suffix}");
            let from = backup.dir.path().join("copy").join(&name);
            let to = self.dir.path().join(&name);
            if to.exists() {
                std::fs::remove_file(&to)?;
            }
            if from.exists() {
                std::fs::copy(from, to)?;
            }
        }
        *self.window.lock().unwrap() = Some(open(self.dir.path())?);
        self.undo.clear();
        self.synced = backup.synced.clone();
        self.since = backup.since;
        self.known = backup.known.clone();
        Ok(())
    }
}

struct Fleet {
    seed: u64,
    rng: Rng,
    person: Person,
    server: Server,
    /// A copy of the server's file, and how many uploads it had by then.
    server_backup: Option<(Vec<u8>, usize)>,
    devices: Vec<Device>,
    oracle: Oracle,
    tickets: Vec<usize>,
    // The answers given in an upload that may still arrive.
    waiting: HashMap<u64, Answers>,
    // What a phone showed when its sync began, and the water it then split.
    shown: HashMap<u64, View>,
    // Every device when its sync began, until that upload arrives, and
    // whether it knew of nothing but its last sync.
    screens: HashMap<u64, (oracle::Screen, bool)>,
    // How many exports the computers have imported.
    exports: usize,
    parts: HashMap<u64, std::ops::Range<usize>>,
    log: Vec<String>,
    moved: usize,
}

/// From here on, the odd seeds often have two copies of the same diary. The
/// ten thousand seeds before often have changes that no one has to decide on.
const COPIES: u64 = 40_000;

impl Fleet {
    fn new(seed: u64) -> Result<Self> {
        let mut rng = Rng::new(seed);
        let today = chrono::Local::now().date_naive();
        let days = (-2..=1)
            .map(|n| today + chrono::Duration::days(n))
            .collect();
        let count = 2 + rng.below(3);
        // One phone, or two in every third run. Two phones with copies of the
        // same diary can count a glass twice, so there are none among those.
        let phones = shared_catalog().filter(|_| seed < COPIES);
        let phones = phones.map_or(0, |_| 1 + usize::from(seed.is_multiple_of(3)));
        let server = Server::start()?;
        let oracle = Oracle::new(server.clock.clone());
        Ok(Self {
            seed,
            person: Person {
                rng: Rng::new(seed ^ 0xD1A7),
                days,
                count: 0,
                catalog: shared_catalog().map_or(vec![1, 2, 3], |(_, ids)| ids.clone()),
            },
            rng,
            server,
            server_backup: None,
            devices: (0..count)
                .map(|i| {
                    if i < phones {
                        Device::phone()
                    } else {
                        Device::new()
                    }
                })
                .collect::<Result<_>>()?,
            oracle,
            tickets: Vec::new(),
            waiting: HashMap::new(),
            shown: HashMap::new(),
            screens: HashMap::new(),
            exports: 0,
            parts: HashMap::new(),
            log: Vec::new(),
            moved: 0,
        })
    }

    fn note(&mut self, line: String) {
        if std::env::var_os("NUTRITERM_SYNC_LOG").is_some() {
            println!("{:4} {line}", self.log.len());
        }
        self.log.push(line);
        if std::env::var_os("NUTRITERM_SYNC_TRACE").is_some() {
            for (i, device) in self.devices.iter().enumerate() {
                Self::trace(&format!("device {i} shows"), device.view().ok().as_ref());
            }
            let diary = self.server.diary().ok();
            let view = diary.map(|d| oracle::wire(&d["records"]));
            Self::trace("server has", view.as_ref());
        }
    }

    /// NUTRITERM_SYNC_TRACE=water/2026-12-21 prints those values after every
    /// step, and what a review says about them.
    fn traced() -> Option<String> {
        std::env::var("NUTRITERM_SYNC_TRACE").ok()
    }

    fn trace(what: &str, view: Option<&View>) {
        let Some(part) = Self::traced() else {
            return;
        };
        let cells = view.into_iter().flatten();
        let cells: Vec<_> = cells
            .filter(|(cell, _)| cell.contains(&part))
            .map(|(cell, value)| format!("{} = {value}", cell.replace(&part, "")))
            .collect();
        println!("       {what} {cells:?}");
    }

    fn edit(&mut self, i: usize) -> Result<()> {
        self.does(i, Person::act)
    }

    /// The person does this on a computer. A phone picks something itself.
    fn does(
        &mut self,
        i: usize,
        act: impl FnOnce(&mut Person, &mut Database, &mut Vec<Undo>) -> Result<Done>,
    ) -> Result<()> {
        self.changes(i, None, act)
    }

    /// The same, with the meal that a phone adds instead.
    fn changes(
        &mut self,
        i: usize,
        meal: Option<Value>,
        act: impl FnOnce(&mut Person, &mut Database, &mut Vec<Undo>) -> Result<Done>,
    ) -> Result<()> {
        let device = &mut self.devices[i];
        let before = device.view()?;
        let result = if let Some(phone) = device.phone.clone() {
            self.person.count += 1;
            if meal.is_none() && self.rng.chance(6) {
                phone.call("stamp", json!({}))?;
                Ok(("opened a new day".into(), true))
            } else {
                let seed = self.rng.below(1 << 31);
                let done = phone.call(
                    "edit",
                    json!({"seed": seed, "count": self.person.count, "meal": meal}),
                )?;
                ensure!(
                    done["hidden"] == json!([]),
                    "{} changed {} without showing it",
                    done["what"],
                    done["hidden"]
                );
                match done["error"].as_str() {
                    Some(error) => Err(anyhow!("{error}")),
                    None => Ok((done["what"].as_str().context("what")?.to_owned(), false)),
                }
            }
        } else {
            let mut window = device.window.lock().unwrap();
            let db = window.as_mut().context("window")?;
            act(&mut self.person, db, &mut device.undo)
        };
        let after = device.view()?;
        let line = match result {
            Ok((what, automatic)) => {
                let label = format!("step {}: {what}", self.log.len());
                let base = (&device.synced, device.since);
                self.oracle
                    .edited(i, base, &before, &after, automatic, &label);
                format!("device {i}: {what}")
            }
            Err(error) => {
                ensure!(before == after, "A refused edit changed the diary: {error}");
                format!("device {i}: refused, {error}")
            }
        };
        self.note(line);
        Ok(())
    }

    fn pair(&mut self, i: usize) -> Result<()> {
        let token = self.server.pair()?;
        self.server.arm(u64::MAX, None, None);
        if let Some(phone) = &self.devices[i].phone {
            phone.call("pair", json!({"server": self.server.url, "token": token}))?;
        } else {
            let dir = self.devices[i].dir.path();
            connection::disconnect(dir)?;
            connection::connect_with_token(dir, &self.server.url, &token)?;
        }
        self.devices[i].paired = true;
        self.devices[i].bound = false;
        self.devices[i].pairings += 1;
        self.note(format!("device {i}: paired"));
        Ok(())
    }

    /// Note what the devices have sent since the last call. Returns how many
    /// of those uploads the server has saved.
    fn collect(&mut self) -> Result<usize> {
        let mut count = 0;
        for sent in self.server.take_sent() {
            let device = self.tickets[sent.ticket as usize];
            let view = oracle::wire(&sent.diary["records"]);
            let saved = if sent.saved { "saved" } else { "not saved" };
            Self::trace(&format!("device {device} sent, {saved},"), Some(&view));
            // The answers come first. The phone splits what they left standing.
            if sent.saved {
                if let Some(answers) = self.waiting.get(&sent.ticket) {
                    self.oracle.took_effect(answers, &view);
                }
                // The device can find its own upload in the history later. For
                // a saved one, this is the diary that the server has now.
                let revision = sent.diary["revision"].as_u64().context("revision")?;
                if let Some(id) = Self::revision_id(&sent.diary, revision) {
                    let diary = sent.diary["diary_id"].as_str().context("id")?;
                    let known = &mut self.devices[device].known;
                    known.entry(diary.into()).or_default().revisions.push(id);
                }
            }
            let mut settled = Vec::new();
            if sent.saved {
                settled = self.settles(sent.ticket, &view)?;
            }
            let first = self.oracle.now().events;
            if let Some(shown) = self.shown.remove(&sent.ticket) {
                Self::trace("  and showed", Some(&shown));
                let from = &self.devices[device];
                let synced = (&from.synced, from.since);
                self.oracle.split_water(device, synced, &shown, &view);
            }
            if sent.saved {
                self.oracle.answered(device, sent.made, &view);
            }
            // The same upload can arrive later.
            let new = first..self.oracle.now().events;
            let parts = self.parts.entry(sent.ticket).or_default();
            if parts.start == parts.end {
                *parts = new;
            }
            let parts = parts.clone();
            if sent.saved {
                count += 1;
                self.oracle.known(&view)?;
            }
            let from = &self.devices[device];
            let synced = (&from.synced, from.since);
            self.oracle
                .uploaded(device, synced, sent.made, parts, view, sent.saved);
            self.oracle.has(settled);
        }
        Ok(count)
    }

    /// One exchange, on its own connection like in every app. The outer
    /// error is a broken promise, the inner one is what the person sees.
    fn exchange(
        &mut self,
        i: usize,
        how: How,
        fault: Option<Fault>,
        meanwhile: Option<Meanwhile>,
        choices: Vec<Choice>,
    ) -> Result<Result<Report>> {
        let ticket = self.tickets.len() as u64;
        self.tickets.push(i);
        let synced = (&self.devices[i].synced, self.devices[i].since);
        let answers = self.oracle.chose(i, synced, choices);
        self.waiting.insert(ticket, answers);
        let (arrived, events) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let gate = meanwhile.map(|kind| Gate {
            method: match kind {
                Meanwhile::EditDuringDownload => "GET",
                _ => "PUT",
            },
            arrived: arrived.clone(),
            release: wait,
        });
        self.server.arm(ticket, fault, gate);
        let dir = self.devices[i].dir.path().to_path_buf();
        let window = self.devices[i].window.clone();
        let mut expected = self.devices[i].view()?;
        let phone = self.devices[i].phone.clone();
        let on_phone = phone.is_some();
        if on_phone {
            self.shown.insert(ticket, expected.clone());
        }
        let screen = oracle::Screen {
            device: i,
            view: expected.clone(),
            synced: self.devices[i].synced.clone(),
            since: self.devices[i].since,
            uploads: self.oracle.now().uploads,
            forgot: (self.devices[i].restored.as_ref()).is_some_and(|copy| copy.had.is_none()),
        };
        let plain = self.plain(i, screen.since);
        self.screens.insert(ticket, (screen, plain));
        let seed = self.seed ^ ((ticket + 1) << 32);
        let job = move || -> Result<Report> {
            let _ids = ids::Seeded::new(seed);
            if let Some(phone) = phone {
                let result = phone.exchange(how);
                let _ = arrived.send(false);
                return result;
            }
            let mut report = None;
            let result = crate::desktop::with_sync_history(&window, || {
                let db = open(&dir)?;
                let id = connection::pairing_id(&dir)?.context("pairing")?;
                let done = match how {
                    How::Auto => connection::exchange_paired(&db, &dir, &id),
                    How::Preview => connection::preview_paired(&db, &dir, &id),
                    How::Rehearse(choices, preview) => {
                        connection::preview_choices(&db, &dir, Some(choices), &preview)
                    }
                    How::Apply(choices, preview) => {
                        connection::exchange_choices(&db, &dir, true, choices, Some(&preview))
                    }
                }?;
                let shown = serde_json::to_value(&done)?;
                report = Some(done);
                Ok(shown)
            });
            let _ = arrived.send(false);
            result?;
            report.context("report")
        };
        let result = if meanwhile.is_some() {
            let job = std::thread::spawn(job);
            while events.recv_timeout(std::time::Duration::from_secs(60))? {
                if meanwhile == Some(Meanwhile::OtherDevice) {
                    let other = (i + 1) % self.devices.len();
                    self.sync(other, None, None)?;
                } else {
                    self.edit(i)?;
                    expected = self.devices[i].view()?;
                    if meanwhile == Some(Meanwhile::EditDuringDownload) {
                        let screen = self.screens.get_mut(&ticket).context("screen")?;
                        screen.0.view.clone_from(&expected);
                    }
                }
                release.send(())?;
            }
            job.join().unwrap()
        } else {
            job()
        };
        let uploads = self.collect()?;
        let after = self.devices[i].view()?;
        let mut result = result;
        if on_phone {
            // The phone doesn't report counts of a sync. Only zero matters here.
            if let Some(report) = result.as_mut().ok().filter(|report| report.applied) {
                report.uploaded = uploads;
                report.downloaded = usize::from(after != expected);
            }
            if let Err(error) = &result {
                ensure!(!error.to_string().starts_with("The phone"), "{error}");
            }
        }
        let applied = matches!(&result, Ok(report) if report.applied);
        if !applied {
            ensure!(
                after == expected,
                "Device {i} changed without a completed sync"
            );
            return Ok(result);
        }
        self.oracle.took_effect(&self.waiting[&ticket], &after);
        if uploads == 0 {
            // It took everything from the server.
            let settled = self.settles(ticket, &after)?;
            self.oracle.has(settled);
        }
        if on_phone {
            let synced = (&self.devices[i].synced, self.devices[i].since);
            self.oracle.split_water(i, synced, &expected, &after);
        }
        if let Err(error) = self.oracle.known(&after) {
            let only = |a: &View, b: &View| -> Vec<String> {
                let new = a.iter().filter(|(k, v)| b.get(*k) != Some(v));
                new.map(|(k, v)| format!("\n    {k} = {v}")).collect()
            };
            anyhow::bail!(
                "{error}\n  the sync took away:{}\n  and brought:{}",
                only(&expected, &after).concat(),
                only(&after, &expected).concat()
            );
        }
        let report = result?;
        let diary = self.server.diary()?;
        if diary["revision"] == report.revision {
            let remote = oracle::wire(&diary["records"]);
            for cell in after.keys().chain(remote.keys()) {
                ensure!(
                    after.get(cell) == remote.get(cell),
                    "{cell} is {:?} on device {i} and {:?} on the server",
                    after.get(cell),
                    remote.get(cell)
                );
            }
        }
        let id = diary["diary_id"].as_str().context("id")?.to_owned();
        let synced = (&self.devices[i].synced, self.devices[i].since);
        let since = self.oracle.agreed(i, synced, &after);
        let device = &mut self.devices[i];
        (device.synced, device.since, device.bound) = (after, since, true);
        device.restored = None;
        let last = Self::revision_id(&diary, report.revision).unwrap_or_default();
        let shared = Shared {
            completed: true,
            revisions: vec![last],
        };
        device.known.insert(id, shared);
        self.moved = report.uploaded + report.downloaded;
        Ok(Ok(report))
    }

    fn revision_id(diary: &Value, revision: u64) -> Option<String> {
        let ids = diary["history"].as_array()?;
        let back = diary["revision"].as_u64()?.checked_sub(revision)? as usize;
        let id = ids.iter().rev().nth(back)?.as_str()?;
        Some(id.to_owned())
    }

    /// This device and the server never agreed on this diary, or the server
    /// was put back to a copy from before they did.
    fn unknown(&self, i: usize, diary: &Value) -> bool {
        let id = diary["diary_id"].as_str().unwrap_or_default();
        let there = |last: &String| {
            let ids = diary["history"].as_array();
            last.is_empty() || ids.is_some_and(|ids| ids.iter().any(|id| id == last))
        };
        let known = self.devices[i].known.get(id);
        !known.is_some_and(|known| known.revisions.iter().any(there))
    }

    // A person only sees an error if something actually went wrong.
    fn excused(
        &self,
        i: usize,
        error: &anyhow::Error,
        fault: Option<Fault>,
        meanwhile: Option<Meanwhile>,
    ) -> Result<()> {
        let text = error.to_string();
        if self.devices[i].phone.is_some() {
            // The phone has one text for several causes.
            let caused = meanwhile.is_some() || fault.is_some_and(|f| f != Fault::NoTag);
            let temporary = ["Sync delayed", "Changes pending", "Preview", "Apply"]
                .iter()
                .any(|s| text.starts_with(s));
            ensure!(
                caused && temporary,
                "The phone paused without a cause: {text}"
            );
            return Ok(());
        }
        let network = match fault {
            Some(Fault::Busy) => text.contains("busy"),
            Some(Fault::Twice) => text.contains("server changed during sync"),
            Some(Fault::NoTag) | None => false,
            Some(_) => text.contains("Could not reach the sync server"),
        };
        let raced = match meanwhile {
            Some(Meanwhile::OtherDevice) => text.contains("server changed during sync"),
            Some(_) => {
                text.contains("diary changed during sync")
                    || text.contains("Please preview the sync again")
            }
            None => false,
        };
        ensure!(network || raced, "Sync failed without a cause: {error:#}");
        Ok(())
    }

    /// Sync like a person who reviews what the app won't do by itself.
    fn sync(
        &mut self,
        i: usize,
        fault: Option<Fault>,
        meanwhile: Option<Meanwhile>,
    ) -> Result<bool> {
        if !self.devices[i].paired {
            self.pair(i)?;
        }
        let mut told = String::new();
        if self.devices[i].bound && self.rng.chance(70) {
            let new = self.unknown(i, &self.server.diary()?);
            match self.exchange(i, How::Auto, fault, meanwhile, vec![])? {
                Ok(report) if report.applied => {
                    ensure!(
                        !new || report.uploaded + report.downloaded == 0,
                        "Device {i} merged with an older copy of the server without a question"
                    );
                    self.note(format!(
                        "device {i}: automatic sync up {} down {}",
                        report.uploaded, report.downloaded
                    ));
                    return Ok(true);
                }
                Ok(_) => told = "needs review, ".into(),
                Err(error) => {
                    self.note(format!(
                        "device {i}: automatic sync with {fault:?} {meanwhile:?}: {error}"
                    ));
                    self.excused(i, &error, fault, meanwhile)?;
                    return Ok(false);
                }
            }
        }
        let first = fault.filter(|f| *f == Fault::NoDownload && self.rng.chance(50));
        let preview = match self.exchange(i, How::Preview, first, None, vec![])? {
            Ok(report) => report,
            Err(error) => {
                self.note(format!("device {i}: preview with {fault:?}: {error}"));
                self.excused(i, &error, first, None)?;
                return Ok(false);
            }
        };
        let id = preview.preview_id.clone();
        let records = self.devices[i].records()?;
        let mut choices = self.answer(&preview.conflicts);
        let mut local = self.devices[i].view()?;
        let diary = self.server.diary()?;
        let remote = oracle::wire(&diary["records"]);
        let new = self.unknown(i, &diary);
        self.needless(i, &preview.conflicts, [&local, &remote])?;
        for (key, record) in self.sides(i, &preview, &diary)? {
            if Self::traced().is_some_and(|part| key.contains(&part)) {
                println!("       device {i} is asked about {key}, and has {record}");
            }
            // Each value is either on its screen, or in an upload that arrived
            // without a reply.
            let sent = self.oracle.sent_unseen(i, self.devices[i].since);
            let mut side = View::new();
            if !record.is_null() {
                side = oracle::wire(&json!({ key.clone(): record }));
            }
            let of = |view: &View| -> View {
                let all = view.iter().filter(|(cell, _)| oracle::record(cell) == key);
                all.map(|(cell, value)| (cell.clone(), value.clone()))
                    .collect()
            };
            let screen = of(&local);
            for cell in side.keys().chain(screen.keys()) {
                let (value, shown) = (side.get(cell), screen.get(cell));
                let sent = sent.map(|sent| sent.get(cell));
                // Or it added meals after that upload.
                let joined = |value, shown, sent| apart::joins(&[shown, sent], value);
                let joined = cell.starts_with("layout/")
                    && value
                        .zip(shown)
                        .zip(sent.flatten())
                        .is_some_and(|((value, shown), sent)| joined(value, shown, sent));
                ensure!(
                    value == shown || sent.is_some_and(|sent| value == sent) || joined,
                    "Device {i} never had {cell} as its review says: {:?}",
                    side.get(cell)
                );
            }
            local.retain(|cell, _| oracle::record(cell) != key);
            local.append(&mut side);
        }
        // A renamed meal and its foods must come from the same side, and so
        // must a template and the default. One side for everything always works.
        let linked = |choices: Option<&Choices>, error: &anyhow::Error| {
            let text = error.to_string();
            matches!(choices, Some(Choices::Each(_)))
                && ["Choose the same copy", "Choose the same side"]
                    .iter()
                    .any(|says| text.contains(says))
        };
        let back = self.comes_back(i, &preview, &diary, &local)?;
        loop {
            let answers = Self::choices(&preview, choices.as_ref(), new, &back, &local, &remote)?;
            if let Some(tried) = choices.clone().filter(|_| self.rng.chance(40)) {
                let how = How::Rehearse(tried, id.clone());
                if let Err(error) = self.exchange(i, how, None, None, vec![])? {
                    ensure!(linked(choices.as_ref(), &error), error);
                }
            }
            let how = How::Apply(choices.clone(), id.clone());
            match self.exchange(i, how, fault, meanwhile, answers)? {
                Ok(report) => {
                    ensure!(report.applied, "An approved sync wasn't applied");
                    if choices.is_none() {
                        let device = &self.devices[i];
                        let changed = Self::changed(&records, &device.records()?);
                        if let Some(phone) = &device.phone {
                            // It only has these from its last sync. When it
                            // can't build on that, they are new to it if the
                            // server has them, and gone without a word if not.
                            let mut wrong = &phone.review().counted ^ &changed;
                            wrong.retain(|key| !phone::NOT_IN_A_FILE.contains(&key.as_str()));
                            ensure!(
                                wrong.is_empty(),
                                "{wrong:?} changed here without being counted, or the other way round"
                            );
                        } else {
                            ensure!(
                                preview.downloaded == changed.len(),
                                "The review counted {} downloads, and these changed here: {changed:?}",
                                preview.downloaded
                            );
                        }
                    }
                    self.note(format!(
                        "device {i}: {told}reviewed sync up {} down {}, {choices:?}",
                        report.uploaded, report.downloaded
                    ));
                    return Ok(true);
                }
                Err(error) if linked(choices.as_ref(), &error) => {
                    choices = Some(Choices::All(self.side()));
                }
                Err(error) => {
                    self.note(format!(
                        "device {i}: {told}reviewed sync with {fault:?} {meanwhile:?} {choices:?}: {error}"
                    ));
                    self.excused(i, &error, fault, meanwhile)?;
                    return Ok(false);
                }
            }
        }
    }

    /// What this device has according to its review, for the records in
    /// question. After a lost reply that can be another version than the one
    /// on its screen.
    fn sides(&self, i: usize, preview: &Report, diary: &Value) -> Result<BTreeMap<String, Value>> {
        let device = &self.devices[i];
        if device.phone.is_some() {
            let rows = preview.differences.iter();
            let sides = rows.map(|(key, row)| Ok((key.clone(), row[0].local.parse()?)));
            return sides.collect();
        }
        let db = open(device.dir.path())?;
        let tx = db.conn.unchecked_transaction()?;
        let revision = diary["revision"].as_u64().context("revision")?;
        let ids = serde_json::from_value(diary["history"].clone())?;
        let history = history::History::received(revision, ids).context("history")?;
        let remote = State {
            diary_id: serde_json::from_value(diary["diary_id"].clone())?,
            revision,
            schema: SCHEMA,
            id: history.newest(),
            records: serde_json::from_value(diary["records"].clone())?,
        };
        let saved = baseline(&tx, &remote.diary_id)?;
        let note = pending::read(&tx, &remote.diary_id)?;
        let (prior, verdict) = judge(note.as_deref(), saved.as_ref(), &remote, &history)?;
        let mut base = Cow::Owned(prior.map_or_else(Records::new, |b| b.records.clone()));
        let mut here = Cow::Owned(store::read(&tx)?);
        verdict.replay(&remote.records, &mut base, &mut here);
        // The person saw exactly that.
        for (key, rows) in &preview.differences {
            let again = differences::compare(&db.conn, &here, &remote.records, key);
            ensure!(
                again == *rows,
                "The review of {key} says {rows:?}, not {again:?}"
            );
        }
        let keys = preview.conflicts.iter();
        Ok(keys
            .map(|key| (key.clone(), json!(here.get(key))))
            .collect())
    }

    fn side(&mut self) -> Resolution {
        if self.rng.chance(50) {
            Resolution::Local
        } else {
            Resolution::Remote
        }
    }

    fn answer(&mut self, conflicts: &[String]) -> Option<Choices> {
        if conflicts.is_empty() {
            None
        } else if self.rng.chance(40) {
            Some(Choices::All(self.side()))
        } else {
            let each = conflicts.iter().map(|key| (key.clone(), self.side()));
            Some(Choices::Each(each.collect()))
        }
    }

    /// How many records differ, with those that only one side has.
    fn changed(before: &Value, after: &Value) -> BTreeSet<String> {
        let (before, after) = (before.as_object().unwrap(), after.as_object().unwrap());
        let keys = before.keys().chain(after.keys());
        keys.filter(|key| before.get(*key) != after.get(*key))
            .cloned()
            .collect()
    }

    /// What this restored copy can't know that its person deleted. It comes
    /// back, but never without being listed in the review. If the backup knew
    /// that it was waiting, only a question will do.
    fn comes_back(
        &self,
        i: usize,
        preview: &Report,
        diary: &Value,
        local: &View,
    ) -> Result<BTreeSet<String>> {
        let device = &self.devices[i];
        let Some(mut copy) = device.restored.clone() else {
            return Ok(BTreeSet::new());
        };
        let shared = device.known.get(diary["diary_id"].as_str().context("id")?);
        if !shared.is_some_and(|shared| shared.completed) {
            // It has no last sync of this diary to compare with.
            copy.had = copy.had.map(|_| BTreeSet::new());
            copy.waiting.clear();
        }
        let remote = oracle::wire(&diary["records"]);
        let mut back = &oracle::records(&remote) - &oracle::records(local);
        back.retain(|key| !preview.conflicts.contains(key));
        let waited = back.iter().find(|key| self.oracle.waited(i, &copy, key));
        ensure!(
            waited.is_none(),
            "Nobody was asked about {waited:?}, which was waiting in the backup"
        );
        back.retain(|key| self.oracle.forgot(i, &copy, key));
        let lines = device.phone.as_ref().map(|phone| phone.review().lines);
        Self::listed(&back, preview.downloaded, lines.as_ref())?;
        Ok(back)
    }

    /// The core's review counts the downloads. The phone's has a line for each.
    fn listed(
        back: &BTreeSet<String>,
        count: usize,
        lines: Option<&BTreeSet<String>>,
    ) -> Result<()> {
        ensure!(
            count >= back.len() && lines.is_none_or(|lines| back.is_subset(lines)),
            "The review lists {count} downloads, {lines:?}, without all of {back:?}"
        );
        Ok(())
    }

    // What the answers replace. Two diaries without a common history keep
    // the records of both, including ones that were removed from only one.
    // The same goes for what comes `back` to a restored copy.
    fn choices(
        preview: &Report,
        choices: Option<&Choices>,
        first: bool,
        back: &BTreeSet<String>,
        local: &View,
        remote: &View,
    ) -> Result<Vec<Choice>> {
        let conflicts: BTreeSet<_> = preview.conflicts.iter().map(String::as_str).collect();
        let mut list = Vec::new();
        for cell in local.keys().chain(remote.keys()).collect::<BTreeSet<_>>() {
            let (here, there) = (local.get(cell).cloned(), remote.get(cell).cloned());
            let key = oracle::record(cell);
            if here == there {
                continue;
            }
            let asked = conflicts.contains(key);
            let ours = if asked {
                choices.context("answers")?.for_key(key)? == Resolution::Local
            } else if first && (here.is_none() || there.is_none()) {
                here.is_some()
            } else if back.contains(key) {
                false
            } else {
                continue;
            };
            let cell = cell.clone();
            list.push(Choice {
                cell,
                here,
                there,
                ours,
                asked,
            });
        }
        Ok(list)
    }

    fn back_up(&mut self, i: usize) -> Result<()> {
        let dir = folder()?;
        let device = &mut self.devices[i];
        let view = device.view()?;
        let mut phone = None;
        if let Some(open) = &device.phone {
            phone = Some(open.call("backup", json!({}))?);
        } else {
            let window = device.window.lock().unwrap();
            window
                .as_ref()
                .context("window")?
                .backup(&dir.path().join("copy"))?;
        }
        device.backup = Some(Backup {
            dir,
            phone,
            view,
            synced: device.synced.clone(),
            since: device.since,
            bound: device.bound,
            pairings: device.pairings,
            known: device.known.clone(),
            restored: device.restored.clone(),
            at: self.oracle.now(),
        });
        self.note(format!("device {i}: backed up"));
        Ok(())
    }

    /// Restore an older copy, move to a new device or start over with an
    /// empty one. Each of these gives up what this device hasn't sent.
    fn local_accident(&mut self, i: usize) -> Result<()> {
        let n = self.devices.len();
        let source = (i + self.rng.below(n)) % n;
        if self.devices[source].backup.is_some() {
            self.put_back(i, source)
        } else {
            self.back_up(i)
        }
    }

    /// Set up a computer from the backup of another one, which goes on with its
    /// own copy. Both have the last glass of water and the last entry, and
    /// neither has sent them. Half the time the new one `fails` to sync before
    /// the other does.
    fn copy(&mut self, i: usize, fails: bool) -> Result<()> {
        let n = self.devices.len();
        let source = (i + 1 + self.rng.below(n - 1)) % n;
        let day = *self.rng.pick(&self.person.days).context("days")?;
        if self.rng.chance(50) {
            self.sync(source, None, None)?;
        }
        self.does(source, |person, db, undo| person.drink(db, undo, day))?;
        let mut entry = None;
        self.does(source, |person, db, _| {
            let id = person.eat(db, day, "Lunch", person.catalog[0])?;
            entry = Some(id);
            Ok((format!("add entry {id} to {day} Lunch"), false))
        })?;
        self.back_up(source)?;
        self.put_back(i, source)?;
        if let Some(id) = entry.filter(|_| self.rng.chance(50)) {
            self.does(i, |_, db, undo| {
                db.delete_diary_entry(id)?;
                undo.push(Undo::Entries(vec![id]));
                Ok((format!("delete entry {id}"), false))
            })?;
        }
        if self.rng.chance(50) {
            self.does(i, |person, db, undo| person.drink(db, undo, day))?;
        } else {
            self.does(i, |_, db, _| {
                db.undo_last_water(day)?;
                Ok((format!("take back a glass on {day}"), false))
            })?;
        }
        if fails && self.rng.chance(50) {
            let faults = [Fault::Busy, Fault::Dropped];
            let fault = *self.rng.pick(&faults).context("faults")?;
            self.sync(i, Some(fault), None)?;
            self.sync(source, None, None)?;
        }
        Ok(())
    }

    fn put_back(&mut self, i: usize, source: usize) -> Result<()> {
        let backup = self.devices[source].backup.take().context("backup")?;
        let line = if source == i {
            self.oracle.gave_up(i, backup.at.events);
            self.devices[i].restore(&backup)?;
            // Pairing again since the backup makes this a new connection.
            let device = &mut self.devices[i];
            device.bound &= backup.bound && backup.pairings == device.pairings;
            format!("device {i}: restored its backup")
        } else {
            self.oracle.gave_up(i, 0);
            let same = self.devices[i].phone.is_some() == backup.phone.is_some();
            self.devices[i] = match self.devices[i].phone {
                Some(_) => Device::phone()?,
                None => Device::new()?,
            };
            if same && (self.copies() || self.rng.chance(50)) {
                self.devices[i].restore(&backup)?;
                format!("device {i}: replaced with the backup of device {source}")
            } else {
                format!("device {i}: replaced with an empty one")
            }
        };
        // What the copy had not sent yet counts as entered again here.
        if !line.ends_with("an empty one") {
            backup.returned(&self.devices[i].view()?)?;
            let now = self.oracle.now();
            let since = Seen {
                events: now.events,
                ..backup.since
            };
            // A backup of a copy that never synced is still that same copy.
            let copy = backup.restored.clone();
            let mut copy = copy.unwrap_or_else(|| Restored {
                source,
                at: backup.at,
                had: backup.phone.is_none().then(BTreeSet::new),
                waiting: BTreeSet::new(),
                since: backup.since.uploads,
                events: now.events,
                uploads: now.uploads,
            });
            if let Some(had) = &mut copy.had {
                let [synced, view] = [&backup.synced, &backup.view].map(oracle::records);
                copy.waiting.extend(&view - &synced);
                had.extend(&synced | &view);
            }
            self.devices[i].restored = Some(copy);
            let base = (&backup.synced, since);
            let label = format!("step {}: restored a backup", self.log.len());
            self.oracle
                .edited(i, base, &backup.synced, &backup.view, false, &label);
            self.oracle.knew(i, since.events, source, backup.at);
            if backup.phone.is_none() {
                let open = backup.since.events..backup.at.events;
                self.oracle.answered_before(i, since.events, source, open);
                let base = (&backup.synced, backup.since);
                self.oracle.deleted_before(i, source, backup.at, base);
            }
        }
        self.devices[source].backup = Some(backup);
        self.note(line);
        Ok(())
    }

    fn server_accident(&mut self) -> Result<()> {
        let Some((backup, uploads)) = self.server_backup.take() else {
            let uploads = self.oracle.now().uploads;
            self.server_backup = Some((self.server.backup()?, uploads));
            self.note("server: backed up".into());
            return Ok(());
        };
        let raw = self.later() && self.rng.chance(50);
        if raw {
            self.server.roll_back(&backup)?;
        } else {
            self.server.restore(&backup)?;
            for device in &mut self.devices {
                (device.paired, device.bound) = (false, false);
            }
        }
        let old: Value = serde_json::from_slice(&backup)?;
        let by_hand = raw.then_some(uploads);
        self.oracle.restored(oracle::wire(&old["records"]), by_hand);
        let how = if raw {
            "put back as it was"
        } else {
            "restored"
        };
        self.note(format!("server: {how}"));
        Ok(())
    }

    /// What was added to this test after its first ten thousand seeds. Those
    /// keep their meaning.
    fn later(&self) -> bool {
        self.seed >= 10_000
    }

    fn copies(&self) -> bool {
        self.seed >= COPIES && !self.seed.is_multiple_of(2)
    }

    fn finish(&mut self) -> Result<()> {
        self.server.deliver_late()?;
        self.collect()?;
        self.note("everybody syncs".into());
        for round in 0.. {
            let mut moved = 0;
            for i in 0..self.devices.len() {
                ensure!(self.sync(i, None, None)?, "Device {i} is stuck");
                moved += self.moved;
            }
            if moved == 0 {
                break;
            }
            ensure!(round < 6, "The devices keep changing each other's diaries");
        }
        let diary = self.server.diary()?;
        let end = oracle::wire(&diary["records"]);
        let state: Records = serde_json::from_value(diary["records"].clone())?;
        for i in 0..self.devices.len() {
            let report = self.exchange(i, How::Auto, None, None, vec![])??;
            ensure!(report.applied && report.uploaded + report.downloaded == 0);
            ensure!(self.devices[i].view()? == end, "Device {i} differs");
            let records = if let Some(phone) = &self.devices[i].phone {
                serde_json::from_value(phone.records()?)?
            } else {
                let window = self.devices[i].window.lock().unwrap();
                store::read(&window.as_ref().context("window")?.conn)?
            };
            for key in records.keys().chain(state.keys()) {
                let (here, there): (Option<&Record>, _) = (records.get(key), state.get(key));
                ensure!(
                    here == there,
                    "Device {i} has {here:?} for {key}, not {there:?}"
                );
            }
        }
        self.oracle.verify(&end)
    }

    fn run(&mut self, seed: u64, steps: usize) -> Result<()> {
        // Some servers get their update with revision ids later on. Before
        // that, only a sync without a failure has nothing to guess.
        let updated = if self.later() && seed % 10 == 1 {
            self.server.with_ids(false);
            steps / 3
        } else {
            0
        };
        for step in 0..steps {
            if step == updated && step != 0 {
                self.server.with_ids(true);
                self.note("server: updated".into());
            }
            let i = self.rng.below(self.devices.len());
            match self.rng.below(100) {
                0..=4 if self.copies() => self.copy(i, step >= updated)?,
                0..=9 if self.apart() => self.same_day()?,
                0..=59 => {
                    for _ in 0..=self.rng.below(4) {
                        self.edit(i)?;
                    }
                }
                60..=93 => {
                    let faults = &Fault::ALL[..if self.later() { 7 } else { 6 }];
                    let fault = self.rng.chance(35).then(|| *self.rng.pick(faults).unwrap());
                    let kinds = [
                        Meanwhile::EditDuringDownload,
                        Meanwhile::EditDuringUpload,
                        Meanwhile::OtherDevice,
                    ];
                    let meanwhile = self.rng.chance(20).then(|| *self.rng.pick(&kinds).unwrap());
                    if step < updated {
                        self.sync(i, None, None)?;
                    } else {
                        self.sync(i, fault, meanwhile)?;
                    }
                }
                94 if self.devices[i].phone.is_some() && self.rng.chance(50) => {
                    let phone = self.devices[i].phone.clone().context("phone")?;
                    let before = self.devices[i].view()?;
                    phone.call("restart", json!({}))?;
                    ensure!(
                        before == self.devices[i].view()?,
                        "A restart changed the phone"
                    );
                    self.note(format!("device {i}: restarted"));
                }
                94 => self.pair(i)?,
                95 | 96 => {
                    let count = self.server.deliver_late()?;
                    self.note(format!("server: {count} late uploads"));
                    self.collect()?;
                }
                _ if seed.is_multiple_of(2) => self.server_accident()?,
                _ => self.local_accident(i)?,
            }
        }
        self.finish()
    }
}

/// Says what happened, step by step.
fn run(seed: u64, steps: usize) -> Result<Vec<String>> {
    let _ids = ids::Seeded::new(seed);
    let mut fleet = Fleet::new(seed)?;
    let result = fleet.run(seed, steps);
    let log = fleet.log;
    if let Err(error) = result {
        let last = log[log.len().saturating_sub(12)..].join("\n  ");
        let step = log.len();
        anyhow::bail!("seed {seed}, step {step}: {error:#}\nLast steps:\n  {last}");
    }
    Ok(log)
}

/// About a minute without other work. Most of these once found a mistake, in
/// the sync or in this test. From 10,000 on, servers can also be put back to
/// an older copy, and those that end in 1 get revision ids only later.
const SEEDS: &str = "0..8,369,1123,1609,1687,1803,1865,2177,2365,2559,2901,\
    10001,10005,10026,10028,10074,10128,30022,30026,30052,30118,30516";

fn seeds() -> Vec<u64> {
    let list = std::env::var("NUTRITERM_SYNC_SEEDS").unwrap_or(SEEDS.into());
    let number = |text: &str| -> u64 { text.trim().parse().unwrap() };
    list.split(',')
        .flat_map(|part| match part.split_once("..") {
            Some((first, last)) => number(first)..number(last),
            None => number(part)..number(part) + 1,
        })
        .collect()
}

/// Or a failure couldn't be looked at again.
#[test]
fn a_seed_always_does_the_same() -> Result<()> {
    for seed in [2, 10236] {
        let (first, again) = (run(seed, 70)?, run(seed, 70)?);
        ensure!(first.len() > 70 && first.iter().any(|line| line.contains("Each(")));
        for (a, b) in first.iter().zip(&again) {
            ensure!(a == b, "seed {seed}:\n{a}\n{b}");
        }
        ensure!(first.len() == again.len());
    }
    Ok(())
}

/// A deletion that a restored copy can't know about may come back, but the
/// review has to say so.
#[test]
fn a_review_lists_what_comes_back() -> Result<()> {
    let back = BTreeSet::from(["note/2026-03-04".to_owned()]);
    Fleet::listed(&back, 1, None)?;
    Fleet::listed(&back, 1, Some(&back))?;
    ensure!(Fleet::listed(&back, 0, None).is_err());
    ensure!(Fleet::listed(&back, 0, Some(&back)).is_err());
    ensure!(Fleet::listed(&back, 1, Some(&BTreeSet::new())).is_err());
    Ok(())
}

/// One device of a fleet that only writes notes.
struct Writer {
    fleet: Fleet,
    i: usize,
}

impl Writer {
    fn new() -> Result<Self> {
        let fleet = Fleet::new(1)?;
        let i = fleet.devices.len() - 1;
        Ok(Self { fleet, i })
    }

    fn key(&self, day: usize) -> String {
        format!("note/{}", self.fleet.person.days[day])
    }

    fn types(&mut self, day: usize, text: &str) -> Result<()> {
        let (i, day) = (self.i, self.fleet.person.days[day]);
        let device = &self.fleet.devices[i];
        let before = device.view()?;
        let window = device.window.lock().unwrap();
        window.as_ref().context("window")?.save_note(day, text)?;
        drop(window);
        let (base, after) = ((&device.synced, device.since), device.view()?);
        let oracle = &mut self.fleet.oracle;
        oracle.edited(i, base, &before, &after, false, "a note");
        Ok(())
    }

    fn syncs(&mut self) -> Result<()> {
        ensure!(self.fleet.sync(self.i, None, None)?);
        Ok(())
    }

    fn backs_up(&mut self) -> Result<()> {
        self.fleet.back_up(self.i)
    }

    fn restores(&mut self) -> Result<()> {
        self.fleet.put_back(self.i, self.i)
    }

    fn review(&mut self) -> Result<Report> {
        self.fleet
            .exchange(self.i, How::Preview, None, None, vec![])?
    }

    fn comes_back(&self, review: &Report) -> Result<BTreeSet<String>> {
        let local = self.fleet.devices[self.i].view()?;
        let diary = self.fleet.server.diary()?;
        ensure!(diary["records"].get(self.key(0)).is_some());
        self.fleet.comes_back(self.i, review, &diary, &local)
    }
}

/// A note was written and sent after the backup. On the restored copy the
/// person writes one for the same day and deletes it. The copy can't know that
/// the server has one. Once it has synced it does, and a deletion has to stay.
#[test]
fn a_restored_copy_only_forgets_until_its_first_sync() -> Result<()> {
    let _ids = ids::Seeded::new(1);
    let mut writer = Writer::new()?;
    let key = writer.key(0);
    writer.syncs()?;
    writer.backs_up()?;
    writer.types(0, "Text")?;
    writer.syncs()?;
    writer.restores()?;
    writer.types(0, "Another")?;
    writer.types(0, "")?;
    let review = writer.review()?;
    ensure!(writer.comes_back(&review)? == BTreeSet::from([key.clone()]));
    writer.syncs()?;
    let brought = writer.fleet.devices[writer.i].view()?;
    ensure!(brought.contains_key(&format!("{key}|text")));
    writer.types(0, "")?;
    let review = writer.review()?;
    ensure!(writer.comes_back(&review)?.is_empty());
    writer.fleet.finish()?;
    // The other device only met that note at its first sync.
    let error = writer.fleet.oracle.verify(&brought).unwrap_err();
    ensure!(error.to_string().contains(&key), "{error}");
    Ok(())
}

/// The note was already there when the backup was made. If the last sync
/// didn't have it, the backup says so, and the copy has to ask. A backup from
/// before the first sync was completed can't say that, even if an upload had
/// arrived.
#[test]
fn a_restored_copy_asks_about_what_was_waiting() -> Result<()> {
    for completed in [true, false] {
        let _ids = ids::Seeded::new(1);
        let mut writer = Writer::new()?;
        writer.types(1, "Sent")?;
        let fault = (!completed).then_some(Fault::Lost);
        ensure!(writer.fleet.sync(writer.i, fault, None)? == completed);
        writer.types(0, "Text")?;
        writer.backs_up()?;
        writer.syncs()?;
        writer.restores()?;
        writer.types(0, "")?;
        let (key, mut review) = (writer.key(0), writer.review()?);
        if completed {
            ensure!(review.conflicts == [key.clone()], "{:?}", review.conflicts);
            ensure!(writer.comes_back(&review)?.is_empty());
            review.conflicts.clear();
            ensure!(writer.comes_back(&review).is_err());
        } else {
            ensure!(review.conflicts.is_empty(), "{:?}", review.conflicts);
            ensure!(writer.comes_back(&review)? == BTreeSet::from([key]));
        }
    }
    Ok(())
}

#[test]
fn random_devices_never_lose_or_invent_an_entry() {
    let steps = std::env::var("NUTRITERM_SYNC_STEPS").map_or(70, |s| s.parse().unwrap());
    let seeds = seeds();
    assert!(!seeds.is_empty());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = Mutex::new(BTreeSet::new());
    let ran = std::sync::atomic::AtomicU64::new(0);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get().min(4)) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&seed) = seeds.get(i) else {
                    break;
                };
                let run = std::panic::AssertUnwindSafe(|| run(seed, steps));
                let result = std::panic::catch_unwind(run)
                    .unwrap_or_else(|_| Err(anyhow!("seed {seed} panicked")));
                if let Err(error) = result {
                    // At once, so a long run that is cut off still says so.
                    println!("\n{error:#}\n");
                    failures.lock().unwrap().insert(seed);
                }
                ran.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    println!("{} seeds ran", ran.into_inner());
    assert!(
        failures.is_empty(),
        "{} failed: {failures:?}",
        failures.len()
    );
}
