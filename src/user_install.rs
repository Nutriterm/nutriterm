//! Replace a single executable that the current user copied into place. A
//! package manager's copy, a shared one or a root-owned one is left alone.
use crate::open_files::Locked;
use anyhow::{ensure, Context, Result};
use std::{
    fs::{self, File, Metadata, Permissions},
    io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

// These tools keep user-owned files too, and expect to replace them themselves.
const MANAGERS: [&str; 8] = [
    "Cellar",
    "Caskroom",
    ".linuxbrew",
    ".cargo",
    ".asdf",
    "mise",
    ".nix-profile",
    "nix",
];

#[derive(Clone, Debug)]
pub struct UserInstall {
    path: PathBuf,
    file: (u64, u64),
    uid: u32,
}

fn identity(file: &Metadata) -> (u64, u64) {
    (file.dev(), file.ino())
}

impl UserInstall {
    /// Look this up before any update. Once replaced, a running executable no
    /// longer has a path of its own.
    pub fn current(name: &str) -> Option<Self> {
        let path = std::env::current_exe().ok()?.canonicalize().ok()?;
        let uid = rustix::process::geteuid().as_raw();
        let managed = path
            .components()
            .any(|part| MANAGERS.iter().any(|name| part.as_os_str() == *name));
        if uid == 0 || managed || path.file_name()? != name {
            return None;
        }
        Self::at(&path, uid)
    }

    fn at(path: &Path, uid: u32) -> Option<Self> {
        let install = Self {
            path: path.into(),
            file: identity(&fs::symlink_metadata(path).ok()?),
            uid,
        };
        install.replaceable().then_some(install)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Anyone who can write to the folder can already replace the program, so
    /// a private group is fine. A folder open to every account is not.
    fn replaceable(&self) -> bool {
        let Some(dir) = self.path.parent() else {
            return false;
        };
        let (Ok(app), Ok(folder)) = (fs::symlink_metadata(&self.path), fs::symlink_metadata(dir))
        else {
            return false;
        };
        app.is_file()
            && identity(&app) == self.file
            && app.nlink() == 1
            && app.uid() == self.uid
            && app.mode() & 0o6002 == 0
            && app.mode() & 0o100 != 0
            && folder.is_dir()
            && folder.uid() == self.uid
            && folder.mode() & 0o002 == 0
            && folder.mode() & 0o300 == 0o300
    }

    /// Stage on the same filesystem, try the new file, then rename it into
    /// place. The version it replaces stays beside it under a hidden name.
    pub fn replace(&self, package: &Path, check: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
        let folder = self.path.parent().context("No installation folder")?;
        let name = self.path.file_name().context("No program name")?;
        let name = name.to_str().context("Unexpected program name")?;
        let running = Locked::new(File::open(&self.path)?)?;
        ensure!(self.replaceable());
        let mut next = tempfile::Builder::new()
            .prefix(&format!(".{name}.update-"))
            .tempfile_in(folder)?;
        io::copy(&mut File::open(package)?, &mut next)?;
        next.as_file()
            .set_permissions(Permissions::from_mode(running.metadata()?.mode() & 0o755))?;
        next.as_file().sync_all()?;
        // A file still open for writing can't be started.
        let next = next.into_temp_path();
        check(&next)?;
        ensure!(self.replaceable());
        let saved = folder.join(format!(".{name}.saved-{}", uuid::Uuid::new_v4()));
        fs::hard_link(&self.path, &saved)?;
        if let Err(error) = next.persist(&self.path) {
            let _ = fs::remove_file(saved);
            return Err(error.into());
        }
        // The new version is in place. Replace the previous backup only now.
        let _ = fs::rename(saved, folder.join(format!(".{name}.previous")));
        let _ = File::open(folder).and_then(|dir| dir.sync_all());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(path: &Path, mode: u32) {
        fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    fn installed(dir: &Path) -> (PathBuf, u32) {
        mode(dir, 0o755);
        let app = dir.join("nutriterm");
        fs::write(&app, b"one").unwrap();
        mode(&app, 0o755);
        let uid = fs::metadata(&app).unwrap().uid();
        (app, uid)
    }

    fn contents(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn replaces_in_place_and_keeps_only_the_previous_version() {
        let dir = tempfile::tempdir().unwrap();
        let (app, uid) = installed(dir.path());
        mode(&app, 0o750);
        let package = tempfile::NamedTempFile::new().unwrap();
        for (next, previous) in [("two", "one"), ("three", "two")] {
            fs::write(package.path(), next).unwrap();
            let install = UserInstall::at(&app, uid).unwrap();
            install
                .replace(package.path(), |staged| {
                    assert_eq!(fs::read_to_string(staged)?, next);
                    assert_eq!(fs::read_to_string(&app)?, previous, "not replaced yet");
                    Ok(())
                })
                .unwrap();
            assert_eq!(fs::read_to_string(&app).unwrap(), next);
            assert_eq!(fs::metadata(&app).unwrap().mode() & 0o777, 0o750);
            assert_eq!(contents(dir.path()), [".nutriterm.previous", "nutriterm"]);
            let saved = dir.path().join(".nutriterm.previous");
            assert_eq!(fs::read_to_string(saved).unwrap(), previous);
            // The process that installed it can't install over the result.
            assert!(install.replace(package.path(), |_| Ok(())).is_err());
        }
    }

    #[test]
    fn a_version_that_does_not_start_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (app, uid) = installed(dir.path());
        let package = tempfile::NamedTempFile::new().unwrap();
        fs::write(package.path(), "two").unwrap();
        let install = UserInstall::at(&app, uid).unwrap();
        assert!(install
            .replace(package.path(), |_| anyhow::bail!("needs a newer system"))
            .is_err());
        assert_eq!(fs::read_to_string(&app).unwrap(), "one");
        assert_eq!(contents(dir.path()), ["nutriterm"]);
    }

    #[test]
    fn a_second_installer_waits_for_nothing_and_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (app, uid) = installed(dir.path());
        let package = tempfile::NamedTempFile::new().unwrap();
        fs::write(package.path(), "two").unwrap();
        let install = UserInstall::at(&app, uid).unwrap();
        let other = File::open(&app).unwrap();
        other.try_lock().unwrap();
        assert!(install.replace(package.path(), |_| Ok(())).is_err());
        assert_eq!(fs::read_to_string(&app).unwrap(), "one");
    }

    #[test]
    fn leaves_shared_linked_and_other_accounts_files_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (app, uid) = installed(dir.path());
        assert!(UserInstall::at(&app, uid).is_some());
        assert!(UserInstall::at(&app, uid.wrapping_add(1)).is_none());
        // Ubuntu gives each account a private group and a group-writable umask.
        mode(dir.path(), 0o775);
        assert!(UserInstall::at(&app, uid).is_some());
        mode(dir.path(), 0o777);
        assert!(UserInstall::at(&app, uid).is_none());
        mode(dir.path(), 0o755);
        for shared in [0o757, 0o4755, 0o644] {
            mode(&app, shared);
            assert!(UserInstall::at(&app, uid).is_none(), "{shared:o}");
        }
        mode(&app, 0o755);
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&app, &link).unwrap();
        assert!(UserInstall::at(&link, uid).is_none());
        fs::hard_link(&app, dir.path().join("second")).unwrap();
        assert!(UserInstall::at(&app, uid).is_none());
    }
}
