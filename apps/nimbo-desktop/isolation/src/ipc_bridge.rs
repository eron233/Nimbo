//! Windows isolated-process bootstrap for the capability-only ipc-channel
//! adapter. Uses the private, deadline-bound ControlledPage pipes; not the
//! legacy ipc-channel transport. The Servo integration must supply this
//! bridge before invoking its content process, and replace raw OOB decoding.
//!
//! Request: NIO1 frame (tokens only). Response: NIR1 frame with broker-owned
//! descriptor metadata and handle values already duplicated *into this
//! specific child*. Never accept a raw handle or process ID from the child.
//! One bridge exclusively owns one page and one typed connection. Any
//! protocol/I/O failure drops the isolated process and its pending grants,
//! including remote handles duplicated before a failed response.

use crate::{
    ConnectionId, ControlledPage, IpcChannel, IpcChannelRole, IpcMemory,
    IpcOobBatch, IpcOobWire, IpcResourceBroker, IPC_OOB_MAX_RESOURCES,
};
use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HEADER_SIZE: usize = 8;
const RESPONSE_MAGIC: &[u8; 4] = b"NIR1";
const GRANT_SIZE: usize = 24;
const CONTROL_CHUNK: usize = 64;
const SENDER: u8 = 1;
const RECEIVER: u8 = 2;
const SHARED: u8 = 3;
const BIG_DATA: u8 = 4;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn closed() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "IPC bridge closed")
}

fn poisoned() -> io::Error {
    io::Error::other("IPC resource broker poisoned")
}

fn remaining(started: Instant, timeout: Duration) -> io::Result<Duration> {
    let remaining = timeout.checked_sub(started.elapsed())
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "IPC frame deadline"))?;
    if remaining.is_zero() {
        return Err(io::Error::new(io::ErrorKind::TimedOut, "IPC frame deadline"));
    }
    Ok(remaining)
}

/// Trusted browser-side control connection. The process handle is retained
/// inside ControlledPage; no method accepts PIDs or child-local handle IDs.
/// The typed permit registry may be shared across all isolated pages.
pub struct IpcPageBridge {
    page: Option<ControlledPage>,
    owner: Option<ConnectionId>,
    broker: Arc<Mutex<IpcResourceBroker<OwnedHandle>>>,
}

impl IpcPageBridge {
    pub fn new(
        page: ControlledPage,
        broker: Arc<Mutex<IpcResourceBroker<OwnedHandle>>>,
    ) -> io::Result<Self> {
        let owner = broker.lock().map_err(|_| poisoned())?.connect()?;
        Ok(Self { page: Some(page), owner: Some(owner), broker })
    }

    pub fn is_closed(&self) -> bool {
        self.page.is_none()
    }

    /// Browser code offers owned, validated endpoint/mapping resources.
    /// The wire returned here may be transmitted as IPC out-of-band metadata
    /// once ipc-channel is adapted; the child redeems it over this bridge.
    pub fn issue_oob(&self, batch: IpcOobBatch<OwnedHandle>) -> io::Result<IpcOobWire> {
        let owner = self.owner.ok_or_else(closed)?;
        self.broker.lock().map_err(|_| poisoned())?.issue_oob(owner, batch)
    }

    /// Send the token frame during bootstrap, before the child owns ordinary
    /// IPC endpoints. This is also used by the cross-process integration test.
    pub fn announce(&mut self, wire: &IpcOobWire, timeout: Duration) -> io::Result<()> {
        let result = self.write_frame(wire.as_bytes(), Instant::now(), timeout);
        if result.is_err() {
            self.close();
        }
        result
    }

    /// Serve exactly one capability redemption with an end-to-end deadline.
    /// Failed/malformed requests revoke the peer instead of attempting a
    /// fallback to upstream raw OOB or continuing on a confused byte stream.
    pub fn serve_one(&mut self, timeout: Duration) -> io::Result<()> {
        let result = self.serve(Instant::now(), timeout);
        if result.is_err() {
            self.close();
        }
        result
    }

    pub fn wait(&self, milliseconds: u32) -> io::Result<Option<u32>> {
        self.page.as_ref().ok_or_else(closed)?.wait(milliseconds)
    }

