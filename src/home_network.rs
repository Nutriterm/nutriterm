//! What counts as home, where Nutriterm may use plain HTTP. Everything else
//! needs HTTPS. The apps, the web host and the sync server share these rules,
//! and tests/fixtures/home-network.json holds each of them to the same list.
use std::net::{IpAddr, Ipv4Addr};

/// Endings that nobody can register, so such a name never leads to a website.
const NAMES: [&str; 5] = [".local", ".lan", ".home", ".internal", ".home.arpa"];

fn private(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local() || vpn(ip)
}

/// 100.64.0.0/10, which Tailscale gives its devices. It encrypts all of it.
fn vpn(ip: Ipv4Addr) -> bool {
    matches!(ip.octets(), [100, 64..=127, ..])
}

fn literal(host: &str) -> Option<IpAddr> {
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']'));
    bare.map_or_else(
        || host.parse().map(IpAddr::V4).ok(),
        |six| six.parse().map(IpAddr::V6).ok(),
    )
}

/// Whether a request came from this computer or its own network.
pub fn nearby(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || private(ip),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

pub fn loopback(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}

/// Whether the host part of an address is on a home network. IPv6 is in
/// brackets, as in an address.
pub fn home(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    if let Some(ip) = literal(&host) {
        return match ip {
            IpAddr::V4(ip) => private(ip),
            IpAddr::V6(ip) => ip.is_unique_local(),
        };
    }
    let label = |part: &str| {
        !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
    };
    if !host.split('.').all(label) {
        return false;
    }
    // Systems read a name such as 134744072 or 0x8080808 as an IPv4 address.
    let last = host.rsplit('.').next().unwrap_or_default();
    let number = last.bytes().all(|c| c.is_ascii_digit())
        || last
            .strip_prefix("0x")
            .is_some_and(|hex| hex.bytes().all(|c| c.is_ascii_hexdigit()));
    !number
        && (!host.contains('.') || NAMES.iter().any(|name| host.ends_with(name)))
        && host != "localhost"
}

/// Whether others on the same network could read what goes to this address, as
/// typed. One without a scheme gets `http` at home.
pub fn readable(typed: &str) -> bool {
    let typed = typed.trim();
    let scheme = if typed.contains("://") { "" } else { "http://" };
    let Ok(uri) = format!("{scheme}{typed}").parse::<http::Uri>() else {
        return false;
    };
    let host = uri.host().unwrap_or_default();
    let tunnel = matches!(literal(host), Some(IpAddr::V4(ip)) if vpn(ip));
    uri.scheme_str() == Some("http") && home(host) && !tunnel
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn list(name: &str) -> Vec<String> {
        let all: Value =
            serde_json::from_str(include_str!("../tests/fixtures/home-network.json")).unwrap();
        let all = all[name].as_array().unwrap().iter();
        all.map(|host| host.as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn plain_http_stays_at_home() {
        for host in list("home").iter().chain(&list("vpn")) {
            assert!(home(host), "{host}");
        }
        for host in list("internet").iter().chain(&list("loopback")) {
            assert!(!home(host), "{host}");
        }
        assert!(list("loopback").iter().all(|host| loopback(host)));
        assert!(!list("internet").iter().any(|host| loopback(host)));
    }

    #[test]
    fn only_home_traffic_can_be_read_by_others() {
        for host in list("home") {
            assert!(readable(&format!("http://{host}:8174")), "{host}");
            assert!(readable(&format!("{host}:8174")), "{host}");
            assert!(!readable(&format!("https://{host}")), "{host}");
        }
        for host in list("vpn").iter().chain(&list("loopback")) {
            assert!(!readable(&format!("http://{host}:8174")), "{host}");
        }
        assert!(!readable("") && !readable("http://"));
    }

    #[test]
    fn requests_from_the_internet_are_told_apart() {
        for ip in list("nearby") {
            assert!(nearby(ip.parse().unwrap()), "{ip}");
        }
        for ip in list("far") {
            assert!(!nearby(ip.parse().unwrap()), "{ip}");
        }
    }
}
