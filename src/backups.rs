//! A few daily copies of a diary, made by the programs that keep it open.
//! And checking and restoring a copy of any kind.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{ensure, Context, Result};
use chrono::{Local, NaiveDate};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, InterruptHandle, OpenFlags};
use sha2::{Digest, Sha256};

use crate::db::{discard, private_folder, Database, DIARY_FILENAME, UNFINISHED};
use crate::open_files::Locked;

/// The one switch for every program that opens the diary. On unless "false".
pub const SETTING: &str = "automatic_backups";
/// Marks a restored diary, which is never the usual one.
pub const RESTORED: &str = ".nutriterm-restored";

const FOLDER: &str = "automatic-backups";
/// Copies to keep. Fewer of a large diary or on a small disk.
const KEEP: u64 = 5;
/// Several copies together stay below this, and below a tenth of the disk
/// space they could use.
const MOST: u64 = 2 << 30;
/// Left free on the disk after a copy.
const SPARE: u64 = 500 << 20;

/// The folder of one day's copy. It may not exist.
pub fn folder(dir: &Path, day: NaiveDate) -> PathBuf {
    dir.join(FOLDER).join(day.to_string())
}

/// The days with an automatic copy, latest first.
pub fn days(dir: &Path) -> Vec<NaiveDate> {
    let mut days: Vec<_> = names(dir)
        .filter_map(|name| named(&name))
        .filter(|day| folder(dir, *day).join(DIARY_FILENAME).is_file())
        .collect();
    days.sort_unstable_by(|a, b| b.cmp(a));
    days
}

/// The folder of an open diary, or nothing for one in memory.
pub(crate) fn home(db: &Database) -> Option<PathBuf> {
    let path = db.conn().path().filter(|path| !path.is_empty())?;
    Some(Path::new(path).parent()?.to_owned())
}

/// What an open diary's settings show.
#[derive(Clone, Default)]
pub struct Status {
    pub enabled: bool,
    pub days: Vec<NaiveDate>,
}

impl Status {
    pub fn read(db: &Database) -> Self {
        Self {
            enabled: db.get_setting_bool(SETTING, true),
            days: home(db).map(|dir| days(&dir)).unwrap_or_default(),
        }
    }
}

fn names(dir: &Path) -> impl Iterator<Item = String> {
    let entries = fs::read_dir(dir.join(FOLDER)).into_iter().flatten();
    entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok())
}

/// Only a name written by this module.
fn named(name: &str) -> Option<NaiveDate> {
    let day = NaiveDate::parse_from_str(name, "%Y-%m-%d").ok()?;
    (day.to_string() == name).then_some(day)
}

/// Every table a person fills in, without its settings. A row in one of the
/// others changes with these or comes back by itself.
const RECORDS: [&str; 13] = [
    "diary_entries",
    "activity_entries",
    "daily_meals",
    "daily_notes",
    "weight_log",
    "body_fat_log",
    "water_log",
    "sleep_log",
    "user_profile",
    "nutrient_targets",
    "day_templates",
    "day_template_entries",
    "recipe_ingredients",
];
const OWN_FOODS: &str = "(SELECT id FROM foods WHERE is_custom=1 OR is_recipe=1)";