    fn close(&mut self) {
        if let Some(owner) = self.owner.take() {
            self.broker.lock().unwrap_or_else(|p| p.into_inner()).disconnect(owner);
        }
        // Dropping ControlledPage terminates the AppContainer job, revokes its
        // raw transfer registry, and closes all duplicates local to that child.
        drop(self.page.take());
    }

    fn read_frame(&mut self, started: Instant, timeout: Duration) -> io::Result<IpcOobWire> {
        let mut header = [0; HEADER_SIZE];
        self.page.as_mut().ok_or_else(closed)?.read_control(&mut header, remaining(started, timeout)?)?;
        let length = IpcOobWire::frame_len_from_header(&header)?;
        let mut frame = vec![0; length];
        frame[..HEADER_SIZE].copy_from_slice(&header);
        for chunk in frame[HEADER_SIZE..].chunks_mut(CONTROL_CHUNK) {
            self.page.as_mut().ok_or_else(closed)?.read_control(chunk, remaining(started, timeout)?)?;
        }
        IpcOobWire::decode(&frame)
    }

    fn write_frame(&mut self, bytes: &[u8], started: Instant, timeout: Duration) -> io::Result<()> {
        for chunk in bytes.chunks(CONTROL_CHUNK) {
            self.page.as_mut().ok_or_else(closed)?.write_control_timeout(chunk, remaining(started, timeout)?)?;
        }
        Ok(())
    }

    /// Raw duplication remains entirely in the trusted parent. This extra
    /// one-use grant reuses ControlledPage's proven target-process handle.
    /// Never send that intermediate token to the page.
    fn duplicate(&self, handle: OwnedHandle) -> io::Result<u64> {
        let page = self.page.as_ref().ok_or_else(closed)?;
        let token = page.offer(handle)?;
        page.redeem(token)?.ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "IPC target grant rejected"))
    }

    fn serve(&mut self, started: Instant, timeout: Duration) -> io::Result<()> {
        let wire = self.read_frame(started, timeout)?;
        let owner = self.owner.ok_or_else(closed)?;
        let batch = self.broker.lock().map_err(|_| poisoned())?.redeem_oob(owner, wire.as_bytes())?;
        let mut response = Vec::with_capacity(HEADER_SIZE + (batch.channels.len()
            + batch.shared_memory.len() + usize::from(batch.big_data.is_some())) * GRANT_SIZE);
        response.extend_from_slice(RESPONSE_MAGIC);
        response.extend_from_slice(&wire.as_bytes()[4..HEADER_SIZE]);
        for channel in batch.channels {
            remaining(started, timeout)?;
            let tag = match channel.role {
                IpcChannelRole::Sender => SENDER,
                IpcChannelRole::Receiver => RECEIVER,
            };
            append_grant(&mut response, tag, self.duplicate(channel.handle)?, 0);
        }
        for mapping in batch.shared_memory {
            remaining(started, timeout)?;
            append_grant(&mut response, SHARED, self.duplicate(mapping.handle)?, mapping.length);
        }
        if let Some(big) = batch.big_data {
            remaining(started, timeout)?;
            append_grant(&mut response, BIG_DATA, self.duplicate(big.handle)?, big.length);
        }
        self.write_frame(&response, started, timeout)
    }
}

impl Drop for IpcPageBridge {
    fn drop(&mut self) {
        self.close();
    }
}

fn append_grant(bytes: &mut Vec<u8>, tag: u8, raw: u64, length: usize) {
    bytes.extend_from_slice(&[tag, 0, 0, 0, 0, 0, 0, 0]);
    bytes.extend_from_slice(&raw.to_le_bytes());
    bytes.extend_from_slice(&(length as u64).to_le_bytes());
}

/// Isolated child side. Reads the parent control pipe and writes capability
/// requests, not raw handle values. The parent enforces I/O deadlines and
/// kills the page on a broken protocol; blocking child reads are therefore
/// not a browser-side hang.
pub struct IpcChildClient<R, W> {
    input: R,
    output: W,
    failed: bool,
}

impl<R: Read, W: Write> IpcChildClient<R, W> {
    /// # Safety
    /// input/output must be the dedicated endpoints inherited from the trusted
    /// browser and paired with this exact IpcPageBridge. The browser is the
    /// sole writer of responses and guarantees ownership of each distinct
    /// nonzero handle was duplicated into this process, once, before replying.
    /// Never construct this client from a page/network-selected byte stream.
    /// A client whose protocol fails must exit rather than retry or continue
    /// using any partially received remote resources.
    pub unsafe fn from_inherited_control(input: R, output: W) -> Self {
        Self { input, output, failed: false }
    }

