# Nimbo vendor: servo-net-traits 0.9.0

Source: Servo Project Developers, MPL-2.0. Published runtime sources are
from https://static.crates.io/crates/servo-net-traits/servo-net-traits-0.9.0.crate .
Archive SHA-256 (matches desktop lock before patch):
`834bd68f32a2e2e0f1469062b6e9470056309fa0d8ab7b0ee9e92e40d514ebb7`.
Source VCS: `d3c09dcb1e33f1106af961a2bb2e9db953b1edf8`, components/shared/net.

Nimbo changes:
- `BlobTokenRefreshRequest` carries the current held token and returns
  `Option<Uuid>` instead of assuming every request succeeds. Both content
  and ResourceManager consume this same patched wire type.
- `BlobToken::refresh` uses an explicit denial or transport/timeout error
  instead of unwrapping errors in the serializer; debug formats omit tokens.
- The packaged runtime sources, original lock and original manifest remain.
  The normalized active manifest omits the upstream test targets and binary
  media fixtures, since this is a runtime-only vendor. The original published
  crate remains the reference for the removed fixtures.

This is an exact-scope refresh capability, not authenticated renderer origin,
not full Blob access control, and not a process sandbox.

Round 4: `ResourceThreads` retains an admin sender with `#[serde(skip)]`;
trusted cookie/cache APIs use it and `CoreResourceMsg` classifies privileged
operations. The paired net resource thread enforces the actual receiver role
and partition. Ordinary renderer origin validation is not claimed.
