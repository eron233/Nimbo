//! The browser-owned storage boundary for downloads, independent of Servo.
//!
//! Servo 0.9.0 has a request-interception hook but no public download/response-body
//! delegate. This module therefore **does not fetch URLs**, start downloads from a
//! page, or bypass the navigation gate. A future trusted download controller must
//! validate the requesting origin, obtain the user's explicit destination consent,
//! and supply transfer chunks from an authorized, bounded response. It must handle
//! transport timeouts/cancellation and HTTP status/length validation itself.
//!
//! Files are never executed or opened automatically. We publish a complete file
//! without replacing an existing one; unsupported filesystems fail safely rather
//! than fall back to a visible partially written destination.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_PART: AtomicU64 = AtomicU64::new(0);

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

/// A server-suggested name is merely a hint. Never interpret it as a path,
/// Windows device name, or alternate data stream, even on a non-Windows test host.
/// Names containing direction controls are also refused to avoid disguised extensions.
pub fn suggested_filename(hint: &str) -> String {
    if valid_filename(hint) { hint.to_owned() } else { "download".into() }
}

fn valid_filename(name: &str) -> bool {
    if name.is_empty() || name.encode_utf16().count() > 255
        || name.ends_with(['.', ' '])
        || name.chars().any(|c| c.is_control() || matches!(
            c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                | '\u{061c}' | '\u{200e}' | '\u{200f}'
                | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        ))
    {
        return false;
    }

    // Windows recognizes reserved names even when followed by a file extension.
    let stem = name.split('.').next().unwrap_or_default().trim_end_matches(' ').to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$") {
        return false;
    }
    for prefix in ["COM", "LPT"] {
        if let Some(suffix) = stem.strip_prefix(prefix)
            && matches!(suffix, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
        {
            return false;
        }
    }
    true
}

/// Created from a response's untrusted filename suggestion. No file is opened.
/// The storage API expects to be called by trusted browser code, never directly
/// from an IPC message whose path or user activation came from page content.
pub struct DownloadOffer {
    suggestion: String,
}

impl DownloadOffer {
    pub fn new(untrusted_hint: &str) -> Self {
        Self { suggestion: suggested_filename(untrusted_hint) }
    }

    pub fn suggestion(&self) -> &str {
        &self.suggestion
    }

    /// Called only after explicit consent for the exact named destination.
    /// Resolves the existing directory at consent time, requires a new file with local-drive path syntax, and imposes a caller-defined maximum number of bytes.
    /// Does not create directories or write any files.
    pub fn confirm(self, destination: &Path, limit: u64) -> io::Result<ApprovedDownload> {
        if limit == 0 || !destination.is_absolute() {
            return Err(invalid("download needs a positive limit and an absolute destination"));
        }
        #[cfg(windows)]
        if !local_drive(destination, false) {
            return Err(invalid("download destination needs a local Windows drive"));
        }
        let mut leaf = None;
        for component in destination.components() {
            match component {
                Component::Normal(part) if part.to_str().is_some_and(valid_filename) => leaf = Some(part),
                Component::Prefix(_) | Component::RootDir => {}
                _ => return Err(invalid("invalid download destination component")),
            }
        }
        let filename = destination.file_name().filter(|part| leaf == Some(*part))
            .ok_or_else(|| invalid("download needs a valid filename"))?;
        let folder = destination.parent().ok_or_else(|| invalid("download needs an existing folder"))?;
        let folder = folder.canonicalize()?;
        if !folder.is_dir() {
            return Err(invalid("download destination must be a directory"));
        }
        #[cfg(windows)]
        if !local_drive(&folder, true) {
            return Err(invalid("resolved download folder is not on a local Windows drive"));
        }
        let final_path = folder.join(filename);
        refuse_existing(&final_path)?;
        Ok(ApprovedDownload { final_path, folder, limit })
    }
}

#[cfg(windows)]
// This is a path-syntax check, not proof that a drive letter is not mapped
// to a network location or that a directory cannot be replaced by a reparse
// point. The future Windows download broker must validate the destination
// handle/volume after consent; this laboratory sink is not wired to pages.
fn local_drive(path: &Path, resolved: bool) -> bool {
    use std::path::Prefix;
    match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(_) => true,
            Prefix::VerbatimDisk(_) => resolved,
            _ => false, // UNC and Win32 device namespaces never become download paths.
        },
        _ => false,
    }
}

