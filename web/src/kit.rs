//! Replace this whole server kit with a newer signed one, for operators who
//! allow it. A browser can only ask for the release it was shown. It never
//! chooses a link, a folder or a file. The launcher does the rest: it stops
//! Sync, backs everything up, calls `activate` and starts the new kit.
use anyhow::{ensure, Context, Result};
use nutriterm::{
    open_files::run_new,
    release_check,
    signed_release::{Offer, Product},
};
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
};
use tokio::sync::Notify;

/// Tells the launcher that a verified kit is waiting beside this one.
pub const RESTART: i32 = 75;
const TARGET: &str = "linux-x64";
const CHANNEL: Option<&str> = option_env!("NUTRITERM_SERVER_UPDATE_CHANNEL");
const PUBLIC_KEY: Option<&str> = option_env!("NUTRITERM_UPDATE_PUBLIC_KEY");

const _: () = assert!(
    match (CHANNEL, PUBLIC_KEY) {
        (Some(channel), Some(key)) => {
            cfg!(all(target_os = "linux", target_arch = "x86_64"))
                && matches!(channel.as_bytes(), b"linux-x64")
                && key.len() == 64
        }
        (channel, _) => channel.is_none(),
    },
    "Expected the linux-x64 server channel and an Ed25519 public key in lowercase hex"
);

const PROGRAMS: [&str; 3] = ["start", "nutriterm-web", "nutriterm-sync"];
/// The rest of a kit's top level, as listed in package-linux/build.py. A
/// folder with anything else in it holds someone's own files.
const CONTENTS: [&str; 18] = [
    "assets",
    "docs",
    "BUILDING.md",
    "CONTRIBUTING.md",
    "CREDITS.md",
    "DISCLAIMER.md",
    "GO-LICENSE",
    "LICENSE",
    "LICENSE-APACHE",
    "LICENSING.md",
    "NOTICE",
    "OPERATIONS.md",
    "README.md",
    "RENDERER-LICENSES.txt",
    "RUST-COPYRIGHT.html",
    "SECURITY.md",
    "THIRD_PARTY_LICENSES.txt",
    "THIRD_PARTY_NOTICES.md",
];

fn beside(kit: &Path, suffix: &str) -> Result<PathBuf> {
    let name = kit.file_name().context("No kit folder")?;
    let name = name.to_str().context("Unexpected folder name")?;
    Ok(kit.with_file_name(format!(".{name}.{suffix}")))
}

/// Only this account may be able to change the kit or the folder it sits in.
fn replaceable(kit: &Path) -> bool {
    let account = rustix::process::geteuid().as_raw();
    let private = |path: &Path| {
        fs::symlink_metadata(path).is_ok_and(|folder| {
            folder.is_dir()
                && folder.uid() == account
                && folder.mode() & 0o002 == 0
                && folder.mode() & 0o300 == 0o300
        })
    };
    let expected = |entry: io::Result<fs::DirEntry>| {
        entry.is_ok_and(|entry| {
            let name = entry.file_name();
            PROGRAMS.iter().chain(&CONTENTS).any(|known| name == *known)
        })
    };
    kit.is_absolute()
        && kit.parent().is_some_and(private)
        && private(kit)
        && PROGRAMS.iter().all(|name| kit.join(name).is_file())
        && fs::read_dir(kit).is_ok_and(|mut entries| entries.all(expected))
}

/// Remove an earlier update's folder, and nothing that isn't one.
fn discard(folder: &Path) -> Result<()> {
    if fs::symlink_metadata(folder).is_err() {
        return Ok(());
    }
    ensure!(replaceable(folder), "Unexpected files in {folder:?}");
    Ok(fs::remove_dir_all(folder)?)
}

const UNEXPECTED: &str = "The download has unexpected files.";
const FAILS: &str = "The new version doesn't start on this computer.";
const CHANGED: &str = "GitHub now offers another release. Check for updates again.";

