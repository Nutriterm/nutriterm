//! Browser credentials have no authority over the sync service. The browser
//! access file is read once. Only bounded, ephemeral sessions reach the API.
use anyhow::{ensure, Context, Result};
use axum::http::HeaderMap;
use nutriterm::db::Database;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;

const PREFIX: &str = "nutriterm-web-v1:";
const LIFE: Duration = Duration::from_secs(12 * 60 * 60);
const LIMIT: usize = 16;
// Undo is a TEMP table on the SQLite connection. Give each sign-in its
// own connection so a second browser never undoes the first one's edit.
pub type Session = Arc<Mutex<Option<Database>>>;

pub fn random_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("OS random source unavailable."))?;
    Ok(bytes.iter().map(|n| format!("{n:02x}")).collect())
}

pub fn keygen(path: &Path) -> Result<()> {
    let secret = random_token()?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options
        .open(path)
        .context("Choose an unused key filename.")?;
    writeln!(output, "{PREFIX}{secret}")?;
    output.sync_all()?;
    Ok(())
}

struct Tab {
    expires: Instant,
    used: Instant,
    diary: Session,
}

pub struct Access {
    key: String,
    sessions: Mutex<HashMap<String, Tab>>,
}

impl Access {
    pub fn read(path: &Path) -> Result<Self> {
        let input = File::open(path).context("Cannot open the browser access file.")?;
        let meta = input.metadata()?;
        ensure!(
            meta.is_file() && meta.len() < 128,
            "Invalid browser access file."
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                meta.permissions().mode() & 0o077 == 0,
                "Restrict browser key permissions to the owner."
            );
        }
        let mut key = String::new();
        input.take(128).read_to_string(&mut key)?;
        let key = key.trim();
        ensure!(
            key.strip_prefix(PREFIX)
                .is_some_and(|raw| raw.len() == 64 && raw.bytes().all(|c| c.is_ascii_hexdigit())),
            "Choose a browser key made with keygen."
        );
        Ok(Self {
            key: key.to_owned(),
            sessions: Mutex::new(HashMap::new()),
        })
    }

    pub fn unlock(&self, candidate: &str) -> Option<String> {
        if !bool::from(self.key.as_bytes().ct_eq(candidate.as_bytes())) {
            return None;
        }
        let mut sessions = self.sessions.lock().ok()?;
        let now = Instant::now();
        sessions.retain(|_, tab| tab.expires > now);
        if sessions.len() >= LIMIT {
            // Make room without locking a tab someone is still using.
            let idle = sessions.iter().min_by_key(|(_, tab)| tab.used)?.0.clone();
            sessions.remove(&idle);
        }
        let session = random_token().ok()?;
        let tab = Tab {
            expires: now + LIFE,
            used: now,
            diary: Session::default(),
        };
        sessions.insert(session.clone(), tab);
        Some(session)
    }

    /// What a page knows a diary by. Another key or diary has another name.
    pub fn name(&self, diary: &str) -> String {
        format!("{:x}", Sha256::digest(format!("{}/{diary}", self.key)))
    }

    pub fn authorized(&self, headers: &HeaderMap, lock: bool) -> Option<Session> {
        let value = headers
            .get("authorization")
            .and_then(|header| header.to_str().ok())
            .and_then(|header| header.strip_prefix("Bearer "))?;
        let mut sessions = self.sessions.lock().ok()?;
        let now = Instant::now();
        let session = sessions
            .get_mut(value)
            .filter(|tab| tab.expires > now)
            .map(|tab| {
                tab.used = now;
                tab.diary.clone()
            });
        if lock || session.is_none() {
            sessions.remove(value);
        }
        session
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_key_and_session_lifecycles_are_separate() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("browser.key");
        keygen(&path)?;
        assert!(keygen(&path).is_err());
        let access = Access::read(&path)?;
        let key = std::fs::read_to_string(&path)?;
        let mut headers = HeaderMap::new();
        assert!(access.unlock("other").is_none());
        assert!(access.authorized(&headers, false).is_none());
        let value = access.unlock(key.trim()).unwrap();
        headers.insert("authorization", format!("Bearer {value}").parse()?);
        assert!(access.authorized(&headers, false).is_some());
        assert!(Access::read(&path)?.authorized(&headers, false).is_none());
        assert!(access.authorized(&headers, true).is_some());
        assert!(access.authorized(&headers, false).is_none());
        let value = access.unlock(key.trim()).unwrap();
        headers.insert("authorization", format!("Bearer {value}").parse()?);
        assert!(access.authorized(&headers, false).is_some());
        for tab in access.sessions.lock().unwrap().values_mut() {
            tab.expires = Instant::now();
        }
        assert!(access.authorized(&headers, false).is_none());
        Ok(())
    }

    #[test]
    fn a_page_can_tell_another_key_or_diary_apart() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let access = |file: &str| {
            let path = temp.path().join(file);
            keygen(&path)?;
            Access::read(&path)
        };
        let (mine, other) = (access("mine.key")?, access("other.key")?);
        assert_eq!(mine.name("diary"), mine.name("diary"));
        assert_ne!(mine.name("diary"), other.name("diary"));
        assert_ne!(mine.name("diary"), mine.name("other diary"));
        Ok(())
    }

    #[test]
    fn a_new_sign_in_replaces_the_tab_idle_for_longest() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("browser.key");
        keygen(&path)?;
        let access = Access::read(&path)?;
        let key = std::fs::read_to_string(&path)?;
        let sign_in = || access.unlock(key.trim()).unwrap();
        let open = |tab: &String| {
            let mut headers = HeaderMap::new();
            headers.insert("authorization", format!("Bearer {tab}").parse().unwrap());
            access.authorized(&headers, false).is_some()
        };
        let tabs: Vec<_> = (0..LIMIT).map(|_| sign_in()).collect();
        // The first tab to sign in is the one in use.
        assert!(open(&tabs[0]));
        let extra = sign_in();
        assert_eq!(access.sessions.lock().unwrap().len(), LIMIT);
        assert!(!open(&tabs[1]), "the idle tab made room");
        for tab in tabs.iter().filter(|tab| **tab != tabs[1]).chain([&extra]) {
            assert!(open(tab));
        }
        Ok(())
    }
}
