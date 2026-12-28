# Nimbo Windows shutdown correction

Released ipc-channel 0.23.2 (https://crates.io/crates/ipc-channel/0.23.2),
upstream Git revision aba4878996068605aef5f4861c6735394d8bf343,
crate SHA-256 65bc10d8e621bb8225c07c04b8e650c4a1b35fff5de8f5ede8facc6c795e5fcc
before modification. Both upstream MIT/Apache-2.0 licenses retained.

Nimbo native Windows UI QA reproduced a router shutdown panic for an unknown
IOCP receiver and a second assertion during unwinding. A completed read can
be forgotten when CancelIoEx returns ERROR_NOT_FOUND while its IOCP packet
is still queued. Retain the reader and OVERLAPPED until that packet is drained.
Unexpected packets and all validation remain unchanged.

Regression `receiver_set_drop_drains_completed_and_pending_reads` uses two
synthetic pipes, waits for one read's event without dequeuing its packet, and
drops the receiver set while the other is pending. Native Windows execution
is required.

Sources: https://learn.microsoft.com/windows/win32/api/ioapiset/nf-ioapiset-cancelioex
and https://learn.microsoft.com/windows/win32/fileio/i-o-completion-ports

## Router started only when used (28/12/2026)

`router::shutdown_global_router_if_started()` shuts the global router down only if
something started it. The vendored servo-constellation calls it in single-process
mode, so a sandboxed shutdown no longer creates a router just to stop it.
