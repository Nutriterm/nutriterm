use super::*;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::json;
use sha2::{Digest, Sha256};

const VERSION: &str = "99.8.7";
const LINUX: &str = "linux-x64-portable";
const DATA: &[u8] = b"synthetic package, not executable code";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn example_offer() -> Offer {
    let keys = Ed25519KeyPair::from_seed_unchecked(&[42; 32]).unwrap();
    let name = Product::Desktop.artifact(VERSION, LINUX).unwrap();
    let (size, sha) = (DATA.len(), hex(&Sha256::digest(DATA)));
    let msg = format!("nutriterm-desktop-v1\n{VERSION}\n{LINUX}\n{name}\n{size}\n{sha}\n");
    let data = json!({
        "version": VERSION, "target": LINUX, "artifact": name, "size": size,
        "sha256": sha, "signature": hex(keys.sign(msg.as_bytes()).as_ref())
    });
    let key = hex(keys.public_key().as_ref());
    let data = data.to_string();
    Offer::verified(data.as_bytes(), Product::Desktop, VERSION, LINUX, &key).unwrap()
}

#[test]
fn cannot_install_without_an_offer_or_change_it_from_the_renderer() {
    let installer = Installer::default();
    let args = json!([VERSION]);
    assert!(installer.install(&args, || true).is_err());
    *installer.offered.lock().unwrap() = Some(example_offer());
    for wrong in [json!([]), json!(["1.2.3"]), json!([VERSION, "url"])] {
        assert!(installer.install(&wrong, || true).is_err());
    }
    assert!(installer.install(&args, || false).is_err());
    let guard = installer.offered.lock().unwrap();
    assert!(installer.install(&args, || true).is_err());
    drop(guard);
    installer.describe(&mut json!({"newer":false}));
    assert!(installer.offered.lock().unwrap().is_none());
}

#[test]
fn only_earlier_downloads_are_removed() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let [old, current, other] = ["nutriterm-update-old", "nutriterm-update-new", "photos"]
        .map(|name| temp.path().join(name));
    for folder in [&old, &current, &other] {
        std::fs::create_dir(folder)?;
        std::fs::write(folder.join("file"), DATA)?;
    }
    let file = temp.path().join("nutriterm-update-notes");
    std::fs::write(&file, DATA)?;
    forget_downloads(temp.path(), &current);
    assert!(!old.exists());
    assert!(current.join("file").is_file() && other.join("file").is_file() && file.is_file());
    Ok(())
}

#[test]
fn source_builds_never_offer_an_install() {
    if CHANNEL.is_none() {
        assert!(target().is_none() && discover(VERSION).is_err());
    }
}
