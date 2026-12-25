//! Windows page isolation and the browser-owned transfer permit registry.
//!
//! The registry is deliberately portable so its authorization rules can be tested
//! independently; the Windows launcher remains the real process boundary.
mod transfer;

pub use transfer::{ConnectionId, TransferBroker, TransferToken};

#[cfg(windows)]
mod control_pipe;
#[cfg(windows)]
mod launcher;
#[cfg(windows)]
pub use launcher::{ControlledPage, Page, start};
