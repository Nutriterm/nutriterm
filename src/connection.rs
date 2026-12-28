//! The desktop and terminal share one private connection per local diary.
//! This file stays outside SQLite, so a backup never pairs a new device.
use crate::{db::Database, sync};
use anyhow::{anyhow, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;

const NAME: &str = "sync.json";
/// Raise this only when an older app must not use the file. The desktop and
/// terminal can be different versions, so they skip fields they don't know.
const VERSION: u32 = 1;
pub(crate) const SYNC_BUSY: &str = "A sync is already in progress. Retry shortly.";

// Serialize pairing changes and transfers on the same file used by older
// sync writers. Take the lease before reading the pairing, so disconnect
// cannot report success and then have an old transfer publish more edits.
// Ordinary local changes use SQLite independently of this lock.
fn exclusive(dir: &Path) -> Result<Lease> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("diary.sync-lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Lease(file)),
        Err(fs::TryLockError::WouldBlock) => Err(anyhow!(SYNC_BUSY)),
        Err(fs::TryLockError::Error(err)) => Err(err.into()),
    }
}

/// Unlock explicitly. A child process that another thread starts holds a copy
/// of every open file until it runs its program. Closing ours alone would
/// leave the lock with that copy, and the next request would find it busy.
struct Lease(File);

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn first() -> u32 {
    1
}

#[derive(Deserialize)]
struct Format {
    #[serde(default = "first")]
    version: u32,
}

#[derive(Deserialize, Serialize)]
struct Connection {
    #[serde(default = "first")]
    version: u32,
    server: String,
    token: String,
    pairing: String,
}

fn valid_key(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn read(dir: &Path) -> Result<Option<Connection>> {
    let file = match File::open(dir.join(NAME)) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(anyhow!("Cannot open the local sync settings.")),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            file.metadata()?.permissions().mode() & 0o077 == 0,
            "Restrict sync.json permissions to the owner before syncing."
        );
    }
    let unreadable = |_| anyhow!("Unreadable sync settings. Disconnect and pair again.");
    let mut text = Vec::new();
    file.take(8192).read_to_end(&mut text)?;
    let Format { version } = serde_json::from_slice(&text).map_err(unreadable)?;
    ensure!(
        version <= VERSION,
        "Update Nutriterm on this device to use its sync settings."
    );
    let connection: Connection = serde_json::from_slice(&text).map_err(unreadable)?;
    sync::validate_url(&connection.server)?;
    ensure!(valid_key(&connection.token), "Invalid device key.");
    ensure!(
        uuid::Uuid::parse_str(&connection.pairing).is_ok(),
        "Invalid local pairing. Disconnect and pair again."
    );
    Ok(Some(connection))
}

pub fn server(dir: &Path) -> Result<Option<String>> {
    Ok(read(dir)?.map(|c| c.server))
}

/// Read the displayed address and its opaque ID from the same settings file.
pub fn pairing_info(dir: &Path) -> Result<(Option<String>, Option<String>)> {
    Ok(read(dir)?.map(|c| (c.server, c.pairing)).unzip())
}

/// Local preference scope. A new pairing must never inherit automatic
/// transfers from a previous pairing, even at the same server address.
pub fn pairing_id(dir: &Path) -> Result<Option<String>> {
    Ok(read(dir)?.map(|c| c.pairing))
}

/// Whether this pairing has completed a sync, from the local history alone.
pub fn has_synced(db: &Database, dir: &Path) -> Result<bool> {
    match pairing_id(dir)? {
        Some(pairing) => sync::has_synced(db, &pairing),
        None => Ok(false),
    }
}

/// Only saves local settings. The first transfer always needs a preview.
pub fn connect(dir: &Path, server: &str, key_path: &Path) -> Result<()> {
    let mut token = String::new();
    let key = File::open(key_path).map_err(|_| anyhow!("Cannot open the device file."))?;
    ensure!(key.metadata()?.is_file(), "Select a regular device file.");
    key.take(129)
        .read_to_string(&mut token)
        .map_err(|_| anyhow!("Cannot read the device file."))?;
    connect_with_token(dir, server, &token)
}

