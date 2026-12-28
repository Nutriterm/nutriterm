use anyhow::{bail, ensure, Context, Result};
use nutriterm::user_install::UserInstall;
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::Path,
    process::{Command, Stdio},
};

const SYSTEM_APP: &str = "/usr/bin/nutriterm-desktop";
const PKEXEC: &str = "/usr/bin/pkexec";
const APT: &str = "/usr/bin/apt-get";
const DNF: &str = "/usr/bin/dnf";

fn owns_package(tool: &str, args: &[&str], name: &str) -> bool {
    Command::new(tool)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .is_ok_and(|r| r.status.success() && r.stdout.trim_ascii() == name.as_bytes())
}

fn same_executable(exe: &Path, running: &Path) -> bool {
    let (Ok(file), Ok(live)) = (fs::symlink_metadata(exe), fs::metadata(running)) else {
        return false;
    };
    file.is_file() && (file.dev(), file.ino()) == (live.dev(), live.ino())
}

fn portable() -> Option<UserInstall> {
    UserInstall::current("nutriterm-desktop")
}

pub(super) fn target(channel: &str) -> Option<&'static str> {
    let exe = std::env::current_exe().ok()?;
    let uid = fs::metadata("/proc/self").ok()?.uid();
    if uid == 0 || !same_executable(&exe, Path::new("/proc/self/exe")) {
        return None;
    }
    if channel == "linux-x64-portable" {
        return portable().map(|_| "linux-x64-portable");
    }
    if channel != "linux-x64-package"
        || exe != Path::new(SYSTEM_APP)
        || !Path::new(PKEXEC).is_file()
    {
        return None;
    }
    if Path::new(APT).is_file()
        && owns_package(
            "/usr/bin/dpkg-query",
            &["-S", SYSTEM_APP],
            "nutriterm-desktop: /usr/bin/nutriterm-desktop",
        )
    {
        return Some("linux-x64-deb");
    }
    if Path::new(DNF).is_file()
        && owns_package(
            "/usr/bin/rpm",
            &["-qf", "--qf", "%{NAME}", SYSTEM_APP],
            "nutriterm-desktop",
        )
    {
        return Some("linux-x64-rpm");
    }
    None
}

// Execute only the system package manager via a graphical system prompt.
// A missing agent or cancelled prompt is a failure, never a password fallback.
fn manager(package: &Path, platform: &str) -> Result<Command> {
    ensure!(package.is_absolute());
    let mut cmd = Command::new(PKEXEC);
    cmd.arg("--disable-internal-agent");
    match platform {
        "linux-x64-deb" => cmd.args([APT, "--yes", "--no-remove", "--only-upgrade", "install"]),
        "linux-x64-rpm" => cmd.args([DNF, "--assumeyes", "--disablerepo=*", "upgrade"]),
        _ => bail!("Unrecognized package"),
    };
    cmd.arg(package)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(cmd)
}

fn version_matches(platform: &str, version: &str, output: &[u8]) -> bool {
    let expected = match platform {
        "linux-x64-deb" => format!("install ok installed {version}"),
        "linux-x64-rpm" => format!("{version}-1.x86_64"),
        _ => return false,
    };
    output.trim_ascii() == expected.as_bytes()
}

fn verify_installed(platform: &str, version: &str) -> Result<()> {
    let (tool, args) = match platform {
        "linux-x64-deb" => (
            "/usr/bin/dpkg-query",
            ["-W", "-f=${Status} ${Version}", "nutriterm-desktop"].as_slice(),
        ),
        "linux-x64-rpm" => (
            "/usr/bin/rpm",
            [
                "-q",
                "--qf",
                "%{VERSION}-%{RELEASE}.%{ARCH}",
                "nutriterm-desktop",
            ]
            .as_slice(),
        ),
        _ => bail!("Unrecognized package"),
    };
    let output = Command::new(tool).args(args).env("LC_ALL", "C").output()?;
    ensure!(output.status.success() && version_matches(platform, version, &output.stdout));
    let app = Path::new(SYSTEM_APP);
    ensure!(app.is_file() && !same_executable(app, Path::new("/proc/self/exe")));
    Ok(())
}

pub(super) fn install(package: &Path, platform: &str, version: &str) -> Result<&'static str> {
    if platform == "linux-x64-portable" {
        portable()
            .context("Managed installation")?
            .replace(package, |_| Ok(()))?;
    } else {
        ensure!(manager(&package.canonicalize()?, platform)?
            .status()?
            .success());
        verify_installed(platform, version)?;
    }
    Ok("installed")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_successful_no_op_or_incomplete_upgrade_is_not_an_install() {
        assert!(version_matches(
            "linux-x64-deb",
            "1.0.1",
            b"install ok installed 1.0.1"
        ));
        assert!(!version_matches(
            "linux-x64-deb",
            "1.0.1",
            b"install ok installed 1.0.0"
        ));
        assert!(!version_matches(
            "linux-x64-deb",
            "1.0.1",
            b"install ok unpacked 1.0.1"
        ));
        assert!(version_matches("linux-x64-rpm", "1.0.1", b"1.0.1-1.x86_64"));
        assert!(!version_matches(
            "linux-x64-rpm",
            "1.0.1",
            b"1.0.0-1.x86_64"
        ));
    }
    #[test]
    fn package_handoff_uses_one_file_and_no_shell() {
        let path = Path::new("/tmp/test package/a.deb");
        for (target, tool) in [("linux-x64-deb", APT), ("linux-x64-rpm", DNF)] {
            let cmd = manager(path, target).unwrap();
            assert_eq!(cmd.get_program(), PKEXEC);
            assert_eq!(cmd.get_args().nth(1).unwrap(), tool);
            assert_eq!(cmd.get_args().last().unwrap(), path);
        }
        assert!(manager(path, "unknown").is_err());
        assert!(manager(Path::new("local"), "linux-x64-deb").is_err());
    }
}
