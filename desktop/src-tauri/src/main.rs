#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::{bail, Context, Result};
use nutriterm::{
    backups::Keeper, barcode_library, config, connection, db::Database, desktop, food_facts, sync,
};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    sync::{Arc, Mutex, RwLock, RwLockWriteGuard},
    time::{Duration, Instant},
};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_window_state::StateFlags;

mod data;
mod installer;
#[cfg(unix)]
mod quit;
#[cfg(windows)]
mod sign_out;

struct Diary {
    dir: PathBuf,
    offer_setup: bool,
    profile_pending: AtomicBool,
    installer: installer::Installer,
    activity: RwLock<()>,
    session: desktop::Session,
    keeper: Mutex<Option<Keeper>>,
    tools: data::Tools,
    barcodes: barcode_library::Library,
}

impl Diary {
    fn new(dir: PathBuf) -> Self {
        Self {
            offer_setup: !dir.join("diary.sqlite3").exists(),
            profile_pending: AtomicBool::new(false),
            installer: installer::Installer::default(),
            activity: RwLock::new(()),
            barcodes: barcode_library::Library::new(&dir, true),
            session: desktop::Session::new(dir.clone()),
            keeper: Mutex::new(None),
            dir,
            tools: data::Tools::default(),
        }
    }

    /// The app is ending. A sync or a transfer isn't waited for. It leaves
    /// the last edits in the log beside the diary, where they are safe too.
    fn close(&self) {
        if let Ok(mut keeper) = self.keeper.lock() {
            *keeper = None;
        }
        for _ in 0..20 {
            if let Ok(exclusive) = self.activity.try_write() {
                self.session.close();
                // Never released, so a late command can't open it again.
                std::mem::forget(exclusive);
                return;
            }
            // The page may have been reading the day as it closed.
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Nothing else is running and nothing is typed. The page asks for an
    /// update as soon as its last edits are saved, while it is still reading
    /// the day back, and a sync can be running too.
    fn alone(&self, patience: Duration) -> Option<RwLockWriteGuard<'_, ()>> {
        let end = Instant::now() + patience;
        loop {
            if !self.profile_pending.load(Ordering::Acquire) {
                if let Ok(exclusive) = self.activity.try_write() {
                    return Some(exclusive);
                }
            }
            if Instant::now() >= end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn request(&self, method: &str, args: Value) -> Result<Value> {
        if method == "installUpdate" {
            let _exclusive = self
                .alone(Duration::from_secs(30))
                .context("Finish the current operation and try again.")?;
            return self
                .installer
                .install(&args, || !self.profile_pending.load(Ordering::Acquire))
                .map_err(|_| {
                    anyhow::anyhow!(
                        "Could not install the update. Check again or open the release page."
                    )
                });
        }
        let _shared = self
            .activity
            .try_read()
            .map_err(|_| anyhow::anyhow!("An update is in progress."))?;
        if matches!(method, "syncAuto" | "syncNow" | "syncApply") {
            return desktop::with_sync_history(self.session.edits(), || self.handle(method, args));
        }
        self.handle(method, args)
    }

    fn handle(&self, method: &str, args: Value) -> Result<Value> {
        let dir = &self.dir;
        match method {
            "updateStatus" | "setUpdateChecks" | "checkUpdates" => {
                let mut result = desktop::updates::Client::Desktop.call(dir, method, &args)?;
                if method == "checkUpdates" && !result.is_null() {
                    self.installer.describe(&mut result);
                }
                return Ok(result);
            }
            "barcodeStatus" | "barcodeLookup" | "barcodeDownload" | "barcodeCancel" => {
                return self.barcodes.call(method, &args);
            }
            "barcodeSearch" => {
                let held = |method: &str, args| self.session.call(method, args);
                return self.barcodes.search_beside(&args, held);
            }
            "barcodeOnlineStatus"
            | "barcodeOnlineAlways"
            | "barcodeOnlineLookup"
            | "barcodeOnlineSearch" => {
                return food_facts::Client::Desktop.call(dir, method, &args);
            }
            method if method.starts_with("tools") => return self.tools.request(dir, method, args),
            "syncStatus" => {
                let (server, pairing) = connection::pairing_info(dir)?;
                return Ok(json!({
                    "offerSetup": self.offer_setup,
                    "server": server,
                    "pairingId": pairing,
                }));
            }
            "syncAuto" | "syncNow" | "syncPreview" => {
                let id = args[0].as_str().context("Missing pairing.")?;
                let db = Database::open(Some(dir))?;
                let report = if method == "syncPreview" {
                    connection::preview_paired(&db, dir, id)?
                } else {
                    connection::exchange_paired(&db, dir, id)?
                };
                return Ok(serde_json::to_value(report)?);
            }
            "syncConnect" => {
                let server = args[0].as_str().context("Enter a server address.")?;
                sync::server_url(server)?;
                let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose the device file from your own server")
                    .pick_file()
                else {
                    return Ok(Value::Null);
                };
                connection::connect(dir, server, &path)?;
                return Ok(json!(true));
            }
            "syncDisconnect" => {
                let id = args[0].as_str().context("Missing pairing.")?;
                connection::disconnect_paired(dir, id)?;
                return Ok(json!(true));
            }
            "syncPlan" | "syncApply" => {
                // A separate connection leaves the UI responsive during network I/O.
                let db = Database::open(Some(dir))?;
                let id = args[0].as_str().context("Preview changes first.")?;
                let prefer: Option<sync::Choices> = serde_json::from_value(args[1].clone())?;
                let report = if method == "syncPlan" {
                    connection::preview_choices(&db, dir, prefer, id)?
                } else {
                    connection::exchange_choices(&db, dir, true, prefer, Some(id))?
                };
                return Ok(serde_json::to_value(report)?);
            }
            "backup" => {
                let Some(folder) = rfd::FileDialog::new()
                    .set_title("Choose where to save a new Nutriterm backup")
                    .pick_folder()
                else {
                    return Ok(Value::Null);
                };
                let dest = folder.join(format!("Nutriterm-{}", uuid::Uuid::new_v4()));
                Database::open(Some(dir))?.backup(&dest)?;
                return Ok(json!(dest.display().to_string()));
            }
            _ => (),
        }
        self.session.call(method, args)
    }
}

/// Every way of closing asks this first. The page saves what was typed and
/// then closes the window itself. False when there is nothing to wait for.
fn wait_for_page(app: &tauri::AppHandle) -> bool {
    let diary = app.state::<Arc<Diary>>();
    let updating = matches!(
        diary.activity.try_read(),
        Err(std::sync::TryLockError::WouldBlock)
    );
    updating
        || diary.profile_pending.load(Ordering::Acquire)
            && app.get_webview_window("main").is_some_and(|view| {
                view.eval("window.dispatchEvent(new Event('nutriterm-close-profile'))")
                    .is_ok()
            })
}

// Keep these notifications on the UI thread so a delayed "editing" can't
// arrive after "saved". The form only arms the guard while it has a draft.
#[tauri::command]
fn profile_pending(pending: bool, diary: tauri::State<'_, Arc<Diary>>) {
    diary.profile_pending.store(pending, Ordering::Release);
}

/// The only pages the app opens in a browser. An address never comes from the
/// renderer.
fn public_page(method: &str) -> Option<&'static str> {
    match method {
        "openReleases" => Some("https://github.com/Nutriterm/nutriterm/releases/latest"),
        "openAssistants" => {
            Some("https://github.com/Nutriterm/nutriterm/blob/main/docs/assistants.md")
        }
        _ => None,
    }
}

#[tauri::command]
async fn local(
    method: String,
    args: Value,
    window: tauri::WebviewWindow,
    diary: tauri::State<'_, Arc<Diary>>,
) -> Result<Value, String> {
    if method == "closeAfterProfile" {
        if !diary.profile_pending.load(Ordering::Acquire) {
            window.close().map_err(|e| e.to_string())?;
        }
        return Ok(Value::Null);
    }
    // On macOS, a parentless rfd message goes through a system notification
    // instead of a window sheet. Attach the alert to this WKWebView's window
    // on the AppKit thread and wait outside the event loop.
    #[cfg(target_os = "macos")]
    if matches!(method.as_str(), "alert" | "confirm") {
        let message = args[0].as_str().ok_or("Missing message.")?.to_owned();
        let parent = window.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        window
            .run_on_main_thread(move || {
                let result = rfd::MessageDialog::new()
                    .set_parent(&parent)
                    .set_title("Nutriterm")
                    .set_description(message)
                    .set_buttons(if method == "confirm" {
                        rfd::MessageButtons::OkCancel
                    } else {
                        rfd::MessageButtons::Ok
                    })
                    .show();
                let _ = tx.send(result == rfd::MessageDialogResult::Ok);
            })
            .map_err(|error| error.to_string())?;
        return tauri::async_runtime::spawn_blocking(move || rx.recv())
            .await
            .map_err(|error| error.to_string())?
            .map(Value::Bool)
            .map_err(|error| error.to_string());
    }
    if let Some(address) = public_page(&method) {
        #[cfg(target_os = "macos")]
        let mut command = std::process::Command::new("/usr/bin/open");
        #[cfg(target_os = "linux")]
        let mut command = std::process::Command::new("xdg-open");
        #[cfg(target_os = "windows")]
        let mut command = {
            let root = std::env::var_os("SystemRoot").ok_or("No desktop available.")?;
            let mut c =
                std::process::Command::new(PathBuf::from(root).join("System32/rundll32.exe"));
            c.arg("url.dll,FileProtocolHandler");
            c
        };
        // Some desktop launchers wait until the browser exits. Reap the
        // child off the UI thread and report prompt failures to Settings.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .spawn(move || {
                let opened = command.arg(address).status().is_ok_and(|s| s.success());
                let _ = tx.send(opened);
            })
            .map_err(|error| error.to_string())?;
        return tauri::async_runtime::spawn_blocking(move || {
            match rx.recv_timeout(Duration::from_millis(850)) {
                Ok(true) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ok(Value::Null),
                _ => Err("Open the page manually.".to_string()),
            }
        })
        .await
        .map_err(|error| error.to_string())?;
    }
    // Window preferences are local to this installation. They never open
    // the diary, wait on a database lock or participate in sync.
    if method == "windowZoom" {
        let scale = zoom_scale(&args).ok_or("Unsupported zoom level.")?;
        window.set_zoom(scale).map_err(|e| e.to_string())?;
        return Ok(Value::Null);
    }
    if method == "displayLayout" {
        let monitors = window.available_monitors().map_err(|e| e.to_string())?;
        // Order and position can change when a laptop is docked. Use sizes
        // and scale only, without storing monitor names or identifiers.
        let mut sizes = Vec::new();
        for monitor in monitors {
            let size = monitor.size();
            if size.width == 0 || size.height == 0 {
                return Ok(Value::Null);
            }
            sizes.push(format!(
                "{}x{}@{:.2}",
                size.width,
                size.height,
                monitor.scale_factor()
            ));
        }
        sizes.sort_unstable();
        return Ok(json!(sizes.join(",")));
    }
    let diary = diary.inner().clone();
    let updating = method == "installUpdate";
    let result = tauri::async_runtime::spawn_blocking(move || diary.request(&method, args))
        .await
        .map_err(|_| "The operation was interrupted. Reopen your diary.".to_string())?
        .map_err(|error| error.to_string());
    if updating && result.as_ref().is_ok_and(|outcome| outcome == "started") {
        // Setup is waiting to replace this copy. The page says so first.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            let _ = window.close();
        });
    }
    result
}

