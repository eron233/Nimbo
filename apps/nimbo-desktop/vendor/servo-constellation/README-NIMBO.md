# Nimbo vendor: servo-constellation 0.9.0

Upstream: Servo Project Developers, MPL-2.0. The published crate was downloaded
from https://static.crates.io/crates/servo-constellation/servo-constellation-0.9.0.crate .

Published crate SHA-256 (matches the previous desktop Cargo.lock):
`6adad68f2692691a0e4ac3db314c3b9128aa7db3d9720974bb192d7582589323`.

Local change to published code, in `constellation.rs` at the end of shutdown: in
single-process mode the global IPC router is shut down only if something started
it (`ipc_channel::router::shutdown_global_router_if_started`, added to the vendored
ipc-channel). Upstream always calls `ROUTER.shutdown()`, which first creates the
router. Inside Nimbo's AppContainer that never completed, so the browser stayed
open after its window closed. The isolation lab found the same in December 2026
(isolation/upstream-bootstrap-lab/servo-constellation-0.9.0-probe.patch).
