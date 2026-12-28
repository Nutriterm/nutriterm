//! Signed downloads shared by the clients that can install their own updates.
//! A caller supplies only its product, target and the version it offered.
//! Every address, file name and limit here is fixed by the running build.
use crate::release_check::{AGENT, REHEARSAL};
use anyhow::{ensure, Context, Result};
use ring::signature;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    time::Duration,
};

const MAX_PACKAGE: u64 = 256 * 1024 * 1024;
const REPO: &str = "https://github.com/Nutriterm/nutriterm/releases/download";

/// Each product signs under its own name, so a valid signature for one can
/// never be replayed to install a different one from the same release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Product {
    Desktop,
    Terminal,
    Server,
}

impl Product {
    fn name(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Terminal => "terminal",
            Self::Server => "server",
        }
    }

    pub fn artifact(self, version: &str, target: &str) -> Result<String> {
        Ok(match (self, target) {
            (Self::Desktop, "linux-x64-deb") => format!("nutriterm-desktop_{version}_amd64.deb"),
            (Self::Desktop, "linux-x64-rpm") => {
                format!("nutriterm-desktop-{version}-1.x86_64.rpm")
            }
            (Self::Desktop, "linux-x64-portable") => format!("Nutriterm-{version}-Linux-x64"),
            (Self::Desktop, "macos-arm64") => format!("Nutriterm-{version}-macOS-arm64.zip"),
            (Self::Desktop, "windows-x64") => {
                format!("Nutriterm-{version}-Windows-x64-Setup.exe")
            }
            (Self::Terminal, "linux-x64") => {
                format!("nutriterm-{version}-x86_64-unknown-linux-gnu.tar.gz")
            }
            (Self::Terminal, "macos-arm64") => {
                format!("nutriterm-{version}-aarch64-apple-darwin.tar.gz")
            }
            (Self::Server, "linux-x64") => {
                format!("nutriterm-server-{version}-x86_64-unknown-linux-gnu.tar.gz")
            }
            _ => anyhow::bail!("Unsupported installation"),
        })
    }
}

const UNSIGNED: &str = "The download is incomplete or doesn't match its signature.";

pub fn decode<const N: usize>(text: &str) -> Result<[u8; N]> {
    ensure!(
        text.len() == 2 * N
            && text
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')),
        "The update's signature file is damaged."
    );
    let mut bytes = [0; N];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16)?;
    }
    Ok(bytes)
}

fn newer(version: &str, installed: &str) -> Result<()> {
    let release = Version::parse(version)?;
    ensure!(
        release.pre.is_empty()
            && release.build.is_empty()
            && release.cmp_precedence(&Version::parse(installed)?).is_gt(),
        "{version} isn't a newer release."
    );
    Ok(())
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub version: String,
    pub target: String,
    pub artifact: String,
    size: u64,
    sha256: String,
    /// Sync pauses until every device has this release or a later one.
    #[serde(default)]
    pub every_device: bool,
    signature: String,
}

impl Offer {
    pub fn verified(
        data: &[u8],
        product: Product,
        version: &str,
        target: &str,
        key: &str,
    ) -> Result<Self> {
        newer(version, env!("CARGO_PKG_VERSION"))?;
        ensure!(
            data.len() <= 2048,
            "The update's signature file is damaged."
        );
        let offer: Self = serde_json::from_slice(data)?;
        let artifact = product.artifact(version, target)?;
        ensure!(
            offer.version == version
                && offer.target == target
                && offer.artifact == artifact
                && (1..=MAX_PACKAGE).contains(&offer.size),
            "The update's signature file is for another download."
        );
        decode::<32>(&offer.sha256)?;
        let message = format!(
            "nutriterm-{}-v1\n{version}\n{target}\n{artifact}\n{}\n{}\n{}",
            product.name(),
            offer.size,
            offer.sha256,
            if offer.every_device {
                "every-device\n"
            } else {
                ""
            }
        );
        signature::UnparsedPublicKey::new(&signature::ED25519, decode::<32>(key)?)
            .verify(message.as_bytes(), &decode::<64>(&offer.signature)?)
            .map_err(|_| anyhow::anyhow!("Invalid update signature"))?;
        Ok(offer)
    }

    #[cfg(test)]
    pub(crate) fn unsigned_for_test(version: &str) -> Self {
        Self {
            version: version.into(),
            target: String::new(),
            artifact: String::new(),
            size: 1,
            sha256: String::new(),
            every_device: false,
            signature: String::new(),
        }
    }

