//! What a problem report needs to know about this copy. Nothing comes from the
//! diary, its settings or the server's address, and a path is never repeated.
use crate::connection;
use serde::Serialize;
use std::path::Path;

// Release builds name their download. Each program has its own variable.
const CHANNEL: Option<&str> = match option_env!("NUTRITERM_TERMINAL_UPDATE_CHANNEL") {
    None => match option_env!("NUTRITERM_UPDATE_CHANNEL") {
        None => option_env!("NUTRITERM_SERVER_UPDATE_CHANNEL"),
        desktop => desktop,
    },
    terminal => terminal,
};

#[derive(Serialize)]
pub struct Details {
    pub build: String,
    pub system: String,
    /// Missing when the connection file can't be read.
    pub sync: Option<bool>,
}

impl Details {
    pub fn read(dir: &Path) -> Self {
        let container = ["/.dockerenv", "/run/.containerenv"];
        let container = container.iter().any(|file| Path::new(file).exists());
        let build = std::env::current_exe()
            .and_then(|path| path.canonicalize())
            .map_or("unknown", |path| package(&path, container));
        let system = system().unwrap_or_else(|| std::env::consts::OS.into());
        Self {
            build: [Some(build), CHANNEL]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · "),
            system: format!("{system} · {}", std::env::consts::ARCH),
            sync: connection::pairing_info(dir)
                .ok()
                .map(|(server, _)| server.is_some()),
        }
    }

    /// The terminal's own report. The page adds its window in the same form.
    pub fn text(&self, (width, height): (u16, u16), theme: &str) -> String {
        let sync = match self.sync {
            Some(true) => "set up",
            Some(false) => "not set up",
            None => "unknown",
        };
        format!(
            "Nutriterm {} · terminal\nBuild: {}\nSystem: {}\nScreen: {width} × {height}\nTheme: {theme}\nSync: {sync}",
            env!("CARGO_PKG_VERSION"),
            self.build,
            self.system,
        )
    }
}

/// Where a program sits says what installed it. Only these words are shown.
fn package(exe: &Path, container: bool) -> &'static str {
    let within = |name: &str| exe.components().any(|part| part.as_os_str() == name);
    if cfg!(debug_assertions) {
        "development"
    } else if container {
        "container"
    } else if within("Cellar") || within("Caskroom") {
        "Homebrew"
    } else if exe.starts_with("/nix") {
        "Nix"
    } else if within("scoop") {
        "Scoop"
    } else if within(".cargo") {
        "cargo install"
    } else if exe.starts_with("/usr/bin") {
        "system package"
    } else if CHANNEL.is_some() {
        "download"
    } else {
        "built from source"
    }
}

#[cfg(target_os = "linux")]
fn system() -> Option<String> {
    let text = std::fs::read_to_string("/etc/os-release")
        .or_else(|_| std::fs::read_to_string("/usr/lib/os-release"));
    release_name(&text.ok()?)
}

#[cfg(any(target_os = "linux", test))]
fn release_name(text: &str) -> Option<String> {
    let value = |key: &str| {
        let value = text.lines().find_map(|line| line.strip_prefix(key))?;
        Some(value.trim().trim_matches(['"', '\'']))
    };
    let name = value("NAME=")?;
    let version = value("VERSION_ID=").unwrap_or_default();
    Some(format!("{name} {version}").trim().into())
}

#[cfg(target_os = "macos")]
fn system() -> Option<String> {
    let file = "/System/Library/CoreServices/SystemVersion.plist";
    mac_version(&std::fs::read_to_string(file).ok()?)
}

#[cfg(any(target_os = "macos", test))]
fn mac_version(plist: &str) -> Option<String> {
    let (_, rest) = plist.split_once("<key>ProductVersion</key>")?;
    let (_, rest) = rest.split_once("<string>")?;
    Some(format!("macOS {}", rest.split_once("</string>")?.0))
}

#[cfg(windows)]
fn system() -> Option<String> {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: The structure is ours, and its first field holds its size.
    let status = unsafe { RtlGetVersion(&mut info) };
    // Windows 11 still calls itself version 10. Its builds start at 22000.
    let name = if info.dwBuildNumber >= 22000 {
        11
    } else {
        info.dwMajorVersion
    };
    (status == 0).then(|| format!("Windows {name} (build {})", info.dwBuildNumber))
}

