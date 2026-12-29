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

# Nimbo AppContainer pipe names (29/12/2026)

Inside the AppContainer the browser runs Servo in one process, but Servo still opens real
ipc-channel channels for some work, such as sending a request body from script to the
network (`servo-script` 0.9.0, `fetch/body.rs`, `ExtractedBody::into_net_request_body`,
`ipc::channel().unwrap()`). Windows only lets an AppContainer process create named pipes
named `\\.\pipe\LOCAL\...`, so `CreateNamedPipeA` failed with "Access is denied", the
unwrap panicked the script thread and the page stayed blank or showed "Esta página parou de
funcionar". Found on 29/12 with `NIMBO_DIAGNOSTICO=1` on 18 of Brazil's most visited sites
(Google, YouTube, Globo, Instagram, Facebook, Mercado Livre and others), all with this one
panic. `make_pipe_name` now puts the pipes under `LOCAL\`; outside a container that is an
ordinary pipe name. Source:
https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-createnamedpipea
