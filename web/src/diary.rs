use crate::assistants::Assistants;
use crate::auth::Session;
use crate::kit::Updates;
use crate::repeats::{self, Repeats};
use anyhow::{bail, ensure, Context, Result};
use nutriterm::{barcode_library::Library, connection, db::Database, desktop, food_facts, sync};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    os::unix::fs::MetadataExt,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::UNIX_EPOCH,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    method: String,
    args: Vec<Value>,
    /// Names one save, however often the browser has to send it.
    request_id: Option<String>,
}

/// Idle connections kept for reading. More may run at once.
const READERS: usize = 4;

/// Reads that never write. "day" may keep today's budget, and undo belongs to
/// the tab's own connection.
fn only_reads(method: &str) -> bool {
    matches!(
        method,
        "dates"
            | "history"
            | "measurements"
            | "foods"
            | "search"
            | "getFrequentFoodIds"
            | "searchActivityCatalog"
            | "getRecentCatalogActivities"
            | "getSetting"
            | "optionalFoods"
            | "kitchenIndex"
            | "kitchenItem"
            | "transferDay"
    )
}

pub struct Diary {
    pub dir: PathBuf,
    allowed: Option<String>,
    repeats: Repeats,
    readers: Mutex<Vec<Database>>,
    sync_lock: Mutex<()>,
    barcodes: Arc<Library>,
    pub assistants: Arc<Assistants>,
    pub updates: Arc<Updates>,
    pub id: String,
}

/// Tells diaries apart that are served at the same address, by the file itself.
/// It stays the same after a restart. A restored backup is always a new file.
fn file_id(db: &Database) -> Result<String> {
    let path = db.conn().path().context("Missing diary file")?;
    let file = std::fs::metadata(path)?;
    let created = file.created().ok();
    let created = created.and_then(|time| Some(time.duration_since(UNIX_EPOCH).ok()?.as_nanos()));
    Ok(format!("{}/{created:?}", file.ino()))
}

impl Diary {
    pub fn open(
        dir: PathBuf,
        allowed: Option<String>,
        allow_downloads: bool,
        updates: Arc<Updates>,
    ) -> Result<Self> {
        let allowed = allowed.map(|s| sync::server_url(&s)).transpose()?;
        let db = Database::open(Some(&dir))?;
        desktop::initialize(&db)?;
        let barcodes = Arc::new(Library::new(&dir, allow_downloads));
        Ok(Self {
            id: file_id(&db)?,
            assistants: Arc::new(Assistants::open(&dir, barcodes.clone())),
            barcodes,
            dir,
            allowed,
            repeats: Repeats::default(),
            readers: Mutex::new(vec![read_only(db)?]),
            sync_lock: Mutex::new(()),
            updates,
        })
    }

    fn sync(&self, method: &str, args: &Value) -> Result<Value> {
        // Reading the settings never waits for another tab's transfer. They
        // are saved as one file, and each action below checks its pairing.
        if method == "syncStatus" {
            let (server, pairing) = connection::pairing_info(&self.dir)?;
            return Ok(json!({
                "web": true,
                "server": server,
                "allowedServer": self.allowed,
                // The renderer remembers onboarding in this browser. An
                // operator may have restarted the host before anyone signed in.
                "offerSetup": server.is_none(),
                "pairingId": pairing,
            }));
        }
        // Only the operator may choose an outbound destination. All requests
        // affecting a pairing are serialized separately from local edits.
        let _guard = self
            .sync_lock
            .lock()
            .map_err(|_| anyhow::anyhow!("Please restart the web service."))?;
        let (server, pairing) = connection::pairing_info(&self.dir)?;
        // A tab can outlive its pairing. Bind each action to the connection
        // shown in that tab, even when another tab reconnects to the same URL.
        let selected = || {
            pairing
                .as_deref()
                .filter(|id| Some(*id) == args[0].as_str())
                .context("Pairing changed. Reopen sync settings.")
        };
        if method == "syncDisconnect" {
            connection::disconnect_paired(&self.dir, selected()?)?;
            return Ok(Value::Bool(true));
        }
        let allowed = self
            .allowed
            .as_deref()
            .context("Sync is disabled on this web host.")?;
        if method == "syncConnect" {
            ensure!(
                args[0].as_str() == Some(allowed),
                "Use the configured sync server."
            );
            let key = args[1].as_str().context("Choose the device file.")?;
            connection::connect_with_token(&self.dir, allowed, key)?;
            return Ok(Value::Bool(true));
        }
        ensure!(
            server.as_deref() == Some(allowed),
            "Pair the web host with its configured server first."
        );
        let db = Database::open(Some(&self.dir))?;
        let report = match method {
            "syncAuto" | "syncNow" => connection::exchange_paired(&db, &self.dir, selected()?)?,
            "syncPreview" => connection::preview_paired(&db, &self.dir, selected()?)?,
            "syncPlan" | "syncApply" => {
                let preview = args[0]
                    .as_str()
                    .context("Review changes before applying.")?;
                let preference: Option<sync::Choices> = serde_json::from_value(args[1].clone())?;
                if method == "syncPlan" {
                    connection::preview_choices(&db, &self.dir, preference, preview)?
                } else {
                    connection::exchange_choices(&db, &self.dir, true, preference, Some(preview))?
                }
            }
            _ => bail!("Unsupported sync action."),
        };
        Ok(serde_json::to_value(report)?)
    }

