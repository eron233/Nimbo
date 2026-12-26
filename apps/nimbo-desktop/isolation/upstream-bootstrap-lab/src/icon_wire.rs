//! Fixed, one-shot bundled resource operation for the isolated Servo proof.
use std::cell::Cell;
use std::io;

pub const REQUEST: [u8; 4] = *b"IC1?";
// The locked servo-default-resources 0.9.0 rippy.png is 144 bytes, 20x20.
const ICON_BYTES: usize = 144;
const PNG_HEADER: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

fn invalid(message: &'static str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, message) }

pub fn validate_icon(bytes: &[u8]) -> io::Result<()> {
    if bytes.len() != ICON_BYTES || !bytes.starts_with(&PNG_HEADER)
        || &bytes[12..16] != b"IHDR" || bytes[16..20] != 20u32.to_be_bytes()
        || bytes[20..24] != 20u32.to_be_bytes() {
        return Err(invalid("unexpected bundled icon shape"));
    }
    Ok(())
}

/// Scope of a dedicated browser-owned receiver; no file/URL or arbitrary key.
#[derive(Default)]
pub struct IconPermit { spent: Cell<bool> }
impl IconPermit {
    pub fn accept(&self, request: &[u8], icon: impl FnOnce() -> io::Result<Vec<u8>>) -> io::Result<Vec<u8>> {
        if self.spent.replace(true) { return Err(invalid("icon request already consumed")); }
        if request != REQUEST { return Err(invalid("invalid icon request")); }
        let icon = icon()?;
        validate_icon(&icon)?;
        Ok(icon)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Only framing fixture; actual pinned bytes are verified by the full engine proof.
    fn fixture() -> Vec<u8> {
        let mut bytes = vec![0; ICON_BYTES];
        bytes[..8].copy_from_slice(&PNG_HEADER);
        bytes[12..16].copy_from_slice(b"IHDR");
        bytes[16..20].copy_from_slice(&20u32.to_be_bytes());
        bytes[20..24].copy_from_slice(&20u32.to_be_bytes());
        bytes
    }
    #[test]
    fn only_exact_operation_delivers_once() {
        let permit = IconPermit::default();
        assert_eq!(permit.accept(&REQUEST, || Ok(fixture())).unwrap(), fixture());
        assert!(permit.accept(&REQUEST, || panic!("repeated resource delivery")).is_err());
    }
    #[test]
    fn malformed_request_never_reads_resource_and_consumes_permit() {
        for wrong in [&b""[..], &b"NS1?"[..], &b"IC1?extra"[..], &b"IC1"[..]] {
            let permit = IconPermit::default();
            assert!(permit.accept(wrong, || panic!("invalid request reached resource")).is_err());
            assert!(permit.accept(&REQUEST, || panic!("invalid request retried")).is_err());
        }
    }
    #[test]
    fn resource_shape_is_bounded_before_delivery_and_failure_terminal() {
        let mut bad_header = fixture(); bad_header[0] ^= 1;
        let mut bad_dimensions = fixture(); bad_dimensions[19] = 21;
        let mut bad_chunk = fixture(); bad_chunk[12] ^= 1;
        for bytes in [vec![], vec![0; ICON_BYTES + 1], bad_header, bad_dimensions, bad_chunk] {
            let permit = IconPermit::default();
            assert!(permit.accept(&REQUEST, || Ok(bytes)).is_err());
            assert!(permit.accept(&REQUEST, || panic!("invalid resource retried")).is_err());
        }
    }
}