#[test]
fn closing_leaves_one_file_that_nothing_opens_again() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("diary.sqlite3");
    let log = temp.path().join("diary.sqlite3-wal");
    let day = "2026-10-01";
    let diary = Diary::new(temp.path().to_owned());
    let pour = || diary.request("addWater", json!([day, 250]));
    pour()?;
    diary.request("day", json!([day, day]))?; // On a connection of its own.
    let sync = diary.activity.try_read().unwrap();
    diary.close();
    assert!(log.exists(), "closed in the middle of a sync");
    drop(sync);
    pour()?;
    diary.close();
    assert!(!log.exists(), "the last edits aren't in the diary's file");
    for (method, args) in [
        ("addWater", json!([day, 250])),
        ("day", json!([day, day])),
        ("syncStatus", json!([])),
    ] {
        assert!(diary.request(method, args).is_err(), "{method}");
    }
    assert!(!log.exists(), "opened again");
    let copy = tempfile::tempdir()?;
    std::fs::copy(file, copy.path().join("diary.sqlite3"))?;
    let copied = Diary::new(copy.path().to_owned()).request("day", json!([day, day]))?;
    assert_eq!(copied["tables"]["water_log"][0]["amount_ml"], 500);
    Ok(())
}

#[test]
fn an_update_waits_until_the_page_has_read_back_the_last_edits() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let diary = Diary::new(temp.path().to_owned());
    let moment = Duration::from_millis(100);
    diary.profile_pending.store(true, Ordering::Release);
    assert!(diary.alone(Duration::ZERO).is_none(), "still typing");
    std::thread::scope(|scope| {
        let reading = diary.activity.try_read().unwrap();
        let install = scope.spawn(|| diary.request("installUpdate", json!(["9.9.9"])));
        std::thread::sleep(moment);
        diary.profile_pending.store(false, Ordering::Release);
        std::thread::sleep(moment);
        assert!(!install.is_finished(), "didn't wait for the page");
        drop(reading);
        // It got as far as finding out that no update was offered.
        let error = install.join().unwrap().unwrap_err().to_string();
        assert!(error.starts_with("Could not install"), "{error}");
    });
    Ok(())
}

