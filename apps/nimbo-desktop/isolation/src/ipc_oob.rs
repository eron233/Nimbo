//! Capability-only replacement for ipc-channel 0.23.2's Windows
//! OutOfBandMessage (channel endpoints, shared-memory mappings and the
//! optional large-payload receiver). This is the broker-side adapter, not
//! yet the Servo transport integration. Public web must remain disabled.
//!
//! The wire has no process IDs, raw handles, mapping sizes or arbitrary
//! deserialization. The trusted browser receives OS resources from a
//! validated source, records their role and size, and issues one-use tokens
//! scoped to the destination connection. A page cannot choose that
//! ConnectionId; callers obtain it from the accepted control connection.
//!
//! Before wrapping an actual OS resource, the OS-facing adapter must
//! validate its type, requested/actual access rights and real mapping size;
//! these generic structures alone cannot prove Windows handle semantics.

use crate::{ConnectionId, TransferBroker, TransferToken};
use std::collections::HashSet;
use std::io;
use std::time::Duration;

const MAGIC: [u8; 4] = *b"NIO1";
const HEADER_SIZE: usize = 8;
const TOKEN_SIZE: usize = 16;

/// Limit resources in a single OOB bundle independently of broker quotas.
/// The four header bytes after MAGIC are channel count, mapping count,
/// large-payload flag (0/1), and reserved (must be zero). Each token is
/// opaque 128-bit entropy in group order; there is never a PID or raw handle.
pub const IPC_OOB_MAX_RESOURCES: usize = 64;
pub const IPC_OOB_MAX_WIRE_BYTES: usize = HEADER_SIZE + TOKEN_SIZE * IPC_OOB_MAX_RESOURCES;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// An exactly sized and validated OOB wire object. Store the bytes once:
/// callers can directly transmit as_bytes() without a second serialization.
pub struct IpcOobWire {
    bytes: Vec<u8>,
    tokens: Vec<TransferToken>,
    channel_count: usize,
    shared_count: usize,
    has_big_data: bool,
}

impl IpcOobWire {
    pub fn new(
        channels: &[TransferToken],
        shared_memory: &[TransferToken],
        big_data: Option<TransferToken>,
    ) -> io::Result<Self> {
        let count = channels.len().checked_add(shared_memory.len())
            .and_then(|n| n.checked_add(usize::from(big_data.is_some())))
            .ok_or_else(|| invalid("OOB resource count overflow"))?;
        if count == 0 || count > IPC_OOB_MAX_RESOURCES {
            return Err(invalid("OOB resource count"));
        }
        let tokens: Vec<_> = channels.iter().copied().chain(shared_memory.iter().copied())
            .chain(big_data).collect();
        if tokens.iter().copied().collect::<HashSet<_>>().len() != count {
            return Err(invalid("duplicate OOB token"));
        }
        let mut bytes = Vec::with_capacity(HEADER_SIZE + count * TOKEN_SIZE);
        bytes.extend_from_slice(&MAGIC);
        bytes.extend_from_slice(&[channels.len() as u8, shared_memory.len() as u8,
            u8::from(big_data.is_some()), 0]);
        for token in &tokens {
            bytes.extend_from_slice(&token.to_bytes());
        }
        Ok(Self {
            bytes,
            tokens,
            channel_count: channels.len(),
            shared_count: shared_memory.len(),
            has_big_data: big_data.is_some(),
        })
    }

    /// Validate the fixed header before an IPC stream allocates/reads the body.
    /// The full decoder performs the remaining duplicate and exact-length checks.
    pub(crate) fn frame_len_from_header(header: &[u8; HEADER_SIZE]) -> io::Result<usize> {
        if header[..4] != MAGIC || header[6] > 1 || header[7] != 0 {
            return Err(invalid("invalid OOB header"));
        }
        let count = usize::from(header[4]) + usize::from(header[5]) + usize::from(header[6]);
        if count == 0 || count > IPC_OOB_MAX_RESOURCES {
            return Err(invalid("OOB resource count"));
        }
        Ok(HEADER_SIZE + count * TOKEN_SIZE)
    }