/// Used by a browser companion which receives the selected file in memory.
pub fn connect_with_token(dir: &Path, server: &str, token: &str) -> Result<()> {
    let server = sync::server_url(server)?;
    ensure!(token.len() <= 128, "Invalid device file.");
    let token = token.trim();
    ensure!(
        valid_key(token),
        "Use the device file from your Nutriterm server."
    );
    let settings = Connection {
        version: VERSION,
        server,
        token: token.to_owned(),
        pairing: uuid::Uuid::new_v4().to_string(),
    };
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let _guard = exclusive(dir)?;
    let temporary = dir.join(format!(".sync-{}", uuid::Uuid::new_v4()));
    let mut file = options.open(&temporary)?;
    let save = || -> Result<()> {
        file.write_all(&serde_json::to_vec(&settings)?)?;
        file.sync_all()?;
        drop(file);
        fs::hard_link(&temporary, dir.join(NAME))
            .context("Could not save sync settings. Disconnect an existing server first.")?;
        Ok(())
    };
    let result = save();
    fs::remove_file(&temporary)?;
    result
}

pub fn disconnect(dir: &Path) -> Result<()> {
    if !dir.try_exists()? {
        return Ok(());
    }
    let _guard = exclusive(dir)?;
    remove_pairing(dir)
}

/// A disconnect prompt for broken settings must not discard a new pairing
/// that another client saved while the prompt was open.
pub(crate) fn disconnect_unreadable(dir: &Path) -> Result<()> {
    let _guard = exclusive(dir)?;
    ensure!(
        !matches!(read(dir), Ok(Some(_))),
        "Pairing changed. Reopen Options → Sync & Storage."
    );
    remove_pairing(dir)
}

