//! A version lookup only. The link to the release and all installation
//! decisions stay with the client, never with the remote response.
use anyhow::{ensure, Result};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/Nutriterm/nutriterm/releases/latest";

/// Rehearse a whole update against a release server on this computer. Only a
/// build can choose this, and packaging refuses one that did.
pub(crate) const REHEARSAL: Option<&str> = option_env!("NUTRITERM_UPDATE_REHEARSAL");
pub(crate) const AGENT: &str = match REHEARSAL {
    Some(_) => "Nutriterm-rehearsal",
    None => "Nutriterm",
};
const _: () = assert!(match REHEARSAL {
    Some(server) => on_this_computer(server.as_bytes()),
    None => true,
});

const fn on_this_computer(server: &[u8]) -> bool {
    let start = b"http://127.0.0.1:";
    let mut i = 0;
    while i < start.len() {
        if i >= server.len() || server[i] != start[i] {
            return false;
        }
        i += 1;
    }
    let port = i;
    while i < server.len() {
        if !server[i].is_ascii_digit() {
            return false;
        }
        i += 1;
    }
    i > port
}

#[derive(Clone, Debug, Serialize)]
pub struct Release {
    pub version: String,
    pub newer: bool,
}

#[derive(Deserialize)]
struct Metadata {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

fn compare(body: &[u8], installed: &str) -> Result<Release> {
    let meta: Metadata = serde_json::from_slice(body)?;
    let tag = meta.tag_name.strip_prefix('v').unwrap_or(&meta.tag_name);
    let latest = Version::parse(tag)?;
    ensure!(
        !meta.draft && !meta.prerelease && latest.pre.is_empty() && latest.build.is_empty(),
        "Expected a stable Nutriterm release"
    );
    Ok(Release {
        version: latest.to_string(),
        newer: latest.cmp_precedence(&Version::parse(installed)?).is_gt(),
    })
}

/// Run off the UI thread. No account, version, diary or device identifier
/// goes into this request, including when the user has configured sync.
pub fn check() -> Result<Release> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into();
    let address = REHEARSAL.map_or(LATEST.to_owned(), |server| format!("{server}/latest"));
    let mut response = agent
        .get(address)
        .header("User-Agent", AGENT)
        .header("Accept", "application/vnd.github+json")
        .call()?;
    ensure!(response.status() == 200, "Release lookup failed");
    let body = response
        .body_mut()
        .with_config()
        .limit(512 * 1024)
        .read_to_vec()?;
    compare(&body, env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata(tag: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "tag_name": tag, "draft": false, "prerelease": false,
            "html_url": "https://example.invalid/ignored"
        }))
        .unwrap()
    }

    #[test]
    fn release_order_uses_semver_precedence() {
        for (installed, tag, newer) in [
            ("0.6.1", "v0.6.10", true),
            ("1.0.0-rc.3", "v1.0.0", true),
            ("1.0.0-rc.3", "v0.6.1", false),
            ("1.10.0", "1.9.9", false),
            ("1.0.0+local", "v1.0.0", false),
            ("1.0.0", "1.0.0", false),
        ] {
            let result = compare(&metadata(tag), installed).unwrap();
            assert_eq!(result.newer, newer);
            assert_eq!(result.version, tag.trim_start_matches('v'));
        }
    }

    #[test]
    fn reject_unpublished_or_unrecognized_releases() {
        for tag in ["v1", "v1.02.3", "1.2.3+test", "v1.2.3-rc.1", "<b>", ""] {
            assert!(compare(&metadata(tag), "0.6.1").is_err());
        }
        for body in [
            r#"{"tag_name":"v1.2.3","draft":true,"prerelease":false}"#,
            r#"{"tag_name":"v1.2.3","draft":false,"prerelease":true}"#,
            r#"{"tag_name":"v1.2.3"}"#,
            "not JSON",
        ] {
            assert!(compare(body.as_bytes(), "0.6.1").is_err());
        }
    }

    #[test]
    fn rehearsals_stay_on_this_computer() {
        assert!(on_this_computer(b"http://127.0.0.1:8099"));
        for other in [
            "",
            "http://127.0.0.1",
            "http://127.0.0.1:",
            "http://127.0.0.1:80@example.invalid",
            "http://127.0.0.1:80/path",
            "http://127.0.0.10:80",
            "https://example.invalid:443",
        ] {
            assert!(!on_this_computer(other.as_bytes()), "{other}");
        }
    }

    #[test]
    #[ignore = "contacts the public GitHub releases API"]
    fn check_published_release() -> Result<()> {
        let result = check()?;
        println!("Latest public release {}", result.version);
        Ok(())
    }
}
