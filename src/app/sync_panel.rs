//! Interactive settings and background work for the terminal only. The device
//! pairing itself belongs to the diary and is shared with the desktop client.
use super::{App, InputMode};
use crate::{connection, db::Database, sync, ui::popup::Scroll};
use anyhow::{anyhow, ensure, Context, Result};
use chrono::Local;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};
use uuid::Uuid;

const IDLE: Duration = Duration::from_secs(5);
const REFRESH: Duration = Duration::from_secs(120);
const RETRY: Duration = Duration::from_secs(300);

#[derive(Default)]
pub(crate) enum Screen {
    #[default]
    Status,
    Address,
    File,
    Review(sync::Report),
    Portable(sync::PortableCopies),
    Disconnect,
}

enum Job {
    Preview,
    Now,
    Resolve(String, sync::Choices),
    Apply(String, Option<sync::Choices>),
    Automatic,
}

#[derive(Clone, Copy)]
pub(crate) struct Counts {
    pub sent: usize,
    pub received: usize,
    pub local: usize,
    pub remote: usize,
    pub auto_merged: usize,
}

impl From<&sync::Report> for Counts {
    fn from(report: &sync::Report) -> Self {
        Self {
            sent: report.uploaded,
            received: report.downloaded,
            local: report.removed_local,
            remote: report.removed_remote,
            auto_merged: report.auto_merged,
        }
    }
}

struct Running {
    pairing: Uuid,
    result: Receiver<Result<sync::Report>>,
    automatic: bool,
    preview: bool,
    review: Option<sync::Report>,
}

#[derive(Default)]
pub(crate) struct Panel {
    pub first_hosted: bool,
    pub existing_setup: bool,
    pub screen: Screen,
    pub server: Option<String>,
    pub address: String,
    pub file: String,
    pub message: String,
    pub conflict: usize,
    pub scroll: Scroll,
    pub confirm: Option<Counts>,
    pub choices: BTreeMap<String, sync::Resolution>,
    pub last_success: Option<String>,
    pub automatic: bool,
    pub paused: bool,
    /// Paused over conflicts, not only removals.
    pub conflicts: bool,
    pub changed: bool,
    /// Foods from optional catalogs in this diary. Phones can't sync them.
    pub optional: usize,
    pairing: Option<Uuid>,
    running: Option<Running>,
    next: Option<Instant>,
    retry_after: Option<Instant>,
    retry_delay: Duration,
    previous_changes: u64,
}

fn marker(dir: &Path, id: Uuid) -> PathBuf {
    // A new pairing cannot inherit an old pairing's consent. This empty
    // marker is outside SQLite and never included in a diary backup.
    dir.join(format!(".tui-auto-{id}"))
}

impl Panel {
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    /// Whether a click beside the screen leaves it. Typed text and choices
    /// between two copies are only left on purpose.
    pub(super) fn closes_beside(&self) -> bool {
        !self.typing() && !matches!(self.screen, Screen::Review(_))
    }

    pub(super) fn typing(&self) -> bool {
        matches!(self.screen, Screen::Address | Screen::File)
    }

    pub(super) fn catalog_notice(&self, db: &Database, food_id: i64) -> Option<String> {
        self.pairing?;
        let source = db.get_food_source_code(food_id)?;
        let name = match source.as_str() {
            "branded" => "USDA Branded",
            "dsld" => "NIH DSLD",
            "off" => "Open Food Facts",
            _ => return None,
        };
        let setting = format!("tui_catalog_notice/{source}");
        if db.get_setting_bool(&setting, false) {
            return None;
        }
        // A failure to remember the notice can only show it again. It
        // must never turn a successful diary write into a failed one.
        let _ = db.set_setting_bool(&setting, true);
        Some(format!(
            "Sync pending │ Saved. Each device needs {name} or a custom copy."
        ))
    }

    fn count_optional(&mut self, db: &Database) {
        self.optional = sync::optional_foods(db).map_or(0, |foods| foods.len());
    }

    pub(crate) fn indicator(&self) -> Option<&'static str> {
        if self.busy() {
            Some("Syncing")
        } else if self.paused {
            Some("Sync paused")
        } else if self.automatic && self.retry_after.is_some() {
            Some("Sync delayed")
        } else if self.pairing.is_some() && self.changed {
            Some("Sync pending")
        } else {
            None
        }
    }

    fn load(&mut self, dir: &Path) {
        let result = connection::pairing_info(dir).and_then(|(server, id)| {
            let pairing = id.map(|v| Uuid::parse_str(&v)).transpose()?;
            Ok((pairing, server))
        });
        let problem = result.as_ref().err().map(ToString::to_string);
        let (pairing, server) = result.unwrap_or_default();
        if self.pairing != pairing {
            self.choices.clear();
            self.confirm = None;
            self.screen = Screen::Status;
            self.last_success = None;
            self.message.clear();
            self.changed = false;
            self.paused = false;
            self.next = None;
            self.retry_after = None;
            self.retry_delay = Duration::ZERO;
        }
        if let Some(problem) = problem {
            self.message = problem;
        }
        self.pairing = pairing;
        self.server = server;
        self.automatic = pairing.is_some_and(|id| marker(dir, id).is_file());
        if self.automatic && self.next.is_none() {
            self.next = Some(Instant::now() + IDLE);
        }
    }

    fn toggle(&mut self, dir: &Path) -> Result<()> {
        let id = self.pairing.context("Pair a server first.")?;
        let file = marker(dir, id);
        if self.automatic {
            fs::remove_file(file).context("Could not save this preference.")?;
            self.next = None;
        } else {
            ensure!(
                self.last_success.is_some(),
                "Manual sync required. Sync once before turning on automatic sync."
            );
            fs::File::create_new(file).context("Could not save this preference.")?;
            self.next = Some(Instant::now() + IDLE);
        }
        self.automatic = !self.automatic;
        self.retry_after = None;
        self.retry_delay = Duration::ZERO;
        self.message.clear();
        Ok(())
    }

    fn due(&mut self, changes: u64, now: Instant) -> bool {
        if changes != self.previous_changes {
            self.previous_changes = changes;
            self.changed = true;
            self.next = Some(now + IDLE);
        }
        self.automatic
            && !self.paused
            && self.next.is_some_and(|next| now >= next)
            && self.retry_after.is_none_or(|next| now >= next)
    }
}