fn refuse_existing(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(io::Error::new(io::ErrorKind::AlreadyExists, "download destination already exists")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// An approved destination is consumed exactly once to start a transfer.
pub struct ApprovedDownload {
    final_path: PathBuf,
    folder: PathBuf,
    limit: u64,
}

impl ApprovedDownload {
    /// The caller must pass the trusted response's declared body length when
    /// available. An unknown length still has the configured maximum.
    pub fn start(self, expected: Option<u64>) -> io::Result<DownloadTransfer> {
        if expected.is_some_and(|length| length > self.limit) {
            return Err(invalid("declared download length exceeds the limit"));
        }
        refuse_existing(&self.final_path)?;
        // Exclusive creation in the same directory: no overwriting a file
        // owned by another transfer, and publication stays on the same volume.
        for _ in 0..128 {
            let part = self.folder.join(format!(
                ".nimbo-download-{}-{}.part",
                std::process::id(),
                NEXT_PART.fetch_add(1, Ordering::Relaxed),
            ));
            match OpenOptions::new().write(true).create_new(true).open(&part) {
                Ok(file) => return Ok(DownloadTransfer {
                    final_path: self.final_path,
                    partial: Some(part),
                    file: Some(file),
                    limit: self.limit,
                    expected,
                    received: 0,
                }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "cannot allocate a download staging file"))
    }
}

/// Incremental sink: memory is proportional to the caller's chunk, not the file.
/// Failure or cancellation poisons the transfer and removes the staging file.
/// Drop attempts the same cleanup; a process crash may leave a .part file.
pub struct DownloadTransfer {
    final_path: PathBuf,
    partial: Option<PathBuf>,
    file: Option<File>,
    limit: u64,
    expected: Option<u64>,
    received: u64,
}

impl DownloadTransfer {
    pub fn received(&self) -> u64 {
        self.received
    }

    pub fn push(&mut self, chunk: &[u8]) -> io::Result<()> {
        if self.file.is_none() {
            return Err(io::Error::other("download is no longer active"));
        }
        let next = self.received.checked_add(chunk.len() as u64)
            .filter(|next| *next <= self.limit && self.expected.is_none_or(|length| *next <= length));
        let Some(next) = next else {
            let _ = self.discard();
            return Err(invalid("download exceeded its expected length or byte limit"));
        };
        let result = self.file.as_mut().expect("active transfer").write_all(chunk);
        if let Err(error) = result {
            let _ = self.discard();
            return Err(error);
        }
        self.received = next;
        Ok(())
    }

    pub fn cancel(mut self) -> io::Result<()> {
        self.discard()
    }

    /// Called only when the trusted transport has verified the response is
    /// complete. No automatic retry or replacement of an existing destination.
    /// On NTFS, hard linking the completed staging file is atomic and exclusive.
    /// No fallback to copy or rename-overwrite on unsupported filesystems.
    pub fn finish(mut self) -> io::Result<SavedDownload> {
        if self.expected.is_some_and(|length| length != self.received) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "download length mismatch"));
        }
        let file = self.file.take().ok_or_else(|| io::Error::other("download is no longer active"))?;
        file.sync_all()?;
        drop(file);
        let partial = self.partial.as_ref().ok_or_else(|| io::Error::other("no download staging file"))?;
        // Mark download content as originating from the untrusted web zone on
        // Windows, conservatively even for a laboratory response. Don't launch it.
        mark_untrusted(partial)?;
        fs::hard_link(partial, &self.final_path)?;
        // Publication has succeeded. Report cleanup failure separately so the
        // user does not mistake an already-saved file for a failed download.
        let cleanup_warning = self.discard().err().map(|error| error.to_string());
        Ok(SavedDownload { path: self.final_path.clone(), bytes: self.received, cleanup_warning })
    }

    fn discard(&mut self) -> io::Result<()> {
        drop(self.file.take());
        if let Some(partial) = self.partial.as_ref() {
            match fs::remove_file(partial) {
                Ok(()) => self.partial = None,
                Err(error) if error.kind() == io::ErrorKind::NotFound => self.partial = None,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

impl Drop for DownloadTransfer {
    fn drop(&mut self) {
        let _ = self.discard();
    }
}

/// Result usable by browser chrome without handing a file back to page content.
pub struct SavedDownload {
    pub path: PathBuf,
    pub bytes: u64,
    pub cleanup_warning: Option<String>,
}

#[cfg(windows)]
fn mark_untrusted(path: &Path) -> io::Result<()> {
    // The staging file was created exclusively by this transfer. NTFS streams
    // are attached to the file, so the zone metadata survives the hard link.
    // Fail closed if writing the mark is not supported or permitted.
    let mut zone = path.as_os_str().to_owned();
    zone.push(":Zone.Identifier");
    let mut file = OpenOptions::new().write(true).create(true).truncate(true).open(PathBuf::from(zone))?;
    file.write_all(b"[ZoneTransfer]\r\nZoneId=3\r\n")?;
    file.sync_all()
}

#[cfg(not(windows))]
fn mark_untrusted(_path: &Path) -> io::Result<()> {
    // Portable state/transfer tests only; Windows is the sole active product target.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::atomic::{AtomicU64, Ordering}};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            loop {
                let dir = std::env::temp_dir().join(format!(
                    "nimbo-download-test-{}-{}", std::process::id(),
                    NEXT_DIR.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&dir) {
                    Ok(()) => return Self(dir),
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(err) => panic!("fixture: {err}"),
                }
            }
        }
        fn path(&self, name: &str) -> PathBuf { self.0.join(name) }
        fn entries(&self) -> usize { fs::read_dir(&self.0).unwrap().count() }
    }
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn suggestions_never_name_windows_devices_paths_or_streams() {
        for hint in [
            "", ".", "..", "../report.pdf", "C:\\report.pdf", "report.pdf:stream",
            "a\\b.txt", "a/b.txt", "CON", "nUl.txt", "AUX .log", "LPT2.pdf", "COM¹.txt",
            "CONIN$.txt", "bad?.txt", "file.", "file ", "a\u{202e}txt.exe", "\0",
            &"a".repeat(256),
        ] {
            assert_eq!(suggested_filename(hint), "download", "{hint:?}");
        }
        for name in ["relatório final.pdf", "arquivo.zip", "photo-2026.png", "file..txt"] {
            assert_eq!(suggested_filename(name), name);
        }
    }

    #[test]
    fn only_explicit_absolute_destination_can_be_confirmed_without_writing() {
        let fixture = Fixture::new();
        assert!(DownloadOffer::new("file.txt").confirm(Path::new("file.txt"), 100).is_err());
        assert!(DownloadOffer::new("file.txt").confirm(&fixture.path("NUL.txt"), 100).is_err());
        assert!(DownloadOffer::new("file.txt").confirm(&fixture.path("file.txt"), 0).is_err());
        let approved = DownloadOffer::new("../untrusted").confirm(&fixture.path("chosen.txt"), 100).unwrap();
        drop(approved);
        assert_eq!(fixture.entries(), 0);
    }

    #[test]
    fn synthetic_chunks_are_saved_only_when_explicitly_committed() {
        let fixture = Fixture::new();
        let final_path = fixture.path("fixture.txt");
        let mut transfer = DownloadOffer::new("../evil").confirm(&final_path, 64).unwrap().start(Some(6)).unwrap();
        transfer.push(b"ab").unwrap();
        transfer.push(b"cdef").unwrap();
        assert_eq!(transfer.received(), 6);
        assert!(!final_path.exists());
        let saved = transfer.finish().unwrap();
        assert_eq!(saved.bytes, 6);
        assert_eq!(saved.path, final_path.canonicalize().unwrap());
        assert_eq!(fs::read(&final_path).unwrap(), b"abcdef");
        assert_eq!(fixture.entries(), 1);
        #[cfg(windows)]
        {
            let mut zone = final_path.as_os_str().to_owned();
            zone.push(":Zone.Identifier");
            assert!(fs::read_to_string(PathBuf::from(zone)).unwrap().contains("ZoneId=3"));
        }
    }

    #[test]
    fn expected_length_and_resource_limits_are_enforced_and_partial_removed() {
        let fixture = Fixture::new();
        let final_path = fixture.path("fixture.bin");
        assert!(DownloadOffer::new("fixture.bin").confirm(&final_path, 4).unwrap().start(Some(5)).is_err());
        assert_eq!(fixture.entries(), 0);

        let mut transfer = DownloadOffer::new("fixture.bin").confirm(&final_path, 4).unwrap().start(None).unwrap();
        transfer.push(b"abc").unwrap();
        assert!(transfer.push(b"de").is_err());
        assert!(transfer.push(b"d").is_err(), "a failed transfer must stay failed");
        assert!(transfer.finish().is_err());
        assert_eq!(fixture.entries(), 0);

        let mut transfer = DownloadOffer::new("fixture.bin").confirm(&final_path, 64).unwrap().start(Some(6)).unwrap();
        transfer.push(b"abc").unwrap();
        assert!(transfer.finish().is_err(), "truncated stream must not publish");
        assert_eq!(fixture.entries(), 0);

        let mut transfer = DownloadOffer::new("fixture.bin").confirm(&final_path, 64).unwrap().start(Some(2)).unwrap();
        assert!(transfer.push(b"abc").is_err(), "cannot exceed declared content length");
        drop(transfer);
        assert_eq!(fixture.entries(), 0);
    }

    #[test]
    fn explicit_cancel_and_drop_leave_no_final_or_partial_file() {
        let fixture = Fixture::new();
        let path = fixture.path("cancelled.txt");
        let mut transfer = DownloadOffer::new("cancelled.txt").confirm(&path, 64).unwrap().start(None).unwrap();
        transfer.push(b"unfinished").unwrap();
        transfer.cancel().unwrap();
        assert_eq!(fixture.entries(), 0);

        let mut transfer = DownloadOffer::new("cancelled.txt").confirm(&path, 64).unwrap().start(None).unwrap();
        transfer.push(b"unfinished").unwrap();
        drop(transfer);
        assert_eq!(fixture.entries(), 0);
    }

    #[test]
    fn neither_existing_destination_nor_one_created_during_transfer_is_overwritten() {
        let fixture = Fixture::new();
        let path = fixture.path("report.txt");
        fs::write(&path, b"existing").unwrap();
        assert!(DownloadOffer::new("report.txt").confirm(&path, 100).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"existing");
        fs::remove_file(&path).unwrap();

        let mut transfer = DownloadOffer::new("report.txt").confirm(&path, 100).unwrap().start(Some(3)).unwrap();
        transfer.push(b"new").unwrap();
        fs::write(&path, b"racing writer").unwrap();
        assert!(transfer.finish().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"racing writer");
        assert_eq!(fixture.entries(), 1);
    }
}
