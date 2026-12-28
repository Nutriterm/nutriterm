//! Direct terminal downloads can replace themselves after a key press. Source,
//! package-manager and shared copies carry no key or fail the path checks, and
//! show how to update them instead.
use super::updates::Found;
use crate::release_check;
use crate::signed_release::Offer;
#[cfg(unix)]
use crate::{signed_release::Product, user_install::UserInstall};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
use std::sync::Arc;
use std::thread::JoinHandle;

// Release builds set both. The channel has its own name because the desktop
// app compiles this library with its own channel and the same key.
const CHANNEL: Option<&str> = option_env!("NUTRITERM_TERMINAL_UPDATE_CHANNEL");
const PUBLIC_KEY: Option<&str> = option_env!("NUTRITERM_UPDATE_PUBLIC_KEY");

const TARGET: &str = if cfg!(all(
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu"
)) {
    "linux-x64"
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    "macos-arm64"
} else {
    ""
};

const fn same(a: &[u8], b: &[u8]) -> bool {
    let mut i = 0;
    while i < a.len() && i < b.len() && a[i] == b[i] {
        i += 1;
    }
    i == a.len() && i == b.len()
}

const fn valid(channel: Option<&str>, key: Option<&str>) -> bool {
    let (Some(channel), Some(key)) = (channel, key) else {
        // The key alone belongs to a desktop build of this library.
        return channel.is_none();
    };
    let (key, mut i, mut set) = (key.as_bytes(), 0, false);
    while i < key.len() {
        if !matches!(key[i], b'0'..=b'9' | b'a'..=b'f') {
            return false;
        }
        set |= key[i] != b'0';
        i += 1;
    }
    key.len() == 64 && set && !TARGET.is_empty() && same(channel.as_bytes(), TARGET.as_bytes())
}

const _: () = assert!(
    valid(CHANNEL, PUBLIC_KEY),
    "Expected this target's terminal update channel and an Ed25519 public key in lowercase hex"
);

/// How this copy gets a new version.
#[derive(Clone, Debug)]
pub(crate) enum Method {
    #[cfg(unix)]
    Direct(UserInstall),
    /// The command or tool that installed it.
    Managed(&'static str),
    Release,
}

impl Method {
    pub fn detect() -> Self {
        #[cfg(unix)]
        if CHANNEL.is_some() {
            if let Some(install) = UserInstall::current("nutriterm") {
                return Self::Direct(install);
            }
        }
        let path = std::env::current_exe().and_then(|path| path.canonicalize());
        path.map_or(Self::Release, |path| Self::managed(&path))
    }

    fn managed(path: &std::path::Path) -> Self {
        let within = |name: &str| path.components().any(|part| part.as_os_str() == name);
        if within("Cellar") {
            Self::Managed("brew upgrade nutriterm")
        } else if within(".cargo") {
            Self::Managed("cargo install nutriterm --locked")
        } else if path.starts_with("/usr/bin") || path.starts_with("/nix") {
            Self::Managed("your package manager")
        } else {
            Self::Release
        }
    }

    pub fn is_direct(&self) -> bool {
        self.path().is_some()
    }

    pub fn path(&self) -> Option<PathBuf> {
        match self {
            #[cfg(unix)]
            Self::Direct(install) => Some(install.path().into()),
            _ => None,
        }
    }
}

/// A release without a signed description still shows as available, with the
/// link to its page as the way to get it.
pub(super) fn look_up(direct: bool) -> Option<Found> {
    let release = release_check::check().ok()?;
    #[cfg(unix)]
    let offer = PUBLIC_KEY
        .filter(|_| direct && release.newer)
        .and_then(|key| Offer::discover(Product::Terminal, &release.version, TARGET, key).ok());
    #[cfg(not(unix))]
    let offer = None.filter(|_: &Offer| direct);
    Some(Found { release, offer })
}

const DOWNLOADING: u8 = 0;
const REPLACING: u8 = 1;
const STOPPED: u8 = 2;

pub(crate) struct Job {
    thread: JoinHandle<bool>,
    stage: Arc<AtomicU8>,
    folder: Option<PathBuf>,
}

impl Job {
    #[cfg(test)]
    pub fn for_test(result: bool) -> Self {
        Self {
            thread: std::thread::spawn(move || result),
            stage: Arc::default(),
            folder: None,
        }
    }

    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    pub fn finish(self) -> bool {
        self.thread.join().unwrap_or(false)
    }

