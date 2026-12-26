//! Broker-side ownership of data-only runtime receivers.
//! A registry belongs to one trusted page connection; it is not a wire protocol.
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_RECEIVER: AtomicU64 = AtomicU64::new(0);

/// Process-local identity minted by the broker, never serialized to a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RuntimeReceiverId(u64);

/// Owns endpoints and their immutable browser-assigned scope. A trusted caller
/// must register each endpoint with its actual authority and drop the registry
/// when the connection closes. This table does not validate message contents,
/// assign origins, enforce time limits, or constitute a complete sandbox.
pub struct RuntimeReceivers<R, A> {
    entries: HashMap<RuntimeReceiverId, (R, A)>,
    limit: usize,
    closed: bool,
}

impl<R, A> RuntimeReceivers<R, A> {
    pub fn new(limit: usize) -> io::Result<Self> {
        if !(1..=4096).contains(&limit) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid runtime receiver limit"));
        }
        Ok(Self { entries: HashMap::new(), limit, closed: false })
    }

    /// Only browser-owned endpoint creation may call this method. The scope is
    /// supplied by the browser, never deserialized from a renderer request.
    pub fn register(&mut self, receiver: R, authority: A) -> io::Result<RuntimeReceiverId> {
        if self.closed {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "runtime connection closed"));
        }
        if self.entries.len() >= self.limit {
            return Err(io::Error::other("runtime receiver limit"));
        }
        let previous = NEXT_RECEIVER.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| io::Error::other("runtime receiver identities exhausted"))?;
        let id = RuntimeReceiverId(previous + 1);
        self.entries.insert(id, (receiver, authority));
        Ok(id)
    }

    /// Read using the trusted, bounded receive operation supplied by the caller.
    /// The returned context belongs to the exact receiving endpoint, regardless
    /// of message contents. Any receive failure revokes that endpoint.
    pub fn read<T>(&mut self, id: RuntimeReceiverId, receive: impl FnOnce(&mut R) -> io::Result<T>) -> io::Result<(T, &A)> {
        if self.closed {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "runtime connection closed"));
        }
        let (receiver, _) = self.entries.get_mut(&id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "runtime receiver closed or unknown"))?;
        match receive(receiver) {
            Ok(value) => Ok((value, &self.entries.get(&id).expect("entry remains exclusively borrowed").1)),
            Err(error) => {
                self.revoke(id);
                Err(error)
            }
        }
    }

    /// Called before replacing the endpoint's authority or on channel closure.
    /// A new endpoint always receives a different identity.
    pub fn revoke(&mut self, id: RuntimeReceiverId) {
        self.entries.remove(&id);
    }

    /// Permanently close this connection's receiver table, releasing all
    /// remaining owned endpoints and preventing new registrations.
    pub fn close(&mut self) {
        self.closed = true;
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    type Receiver = VecDeque<&'static str>;
    type Authority = (&'static str, u64);

    fn receive(rx: &mut Receiver) -> io::Result<&'static str> {
        rx.pop_front().ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))
    }

    #[test]
    fn attaches_only_the_scope_owned_by_the_receiver() {
        let mut registry = RuntimeReceivers::<Receiver, Authority>::new(2).unwrap();
        let a = registry.register(VecDeque::from(["one", "two"]), ("alpha", 1)).unwrap();
        let b = registry.register(VecDeque::from(["three"]), ("beta", 1)).unwrap();
        assert_ne!(a, b);
        assert_eq!(registry.read(a, receive).unwrap(), ("one", &("alpha", 1)));
        assert_eq!(registry.read(b, receive).unwrap(), ("three", &("beta", 1)));
        assert_eq!(registry.read(a, receive).unwrap(), ("two", &("alpha", 1)));
    }

    #[test]
    fn revoked_or_failed_receiver_cannot_be_reused() {
        let mut registry = RuntimeReceivers::<Receiver, Authority>::new(1).unwrap();
        let first = registry.register(VecDeque::new(), ("alpha", 1)).unwrap();
        assert_eq!(registry.read(first, receive).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        let second = registry.register(VecDeque::from(["next"]), ("alpha", 2)).unwrap();
        assert_ne!(first, second);
        assert_eq!(registry.read(first, |_| -> io::Result<()> { panic!("closed receiver invoked") }).unwrap_err().kind(), io::ErrorKind::NotFound);
        registry.revoke(second);
        assert_eq!(registry.read(second, |_| -> io::Result<()> { panic!("revoked receiver invoked") }).unwrap_err().kind(), io::ErrorKind::NotFound);
        let third = registry.register(VecDeque::from(["again"]), ("alpha", 3)).unwrap();
        assert_ne!(third, second);
        assert_eq!(registry.read(third, receive).unwrap(), ("again", &("alpha", 3)));
    }

    #[test]
    fn receiver_identity_is_unique_across_registries() {
        let mut a = RuntimeReceivers::<Receiver, Authority>::new(1).unwrap();
        let mut b = RuntimeReceivers::<Receiver, Authority>::new(1).unwrap();
        let one = a.register(VecDeque::from(["one"]), ("alpha", 1)).unwrap();
        let two = b.register(VecDeque::from(["two"]), ("beta", 1)).unwrap();
        assert_ne!(one, two);
        assert_eq!(b.read(one, receive).unwrap_err().kind(), io::ErrorKind::NotFound);
        b.revoke(one);
        assert_eq!(b.read(two, receive).unwrap(), ("two", &("beta", 1)));
    }

    struct Tracked(Rc<Cell<usize>>);
    impl Drop for Tracked {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    #[test]
    fn closing_a_connection_releases_receivers_and_is_irreversible() {
        let drops = Rc::new(Cell::new(0));
        let mut registry = RuntimeReceivers::<Tracked, Authority>::new(2).unwrap();
        let first = registry.register(Tracked(drops.clone()), ("alpha", 1)).unwrap();
        registry.register(Tracked(drops.clone()), ("beta", 1)).unwrap();
        registry.close();
        registry.close();
        assert_eq!(drops.get(), 2);
        assert_eq!(registry.read(first, |_| -> io::Result<()> { panic!("closed endpoint invoked") }).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(registry.register(Tracked(drops.clone()), ("alpha", 2)).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(drops.get(), 3);
    }

    #[test]
    fn bounded_registry_owns_each_receiver_until_revoked_or_dropped() {
        assert!(RuntimeReceivers::<Tracked, Authority>::new(0).is_err());
        assert!(RuntimeReceivers::<Tracked, Authority>::new(4097).is_err());
        let drops = Rc::new(Cell::new(0));
        let mut registry = RuntimeReceivers::<Tracked, Authority>::new(1).unwrap();
        let first = registry.register(Tracked(drops.clone()), ("alpha", 1)).unwrap();
        assert!(registry.register(Tracked(drops.clone()), ("beta", 1)).is_err());
        assert_eq!(drops.get(), 1);
        registry.revoke(first);
        assert_eq!(drops.get(), 2);
        registry.register(Tracked(drops.clone()), ("beta", 1)).unwrap();
        drop(registry);
        assert_eq!(drops.get(), 3);
    }
}
