//! Experimental adapter for Servo's real initial UnprivilegedContent serializer.
//! This sends only trusted browser -> child initialization data. The ordinary
//! runtime IPC remains unaudited, so this is not a public-web release path.
#![cfg(windows)]
use ipc_channel::ipc::{windows_decode_content, windows_encode_content, WindowsContentBootstrap};
use ipc_channel::platform::{WindowsContentEndpoint, WindowsContentMapping};
use nimbo_isolation::{IpcPageBridge, IpcChildClient, IpcOobBatch, IpcChannel, IpcChannelRole, IpcMemory};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::os::windows::io::OwnedHandle;
use std::time::Duration;

const MAX_RESOURCES: usize = 64;
const MAX_MAPPED: usize = 8 * 1024 * 1024;

fn invalid(message: &'static str) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, message) }

/// Browser side: serialize the real `T` (e.g. Servo UnprivilegedContent),
/// then deliver original ordered channel/mapping resources via trusted broker.
/// The first shared mapping is postcard payload; remaining are serde's actual
/// IpcSharedMemory fields. No raw handle identifiers or PIDs travel in payload.
pub fn offer_content<T: Serialize>(bridge: &mut IpcPageBridge, value: T, deadline: Duration) -> io::Result<()> {
    let encoded = windows_encode_content(value).map_err(io::Error::other)?;
    let count = encoded.channels.len() + encoded.mappings.len() + 1;
    if count > MAX_RESOURCES { return Err(invalid("bootstrap resource count including payload")); }
    let mut total = encoded.data.len();
    for map in &encoded.mappings { total = total.checked_add(map.length).ok_or_else(|| invalid("bootstrap mapping overflow"))?; }
    if total > MAX_MAPPED { return Err(invalid("bootstrap aggregate size")); }
    let data = WindowsContentMapping::from_content_bytes(&encoded.data)?;
    let batch = IpcOobBatch {
        channels: encoded.channels.into_iter().map(|e| match e {
            WindowsContentEndpoint::Sender(handle) => IpcChannel { handle, role: IpcChannelRole::Sender },
            WindowsContentEndpoint::Receiver(handle) => IpcChannel { handle, role: IpcChannelRole::Receiver },
        }).collect(),
        shared_memory: std::iter::once(data).chain(encoded.mappings).map(|m| IpcMemory { handle: m.handle, length: m.length }).collect(),
        big_data: None,
    };
    let started = std::time::Instant::now();
    let wire = bridge.issue_oob(batch)?;
    bridge.announce(&wire, deadline.checked_sub(started.elapsed()).ok_or_else(|| invalid("bootstrap deadline"))?)?;
    bridge.serve_one(deadline.checked_sub(started.elapsed()).ok_or_else(|| invalid("bootstrap deadline"))?)
}

/// Child side: consume one grant from inherited dedicated control pipes and
/// recover `T` with the crate's real serde implementations. Must be called
/// before running any page script. Receiving untrusted peer data here is not
/// supported; IpcChildClient's unsafe constructor enforces the trust premise.
pub fn receive_content<T: for<'de> Deserialize<'de> + Serialize, R: Read, W: Write>(client: &mut IpcChildClient<R, W>) -> io::Result<T> {
    let wire = client.read_announced()?;
    let IpcOobBatch::<OwnedHandle> { channels, shared_memory, big_data } = client.redeem(&wire)?;
    if big_data.is_some() || shared_memory.is_empty() || channels.len() + shared_memory.len() > MAX_RESOURCES {
        return Err(invalid("invalid bootstrap resource shape"));
    }
    let mut total = 0usize;
    for map in &shared_memory { total = total.checked_add(map.length).ok_or_else(|| invalid("bootstrap mapping overflow"))?; }
    if total > MAX_MAPPED { return Err(invalid("bootstrap aggregate size")); }
    let mut mappings = shared_memory.into_iter().map(|m| WindowsContentMapping { handle: m.handle, length: m.length });
    // SAFETY: IpcChildClient only accepts typed grants from trusted inherited
    // control pipes; the parent created all mappings with the exact lengths.
    let data = unsafe { mappings.next().expect("checked nonempty").into_content_bytes()? };
    let packet = WindowsContentBootstrap {
        data,
        channels: channels.into_iter().map(|c| match c.role {
            IpcChannelRole::Sender => WindowsContentEndpoint::Sender(c.handle),
            IpcChannelRole::Receiver => WindowsContentEndpoint::Receiver(c.handle),
        }).collect(),
        mappings: mappings.collect(),
    };
    unsafe { windows_decode_content(packet) }.map_err(io::Error::other)
}