    /// Leaving must not wait for a slow download, nor interrupt the rename.
    pub fn stop(self) {
        let waiting = self
            .stage
            .compare_exchange(DOWNLOADING, STOPPED, SeqCst, SeqCst);
        if waiting.is_ok() && !self.thread.is_finished() {
            if let Some(folder) = &self.folder {
                let _ = std::fs::remove_dir_all(folder);
            }
        } else {
            let _ = self.thread.join();
        }
    }
}

#[cfg(not(unix))]
pub(super) fn start(_: &Offer, _: &Method) -> io::Result<Job> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(unix)]
pub(super) use direct::start;

#[cfg(unix)]
mod direct {
    use super::*;
    use crate::open_files::run_new;
    use anyhow::{ensure, Context, Result};
    use std::fs::File;
    use std::path::Path;
    use std::process::{Command, Stdio};

    pub(in crate::app) fn start(offer: &Offer, method: &Method) -> io::Result<Job> {
        let Method::Direct(install) = method else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        let (offer, install) = (offer.clone(), install.clone());
        let folder = tempfile::Builder::new()
            .prefix("nutriterm-update-")
            .tempdir()?;
        let path = folder.path().to_path_buf();
        let stage = Arc::new(AtomicU8::new(DOWNLOADING));
        let progress = stage.clone();
        let thread = std::thread::Builder::new()
            .spawn(move || run(&offer, &install, folder.path(), &progress).is_ok())?;
        Ok(Job {
            thread,
            stage,
            folder: Some(path),
        })
    }

    fn run(offer: &Offer, install: &UserInstall, folder: &Path, stage: &AtomicU8) -> Result<()> {
        // A withdrawn or superseded release must not install from an old notice.
        let latest = release_check::check()?;
        ensure!(latest.newer && latest.version == offer.version);
        let key = PUBLIC_KEY.context("No update key")?;
        ensure!(Offer::discover(Product::Terminal, &offer.version, TARGET, key)? == *offer);
        let archive = folder.join(&offer.artifact);
        offer.download(&archive)?;
        apply(offer, &archive, install, folder, stage)
    }

    fn apply(
        offer: &Offer,
        archive: &Path,
        install: &UserInstall,
        folder: &Path,
        stage: &AtomicU8,
    ) -> Result<()> {
        let program = folder.join("nutriterm");
        unpack(archive, &offer.artifact, &program)?;
        let ready = stage.compare_exchange(DOWNLOADING, REPLACING, SeqCst, SeqCst);
        ensure!(ready.is_ok(), "Stopped");
        install.replace(&program, |next| starts(next, &offer.version))
    }

