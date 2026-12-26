/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, you can obtain one at https://mozilla.org/MPL/2.0/. */

//! Bounded advisory filename parsing for RFC 6266 / RFC 8187 UTF-8.
//! The browser's independent destination validator remains mandatory.
const DEFAULT: &str = "download";
const MAX_HEADER: usize = 8192;

/// Parse one ASCII Content-Disposition field. Repeated filename parameters
/// are ambiguous, so fall back to the neutral name instead of guessing.
/// An encoded UTF-8 filename takes priority over its legacy ASCII fallback.
pub(crate) fn filename_hint(value: &str) -> String {
    if value.len() > MAX_HEADER || !value.is_ascii()
        || value.bytes().any(|byte| byte.is_ascii_control() && byte != b'\t')
    {
        return DEFAULT.into();
    }
    let Some(parts) = split_parameters(value) else { return DEFAULT.into() };
    let mut legacy = None;
    let mut extended = None;
    for part in parts.into_iter().skip(1) {
        let Some((key, raw)) = part.trim().split_once('=') else { continue };
        let key = key.trim();
        let raw = raw.trim();
        if key.eq_ignore_ascii_case("filename") {
            if legacy.replace(raw).is_some() { return DEFAULT.into(); }
        } else if key.eq_ignore_ascii_case("filename*") && extended.replace(raw).is_some() {
            return DEFAULT.into();
        }
    }
    if let Some(decoded) = extended.and_then(decode_extended) {
        // A decoded but unsafe name isn't an encoding error. Don't silently
        // replace it with a different server-provided filename.
        return if safe_basename(&decoded) { decoded } else { DEFAULT.into() };
    }
    // Malformed/unsupported encodings may recover to a valid ASCII fallback.
    // No Latin-1 guessing, no MIME encoded-word or filename continuations.
    legacy.and_then(|raw| {
        let candidate = match (raw.strip_prefix('"'), raw.strip_suffix('"')) {
            (Some(_), Some(_)) if raw.len() >= 2 => &raw[1..raw.len()-1],
            (None, None) if !raw.contains(',') => raw,
            _ => return None,
        };
        safe_basename(candidate).then(|| candidate.to_owned())
    }).unwrap_or_else(|| DEFAULT.into())
}

fn split_parameters(value: &str) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    // The header is checked for ASCII and bounded before this scan. Respect
    // semicolons in quoted strings, including unrelated extension params.
    for (index, byte) in value.bytes().enumerate() {
        if escaped {
            escaped = false;
        } else if quoted && byte == b'\\' {
            escaped = true;
        } else if byte == b'"' {
            quoted = !quoted;
        } else if !quoted && byte == b';' {
            parts.push(&value[start..index]);
            start = index + 1;
        }
    }
    if quoted || escaped { return None; }
    parts.push(&value[start..]);
    Some(parts)
}

fn decode_extended(value: &str) -> Option<String> {
    let (charset, rest) = value.split_once('\'')?;
    let (language, encoded) = rest.split_once('\'')?;
    if !charset.eq_ignore_ascii_case("UTF-8")
        || !language.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return None;
    }
    let mut bytes = encoded.bytes();
    let mut decoded = Vec::with_capacity(encoded.len().min(1020));
    while let Some(byte) = bytes.next() {
        // RFC 8187 attr-char or one percent-encoded octet; '+' is literal.
        let octet = if byte == b'%' {
            hex(bytes.next()?)? * 16 + hex(bytes.next()?)?
        } else if byte.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&byte) {
            byte
        } else {
            return None;
        };
        if decoded.len() >= 1020 { return None; }
        decoded.push(octet);
    }
    String::from_utf8(decoded).ok()
}