    /// Decode only the bounded, fixed-width capability representation. The
    /// advertised counts must exactly match the provided bytes; no permissive
    /// trailing data, fallback to legacy OOB or attacker-driven allocation.
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() < HEADER_SIZE
            || bytes.len() > IPC_OOB_MAX_WIRE_BYTES
            || bytes[..4] != MAGIC
            || bytes[6] > 1
            || bytes[7] != 0
        {
            return Err(invalid("invalid OOB header"));
        }
        let channels = usize::from(bytes[4]);
        let shared = usize::from(bytes[5]);
        let big_data = bytes[6] == 1;
        let count = channels + shared + usize::from(big_data);
        if count == 0 || count > IPC_OOB_MAX_RESOURCES
            || bytes.len() != HEADER_SIZE + count * TOKEN_SIZE
        {
            return Err(invalid("OOB frame length or count"));
        }
        let tokens: Vec<_> = bytes[HEADER_SIZE..].chunks_exact(TOKEN_SIZE)
            .map(|chunk| {
                let mut token = [0; TOKEN_SIZE];
                token.copy_from_slice(chunk);
                TransferToken::from_bytes(token)
            }).collect();
        if tokens.iter().copied().collect::<HashSet<_>>().len() != count {
            return Err(invalid("duplicate OOB token"));
        }
        Ok(Self {
            bytes: bytes.to_vec(),
            tokens,
            channel_count: channels,
            shared_count: shared,
            has_big_data: big_data,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn channel_tokens(&self) -> &[TransferToken] {
        &self.tokens[..self.channel_count]
    }

    pub fn shared_memory_tokens(&self) -> &[TransferToken] {
        &self.tokens[self.channel_count..self.channel_count + self.shared_count]
    }

    pub fn big_data_token(&self) -> Option<TransferToken> {
        if self.has_big_data { self.tokens.last().copied() } else { None }
    }
}

/// The role is set by trusted code when the endpoint is created/validated,
/// not by the message that redeems its permit. The ipc-channel adapter must
/// preserve it through deserialization and reject use in the opposite role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcChannelRole {
    Sender,
    Receiver,
}

#[derive(Debug, PartialEq, Eq)]
pub struct IpcChannel<T> {
    pub handle: T,
    pub role: IpcChannelRole,
}

#[derive(Debug, PartialEq, Eq)]
pub struct IpcMemory<T> {
    pub handle: T,
    /// Mapping length (or total size for the dedicated large-data receiver),
    /// obtained by the trusted OS-facing adapter before minting.
    pub length: usize,
}

/// Mirrors ipc-channel's OOB categories without its untrusted numeric
/// handle and PID fields. With OwnedHandle, rejection/drop closes resources.
#[derive(Debug, PartialEq, Eq)]
pub struct IpcOobBatch<T> {
    pub channels: Vec<IpcChannel<T>>,
    pub shared_memory: Vec<IpcMemory<T>>,
    pub big_data: Option<IpcMemory<T>>,
}

impl<T> Default for IpcOobBatch<T> {
    fn default() -> Self {
        Self { channels: Vec::new(), shared_memory: Vec::new(), big_data: None }
    }
}

/// Explicit ceilings, not claims about the sizes that Servo actually needs.
/// A zero limit disables that category. Check aggregate mapped bytes as well
/// as each mapping, before minting and again when tokens are redeemed.
#[derive(Clone, Copy)]
pub struct IpcOobLimits {
    region: usize,
    total_shared: usize,
    big_data: usize,
}

impl IpcOobLimits {
    pub fn new(region: usize, total_shared: usize, big_data: usize) -> io::Result<Self> {
        // Reject contradictory limits and lengths beyond a u32 IPC payload,
        // even on 64-bit platforms. Zero may explicitly disable a category.
        if region > total_shared || total_shared > u32::MAX as usize || big_data > u32::MAX as usize {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "inconsistent OOB size limits"));
        }
        Ok(Self { region, total_shared, big_data })
    }
}

enum Resource<T> {
    Channel(IpcChannel<T>),
    Shared(IpcMemory<T>),
    BigData(IpcMemory<T>),
}

// Keep the original order and size of each bundle so an otherwise-valid
// capability from the same authenticated process cannot be reordered,
// transplanted into another frame, or redeemed as a partial bundle.
struct Entry<T> {
    bundle: u64,
    position: usize,
    bundle_size: usize,
    resource: Resource<T>,
}

pub struct IpcResourceBroker<T> {
    transfer: TransferBroker<Entry<T>>,
    limits: IpcOobLimits,
    next_bundle: u64,
}

impl<T> IpcResourceBroker<T> {
    pub fn new(
        max_pending: usize,
        max_per_connection: usize,
        lifetime: Duration,
        limits: IpcOobLimits,
    ) -> io::Result<Self> {
        Ok(Self {
            transfer: TransferBroker::new(max_pending, max_per_connection, lifetime)?,
            limits,
            next_bundle: 0,
        })
    }

