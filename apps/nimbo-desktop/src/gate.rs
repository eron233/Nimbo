//! Decides which addresses the engine may contact.
//!
//! Servo 0.9 offers no usable content process sandbox (see `engine::start`), so public sites
//! stay locked unless the build opts in with the `public-web` feature.
use url::{Host, Url};

pub const PUBLIC_WEB: bool = cfg!(feature = "public-web");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// A public address while the isolation gate is closed.
    Locked,
    /// A scheme the browser never loads.
    Forbidden,
}

pub fn check(url: &Url, public_web: bool) -> Verdict {
    match url.scheme() {
        "http" | "https" | "ws" | "wss" if public_web || is_loopback(url) => Verdict::Allow,
        "http" | "https" | "ws" | "wss" => Verdict::Locked,
        "file" | "about" | "data" | "blob" => Verdict::Allow,
        _ => Verdict::Forbidden,
    }
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            name == "localhost" || name.ends_with(".localhost")
        },
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdict(url: &str, public: bool) -> Verdict {
        check(&Url::parse(url).unwrap(), public)
    }

    #[test]
    fn loopback_is_allowed_while_locked() {
        for url in ["http://localhost:1", "http://127.0.0.1/", "http://127.9.9.9/", "http://[::1]/", "http://app.localhost/", "ws://localhost/"] {
            assert_eq!(verdict(url, false), Verdict::Allow, "{url}");
        }
    }

    #[test]
    fn public_and_lookalike_hosts_are_locked() {
        for url in [
            "https://example.com/", "http://localhost.example.com/", "http://127.0.0.1.example.com/",
            "http://localhost@example.com/", "http://notlocalhost/", "http://192.168.0.1/",
            "http://[::ffff:8.8.8.8]/", "http://0.0.0.0/", "wss://example.com/",
        ] {
            assert_eq!(verdict(url, false), Verdict::Locked, "{url}");
        }
    }

    #[test]
    fn opting_in_opens_public_sites_but_not_unknown_schemes() {
        assert_eq!(verdict("https://example.com/", true), Verdict::Allow);
        assert_eq!(verdict("ftp://example.com/", true), Verdict::Forbidden);
        assert_eq!(verdict("javascript:alert(1)", true), Verdict::Forbidden);
    }
}
