//! The diary's file: opening it, reading it on a disk that takes no more
//! writes, and copying it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use rusqlite::{params, Connection, ErrorCode, OpenFlags, MAIN_DB};

use super::edits::error_code;
use super::{Database, CURRENT_SCHEMA_VERSION, DIARY_FILENAME, IMPORTED_FOOD_ID_TOP};
use crate::import::{bundled::LACKS_CALORIES, dsld::LACKS_SERVINGS};

// Another local client may be confirming a conditional server write inside
// its transaction (15 s network deadline). Give that writer time to commit or
// roll back, including during a concurrent open.
const WAIT: Duration = Duration::from_secs(20);

pub(crate) fn private_folder() -> std::fs::DirBuilder {
    #[allow(unused_mut, reason = "only Unix sets a mode")]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
}

impl Database {
    pub fn resolve_data_dir(data_dir: Option<&PathBuf>) -> PathBuf {
        if let Some(d) = data_dir {
            return d.clone();
        }
        if let Ok(env_dir) = std::env::var("NUTRITERM_DATA_DIR") {
            if !env_dir.trim().is_empty() {
                return PathBuf::from(env_dir);
            }
        }
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("~/.local/share"))
            .join("nutriterm")
    }

    /// Preflight for interactive clients only. The write transaction also
    /// checks the actual version, even if the file changed since this call.
    /// Opening the diary reports whatever else is wrong with it.
    pub fn needs_upgrade(dir: &Path) -> Result<bool> {
        let path = dir.join(DIARY_FILENAME);
        if !path.try_exists()? {
            return Ok(false);
        }
        let found = connect(&path, OpenFlags::SQLITE_OPEN_READ_ONLY);
        Ok(matches!(found, Ok((_, Some(1)))))
    }

    pub fn open(data_dir: Option<&PathBuf>) -> Result<Self> {
        Self::open_inner(data_dir, false)
    }

    /// Call only after explicit consent to upgrade this specific directory.
    pub fn upgrade_diary(dir: &PathBuf) -> Result<()> {
        Self::open_inner(Some(dir), true)?;
        Ok(())
    }

    fn open_inner(data_dir: Option<&PathBuf>, upgrade: bool) -> Result<Self> {
        let dir = Self::resolve_data_dir(data_dir);
        private_folder().recursive(true).create(&dir)?;
        let path = dir.join(DIARY_FILENAME);
        let size = filled_size(&path)?;
        let (conn, version) = connect(&path, OpenFlags::default())?;
        // SQLite clears a copy that was cut off. Filling it with a new diary
        // would hide that everything in it is gone.
        anyhow::ensure!(version.is_some() || size <= NEW_FILE, no_contents(&path));
        conn.execute_batch("PRAGMA foreign_keys=ON;")?;
        // Everything can be read from a diary that can't be written. A save
        // reports the reason.
        if conn.is_readonly(MAIN_DB)? {
            check_version(version, upgrade)?;
            return Ok(Self { conn });
        }
        use_wal(&conn)?;
        if size == 0 {
            let _ = std::fs::remove_file(beside(&path, STARTED));
        }
        // The default flush on a Mac ends at the drive's own memory, which a
        // power cut empties.
        #[cfg(target_os = "macos")]
        conn.execute_batch("PRAGMA fullfsync=ON; PRAGMA checkpoint_fullfsync=ON;")?;
        restrict_permissions(&path);

        // A failed check is not an answer. The setup reports the cause.
        if !is_set_up(&conn).unwrap_or(false) {
            Self::initialize_with_consent(&conn, upgrade)?;
        }
        let _ = crate::activities::seed_bundled_catalog_if_empty(&conn);

        Ok(Self { conn })
    }

    /// Open a diary that is already in use once more, only to read from it.
    pub(crate) fn open_reader(path: &Path) -> Result<Self> {
        let (conn, _) = connect(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(Self { conn })
    }

    /// Open an in-memory database (for testing).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch("PRAGMA foreign_keys=ON;")?;
        Self::initialize_with_consent(&conn, false)?;
        let _ = crate::activities::seed_bundled_catalog_if_empty(&conn);
        Ok(Self { conn })
    }

    /// Make a consistent snapshot including committed changes in the WAL.
    /// Requiring a new directory keeps existing backups intact.
    pub fn backup(&self, directory: &Path) -> Result<PathBuf> {
        self.backup_with(directory, |_| Ok(()))
    }

    /// The same, with a last check of the copy that can still refuse it.
    pub(crate) fn backup_with(
        &self,
        directory: &Path,
        check: impl FnOnce(&Connection) -> Result<()>,
    ) -> Result<PathBuf> {
        // An offline copy can be paired independently later. Never let two
        // copies assign different identities to the same pre-backup rows.
        let assign = || -> Result<()> {
            let tx = self.write_transaction()?;
            Self::ensure_record_identities(&tx, true)?;
            Ok(tx.commit()?)
        };
        if Self::lacks_record_identities(&self.conn).unwrap_or(true) {
            if let Err(error) = assign() {
                // A diary on a failing disk can still be copied off it.
                anyhow::ensure!(disk_refused(&error), error);
            }
        }
        Self::snapshot(&self.conn, directory, |copy| {
            check(copy)?;
            Self::ensure_record_identities(copy, true)
        })
    }

    /// Copy the diary into a new folder, which gets its name once the copy is
    /// complete and on the disk. Until then neither the folder nor the file
    /// has a name that Nutriterm would open.
    pub(super) fn snapshot(
        conn: &Connection,
        directory: &Path,
        finish: impl FnOnce(&Connection) -> Result<()>,
    ) -> Result<PathBuf> {
        let cannot_create = |folder: &Path, error: std::io::Error| {
            anyhow::anyhow!(
                "Cannot create backup directory {}: {error}",
                folder.display()
            )
        };
        let mut name = std::ffi::OsString::from("unfinished-");
        name.push(directory.file_name().context("Invalid backup path")?);
        let unfinished = directory.with_file_name(name);
        if directory.symlink_metadata().is_ok() {
            let error = std::io::ErrorKind::AlreadyExists.into();
            return Err(cannot_create(directory, error));
        }
        // What a backup to the same folder left behind when it was killed.
        discard(&unfinished, UNFINISHED);
        private_folder()
            .create(&unfinished)
            .map_err(|error| cannot_create(&unfinished, error))?;
        let copied = copy_into(conn, &unfinished, finish)
            .and_then(|()| Ok(std::fs::rename(&unfinished, directory)?));
        if let Err(error) = copied {
            discard(&unfinished, DIARY_FILENAME);
            discard(&unfinished, UNFINISHED);
            return Err(error);
        }
        // People read this name, and Windows resolves it to `\\?\C:\...`.
        let directory = std::path::absolute(directory)?;
        flush_folder(directory.parent().unwrap_or(&directory))?;
        Ok(directory.join(DIARY_FILENAME))
    }
}

