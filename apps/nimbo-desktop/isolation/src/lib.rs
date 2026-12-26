//! Windows page isolation and the browser-owned transfer permit registry.
//!
//! The registry is deliberately portable so its authorization rules can be tested
//! independently; the Windows launcher remains the real process boundary.
mod transfer;
mod ipc_oob;
mod runtime_receivers;
pub use runtime_receivers::{RuntimeReceiverId, RuntimeReceivers};

pub use transfer::{ConnectionId, TransferBroker, TransferToken};
pub use ipc_oob::{
    IpcChannel, IpcChannelRole, IpcMemory, IpcOobBatch, IpcOobLimits, IpcOobWire,
    IpcResourceBroker, IPC_OOB_MAX_RESOURCES, IPC_OOB_MAX_WIRE_BYTES,
};

#[cfg(windows)]
mod control_pipe;
#[cfg(windows)]
mod launcher;
#[cfg(windows)]
pub use launcher::{ControlledPage, Page, PageExitObserver, start};

#[cfg(windows)]
mod ipc_bridge;
#[cfg(windows)]
pub use ipc_bridge::{IpcChildClient, IpcPageBridge};

#[cfg(windows)]
mod scoped_runtime_page;
#[cfg(windows)]
pub use scoped_runtime_page::ScopedRuntimePage;
