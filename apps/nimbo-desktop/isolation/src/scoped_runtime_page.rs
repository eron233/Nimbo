//! Browser-owned lifetime for the isolated control bridge and runtime receivers.
//! The caller must still create and validate the matching endpoint pair and
//! supply the authoritative scope; this type does not implement Servo dispatch.
use crate::{IpcOobBatch, IpcOobWire, IpcPageBridge, RuntimeReceiverId, RuntimeReceivers};
use std::io;
use std::os::windows::io::OwnedHandle;
use std::time::Duration;

fn closed() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "isolated runtime page closed")
}

/// Owns one control connection and its bounded receiver table. A detected
/// child exit or control failure is terminal: receivers cannot outlive that
/// page or be registered again. There is no background polling thread;
/// callers must observe completion and use bounded receive operations.
pub struct ScopedRuntimePage<R, A> {
    bridge: Option<IpcPageBridge>,
    receivers: RuntimeReceivers<R, A>,
}

impl<R, A> ScopedRuntimePage<R, A> {
    pub fn new(bridge: IpcPageBridge, limit: usize) -> io::Result<Self> {
        if bridge.is_closed() {
            return Err(closed());
        }
        Ok(Self { bridge: Some(bridge), receivers: RuntimeReceivers::new(limit)? })
    }

    pub fn is_closed(&self) -> bool {
        self.bridge.is_none()
    }

    // One teardown path: drop local endpoint ownership before the bridge
    // revokes pending grants and releases the associated page.
    pub fn close(&mut self) {
        self.receivers.close();
        drop(self.bridge.take());
    }

    pub fn wait(&mut self, milliseconds: u32) -> io::Result<Option<u32>> {
        let result = self.bridge.as_ref().ok_or_else(closed)?.wait(milliseconds);
        if !matches!(result, Ok(None)) {
            self.close();
        }
        result
    }

    fn require_live(&mut self) -> io::Result<()> {
        match self.wait(0)? {
            None => Ok(()),
            Some(_) => Err(closed()),
        }
    }

    /// Register browser-owned receivers before offering their corresponding
    /// child endpoints. Failed setup aborts the connection rather than leaving
    /// a partially configured runtime page.
    pub fn register(&mut self, receiver: R, scope: A) -> io::Result<RuntimeReceiverId> {
        self.require_live()?;
        let result = self.receivers.register(receiver, scope);
        if result.is_err() {
            self.close();
        }
        result
    }

    pub fn issue_oob(&mut self, batch: IpcOobBatch<OwnedHandle>) -> io::Result<IpcOobWire> {
        self.require_live()?;
        let result = self.bridge.as_ref().ok_or_else(closed)?.issue_oob(batch);
        if result.is_err() {
            self.close();
        }
        result
    }

    pub fn announce(&mut self, wire: &IpcOobWire, timeout: Duration) -> io::Result<()> {
        self.require_live()?;
        let result = self.bridge.as_mut().ok_or_else(closed)?.announce(wire, timeout);
        if result.is_err() {
            self.close();
        }
        result
    }

    pub fn serve_one(&mut self, timeout: Duration) -> io::Result<()> {
        self.require_live()?;
        let result = self.bridge.as_mut().ok_or_else(closed)?.serve_one(timeout);
        if result.is_err() {
            self.close();
        }
        result
    }

    /// A receiver-level failure revokes that receiver, as before; detected
    /// page-level failure closes the whole registry. The callback must have
    /// a bounded deadline and may not obtain an authority from the wire.
    pub fn read<T>(&mut self, id: RuntimeReceiverId, receive: impl FnOnce(&mut R) -> io::Result<T>) -> io::Result<(T, &A)> {
        self.require_live()?;
        self.receivers.read(id, receive)
    }

    pub fn revoke(&mut self, id: RuntimeReceiverId) {
        self.receivers.revoke(id);
    }
}

impl<R, A> Drop for ScopedRuntimePage<R, A> {
    fn drop(&mut self) {
        self.close();
    }
}
