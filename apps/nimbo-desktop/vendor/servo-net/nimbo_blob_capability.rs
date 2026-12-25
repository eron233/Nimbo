/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::collections::HashMap;
use std::hash::Hash;

// Cap the number of live claims per backing entry, including refreshes.
// A held token may be serialized more than once, but cannot mint without limit.
const MAX_LIVE_CLAIMS: usize = 4096;

pub(crate) struct CapabilitySet<T> {
    claimed: HashMap<T, T>, // token -> exact original Blob ID
}

impl<T> Default for CapabilitySet<T> {
    fn default() -> Self {
        Self { claimed: HashMap::new() }
    }
}

impl<T: Eq + Hash + Copy> CapabilitySet<T> {
    pub(crate) fn issue(&mut self, blob: T, token: T) -> bool {
        if self.claimed.len() >= MAX_LIVE_CLAIMS || self.claimed.contains_key(&token) {
            return false;
        }
        self.claimed.insert(token, blob);
        true
    }

    pub(crate) fn refresh(&mut self, blob: T, held: T, replacement: T) -> bool {
        // The exact requested Blob, not just its backing store, must match.
        self.claimed.get(&held) == Some(&blob) && self.issue(blob, replacement)
    }

    pub(crate) fn revoke(&mut self, blob: T, token: T) -> bool {
        if self.claimed.get(&token) != Some(&blob) {
            return false;
        }
        self.claimed.remove(&token);
        true
    }

    // Existing backing-data lookup; full origin and slice authorization is
    // separate from this refresh/revocation change.
    pub(crate) fn contains(&self, token: &T) -> bool {
        self.claimed.contains_key(token)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.claimed.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_requires_a_live_token_for_the_exact_blob() {
        let mut claims = CapabilitySet::default();
        assert!(claims.issue(1, 100));
        assert!(!claims.refresh(1, 999, 101));
        assert!(!claims.refresh(2, 100, 101));
        assert!(claims.refresh(1, 100, 101));
        assert!(claims.contains(&100));
        assert!(claims.contains(&101));
        assert!(!claims.revoke(2, 101));
        assert!(claims.revoke(1, 101));
        assert!(!claims.refresh(1, 101, 102));
        assert!(claims.revoke(1, 100));
        assert!(claims.is_empty());
    }

    #[test]
    fn claims_do_not_overwrite_and_growth_is_bounded() {
        let mut claims = CapabilitySet::default();
        assert!(claims.issue(1, 100));
        assert!(!claims.issue(2, 100));
        for token in 101..100 + MAX_LIVE_CLAIMS {
            assert!(claims.refresh(1, 100, token));
        }
        assert!(!claims.refresh(1, 100, 100 + MAX_LIVE_CLAIMS));
        assert!(claims.revoke(1, 101));
        assert!(claims.refresh(1, 100, 100 + MAX_LIVE_CLAIMS));
    }
}
