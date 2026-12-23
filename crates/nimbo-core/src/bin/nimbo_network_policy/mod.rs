use http::Uri;

pub(super) const PROBE_URL: &str = "https://example.com/";
const PROBE_HOST: &str = "example.com";
const HTTPS_PORT: u16 = 443;
const MAX_URL_BYTES: usize = 2048;

#[derive(Debug, PartialEq, Eq)]
struct HttpsTarget {
    host: String,
    port: u16,
    request_target: String,
}

impl HttpsTarget {
    fn parse(input: &str) -> Result<Self, &'static str> {
        if input.len() > MAX_URL_BYTES
            || !input
                .bytes()
                .all(|byte| byte.is_ascii_graphic() && byte != b'\\' && byte != b'#')
        {
            return Err("unsupported character or length in HTTPS URL");
        }
        let uri: Uri = input.parse().map_err(|_| "invalid HTTP URI")?;
        if uri.scheme_str() != Some("https") {
            return Err("expected an absolute HTTPS URI");
        }
        let authority = uri.authority().ok_or("HTTPS URI is missing an authority")?;
        let host = authority.host();
        if host.len() > 253
            || !host
                .rsplit_once('.')
                .is_some_and(|(_, suffix)| suffix.bytes().any(|byte| byte.is_ascii_alphabetic()))
            || host.parse::<std::net::IpAddr>().is_ok()
            || !host.split('.').all(valid_label)
        {
            return Err("expected an ASCII DNS hostname");
        }

        // Compare the whole authority to the accepted host/port grammar.
        // Some URI parsers accept userinfo or an empty port separator.
        let authority = authority.as_str();
        let port = if authority.eq_ignore_ascii_case(host) {
            HTTPS_PORT
        } else {
            let (name, port) = authority
                .rsplit_once(':')
                .ok_or("invalid HTTPS authority")?;
            if !name.eq_ignore_ascii_case(host) || port != "443" {
                return Err("unsupported HTTPS authority");
            }
            HTTPS_PORT
        };
        let request_target = uri
            .path_and_query()
            .map(|part| part.as_str())
            .unwrap_or("/");
        let request_target = if request_target.starts_with('?') {
            format!("/{request_target}")
        } else if request_target.starts_with('/') && !request_target.starts_with("//") {
            request_target.to_owned()
        } else {
            return Err("invalid origin-form request target");
        };

        Ok(Self {
            host: host.to_ascii_lowercase(),
            port,
            request_target,
        })
    }
}

fn valid_label(label: &str) -> bool {
    (1..=63).contains(&label.len())
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// Only construction through the diagnostic policy can reach the connector.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ApprovedDiagnostic(HttpsTarget);

impl ApprovedDiagnostic {
    pub(super) fn authorize(input: &str) -> Result<Self, &'static str> {
        let target = HttpsTarget::parse(input)?;
        if target.host != PROBE_HOST || target.port != HTTPS_PORT || target.request_target != "/" {
            return Err("HTTPS target is outside the fixed diagnostic policy");
        }
        Ok(Self(target))
    }

    pub(super) fn host(&self) -> &str {
        &self.0.host
    }
    pub(super) fn port(&self) -> u16 {
        self.0.port
    }
    pub(super) fn request_target(&self) -> &str {
        &self.0.request_target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_diagnostic_origin_and_path() {
        let target = ApprovedDiagnostic::authorize(PROBE_URL).unwrap();
        assert_eq!(target.host(), "example.com");
        assert_eq!(target.port(), 443);
        assert_eq!(target.request_target(), "/");
        assert_eq!(
            ApprovedDiagnostic::authorize("https://EXAMPLE.COM:443"),
            Ok(target)
        );
    }

    #[test]
    fn rejects_other_origins_credentials_and_ambiguous_targets() {
        for input in [
            "http://example.com/",
            "/",
            "https://other.example/",
            "https://example.com.other.example/",
            "https://example.com./",
            "https://example.com:444/",
            "https://example.com:/",
            "https://user@example.com/",
            "https://@example.com/",
            "https://example.com@other.example/",
            "https://%65xample.com/",
            "https://127.0.0.1/",
            "https://127.1/",
            "https://[::1]/",
            "https://exámple.com/",
            "https://example.com/?secret=1",
            "https://example.com/other",
            "https://example.com//other.example/",
            "https://example.com/#section",
            "https://example.com/\r\nHeader:x",
            "https://example.com\\@other.example/",
        ] {
            assert!(ApprovedDiagnostic::authorize(input).is_err(), "{input:?}");
        }
    }

    #[test]
    fn parses_request_components_before_applying_fixed_policy() {
        let input = "https://EXAMPLE.COM/docs/a?mode=test";
        let target = HttpsTarget::parse(input).unwrap();
        assert_eq!(target.host, PROBE_HOST);
        assert_eq!(target.request_target, "/docs/a?mode=test");
        assert!(ApprovedDiagnostic::authorize(input).is_err());
        assert!(HttpsTarget::parse(&format!(
            "https://example.com/{}",
            "x".repeat(MAX_URL_BYTES)
        ))
        .is_err());
    }
}