    pub fn read_announced(&mut self) -> io::Result<IpcOobWire> {
        if self.failed {
            return Err(closed());
        }
        let result = self.read_wire();
        if result.is_err() {
            self.failed = true;
        }
        result
    }

    fn read_wire(&mut self) -> io::Result<IpcOobWire> {
        let mut header = [0; HEADER_SIZE];
        self.input.read_exact(&mut header)?;
        let length = IpcOobWire::frame_len_from_header(&header)?;
        let mut bytes = vec![0; length];
        bytes[..HEADER_SIZE].copy_from_slice(&header);
        self.input.read_exact(&mut bytes[HEADER_SIZE..])?;
        IpcOobWire::decode(&bytes)
    }

    /// Redeem an incoming capability frame via the private browser channel.
    /// Only the trusted response contains child-local handle values. Validate
    /// the entire exact category layout before taking ownership of any.
    pub fn redeem(&mut self, wire: &IpcOobWire) -> io::Result<IpcOobBatch<OwnedHandle>> {
        if self.failed {
            return Err(closed());
        }
        let result = self.redeem_inner(wire);
        if result.is_err() {
            self.failed = true;
        }
        result
    }

    fn redeem_inner(&mut self, wire: &IpcOobWire) -> io::Result<IpcOobBatch<OwnedHandle>> {
        self.output.write_all(wire.as_bytes())?;
        self.output.flush()?;
        let mut header = [0; HEADER_SIZE];
        self.input.read_exact(&mut header)?;
        if &header[..4] != RESPONSE_MAGIC || header[4..] != wire.as_bytes()[4..HEADER_SIZE] {
            return Err(invalid("IPC grant response does not match request"));
        }
        let channels = usize::from(header[4]);
        let shared = usize::from(header[5]);
        let count = channels + shared + usize::from(header[6]);
        if count == 0 || count > IPC_OOB_MAX_RESOURCES {
            return Err(invalid("IPC grant count"));
        }
        let mut bytes = vec![0; count * GRANT_SIZE];
        self.input.read_exact(&mut bytes)?;
        let mut unique = HashSet::with_capacity(count);
        let mut grants = Vec::with_capacity(count);
        for (index, chunk) in bytes.chunks_exact(GRANT_SIZE).enumerate() {
            let tag = chunk[0];
            let raw = u64::from_le_bytes(chunk[8..16].try_into().map_err(|_| invalid("IPC grant"))?);
            let length = usize::try_from(u64::from_le_bytes(chunk[16..24].try_into().map_err(|_| invalid("IPC grant"))?))
                .map_err(|_| invalid("IPC grant length"))?;
            if chunk[1..8] != [0; 7]
                || raw == 0 || raw > isize::MAX as u64 || !unique.insert(raw)
                || length > u32::MAX as usize
                || !match index {
                    n if n < channels => (tag == SENDER || tag == RECEIVER) && length == 0,
                    n if n < channels + shared => tag == SHARED && length > 0,
                    _ => tag == BIG_DATA && length > 0,
                }
            {
                return Err(invalid("invalid child-local IPC grant"));
            }
            grants.push((tag, raw, length));
        }

        let mut batch = IpcOobBatch::default();
        for (tag, raw, length) in grants {
            // SAFETY: by constructor contract, only the trusted browser wrote
            // these process-local, distinct, owned values. All grants were
            // structurally checked before taking ownership.
            let handle = unsafe { OwnedHandle::from_raw_handle(raw as usize as _) };
            match tag {
                SENDER => batch.channels.push(IpcChannel { handle, role: IpcChannelRole::Sender }),
                RECEIVER => batch.channels.push(IpcChannel { handle, role: IpcChannelRole::Receiver }),
                SHARED => batch.shared_memory.push(IpcMemory { handle, length }),
                BIG_DATA => batch.big_data = Some(IpcMemory { handle, length }),
                _ => unreachable!("checked grant tag"),
            }
        }
        Ok(batch)
    }
}