/// An empty database of ours, before its first table is saved.
const NEW_FILE: u64 = 4096;

fn no_contents(path: &Path) -> anyhow::Error {
    anyhow::anyhow!("Empty diary file {}. Restore a backup.", path.display())
}

/// A file beside a new diary for as long as that is empty.
const STARTED: &str = "-new";

/// The size of an existing diary, or 0 for a new one. A new file is empty
/// only for an instant, unless its program was killed in it. Any other that
/// stays empty was cut off while it was copied.
fn filled_size(path: &Path) -> Result<u64> {
    let started = beside(path, STARTED);
    for _ in 0..40 {
        match std::fs::metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let _ = std::fs::write(&started, "");
                return Ok(0);
            }
            Ok(file) if file.len() == 0 && started.exists() => return Ok(0),
            Ok(file) if file.len() == 0 => std::thread::sleep(Duration::from_millis(50)),
            found => return Ok(found?.len()),
        }
    }
    Err(no_contents(path))
}

/// Connect without changing the file, and read the diary's version. A new
/// file has none.
fn connect(path: &Path, flags: OpenFlags) -> Result<(Connection, Option<u32>)> {
    let look = |conn: Connection| -> Result<_> {
        conn.busy_timeout(WAIT)?;
        let version = diary_version(&conn, path)?;
        Ok((conn, version))
    };
    look(Connection::open_with_flags(path, flags)?).or_else(|error| {
        // Reading needs a small file beside the diary, for programs to take
        // turns. A full or read-only disk has no room for it. The diary is
        // complete without one unless it left changes in a `-wal` file.
        let left = std::fs::metadata(beside(path, "-wal")).map_or(0, |file| file.len());
        if !disk_refused(&error) || left > 0 {
            return Err(error);
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
        let alone = file_uri(path)
            .and_then(|uri| Ok(Connection::open_with_flags(uri, flags)?))
            .and_then(look);
        alone.map_err(|_| error)
    })
}

fn disk_refused(error: &anyhow::Error) -> bool {
    use ErrorCode::{CannotOpen, DiskFull, ReadOnly, SystemIoFailure};
    matches!(
        error_code(error),
        Some(CannotOpen | DiskFull | ReadOnly | SystemIoFailure)
    )
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn file_uri(path: &Path) -> Result<String> {
    let path = path
        .to_str()
        .context("Invalid diary path")?
        .replace('%', "%25")
        .replace('?', "%3f")
        .replace('#', "%23");
    // Two slashes at the start would name a computer. Windows names keep
    // their backslashes, which mean nothing here: `C:\`, `\\?\`, `\\nas\`.
    let start = if path.starts_with('/') { "//" } else { "" };
    Ok(format!("file:{start}{path}?immutable=1"))
}

fn diary_version(conn: &Connection, path: &Path) -> Result<Option<u32>> {
    let (tables, ours): (i64, bool) = conn.query_row(
        "SELECT COUNT(*), COUNT(*) FILTER (WHERE name = 'schema_version') > 0
         FROM sqlite_schema WHERE type = 'table'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if tables == 0 {
        return Ok(None);
    }
    anyhow::ensure!(ours, "Not a Nutriterm diary: {}", path.display());
    let version = conn.query_row("SELECT version FROM schema_version", [], |row| row.get(0))?;
    Ok(Some(version))
}

/// The version of an existing diary, if this Nutriterm can use it.
pub(super) fn check_version(version: Option<u32>, upgrade: bool) -> Result<()> {
    let version = version.unwrap_or(CURRENT_SCHEMA_VERSION);
    anyhow::ensure!(
        version == 1 || version == CURRENT_SCHEMA_VERSION,
        "Unsupported diary version {version}. Select another data directory."
    );
    anyhow::ensure!(version != 1 || upgrade, "This diary needs an upgrade. Older Nutriterm versions including 0.6.1 cannot open the upgraded diary. Close them and use Nutriterm 1.0 or later with --upgrade-diary info to back up and upgrade it.");
    Ok(())
}

/// Unlike every other statement, this one doesn't wait its turn by itself.
fn use_wal(conn: &Connection) -> Result<()> {
    let started = Instant::now();
    loop {
        let switched = conn
            .query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))
            .map_err(anyhow::Error::from);
        match switched {
            Err(error)
                if error_code(&error) == Some(ErrorCode::DatabaseBusy)
                    && started.elapsed() < WAIT =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            done => return done,
        }
    }
}

/// Whether an earlier open already did everything in
/// [`Database::initialize_with_consent`]. Reading never waits, so opening a
/// diary doesn't stand in line behind another program's import. Add each new
/// step of the setup here as well.
fn is_set_up(conn: &Connection) -> rusqlite::Result<bool> {
    let tx = conn.unchecked_transaction()?;
    let installed: bool = tx.query_row(
        "SELECT COUNT(*) = 10 FROM sqlite_schema WHERE name IN (
             'schema_version', 'foods_fts', 'food_barcodes', 'csv_import_batches',
             'import_batch_history', 'sync_entities', 'diary_entries_sync_identity',
             'activity_entries_sync_identity', 'day_templates_sync_identity',
             'foods_sync_identity')",
        [],
        |row| row.get(0),
    )?;
    if !installed {
        return Ok(false);
    }
    tx.query_row(
        &format!(
            "SELECT (SELECT version FROM schema_version) = ?1
                AND EXISTS (SELECT 1 FROM meals)
                AND NOT {LACKS_CALORIES}
                AND NOT {LACKS_SERVINGS}
                AND NOT EXISTS (SELECT 1 FROM food_nutrients
                    WHERE food_id IN (2163170, 2163171, 2163172) AND nutrient_id = 1177)
                AND NOT EXISTS (SELECT 1 FROM foods
                    WHERE id > ?2 AND id < 0 AND deleted_at IS NULL
                      AND NOT EXISTS (SELECT 1 FROM foods_fts WHERE rowid = foods.id))"
        ),
        params![CURRENT_SCHEMA_VERSION, IMPORTED_FOOD_ID_TOP],
        |row| row.get(0),
    )
}

