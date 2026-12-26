/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Renderer IPC may include a raw HeaderMap. Network-owned HTTP headers must
// be reconstructed by the broker instead of trusting that raw map.
pub(crate) fn reserved_header(name: &str) -> bool {
    // http::HeaderName returns canonical lower-case names.
    matches!(name,
        "cookie" | "cookie2" | "host" | "content-length" | "transfer-encoding" |
        "connection" | "keep-alive" | "te" | "trailer" | "upgrade" |
        "origin" | "referer" | "sec-purpose"
    ) || name.starts_with("proxy-")
      || name.starts_with("sec-fetch-")
      || name.starts_with("sec-websocket-")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum IngressKind {
    Fetch,
    WebSocket,
}

pub(crate) fn valid_ingress(
    kind: IngressKind,
    websocket_mode: bool,
    valid_ws_url: bool,
    origins_resolvable: bool,
    asserted_origins_match: bool,
    has_url_credentials: bool,
) -> bool {
    if !origins_resolvable || !asserted_origins_match || has_url_credentials {
        return false;
    }
    match kind {
        IngressKind::Fetch => !websocket_mode,
        IngressKind::WebSocket => websocket_mode && valid_ws_url,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_renderer_cannot_supply_transport_owned_headers() {
        for header in ["cookie", "cookie2", "host", "content-length", "transfer-encoding",
            "proxy-authorization", "origin", "referer", "sec-fetch-site", "sec-websocket-key",
            "connection", "upgrade", "te", "sec-purpose"] {
            assert!(reserved_header(header), "{header}");
        }
        // Preserve ordinary application authentication and content headers.
        for header in ["authorization", "accept", "content-type", "range", "x-custom-auth"] {
            assert!(!reserved_header(header), "{header}");
        }
    }

    #[test]
    fn malformed_messages_do_not_enter_fetch_or_websocket_loader() {
        assert!(valid_ingress(IngressKind::Fetch, false, false, true, true, false));
        assert!(valid_ingress(IngressKind::WebSocket, true, true, true, true, false));
        assert!(!valid_ingress(IngressKind::Fetch, true, true, true, true, false));
        assert!(!valid_ingress(IngressKind::WebSocket, false, true, true, true, false));
        assert!(!valid_ingress(IngressKind::WebSocket, true, false, true, true, false));
        for kind in [IngressKind::Fetch, IngressKind::WebSocket] {
            let ws = kind == IngressKind::WebSocket;
            assert!(!valid_ingress(kind, ws, true, false, true, false));
            assert!(!valid_ingress(kind, ws, true, true, false, false));
            assert!(!valid_ingress(kind, ws, true, true, true, true));
        }
    }
}
