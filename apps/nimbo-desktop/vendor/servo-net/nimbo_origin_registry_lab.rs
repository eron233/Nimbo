/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Test-only design contract for the next runtime IPC boundary. The receiver
// identity and pipeline generation must be supplied by the trusted broker,
// not by fields inside RequestBuilder. This registry is NOT installed in Servo.
#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Grant {
        pipe: u64,
        generation: u64,
        origin: String,
    }

    #[derive(Default)]
    struct Registry {
        active: HashMap<u64, Grant>, // trusted receiver identity -> grant
        retired: HashSet<u64>, // a stale sender must never gain a new origin
    }

    impl Registry {
        fn register(&mut self, receiver: u64, grant: Grant) -> bool {
            if self.active.contains_key(&receiver) || self.retired.contains(&receiver) {
                return false;
            }
            self.active.insert(receiver, grant);
            true
        }

        fn authorizes(&self, observed_receiver: u64, claim: &Grant) -> bool {
            self.active.get(&observed_receiver) == Some(claim)
        }

        fn revoke(&mut self, receiver: u64) {
            self.active.remove(&receiver);
            self.retired.insert(receiver);
        }
    }

    #[test]
    fn source_origin_authority_lives_on_receiver_not_request_fields() {
        let mut registry = Registry::default();
        let a = Grant { pipe: 1, generation: 1, origin: "http://127.0.0.1:8001".into() };
        let b = Grant { pipe: 2, generation: 1, origin: "http://127.0.0.1:8002".into() };
        assert!(registry.register(10, a.clone()));
        assert!(registry.register(11, b.clone()));
        assert!(registry.authorizes(10, &a));
        assert!(!registry.authorizes(10, &b));
        assert!(!registry.authorizes(99, &a));
        assert!(!registry.register(10, b.clone()));
        registry.revoke(10);
        assert!(!registry.authorizes(10, &a));
        let next = Grant { generation: 2, ..a.clone() };
        assert!(!registry.register(10, next.clone()));
        assert!(registry.register(12, next.clone()));
        assert!(!registry.authorizes(10, &next));
        assert!(!registry.authorizes(12, &a));
        assert!(registry.authorizes(12, &next));
    }
}
