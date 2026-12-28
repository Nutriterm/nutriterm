//! Version checks run off the UI thread. Only a manual check or a prior
//! opt-in can start one. Installing and opening the browser are separate actions.
pub(crate) use super::self_install::Method;
use super::self_install::{self, Job};
use super::{App, InputMode};
use crate::open_files::Locked;
use crate::release_check::Release;
use crate::signed_release::Offer;
use crossterm::event::{KeyCode, KeyEvent};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::{self, Seek, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::{self, JoinHandle};

pub(crate) const RELEASES_URL: &str = "https://github.com/Nutriterm/nutriterm/releases/latest";
const DAY: i64 = 24 * 60 * 60;

#[derive(Default, Deserialize, Serialize)]
struct Preferences {
    automatic: bool,
    last_attempt: Option<i64>,
}

pub(crate) enum Status {
    Idle,
    Checking,
    Complete(Release),
    Failed,
    Installing(String),
    Installed(String),
    InstallFailed(String),
}

/// `offer` is present only when this copy can replace itself with the release.
pub(crate) struct Found {
    pub release: Release,
    pub offer: Option<Offer>,
}

pub(crate) struct State {
    // Keep consent out of the diary, its backups and sync transfers.
    dir: Option<PathBuf>,
    pub automatic: bool,
    pub settings_error: bool,
    pub status: Status,
    /// Settled at launch. A replaced program can no longer identify itself.
    pub method: Method,
    offer: Option<Offer>,
    worker: Option<JoinHandle<Option<Found>>>,
    check: fn(bool) -> Option<Found>,
    installing: Option<Job>,
    start_install: fn(&Offer, &Method) -> io::Result<Job>,
    reopen: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            dir: dirs::data_local_dir().map(|dir| dir.join("nutriterm")),
            automatic: false,
            settings_error: false,
            status: Status::Idle,
            method: Method::detect(),
            offer: None,
            worker: None,
            check: self_install::look_up,
            installing: None,
            start_install: self_install::start,
            reopen: false,
        }
    }
}

enum Action {
    Inspect,
    Launch,
    Manual,
    Set(bool),
}

impl State {
    /// Claim a time slot before starting the request. Concurrent launches and
    /// failed requests count towards the same 24-hour limit. Never wait for
    /// a lock or hold one during a request.
    fn record(&mut self, action: Action, now: i64) -> anyhow::Result<bool> {
        let dir = self
            .dir
            .as_ref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let path = dir.join("tui-updates.json");
        let create = matches!(action, Action::Manual | Action::Set(_));
        if create {
            fs::create_dir_all(dir)?;
        }
        let file = match OpenOptions::new()
            .read(true)
            .write(true)
            .create(create)
            .truncate(false)
            .open(path)
        {
            Err(err) if !create && err.kind() == io::ErrorKind::NotFound => {
                self.automatic = false;
                return Ok(false);
            }
            result => result?,
        };
        let mut file = Locked::new(file)?;
        let mut prefs = match file.metadata()?.len() {
            0 => Preferences::default(),
            1..=256 => match serde_json::from_reader(&*file) {
                Ok(prefs) => prefs,
                // A prior interrupted write must never enable checks. Only an
                // explicit request to disable them can repair this file.
                Err(_) if matches!(action, Action::Set(false)) => Preferences::default(),
                Err(err) => return Err(err.into()),
            },
            _ => anyhow::bail!("Invalid update preferences"),
        };
        self.automatic = prefs.automatic;
        match action {
            Action::Inspect => return Ok(false),
            Action::Set(enabled) => prefs.automatic = enabled,
            Action::Launch | Action::Manual => {
                if matches!(action, Action::Launch)
                    && (!prefs.automatic
                        || prefs
                            .last_attempt
                            .is_some_and(|t| now.saturating_sub(t) < DAY))
                {
                    return Ok(false);
                }
                prefs.last_attempt = Some(now);
            }
        }
        let data = serde_json::to_vec(&prefs)?;
        file.rewind()?;
        file.write_all(&data)?;
        file.set_len(data.len() as u64)?;
        self.automatic = prefs.automatic;
        Ok(true)
    }