    /// Look up the signed description of one release. No version, diary or
    /// device identifier goes into the request.
    pub fn discover(product: Product, version: &str, target: &str, key: &str) -> Result<Self> {
        newer(version, env!("CARGO_PKG_VERSION"))?;
        let name = format!("nutriterm-{}-{target}.update.json", product.name());
        let mut json = Vec::new();
        fetch(version, &name, 8)?
            .take(2049)
            .read_to_end(&mut json)?;
        Self::verified(&json, product, version, target, key)
    }

    /// Leave time for a connection of about 2 Mbit/s, so a slow link can finish
    /// and a stalled one still ends.
    fn patience(&self) -> u64 {
        30 + self.size / (256 * 1024)
    }

    pub fn download(&self, destination: &Path) -> Result<()> {
        self.stage(
            fetch(&self.version, &self.artifact, self.patience())?,
            destination,
        )
    }

    /// Keep an incomplete transfer in a disposable private directory. Never
    /// use a download before checking its length and digest.
    pub fn stage(&self, input: impl Read, destination: &Path) -> Result<()> {
        let mut output = File::create_new(destination)?;
        let mut hash = Sha256::new();
        let mut input = input.take(self.size + 1);
        let mut buffer = [0; 65536];
        let mut count = 0;
        loop {
            let n = input.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            count += n as u64;
            ensure!(count <= self.size, UNSIGNED);
            hash.update(&buffer[..n]);
            output.write_all(&buffer[..n])?;
        }
        ensure!(
            count == self.size && format!("{:x}", hash.finalize()) == self.sha256,
            UNSIGNED
        );
        output.sync_all()?;
        Ok(())
    }
}

fn allowed_redirect(url: &str) -> bool {
    url.parse::<ureq::http::Uri>().is_ok_and(|uri| {
        uri.scheme_str() == Some("https")
            && matches!(
                uri.authority().map(|s| s.as_str()),
                Some(
                    "release-assets.githubusercontent.com"
                        | "release-assets.githubusercontent.com:443"
                )
            )
    })
}