fn unpack(package: &Path, root: &str, kit: &Path) -> Result<()> {
    const LIMIT: u64 = 1 << 30;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(File::open(package)?));
    let mut total = 0;
    fs::create_dir(kit)?;
    for entry in archive.entries()? {
        let mut entry = entry?;
        ensure!(entry.header().entry_type().is_file(), UNEXPECTED);
        let path = entry.path()?.into_owned();
        let name = path.strip_prefix(root).context(UNEXPECTED)?;
        ensure!(
            name.components().count() > 0
                && name.components().all(|c| matches!(c, Component::Normal(_))),
            UNEXPECTED
        );
        total += entry.size();
        ensure!(total <= LIMIT, UNEXPECTED);
        let destination = kit.join(name);
        fs::create_dir_all(destination.parent().context("No folder")?)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(entry.header().mode()? & 0o755)
            .open(&destination)?;
        io::copy(&mut entry, &mut file)?;
        file.sync_all()?;
    }
    Ok(())
}

/// A release can need a newer system library than this machine has. Find out
/// while the current kit is still running.
fn starts(kit: &Path, version: &str, scratch: &Path) -> Result<()> {
    let web = run_new(
        Command::new(kit.join("nutriterm-web"))
            .arg("--version")
            .stdin(Stdio::null()),
    )?;
    let expected = format!("nutriterm-web {version}");
    ensure!(
        web.status.success() && web.stdout.trim_ascii() == expected.as_bytes(),
        FAILS
    );
    let sync = run_new(
        Command::new(kit.join("nutriterm-sync"))
            .arg("devices")
            .env("NUTRITERM_SYNC_DATA", scratch.join("sync"))
            .stdin(Stdio::null()),
    )?;
    ensure!(sync.status.success() && sync.stdout.is_empty(), FAILS);
    let launcher = Command::new("bash")
        .arg("-n")
        .arg(kit.join("start"))
        .output()?;
    ensure!(launcher.status.success(), FAILS);
    Ok(())
}

/// Build the new kit in a private folder, then give it its waiting name.
fn prepare(package: &Path, offer: &Offer, scratch: &Path, kit: &Path) -> Result<()> {
    let root = offer.artifact.strip_suffix(".tar.gz");
    let staged = scratch.join("kit");
    unpack(package, root.context("Unexpected archive")?, &staged)?;
    starts(&staged, &offer.version, scratch)?;
    let next = beside(kit, "next")?;
    discard(&next)?;
    fs::rename(staged, next)?;
    Ok(())
}

fn install(offer: &Offer, kit: &Path) -> Result<()> {
    // A withdrawn or superseded release must not install from an old notice.
    let latest = release_check::check()?;
    ensure!(latest.newer && latest.version == offer.version, CHANGED);
    ensure!(discover(&offer.version)? == *offer, CHANGED);
    ensure!(replaceable(kit), "Unexpected files in {kit:?}");
    // Beside the kit, so the last step is a rename on one filesystem.
    let scratch = tempfile::Builder::new()
        .prefix(".nutriterm-update-")
        .tempdir_in(kit.parent().context("No folder")?)?;
    let package = scratch.path().join(&offer.artifact);
    offer.download(&package)?;
    prepare(&package, offer, scratch.path(), kit)
}

fn discover(version: &str) -> Result<Offer> {
    ensure!(CHANNEL.is_some(), "This copy can't install updates.");
    let key = PUBLIC_KEY.context("No update key")?;
    Offer::discover(Product::Server, version, TARGET, key)
}

/// Swap the waiting kit into this one's place. The path stays the same, so a
/// service or shortcut keeps working. The version it replaces stays beside it.
pub fn activate(kit: &Path) -> Result<()> {
    let (next, previous) = (beside(kit, "next")?, beside(kit, "previous")?);
    ensure!(replaceable(kit) && replaceable(&next), "Unexpected files");
    #[cfg(target_os = "linux")]
    let swapped = {
        use rustix::fs::{renameat_with, RenameFlags, CWD};
        renameat_with(CWD, &next, CWD, kit, RenameFlags::EXCHANGE).is_ok()
    };
    #[cfg(not(target_os = "linux"))]
    let swapped = false;
    if swapped {
        // The new kit is in place. Nothing below can undo that.
        let _ = discard(&previous).and_then(|()| Ok(fs::rename(&next, &previous)?));
    } else {
        // Some network filesystems can't exchange two folders in one step.
        discard(&previous)?;
        fs::rename(kit, &previous)?;
        if let Err(error) = fs::rename(&next, kit) {
            fs::rename(&previous, kit)?;
            return Err(error.into());
        }
    }
    let _ = kit.parent().map(|dir| File::open(dir)?.sync_all());
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Idle,
    Working,
    Failed,
    Ready,
}

