//! Signing out and shutting down don't close the window. Windows asks it,
//! and ends the program soon after the answer, with what was typed in the
//! last moment.
use crate::Diary;
use std::{
    sync::{atomic::Ordering, Arc, OnceLock},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::{
            DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, TranslateMessage, MSG,
            PM_REMOVE, QS_ALLINPUT, WM_QUERYENDSESSION,
        },
    },
};

/// Windows calls a program that takes five seconds unresponsive.
const LIMIT: Duration = Duration::from_secs(4);

/// Nobody is there to read a message, and it would hold up the other fields.
const QUIET: &str = "window.shownAlert ??= window.alert;
    window.alert = () => {};
    setTimeout(() => { window.alert = window.shownAlert; }, 6000);";

static APP: OnceLock<AppHandle> = OnceLock::new();

/// Call on the window's own thread.
pub fn watch(app: &AppHandle) -> tauri::Result<()> {
    let _ = APP.set(app.clone());
    if let Some(window) = app.get_webview_window("main") {
        // SAFETY: the function stays for as long as the window does.
        let _ = unsafe { SetWindowSubclass(window.hwnd()?, Some(answer), 1, 0) };
    }
    Ok(())
}

unsafe extern "system" fn answer(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message != WM_QUERYENDSESSION {
        return DefSubclassProc(window, message, w, l);
    }
    if let Some(app) = APP.get() {
        save(app);
    }
    LRESULT(1) // Go ahead.
}

/// The page saves what was typed, as when the window is closed.
fn save(app: &AppHandle) {
    let Some(page) = app.get_webview_window("main") else {
        return;
    };
    let diary = app.state::<Arc<Diary>>();
    let pending = || diary.profile_pending.load(Ordering::Acquire);
    let started = Instant::now();
    let mut asked = None::<Instant>;
    if pending() {
        let _ = page.eval(QUIET);
    }
    while pending() && started.elapsed() < LIMIT {
        // Asked again, the page gives up what it couldn't save.
        if asked.is_none_or(|at| at.elapsed() > Duration::from_millis(600)) {
            asked = Some(Instant::now());
            crate::wait_for_page(app);
        }
        // The page's saves arrive as messages to this same thread.
        // SAFETY: `message` is this thread's own.
        unsafe {
            let mut message = MSG::default();
            MsgWaitForMultipleObjects(None, false, 50, QS_ALLINPUT);
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}