    pub fn connect(&mut self) -> io::Result<ConnectionId> {
        self.transfer.connect()
    }

    pub fn disconnect(&mut self, owner: ConnectionId) {
        self.transfer.disconnect(owner);
    }

    pub fn reap_expired(&mut self) {
        self.transfer.reap_expired();
    }

    /// Trusted sender side. Enforce the recipient connection and resource
    /// metadata before issuing any capability. On a quota or other failure
    /// the consumed bundle is dropped; never send a partial OOB message.
    pub fn issue_oob(
        &mut self,
        owner: ConnectionId,
        batch: IpcOobBatch<T>,
    ) -> io::Result<IpcOobWire> {
        let channels = batch.channels.len();
        let shared = batch.shared_memory.len();
        let big = batch.big_data.is_some();
        let count = channels.checked_add(shared)
            .and_then(|n| n.checked_add(usize::from(big)))
            .ok_or_else(|| invalid("OOB resource count overflow"))?;
        if count == 0 || count > IPC_OOB_MAX_RESOURCES {
            return Err(invalid("OOB resource count"));
        }
        let resources: Vec<_> = batch.channels.into_iter().map(Resource::Channel)
            .chain(batch.shared_memory.into_iter().map(Resource::Shared))
            .chain(batch.big_data.into_iter().map(Resource::BigData)).collect();
        let refs: Vec<_> = resources.iter().collect();
        if !validate_resources(&refs, channels, shared, big, self.limits) {
            return Err(invalid("OOB resource type or size exceeds policy"));
        }
        let bundle = self.next_bundle.checked_add(1)
            .ok_or_else(|| io::Error::other("OOB bundle identifiers exhausted"))?;
        let entries = resources.into_iter().enumerate()
            .map(|(position, resource)| Entry { bundle, position, bundle_size: count, resource })
            .collect();
        let tokens = self.transfer.issue_many(owner, entries)?;
        self.next_bundle = bundle;
        // The minted tokens are distinct, the category counts are checked,
        // and issue_many returns exactly one token for each resource.
        IpcOobWire::new(&tokens[..channels], &tokens[channels..channels + shared],
            if big { tokens.last().copied() } else { None })
    }

    /// Untrusted receiver side. Validate the whole frame, ownership, trusted
    /// category, mapping size and large-message budget atomically. A hostile
    /// frame cannot consume one valid token while failing on another.
    pub fn redeem_oob(
        &mut self,
        owner: ConnectionId,
        bytes: &[u8],
    ) -> io::Result<IpcOobBatch<T>> {
        let wire = IpcOobWire::decode(bytes)?;
        let limits = self.limits;
        let entries = self.transfer.redeem_many(owner, &wire.tokens, |entries| {
            let Some(first) = entries.first() else { return false; };
            if entries.iter().enumerate().any(|(position, entry)|
                entry.bundle != first.bundle || entry.bundle_size != entries.len()
                    || entry.position != position
            ) {
                return false;
            }
            let resources: Vec<_> = entries.iter().map(|entry| &entry.resource).collect();
            validate_resources(&resources, wire.channel_count, wire.shared_count, wire.has_big_data, limits)
        }).ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "OOB capability rejected"))?;
        let mut batch = IpcOobBatch {
            channels: Vec::with_capacity(wire.channel_count),
            shared_memory: Vec::with_capacity(wire.shared_count),
            big_data: None,
        };
        for entry in entries {
            match entry.resource {
                Resource::Channel(value) => batch.channels.push(value),
                Resource::Shared(value) => batch.shared_memory.push(value),
                Resource::BigData(value) => batch.big_data = Some(value),
            }
        }
        Ok(batch)
    }
}

fn validate_resources<T>(
    resources: &[&Resource<T>],
    channels: usize,
    shared: usize,
    big: bool,
    limits: IpcOobLimits,
) -> bool {
    if resources.len() != channels + shared + usize::from(big) {
        return false;
    }
    let mut total_shared = 0usize;
    for (index, entry) in resources.iter().enumerate() {
        match entry {
            Resource::Channel(_) if index < channels => {}
            Resource::Shared(mapping) if index >= channels && index < channels + shared => {
                if mapping.length == 0 || mapping.length > limits.region {
                    return false;
                }
                let Some(total) = total_shared.checked_add(mapping.length) else { return false; };
                if total > limits.total_shared {
                    return false;
                }
                total_shared = total;
            }
            Resource::BigData(data) if big && index == channels + shared => {
                if data.length == 0 || data.length > limits.big_data {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}
