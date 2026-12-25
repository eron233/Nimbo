//! Broker-owned transfer permits: no actual OS handle is needed to test ownership,
//! lifetime and quotas. Windows process isolation is exercised by attacks.rs.
use nimbo_isolation::{TransferBroker, TransferToken};
use std::time::Duration;

#[test]
fn permits_are_connection_bound_single_use_and_unforgeable_by_guessing() {
    let mut broker = TransferBroker::new(4, 4, Duration::from_secs(30)).unwrap();
    let a = broker.connect().unwrap();
    let b = broker.connect().unwrap();
    let token = broker.issue(a, 17).unwrap();
    let mut forged = token.to_bytes();
    forged[0] ^= 1;
    assert_eq!(broker.redeem(a, TransferToken::from_bytes(forged)), None);
    assert_eq!(broker.redeem(b, token), None);
    assert_eq!(broker.redeem(a, token), Some(17));
    assert_eq!(broker.redeem(a, token), None);
}

#[test]
fn disconnect_revokes_all_pending_transfers_and_identity_is_not_reused() {
    let mut broker = TransferBroker::new(2, 2, Duration::from_secs(30)).unwrap();
    let a = broker.connect().unwrap();
    let token = broker.issue(a, 1).unwrap();
    broker.disconnect(a);
    let b = broker.connect().unwrap();
    assert_ne!(a, b);
    assert!(broker.issue(a, 2).is_err());
    assert_eq!(broker.redeem(b, token), None);
    assert_eq!(broker.redeem(a, token), None);
    assert!(broker.issue(b, 3).is_ok());
}

#[test]
fn rejects_excess_pending_transfers_and_preserves_other_connections() {
    let mut broker = TransferBroker::new(3, 2, Duration::from_secs(30)).unwrap();
    let a = broker.connect().unwrap();
    let b = broker.connect().unwrap();
    let first = broker.issue(a, 10).unwrap();
    let _second = broker.issue(a, 20).unwrap();
    assert!(broker.issue(a, 30).is_err());
    let _third = broker.issue(b, 40).unwrap();
    assert!(broker.issue(b, 50).is_err());
    assert_eq!(broker.redeem(a, first), Some(10));
    assert!(broker.issue(b, 60).is_ok());
}

#[test]
fn expired_permits_cannot_be_redeemed_and_capacity_is_reclaimed() {
    let mut broker = TransferBroker::new(1, 1, Duration::from_millis(20)).unwrap();
    let a = broker.connect().unwrap();
    let token = broker.issue(a, 7).unwrap();
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(broker.redeem(a, token), None);
    assert!(broker.issue(a, 9).is_ok());
}

#[test]
fn invalid_limits_are_rejected() {
    assert!(TransferBroker::<u32>::new(0, 1, Duration::from_secs(1)).is_err());
    assert!(TransferBroker::<u32>::new(2, 3, Duration::from_secs(1)).is_err());
    assert!(TransferBroker::<u32>::new(2, 0, Duration::from_secs(1)).is_err());
    assert!(TransferBroker::<u32>::new(2, 1, Duration::ZERO).is_err());
}