pub struct Updates {
    kit: Option<PathBuf>,
    offered: Mutex<Option<Offer>>,
    stage: Mutex<Stage>,
    ready: Notify,
}

impl Updates {
    /// The launcher names its kit only when the operator allows updates.
    pub fn new(kit: Option<PathBuf>) -> Arc<Self> {
        let running = std::env::current_exe().and_then(fs::canonicalize).ok();
        Self::at(kit.filter(|kit| CHANNEL.is_some() && running == Some(kit.join("nutriterm-web"))))
    }

    fn at(kit: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            kit,
            offered: Mutex::new(None),
            stage: Mutex::new(Stage::Idle),
            ready: Notify::new(),
        })
    }

    fn kit(&self) -> Option<&Path> {
        self.kit.as_deref().filter(|kit| replaceable(kit))
    }

    fn set(&self, stage: Stage) {
        *self.stage.lock().unwrap_or_else(|e| e.into_inner()) = stage;
    }

    fn stage(&self) -> Stage {
        *self.stage.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Add what this host can do to a reply from the shared release check.
    pub fn describe(&self, method: &str, result: &mut Value) {
        if method == "updateStatus" {
            result["installs"] = json!(self.kit().is_some());
        }
        if method != "checkUpdates" || result["newer"] != true || self.kit().is_none() {
            return;
        }
        let offer = result["version"].as_str().and_then(|v| discover(v).ok());
        if let (Some(offer), Ok(mut slot)) = (offer, self.offered.lock()) {
            result["installable"] = json!(true);
            result["everyDevice"] = json!(offer.every_device);
            *slot = Some(offer);
        }
    }

    pub fn call(self: &Arc<Self>, method: &str, args: &Value) -> Result<Value> {
        if method == "installUpdate" {
            self.start(args, install)?;
        }
        Ok(json!(match self.stage() {
            Stage::Idle => "idle",
            Stage::Working | Stage::Ready => "working",
            Stage::Failed => "failed",
        }))
    }

    /// Answer at once. A proxy can give up on a request long before a slow
    /// connection has the whole kit.
    fn start(
        self: &Arc<Self>,
        args: &Value,
        install: impl FnOnce(&Offer, &Path) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        let kit = self.kit().context("Updates are off on this host.")?;
        let offer = self.offered.lock().ok().and_then(|slot| slot.clone());
        let offer = offer.context("Check for updates first.")?;
        ensure!(args == &json!([offer.version]), "Check for updates again.");
        {
            let mut stage = self.stage.lock().unwrap_or_else(|e| e.into_inner());
            // Another tab may have started it already. Both can wait for it.
            if matches!(*stage, Stage::Working | Stage::Ready) {
                return Ok(());
            }
            *stage = Stage::Working;
        }
        let (updates, kit) = (self.clone(), kit.to_path_buf());
        let started = std::thread::Builder::new().spawn(move || match install(&offer, &kit) {
            Ok(()) => {
                updates.set(Stage::Ready);
                updates.ready.notify_one();
            }
            Err(error) => {
                eprintln!("The update wasn't installed. {error:#}");
                updates.set(Stage::Failed);
            }
        });
        if started.is_err() {
            self.set(Stage::Failed);
        }
        Ok(())
    }

    /// Resolves once a kit is waiting and the launcher can take over.
    pub async fn ready(&self) {
        self.ready.notified().await;
    }

    pub fn is_ready(&self) -> bool {
        self.stage() == Stage::Ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const ROOT: &str = "nutriterm-server-99.8.7-x86_64-unknown-linux-gnu";

    fn mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn make(folder: &Path, version: &str) {
        fs::create_dir(folder).unwrap();
        mode(folder, 0o755);
        for name in PROGRAMS {
            let body = match name {
                "nutriterm-web" => format!("#!/bin/sh\necho nutriterm-web {version}\n"),
                _ => "#!/bin/sh\nexit 0\n".into(),
            };
            fs::write(folder.join(name), body).unwrap();
            mode(&folder.join(name), 0o755);
        }
        fs::create_dir(folder.join("assets")).unwrap();
        fs::write(folder.join("assets/app.js"), version).unwrap();
    }

    fn home() -> (tempfile::TempDir, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        mode(home.path(), 0o755);
        let kit = home.path().canonicalize().unwrap().join("server kit");
        make(&kit, "1.0.0");
        (home, kit)
    }

    fn version(kit: &Path) -> String {
        fs::read_to_string(kit.join("assets/app.js")).unwrap()
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn pack(dest: &Path, change: impl Fn(&str, &mut tar::Header)) {
        let source = tempfile::tempdir().unwrap();
        make(&source.path().join("kit"), "99.8.7");
        let gz = flate2::write::GzEncoder::new(File::create(dest).unwrap(), Default::default());
        let mut tar = tar::Builder::new(gz);
        for name in ["assets/app.js", "nutriterm-sync", "nutriterm-web", "start"] {
            let body = fs::read(source.path().join("kit").join(name)).unwrap();
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(if name.contains('.') { 0o644 } else { 0o755 });
            header.set_path(format!("{ROOT}/{name}")).unwrap();
            change(name, &mut header);
            header.set_cksum();
            tar.append(&header, &body[..]).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn updates_swap_the_kit_and_keep_one_previous_version() {
        let (home, kit) = home();
        for (next, previous) in [("1.1.0", "1.0.0"), ("1.2.0", "1.1.0")] {
            make(&beside(&kit, "next").unwrap(), next);
            activate(&kit).unwrap();
            assert_eq!(version(&kit), next);
            assert_eq!(version(&beside(&kit, "previous").unwrap()), previous);
            assert_eq!(names(home.path()), [".server kit.previous", "server kit"]);
        }
        assert!(activate(&kit).is_err(), "nothing is waiting");
        assert_eq!(version(&kit), "1.2.0");
    }

    #[test]
    fn folders_with_other_files_or_other_writers_are_left_alone() {
        let (home, kit) = home();
        assert!(replaceable(&kit));
        assert!(!replaceable(Path::new("server kit")));
        // A data folder kept inside the kit would move away with it.
        for name in ["NutritermServer", "notes.txt", ".env"] {
            fs::write(kit.join(name), "mine").unwrap();
            assert!(!replaceable(&kit), "{name}");
            fs::remove_file(kit.join(name)).unwrap();
        }
        for folder in [kit.as_path(), home.path()] {
            mode(folder, 0o777);
            assert!(!replaceable(&kit));
            mode(folder, 0o755);
        }
        let link = home.path().join("link");
        std::os::unix::fs::symlink(&kit, &link).unwrap();
        assert!(!replaceable(&link));
        fs::remove_file(kit.join("nutriterm-sync")).unwrap();
        assert!(!replaceable(&kit));
    }

    // Without the one-step swap, the update stops instead.
    #[cfg(target_os = "linux")]
    #[test]
    fn someone_elses_folder_is_never_removed() {
        let (_home, kit) = home();
        let previous = beside(&kit, "previous").unwrap();
        fs::create_dir(&previous).unwrap();
        fs::write(previous.join("diary.txt"), "mine").unwrap();
        make(&beside(&kit, "next").unwrap(), "1.1.0");
        activate(&kit).unwrap();
        assert_eq!(version(&kit), "1.1.0");
        assert_eq!(names(&previous), ["diary.txt"]);
        assert!(discard(&previous).is_err());
    }

    #[test]
    fn prepare_checks_a_kit_before_it_waits() {
        let (home, kit) = home();
        let scratch = tempfile::tempdir().unwrap();
        let package = scratch.path().join("package");
        let offer = |version: &str| -> Offer {
            serde_json::from_value(json!({
                "version": version, "target": TARGET, "artifact": format!("{ROOT}.tar.gz"),
                "size": 1, "sha256": "", "signature": ""
            }))
            .unwrap()
        };
        let attempt = |version: &str| {
            let scratch = tempfile::tempdir_in(home.path()).unwrap();
            prepare(&package, &offer(version), scratch.path(), &kit)
        };
        // A kit left by an interrupted update is replaced.
        make(&beside(&kit, "next").unwrap(), "1.0.5");
        pack(&package, |_, _| {});
        attempt("99.8.7").unwrap();
        assert_eq!(names(home.path()), [".server kit.next", "server kit"]);
        let next = beside(&kit, "next").unwrap();
        assert_eq!(version(&next), "99.8.7");
        assert!(replaceable(&next));
        assert_eq!(version(&kit), "1.0.0", "nothing changes before the restart");
        fs::remove_dir_all(&next).unwrap();

        assert!(
            attempt("99.8.8").is_err(),
            "the program reports its version"
        );
        for (what, change) in [
            (
                "another folder",
                &(|_: &str, h: &mut tar::Header| h.set_path("other/start").unwrap())
                    as &dyn Fn(&str, &mut tar::Header),
            ),
            ("a link", &|_, h| {
                h.set_entry_type(tar::EntryType::Symlink);
                h.set_link_name("/etc/passwd").unwrap();
            }),
            ("a program that can't run", &|name, h| {
                if name == "nutriterm-web" {
                    h.set_mode(0o644);
                }
            }),
            ("a missing program", &|name, h| {
                if name == "nutriterm-sync" {
                    h.set_path(format!("{ROOT}/docs/sync.md")).unwrap();
                }
            }),
            ("a parent folder", &|name, h| {
                if name == "start" {
                    let path = format!("{ROOT}/../start");
                    h.as_old_mut().name[..path.len()].copy_from_slice(path.as_bytes());
                }
            }),
        ] {
            pack(&package, change);
            let error = format!("{:#}", attempt("99.8.7").unwrap_err());
            assert!(!error.contains("Condition failed"), "{what}: {error}");
            assert_eq!(names(home.path()), ["server kit"], "{what}");
        }
    }

    #[test]
    fn install_only_the_offered_release_and_only_once() {
        let (_home, kit) = home();
        let offer: Offer = serde_json::from_value(json!({
            "version": "1.1.0", "target": TARGET, "artifact": "kit",
            "size": 1, "sha256": "", "signature": ""
        }))
        .unwrap();
        let wait = |updates: &Arc<Updates>, stage: Stage| {
            let start = std::time::Instant::now();
            while updates.stage() != stage {
                assert!(start.elapsed().as_secs() < 10);
                std::thread::yield_now();
            }
        };
        let never = |_: &Offer, _: &Path| -> Result<()> { panic!("unexpected install") };

        // An operator who turned updates off gets the plain release check.
        let off = Updates::at(None);
        let mut status = json!({"enabled": false});
        off.describe("updateStatus", &mut status);
        assert_eq!(status["installs"], false);
        *off.offered.lock().unwrap() = Some(offer.clone());
        assert!(off.start(&json!(["1.1.0"]), never).is_err());

        let updates = Updates::at(Some(kit.clone()));
        updates.describe("updateStatus", &mut status);
        assert_eq!(status["installs"], true);
        assert!(updates.start(&json!(["1.1.0"]), never).is_err());
        *updates.offered.lock().unwrap() = Some(offer);
        for other in [json!(["1.2.0"]), json!([]), json!(["1.1.0", "extra"])] {
            assert!(updates.start(&other, never).is_err());
        }
        assert_eq!(updates.call("installStatus", &json!([])).unwrap(), "idle");

        let click = json!(["1.1.0"]);
        updates
            .start(&click, |_, _| anyhow::bail!("offline"))
            .unwrap();
        wait(&updates, Stage::Failed);
        assert_eq!(updates.call("installStatus", &json!([])).unwrap(), "failed");
        assert!(!updates.is_ready());

        let (finish, hold) = std::sync::mpsc::channel::<()>();
        let expected = kit.clone();
        updates
            .start(&click, move |offer, kit| {
                assert_eq!((offer.version.as_str(), kit), ("1.1.0", &*expected));
                Ok(hold.recv()?)
            })
            .unwrap();
        updates.start(&click, never).unwrap();
        assert_eq!(
            updates.call("installStatus", &json!([])).unwrap(),
            "working"
        );
        finish.send(()).unwrap();
        wait(&updates, Stage::Ready);
        assert!(updates.is_ready());
        updates.start(&click, never).unwrap();
    }
}
