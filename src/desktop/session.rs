use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Idle connections kept for reading. More may run at once.
const READERS: usize = 3;

/// The commands that work on any connection, also one that can't write.
pub fn only_reads(method: &str) -> bool {
    matches!(
        method,
        "day"
            | "dates"
            | "history"
            | "measurements"
            | "foods"
            | "search"
            | "heldBarcodes"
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

/// One window's diary. Edits and their undo share a connection. Reads run
/// beside them, so neither a long chart nor another program's save holds
/// up the page.
pub struct Session {
    dir: PathBuf,
    ready: AtomicBool,
    edits: Mutex<Option<Database>>,
    readers: Mutex<Vec<Database>>,
}

impl Session {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            ready: AtomicBool::new(false),
            edits: Mutex::new(None),
            readers: Mutex::new(Vec::new()),
        }
    }

    /// For [`with_sync_history`], which keeps this window's undo steps.
    pub fn edits(&self) -> &Mutex<Option<Database>> {
        &self.edits
    }

    /// Closing the last connection moves the latest edits from the log
    /// beside the diary into its own file. One in use is left alone.
    pub fn close(&self) {
        self.ready.store(false, Ordering::Release);
        self.idle().clear();
        if let Ok(mut edits) = self.edits.try_lock() {
            *edits = None;
        }
    }

    pub fn call(&self, method: &str, args: Value) -> Result<Value> {
        if only_reads(method) && self.ready.load(Ordering::Acquire) {
            return self.read(method, args);
        }
        let mut edits = self
            .edits
            .lock()
            .map_err(|_| anyhow::anyhow!("Please reopen Nutriterm."))?;
        if edits.is_none() {
            let db = Database::open(Some(&self.dir))?;
            initialize(&db)?;
            *edits = Some(db);
            self.ready.store(true, Ordering::Release);
        }
        let db = edits.as_ref().context("Cannot open this diary.")?;
        if method == "dataVersion" {
            return Ok(json!(db.data_version()));
        }
        dispatch(db, method, args)
    }

    fn idle(&self) -> MutexGuard<'_, Vec<Database>> {
        self.readers.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn read(&self, method: &str, args: Value) -> Result<Value> {
        let last = self.idle().pop();
        let db = match last {
            Some(db) => db,
            None => {
                let db = Database::open(Some(&self.dir))?;
                db.conn().execute_batch("PRAGMA query_only=ON")?;
                db
            }
        };
        let day = (method == "day").then(|| args[0].clone());
        let answer = dispatch(&db, method, args);
        let mut idle = self.idle();
        if idle.len() < READERS {
            idle.push(db);
        }
        drop(idle);
        if let (Some(day), Ok(answer)) = (day, &answer) {
            // An edit in progress is followed by another read of the day.
            if let Ok(Some(db)) = self.edits.try_lock().as_deref() {
                keep_budget(db, &day, answer);
            }
        }
        answer
    }
}