fn zoom_scale(args: &Value) -> Option<f64> {
    let percent = args.as_array()?.first()?.as_u64()?;
    ((50..=200).contains(&percent) && percent % 5 == 0).then_some(percent as f64 / 100.)
}

#[test]
fn zoom_accepts_only_supported_percentages() {
    for n in (50..=200).step_by(5) {
        assert_eq!(zoom_scale(&json!([n])), Some(n as f64 / 100.));
    }
    for args in [
        json!([]),
        json!([0]),
        json!([99]),
        json!([205]),
        json!(["95"]),
    ] {
        assert_eq!(zoom_scale(&args), None);
    }
}

fn local_page(url: &tauri::Url) -> bool {
    matches!(
        (url.scheme(), url.host_str()),
        ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
    ) && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(url.path(), "" | "/" | "/index.html")
}

#[test]
fn embedded_page_urls_work_on_each_webview() {
    for url in [
        "tauri://localhost",
        "tauri://localhost/index.html?tab=diary",
        "http://tauri.localhost/",
        "https://tauri.localhost/index.html",
    ] {
        assert!(local_page(&tauri::Url::parse(url).unwrap()), "{url}");
    }
    for url in [
        "https://nutriterm.com/",
        "tauri://localhost:8443/",
        "http://localhost/",
        "tauri://localhost/other",
        "https://user@tauri.localhost/",
    ] {
        assert!(!local_page(&tauri::Url::parse(url).unwrap()), "{url}");
    }
}

