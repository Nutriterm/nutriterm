//! Direct desktop builds only. The webview may select the offered version,
//! but never a URL, local path, key, installer command or package format.
use anyhow::{ensure, Context, Result};
use nutriterm::signed_release::{Offer, Product};
use serde_json::Value;
use std::sync::Mutex;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(windows, target_os = "macos"))]
mod native;

const CHANNEL: Option<&str> = option_env!("NUTRITERM_UPDATE_CHANNEL");
const PUBLIC_KEY: Option<&str> = option_env!("NUTRITERM_UPDATE_PUBLIC_KEY");

fn target() -> Option<&'static str> {
    let channel = CHANNEL?;
    #[cfg(target_os = "linux")]
    return linux::target(channel);
    #[cfg(any(windows, target_os = "macos"))]
    return native::supported().then_some(channel);
}

fn discover(version: &str) -> Result<Offer> {
    let target = target().context("Managed installation")?;
    let key = PUBLIC_KEY.context("No update key")?;
    Offer::discover(Product::Desktop, version, target, key)
}

const STAGING: &str = "nutriterm-update-";

/// Remove what earlier updates left behind.
#[cfg(any(windows, test))]
fn forget_downloads(temp: &std::path::Path, current: &std::path::Path) {
    for entry in std::fs::read_dir(temp).into_iter().flatten().flatten() {
        let path = entry.path();
        let ours = entry.file_name().to_string_lossy().starts_with(STAGING);
        if ours && path != current && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

#[derive(Default)]
pub struct Installer {
    offered: Mutex<Option<Offer>>,
}

impl Installer {
    pub fn describe(&self, result: &mut Value) {
        let Ok(mut slot) = self.offered.try_lock() else {
            return;
        };
        *slot = None;
        if result["newer"] != true {
            return;
        }
        if let Some(offer) = result["version"].as_str().and_then(|v| discover(v).ok()) {
            result["installable"] = Value::Bool(true);
            result["everyDevice"] = Value::Bool(offer.every_device);
            *slot = Some(offer);
        }
    }

    pub fn install(&self, args: &Value, ready: impl Fn() -> bool) -> Result<Value> {
        let mut slot = self
            .offered
            .try_lock()
            .map_err(|_| anyhow::anyhow!("Busy"))?;
        let offer = slot.as_ref().context("Check first")?;
        ensure!(args == &serde_json::json!([offer.version]));
        ensure!(ready());
        // A withdrawn or superseded release must not install from an old notice.
        let latest = nutriterm::release_check::check()?;
        ensure!(latest.newer && latest.version == offer.version);
        ensure!(&discover(&offer.version)? == offer);
        let mut staging = tempfile::Builder::new();
        staging.prefix(STAGING);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            staging.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let folder = staging.tempdir()?;
        let package = folder.path().join(&offer.artifact);
        offer.download(&package)?;
        ensure!(ready() && Some(offer.target.as_str()) == target());
        #[cfg(target_os = "linux")]
        let outcome = linux::install(&package, &offer.target, &offer.version)?;
        #[cfg(any(windows, target_os = "macos"))]
        let outcome = native::install(&package, &offer.version)?;
        #[cfg(windows)]
        if outcome == "started" {
            // Setup outlives the app and can't delete itself while it runs.
            forget_downloads(&std::env::temp_dir(), folder.path());
            let _ = folder.keep();
        }
        *slot = None;
        Ok(Value::from(outcome))
    }
}

#[cfg(test)]
mod tests;