fn fetch(version: &str, filename: &str, seconds: u64) -> Result<impl Read> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_recv_response(Some(Duration::from_secs(15)))
        .build()
        .into();
    let get = |url: &str| {
        agent
            .get(url)
            .header("User-Agent", AGENT)
            .header("Accept-Encoding", "identity")
            .call()
    };
    let releases = REHEARSAL.unwrap_or(REPO);
    let mut response = get(&format!("{releases}/v{version}/{filename}"))?;
    if response.status().is_redirection() {
        let url = response
            .headers()
            .get("location")
            .context("Missing redirect")?
            .to_str()?;
        ensure!(
            allowed_redirect(url),
            "GitHub sent the download to an unknown address."
        );
        response = get(url)?;
    }
    ensure!(
        response.status() == 200,
        "GitHub answered {}.",
        response.status()
    );
    Ok(response.into_body().into_reader())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::{json, Value};
    use std::fs;

    const VERSION: &str = "99.8.7";
    const DATA: &[u8] = b"synthetic package, not executable code";
    const RELEASES: [(Product, &str); 8] = [
        (Product::Desktop, "linux-x64-portable"),
        (Product::Desktop, "linux-x64-deb"),
        (Product::Desktop, "linux-x64-rpm"),
        (Product::Desktop, "macos-arm64"),
        (Product::Desktop, "windows-x64"),
        (Product::Terminal, "linux-x64"),
        (Product::Terminal, "macos-arm64"),
        (Product::Server, "linux-x64"),
    ];

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn fixture(product: Product, target: &str) -> (Value, String) {
        let keys = Ed25519KeyPair::from_seed_unchecked(&[42; 32]).unwrap();
        let name = product.artifact(VERSION, target).unwrap();
        let (size, sha) = (DATA.len(), hex(&Sha256::digest(DATA)));
        let msg = format!(
            "nutriterm-{}-v1\n{VERSION}\n{target}\n{name}\n{size}\n{sha}\n",
            product.name()
        );
        (
            json!({
                "version": VERSION, "target": target, "artifact": name, "size": size,
                "sha256": sha, "signature": hex(keys.sign(msg.as_bytes()).as_ref())
            }),
            hex(keys.public_key().as_ref()),
        )
    }

    #[test]
    fn stable_newer_versions_only() {
        assert!(newer("1.0.0", "1.0.0-rc.3").is_ok());
        for invalid in [
            "1.0.0",
            "0.6.1",
            "2.0.0-rc.3",
            "2.0.0+local",
            "v2.0.0",
            "2/3",
        ] {
            assert!(newer(invalid, "1.0.0").is_err());
        }
    }

    #[test]
    fn accept_only_the_expected_signed_release() {
        for (product, target) in RELEASES {
            let (data, key) = fixture(product, target);
            let check = |data: &str, version: &str, key: &str| {
                Offer::verified(data.as_bytes(), product, version, target, key)
            };
            let text = data.to_string();
            assert!(check(&text, VERSION, &key).is_ok());
            assert!(check(&text, VERSION, &"00".repeat(32)).is_err());
            assert!(check(&text, "99.9.0", &key).is_err());
            assert!(check(&format!("{text:2200}"), VERSION, &key).is_err());
            for (field, value) in [
                ("target", json!("other")),
                ("version", json!("99.9.0")),
                ("artifact", json!("../other")),
                ("url", json!("https://example.invalid")),
                ("size", json!(DATA.len() + 1)),
                ("size", json!(0)),
                ("size", json!(MAX_PACKAGE + 1)),
                ("sha256", json!("00".repeat(32))),
                ("every_device", json!(true)),
                ("signature", json!("00".repeat(64))),
                ("signature", Value::Null),
            ] {
                let mut modified = data.clone();
                modified[field] = value;
                let error = check(&modified.to_string(), VERSION, &key).unwrap_err();
                assert!(!error.to_string().contains("Condition failed"), "{error}");
            }
        }
    }

    #[test]
    fn a_release_for_every_device_is_signed_as_one() {
        let keys = Ed25519KeyPair::from_seed_unchecked(&[42; 32]).unwrap();
        let (mut data, key) = fixture(Product::Server, "linux-x64");
        let check = |data: &Value| {
            Offer::verified(
                data.to_string().as_bytes(),
                Product::Server,
                VERSION,
                "linux-x64",
                &key,
            )
        };
        assert!(!check(&data).unwrap().every_device);
        let msg = format!(
            "nutriterm-server-v1\n{VERSION}\nlinux-x64\n{}\n{}\n{}\nevery-device\n",
            data["artifact"].as_str().unwrap(),
            DATA.len(),
            hex(&Sha256::digest(DATA))
        );
        data["every_device"] = json!(true);
        data["signature"] = json!(hex(keys.sign(msg.as_bytes()).as_ref()));
        assert!(check(&data).unwrap().every_device);
        // The warning can't be taken out of a signed release.
        data["every_device"] = json!(false);
        assert!(check(&data).is_err());
        data.as_object_mut().unwrap().remove("every_device");
        assert!(check(&data).is_err());
    }

    #[test]
    fn one_product_cannot_install_another() {
        for (product, target) in RELEASES {
            let (data, key) = fixture(product, target);
            for (other, platform) in RELEASES {
                let result =
                    Offer::verified(data.to_string().as_bytes(), other, VERSION, platform, &key);
                assert_eq!(result.is_ok(), (other, platform) == (product, target));
            }
        }
        // Same target, correct file name, signature made for the desktop app.
        let (desktop, key) = fixture(Product::Desktop, "macos-arm64");
        let (mut terminal, _) = fixture(Product::Terminal, "macos-arm64");
        terminal["signature"] = desktop["signature"].clone();
        assert!(Offer::verified(
            terminal.to_string().as_bytes(),
            Product::Terminal,
            VERSION,
            "macos-arm64",
            &key
        )
        .is_err());
    }

    #[test]
    fn redirect_is_an_exact_https_asset_host() {
        assert!(allowed_redirect(
            "https://release-assets.githubusercontent.com/example?x=1"
        ));
        for invalid in [
            "http://release-assets.githubusercontent.com/a",
            "https://release-assets.githubusercontent.com.example.invalid/a",
            "https://release-assets.githubusercontent.com:1234/a",
            "/relative",
            "https://release-assets.githubusercontent.com@example.invalid/a",
        ] {
            assert!(!allowed_redirect(invalid));
        }
    }

    #[test]
    fn stage_only_exact_bytes_without_overwriting_anything() {
        let (data, key) = fixture(Product::Terminal, "linux-x64");
        let offer = Offer::verified(
            data.to_string().as_bytes(),
            Product::Terminal,
            VERSION,
            "linux-x64",
            &key,
        )
        .unwrap();
        assert_eq!(offer.patience(), 30);
        let large = Offer {
            size: MAX_PACKAGE,
            ..offer.clone()
        };
        assert_eq!(large.patience(), 30 + 1024);
        let dir = tempfile::tempdir().unwrap();
        for (i, input) in [
            DATA[1..].to_vec(),
            [DATA, b"+"].concat(),
            vec![0; DATA.len()],
        ]
        .into_iter()
        .enumerate()
        {
            let error = offer
                .stage(&input[..], &dir.path().join(i.to_string()))
                .unwrap_err();
            // The server's log shows this to its operator.
            assert_eq!(error.to_string(), UNSIGNED);
        }
        let output = dir.path().join(&offer.artifact);
        offer.stage(DATA, &output).unwrap();
        assert!(offer.stage(DATA, &output).is_err());
        assert_eq!(fs::read(output).unwrap(), DATA);
    }
}
