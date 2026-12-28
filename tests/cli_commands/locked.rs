//! Taking away the right to write, the way each system does it. The library's
//! own tests use this too.
use std::path::Path;

/// Let nobody change this file or add one to this folder, or allow it again.
pub fn set_locked(path: &Path, locked: bool) {
    #[cfg(windows)]
    if path.is_dir() {
        // Everyone, by number: the name is translated.
        let rule = match locked {
            true => ["/deny", "*S-1-1-0:(WD,AD)"],
            false => ["/remove:d", "*S-1-1-0"],
        };
        let done = std::process::Command::new("icacls")
            .arg(path)
            .args(rule)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
        return;
    }
    let mut permissions = std::fs::metadata(path).unwrap().permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let all = if path.is_dir() { 0o700 } else { 0o600 };
        permissions.set_mode(if locked { all & 0o500 } else { all });
    }
    #[cfg(windows)]
    permissions.set_readonly(locked);
    std::fs::set_permissions(path, permissions).unwrap();
}