    pub fn call(&self, session: Session, request: Request) -> Result<Value> {
        let args = Value::Array(request.args);
        let method = request.method.as_str();
        if only_reads(method) {
            return self.read(method, args);
        }
        // Asking for these again is always right, and the answers can be large.
        let changes = !matches!(
            method,
            "day"
                | "dataVersion"
                | "transferUndoStatus"
                | "syncStatus"
                | "syncPreview"
                | "syncPlan"
                | "installStatus"
                | "assistantKeys"
        );
        match request.request_id.filter(|_| changes) {
            None => self.run(session, method, args, None),
            Some(id) => {
                let key = repeats::key(&id, method, &args);
                self.repeats
                    .once(&key, || self.run(session, method, args, Some(&key)))
            }
        }
    }

    /// Read beside saves and other reads, so a long chart holds nothing up.
    fn read(&self, method: &str, args: Value) -> Result<Value> {
        let idle = || self.readers.lock().unwrap_or_else(|e| e.into_inner());
        let last = idle().pop();
        let db = match last {
            Some(db) => db,
            None => read_only(Database::open(Some(&self.dir))?)?,
        };
        let result = desktop::dispatch(&db, method, args);
        let mut idle = idle();
        if idle.len() < READERS {
            idle.push(db);
        }
        result
    }

    fn run(
        &self,
        session: Session,
        method: &str,
        args: Value,
        repeat: Option<&str>,
    ) -> Result<Value> {
        if matches!(method, "updateStatus" | "setUpdateChecks" | "checkUpdates") {
            let mut result = desktop::updates::Client::Web.call(&self.dir, method, &args)?;
            self.updates.describe(method, &mut result);
            return Ok(result);
        }
        if matches!(method, "installUpdate" | "installStatus") {
            return self.updates.call(method, &args);
        }
        if matches!(
            method,
            "barcodeStatus" | "barcodeLookup" | "barcodeDownload" | "barcodeCancel"
        ) {
            return self.barcodes.call(method, &args);
        }
        if method == "barcodeSearch" {
            return self
                .barcodes
                .search_beside(&args, |method, args| self.read(method, args));
        }
        if method.starts_with("assistant") {
            return self.assistants.call(method, &args);
        }
        // A tap or the switch asks for this, so it needs no permission from
        // the operator.
        if matches!(
            method,
            "barcodeOnlineStatus"
                | "barcodeOnlineAlways"
                | "barcodeOnlineLookup"
                | "barcodeOnlineSearch"
        ) {
            return food_facts::Client::Web.call(&self.dir, method, &args);
        }
        if matches!(method, "syncAuto" | "syncNow" | "syncApply") {
            return desktop::with_sync_history(&session, || self.sync(method, &args));
        }
        if method.starts_with("sync") {
            return self.sync(method, &args);
        }
        if method.starts_with("tools") || method == "backup" {
            bail!("Use the app on the host for file operations.");
        }
        let mut connection = session
            .lock()
            .map_err(|_| anyhow::anyhow!("Please reopen the diary."))?;
        if connection.is_none() {
            let db = Database::open(Some(&self.dir))?;
            repeats::track(&db)?;
            *connection = Some(db);
        }
        let db = connection.as_ref().context("Could not open this diary.")?;
        if method == "dataVersion" {
            return Ok(json!(db.data_version()));
        }
        let save = || desktop::dispatch(db, method, args);
        match repeat {
            Some(key) => repeats::once_in_diary(db, key, save),
            None => save(),
        }
    }
}

