//! The signing script and the apps must agree on what a release signature covers.
#![cfg(target_os = "linux")]
use nutriterm::signed_release::{Offer, Product};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

const VERSION: &str = "99.8.7";
const PACKAGE: &[u8] = b"synthetic package, not executable code";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn output(command: &mut Command) -> Vec<u8> {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    output.stdout
}

#[test]
#[ignore = "requires Python 3 and OpenSSL 3"]
fn accepts_what_the_release_script_signs() {
    let temp = tempfile::tempdir().unwrap();
    let key = temp.path().join("test.pem");
    output(
        Command::new("openssl")
            .args(["genpkey", "-algorithm", "ed25519", "-out"])
            .arg(&key),
    );
    let der = output(
        Command::new("openssl")
            .args(["pkey", "-pubout", "-outform", "DER", "-in"])
            .arg(&key),
    );
    let public = hex(&der[der.len() - 32..]);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/sign_update.py");
    for (product, name, target) in [
        (Product::Desktop, "desktop", "linux-x64-deb"),
        (Product::Desktop, "desktop", "linux-x64-rpm"),
        (Product::Desktop, "desktop", "linux-x64-portable"),
        (Product::Desktop, "desktop", "macos-arm64"),
        (Product::Desktop, "desktop", "windows-x64"),
        (Product::Terminal, "terminal", "linux-x64"),
        (Product::Terminal, "terminal", "macos-arm64"),
        (Product::Server, "server", "linux-x64"),
    ] {
        for change in ["no", "yes"] {
            let dir = tempfile::tempdir().unwrap();
            let package = dir.path().join(product.artifact(VERSION, target).unwrap());
            fs::write(&package, PACKAGE).unwrap();
            output(
                Command::new("python3")
                    .arg("-B")
                    .arg(&script)
                    .env("NUTRITERM_UPDATE_PUBLIC_KEY", &public)
                    .args(["--version", VERSION, "--product", name, "--target", target])
                    .args(["--sha256", &hex(&Sha256::digest(PACKAGE))])
                    .args(["--sync-change", change, "--sign", "--key"])
                    .arg(&key)
                    .arg(&package),
            );
            let sidecar = dir
                .path()
                .join(format!("nutriterm-{name}-{target}.update.json"));
            let signed = fs::read(sidecar).unwrap();
            let offer = Offer::verified(&signed, product, VERSION, target, &public).unwrap();
            assert_eq!(offer.every_device, change == "yes");
            let staged = dir.path().join("download");
            offer
                .stage(fs::File::open(&package).unwrap(), &staged)
                .unwrap();
            assert_eq!(fs::read(staged).unwrap(), PACKAGE);
        }
    }
}
