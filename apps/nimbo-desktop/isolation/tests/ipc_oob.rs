//! The Windows ipc-channel OOB shape (channels, shared memory, large message)
//! using broker-owned resources and capability-only messages.
use nimbo_isolation::{
    IpcChannel, IpcChannelRole, IpcMemory, IpcOobBatch, IpcOobLimits, IpcOobWire,
    IpcResourceBroker, TransferToken,
};
use std::time::Duration;

fn broker() -> IpcResourceBroker<u8> {
    IpcResourceBroker::new(
        16,
        8,
        Duration::from_secs(30),
        IpcOobLimits::new(1024, 2048, 4096).unwrap(),
    ).unwrap()
}

fn batch() -> IpcOobBatch<u8> {
    IpcOobBatch {
        channels: vec![
            IpcChannel { handle: 1, role: IpcChannelRole::Sender },
            IpcChannel { handle: 2, role: IpcChannelRole::Receiver },
        ],
        shared_memory: vec![IpcMemory { handle: 3, length: 1024 }],
        big_data: Some(IpcMemory { handle: 4, length: 4096 }),
    }
}

#[test]
fn wire_has_only_tokens_and_returns_authoritative_metadata() {
    let mut broker = broker();
    let owner = broker.connect().unwrap();
    let source = batch();
    let wire = broker.issue_oob(owner, source).unwrap();
    assert_eq!(wire.as_bytes().len(), 8 + 4 * 16);
    let received = broker.redeem_oob(owner, wire.as_bytes()).unwrap();
    assert_eq!(received, batch());
    assert!(broker.redeem_oob(owner, wire.as_bytes()).is_err());
}

#[test]
fn cross_connection_forgery_and_repeated_tokens_are_atomic() {
    let mut broker = broker();
    let owner = broker.connect().unwrap();
    let other = broker.connect().unwrap();
    let wire = broker.issue_oob(owner, batch()).unwrap();
    assert!(broker.redeem_oob(other, wire.as_bytes()).is_err());

    // A forged final token must not consume the earlier three valid ones.
    let mut bad = wire.as_bytes().to_vec();
    *bad.last_mut().unwrap() ^= 1;
    assert!(broker.redeem_oob(owner, &bad).is_err());

    // Duplicate one token in the frame, including across descriptor categories.
    let mut bad = wire.as_bytes().to_vec();
    let first = bad[8..24].to_vec();
    bad[40..56].copy_from_slice(&first);
    assert!(broker.redeem_oob(owner, &bad).is_err());

    assert_eq!(broker.redeem_oob(owner, wire.as_bytes()).unwrap(), batch());
}

#[test]
fn token_from_wrong_descriptor_category_is_not_consumed() {
    let mut broker = broker();
    let owner = broker.connect().unwrap();
    let wire = broker.issue_oob(owner, batch()).unwrap();
    let mut bad = wire.as_bytes().to_vec();
    // Change the classification from 2 channels + 1 shared memory to 1+2,
    // keeping exact length and all valid, distinct capabilities.
    bad[4] = 1;
    bad[5] = 2;
    assert!(broker.redeem_oob(owner, &bad).is_err());
    assert_eq!(broker.redeem_oob(owner, wire.as_bytes()).unwrap(), batch());
}

#[test]
fn a_normal_size_mixed_or_partial_batch_cannot_be_redeemed() {
    let mut broker = broker();
    let owner = broker.connect().unwrap();
    let first = broker.issue_oob(owner, IpcOobBatch {
        channels: vec![
            IpcChannel { handle: 1, role: IpcChannelRole::Sender },
            IpcChannel { handle: 2, role: IpcChannelRole::Receiver },
        ],
        ..IpcOobBatch::default()
    }).unwrap();
    let second = broker.issue_oob(owner, IpcOobBatch {
        channels: vec![IpcChannel { handle: 3, role: IpcChannelRole::Receiver }],
        ..IpcOobBatch::default()
    }).unwrap();

    let tokens = first.channel_tokens();
    let subset = IpcOobWire::new(&tokens[..1], &[], None).unwrap();
    assert!(broker.redeem_oob(owner, subset.as_bytes()).is_err());
    let reversed = IpcOobWire::new(&[tokens[1], tokens[0]], &[], None).unwrap();
    assert!(broker.redeem_oob(owner, reversed.as_bytes()).is_err());
    let mixed = IpcOobWire::new(&[tokens[0], second.channel_tokens()[0]], &[], None).unwrap();
    assert!(broker.redeem_oob(owner, mixed.as_bytes()).is_err());

    assert_eq!(broker.redeem_oob(owner, first.as_bytes()).unwrap().channels.len(), 2);
    assert_eq!(broker.redeem_oob(owner, second.as_bytes()).unwrap().channels.len(), 1);
}

