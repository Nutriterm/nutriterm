//! A program that another thread starts holds a copy of every open file until
//! it runs. For that moment a closed file can still be locked or in use.
use std::{
    fs::{File, TryLockError},
    io::{self, ErrorKind},
    ops::{Deref, DerefMut},
    process::{Command, Output},
    time::Duration,
};

/// An exclusive lock, released even if such a copy is still open.
pub struct Locked(File);

impl Locked {
    /// Never waits for another holder.
    pub fn new(file: File) -> Result<Self, TryLockError> {
        file.try_lock()?;
        Ok(Self(file))
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl Deref for Locked {
    type Target = File;
    fn deref(&self) -> &File {
        &self.0
    }
}

impl DerefMut for Locked {
    fn deref_mut(&mut self) -> &mut File {
        &mut self.0
    }
}

/// Run a program this process has just written. It can't start while a copy
/// is open for writing, so try again for up to a second.
pub fn run_new(command: &mut Command) -> io::Result<Output> {
    for _ in 0..50 {
        match command.output() {
            Err(error) if error.kind() == ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(20));
            }
            result => return result,
        }
    }
    command.output()
}