    #[cfg(test)]
    pub fn offer_for_test(&mut self, version: &str) -> &mut Offer {
        self.offer.insert(Offer::unsigned_for_test(version))
    }

    pub(super) fn on_launch(&mut self, now: i64) {
        match self.record(Action::Launch, now) {
            Ok(true) => self.start(),
            Ok(false) => {}
            Err(_) => self.settings_error = true,
        }
    }

    /// Sync pauses after this release until every device has it.
    pub fn every_device(&self) -> bool {
        self.offer.as_ref().is_some_and(|offer| offer.every_device)
    }

    pub fn installable(&self) -> bool {
        self.offer.is_some()
            && matches!(self.status, Status::Complete(_) | Status::InstallFailed(_))
    }

    fn busy(&self) -> bool {
        // After an install the program on disk is newer than this one.
        self.worker.is_some() || matches!(self.status, Status::Installing(_) | Status::Installed(_))
    }

    fn install(&mut self) {
        let Some(offer) = self.offer.as_ref().filter(|_| self.installable()) else {
            return;
        };
        let version = offer.version.clone();
        self.installing = (self.start_install)(offer, &self.method).ok();
        self.status = if self.installing.is_some() {
            Status::Installing(version)
        } else {
            Status::InstallFailed(version)
        };
    }

    fn start(&mut self) {
        self.offer = None;
        let (check, direct) = (self.check, self.method.is_direct());
        self.worker = thread::Builder::new().spawn(move || check(direct)).ok();
        self.status = if self.worker.is_some() {
            Status::Checking
        } else {
            Status::Failed
        };
    }
}

/// Opens a web address outside the app. Tests swap in a recorder.
pub(crate) type Opener = fn(&str) -> io::Result<()>;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    #[default]
    Waiting,
    Sent,
    Unavailable,
}

impl App {
    pub(super) fn poll_updates(&mut self) {
        if self
            .updates
            .worker
            .as_ref()
            .is_some_and(JoinHandle::is_finished)
        {
            self.finish_check();
        }
        if self
            .updates
            .installing
            .as_ref()
            .is_some_and(Job::is_finished)
        {
            self.finish_install();
        }
    }

    fn finish_install(&mut self) {
        let Some(job) = self.updates.installing.take() else {
            return;
        };
        let Status::Installing(version) = &self.updates.status else {
            return;
        };
        let version = version.clone();
        let installed = job.finish();
        if self.status_msg.is_none() && self.input_mode != InputMode::Updates {
            self.set_status(&if installed {
                format!("Update installed │ Nutriterm {version} · Reopen to use it.")
            } else {
                format!("Update failed │ Could not install Nutriterm {version}.")
            });
        }
        self.updates.status = if installed {
            Status::Installed(version)
        } else {
            Status::InstallFailed(version)
        };
    }

    /// Call once the terminal is restored. An unfinished download is dropped,
    /// a replacement already under way completes. Returns the program to open
    /// again if the user asked for that.
    pub fn finish_updates(&mut self) -> Option<PathBuf> {
        if let Some(job) = self.updates.installing.take() {
            job.stop();
        }
        self.updates
            .reopen
            .then(|| self.updates.method.path())
            .flatten()
    }

    fn finish_check(&mut self) {
        let Some(worker) = self.updates.worker.take() else {
            return;
        };
        let Some(Found { release, offer }) = worker.join().ok().flatten() else {
            self.updates.status = Status::Failed;
            return;
        };
        self.updates.offer = offer;
        if release.newer && self.status_msg.is_none() && self.input_mode != InputMode::Updates {
            self.set_status(&format!("Update available │ Nutriterm {}", release.version));
        }
        self.updates.status = Status::Complete(release);
    }

