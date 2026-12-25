/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Partition {
    Public,
    Private,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Route {
    pub(crate) partition: Partition,
    admin: bool,
}

impl Route {
    /// Use receiver identities assigned when the trusted broker creates its
    /// channels. No message-supplied ID or claimed authority is consulted.
    pub(crate) fn select<T: Eq>(
        received: &T,
        public: &T,
        private: &T,
        public_admin: &T,
        private_admin: &T,
    ) -> Option<Self> {
        let (partition, admin) = if received == public {
            (Partition::Public, false)
        } else if received == private {
            (Partition::Private, false)
        } else if received == public_admin {
            (Partition::Public, true)
        } else if received == private_admin {
            (Partition::Private, true)
        } else {
            return None;
        };
        Some(Self { partition, admin })
    }

    pub(crate) fn permits(self, requires_admin: bool) -> bool {
        self.admin == requires_admin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routing_is_partition_and_receiver_bound() {
        for (receiver, partition, admin) in [
            (10, Partition::Public, false),
            (11, Partition::Private, false),
            (12, Partition::Public, true),
            (13, Partition::Private, true),
        ] {
            let route = Route::select(&receiver, &10, &11, &12, &13).unwrap();
            assert_eq!(route.partition, partition);
            assert!(route.permits(admin));
            assert!(!route.permits(!admin));
        }
        assert_eq!(Route::select(&99, &10, &11, &12, &13), None);
    }
}
