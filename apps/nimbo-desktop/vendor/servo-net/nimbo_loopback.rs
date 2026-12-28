//! Nimbo laboratory address selection: no DNS or host-file lookup.
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use std::sync::atomic::{AtomicBool, Ordering};

/// The laboratory connector is closed to external networks unless the embedder
/// has proven that this process runs inside the Windows AppContainer sandbox.
static PUBLIC_NETWORK: AtomicBool = AtomicBool::new(false);

/// True while only numeric loopback connections are allowed (the default).
pub(crate) fn locked() -> bool {
    !PUBLIC_NETWORK.load(Ordering::Acquire)
}

/// Opens ordinary DNS and public connections for the rest of this process.
/// One way: there is no call to close it again. The embedder calls this only
/// after verifying that the operating system confines the whole process.
pub fn allow_public_network() {
    PUBLIC_NETWORK.store(true, Ordering::Release);
}

pub(crate) fn targets(host: &str, port: u16) -> io::Result<([SocketAddr; 2], usize)> {
    let denied = || io::Error::new(io::ErrorKind::PermissionDenied, "Nimbo laboratory only permits loopback connections");
    if port == 0 {
        return Err(denied());
    }
    let unbracketed = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    if let Ok(ip) = unbracketed.parse::<IpAddr>() {
        if !ip.is_loopback() {
            return Err(denied());
        }
        let address = SocketAddr::new(ip, port);
        return Ok(([address, address], 1));
    }
    let domain = host.strip_suffix('.').unwrap_or(host);
    if domain.eq_ignore_ascii_case("localhost")
        || domain.rsplit_once('.').is_some_and(|(prefix, suffix)| {
            suffix.eq_ignore_ascii_case("localhost")
                && prefix.split('.').all(|label| {
                    !label.is_empty() && label.len() <= 63
                        && label.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
                        && label.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric)
                        && label.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                })
        })
    {
        return Ok(([
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port),
            SocketAddr::new(Ipv6Addr::LOCALHOST.into(), port),
        ], 2));
    }
    Err(denied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laboratory_transport_is_locked_by_default() {
        assert!(locked());
    }

    #[test]
    fn local_names_are_pinned_to_literal_loopback_addresses() {
        for host in ["localhost", "LOCALHOST.", "app.localhost", "nested.app.LOCALHOST."] {
            let (addresses, size) = targets(host, 8080).unwrap();
            assert_eq!(size, 2);
            assert_eq!(addresses[0], "127.0.0.1:8080".parse().unwrap());
            assert_eq!(addresses[1], "[::1]:8080".parse().unwrap());
        }
    }

    #[test]
    fn literal_loopback_preserves_address_and_port() {
        for (host, expected) in [
            ("127.0.0.1", "127.0.0.1:9000"),
            ("127.9.9.9", "127.9.9.9:9000"),
            ("[::1]", "[::1]:9000"),
            ("::1", "[::1]:9000"),
        ] {
            let (addresses, size) = targets(host, 9000).unwrap();
            assert_eq!(size, 1);
            assert_eq!(addresses[0], expected.parse().unwrap());
        }
    }

    #[test]
    fn fake_local_names_and_non_loopback_ips_are_rejected_before_connecting() {
        for host in [
            "localhost.attacker.invalid", "attacker-localhost", ".localhost", "localhost..",
            "foo..localhost", "foo@bar.localhost", "-foo.localhost", "foo-.localhost",
            "127.0.0.1.attacker.invalid", "localhost@other.invalid", "0.0.0.0", "192.0.2.1",
            "[::ffff:127.0.0.1]", "[::]", "[2001:db8::1]", "example.invalid", "127.1", "",
        ] {
            assert_eq!(targets(host, 9000).unwrap_err().kind(), io::ErrorKind::PermissionDenied, "{host}");
        }
        assert!(targets("localhost", 0).is_err());
    }
}
