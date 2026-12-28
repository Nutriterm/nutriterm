//! These keep starting programs, so they run apart from the other tests.
use nutriterm::open_files::Locked;
use std::{
    fs::File,
    process::Command,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

/// Do something while other threads keep starting programs.
fn while_starting_programs(work: impl FnOnce()) {
    struct Done<'a>(&'a AtomicBool);
    impl Drop for Done<'_> {
        fn drop(&mut self) {
            self.0.store(true, Relaxed);
        }
    }
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !done.load(Relaxed) {
                    let started = if cfg!(windows) {
                        Command::new("cmd").args(["/c", "exit"]).status()
                    } else {
                        Command::new("true").status()
                    };
                    assert!(started.unwrap().success());
                }
            });
        }
        // Stop the threads even if an assertion fails.
        let _done = Done(&done);
        work();
    });
}

#[test]
fn a_released_lock_is_free_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    while_starting_programs(|| {
        for n in 0..20_000 {
            let held = Locked::new(File::create(&path).unwrap());
            assert!(held.is_ok(), "still locked on attempt {n}");
        }
    });
    let held = Locked::new(File::open(&path).unwrap()).unwrap();
    assert!(Locked::new(File::open(&path).unwrap()).is_err());
    drop(held);
}

/// The terminal app replaces itself on Linux and macOS only.
#[cfg(unix)]
#[test]
fn a_program_can_run_as_soon_as_it_is_written() {
    use nutriterm::open_files::run_new;
    use std::{
        fs::{self, Permissions},
        io::Write,
        os::unix::fs::PermissionsExt,
    };
    let dir = tempfile::tempdir().unwrap();
    while_starting_programs(|| {
        for n in 0..300 {
            let path = dir.path().join(format!("program-{n}"));
            let mut file = File::create_new(&path).unwrap();
            file.write_all(b"#!/bin/sh\necho ready\n").unwrap();
            file.set_permissions(Permissions::from_mode(0o700)).unwrap();
            drop(file);
            let output = run_new(&mut Command::new(&path)).unwrap();
            assert_eq!(output.stdout, b"ready\n");
            fs::remove_file(path).unwrap();
        }
    });
}