fn exchange(dir: &Path, job: Job, id: Uuid) -> Result<sync::Report> {
    let db = Database::open(Some(&dir.to_path_buf()))?;
    match job {
        Job::Automatic => {
            ensure!(marker(dir, id).is_file(), "Automatic sync was turned off.");
            connection::exchange_paired(&db, dir, &id.to_string())
        }
        Job::Now => connection::exchange_paired(&db, dir, &id.to_string()),
        Job::Resolve(preview, choices) => {
            connection::preview_choices(&db, dir, Some(choices), &preview)
        }
        Job::Apply(preview, prefer) => {
            connection::exchange_choices(&db, dir, true, prefer, Some(&preview))
        }
        Job::Preview => connection::preview_paired(&db, dir, &id.to_string()),
    }
}

impl App {
    /// Edits commit locally before returning to the diary. Never wait on the
    /// network at exit. Loading a consented pairing schedules a fresh exchange,
    /// including recovery of an upload whose acknowledgement was interrupted.
    pub fn sync_exit_notice(&self) -> Option<&'static str> {
        let panel = &self.sync_panel;
        if panel.pairing.is_none()
            || (panel.indicator().is_none()
                && self.db.conn().total_changes() == panel.previous_changes)
        {
            return None;
        }
        Some(if panel.automatic {
            "✓  Saved locally  ·  Sync pending\n   Sync resumes when you next open Nutriterm."
        } else {
            "✓  Saved locally  ·  Sync pending\n   Press F8 in Diary next time to finish syncing."
        })
    }

    fn sync_dir(&self) -> PathBuf {
        Database::resolve_data_dir(self.config.data_dir.as_ref())
    }

    pub(super) fn init_sync(&mut self) {
        let dir = self.sync_dir();
        self.sync_panel.load(&dir);
        // A CLI pairing may predate the first interactive launch.
        self.sync_panel.existing_setup =
            self.sync_panel.server.is_some() || dir.join("sync.json").exists();
        if self.input_mode == InputMode::FirstRunStorage && self.sync_panel.existing_setup {
            self.input_mode = InputMode::FirstRunDisclaimer;
        }
        self.sync_panel.previous_changes = self.db.conn().total_changes();
    }

    pub(super) fn open_sync(&mut self) {
        let dir = self.sync_dir();
        self.sync_panel.load(&dir);
        self.input_mode = InputMode::Sync;
        self.sync_panel.confirm = None;
        self.sync_panel.scroll.reset();
        self.sync_panel.screen =
            if self.sync_panel.server.is_none() && !dir.join("sync.json").exists() {
                Screen::Address
            } else {
                Screen::Status
            };
        self.sync_panel.count_optional(&self.db);
    }

    pub(super) fn manual_sync(&mut self) {
        let dir = self.sync_dir();
        self.sync_panel.load(&dir);
        if self.sync_panel.paused && !self.sync_panel.busy() {
            self.open_sync();
            self.start_sync(Job::Preview);
        } else if self.sync_panel.pairing.is_some() {
            self.start_sync(Job::Now);
        } else {
            self.open_sync();
        }
    }

    fn start_sync(&mut self, job: Job) {
        let Some(id) = self.sync_panel.pairing else {
            return;
        };
        if self.sync_panel.busy() {
            self.set_status(&format!("Syncing │ {}", self.sync_panel.message));
            return;
        }
        let dir = self.sync_dir();
        let changes = self.db.conn().total_changes();
        self.sync_panel.changed |= self.sync_panel.previous_changes != changes;
        self.sync_panel.previous_changes = changes;
        let automatic = matches!(job, Job::Automatic);
        let preview = matches!(job, Job::Preview | Job::Resolve(..));
        self.sync_panel.confirm = None;
        let (sender, result) = mpsc::channel();
        let review = match std::mem::take(&mut self.sync_panel.screen) {
            Screen::Review(report) if matches!(job, Job::Apply(..) | Job::Resolve(..)) => {
                Some(report)
            }
            _ => None,
        };
        self.sync_panel.running = Some(Running {
            pairing: id,
            result,
            automatic,
            preview,
            review,
        });
        let message = if preview {
            "Comparing changes…"
        } else {
            "Sending and receiving changes…"
        };
        self.sync_panel.message = message.into();
        if !automatic {
            self.set_status(&format!("Syncing │ {message}"));
        }
        std::thread::spawn(move || {
            let _ = sender.send(exchange(&dir, job, id));
        });
    }

    pub(super) fn poll_sync(&mut self) {
        let now = Instant::now();
        let Some(job) = &self.sync_panel.running else {
            if self.input_mode == InputMode::Normal
                && !self.show_help
                && self.selection_anchor.is_none()
                && self.water_drag_start_ml.is_none()
                && self.sync_panel.due(self.db.conn().total_changes(), now)
            {
                self.start_sync(Job::Automatic);
            }
            return;
        };
        let result = match job.result.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(anyhow!("Sync stopped. Try again.")),
        };
        let automatic = job.automatic;
        let quiet = automatic
            && matches!(&result, Ok(r) if r.applied && r.uploaded == 0 && r.downloaded == 0);
        let preview = job.preview;
        let pairing = job.pairing;
        let dir = self.sync_dir();
        if self
            .status_msg
            .as_deref()
            .is_some_and(|text| text.starts_with("Syncing │ "))
        {
            self.status_msg = None;
        }
        let panel = &mut self.sync_panel;
        let review = panel.running.take().and_then(|job| job.review);
        panel.load(&dir);
        if panel.pairing != Some(pairing) {
            let changed = "Pairing changed. Reopen Options → Sync & Storage.";
            panel.message = changed.into();
            self.set_status(&format!("Sync stopped │ {changed}"));
            return;
        }
        panel.next = Some(now + REFRESH);
        panel.retry_after = None;
        if result.is_ok() {
            panel.retry_delay = Duration::ZERO;
        }
        // What the sync screen says, and the bottom line of the others.
        let (message, status) = match result {
            Ok(report) if report.applied => {
                // Downloaded records may supersede local edits and assign
                // new row IDs. Upload-only syncs must leave undo intact.
                if report.downloaded > 0 {
                    self.undo_stack.clear();
                }
                panel.choices.clear();
                // The user may have continued typing while the worker ran.
                panel.changed = self.db.conn().total_changes() != panel.previous_changes;
                panel.optional = report.optional_foods;
                panel.paused = false;
                panel.last_success = Some(Local::now().format("%H:%M:%S").to_string());
                let message = format!(
                    "Synced │ {} sent · {} received",
                    report.uploaded, report.downloaded
                );
                (message.clone(), message)
            }
            Ok(report) => {
                let removals = report.removed_local != 0 || report.removed_remote != 0;
                panel.conflicts = !report.conflicts.is_empty();
                panel.paused |= removals || panel.conflicts;
                let status = if self.input_mode == InputMode::Sync {
                    if let Some(original) =
                        review.filter(|r| preview && r.preview_id == report.preview_id)
                    {
                        // The validated counts depend on the chosen resolutions.
                        // Keep the original comparison so Esc can revise them.
                        panel.confirm = Some(Counts::from(&report));
                        panel.screen = Screen::Review(original);
                    } else {
                        panel.conflict = 0;
                        panel.choices.clear();
                        panel.screen = Screen::Review(report);
                    }
                    panel.scroll.reset();
                    ""
                } else if removals {
                    "Sync paused │ Review removals before syncing."
                } else if panel.conflicts {
                    "Sync paused │ Choose which version to keep for each conflict."
                } else {
                    "Preview closed │ Reopen Options → Sync & Storage to review."
                };
                (String::new(), status.into())
            }
            Err(e) => {
                let stale = e.chain().any(|cause| {
                    matches!(
                        cause.to_string().as_str(),
                        "The server changed during sync. Preview again."
                            | "The diary changed during sync. Preview again."
                    )
                });
                let busy = e
                    .chain()
                    .any(|cause| cause.to_string() == connection::SYNC_BUSY);
                if stale || busy {
                    panel.next = Some(now + IDLE);
                } else {
                    panel.retry_delay =
                        (panel.retry_delay * 2).clamp(Duration::from_secs(15), RETRY);
                    panel.retry_after = Some(now + panel.retry_delay);
                    panel.next = panel.retry_after;
                }
                if let Some(report) = review.filter(|_| !stale) {
                    // The server verifies the preview ID on every attempt.
                    // A busy client or rejected choice can be retried without
                    // re-entering the other choices.
                    if self.input_mode == InputMode::Sync
                        && !e.to_string().contains("preview the sync again")
                    {
                        panel.screen = Screen::Review(report);
                    }
                }
                let message = e
                    .to_string()
                    .replace("Could not reach the sync server.", "Server unreachable.");
                let label = if automatic {
                    "Sync delayed"
                } else {
                    "Sync failed"
                };
                let status = format!("{label} │ {message}");
                (message, status)
            }
        };
        if !quiet && !status.is_empty() {
            self.set_status(&status);
        }
        self.sync_panel.message = message;
    }

    fn sync_input(&mut self, code: KeyCode) -> Result<()> {
        let dir = self.sync_dir();
        let panel = &mut self.sync_panel;
        match &panel.screen {
            Screen::Address | Screen::File => {
                let address = matches!(panel.screen, Screen::Address);
                let text = if address {
                    &mut panel.address
                } else {
                    &mut panel.file
                };
                if matches!(
                    code,
                    KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Delete
                ) {
                    panel.message.clear();
                }
                match code {
                    KeyCode::Char(c) if !c.is_control() && text.len() < 4096 => text.push(c),
                    KeyCode::Backspace => {
                        text.pop();
                    }
                    KeyCode::Delete => text.clear(),
                    KeyCode::BackTab => panel.screen = Screen::Address,
                    KeyCode::Enter | KeyCode::Tab if address => {
                        panel.address = sync::server_url(&panel.address)?;
                        panel.message.clear();
                        panel.screen = Screen::File;
                    }
                    KeyCode::Enter => {
                        let path = panel.file.trim();
                        let file = match (path.strip_prefix("~/"), dirs::home_dir()) {
                            (Some(rel), Some(home)) => home.join(rel),
                            _ => PathBuf::from(path),
                        };
                        ensure!(
                            file.is_file(),
                            "Device file missing. Check the path and try again."
                        );
                        connection::connect(&dir, &panel.address, &file)?;
                        panel.address.clear();
                        panel.file.clear();
                        panel.load(&dir);
                        self.start_sync(Job::Preview);
                    }
                    _ => {}
                }
            }
            Screen::Status => match code {
                KeyCode::Char('p') => self.start_sync(Job::Preview),
                KeyCode::Enter | KeyCode::F(8) => self.start_sync(Job::Now),
                KeyCode::Char('a') => panel.toggle(&dir)?,
                KeyCode::Char('d') => {
                    panel.message.clear();
                    panel.screen = Screen::Disconnect;
                }
                KeyCode::Char('c') if panel.optional > 0 => {
                    let before = self.db.conn().total_changes();
                    let rehearsal = sync::make_portable(&self.db, false);
                    // SQLite counts the writes that were rolled back as well.
                    // They aren't an edit waiting to sync.
                    panel.previous_changes += self.db.conn().total_changes() - before;
                    panel.message.clear();
                    panel.screen = Screen::Portable(rehearsal?);
                }
                _ => {}
            },
            Screen::Portable(_) => {
                panel.screen = Screen::Status;
                if code == KeyCode::Char('y') {
                    let copies = sync::make_portable(&self.db, true)?;
                    let foods = match copies.foods.len() {
                        1 => "1 food".into(),
                        n => format!("{n} foods"),
                    };
                    panel.message = format!(
                        "{foods} copied │ Local changes pending. Preview the sync to check them."
                    );
                    panel.count_optional(&self.db);
                    panel.changed = true;
                    // Earlier steps hold the references that just changed.
                    self.undo_stack.clear();
                    self.refresh_after_external_write();
                    self.rebuild_search_index();
                }
            }
            Screen::Disconnect => match code {
                KeyCode::Char('y') => {
                    if let Some(id) = panel.pairing {
                        connection::disconnect_paired(&dir, &id.to_string())?;
                        let _ = fs::remove_file(marker(&dir, id));
                    } else {
                        connection::disconnect_unreadable(&dir)?;
                    }
                    *panel = Panel::default();
                    self.input_mode = InputMode::Normal;
                    self.set_status("Standalone │ Disconnected. Your local diary is intact.");
                }
                _ => panel.screen = Screen::Status,
            },
            Screen::Review(report) if panel.confirm.is_some() => {
                if code == KeyCode::Char('y') {
                    let choices = (!report.conflicts.is_empty())
                        .then(|| sync::Choices::Each(panel.choices.clone()));
                    let preview = report.preview_id.clone();
                    self.start_sync(Job::Apply(preview, choices));
                }
            }
            Screen::Review(report) => match code {
                KeyCode::Down => {
                    panel.scroll.reset();
                    panel.conflict =
                        (panel.conflict + 1).min(report.conflicts.len().saturating_sub(1))
                }
                KeyCode::Up => {
                    panel.scroll.reset();
                    panel.conflict = panel.conflict.saturating_sub(1);
                }
                KeyCode::Char(c @ ('l' | 'r' | 'L' | 'R')) => {
                    let keep = if c.eq_ignore_ascii_case(&'l') {
                        sync::Resolution::Local
                    } else {
                        sync::Resolution::Remote
                    };
                    if c.is_uppercase() {
                        for key in &report.conflicts {
                            panel.choices.insert(key.clone(), keep);
                        }
                    } else if let Some(key) = report.conflicts.get(panel.conflict) {
                        panel.choices.insert(key.clone(), keep);
                    }
                }
                KeyCode::Char('a') if report.conflicts.len() == panel.choices.len() => {
                    let preview = report.preview_id.clone();
                    if !report.conflicts.is_empty() {
                        let choices = sync::Choices::Each(panel.choices.clone());
                        self.start_sync(Job::Resolve(preview, choices));
                    } else if report.removed_local != 0 || report.removed_remote != 0 {
                        panel.confirm = Some(Counts::from(report));
                    } else {
                        self.start_sync(Job::Apply(preview, None));
                    }
                }
                _ => {}
            },
        }
        Ok(())
    }

    pub(super) fn handle_sync_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Esc
            || key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c')
        {
            self.sync_panel.scroll.reset();
            match self.sync_panel.screen {
                Screen::Review(_) if self.sync_panel.confirm.take().is_some() => {}
                Screen::File => {
                    self.sync_panel.screen = Screen::Address;
                    self.sync_panel.message.clear();
                }
                Screen::Review(_) | Screen::Portable(_) | Screen::Disconnect => {
                    self.sync_panel.screen = Screen::Status;
                    self.sync_panel.message.clear();
                }
                _ => {
                    if matches!(self.sync_panel.screen, Screen::Address) {
                        self.sync_panel.message.clear();
                    }
                    self.sync_panel.file.clear();
                    self.sync_panel.address.clear();
                    self.input_mode = InputMode::Normal;
                }
            }
        } else if key.code == KeyCode::PageDown {
            self.sync_panel.scroll.down();
        } else if key.code == KeyCode::PageUp {
            self.sync_panel.scroll.up();
        } else if !self.sync_panel.busy()
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            if let Err(error) = self.sync_input(key.code) {
                self.sync_panel.message = error.to_string();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crossterm::event::KeyCode::*;

    fn app_at(dir: &Path) -> Result<App> {
        let config = Config {
            data_dir: Some(dir.to_owned()),
            ..Config::default()
        };
        let mut app = App::new(config, Database::open_in_memory()?);
        app.init_sync();
        Ok(app)
    }

    fn keys(app: &mut App, codes: &[KeyCode]) {
        for code in codes {
            app.handle_key(KeyEvent::from(*code));
        }
    }

    fn pair(dir: &Path) -> Result<()> {
        let file = dir.join("device.token");
        fs::write(&file, "a".repeat(64))?;
        connection::connect(dir, "https://example.org", &file)
    }

    #[test]
    fn chooser_defaults_to_standalone_and_remains_available_in_options() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut app = app_at(tmp.path())?;
        assert!(!app.sync_panel.first_hosted);
        keys(&mut app, &[Enter]);
        assert_eq!(app.input_mode, InputMode::FirstRunDisclaimer);
        keys(&mut app, &[Enter]);
        assert!(matches!(app.input_mode, InputMode::Normal));
        keys(&mut app, &[Char('o'), Char('s')]);
        assert!(matches!(app.input_mode, InputMode::Sync));
        assert!(matches!(app.sync_panel.screen, Screen::Address));
        keys(&mut app, &[Esc, F(8)]);
        assert!(matches!(app.input_mode, InputMode::Sync));
        keys(&mut app, &[Esc]);
        assert_eq!(connection::server(tmp.path())?, None);
        assert!(!app.sync_panel.busy());
        Ok(())
    }

    #[test]
    fn self_hosted_setup_validates_inputs_and_can_be_cancelled() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut app = app_at(tmp.path())?;
        keys(&mut app, &[Right, Left, Tab, Enter]);
        assert_eq!(app.input_mode, InputMode::FirstRunDisclaimer);
        assert_eq!(connection::server(tmp.path())?, None);
        keys(&mut app, &[Enter]);
        assert!(matches!(app.input_mode, InputMode::Sync));
        app.sync_panel.address = "http://example.org".into();
        keys(&mut app, &[Enter]);
        assert!(app.sync_panel.message.contains("HTTPS"));
        assert!(matches!(app.sync_panel.screen, Screen::Address));
        app.sync_panel.address = "https://example.org".into();
        keys(&mut app, &[Enter, Enter]);
        assert!(matches!(app.sync_panel.screen, Screen::File));
        assert!(app.sync_panel.message.starts_with("Device file missing."));
        keys(&mut app, &[Esc, Esc]);
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert!(app.sync_panel.address.is_empty());
        assert!(app.sync_panel.message.is_empty());
        assert_eq!(connection::server(tmp.path())?, None);
        Ok(())
    }

    #[test]
    fn auto_requires_success_and_consent_expires_on_repairing() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        pair(dir)?;
        let mut app = app_at(dir)?;
        keys(&mut app, &[Enter, Char('o'), Char('s'), Char('a')]);
        assert!(!app.sync_panel.automatic);
        let screen = draw(&app, 60, 16);
        assert!(screen.contains("!  Manual sync required"), "{screen}");
        assert!(screen.contains("Sync once before turning on automatic sync."));
        app.sync_panel.last_success = Some("12:00".into());
        keys(&mut app, &[Char('a')]);
        assert!(app_at(dir)?.sync_panel.automatic);
        keys(&mut app, &[Char('a')]);
        assert!(!app_at(dir)?.sync_panel.automatic);
        keys(&mut app, &[Char('a'), Char('d')]);
        connection::disconnect(dir)?;
        pair(dir)?;
        keys(&mut app, &[Char('y')]);
        assert!(app.sync_panel.message.contains("Pairing changed"));
        let reopened = app_at(dir)?;
        assert!(!reopened.sync_panel.automatic);
        assert!(reopened.sync_panel.server.is_some());
        Ok(())
    }

    #[test]
    fn unreadable_disconnect_prompt_cannot_remove_a_replacement_pairing() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        fs::write(dir.join("sync.json"), "{")?;
        let mut app = app_at(dir)?;
        keys(&mut app, &[Enter, Char('o'), Char('s'), Char('d')]);
        assert!(matches!(app.sync_panel.screen, Screen::Disconnect));
        connection::disconnect(dir)?;
        pair(dir)?;
        keys(&mut app, &[Char('y')]);
        assert!(
            app.sync_panel.message.contains("Pairing changed"),
            "{}",
            app.sync_panel.message
        );
        assert!(connection::server(dir)?.is_some());
        Ok(())
    }

    #[test]
    fn disconnect_requires_confirmation_and_retains_local_diary() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        pair(dir)?;
        let mut app = app_at(dir)?;
        keys(
            &mut app,
            &[Enter, Char('+'), Char('o'), Char('s'), Char('d'), Esc],
        );
        assert!(connection::server(dir)?.is_some());
        keys(&mut app, &[Char('d'), Char('y')]);
        assert!(matches!(app.input_mode, InputMode::Normal));
        assert!(connection::server(dir)?.is_none());
        assert_eq!(app.db.daily_water(app.selected_date), 250);
        assert!(dir.join("device.token").is_file());
        Ok(())
    }

    #[test]
    fn catalog_notice_is_local_to_a_paired_diary_and_shown_once() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut app = app_at(tmp.path())?;
        app.db.conn().execute_batch(
            "INSERT INTO food_sources (id, code, name) VALUES (98, 'off', 'Open Food Facts');
             INSERT INTO foods (id,description,source_id) VALUES (99,'Example',98);",
        )?;
        assert!(app.sync_panel.catalog_notice(&app.db, 99).is_none());
        pair(tmp.path())?;
        app.init_sync();
        assert_eq!(
            app.sync_panel.catalog_notice(&app.db, 99).unwrap(),
            "Sync pending │ Saved. Each device needs Open Food Facts or a custom copy."
        );
        app.init_sync();
        assert!(app.sync_panel.catalog_notice(&app.db, 99).is_none());
        Ok(())
    }

    #[test]
    fn optional_foods_become_copies_only_after_a_reviewed_confirmation() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        pair(tmp.path())?;
        let mut app = app_at(tmp.path())?;
        app.db.rebuild_fts_index()?;
        app.db.conn().execute_batch(
            "INSERT INTO food_sources (id,code,name) VALUES (98,'branded','Branded');
             INSERT INTO foods (id,description,source_id,source_food_id)
               VALUES (99,'Example oats',98,'2100001');",
        )?;
        let day = app.selected_date;
        app.db
            .add_diary_entry(day, "Breakfast", 99, 1.0, Some("g"), 40.0)?;
        app.refresh_diary();
        app.init_sync();
        keys(&mut app, &[Enter, Char('o'), Char('s')]);
        assert_eq!(app.sync_panel.optional, 1);
        let entry = |app: &App| app.db.get_diary_entries(day).map(|rows| rows[0].food_id);

        // Reviewing and leaving neither edits the diary nor schedules a sync.
        let unsent = |app: &App| app.db.conn().total_changes() - app.sync_panel.previous_changes;
        let waiting = unsent(&app);
        for leave in [Esc, Char('n')] {
            keys(&mut app, &[Char('c')]);
            assert!(matches!(&app.sync_panel.screen, Screen::Portable(c) if c.entries == 1));
            keys(&mut app, &[leave]);
            assert!(matches!(app.sync_panel.screen, Screen::Status));
            assert_eq!(entry(&app)?, 99);
            assert_eq!(unsent(&app), waiting);
        }
        keys(&mut app, &[Char('c'), Char('y')]);
        assert!(matches!(app.sync_panel.screen, Screen::Status));
        assert!(app.sync_panel.message.starts_with("1 food copied │ "));
        assert_eq!(app.sync_panel.optional, 0);
        assert!(app.sync_panel.changed && app.undo_stack.is_empty());
        assert!(entry(&app)? < 0);
        assert_eq!(app.diary_entries[0].food_id, entry(&app)?);
        assert_eq!(app.diary_entries[0].gram_weight, 40.0);
        keys(&mut app, &[Char('c')]);
        assert!(matches!(app.sync_panel.screen, Screen::Status));
        Ok(())
    }

    #[test]
    fn a_long_list_of_optional_foods_keeps_the_confirmation_visible() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        pair(tmp.path())?;
        let mut app = app_at(tmp.path())?;
        app.db.rebuild_fts_index()?;
        app.db
            .conn()
            .execute_batch("INSERT INTO food_sources (id,code,name) VALUES (98,'branded','B');")?;
        for id in 101..=105 {
            let name = format!("Snack {id} {}", "with a long name ".repeat(9));
            app.db.conn().execute(
                "INSERT INTO foods (id,description,source_id,source_food_id) VALUES (?1,?2,98,?1)",
                rusqlite::params![id, name],
            )?;
            app.db
                .add_diary_entry(app.selected_date, "Lunch", id, 1.0, None, 40.0)?;
        }
        app.init_sync();
        keys(&mut app, &[Enter, Char('o'), Char('s')]);
        let text = draw(&app, 80, 24);
        assert!(text.contains("!  5 foods need an optional catalog"));
        assert!(text.contains("F8 Sync now   c Copy foods"), "{text}");
        keys(&mut app, &[Char('c')]);
        for (width, height) in [(120, 36), (80, 24), (60, 16)] {
            let text = draw(&app, width, height);
            for expected in [
                " 5 foods ",
                "Snack 101 with",
                "Snack 103 with",
                "+ 2 more",
                "Diary entries   5     Templates   0     Recipes   0",
                "!  Copying clears undo history. Back up first.",
                "y Use copies   Esc Cancel",
            ] {
                assert!(text.contains(expected), "{expected} missing\n{text}");
            }
        }
        keys(&mut app, &[PageDown, PageUp]);
        assert!(matches!(app.sync_panel.screen, Screen::Portable(_)));
        Ok(())
    }

    #[test]
    fn automatic_sync_debounces_edits_and_respects_backoff() {
        let mut panel = Panel {
            automatic: true,
            ..Panel::default()
        };
        let now = Instant::now();
        assert!(!panel.due(1, now));
        assert!(!panel.due(2, now + IDLE));
        assert!(panel.due(2, now + IDLE * 2));
        panel.retry_after = Some(now + RETRY);
        assert!(!panel.due(3, now + IDLE * 3));
        assert!(!panel.due(3, now + IDLE * 4));
        assert!(panel.due(3, now + RETRY));
        panel.paused = true;
        assert!(!panel.due(3, now + RETRY * 2));
    }

    #[test]
    fn failures_retry_early_back_off_and_reset_on_success() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        pair(tmp.path())?;
        let mut app = app_at(tmp.path())?;
        app.sync_panel.last_success = Some("12:00".into());
        app.sync_panel.toggle(tmp.path())?;
        for seconds in [15, 30, 60, 120, 240, 300, 300] {
            complete(&mut app, Err(anyhow::anyhow!("Offline")), None);
            let panel = &mut app.sync_panel;
            let deadline = panel.retry_after.unwrap();
            assert_eq!(panel.retry_delay, Duration::from_secs(seconds));
            assert!(!panel.due(panel.previous_changes, deadline - Duration::from_millis(1)));
            assert!(panel.due(panel.previous_changes, deadline));
        }
        let mut synced = report();
        synced.applied = true;
        synced.conflicts.clear();
        complete(&mut app, Ok(synced), None);
        assert!(app.sync_panel.retry_after.is_none());
        complete(&mut app, Err(anyhow::anyhow!("Offline")), None);
        assert_eq!(app.sync_panel.retry_delay, Duration::from_secs(15));
        Ok(())
    }

    #[test]
    fn quit_keeps_local_edits_and_retry_respects_pairing_consent() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        pair(dir)?;
        let mut app = App::new(
            Config {
                data_dir: Some(dir.to_owned()),
                ..Config::default()
            },
            Database::open(Some(&dir.to_owned()))?,
        );
        app.init_sync();
        assert!(app.sync_exit_notice().is_none());
        keys(&mut app, &[Enter, Char('+'), Char('q')]);
        assert!(app.should_quit);
        assert!(app.sync_exit_notice().unwrap().contains("F8"));
        let today = app.selected_date;
        drop(app);
        assert_eq!(
            Database::open(Some(&dir.to_owned()))?.daily_water(today),
            250
        );
        let mut app = app_at(dir)?;
        assert!(!app.sync_panel.due(0, Instant::now() + REFRESH));
        app.sync_panel.last_success = Some("12:00".into());
        app.sync_panel.toggle(dir)?;
        let (_sender, result) = mpsc::channel();
        app.sync_panel.running = Some(Running {
            pairing: app.sync_panel.pairing.unwrap(),
            result,
            automatic: true,
            preview: false,
            review: None,
        });
        keys(&mut app, &[Enter, Char('q')]);
        assert!(app.should_quit);
        assert_eq!(app.sync_panel.indicator(), Some("Syncing"));
        assert!(app.sync_exit_notice().unwrap().contains("Sync resumes"));
        drop(app);
        let mut next = app_at(dir)?;
        let changes = next.db.conn().total_changes();
        assert!(next.sync_panel.due(changes, Instant::now() + IDLE));
        next.sync_panel.paused = true;
        next.status_msg = None;
        next.input_mode = InputMode::Normal;
        assert_eq!(next.sync_panel.indicator(), Some("Sync paused"));
        let text = draw(&next, 80, 24);
        assert!(text.contains("! Sync paused · o s"), "{text}");
        assert!(!next.sync_panel.due(changes, Instant::now() + RETRY));
        Ok(())
    }

    fn report() -> sync::Report {
        sync::Report {
            uploaded: 0,
            downloaded: 0,
            removed_local: 0,
            removed_remote: 0,
            auto_merged: 0,
            optional_foods: 0,
            titles: BTreeMap::new(),
            differences: BTreeMap::new(),
            conflicts: vec!["first".into(), "second".into()],
            revision: 1,
            applied: false,
            preview_id: "review".into(),
        }
    }

    fn complete(app: &mut App, response: Result<sync::Report>, review: Option<sync::Report>) {
        let (sender, result) = mpsc::channel();
        app.sync_panel.running = Some(Running {
            pairing: app.sync_panel.pairing.unwrap(),
            result,
            automatic: false,
            preview: review.is_none() || response.as_ref().is_ok_and(|r| !r.applied),
            review,
        });
        sender.send(response).unwrap();
        app.poll_sync();
    }

    fn draw(app: &App, width: u16, height: u16) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| crate::ui::render(f, app)).unwrap();
        let buf = terminal.backend().buffer();
        (0..height)
            .map(|y| (0..width).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn removals_without_conflicts_require_explicit_confirmation() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        pair(tmp.path())?;
        let mut app = app_at(tmp.path())?;
        keys(&mut app, &[Enter, Char('o'), Char('s')]);
        for (local, remote) in [(0, 2), (1, 0), (1, 2)] {
            let mut preview = report();
            preview.conflicts.clear();
            preview.removed_local = local;
            preview.downloaded = local;
            preview.removed_remote = remote;
            preview.uploaded = remote;
            complete(&mut app, Ok(preview), None);
            assert!(app.sync_panel.paused);
            let warning = match (local, remote) {
                (0, 2) => "2 records will be removed from the server.",
                (1, 0) => "One record will be removed from this device.",
                _ => "3 records will be removed from both diaries.",
            };
            let removed = |text: &str, side: &str, n: usize| {
                let side = format!("│  {side} ");
                let (_, row) = text.split_once(&side).unwrap();
                let row = row.split('│').next().unwrap();
                // Nothing else is added or changed.
                let counts: Vec<_> = row.split_whitespace().collect();
                assert_eq!(counts, ["0", &n.to_string()], "{text}");
            };
            for (width, height) in [(120, 36), (80, 24), (60, 16)] {
                let text = draw(&app, width, height);
                assert!(text.contains(warning), "{text}");
                assert!(text.contains("Back up first if both diaries already contain entries."));
                assert!(text.contains("a Review removals   Esc Cancel transfer"));
                removed(&text, "This device", local);
                removed(&text, "Server", remote);
            }
            keys(&mut app, &[Char('a'), Char('a'), Enter]);
            let counts = app.sync_panel.confirm.unwrap();
            assert_eq!((counts.local, counts.remote), (local, remote));
            let ask = match local + remote {
                1 => "Remove this record and sync both diaries?",
                _ => "Remove these records and sync both diaries?",
            };
            for (width, height) in [(120, 36), (80, 24), (60, 16)] {
                let text = draw(&app, width, height);
                assert!(text.contains(warning) && text.contains(ask), "{text}");
                assert!(text.contains("y Confirm sync   Esc Back"), "{text}");
                removed(&text, "This device", local);
                removed(&text, "Server", remote);
            }
            assert!(!app.sync_panel.busy());
            keys(&mut app, &[Esc]);
            assert!(app.sync_panel.confirm.is_none());
            assert!(matches!(app.sync_panel.screen, Screen::Review(_)));
            keys(&mut app, &[Esc]);
        }
        Ok(())
    }

    #[test]
    fn comparison_scrolls_and_resolved_counts_allow_revising_choices() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        pair(tmp.path())?;
        let mut app = app_at(tmp.path())?;
        keys(&mut app, &[Enter, Char('o'), Char('s')]);
        let mut preview = report();
        preview.differences.insert(
            "first".into(),
            vec![sync::Difference {
                field: "Food".into(),
                local: format!("Apple\n{}end", "茶".repeat(480)),
                remote: "Deleted".into(),
            }],
        );
        complete(&mut app, Ok(preview), None);
        for (width, height) in [(110, 30), (60, 16)] {
            let text = draw(&app, width, height);
            assert!(text.contains("This device") && text.contains("Server"));
            assert!(text.contains("Apple↵") && text.contains("Deleted"));
            assert!(text.contains("PgUp Up   PgDn Down"), "{text}");
            assert!(text.contains("l Device   r Server   L/R All"), "{text}");
        }
        assert!(!draw(&app, 60, 16).contains("end"));
        for _ in 0..50 {
            keys(&mut app, &[PageDown]);
            draw(&app, 60, 16);
        }
        assert!(draw(&app, 60, 16).contains("end"));
        assert!(!draw(&app, 60, 16).contains("Apple↵"));
        keys(&mut app, &[Char('L'), Down, Up]);
        assert!(draw(&app, 60, 16).contains("Apple↵"));
        keys(&mut app, &[Down, Char('r')]);
        let choices = app.sync_panel.choices.clone();
        let mut resolved = report();
        resolved.removed_remote = 7;
        resolved.uploaded = 8;
        resolved.auto_merged = 1;
        complete(&mut app, Ok(resolved), Some(report()));
        assert_eq!(app.sync_panel.confirm.unwrap().remote, 7);
        for (width, height) in [(120, 36), (80, 24), (60, 16)] {
            let text = draw(&app, width, height);
            for expected in [
                "7 records will be removed from the server.",
                "One change merged automatically.",
                "Kept from this device   1       Kept from server   1",
                "Remove these records and sync both diaries?",
            ] {
                assert!(text.contains(expected), "{expected}\n{text}");
            }
        }
        keys(&mut app, &[Esc]);
        assert_eq!(app.sync_panel.choices, choices);
        assert!(draw(&app, 60, 16).contains("Review choices"));
        assert!(!app.sync_panel.busy());
        Ok(())
    }

    #[test]
    fn applied_downloads_invalidate_undo_but_uploads_do_not() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        pair(tmp.path())?;
        let mut app = app_at(tmp.path())?;
        keys(&mut app, &[Enter, Char('+')]);
        assert_eq!(app.undo_stack.len(), 1);
        for downloaded in [0, 1] {
            let mut completed = report();
            completed.applied = true;
            completed.conflicts.clear();
            completed.downloaded = downloaded;
            completed.uploaded = 1;
            complete(&mut app, Ok(completed), None);
            assert_eq!(app.undo_stack.len(), 1 - downloaded);
        }
        Ok(())
    }

    #[test]
    fn rejected_linked_choices_are_preserved_and_races_retry_soon() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        pair(tmp.path())?;
        let mut app = app_at(tmp.path())?;
        keys(&mut app, &[Enter, Char('o'), Char('s')]);
        complete(&mut app, Ok(report()), None);
        keys(&mut app, &[Char('l'), Down, Char('r')]);
        let choices = app.sync_panel.choices.clone();
        app.sync_panel.screen = Screen::Status;
        complete(
            &mut app,
            Err(anyhow::anyhow!(
                "Choose the same copy for the renamed meal and its moved foods."
            )),
            Some(report()),
        );
        assert!(matches!(app.sync_panel.screen, Screen::Review(_)));
        assert_eq!(app.sync_panel.conflict, 1);
        assert_eq!(app.sync_panel.choices, choices);
        app.sync_panel.screen = Screen::Status;
        complete(
            &mut app,
            Err(anyhow::anyhow!(connection::SYNC_BUSY)),
            Some(report()),
        );
        assert!(matches!(app.sync_panel.screen, Screen::Review(_)));
        assert_eq!(app.sync_panel.choices, choices);
        assert!(app.sync_panel.retry_after.is_none());
        app.sync_panel.screen = Screen::Status;
        complete(
            &mut app,
            Err(anyhow::anyhow!(
                "The diary changed during sync. Preview again."
            )),
            Some(report()),
        );
        assert!(matches!(app.sync_panel.screen, Screen::Status));
        keys(&mut app, &[Esc, Esc]);
        app.sync_panel.automatic = true;
        app.sync_panel.paused = false;
        for message in [
            "The server changed during sync. Preview again.",
            "The diary changed during sync. Preview again.",
            "A sync is already in progress. Retry shortly.",
        ] {
            complete(&mut app, Err(anyhow::anyhow!(message)), None);
            assert!(app.sync_panel.retry_after.is_none());
            assert!(app.sync_panel.next.unwrap() <= Instant::now() + IDLE);
        }
        complete(&mut app, Err(anyhow::anyhow!("Offline")), None);
        assert!(app.sync_panel.retry_after.unwrap() > Instant::now() + IDLE);
        Ok(())
    }

    #[test]
    fn conflicts_pause_sync_until_the_user_reviews_and_confirms() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        pair(dir)?;
        let mut app = app_at(dir)?;
        keys(&mut app, &[Enter, Char('o'), Char('s')]);
        complete(&mut app, Ok(report()), None);
        assert!(app.sync_panel.paused);
        keys(&mut app, &[Char('a'), Down, Down]);
        assert_eq!(app.sync_panel.conflict, 1);
        assert!(!app.sync_panel.busy());
        assert!(matches!(app.sync_panel.screen, Screen::Review(_)));
        keys(&mut app, &[Char('l'), Char('r'), Char('a')]);
        assert!(matches!(
            app.sync_panel.choices.get("second"),
            Some(sync::Resolution::Remote)
        ));
        assert!(!app.sync_panel.busy());
        assert!(!app.sync_panel.choices.contains_key("first"));
        keys(&mut app, &[Up, Char('l')]);
        assert_eq!(app.sync_panel.choices.len(), 2);
        assert!(matches!(
            app.sync_panel.choices.get("first"),
            Some(sync::Resolution::Local)
        ));
        keys(&mut app, &[Char('R')]);
        assert!(app
            .sync_panel
            .choices
            .values()
            .all(|v| matches!(v, sync::Resolution::Remote)));
        assert!(!app.sync_panel.busy());
        keys(&mut app, &[Esc]);
        assert!(matches!(app.sync_panel.screen, Screen::Status));
        assert!(app.sync_panel.paused);
        Ok(())
    }
}