const CONFIG_ERROR: &str =
    "Nutriterm could not read its settings. Check config.toml and its file permissions.";
#[cfg(any(windows, test))]
const WINDOW_ERROR: &str = "Nutriterm could not open its window. Check that Microsoft Edge WebView2 is installed and up to date.";

// The Windows GUI build has no console. Report the stage, never the cause
// chain, which may include the user's settings or diary path.
#[cfg(any(windows, test))]
fn diagnostic(error: &anyhow::Error) -> String {
    let message = match error.to_string().as_str() {
        CONFIG_ERROR => CONFIG_ERROR,
        "Specify a diary directory" | "Specify --data-dir when using --upgrade-diary"
        | "Usage: nutriterm-desktop [--data-dir DIRECTORY [--upgrade-diary]]" => {
            "Check the shortcut arguments. Usage: nutriterm-desktop [--data-dir DIRECTORY [--upgrade-diary]]"
        }
        _ => WINDOW_ERROR,
    };
    format!(
        "{message}\n\nNutriterm {} for Windows · {}\nPress Ctrl+C to copy this message.",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH,
    )
}

#[test]
fn startup_diagnostic_excludes_private_values() {
    let error = anyhow::anyhow!("private detail").context(CONFIG_ERROR);
    assert!(diagnostic(&error).contains("config.toml"));
    assert!(!diagnostic(&error).contains("private detail"));
    assert!(diagnostic(&anyhow::anyhow!("private detail")).contains("WebView2"));
}

