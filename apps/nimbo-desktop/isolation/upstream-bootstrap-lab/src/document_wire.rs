//! A single fixed document fixture request. No URL, path, method or origin
//! can be supplied by the isolated child.
use std::cell::Cell;
use std::io;

pub const REQUEST: [u8; 4] = *b"DC1?";
pub const BODY: &[u8] = b"<!doctype html><html><head><title>Nimbo isolated fetch</title></head><body><p>Browser-owned loopback fixture.</p></body></html>";

fn invalid(message: &'static str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, message) }

#[derive(Default)]
pub struct DocumentPermit { spent: Cell<bool> }
impl DocumentPermit {
    pub fn accept(&self, request: &[u8], fetch: impl FnOnce() -> io::Result<Vec<u8>>) -> io::Result<Vec<u8>> {
        if self.spent.replace(true) { return Err(invalid("document request already consumed")); }
        if request != REQUEST { return Err(invalid("invalid document request")); }
        let body = fetch()?;
        verify_body(&body)?;
        Ok(body)
    }
}

pub fn verify_body(body: &[u8]) -> io::Result<()> {
    if body != BODY { return Err(invalid("unexpected loopback document bytes")); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_request_uses_result_of_one_fetch() {
        let permit = DocumentPermit::default();
        assert_eq!(permit.accept(&REQUEST, || Ok(BODY.to_vec())).unwrap(), BODY);
        assert!(permit.accept(&REQUEST, || panic!("repeated fetch")).is_err());
    }
    #[test]
    fn wrong_operation_does_not_fetch() {
        for wrong in [&b"NS1?"[..], &b"DC1"[..], &b"DC1?extra"[..]] {
            let permit = DocumentPermit::default();
            assert!(permit.accept(wrong, || panic!("invalid fetch operation")).is_err());
            assert!(permit.accept(&REQUEST, || panic!("invalid request retried")).is_err());
        }
    }
    #[test]
    fn bad_response_or_fetch_failure_is_terminal() {
        let permit = DocumentPermit::default();
        assert!(permit.accept(&REQUEST, || Ok(vec![0; 4097])).is_err());
        assert!(permit.accept(&REQUEST, || panic!("response retried")).is_err());
        let permit = DocumentPermit::default();
        assert!(permit.accept(&REQUEST, || Err(io::Error::other("fetch failed"))).is_err());
        assert!(permit.accept(&REQUEST, || panic!("fetch failure retried")).is_err());
    }
}
