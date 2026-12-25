/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Test-only proof of a future broker invariant. This is not a file-opening
// API in the running browser and does not authenticate a real renderer yet.
#[cfg(test)]
mod tests {
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Read, Seek, SeekFrom};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // In production the identity must be attached to a trusted channel,
    // not provided as a field by the renderer.
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct BrokerPrincipal(u64);

    struct HandleGrant {
        principal: BrokerPrincipal,
        file: Option<File>,
    }

    impl HandleGrant {
        fn read(&mut self, channel: BrokerPrincipal) -> io::Result<String> {
            if self.principal != channel {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            let file = self.file.as_mut().ok_or(io::ErrorKind::PermissionDenied)?;
            file.seek(SeekFrom::Start(0))?;
            let mut data = String::new();
            file.read_to_string(&mut data)?;
            Ok(data)
        }

        fn revoke(&mut self) {
            self.file.take();
        }
    }

    struct Fixture(PathBuf);
    static NEXT: AtomicUsize = AtomicUsize::new(0);

    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "nimbo-handle-proof-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            // Do not reuse or delete a pre-existing path.
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn handle_grant_stays_with_selected_object_and_channel() {
        let fixture = Fixture::new();
        let selected = fixture.0.join("chosen.txt");
        let moved = fixture.0.join("renamed.txt");
        fs::write(&selected, "synthetic selected object").unwrap();
        let mut options = OpenOptions::new();
        options.read(true);
        // Permit the fixture to rename the selected file while its read
        // handle stays open. Explicit Win32 share flags are local to this test.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0x1 | 0x2 | 0x4); // READ | WRITE | DELETE
        }
        let mut grant = HandleGrant {
            principal: BrokerPrincipal(1),
            file: Some(options.open(&selected).unwrap()),
        };
        fs::rename(&selected, &moved).unwrap();
        fs::write(&selected, "synthetic replacement object").unwrap();

        assert_eq!(
            grant.read(BrokerPrincipal(2)).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            grant.read(BrokerPrincipal(1)).unwrap(),
            "synthetic selected object"
        );
        grant.revoke();
        assert_eq!(
            grant.read(BrokerPrincipal(1)).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}
