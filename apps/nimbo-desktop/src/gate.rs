//! Decides which addresses the engine may contact.
//!
//! Servo 0.9 offers no usable content process sandbox (see `engine::start`), so public sites
//! stay locked unless the whole browser runs inside the Windows AppContainer sandbox
//! (`src/sandbox.rs`), or the build opts in with the experimental `public-web` feature.
use std::sync::atomic::{AtomicBool, Ordering};

use url::{Host, Url};

static ISOLATED: AtomicBool = AtomicBool::new(false);

/// Records that the operating system confines this whole process. Call only after checking
/// the process token itself, never on the word of an argument or variable.
pub fn mark_isolated() {
    crate::profile::mark_sandboxed();
    ISOLATED.store(true, Ordering::Release);
}

/// Whether this process was confirmed to run inside the sandbox.
pub fn isolated() -> bool {
    ISOLATED.load(Ordering::Acquire)
}

/// Whether public sites may be opened by this process.
pub fn public_web() -> bool {
    cfg!(feature = "public-web") || isolated()
}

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
        // No renderer-mediated local file access until a trusted, handle-based
        // file broker is implemented. This includes drive paths and UNC paths.
        "file" => Verdict::Forbidden,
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
#[path = "../vendor/servo-net/nimbo_interception.rs"]
mod interception_tests;

#[cfg(test)]
#[path = "../vendor/servo-net/nimbo_blob_capability.rs"]
mod blob_capability_tests;

#[cfg(test)]
#[path = "../vendor/servo-net/nimbo_resource_scope.rs"]
mod resource_scope_tests;

#[cfg(test)]
#[path = "../vendor/servo-net/nimbo_request_boundary.rs"]
mod request_boundary_tests;

#[cfg(test)]
#[path = "../vendor/servo-net/nimbo_origin_registry_lab.rs"]
mod origin_registry_lab;

#[cfg(test)]
#[path = "../vendor/servo-net/nimbo_disk_cache_policy.rs"]
mod disk_cache_policy_tests;

#[cfg(test)]
#[path = "../vendor/servo-net/nimbo_handle_proof.rs"]
mod handle_proof;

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
    fn all_local_file_urls_require_a_broker_and_are_forbidden_in_the_lab() {
        for url in [
            "file:///C:/",
            "file:///C:/documents/report%20one.html",
            "file:///C:/documents/%E2%98%83.txt",
            "file://localhost/C:/documents/index.html",
            "file:///C:/folder/CON",
            "file:///C:/folder/data.txt:stream",
            "file:///C%3A/document.html",
            "file:///documents/index.html",
        ] {
            assert_eq!(verdict(url, false), Verdict::Forbidden, "{url}");
            assert_eq!(verdict(url, true), Verdict::Forbidden, "{url}");
            let url = Url::parse(url).unwrap();
            assert_eq!(check_request(&url, false, true), Verdict::Forbidden);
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