fn read_only(db: Database) -> Result<Database> {
    db.conn().execute_batch("PRAGMA query_only=ON")?;
    Ok(db)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn barcode_requests_are_operator_gated_and_independent_of_diary() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let session = Session::default();
        for (permission, expected) in [(false, "disabled"), (true, "missing")] {
            let web = Diary::open(
                temp.path().to_path_buf(),
                None,
                permission,
                Updates::new(None),
            )?;
            let call = |method: &str| {
                web.call(
                    session.clone(),
                    Request {
                        method: method.into(),
                        args: vec![],
                        request_id: None,
                    },
                )
            };
            assert_eq!(call("barcodeStatus")?["state"], expected);
            if !permission {
                assert_eq!(call("barcodeDownload")?["state"], "disabled");
            }
            for method in ["toolsCatalog", "toolsExport", "toolsRestore", "backup"] {
                let error = call(method).unwrap_err().to_string();
                assert_eq!(error, "Use the app on the host for file operations.");
            }
            assert!(session.lock().unwrap().is_none());
        }
        Ok(())
    }

    #[test]
    fn the_online_barcode_switch_needs_no_diary_or_permission() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let session = Session::default();
        let dir = temp.path().to_path_buf();
        let web = Diary::open(dir, None, false, Updates::new(None))?;
        // Someone else is saving, and the browser's diary was never opened.
        let other = Database::open(Some(&temp.path().to_path_buf()))?;
        other.conn().execute_batch("BEGIN IMMEDIATE")?;
        let call = |method, args| web.call(session.clone(), ask(None, method, args));
        let status = json!({"always": false});
        assert_eq!(call("barcodeOnlineStatus", json!([]))?, status);
        // Off here means that nothing is sent, whatever the page asks.
        let lookup = json!(["00067000104022", "always"]);
        assert_eq!(call("barcodeOnlineLookup", lookup)?, false);
        assert_eq!(call("barcodeOnlineAlways", json!([true]))?, true);
        assert_eq!(call("barcodeOnlineStatus", json!([]))?["always"], true);
        // The page can't name another address.
        for code in ["https://example.com", "00067000104022/../x", "67000104022"] {
            assert!(call("barcodeOnlineLookup", json!([code, "tap"])).is_err());
        }
        // Words go nowhere else, and the library here is only read.
        for args in [json!([]), json!([5]), json!(["oat", "https://example.com"])] {
            assert!(call("barcodeOnlineSearch", args).is_err());
        }
        let found = call("barcodeSearch", json!(["oat drink", "en-CA"]))?;
        assert_eq!(found["foods"], json!([]));
        assert!(session.lock().unwrap().is_none());
        assert!(temp.path().join("web-barcodes.json").exists());
        Ok(())
    }

    fn ask(id: Option<&str>, method: &str, args: Value) -> Request {
        Request {
            method: method.into(),
            args: args.as_array().unwrap().clone(),
            request_id: id.map(str::to_owned),
        }
    }

    #[test]
    fn a_restart_keeps_the_id_of_a_diary_and_a_copy_has_another() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (dir, copy) = (temp.path().join("diary"), temp.path().join("copy"));
        let open = |dir: &PathBuf| Diary::open(dir.clone(), None, false, Updates::new(None));
        let settings = |dir: &PathBuf| Database::open(Some(dir))?.all_settings();
        let first = open(&dir)?.id;
        let before = settings(&dir)?;
        assert_eq!(open(&dir)?.id, first);
        assert_eq!(settings(&dir)?, before, "nothing is written for it");
        std::fs::create_dir(&copy)?;
        std::fs::copy(dir.join("diary.sqlite3"), copy.join("diary.sqlite3"))?;
        assert_ne!(open(&copy)?.id, first);
        // The same after putting it where the diary was.
        std::fs::rename(&dir, temp.path().join("old"))?;
        std::fs::rename(&copy, &dir)?;
        assert_ne!(open(&dir)?.id, first);
        Ok(())
    }

    #[test]
    fn a_repeat_from_any_tab_or_a_new_host_saves_once() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let open = || Diary::open(temp.path().to_path_buf(), None, false, Updates::new(None));
        let day = "2031-04-22";
        let pour = |id| ask(id, "addWater", json!([day, 250]));
        let water = |web: &Diary| -> Result<Value> {
            let day = web.call(Session::default(), ask(None, "day", json!([day, day])))?;
            Ok(day["tables"]["water_log"][0]["amount_ml"].clone())
        };
        let web = open()?;
        let tab = Session::default();
        for session in [tab.clone(), tab, Session::default()] {
            web.call(session, pour(Some("one")))?;
        }
        assert_eq!(water(&web)?, 250);
        drop(web);
        let web = open()?;
        web.call(Session::default(), pour(Some("one")))?;
        assert_eq!(water(&web)?, 250);
        // Without an id every request counts, as before.
        web.call(Session::default(), pour(None))?;
        web.call(Session::default(), pour(None))?;
        web.call(Session::default(), pour(Some("two")))?;
        assert_eq!(water(&web)?, 1000);
        Ok(())
    }

    #[test]
    fn reads_run_beside_the_tabs_own_work_and_cannot_write() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().to_path_buf();
        let web = Diary::open(dir, None, false, Updates::new(None))?;
        let session = Session::default();
        let range = json!(["2031-01-01", "2031-04-22"]);
        web.call(
            session.clone(),
            ask(None, "addWater", json!(["2031-04-22", 250])),
        )?;
        // Stands for a save or an undo that takes its time.
        let busy = session.lock().unwrap();
        std::thread::scope(|scope| -> Result<()> {
            let (done, answers) = std::sync::mpsc::channel();
            for method in ["history", "dates", "history", "measurements", "history"] {
                let (web, session, done) = (&web, session.clone(), done.clone());
                let request = ask(None, method, range.clone());
                scope.spawn(move || done.send(web.call(session, request)));
            }
            let mut found = Vec::new();
            for _ in 0..5 {
                let wait = std::time::Duration::from_secs(10);
                found.push(answers.recv_timeout(wait));
            }
            drop(busy);
            for answer in found {
                answer.context("A read waited for the tab")??;
            }
            Ok(())
        })?;
        assert!((1..=READERS).contains(&web.readers.lock().unwrap().len()));
        assert!(web
            .read("addWater", json!(["2031-04-22", 250]))
            .is_err_and(|error| error.to_string().contains("readonly")));
        Ok(())
    }

    #[test]
    fn server_is_set_by_the_operator_and_pairing_is_optional() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path().to_path_buf();
        let web = Diary::open(dir.clone(), None, false, Updates::new(None))?;
        let target = "http://127.0.0.1:8174";
        let pair = json!([target, "0".repeat(64)]);
        let status = web.sync("syncStatus", &json!([]))?;
        assert!(status["allowedServer"].is_null() && status["server"].is_null());
        assert!(web.sync("syncConnect", &pair).is_err());

        // The host can restart between installation and onboarding.
        let web = Diary::open(
            dir.clone(),
            Some(format!("{target}/")),
            false,
            Updates::new(None),
        )?;
        assert_eq!(web.sync("syncStatus", &json!([]))?["offerSetup"], true);
        let other = json!(["http://127.0.0.1:8176", "0".repeat(64)]);
        assert!(web.sync("syncConnect", &other).is_err());
        assert_eq!(web.sync("syncConnect", &pair)?, true);
        let status = web.sync("syncStatus", &json!([]))?;
        assert_eq!(status["server"], target);
        assert_eq!(status["offerSetup"], false);
        assert!(status["pairingId"].is_string());

        let first = json!([&status["pairingId"]]);
        web.sync("syncDisconnect", &first)?;
        web.sync("syncConnect", &pair)?;
        let current = web.sync("syncStatus", &json!([]))?;
        let second = json!([&current["pairingId"]]);
        assert_ne!(first, second);
        for op in ["syncAuto", "syncNow", "syncPreview", "syncDisconnect"] {
            assert!(web.sync(op, &first).is_err());
        }
        assert_eq!(web.sync("syncStatus", &json!([]))?, current);

        // Another tab can hold the lock for a whole transfer.
        let host = &web;
        std::thread::scope(|scope| -> Result<()> {
            let transfer = host.sync_lock.lock().unwrap();
            let (done, status) = std::sync::mpsc::channel();
            scope.spawn(move || done.send(host.sync("syncStatus", &json!([]))));
            let status = status.recv_timeout(std::time::Duration::from_secs(10));
            drop(transfer);
            assert_eq!(status.context("Status waited for a transfer")??, current);
            Ok(())
        })?;

        // Disabling sync on this host doesn't erase the local diary.
        let web = Diary::open(dir, None, false, Updates::new(None))?;
        assert!(web.sync("syncPreview", &second).is_err());
        assert_eq!(web.sync("syncDisconnect", &second)?, true);
        assert!(web.sync("syncStatus", &json!([]))?["server"].is_null());
        Ok(())
    }
}
