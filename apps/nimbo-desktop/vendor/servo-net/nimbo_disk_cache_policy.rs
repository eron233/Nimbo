/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::path::PathBuf;

pub(crate) fn disk_cache_path(temporary_storage: bool, configured: String) -> Option<PathBuf> {
    // Temporary engines (Nimbo private windows) must never create or
    // reuse a persistent HTTP disk cache, regardless of cache assignment.
    // The normal in-memory cache stays available.
    if temporary_storage || configured.is_empty() {
        None
    } else {
        Some(configured.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_engine_has_no_disk_cache_path() {
        assert_eq!(disk_cache_path(true, String::new()), None);
        assert_eq!(disk_cache_path(true, "synthetic-cache.sqlite3".into()), None);
    }

    #[test]
    fn persistent_engine_preserves_explicit_cache_policy() {
        assert_eq!(disk_cache_path(false, String::new()), None);
        assert_eq!(disk_cache_path(false, "synthetic-cache.sqlite3".into()),
            Some(PathBuf::from("synthetic-cache.sqlite3")));
    }
}