fn hex(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

fn safe_basename(value: &str) -> bool {
    if value.is_empty() || value.encode_utf16().count() > 255
        || value.starts_with(' ') || value.ends_with([' ', '.'])
        || value.chars().any(|c| c.is_control() || matches!(c,
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
            | '\u{061c}' | '\u{200e}' | '\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return false;
    }
    // Advisory defense in depth: keep Windows device names out of chrome.
    // The independent storage validator still checks the chosen destination.
    let stem = value.split('.').next().unwrap_or_default().trim_end_matches(' ').to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$") {
        return false;
    }
    !["COM", "LPT"].iter().any(|prefix| stem.strip_prefix(*prefix)
        .is_some_and(|suffix| matches!(suffix,
            "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")))
}

#[cfg(test)]
mod tests {
    use super::filename_hint;

    #[test]
    fn extended_utf8_takes_precedence_and_preserves_unicode_and_literal_plus() {
        assert_eq!(filename_hint("attachment; filename=report.pdf; filename*=UTF-8''relat%C3%B3rio%20final.pdf"), "relatório final.pdf");
        assert_eq!(filename_hint("attachment; FILENAME*=utf-8'pt-BR'caf%C3%A9%2B1.txt; filename=ascii"), "café+1.txt");
        assert_eq!(filename_hint("attachment; filename*=UTF-8''a+b%3B%F0%9F%8C%9F.txt"), "a+b;🌟.txt");
        assert_eq!(filename_hint("attachment; filename*=UTF-8''literal%252f.txt"), "literal%2f.txt");
    }

    #[test]
    fn quoted_semicolons_and_unknown_parameters_do_not_change_parsing() {
        assert_eq!(filename_hint(r#"attachment; filename="budget; 2026.pdf""#), "budget; 2026.pdf");
        assert_eq!(filename_hint(r#"attachment; extension="a;b\"c"; filename="plain.txt""#), "plain.txt");
        assert_eq!(filename_hint(r#"attachment; filename="plain.txt"; extension="unterminated"#), "download");
    }

    #[test]
    fn malformed_encoding_recovers_only_to_safe_legacy_filename() {
        for value in ["UTF-8''bad%", "UTF-8''bad%G0", "UTF-8''%FF", "UTF-8''%C0%AF", "ISO-8859-1''caf%E9.txt", "UTF-8''bad raw space"] {
            assert_eq!(filename_hint(&format!("attachment; filename*=\x20{value}; filename=legacy.txt")), "legacy.txt");
            assert_eq!(filename_hint(&format!("attachment; filename*={value}")), "download");
        }
        assert_eq!(filename_hint("attachment; filename*=UTF-8''bad%; filename=NUL.txt"), "download");
    }

    #[test]
    fn duplicate_filename_parameters_and_unsafe_decoded_basenames_are_neutralized() {
        for value in [
            "attachment; filename=a; FILENAME=b",
            "attachment; filename*=UTF-8''a; FILENAME*=UTF-8''b",
            "attachment; filename=fallback; filename*=UTF-8''..%2Fsecret",
            "attachment; filename*=UTF-8''dir%5Cfile",
            "attachment; filename*=UTF-8''file%3Astream",
            "attachment; filename*=UTF-8''%00file.txt",
            "attachment; filename*=UTF-8''CON.txt",
            "attachment; filename*=UTF-8''COM%C2%B9.txt",
            "attachment; filename*=UTF-8''a%E2%80%AEtxt.exe",
            "attachment; filename*=UTF-8''a%3F.txt",
            "attachment; filename*=UTF-8''file%2E",
            "attachment; filename*=UTF-8''file%20",
            "attachment; filename=\"../outside.txt\"",
        ] {
            assert_eq!(filename_hint(value), "download", "{value}");
        }
    }

    #[test]
    fn input_and_utf16_length_are_bounded() {
        assert_eq!(filename_hint(&format!("attachment; filename={}", "a".repeat(8192))), "download");
        assert_eq!(filename_hint(&format!("attachment; filename*=UTF-8''{}", "%F0%9F%8C%9F".repeat(128))), "download");
        assert_eq!(filename_hint(&format!("attachment; filename*=UTF-8''{}", "%C3%A9".repeat(255))), "é".repeat(255));
    }
}
