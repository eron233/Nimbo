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
        "file" if is_local_file(url) => Verdict::Allow,
        "about" | "data" | "blob" => Verdict::Allow,
        _ => Verdict::Forbidden,
    }
}

/// The vendored Servo network adapter supplies the current URL (not the
/// original URL), including at every redirect. Apply the same restrictions
/// independently to each target before it is contacted.
pub fn check_request(current_url: &Url, public_web: bool, _is_redirect: bool) -> Verdict {
    check(current_url, public_web)
}

/// Do not turn a web address into a network file share or another ambiguous
/// Windows path. Servo's file loader calls to_file_path()/File::open directly,
/// outside the HTTP proxy used by the isolation gate. This is only a lexical
/// guard; an apparently local drive, junction or reparse point can still refer
/// elsewhere. File access requires a broker before public-web is supportable.
fn is_local_file(url: &Url) -> bool {
    if !matches!(url.host(), None | Some(Host::Domain("localhost"))) {
        return false;
    }
    let path = url.path();
    if !path.starts_with('/') || path.starts_with("//") || path.contains('\\') {
        return false;
    }
    // The URL crate decodes segments when converting to a Windows path.
    // Encoded separators or NUL must not acquire a different meaning there.
    if path.as_bytes().windows(3).any(|w| {
        w.eq_ignore_ascii_case(b"%2f")
            || w.eq_ignore_ascii_case(b"%5c")
            || w == b"%00"
    }) {
        return false;
    }
    !cfg!(windows) || windows_drive_rooted(path)
}

fn windows_drive_rooted(path: &str) -> bool {
    let Some((drive, _)) = path.strip_prefix('/').and_then(|p| p.split_once('/')) else {
        return false;
    };
    match drive.as_bytes() {
        [letter, b':'] | [letter, b'%', b'3', b'a' | b'A'] => letter.is_ascii_alphabetic(),
        _ => false,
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
#[path = "../vendor/servo-net/nimbo_loopback.rs"]
mod laboratory_transport_tests;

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
    fn remote_file_authorities_and_unc_spellings_are_forbidden() {
        for url in [
            "file://server.invalid/share/document.html",
            "file://192.0.2.7/share/document.html",
            "file:///%5c%5cserver.invalid/share/document.html",
            "file:///%2f%2fserver.invalid/share/document.html",
            "file:///C:/folder/%5c%5cserver.invalid/share",
            "file:///C:/folder/%00document.html",
        ] {
            assert_eq!(verdict(url, false), Verdict::Forbidden, "{url}");
            assert_eq!(verdict(url, true), Verdict::Forbidden, "{url}");
        }
    }

    #[test]
    fn windows_file_path_requires_a_drive_root_not_a_bare_drive_or_share() {
        for url in [
            "file:////server.invalid/share/document.html",
            "file://///server.invalid/share/document.html",
            "file:///C:",
            "file:///C%3A",
            "file:///documents/index.html",
        ] {
            let url = Url::parse(url).unwrap();
            assert!(!windows_drive_rooted(url.path()), "{url}");
            #[cfg(windows)]
            assert_eq!(check(&url, false), Verdict::Forbidden, "{url}");
        }
        for url in ["file:///C:/", "file:///C:/documents/index.html", "file:///C%3A/document.html"] {
            let url = Url::parse(url).unwrap();
            assert!(windows_drive_rooted(url.path()), "{url}");
        }
    }

    #[test]
    fn ordinary_local_file_urls_remain_available() {
        for url in [
            "file:///C:/documents/report%20one.html",
            "file:///C:/documents/%E2%98%83.txt",
            "file://localhost/C:/documents/index.html",
        ] {
            assert_eq!(verdict(url, false), Verdict::Allow, "{url}");
        }
    }

    #[test]
    fn every_redirect_target_has_to_pass_the_same_policy() {
        // The vendored network adapter must supply the actual current URL.
        let local_target = Url::parse("http://127.0.0.1:9000/destination").unwrap();
        assert_eq!(check_request(&local_target, false, true), Verdict::Allow);
        let outside_target = Url::parse("https://example.com/document").unwrap();
        assert_eq!(check_request(&outside_target, false, true), Verdict::Locked);
        let remote_file = Url::parse("file://server.invalid/share/document.html").unwrap();
        assert_eq!(check_request(&remote_file, false, true), Verdict::Forbidden);
    }

    #[test]
    fn opting_in_opens_public_sites_but_not_unknown_schemes() {
        assert_eq!(verdict("https://example.com/", true), Verdict::Allow);
        assert_eq!(verdict("ftp://example.com/", true), Verdict::Forbidden);
        assert_eq!(verdict("javascript:alert(1)", true), Verdict::Forbidden);
    }
}