    /// Take the program from its expected place and ignore everything else.
    fn unpack(archive: &Path, name: &str, destination: &Path) -> Result<()> {
        let root = name.strip_suffix(".tar.gz").context("Unexpected archive")?;
        let expected = Path::new(root).join("nutriterm");
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(File::open(archive)?));
        for entry in archive.entries()? {
            let mut entry = entry?;
            if entry.path()? == expected {
                ensure!(entry.header().entry_type().is_file());
                let mut program = File::create_new(destination)?;
                ensure!(io::copy(&mut entry, &mut program)? > 0);
                return Ok(());
            }
        }
        anyhow::bail!("No program in the archive")
    }

    /// A release can need a newer system library than this machine has.
    fn starts(program: &Path, version: &str) -> Result<()> {
        let output = run_new(Command::new(program).arg("--version").stdin(Stdio::null()))?;
        let expected = format!("nutriterm {version}");
        ensure!(output.status.success() && output.stdout.trim_ascii() == expected.as_bytes());
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::fs;

        const NAME: &str = "nutriterm-99.8.7-x86_64-unknown-linux-gnu.tar.gz";

        fn archive(dir: &Path, entries: &[(&str, &[u8])]) -> PathBuf {
            let path = dir.join(NAME);
            let gzip = flate2::write::GzEncoder::new(
                File::create(&path).unwrap(),
                flate2::Compression::fast(),
            );
            let mut tar = tar::Builder::new(gzip);
            for (name, data) in entries {
                // Release archives carry extended headers for fractional times.
                tar.append_pax_extensions([("mtime", b"1766448000.25".as_slice())])
                    .unwrap();
                let mut header = tar::Header::new_ustar();
                header.set_size(data.len() as u64);
                header.set_mode(0o755);
                tar.append_data(&mut header, name, *data).unwrap();
            }
            tar.into_inner().unwrap().finish().unwrap();
            path
        }

        #[test]
        fn takes_only_the_program_from_the_expected_folder() {
            let dir = tempfile::tempdir().unwrap();
            let root = NAME.strip_suffix(".tar.gz").unwrap();
            let program = format!("{root}/nutriterm");
            let readme = format!("{root}/README.md");
            let docs = format!("{root}/docs/nutriterm");
            let path = archive(
                dir.path(),
                &[(&readme, b"guide"), (&docs, b"no"), (&program, b"new")],
            );
            let out = dir.path().join("out");
            unpack(&path, NAME, &out).unwrap();
            assert_eq!(fs::read(&out).unwrap(), b"new");
            assert!(unpack(&path, NAME, &out).is_err(), "never overwrites");

            let path = archive(dir.path(), &[("other/nutriterm", b"no"), (&docs, b"no")]);
            let missing = dir.path().join("missing");
            assert!(unpack(&path, NAME, &missing).is_err());
            assert!(!missing.exists());
        }

        #[test]
        fn a_new_version_must_start_and_report_itself() {
            let dir = tempfile::tempdir().unwrap();
            let script = |name: &str, body: &str| {
                use std::os::unix::fs::PermissionsExt;
                let path = dir.path().join(name);
                fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
                path
            };
            let good = script("good", "echo nutriterm 99.8.7");
            assert!(starts(&good, "99.8.7").is_ok());
            assert!(starts(&good, "99.8.6").is_err());
            assert!(starts(&script("fails", "echo nutriterm 99.8.7; exit 1"), "99.8.7").is_err());
        }

        #[test]
        fn leaving_during_a_download_abandons_it_but_never_a_replacement() {
            for (at, abandoned) in [(DOWNLOADING, true), (REPLACING, false)] {
                let folder = tempfile::tempdir().unwrap().keep();
                let stage = Arc::new(AtomicU8::new(at));
                let done = Arc::new(AtomicU8::new(0));
                let (seen, finished) = (stage.clone(), done.clone());
                let (release, held) = std::sync::mpsc::channel::<()>();
                let thread = std::thread::spawn(move || {
                    if at == REPLACING {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    } else {
                        let _ = held.recv();
                    }
                    let ready = seen.compare_exchange(DOWNLOADING, REPLACING, SeqCst, SeqCst);
                    finished.store(if ready.is_ok() { 2 } else { 1 }, SeqCst);
                    true
                });
                Job {
                    thread,
                    stage: stage.clone(),
                    folder: Some(folder.clone()),
                }
                .stop();
                assert_eq!(!folder.exists(), abandoned);
                assert_eq!(done.load(SeqCst), u8::from(!abandoned));
                assert_eq!(
                    stage.load(SeqCst),
                    if abandoned { STOPPED } else { REPLACING }
                );
                drop(release);
                let _ = fs::remove_dir_all(folder);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_release_pin_needs_the_matching_target_and_a_real_key() {
        let key = "0123456789abcdef".repeat(4);
        assert!(valid(None, None) && valid(None, Some(&key)));
        assert_eq!(valid(Some(TARGET), Some(&key)), !TARGET.is_empty());
        for (channel, key) in [
            ("linux-x64-portable", key.as_str()),
            ("", &key),
            (TARGET, &key[1..]),
            (TARGET, &"0".repeat(64)),
            (TARGET, &key.to_uppercase()),
        ] {
            assert!(!valid(Some(channel), Some(key)));
        }
        assert!(!valid(Some(TARGET), None));
    }

    #[test]
    fn managed_copies_name_the_tool_that_updates_them() {
        for (path, expected) in [
            (
                "/opt/homebrew/Cellar/nutriterm/1.0.0/bin/nutriterm",
                Some("brew upgrade nutriterm"),
            ),
            (
                "/home/me/.cargo/bin/nutriterm",
                Some("cargo install nutriterm --locked"),
            ),
            ("/usr/bin/nutriterm", Some("your package manager")),
            ("/nix/store/abc/bin/nutriterm", Some("your package manager")),
            ("/home/me/.local/bin/nutriterm", None),
            ("/usr/local/bin/nutriterm", None),
        ] {
            let method = Method::managed(Path::new(path));
            assert!(!method.is_direct());
            let command = match method {
                Method::Managed(command) => Some(command),
                _ => None,
            };
            assert_eq!(command, expected, "{path}");
        }
    }

    #[test]
    fn source_builds_never_offer_an_install() {
        if CHANNEL.is_none() {
            assert!(!Method::detect().is_direct());
        }
    }
}