/// What someone logged, as one number. Nothing for a diary without any.
fn contents(conn: &Connection) -> Result<Option<[u8; 32]>> {
    let mut all: Vec<String> = RECORDS
        .iter()
        .map(|table| format!("SELECT * FROM {table}"))
        .collect();
    all.push(format!("SELECT * FROM foods WHERE id IN {OWN_FOODS}"));
    for (table, order) in [
        ("food_nutrients", "food_id, nutrient_id"),
        ("food_portions", "id"),
        ("food_barcodes", "food_id"),
    ] {
        all.push(format!(
            "SELECT * FROM {table} WHERE food_id IN {OWN_FOODS} ORDER BY {order}"
        ));
    }
    // One moment, even while another program saves.
    let moment = conn.unchecked_transaction()?;
    let mut hash = Sha256::new();
    let mut found = false;
    for sql in all {
        let mut statement = moment.prepare(&sql)?;
        let columns = statement.column_count();
        let mut rows = statement.query([])?;
        hash.update([255]);
        while let Some(row) = rows.next()? {
            found = true;
            for column in 0..columns {
                let number;
                let (kind, bytes) = match row.get_ref(column)? {
                    ValueRef::Null => (0, &[][..]),
                    ValueRef::Integer(n) => {
                        number = n.to_le_bytes();
                        (1, &number[..])
                    }
                    ValueRef::Real(n) => {
                        number = n.to_le_bytes();
                        (2, &number[..])
                    }
                    ValueRef::Text(text) => (3, text),
                    ValueRef::Blob(blob) => (4, blob),
                };
                hash.update([kind]);
                hash.update((bytes.len() as u64).to_le_bytes());
                hash.update(bytes);
            }
        }
    }
    Ok(found.then(|| hash.finalize().into()))
}

/// How many copies of this size to keep. None may fill the disk.
fn room(size: u64, copies: u64, free: u64) -> usize {
    let share = free.saturating_add(copies) / 10;
    if size == 0 || size > share || free < size.saturating_add(SPARE) {
        return 0;
    }
    (share.min(MOST) / size).clamp(1, KEEP) as usize
}

fn size(folder: &Path) -> u64 {
    ["", "-wal"]
        .iter()
        .filter_map(|suffix| fs::metadata(folder.join(format!("{DIARY_FILENAME}{suffix}"))).ok())
        .map(|file| file.len())
        .sum()
}

#[cfg(unix)]
fn free_space(folder: &Path) -> Result<u64> {
    let disk = rustix::fs::statvfs(folder)?;
    Ok(disk.f_bavail.saturating_mul(disk.f_frsize))
}

#[cfg(windows)]
fn free_space(folder: &Path) -> Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: the path ends in a zero and both outlive the call. The two
    // other results may be left out.
    let done = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, null_mut(), null_mut()) };
    ensure!(done != 0, std::io::Error::last_os_error());
    Ok(free)
}

/// Lets the program quit in the middle of a copy.
#[derive(Default)]
struct Stop {
    asked: AtomicBool,
    running: Mutex<Vec<InterruptHandle>>,
}

impl Stop {
    fn check(&self, conn: &Connection) -> Result<()> {
        if let Ok(mut running) = self.running.lock() {
            running.push(conn.get_interrupt_handle());
        }
        ensure!(!self.asked.load(Ordering::Acquire), "Closing");
        Ok(())
    }
}

/// Copy the diary if this day has no copy yet and something changed since the
/// latest one. True after a new copy.
fn copy_day(
    dir: &Path,
    today: NaiveDate,
    free: impl FnOnce(&Path) -> Result<u64>,
    stop: &Stop,
) -> Result<bool> {
    let target = folder(dir, today);
    let diary = dir.join(DIARY_FILENAME);
    if target.exists() || !diary.is_file() {
        return Ok(false);
    }
    let reader = Database::open_reader(&diary)?;
    stop.check(reader.conn())?;
    if !reader.get_setting_bool(SETTING, true) {
        return Ok(false);
    }
    let Some(now) = contents(reader.conn())? else {
        return Ok(false);
    };
    drop(reader);

    let copies = dir.join(FOLDER);
    private_folder().recursive(true).create(&copies)?;
    // Several programs can have one diary open. Windows locks no file that is
    // open only for appending.
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(copies.join(".lock"))?;
    let _lock = match Locked::new(lock) {
        Err(TryLockError::WouldBlock) => return Ok(false),
        lock => lock?,
    };
    if target.exists() {
        return Ok(false);
    }
    // A later date comes from a wrong clock, now or then. Travelling west
    // can also bring yesterday back.
    let tomorrow = today.succ_opt().unwrap_or(today);
    let kept = days(dir);
    if let Some(latest) = kept.iter().find(|day| **day <= tomorrow) {
        let copy = Database::open_reader(&folder(dir, *latest).join(DIARY_FILENAME))
            .and_then(|copy| contents(copy.conn()));
        // A copy that can't be read any more needs a new one.
        if copy.is_ok_and(|then| then == Some(now)) {
            return Ok(false);
        }
    }
    // What a program left behind when it was killed.
    for name in names(dir) {
        if name.strip_prefix("unfinished-").and_then(named).is_some() {
            discard(&copies.join(&name), DIARY_FILENAME);
            discard(&copies.join(&name), UNFINISHED);
        }
    }
    let used = kept.iter().map(|day| size(&folder(dir, *day))).sum();
    let keep = room(size(dir), used, free(&copies)?);
    if keep == 0 {
        return Ok(false);
    }
    let db = Database::open(Some(&dir.to_owned()))?;
    stop.check(db.conn())?;
    db.backup_with(&target, |copy| stop.check(copy))?;
    prune(dir, tomorrow, keep);
    Ok(true)
}

