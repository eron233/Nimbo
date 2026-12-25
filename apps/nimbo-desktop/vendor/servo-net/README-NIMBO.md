# Nimbo vendor: servo-net 0.9.0

Upstream: Servo Project Developers, MPL-2.0. The published crate was downloaded
from https://static.crates.io/crates/servo-net/servo-net-0.9.0.crate .

Published crate SHA-256 (matches the previous desktop Cargo.lock):
`4e4a81cdfd98a2462d0aa61223048c4a33cced3839b14f63034b988c8173456f`.

Published VCS revision: `d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`,
path `components/net` (recorded in .cargo_vcs_info.json).

The only change to published code is in `request_interceptor.rs`: populate
`WebResourceRequest.url` from `request.current_url()` rather than the original URL.
This lets the embedder check the actual URL to be contacted for every redirect.
The published dependency manifest, test fixtures, and lockfile are retained;
the original self-signed certificate/key are upstream synthetic test-only
fixtures and must never be used for real TLS. LICENSE-MPL is included locally.

Nimbo's external browsing gate remains closed. Redirect policy is not process
isolation or a file/network broker; the public-web release gate still applies.