/// Asks the terminal itself to fill the clipboard, which also works over SSH.
pub fn clipboard_sequence(text: &str) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut code = String::from("\x1b]52;c;");
    for chunk in text.as_bytes().chunks(3) {
        let byte = |i: usize| u32::from(chunk.get(i).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            let digit = DIGITS[(bits >> (18 - 6 * i)) as usize & 63];
            code.push(if i <= chunk.len() { digit.into() } else { '=' });
        }
    }
    code + "\x07"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_hold_nothing_personal() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path().join("home/zelda.fitzgerald/diary");
        std::fs::create_dir_all(&dir)?;
        let db = crate::db::Database::open(Some(&dir))?;
        crate::desktop::initialize(&db)?;
        db.set_setting("private_note", "Marzipan")?;
        db.conn().execute_batch(
            "INSERT INTO daily_notes(date,note,updated_at) VALUES('2026-03-04','Marzipan','2026-03-04');
             INSERT INTO foods(id,description,is_custom) VALUES(999,'Marzipan',1);",
        )?;
        let details = Details::read(&dir);
        assert_eq!(details.sync, Some(false));
        let token = "ab12cd34".repeat(8);
        connection::connect_with_token(&dir, "https://diary.zelda.example", &token)?;
        let details = Details::read(&dir);
        assert_eq!(details.sync, Some(true));
        let page = serde_json::to_value(&details)?;
        let text = details.text((120, 40), "nord");
        // Exactly these fields, so anything added has to be judged here too.
        let keys: Vec<_> = page.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["build", "sync", "system"]);
        assert_eq!(page["sync"], true);
        let labels: Vec<_> = text
            .lines()
            .map(|line| line.split([' ', ':']).next().unwrap())
            .collect();
        assert_eq!(
            labels,
            ["Nutriterm", "Build", "System", "Screen", "Theme", "Sync"]
        );
        assert!(text.contains("Screen: 120 × 40\nTheme: nord\nSync: set up"));
        let mut secrets = vec![
            "zelda",
            "Marzipan",
            "2026-03-04",
            "https",
            "example",
            &token[..8],
        ];
        let exe = std::env::current_exe()?;
        let pairing = connection::pairing_id(&dir)?.unwrap();
        let folder = exe.parent().unwrap().to_string_lossy();
        let user = std::env::var("USER").unwrap_or_default();
        secrets.extend([pairing.as_str(), &folder]);
        // A short account name can be part of an ordinary word.
        secrets.extend((user.len() > 5).then_some(user.as_str()));
        for secret in secrets {
            assert!(
                !format!("{text}{page}").contains(secret),
                "{secret}: {text}"
            );
        }
        std::fs::write(dir.join("sync.json"), "{")?;
        assert!(Details::read(&dir)
            .text((80, 24), "nord")
            .ends_with("Sync: unknown"));
        Ok(())
    }

    #[test]
    fn system_names_keep_only_the_name_and_version() {
        let fedora = "NAME=\"Fedora Linux\"\nVERSION=\"44 (Sway)\"\nVERSION_ID=44\nHOME_URL=x\n";
        assert_eq!(release_name(fedora).as_deref(), Some("Fedora Linux 44"));
        assert_eq!(
            release_name("ID=arch\nNAME='Arch Linux'\n").as_deref(),
            Some("Arch Linux")
        );
        assert_eq!(release_name("ID=arch\n"), None);
        let mac = "<key>ProductName</key>\n<string>macOS</string>\n<key>ProductVersion</key>\n<string>15.6.1</string>";
        assert_eq!(mac_version(mac).as_deref(), Some("macOS 15.6.1"));
        assert!(system().is_some_and(|name| name.len() < 80));
    }

    #[test]
    fn the_clipboard_gets_standard_base64() {
        for (text, code) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("a · ×", "YSDCtyDDlw=="),
        ] {
            assert_eq!(clipboard_sequence(text), format!("\x1b]52;c;{code}\x07"));
        }
    }
}