/// Remove the oldest copies, and nothing this module didn't make.
fn prune(dir: &Path, tomorrow: NaiveDate, keep: usize) {
    // Someone may have opened a copy in place and logged in it.
    let untouched = |day: &NaiveDate| {
        fs::read_dir(folder(dir, *day)).is_ok_and(|files| {
            files
                .flatten()
                .all(|file| file.file_name() == DIARY_FILENAME)
        })
    };
    let (later, known): (Vec<_>, Vec<_>) = days(dir)
        .into_iter()
        .filter(untouched)
        .partition(|day| *day > tomorrow);
    let wrong = if known.len() < keep { &[][..] } else { &later };
    for day in known.iter().skip(keep).chain(wrong) {
        discard(&folder(dir, *day), DIARY_FILENAME);
    }
}

/// Makes the day's copy soon after a program started and looks again every
/// hour. Nobody waits for it, and it never reports a problem.
pub struct Keeper {
    stop: Arc<Stop>,
    wait: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Keeper {
    pub fn start(dir: PathBuf, after: Duration) -> Self {
        const AGAIN: Duration = Duration::from_secs(60 * 60);
        let stop = Arc::new(Stop::default());
        let (wait, asked) = mpsc::channel();
        let running = stop.clone();
        let thread = thread::Builder::new()
            .name("backup".into())
            .spawn(move || {
                let mut pause = after;
                while asked.recv_timeout(pause) == Err(mpsc::RecvTimeoutError::Timeout) {
                    let today = Local::now().date_naive();
                    let _ = copy_day(&dir, today, free_space, &running);
                    if let Ok(mut done) = running.running.lock() {
                        done.clear();
                    }
                    pause = AGAIN;
                }
            })
            .ok();
        Self {
            stop,
            wait: Some(wait),
            thread,
        }
    }
}

impl Drop for Keeper {
    /// Closes the diary. A copy in progress is given up, and the next start
    /// makes it.
    fn drop(&mut self) {
        self.stop.asked.store(true, Ordering::Release);
        self.wait = None;
        let started = Instant::now();
        while self.thread.as_ref().is_some_and(|t| !t.is_finished()) {
            if started.elapsed() > Duration::from_secs(3) {
                return;
            }
            if let Ok(running) = self.stop.running.lock() {
                running.iter().for_each(InterruptHandle::interrupt);
            }
            thread::sleep(Duration::from_millis(5));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A copy of a diary that can be restored.
pub struct Copy {
    pub file: PathBuf,
    pub digest: [u8; 32],
    pub entries: i64,
    pub activities: i64,
    pub from: Option<String>,
    pub to: Option<String>,
    pub upgrade: bool,
}

// A backup opened as a live diary after preview could have newer rows
// in a WAL, even while the original database file still hashes identically.
fn complete(path: &Path) -> Result<()> {
    ensure!(
        path.symlink_metadata().is_ok_and(|m| m.is_file()),
        "Select a Nutriterm backup folder containing diary.sqlite3."
    );
    for suffix in ["-wal", "-shm", "-journal"] {
        ensure!(
            !path
                .with_file_name(format!("{DIARY_FILENAME}{suffix}"))
                .try_exists()?,
            "Use Save backup to make a consistent copy first."
        );
    }
    Ok(())
}

/// Never open the source in write mode or copy its device key. Check the
/// exact bytes again after the user chooses a destination for the restore.
pub fn inspect(folder: &Path) -> Result<Copy> {
    let path = folder.join(DIARY_FILENAME);
    complete(&path)?;
    let mut file = File::open(&path)?;
    let mut digest = Sha256::new();
    std::io::copy(&mut file, &mut digest)?;
    let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
    let version: i64 = db
        .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
        .context("This file is not a Nutriterm diary.")?;
    ensure!(
        matches!(version, 1 | 2),
        "This backup needs another Nutriterm version."
    );
    let status: String = db.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    ensure!(status == "ok", "This backup failed its integrity check.");
    let (entries, from, to) = db.query_row(
        "SELECT count(*),min(date),max(date) FROM diary_entries WHERE deleted_at IS NULL",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let activities = db.query_row(
        "SELECT count(*) FROM activity_entries WHERE deleted_at IS NULL",
        [],
        |row| row.get(0),
    )?;
    Ok(Copy {
        file: path,
        digest: digest.finalize().into(),
        entries,
        activities,
        from,
        to,
        upgrade: version == 1,
    })
}

/// Restore into a new, private folder inside `parent`. The folder goes away
/// again unless the caller keeps it.
pub fn restore(source: &Path, expected: [u8; 32], parent: &Path) -> Result<tempfile::TempDir> {
    complete(source)?;
    let folder = tempfile::Builder::new()
        .prefix("Nutriterm-Restored-")
        .tempdir_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o700))?;
    }
    let mut output = File::create_new(folder.path().join(DIARY_FILENAME))?;
    std::io::copy(&mut File::open(source)?, &mut output)?;
    output.sync_all()?;
    drop(output);
    complete(source)?;
    let copy = inspect(folder.path())?;
    ensure!(
        copy.digest == expected,
        "This backup changed. Preview it again."
    );
    // Restore consent covers only the verified copy in this new folder.
    let dir = folder.path().to_owned();
    if copy.upgrade {
        Database::upgrade_diary(&dir)
            .context("Could not upgrade the restored copy. The original backup is unchanged.")?;
    }
    crate::desktop::initialize(&Database::open(Some(&dir))?)?;
    File::create_new(folder.path().join(RESTORED))?;
    Ok(folder)
}

/// Restore into a folder that doesn't exist yet, with a configuration file
/// that opens it in the terminal.
pub fn restore_to(copy: &Copy, folder: &Path) -> Result<PathBuf> {
    let folder = std::path::absolute(folder)?;
    let free = || {
        ensure!(
            folder.symlink_metadata().is_err(),
            "{} already exists. Choose a new folder.",
            folder.display()
        );
        Ok(())
    };
    free()?;
    let parent = folder.parent().context("Choose a new folder.")?;
    ensure!(parent.is_dir(), "{} isn't a folder.", parent.display());
    let restored = restore(&copy.file, copy.digest, parent)?;
    let path = folder
        .to_str()
        .context("Choose a folder with a plain name.")?;
    let config = toml::Table::from_iter([("data_dir".to_owned(), path.into())]);
    fs::write(restored.path().join("restore.toml"), config.to_string())?;
    free()?;
    fs::rename(restored.path(), &folder)?;
    // It has another name now, so there is nothing left to clean up.
    let _ = restored.keep();
    Ok(folder)
}

#[cfg(test)]
mod tests;