#[test]
fn exact_size_and_reserved_fields_reject_malformed_or_legacy_frames() {
    let token = TransferToken::from_bytes([0xAB; 16]);
    let wire = IpcOobWire::new(&[token], &[], None).unwrap();
    let data = wire.as_bytes();
    for length in 0..data.len() {
        assert!(IpcOobWire::decode(&data[..length]).is_err());
    }
    let mut extra = data.to_vec();
    extra.push(0);
    assert!(IpcOobWire::decode(&extra).is_err());
    for (offset, value) in [(0, 0), (4, 255), (5, 255), (6, 2), (7, 1)] {
        let mut bad = data.to_vec();
        bad[offset] = value;
        assert!(IpcOobWire::decode(&bad).is_err());
    }
    // A PID / raw handle sequence from legacy postcard format is never accepted.
    assert!(IpcOobWire::decode(&[1, 0, 0, 0, 2, 0, 0, 0]).is_err());
    assert!(IpcOobWire::new(&[token, token], &[], None).is_err());
    assert!(IpcOobWire::new(&[], &[], None).is_err());
}

#[test]
fn validates_sizes_before_minting_and_before_redeeming_combined_batches() {
    let mut broker = broker();
    let owner = broker.connect().unwrap();
    let mut too_large = batch();
    too_large.shared_memory[0].length = 1025;
    assert!(broker.issue_oob(owner, too_large).is_err());
    let mut too_large = batch();
    too_large.big_data.as_mut().unwrap().length = 4097;
    assert!(broker.issue_oob(owner, too_large).is_err());

    let mut too_large = IpcOobBatch::default();
    too_large.shared_memory = (1..=3).map(|handle| IpcMemory { handle, length: 1024 }).collect();
    assert!(broker.issue_oob(owner, too_large).is_err());

    // Individually acceptable resources may be combined into an oversized frame.
    let first = broker.issue_oob(owner, IpcOobBatch {
        shared_memory: vec![IpcMemory { handle: 5, length: 1024 }, IpcMemory { handle: 6, length: 1024 }],
        ..IpcOobBatch::default()
    }).unwrap();
    let second = broker.issue_oob(owner, IpcOobBatch {
        shared_memory: vec![IpcMemory { handle: 7, length: 1024 }],
        ..IpcOobBatch::default()
    }).unwrap();
    let mut tokens = first.shared_memory_tokens().to_vec();
    tokens.extend_from_slice(second.shared_memory_tokens());
    let combined = IpcOobWire::new(&[], &tokens, None).unwrap();
    assert!(broker.redeem_oob(owner, combined.as_bytes()).is_err());
    assert_eq!(broker.redeem_oob(owner, first.as_bytes()).unwrap().shared_memory.len(), 2);
    assert_eq!(broker.redeem_oob(owner, second.as_bytes()).unwrap().shared_memory.len(), 1);
}

#[test]
fn quota_failure_never_leaks_partial_permits() {
    let mut broker = IpcResourceBroker::<u8>::new(
        4, 4, Duration::from_secs(30), IpcOobLimits::new(1024, 2048, 4096).unwrap()
    ).unwrap();
    let owner = broker.connect().unwrap();
    let mut too_many = batch();
    too_many.channels.push(IpcChannel { handle: 5, role: IpcChannelRole::Sender });
    assert!(broker.issue_oob(owner, too_many).is_err());
    // If issuance partially minted four permits above, this valid batch fails.
    let valid = broker.issue_oob(owner, batch()).unwrap();
    assert_eq!(broker.redeem_oob(owner, valid.as_bytes()).unwrap(), batch());
}

#[test]
fn disconnect_revokes_bundle_without_reusing_identity() {
    let mut broker = broker();
    let old = broker.connect().unwrap();
    let wire = broker.issue_oob(old, batch()).unwrap();
    broker.disconnect(old);
    let fresh = broker.connect().unwrap();
    assert_ne!(old, fresh);
    assert!(broker.redeem_oob(fresh, wire.as_bytes()).is_err());
    assert!(broker.redeem_oob(old, wire.as_bytes()).is_err());
}

#[cfg(windows)]
#[test]
fn real_windows_pipe_endpoints_are_owned_and_function_after_redeem() {
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::windows::io::OwnedHandle;

    let (reader, writer) = std::io::pipe().unwrap();
    let mut broker = IpcResourceBroker::<OwnedHandle>::new(
        4, 4, Duration::from_secs(30), IpcOobLimits::new(1024, 2048, 4096).unwrap()
    ).unwrap();
    let owner = broker.connect().unwrap();
    let other = broker.connect().unwrap();
    let wire = broker.issue_oob(owner, IpcOobBatch {
        channels: vec![
            IpcChannel { handle: reader.into(), role: IpcChannelRole::Receiver },
            IpcChannel { handle: writer.into(), role: IpcChannelRole::Sender },
        ],
        ..IpcOobBatch::default()
    }).unwrap();
    assert!(broker.redeem_oob(other, wire.as_bytes()).is_err());
    let received = broker.redeem_oob(owner, wire.as_bytes()).unwrap();
    let mut endpoints = received.channels.into_iter();
    let reader = endpoints.next().unwrap();
    let writer = endpoints.next().unwrap();
    assert_eq!(reader.role, IpcChannelRole::Receiver);
    assert_eq!(writer.role, IpcChannelRole::Sender);
    let mut writer = File::from(writer.handle);
    let mut reader = File::from(reader.handle);
    writer.write_all(b"ipc").unwrap();
    let mut bytes = [0; 3];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"ipc");
}