    pub(super) fn open_updates(&mut self) {
        self.update_outcome = Outcome::Waiting;
        self.updates.settings_error = self.updates.record(Action::Inspect, 0).is_err();
        self.input_mode = InputMode::Updates;
    }

    pub(super) fn handle_updates_key(&mut self, key: KeyEvent) {
        let now = chrono::Utc::now().timestamp();
        match key.code {
            KeyCode::Enter if matches!(self.updates.status, Status::Installed(_)) => {
                self.updates.reopen = true;
                self.should_quit = true;
            }
            KeyCode::Char('i') => self.updates.install(),
            KeyCode::Enter if !self.updates.busy() => {
                // A read-only profile must still allow explicit checks.
                self.updates.settings_error = self.updates.record(Action::Manual, now).is_err();
                self.updates.start();
            }
            KeyCode::Char('a') => {
                // When a previous read failed, offer to turn checks off first.
                let enable = !self.updates.automatic && !self.updates.settings_error;
                self.updates.settings_error =
                    self.updates.record(Action::Set(enable), now).is_err();
            }
            // Stay on this screen either way. Some launchers report success
            // without a browser, and the address is still here to copy.
            KeyCode::Char('b') => {
                self.update_outcome = match (self.open_url)(RELEASES_URL) {
                    Ok(()) => Outcome::Sent,
                    Err(_) => Outcome::Unavailable,
                };
            }
            KeyCode::Esc | KeyCode::Char('q') => self.input_mode = InputMode::Options,
            _ => {}
        }
    }
}

#[cfg(target_os = "macos")]
fn launcher() -> io::Result<Command> {
    // `open` over SSH would start a browser on a screen nobody is watching.
    if std::env::var_os("SSH_CONNECTION").is_some() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok(Command::new("/usr/bin/open"))
}

