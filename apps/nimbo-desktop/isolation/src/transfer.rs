//! One-use permits for browser-owned resources. Never trust a page-supplied PID.
//! The trusted pipe acceptor must assign and retain its own ConnectionId for each
//! authenticated peer; only the random token is serialized to the page.
use std::collections::{HashMap, HashSet};
use std::io;
use std::time::{Duration, Instant};

/// Created only by the broker. Never deserialize this from a page message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ConnectionId(u64);

/// Opaque 128-bit capability sent over the authorized connection.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct TransferToken([u8; 16]);

impl TransferToken {
    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub fn to_bytes(self) -> [u8; 16] {
        self.0
    }
}

struct Pending<T> {
    owner: ConnectionId,
    issued: Instant,
    resource: T,
}

/// Browser-side only. With an owned handle as T, expired, disconnected and
/// dropped entries close that handle by RAII. A rejected redemption neither
/// exposes nor consumes another connection's permit.
///
/// This is the authorization table, not a transport or Windows sandbox proof.
pub struct TransferBroker<T> {
    next_connection: u64,
    connections: HashSet<ConnectionId>,
    pending: HashMap<TransferToken, Pending<T>>,
    max_pending: usize,
    max_per_connection: usize,
    lifetime: Duration,
}

impl<T> TransferBroker<T> {
    pub fn new(max_pending: usize, max_per_connection: usize, lifetime: Duration) -> io::Result<Self> {
        if max_per_connection == 0 || max_per_connection > max_pending
            || max_pending > 4096 || lifetime.is_zero()
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid transfer limits"));
        }
        Ok(Self {
            next_connection: 0,
            connections: HashSet::new(),
            pending: HashMap::new(),
            max_pending,
            max_per_connection,
            lifetime,
        })
    }

    /// Call from the trusted connection acceptor, not the message decoder.
    pub fn connect(&mut self) -> io::Result<ConnectionId> {
        if self.connections.len() >= 4096 {
            return Err(io::Error::other("connection limit"));
        }
        self.next_connection = self.next_connection.checked_add(1)
            .ok_or_else(|| io::Error::other("connection identifiers exhausted"))?;
        let id = ConnectionId(self.next_connection);
        self.connections.insert(id);
        Ok(id)
    }

    /// Revoke permits immediately on connection closure. An identifier is never
    /// reused within a broker's lifetime.
    pub fn disconnect(&mut self, owner: ConnectionId) {
        self.connections.remove(&owner);
        self.pending.retain(|_, entry| entry.owner != owner);
    }

    /// Remove expired resources; call periodically when idle as well as on access.
    pub fn reap_expired(&mut self) {
        let now = Instant::now();
        self.pending.retain(|_, entry| now.duration_since(entry.issued) < self.lifetime);
    }

    /// Only trusted browser code may issue an already validated resource.
    pub fn issue(&mut self, owner: ConnectionId, resource: T) -> io::Result<TransferToken> {
        if !self.connections.contains(&owner) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "closed connection"));
        }
        self.reap_expired();
        if self.pending.len() >= self.max_pending
            || self.pending.values().filter(|entry| entry.owner == owner).count() >= self.max_per_connection
        {
            return Err(io::Error::other("transfer permit limit"));
        }
        // Use OS entropy, never a counter, PID, clock or PRNG seed as a token.
        for _ in 0..8 {
            let mut bytes = [0; 16];
            getrandom::fill(&mut bytes).map_err(io::Error::other)?;
            let token = TransferToken(bytes);
            if let std::collections::hash_map::Entry::Vacant(slot) = self.pending.entry(token) {
                slot.insert(Pending { owner, issued: Instant::now(), resource });
                return Ok(token);
            }
        }
        Err(io::Error::other("could not allocate a unique transfer permit"))
    }

    /// Issue a bundle as one transaction. No permit is left behind if the
    /// connection, quota or entropy source fails before all tokens are ready.
    pub(crate) fn issue_many(&mut self, owner: ConnectionId, resources: Vec<T>) -> io::Result<Vec<TransferToken>> {
        if !self.connections.contains(&owner) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "closed connection"));
        }
        self.reap_expired();
        let existing = self.pending.values().filter(|entry| entry.owner == owner).count();
        if resources.is_empty()
            || resources.len() > self.max_pending.saturating_sub(self.pending.len())
            || resources.len() > self.max_per_connection.saturating_sub(existing)
        {
            return Err(io::Error::other("transfer permit limit"));
        }
        let mut tokens = Vec::with_capacity(resources.len());
        let mut generated = HashSet::with_capacity(resources.len());
        for _ in &resources {
            let mut found = None;
            for _ in 0..8 {
                let mut bytes = [0; 16];
                getrandom::fill(&mut bytes).map_err(io::Error::other)?;
                let token = TransferToken(bytes);
                if !self.pending.contains_key(&token) && generated.insert(token) {
                    found = Some(token);
                    break;
                }
            }
            tokens.push(found.ok_or_else(|| io::Error::other("could not allocate a unique transfer permit"))?);
        }

        let issued = Instant::now();
        for (token, resource) in tokens.iter().copied().zip(resources) {
            self.pending.insert(token, Pending { owner, issued, resource });
        }
        Ok(tokens)
    }

    /// Validate every entry before moving any resource. The predicate sees
    /// broker-side resource metadata only. No permit is consumed on a malformed
    /// or unauthorized bundle, including duplicate tokens within the bundle.
    pub(crate) fn redeem_many(
        &mut self,
        owner: ConnectionId,
        tokens: &[TransferToken],
        validate: impl FnOnce(&[&T]) -> bool,
    ) -> Option<Vec<T>> {
        self.reap_expired();
        if tokens.is_empty()
            || tokens.len() > self.max_per_connection
            || !self.connections.contains(&owner)
        {
            return None;
        }
        let mut unique = HashSet::with_capacity(tokens.len());
        let mut resources = Vec::with_capacity(tokens.len());
        for token in tokens {
            if !unique.insert(*token) {
                return None;
            }
            let entry = self.pending.get(token)?;
            if entry.owner != owner {
                return None;
            }
            resources.push(&entry.resource);
        }
        if !validate(&resources) {
            return None;
        }
        // The table is exclusively borrowed throughout validation and removal.
        // Therefore all checked distinct entries still exist here.
        tokens.iter().map(|token| self.pending.remove(token).map(|entry| entry.resource)).collect()
    }

    /// The supplied owner comes from connection state, not untrusted wire data.
    /// The resource leaves the table at most once, before duplication is attempted.
    pub fn redeem(&mut self, owner: ConnectionId, token: TransferToken) -> Option<T> {
        self.reap_expired();
        if !self.connections.contains(&owner) || self.pending.get(&token)?.owner != owner {
            return None;
        }
        self.pending.remove(&token).map(|entry| entry.resource)
    }
}
