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

mod namespace_wire;
mod icon_wire;
mod document_wire;
pub use document_wire::BODY as LOOPBACK_DOCUMENT_BODY;
use ipc_channel::platform::{windows_bootstrap_channel, windows_restricted_runtime_channel,
    WindowsBootstrapReceiver, WindowsRestrictedRuntimeReceiver, WindowsRestrictedRuntimeSender};
use nimbo_isolation::ScopedRuntimePage;

/// The browser chooses the operation from the receiver, not from an index,
/// namespace, resource key or handle selected by the child.
pub enum ProbeScope {
    Namespace(namespace_wire::NamespacePermit),
    BrokenIcon(icon_wire::IconPermit),
    LoopbackDocument(document_wire::DocumentPermit),
}

/// Owns the real bridge and the single active receiver until the probe ends.
pub type ProbeScopedPage = ScopedRuntimePage<WindowsRestrictedRuntimeReceiver, ProbeScope>;

fn serve_fixed(page: &mut ProbeScopedPage, scope: ProbeScope, deadline: Duration,
    accept: impl FnOnce(&ProbeScope, &[u8]) -> io::Result<Vec<u8>>) -> io::Result<()> {
    let started = std::time::Instant::now();
    let remaining = || deadline.checked_sub(started.elapsed()).filter(|d| !d.is_zero())
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "fixed probe request deadline"));
    let (request_tx, request_rx) = windows_restricted_runtime_channel()?;
    let (reply_tx, reply_rx) = windows_bootstrap_channel()?;
    let id = page.register(request_rx, scope)?;
    let wire = page.issue_oob(IpcOobBatch {
        channels: vec![
            IpcChannel { role: IpcChannelRole::Sender, handle: request_tx.into_owned_handle()? },
            IpcChannel { role: IpcChannelRole::Receiver, handle: reply_rx.into_owned_handle()? },
        ],
        ..IpcOobBatch::default()
    })?;
    page.announce(&wire, remaining()?)?;
    page.serve_one(remaining()?)?;
    let response = match page.read(id, |receiver| receiver.recv(remaining()?)) {
        Ok((request, permit)) => accept(permit, &request),
        Err(error) => Err(error),
    };
    // Exactly one request; even an invalid request cannot be retried.
    page.revoke(id);
    let response = response?;
    remaining()?;
    // Fixed, bounded bytes sent through a fresh, private one-shot channel.
    reply_tx.send_once(&response)
}

/// One typed, isolated namespace request. Only the browser-created endpoint
/// can invoke the supplied real constellation allocator (at most once).
pub fn offer_namespace(bridge: IpcPageBridge, allocate: impl FnOnce() -> io::Result<u32>, deadline: Duration) -> io::Result<ProbeScopedPage> {
    let mut page = ScopedRuntimePage::new(bridge, 1)?;
    serve_fixed(&mut page, ProbeScope::Namespace(namespace_wire::NamespacePermit::default()), deadline, |scope, request| {
        let ProbeScope::Namespace(permit) = scope else { return Err(invalid("wrong namespace scope")); };
        permit.accept(request, allocate).map(|bytes| bytes.to_vec())
    })?;
    Ok(page)
}

/// Transfer only the one immutable bundled icon removed from the real
/// bootstrap. No selected path or file opening occurs in this operation.
pub fn offer_broken_icon(mut page: ProbeScopedPage, icon: Vec<u8>, deadline: Duration) -> io::Result<ProbeScopedPage> {
    serve_fixed(&mut page, ProbeScope::BrokenIcon(icon_wire::IconPermit::default()), deadline, |scope, request| {
        let ProbeScope::BrokenIcon(permit) = scope else { return Err(invalid("wrong bundled icon scope")); };
        permit.accept(request, || Ok(icon))
    })?;
    Ok(page)
}

/// Fixture-specific browser-owned fetch, invoked once after exact request.
pub fn offer_loopback_document(mut page: ProbeScopedPage, fetch: impl FnOnce() -> io::Result<Vec<u8>>, deadline: Duration) -> io::Result<ProbeScopedPage> {
    serve_fixed(&mut page, ProbeScope::LoopbackDocument(document_wire::DocumentPermit::default()), deadline, |scope, request| {
        let ProbeScope::LoopbackDocument(permit) = scope else { return Err(invalid("wrong document scope")); };
        permit.accept(request, fetch)
    })?;
    Ok(page)
}

/// Trusted child bootstrap only. The browser grants both endpoints in advance.
fn request_fixed<R: Read, W: Write>(client: &mut IpcChildClient<R, W>, operation: &[u8; 4], timeout: Duration) -> io::Result<Vec<u8>> {
    let wire = client.read_announced()?;
    let mut batch = client.redeem(&wire)?;
    if batch.channels.len() != 2 || !batch.shared_memory.is_empty() || batch.big_data.is_some() {
        return Err(invalid("probe endpoint grant shape"));
    }
    let reply = batch.channels.pop().expect("checked count");
    let request = batch.channels.pop().expect("checked count");
    if request.role != IpcChannelRole::Sender || reply.role != IpcChannelRole::Receiver {
        return Err(invalid("probe endpoint grant roles"));
    }
    // SAFETY: the trusted browser created these two fresh dedicated endpoints;
    // the child never chooses or recovers a handle from a runtime message.
    let mut request = unsafe { WindowsRestrictedRuntimeSender::from_owned_handle(request.handle) };
    let reply = unsafe { WindowsBootstrapReceiver::from_owned_handle(reply.handle) };
    request.send(operation)?;
    drop(request);
    reply.recv_once(timeout)
}

pub fn request_namespace<R: Read, W: Write>(client: &mut IpcChildClient<R, W>, timeout: Duration) -> io::Result<u32> {
    namespace_wire::decode_reply(&request_fixed(client, &namespace_wire::REQUEST, timeout)?)
}

pub fn request_broken_icon<R: Read, W: Write>(client: &mut IpcChildClient<R, W>, timeout: Duration) -> io::Result<Vec<u8>> {
    let icon = request_fixed(client, &icon_wire::REQUEST, timeout)?;
    icon_wire::validate_icon(&icon)?;
    Ok(icon)
}

pub fn request_loopback_document<R: Read, W: Write>(client: &mut IpcChildClient<R, W>, timeout: Duration) -> io::Result<Vec<u8>> {
    let body = request_fixed(client, &document_wire::REQUEST, timeout)?;
    document_wire::verify_body(&body)?;
    Ok(body)
}
