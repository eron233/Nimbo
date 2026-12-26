//! Tiny, one-use control protocol for the isolated namespace proof only.
use std::cell::Cell;
use std::io;

pub const REQUEST: [u8; 4] = *b"NS1?";
const FIRST_CONTENT_NAMESPACE: u32 = 2;

fn invalid(message: &'static str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, message) }

/// Browser-local permission for exactly one request on a dedicated endpoint.
/// It carries no origin, identity, reply handle, or arbitrary operation.
#[derive(Default)]
pub struct NamespacePermit { spent: Cell<bool> }

impl NamespacePermit {
    pub fn accept(&self, request: &[u8], allocate: impl FnOnce() -> io::Result<u32>) -> io::Result<[u8; 4]> {
        if self.spent.replace(true) { return Err(invalid("namespace request already consumed")); }
        if request != REQUEST { return Err(invalid("invalid namespace request")); }
        let id = allocate()?;
        if id < FIRST_CONTENT_NAMESPACE { return Err(invalid("reserved namespace")); }
        Ok(id.to_le_bytes())
    }
}

pub fn decode_reply(reply: &[u8]) -> io::Result<u32> {
    let bytes: [u8; 4] = reply.try_into().map_err(|_| invalid("namespace reply length"))?;
    let id = u32::from_le_bytes(bytes);
    if id < FIRST_CONTENT_NAMESPACE { return Err(invalid("reserved namespace")); }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_request_mints_one_browser_value_only() {
        let permit = NamespacePermit::default();
        assert_eq!(permit.accept(&REQUEST, || Ok(73)).unwrap(), [73, 0, 0, 0]);
        assert!(permit.accept(&REQUEST, || panic!("repeated allocation")).is_err());
    }
    #[test]
    fn invalid_request_consumes_permission_without_allocation() {
        for request in [&b""[..], &b"NS1"[..], &b"NS1?x"[..], &b"NS1!"[..]] {
            let permit = NamespacePermit::default();
            assert!(permit.accept(request, || panic!("invalid operation allocated")).is_err());
            assert!(permit.accept(&REQUEST, || panic!("invalid operation retried")).is_err());
        }
    }
    #[test]
    fn allocator_error_and_reserved_namespace_are_terminal() {
        let permit = NamespacePermit::default();
        assert!(permit.accept(&REQUEST, || Err(io::Error::other("allocator failure"))).is_err());
        assert!(permit.accept(&REQUEST, || panic!("retry after error")).is_err());
        for reserved in [0, 1] {
            assert!(NamespacePermit::default().accept(&REQUEST, || Ok(reserved)).is_err());
        }
    }
    #[test]
    fn reply_is_exactly_four_bytes_and_not_reserved() {
        assert_eq!(decode_reply(&0x01020304u32.to_le_bytes()).unwrap(), 0x01020304);
        assert!(decode_reply(&[0; 3]).is_err());
        assert!(decode_reply(&[0; 5]).is_err());
        assert!(decode_reply(&0u32.to_le_bytes()).is_err());
        assert!(decode_reply(&1u32.to_le_bytes()).is_err());
    }
}
