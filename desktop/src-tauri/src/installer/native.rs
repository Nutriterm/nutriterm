//! Native handoff for direct distribution builds. The caller has already
//! verified the signed manifest, release version, filename, size and digest.
use anyhow::{ensure, Context, Result};
use std::{path::Path, process::Command, sync::OnceLock};

pub(super) fn supported() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        std::env::current_exe()
            .is_ok_and(|exe| platform::installed(&exe) && platform::verified(&exe))
    })
}

pub(super) fn install(package: &Path, version: &str) -> Result<&'static str> {
    let exe = std::env::current_exe()?;
    ensure!(
        platform::installed(&exe),
        "Use the installer from the release page for this copy of Nutriterm."
    );
    ensure!(
        package.is_absolute() && package.symlink_metadata()?.is_file(),
        "Expected a downloaded installer file."
    );
    platform::install(&exe, package, version)
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::{
        ffi::CString,
        fs,
        os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    };

    const BUNDLE_ID: &str = "com.richlylabs.nutriterm.local";
    const EXECUTABLE: &str = "Contents/MacOS/nutriterm-desktop";

    pub(super) fn installed(exe: &Path) -> bool {
        cfg!(target_arch = "aarch64")
            && exe.ends_with("Applications/Nutriterm.app/Contents/MacOS/nutriterm-desktop")
    }

    fn check_bundle(app: &Path, version: &str) -> Result<()> {
        let plist = app.join("Contents/Info.plist");
        ensure!(
            app.symlink_metadata()?.is_dir()
                && plist.symlink_metadata()?.is_file()
                && app.join(EXECUTABLE).symlink_metadata()?.is_file(),
            "Expected a Nutriterm app bundle."
        );
        for (key, expected) in [
            ("CFBundleIdentifier", BUNDLE_ID),
            ("CFBundleExecutable", "nutriterm-desktop"),
            ("CFBundleShortVersionString", version),
        ] {
            let output = Command::new("/usr/libexec/PlistBuddy")
                .args(["-c", &format!("Print :{key}")])
                .arg(&plist)
                .output()?;
            ensure!(
                output.status.success() && String::from_utf8(output.stdout)?.trim_end() == expected,
                "The Nutriterm bundle has an unexpected {key}."
            );
        }
        Ok(())
    }

    fn team_id(details: &str) -> Result<&str> {
        details
            .lines()
            .find_map(|s| s.strip_prefix("TeamIdentifier="))
            .filter(|s| {
                s.len() == 10
                    && s.bytes()
                        .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
            })
            .context("Expected a signed Developer ID application.")
    }

    fn verify_app(app: &Path, team: &str) -> Result<()> {
        // Check nested signatures separately. An embedded framework may have
        // a different identifier from the executable that contains it.
        let integrity = Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict", "--deep"])
            .arg(app)
            .output()?;
        ensure!(integrity.status.success(), "App signature check failed.");
        let requirement = format!(
            r#"-R=anchor apple generic and identifier "{BUNDLE_ID}" and certificate leaf[subject.OU] = "{team}" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate 1[field.1.2.840.113635.100.6.2.6] exists and notarized"#
        );
        let identity = Command::new("/usr/bin/codesign")
            .arg("--verify")
            .arg(requirement)
            .arg(app)
            .output()?;
        ensure!(
            identity.status.success(),
            "Could not verify the Nutriterm publisher and Apple notarization."
        );
        Ok(())
    }

    fn exchange(current: &Path, new: &Path) -> Result<()> {
        let current = CString::new(current.as_os_str().as_bytes())?;
        let new = CString::new(new.as_os_str().as_bytes())?;
        // SAFETY: both C strings live through the call. RENAME_SWAP exchanges
        // the directories atomically or leaves both where they were.
        if unsafe { libc::renamex_np(current.as_ptr(), new.as_ptr(), libc::RENAME_SWAP) } != 0 {
            return Err(std::io::Error::last_os_error()).context("Could not replace Nutriterm.");
        }
        Ok(())
    }

    fn current_app(exe: &Path) -> Result<(&Path, String)> {
        let app = exe.ancestors().nth(3).context("Missing app bundle.")?;
        check_bundle(app, env!("CARGO_PKG_VERSION"))?;
        let details = Command::new("/usr/bin/codesign")
            .args(["--display", "--verbose=4"])
            .arg(app)
            .output()?;
        ensure!(
            details.status.success(),
            "Unable to identify the publisher."
        );
        let details = String::from_utf8(details.stderr)?;
        let team = team_id(&details)?;
        verify_app(app, team)?;
        Ok((app, team.to_owned()))
    }

    pub(super) fn verified(exe: &Path) -> bool {
        current_app(exe).is_ok()
    }

    pub(super) fn install(exe: &Path, package: &Path, version: &str) -> Result<&'static str> {
        let (app, team) = current_app(exe)?;
        let stage = tempfile::Builder::new()
            .prefix(".Nutriterm-previous-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(app.parent().context("Missing Applications folder.")?)
            .context("Unable to write to Applications. Install the update manually.")?;
        let unpack = Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .arg(package)
            .arg(stage.path())
            .output()?;
        ensure!(unpack.status.success(), "Could not extract the app.");
        let candidate = stage.path().join("Nutriterm.app");
        check_bundle(&candidate, version)?;
        let assessment = Command::new("/usr/sbin/spctl")
            .args(["--assess", "--type", "execute"])
            .arg(&candidate)
            .output()?;
        ensure!(
            assessment.status.success(),
            "macOS did not approve this update."
        );
        verify_app(&candidate, &team)?;
        exchange(app, &candidate)?;
        // The running version now lives in this hidden sibling folder.
        let _previous = stage.keep();
        Ok("installed")
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn requires_installed_bundle_and_real_team() {
            let exe = "Nutriterm.app/Contents/MacOS/nutriterm-desktop";
            assert!(!installed(&Path::new("/Volumes/Disk").join(exe)));
            assert!(!installed(&Path::new("/Users/test/Downloads").join(exe)));
            assert_eq!(
                installed(&Path::new("/Applications").join(exe)),
                cfg!(target_arch = "aarch64")
            );
            assert!(team_id("TeamIdentifier=not set").is_err());
            assert!(team_id("TeamIdentifier=ABCDE\"1234").is_err());
            assert_eq!(
                team_id("TeamIdentifier=ABCDE12345\n").unwrap(),
                "ABCDE12345"
            );
        }

        #[test]
        fn extracted_bundle_must_match_the_manifest() -> Result<()> {
            let folder = tempfile::tempdir()?;
            let app = folder.path().join("Nutriterm.app");
            fs::create_dir_all(app.join("Contents/MacOS"))?;
            fs::write(app.join(EXECUTABLE), b"not signed")?;
            let plist = app.join("Contents/Info.plist");
            let xml = format!(
                r#"<plist version="1.0"><dict>
                    <key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>
                    <key>CFBundleExecutable</key><string>nutriterm-desktop</string>
                    <key>CFBundleShortVersionString</key><string>2.1.0</string>
                </dict></plist>"#
            );
            fs::write(&plist, &xml)?;
            check_bundle(&app, "2.1.0")?;
            assert!(verify_app(&app, "ABCDE12345").is_err());
            assert!(!verified(&app.join(EXECUTABLE)));
            assert!(check_bundle(&app, "2.1.1").is_err());
            fs::write(&plist, xml.replace(BUNDLE_ID, "com.example.app"))?;
            assert!(check_bundle(&app, "2.1.0").is_err());
            Ok(())
        }

        #[test]
        fn exchange_is_atomic_and_preserves_previous_copy() -> Result<()> {
            let folder = tempfile::tempdir()?;
            let old = folder.path().join("Nutriterm.app");
            let new = folder.path().join("Staged.app");
            fs::create_dir(&old)?;
            fs::write(old.join("name"), "old")?;
            assert!(exchange(&old, &new).is_err());
            assert_eq!(fs::read_to_string(old.join("name"))?, "old");
            fs::create_dir(&new)?;
            fs::write(new.join("name"), "new")?;
            exchange(&old, &new)?;
            assert_eq!(fs::read_to_string(old.join("name"))?, "new");
            assert_eq!(fs::read_to_string(new.join("name"))?, "old");
            Ok(())
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        ffi::OsString,
        fs,
        os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, process::CommandExt},
        path::PathBuf,
    };

    fn powershell() -> Option<PathBuf> {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
        }
        let mut buf = [0u16; 1024];
        // SAFETY: the size is in UTF-16 units and matches the writable buffer.
        let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if len == 0 || len >= buf.len() {
            return None;
        }
        let system = PathBuf::from(OsString::from_wide(&buf[..len]));
        Some(system.join(r"WindowsPowerShell\v1.0\powershell.exe"))
    }

    pub(super) fn installed(exe: &Path) -> bool {
        cfg!(target_arch = "x86_64")
            && exe.ends_with("nutriterm-desktop.exe")
            && exe.parent().is_some_and(|dir| {
                dir.join("NutritermLocal.ini").is_file() && dir.join("Uninstall.exe").is_file()
            })
            && powershell().is_some_and(|ps| ps.is_file())
    }

    // No path is interpolated into script text. Check the registered NSIS
    // installation and Authenticode publishers before starting Setup.
    const VERIFY: &str = r#"
        $ErrorActionPreference = 'Stop'
        $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\com.richlylabs.nutriterm.local'
        $dir = (Get-ItemProperty -LiteralPath $key -Name InstallLocation).InstallLocation
        if ($dir -ne [IO.Path]::GetDirectoryName($env:NUTRITERM_CURRENT)) { exit 1 }
        function Get-Publisher($path) {
            $sig = Get-AuthenticodeSignature -LiteralPath $path
            if ($sig.Status -ne 'Valid' -or $sig.SignatureType -ne 'Authenticode' -or
                !$sig.SignerCertificate.Subject) { exit 1 }
            return $sig.SignerCertificate.Subject
        }
        $publisher = Get-Publisher $env:NUTRITERM_CURRENT
        if ($env:NUTRITERM_SETUP) {
            $setup = Get-Publisher $env:NUTRITERM_SETUP
            if ($publisher -cne $setup) { exit 1 }
        }
        exit 0
    "#;

    fn verify(exe: &Path, package: Option<&Path>) -> Result<()> {
        let ps = powershell().context("Windows PowerShell is unavailable.")?;
        let system = ps.ancestors().nth(3).context("Missing system folder.")?;
        let mut command = Command::new(&ps);
        command
            .args(["-NoProfile", "-NonInteractive", "-Command", VERIFY])
            .current_dir(system)
            .env("PSModulePath", ps.with_file_name("Modules"))
            .env("NUTRITERM_CURRENT", exe)
            .env_remove("NUTRITERM_SETUP")
            .creation_flags(0x08000000); // CREATE_NO_WINDOW for verification only
        if let Some(path) = package {
            command.env("NUTRITERM_SETUP", path);
        }
        ensure!(
            command.output()?.status.success(),
            "Windows could not verify this installation and the Setup publisher."
        );
        Ok(())
    }

    pub(super) fn verified(exe: &Path) -> bool {
        verify(exe, None).is_ok()
    }

    pub(super) fn install(exe: &Path, package: &Path, _: &str) -> Result<&'static str> {
        // Deny writes and deletes while Windows checks the package and opens
        // the image. Setup shows its progress and never requests elevation.
        let _package = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(package)?;
        verify(exe, Some(package))?;
        let mut setup = Command::new(package);
        setup.arg("/UPDATE");
        // A window opened with its own --data-dir can't be reopened by Setup,
        // which would start the default diary instead.
        if std::env::args_os().len() == 1 {
            setup.arg("/REOPEN");
        }
        setup
            .current_dir(package.parent().context("Missing Setup folder.")?)
            .spawn()
            .context("Windows could not start Nutriterm Setup.")?;
        Ok("started")
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn portable_executable_is_not_an_installation() -> Result<()> {
            let root = tempfile::tempdir()?;
            let exe = root.path().join("nutriterm-desktop.exe");
            fs::write(&exe, b"portable")?;
            assert!(!installed(&exe));
            fs::write(root.path().join("NutritermLocal.ini"), b"[app]")?;
            assert!(!installed(&exe));
            Ok(())
        }
    }
}
