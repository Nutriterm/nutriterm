//! Device preferences live outside the diary, backups and sync. A browser
//! configures the web host, so several tabs share one daily allowance.
use crate::open_files::Locked;
use crate::release_check::{self, Release};
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub enum Client {
    Desktop,
    Web,
}

#[derive(Default, Deserialize, Serialize)]
struct Preference {
    enabled: bool,
    attempted: u64,
}

impl Preference {
    fn read(path: &Path) -> Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        ensure!(file.metadata()?.is_file() && file.metadata()?.len() <= 1024);
        Ok(serde_json::from_reader(file.take(1024))?)
    }

    fn save(&self, path: &Path) -> Result<()> {
        let staging = path.with_extension(uuid::Uuid::new_v4().to_string());
        let mut file = File::create_new(&staging)?;
        let result = file
            .write_all(&serde_json::to_vec(self)?)
            .and_then(|_| fs::rename(&staging, path));
        if result.is_err() {
            let _ = fs::remove_file(staging);
        }
        Ok(result?)
    }

    fn due(&self, now: u64) -> bool {
        self.enabled && now.saturating_sub(self.attempted) >= 86400
    }
}

impl Client {
    pub fn call(&self, dir: &Path, method: &str, args: &Value) -> Result<Value> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        self.run(dir, method, args, now, release_check::check)
            .map_err(|_| anyhow::anyhow!("Could not complete the update request."))
    }

    fn run(
        &self,
        dir: &Path,
        method: &str,
        args: &Value,
        now: u64,
        check: impl FnOnce() -> Result<Release>,
    ) -> Result<Value> {
        let path = dir.join(match self {
            Self::Desktop => "desktop-updates.json",
            Self::Web => "web-updates.json",
        });
        if method == "updateStatus" {
            let pref = Preference::read(&path)?;
            return Ok(json!({"enabled": pref.enabled, "due": pref.due(now)}));
        }
        // Never hold a diary or sync lock while contacting GitHub. Claim
        // the attempt before doing I/O so offline launches also back off.
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))?;
        let lock = Locked::new(file)?;
        match method {
            "setUpdateChecks" => {
                let enabled = serde_json::from_value::<bool>(args[0].clone())?;
                let attempted = Preference::read(&path).unwrap_or_default().attempted;
                Preference { enabled, attempted }.save(&path)?;
                Ok(json!(enabled))
            }
            "checkUpdates" => {
                let manual = args == &json!(["manual"]);
                ensure!(manual || args == &json!(["automatic"]));
                let mut pref = Preference::read(&path).unwrap_or_default();
                if !manual && !pref.due(now) {
                    return Ok(Value::Null);
                }
                pref.attempted = now;
                if let Err(error) = pref.save(&path) {
                    if !manual {
                        return Err(error);
                    }
                }
                drop(lock);
                Ok(serde_json::to_value(check()?)?)
            }
            _ => bail!("Unknown update action"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_opted_in_clients_check_once_per_day_even_when_offline() -> Result<()> {
        use Client::{Desktop, Web};
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let now = 100_000;
        let auto = json!(["automatic"]);
        let offline = || bail!("offline");
        let never = || panic!("unexpected release lookup");
        let manual = || {
            Ok(Release {
                version: "2.0.0".into(),
                newer: true,
            })
        };
        let toggle = |on: bool| Web.run(dir, "setUpdateChecks", &json!([on]), now, never);
        assert_eq!(Web.call(dir, "updateStatus", &json!([]))?["enabled"], false);
        assert_eq!(fs::read_dir(dir)?.count(), 0);
        assert!(Web.run(dir, "checkUpdates", &auto, now, never)?.is_null());
        let click = json!(["manual"]);
        assert_eq!(
            Web.run(dir, "checkUpdates", &click, 1, manual)?["newer"],
            true
        );
        assert_eq!(toggle(true)?, true);
        Desktop.run(dir, "checkUpdates", &auto, now, never)?;
        assert!(Web.run(dir, "checkUpdates", &auto, now, offline).is_err());
        Web.run(dir, "checkUpdates", &auto, now + 86399, never)?;
        assert!(Web.run(dir, "checkUpdates", &auto, now + 86400, manual)?["newer"] == true);
        Web.run(dir, "checkUpdates", &click, now + 86401, manual)?;
        toggle(false)?;
        Web.run(dir, "checkUpdates", &auto, now + 200000, never)?;
        fs::write(dir.join("web-updates.json"), b"broken")?;
        Web.run(dir, "checkUpdates", &auto, now, never)?;
        Web.run(dir, "checkUpdates", &click, now, manual)?;
        Ok(())
    }
}