#[cfg(windows)]
fn launcher() -> io::Result<Command> {
    let mut command = Command::new("rundll32.exe");
    command.arg("url.dll,FileProtocolHandler");
    Ok(command)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn launcher() -> io::Result<Command> {
    // Without a display xdg-open can start a text browser on top of the diary.
    let set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    if !set("DISPLAY") && !set("WAYLAND_DISPLAY") {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok(Command::new("xdg-open"))
}

pub(super) fn open_in_browser(url: &str) -> io::Result<()> {
    let mut command = launcher()?;
    command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // A browser started from here should outlive this terminal.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn()?;
    // The launcher may live as long as the browser. Collect it off the UI thread.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db::Database;
    use crossterm::event::KeyCode::*;
    use std::cell::RefCell;

    thread_local! {
        static OPENED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn record(url: &str) -> io::Result<()> {
        OPENED.with_borrow_mut(|all| all.push(url.into()));
        Ok(())
    }

    fn opened() -> Vec<String> {
        OPENED.with_borrow(|all| all.clone())
    }

    fn app(open_url: Opener) -> App {
        let db = Database::open_in_memory().unwrap();
        db.set_setting(crate::legal::ACK_SETTING_KEY, "2026-01-01T00:00:00")
            .unwrap();
        let mut app = App::new(Config::default(), db);
        app.open_url = open_url;
        app.updates.dir = None;
        app.updates.check = |_| found("1.1.0", true);
        app
    }

    fn found(version: &str, newer: bool) -> Option<Found> {
        Some(Found {
            release: Release {
                version: version.into(),
                newer,
            },
            offer: None,
        })
    }

    fn keys(app: &mut App, codes: &[KeyCode]) {
        for code in codes {
            app.handle_key(KeyEvent::from(*code));
            app.tick();
        }
    }

    #[test]
    fn only_b_on_the_update_screen_opens_the_browser() {
        let mut app = app(record);
        for _ in 0..50 {
            app.tick();
        }
        keys(&mut app, &[Char('u'), Char('o'), Up, Down, Char('u')]);
        assert_eq!(app.input_mode, InputMode::Updates);
        keys(&mut app, &[Char('u'), Char(' '), Tab, Esc]);
        assert_eq!(app.input_mode, InputMode::Options);
        assert!(opened().is_empty(), "looking at the screen opens nothing");

        keys(&mut app, &[Char('u'), Char('b')]);
        assert_eq!(opened(), [RELEASES_URL]);
        assert_eq!(app.input_mode, InputMode::Updates);
        assert_eq!(app.update_outcome, Outcome::Sent);
        // Coming back starts over rather than claiming it is still open.
        keys(&mut app, &[Esc, Char('u')]);
        assert_eq!(app.update_outcome, Outcome::Waiting);
        assert_eq!(opened().len(), 1);
    }

    #[test]
    fn the_options_row_leads_to_the_same_screen() {
        let mut app = app(record);
        keys(&mut app, &[Char('o'), Up, Up, Up]);
        assert_eq!(app.options_cursor, App::OPT_UPDATES);
        keys(&mut app, &[Enter]);
        assert_eq!(app.input_mode, InputMode::Updates);
        assert!(opened().is_empty());
    }

    #[test]
    fn a_missing_browser_leaves_the_address_on_screen() {
        let mut app = app(|_| Err(io::ErrorKind::NotFound.into()));
        keys(&mut app, &[Char('o'), Char('u'), Char('b')]);
        assert_eq!(app.input_mode, InputMode::Updates);
        assert_eq!(app.update_outcome, Outcome::Unavailable);
    }

    #[test]
    fn manual_checks_are_explicit_and_allow_navigation_during_lookup() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(record);
        app.updates.dir = Some(dir.path().into());
        app.updates.on_launch(2 * DAY);
        keys(&mut app, &[Char('o'), Char('u')]);
        assert!(matches!(app.updates.status, Status::Idle));
        assert!(dir.path().read_dir().unwrap().next().is_none());

        keys(&mut app, &[Enter]);
        let id = app.updates.worker.as_ref().unwrap().thread().id();
        keys(&mut app, &[Enter, Esc, Esc]);
        assert_eq!(app.input_mode, InputMode::Normal);
        assert_eq!(id, app.updates.worker.as_ref().unwrap().thread().id());
        app.finish_check();
        assert_eq!(
            app.status_msg.as_deref(),
            Some("Update available │ Nutriterm 1.1.0")
        );
        keys(&mut app, &[Char('o'), Char('u')]);
        assert!(matches!(app.updates.status, Status::Complete(_)));
        assert!(!app.updates.automatic);
        assert!(opened().is_empty());
    }

    fn installing(result: bool, app: &mut App) {
        app.updates.check = |_| {
            found("1.1.0", true).map(|found| Found {
                offer: Some(Offer::unsigned_for_test("1.1.0")),
                ..found
            })
        };
        app.updates.start_install = if result {
            |_, _| Ok(Job::for_test(true))
        } else {
            |_, _| Ok(Job::for_test(false))
        };
        keys(app, &[Char('o'), Char('u'), Enter]);
        app.finish_check();
    }

    #[test]
    fn only_i_installs_and_only_a_release_this_copy_can_use() {
        let mut app = app(record);
        app.updates.start_install = |_, _| panic!("unexpected install");
        keys(&mut app, &[Char('o'), Char('u'), Char('i'), Enter]);
        app.finish_check();
        assert!(!app.updates.installable(), "no signed download");
        keys(&mut app, &[Char('i'), Char('b'), Char(' ')]);
        assert!(matches!(app.updates.status, Status::Complete(_)));
        assert!(!app.should_quit);

        let mut app = super::tests::app(record);
        installing(true, &mut app);
        assert!(app.updates.installable());
        assert!(app.updates.installing.is_none(), "checking never installs");
        keys(&mut app, &[Char('i')]);
        assert!(matches!(&app.updates.status, Status::Installing(v) if v == "1.1.0"));
        // Neither a second install nor a new check may start meanwhile.
        app.updates.start_install = |_, _| panic!("already installing");
        keys(&mut app, &[Char('i'), Enter]);
        assert!(app.updates.worker.is_none());
        assert!(!app.should_quit);
        app.finish_install();
        assert!(matches!(app.updates.status, Status::Installed(_)));
        assert!(app.status_msg.is_none(), "the screen already says so");
        keys(&mut app, &[Char('i')]);
        assert!(!app.should_quit);
        keys(&mut app, &[Enter]);
        assert!(app.should_quit && app.updates.reopen);
    }

    #[test]
    fn an_install_finishing_elsewhere_is_reported_and_quitting_does_not_reopen() {
        for (result, text) in [
            (
                true,
                "Update installed │ Nutriterm 1.1.0 · Reopen to use it.",
            ),
            (false, "Update failed │ Could not install Nutriterm 1.1.0."),
        ] {
            let mut app = app(record);
            installing(result, &mut app);
            keys(&mut app, &[Char('i'), Esc, Esc]);
            assert_eq!(app.input_mode, InputMode::Normal);
            app.finish_install();
            let message = app.status_msg.clone().unwrap();
            assert!(message.contains(text), "{message}");
            assert_eq!(app.updates.installable(), !result, "a failure can retry");
            keys(&mut app, &[Char('q')]);
            assert!(app.should_quit);
            assert!(app.finish_updates().is_none());
        }
    }

    #[test]
    fn scheduling_is_opt_in_persisted_and_counts_failed_attempts() {
        let dir = tempfile::tempdir().unwrap();
        let make_app = || {
            let mut app = app(record);
            app.updates.dir = Some(dir.path().into());
            app.updates.check = |_| None;
            app
        };
        let mut first = make_app();
        keys(&mut first, &[Char('o'), Char('u'), Char('a')]);
        assert!(first.updates.automatic);
        assert!(first.updates.worker.is_none(), "takes effect on launch");

        let mut second = make_app();
        second.updates.on_launch(DAY);
        assert!(second.updates.automatic);
        assert!(matches!(second.updates.status, Status::Checking));
        let mut third = make_app();
        third.updates.on_launch(DAY);
        assert!(third.updates.worker.is_none());
        second.finish_check();
        assert!(matches!(second.updates.status, Status::Failed));
        assert!(second.status_msg.is_none());
        third.updates.on_launch(2 * DAY - 1);
        assert!(third.updates.worker.is_none());
        third.updates.on_launch(2 * DAY);
        assert!(third.updates.worker.is_some());
        third.finish_check();
        keys(&mut third, &[Char('o'), Char('u'), Char('a')]);
        assert!(!third.updates.automatic);
        let mut fourth = make_app();
        fourth.updates.on_launch(4 * DAY);
        assert!(!fourth.updates.automatic);
        assert!(fourth.updates.worker.is_none());
    }

    #[test]
    fn no_notice_for_current_or_when_a_diary_message_is_visible() {
        let mut app = app(record);
        app.updates.start();
        app.set_status("Saved entry");
        app.finish_check();
        assert_eq!(app.status_msg.as_deref(), Some("Saved entry"));
        app.status_msg = None;
        app.updates.check = |_| found("0.6.1", false);
        app.updates.start();
        app.finish_check();
        assert!(app.status_msg.is_none());
        assert!(matches!(app.updates.status, Status::Complete(_)));
    }

    #[test]
    fn unreadable_settings_prevent_automatic_checks_but_manual_checks_still_work() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("tui-updates.json"), b"{\"automatic\":true,").unwrap();
        let mut app = app(record);
        app.updates.dir = Some(dir.path().into());
        app.updates.on_launch(2 * DAY);
        assert!(app.updates.settings_error);
        assert!(app.updates.worker.is_none());
        keys(&mut app, &[Char('o'), Char('u'), Enter]);
        app.finish_check();
        assert!(matches!(app.updates.status, Status::Complete(_)));
        assert!(opened().is_empty());
        keys(&mut app, &[Char('a')]);
        assert!(!app.updates.automatic);
        assert!(!app.updates.settings_error);
        app.updates.on_launch(3 * DAY);
        assert!(app.updates.worker.is_none());
    }
}
