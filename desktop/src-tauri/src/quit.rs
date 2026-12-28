//! Ways to quit that don't close the window, and so would drop what was
//! typed in the last moment.
use signal_hook::{consts::SIGTERM, iterator::Signals};
use std::time::Duration;
use tauri::{AppHandle, Manager};

pub fn watch(app: &AppHandle) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    before_terminating(app);
    let app = app.clone();
    let mut signals = Signals::new([SIGTERM])?;
    // The desktop ends its programs with this when the user logs out or
    // shuts down, and stops those that take too long.
    std::thread::spawn(move || {
        if signals.forever().next().is_none() {
            return;
        }
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.close();
            std::thread::sleep(Duration::from_secs(5));
        }
        app.exit(0);
        std::thread::sleep(Duration::from_secs(5));
        std::process::exit(0); // The event loop hangs.
    });
    Ok(())
}

/// Cmd+Q, Quit in the Dock, logging out and shutting down end the app without
/// a close request, unless its delegate objects. Tauri's has no such method.
#[cfg(target_os = "macos")]
fn before_terminating(app: &AppHandle) {
    use objc2::{ffi, runtime, sel, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
    use std::sync::OnceLock;

    static APP: OnceLock<AppHandle> = OnceLock::new();
    extern "C-unwind" fn should_terminate(
        _: &runtime::AnyObject,
        _: runtime::Sel,
        _: &NSApplication,
    ) -> NSApplicationTerminateReply {
        if APP.get().is_some_and(crate::wait_for_page) {
            NSApplicationTerminateReply::TerminateCancel
        } else {
            NSApplicationTerminateReply::TerminateNow
        }
    }

    let Some(delegate) = MainThreadMarker::new()
        .map(NSApplication::sharedApplication)
        .and_then(|app| app.delegate())
    else {
        return;
    };
    let _ = APP.set(app.clone());
    // SAFETY: the function has the method's signature, NSUInteger (id, SEL, id).
    unsafe {
        let method: runtime::Imp = std::mem::transmute(
            should_terminate
                as extern "C-unwind" fn(
                    &runtime::AnyObject,
                    runtime::Sel,
                    &NSApplication,
                ) -> NSApplicationTerminateReply,
        );
        let class = ffi::object_getClass(objc2::rc::Retained::as_ptr(&delegate).cast());
        ffi::class_addMethod(
            class.cast_mut(),
            sel!(applicationShouldTerminate:),
            method,
            c"Q@:@".as_ptr(),
        );
    }
}
