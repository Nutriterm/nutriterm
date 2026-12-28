//! The real program on a terminal of its own, ended from outside.
#![cfg(unix)]

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use crossterm::event::{KeyCode, KeyEvent};
use nutriterm::app::App;
use nutriterm::config::Config;
use nutriterm::db::Database;
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::io::{fcntl_setfd, FdFlags};
use rustix::process::{kill_process, Pid, Signal};
use rustix::pty::{grantpt, openpt, ptsname, unlockpt, OpenptFlags};
use rustix::termios::{tcsetwinsize, Winsize};

const PATIENCE: Duration = Duration::from_secs(60);

struct Program {
    child: Child,
    screen: File,
    /// Held open, since macOS drops what is unread once nobody has it open.
    _terminal: File,
    seen: String,
    /// The program asked to be told what is pasted.
    marks_pastes: bool,
}

impl Program {
    fn open(folder: &Path) -> Result<Self> {
        let screen = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
        // The program must not hold its own terminal open.
        fcntl_setfd(&screen, FdFlags::CLOEXEC)?;
        grantpt(&screen)?;
        unlockpt(&screen)?;
        let name = ptsname(&screen, Vec::new())?.into_string()?;
        let terminal = File::options().read(true).write(true).open(name)?;
        tcsetwinsize(
            &terminal,
            Winsize {
                ws_row: 24,
                ws_col: 80,
                ws_xpixel: 0,
                ws_ypixel: 0,
            },
        )?;
        let config = folder.join("config.toml");
        std::fs::write(&config, format!("data_dir = {folder:?}\n"))?;
        let child = Command::new(env!("CARGO_BIN_EXE_nutriterm"))
            .arg("-c")
            .arg(config)
            .env("HOME", folder)
            .env("XDG_CONFIG_HOME", folder)
            .env("TERM", "xterm-256color")
            .stdin(Stdio::from(terminal.try_clone()?))
            .stdout(Stdio::from(terminal.try_clone()?))
            .stderr(Stdio::from(terminal.try_clone()?))
            .spawn()?;
        Ok(Self {
            child,
            screen: screen.into(),
            _terminal: terminal,
            seen: String::new(),
            marks_pastes: false,
        })
    }

    /// What a terminal sends for a paste. Without the marks it is only keys.
    fn paste(&mut self, text: &str) -> Result<()> {
        let keys = text.replace('\n', "\r");
        let sent = if self.marks_pastes {
            format!("\x1b[200~{keys}\x1b[201~")
        } else {
            keys
        };
        Ok(self.screen.write_all(sent.as_bytes())?)
    }

    /// What the program wrote since the last look, if anything soon.
    fn read(&mut self) -> Result<usize> {
        let mut fds = [PollFd::new(&self.screen, PollFlags::IN)];
        let soon = Timespec {
            tv_sec: 0,
            tv_nsec: 50_000_000,
        };
        if poll(&mut fds, Some(&soon))? == 0 {
            return Ok(0);
        }
        let mut bytes = [0; 65536];
        // Linux reports a program that closed its terminal as an error.
        let count = self.screen.read(&mut bytes).unwrap_or(0);
        self.seen
            .push_str(&String::from_utf8_lossy(&bytes[..count]));
        self.marks_pastes |= self.seen.contains("\x1b[?2004h");
        Ok(count)
    }

    fn wait_for(&mut self, text: &str) -> Result<()> {
        let start = Instant::now();
        while !self.seen.contains(text) {
            anyhow::ensure!(start.elapsed() < PATIENCE, "{text:?} never came up");
            self.read()?;
        }
        self.seen.clear();
        Ok(())
    }

    fn ended(child: &mut Child) -> Result<()> {
        let start = Instant::now();
        while child.try_wait()?.is_none() {
            if start.elapsed() > PATIENCE {
                child.kill()?;
                child.wait()?;
                anyhow::bail!("still running");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }
}

/// A diary past its first run, with one food so none are imported.
fn diary(folder: &Path) -> Result<Database> {
    let db = Database::open(Some(&folder.to_owned()))?;
    db.set_setting(nutriterm::legal::ACK_SETTING_KEY, "2026-01-01T00:00:00")?;
    db.conn().execute(
        "INSERT OR IGNORE INTO foods (id, description, is_custom, is_recipe)
         VALUES (1, 'Apple', 0, 0)",
        [],
    )?;
    Ok(db)
}

/// Open today's note as its row in the diary does.
fn note_field(folder: &Path) -> Result<String> {
    let mut app = App::new(Config::default(), diary(folder)?);
    app.handle_key(KeyEvent::from(KeyCode::Down));
    app.handle_key(KeyEvent::from(KeyCode::Enter));
    Ok(app.input_buffer.clone())
}

#[test]
fn pasted_lines_are_text_and_never_keys() -> Result<()> {
    let folder = tempfile::tempdir()?;
    diary(folder.path())?;
    let mut program = Program::open(folder.path())?;
    program.wait_for("Breakfast")?;
    // With no field open, these keys would open one, and then quit.
    program.paste("a\nq\n?\nq")?;
    program.screen.write_all(b"\x1b[B\r")?;
    program.wait_for("Daily Note")?;
    program.paste("Slept well\nd\nq#\n")?;
    program.wait_for("#")?;
    kill_process(Pid::from_child(&program.child), Signal::TERM)?;
    Program::ended(&mut program.child)?;
    assert_eq!(note_field(folder.path())?, "Slept well d q#");
    Ok(())
}

#[test]
fn ending_the_program_restores_the_terminal_and_keeps_an_open_note() -> Result<()> {
    // The last character shows that the whole text was read.
    const NOTE: &str = "Slept well#";
    let mut wrong = vec![];
    for signal in [
        Some(Signal::TERM),
        Some(Signal::HUP),
        Some(Signal::INT),
        None,
    ] {
        let name = signal.map_or("closed terminal".into(), |s| format!("{s:?}"));
        let folder = tempfile::tempdir()?;
        diary(folder.path())?;
        let mut program = Program::open(folder.path())?;
        program.wait_for("Breakfast").context(name.clone())?;
        program.screen.write_all(b"\x1b[B\r")?;
        program.wait_for("Daily Note").context(name.clone())?;
        program.screen.write_all(NOTE.as_bytes())?;
        program.wait_for("#").context(name.clone())?;

        if let Some(signal) = signal {
            kill_process(Pid::from_child(&program.child), signal)?;
            Program::ended(&mut program.child).context(name.clone())?;
            while program.read()? > 0 {}
            // Back on the main screen, with the cursor shown and pastes unmarked.
            for code in ["\x1b[?1049l", "\x1b[?25h", "\x1b[?2004l"] {
                if !program.seen.contains(code) {
                    wrong.push(format!("{name}: {code:?} was not sent"));
                }
            }
        } else {
            let Program {
                mut child, screen, ..
            } = program;
            drop(screen);
            Program::ended(&mut child).context(name.clone())?;
        }
        // Someone may copy only the diary itself.
        if folder.path().join("diary.sqlite3-wal").exists() {
            wrong.push(format!(
                "{name}: changes were left outside the diary's file"
            ));
        }
        let field = note_field(folder.path())?;
        if field != NOTE {
            wrong.push(format!("{name}: the note field holds {field:?}"));
        }
        let today = chrono::Local::now().date_naive();
        assert_eq!(diary(folder.path())?.get_note(today), None, "{name}");
    }
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
    Ok(())
}