fn main() -> Result<()> {
    let result = run();
    #[cfg(windows)]
    if let Err(error) = &result {
        rfd::MessageDialog::new()
            .set_title("Nutriterm could not start")
            .set_description(diagnostic(error))
            .set_level(rfd::MessageLevel::Error)
            .show();
        std::process::exit(1);
    }
    result
}

// The desktop shortcut also finds diaries created by the older standalone
// terminal. Check before starting the webview or any background sync.
#[cfg(any(not(target_os = "macos"), test))]
fn allow_upgrade(dir: &std::path::Path, ask: impl FnOnce() -> bool) -> Result<bool> {
    Ok(!Database::needs_upgrade(dir)? || ask())
}

#[test]
fn declining_an_upgrade_keeps_the_original_diary_readable() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("diary.sqlite3");
    assert!(allow_upgrade(dir.path(), || panic!("fresh diary"))?);
    assert!(!path.exists());
    let db = rusqlite::Connection::open(&path)?;
    db.execute_batch(
        "CREATE TABLE schema_version(version INTEGER);
                      INSERT INTO schema_version VALUES (1);",
    )?;
    assert!(!allow_upgrade(dir.path(), || false)?);
    let version: u32 = db.query_row("SELECT version FROM schema_version", [], |r| r.get(0))?;
    assert_eq!(version, 1);
    assert!(allow_upgrade(dir.path(), || true)?);
    db.execute("UPDATE schema_version SET version=2 WHERE version=1", [])?;
    assert!(allow_upgrade(dir.path(), || panic!("current diary"))?);
    Ok(())
}

const UPGRADE_TITLE: &str = "Upgrade this diary?";
const UPGRADE_ERROR: &str = "Nutriterm could not open or upgrade this diary. Close older versions, check available disk space and folder permissions, then try again. Keep the original diary and its backups.";

fn upgrade_failed() {
    rfd::MessageDialog::new()
        .set_title("Could not upgrade diary")
        .set_description(UPGRADE_ERROR)
        .set_level(rfd::MessageLevel::Error)
        .show();
}
const UPGRADE_DETAIL: &str = "Older Nutriterm versions, including 0.6.1, won’t be able to open this diary after the upgrade. Close them now.\n\nChoose OK to save a backup beside the diary and upgrade it. Choose Cancel to quit without changing it.";

#[cfg(target_os = "macos")]
fn mac_upgrade_prompt() -> bool {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn};
    use objc2_foundation::NSString;

    // The app has started, but no diary window exists yet. Use a modal
    // AppKit alert here rather than a parentless system notification.
    let Some(main) = MainThreadMarker::new() else {
        return false;
    };
    let alert = NSAlert::new(main);
    alert.setMessageText(&NSString::from_str(UPGRADE_TITLE));
    alert.setInformativeText(&NSString::from_str(UPGRADE_DETAIL));
    let _ = alert.addButtonWithTitle(&NSString::from_str("OK"));
    let _ = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    alert.runModal() == NSAlertFirstButtonReturn
}

fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let mut override_dir = None;
    let mut approve_upgrade = false;
    while let Some(arg) = args.next() {
        if arg == "--version" {
            println!("Nutriterm {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        } else if arg == "--upgrade-diary" {
            approve_upgrade = true;
        } else if arg == "--data-dir" {
            override_dir = Some(PathBuf::from(
                args.next().context("Specify a diary directory")?,
            ));
        } else if !arg.to_string_lossy().starts_with("-psn_") {
            bail!("Usage: nutriterm-desktop [--data-dir DIRECTORY [--upgrade-diary]]");
        }
    }
    let mut builder = tauri::Builder::default();
    if approve_upgrade && override_dir.is_none() {
        bail!("Specify --data-dir when using --upgrade-diary");
    }
    let dir = if let Some(dir) = override_dir {
        dir
    } else {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }));
        let settings = config::load_config(None).context(CONFIG_ERROR)?;
        Database::resolve_data_dir(settings.data_dir.as_ref())
    };
    let upgrade_dir = match Database::needs_upgrade(&dir) {
        Ok(needed) => needed.then(|| dir.clone()),
        Err(_) => {
            upgrade_failed();
            return Ok(());
        }
    };
    #[cfg(not(target_os = "macos"))]
    if upgrade_dir.is_some()
        && !approve_upgrade
        && !allow_upgrade(&dir, || {
            rfd::MessageDialog::new()
                .set_title(UPGRADE_TITLE)
                .set_description(UPGRADE_DETAIL)
                .set_level(rfd::MessageLevel::Warning)
                .set_buttons(rfd::MessageButtons::OkCancel)
                .show()
                == rfd::MessageDialogResult::Ok
        })?
    {
        return Ok(());
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(path) = upgrade_dir {
        if Database::upgrade_diary(&path).is_err() {
            upgrade_failed();
            return Ok(());
        }
    }
    let title = if dir.join(data::RESTORED).is_file() {
        "Nutriterm · Restored diary"
    } else {
        "Nutriterm"
    };
    builder
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .build(),
        )
        .manage(Arc::new(Diary::new(dir)))
        .invoke_handler(tauri::generate_handler![local, profile_pending])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if wait_for_page(window.app_handle()) {
                    api.prevent_close();
                }
            }
        })
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            if let Some(dir) = upgrade_dir {
                if !approve_upgrade && !mac_upgrade_prompt() {
                    app.handle().exit(0);
                    return Ok(());
                }
                if Database::upgrade_diary(&dir).is_err() {
                    upgrade_failed();
                    app.handle().exit(1);
                    return Ok(());
                }
            }
            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title(title)
                    .inner_size(1320., 880.)
                    .min_inner_size(450., 530.)
                    .center()
                    .disable_drag_drop_handler()
                    .on_page_load(|window, payload| {
                        if matches!(payload.event(), tauri::webview::PageLoadEvent::Started) {
                            window
                                .state::<Arc<Diary>>()
                                .profile_pending
                                .store(false, Ordering::Release);
                        }
                    })
                    .on_navigation(local_page)
                    .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny);
            // Edge can need several seconds to start the first time. Until then
            // the window has the app's own background instead of plain white.
            #[cfg(windows)]
            let window = window.background_color(tauri::window::Color(16, 16, 21, 255));
            window.build()?;
            let diary = app.state::<Arc<Diary>>();
            if let Ok(mut keeper) = diary.keeper.lock() {
                // After the window has read the day.
                let start = Duration::from_secs(5);
                *keeper = Some(Keeper::start(diary.dir.clone(), start));
            }
            #[cfg(unix)]
            quit::watch(app.handle())?;
            #[cfg(windows)]
            sign_out::watch(app.handle())?;
            Ok(())
        })
        .build(tauri::generate_context!())?
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                app.state::<Arc<Diary>>().close();
            }
        });
    Ok(())
}