fn remove_pairing(dir: &Path) -> Result<()> {
    match fs::remove_file(dir.join(NAME)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

pub fn exchange(
    db: &Database,
    dir: &Path,
    apply: bool,
    prefer: Option<sync::Resolution>,
    preview: Option<&str>,
) -> Result<sync::Report> {
    exchange_choices(db, dir, apply, prefer.map(sync::Choices::All), preview)
}

/// Rehearse the actual choices using the original snapshot, including
/// counts of records that would disappear on either side.
pub fn preview_choices(
    db: &Database,
    dir: &Path,
    prefer: Option<sync::Choices>,
    preview: &str,
) -> Result<sync::Report> {
    exchange_choices(db, dir, false, prefer, Some(preview))
}

pub fn exchange_choices(
    db: &Database,
    dir: &Path,
    apply: bool,
    prefer: Option<sync::Choices>,
    preview: Option<&str>,
) -> Result<sync::Report> {
    let _guard = exclusive(dir)?;
    let settings = read(dir)?
        .context("Standalone mode. Run nutriterm sync connect --help to pair a server.")?;
    sync::exchange(
        db,
        &settings.server,
        &settings.token,
        &settings.pairing,
        apply,
        prefer,
        preview,
    )
}

fn require_pairing(dir: &Path, id: &str) -> Result<Connection> {
    read(dir)?
        .filter(|settings| settings.pairing == id)
        .context("Pairing changed. Review the connection before syncing.")
}

pub fn disconnect_paired(dir: &Path, id: &str) -> Result<()> {
    let _guard = exclusive(dir)?;
    require_pairing(dir, id)?;
    remove_pairing(dir)
}

pub fn preview_paired(db: &Database, dir: &Path, id: &str) -> Result<sync::Report> {
    transfer_paired(db, dir, id, false)
}

/// Both manual and automatic exchanges must use the pairing the user saw.
pub fn exchange_paired(db: &Database, dir: &Path, pairing_id: &str) -> Result<sync::Report> {
    transfer_paired(db, dir, pairing_id, true)
}

fn transfer_paired(db: &Database, dir: &Path, id: &str, apply: bool) -> Result<sync::Report> {
    let _guard = exclusive(dir)?;
    let settings = require_pairing(dir, id)?;
    sync::exchange(
        db,
        &settings.server,
        &settings.token,
        &settings.pairing,
        apply,
        None,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pairing_is_private_local_and_never_overwrites() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path();
        let token = dir.join("sample.token");
        fs::write(&token, "bad")?;
        assert!(server(dir)?.is_none());
        assert!(connect_with_token(dir, "https://example.org", &"a".repeat(129)).is_err());
        assert!(connect(dir, "https://example.org", &token).is_err());
        fs::write(&token, "a".repeat(64))?;
        assert!(connect(dir, "http://example.org", &token).is_err());
        connect(dir, "https://example.org/", &token)?;
        assert!(connect(dir, "https://other.invalid", &token).is_err());
        assert_eq!(server(dir)?.as_deref(), Some("https://example.org"));
        let first = pairing_id(dir)?.unwrap();
        assert!(uuid::Uuid::parse_str(&first).is_ok());
        assert_eq!(pairing_id(dir)?.unwrap(), first);
        disconnect(dir)?;
        assert!(server(dir)?.is_none());
        assert!(pairing_id(dir)?.is_none());
        connect(dir, "https://example.org", &token)?;
        assert_ne!(pairing_id(dir)?.unwrap(), first);
        let db = Database::open(Some(&dir.to_path_buf()))?;
        let current = pairing_info(dir)?;
        assert_eq!(current, (server(dir)?, pairing_id(dir)?));
        assert!(preview_paired(&db, dir, &first).is_err());
        assert!(disconnect_paired(dir, &first).is_err());
        assert_eq!(pairing_info(dir)?, current);
        let err = exchange_paired(&db, dir, &first).unwrap_err();
        assert!(err.to_string().contains("Pairing changed"));
        assert!(token.exists());
        Ok(())
    }

    // Opening a link or a file dialog starts a process from another thread.
    #[cfg(unix)]
    #[test]
    fn starting_other_programs_never_keeps_the_sync_lock() -> Result<()> {
        use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
        let root = tempfile::tempdir()?;
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    while !done.load(Relaxed) {
                        let _ = std::process::Command::new("true").status();
                    }
                });
            }
            let result = (0..20_000).try_for_each(|_| exclusive(root.path()).map(drop));
            done.store(true, Relaxed);
            result
        })
    }

    #[test]
    fn settings_from_another_version_are_read_or_need_an_update() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path();
        connect_with_token(dir, "https://example.org", &"a".repeat(64))?;
        let pairing = pairing_id(dir)?;
        let file = dir.join(NAME);
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
        assert_eq!(saved["version"], 1);
        // Rewrite the file in place, which keeps its owner-only permissions.
        let write = |changes: serde_json::Value| {
            let mut settings = saved.clone();
            let fields = settings.as_object_mut().unwrap();
            for (name, value) in changes.as_object().unwrap() {
                if value.is_null() {
                    fields.remove(name);
                } else {
                    fields.insert(name.clone(), value.clone());
                }
            }
            fs::write(&file, settings.to_string())
        };
        for readable in [json!({"version": null}), json!({"nickname": "kitchen"})] {
            write(readable)?;
            assert_eq!(pairing_id(dir)?, pairing);
        }
        // A later version can change any other field.
        for (change, hint) in [
            (json!({"version": 2, "token": null}), "Update Nutriterm"),
            (json!({"token": null}), "pair again"),
        ] {
            write(change)?;
            let error = pairing_id(dir).unwrap_err().to_string();
            assert!(error.contains(hint), "{error}");
        }
        Ok(())
    }
}