/// Keep other accounts out of the SQLite files on Unix. An existing data
/// directory can also contain unrelated files, so leave its permissions
/// alone. A file its owner made read-only stays that way.
fn restrict_permissions(_path: &Path) {
    #[cfg(unix)]
    for suffix in ["", "-wal", "-shm"] {
        use std::os::unix::fs::PermissionsExt;
        let path = beside(_path, suffix);
        let Ok(file) = std::fs::metadata(&path) else {
            continue;
        };
        let mode = file.permissions().mode();
        if mode & 0o077 != 0 {
            let private = std::fs::Permissions::from_mode(mode & 0o700);
            let _ = std::fs::set_permissions(&path, private);
        }
    }
}

pub(crate) const UNFINISHED: &str = "unfinished.sqlite3";

fn copy_into(
    conn: &Connection,
    folder: &Path,
    finish: impl FnOnce(&Connection) -> Result<()>,
) -> Result<()> {
    let path = folder.join(UNFINISHED);
    conn.execute(
        "VACUUM INTO ?1",
        [path.to_str().context("Invalid backup path")?],
    )?;
    restrict_permissions(&path);
    let copy = Connection::open(&path)?;
    finish(&copy)?;
    crate::sync::mark_backup(&copy)?;
    let result: String = copy.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    anyhow::ensure!(result == "ok", "Incomplete backup: {result}");
    copy.close().map_err(|(_, error)| error)?;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)?
        .sync_all()?;
    std::fs::rename(&path, folder.join(DIARY_FILENAME))?;
    flush_folder(folder)
}

/// Remove one database this module made, and its folder if nothing else is in it.
pub(crate) fn discard(folder: &Path, name: &str) {
    for suffix in ["", "-journal"] {
        let _ = std::fs::remove_file(beside(&folder.join(name), suffix));
    }
    let _ = std::fs::remove_dir(folder);
}

/// A new name survives a power cut once its folder is on the disk too.
fn flush_folder(_folder: &Path) -> Result<()> {
    #[cfg(unix)]
    std::fs::File::open(_folder)?.sync_all()?;
    Ok(())
}
