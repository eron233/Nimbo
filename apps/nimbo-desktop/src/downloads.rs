//! The browser-owned storage boundary for downloads, independent of Servo.
//!
//! This module **does not fetch URLs** or bypass the navigation gate. The
//! trusted response broker must validate the requesting origin, obtain explicit
//! destination consent and supply bounded chunks from the authorized response.
//! It handles transport cancellation and response completeness separately.
//!
//! Files are never executed or opened automatically. We publish a complete file
//! without replacing an existing one. On Windows, fixed local NTFS volumes
//! only; reparse points are refused and handle-relative operations prevent
//! path redirection. Unsupported filesystems fail rather than copy/overwrite.
use std::fs::File;
#[cfg(not(windows))]
use std::fs::{self, OpenOptions};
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
        if !local_drive(destination) {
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
        #[cfg(windows)]
        {
            let pinned = windows::PinnedDirectory::open(folder)?;
            pinned.ensure_absent(filename)?;
            let final_path = pinned.path.join(filename);
            Ok(ApprovedDownload { final_path, pinned, limit })
        }
        #[cfg(not(windows))]
        {
            let folder = folder.canonicalize()?;
            if !folder.is_dir() {
                return Err(invalid("download destination must be a directory"));
            }
            let final_path = folder.join(filename);
            refuse_existing(&final_path)?;
            Ok(ApprovedDownload { final_path, folder, limit })
        }
    }
}

#[cfg(windows)]
// Reject network/device path syntax before opening any destination handles.
// The Windows sink separately verifies the actual pinned local volume.
fn local_drive(path: &Path) -> bool {
    use std::path::Prefix;
    match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(_) => true,
            Prefix::VerbatimDisk(_) => false,
            _ => false, // UNC and Win32 device namespaces never become download paths.
        },
        _ => false,
    }
}

#[cfg(not(windows))]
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
    #[cfg(not(windows))]
    folder: PathBuf,
    #[cfg(windows)]
    pinned: windows::PinnedDirectory,
    limit: u64,
}

impl ApprovedDownload {
    /// The caller must pass the trusted response's declared body length when
    /// available. An unknown length still has the configured maximum.
    pub fn start(self, expected: Option<u64>) -> io::Result<DownloadTransfer> {
        if expected.is_some_and(|length| length > self.limit) {
            return Err(invalid("declared download length exceeds the limit"));
        }
        #[cfg(windows)]
        {
            self.pinned.ensure_absent(self.final_path.file_name().ok_or_else(|| invalid("missing filename"))?)?;
            for _ in 0..128 {
                let name = format!(".nimbo-download-{}-{}.part", std::process::id(), NEXT_PART.fetch_add(1, Ordering::Relaxed));
                match self.pinned.create_stage(&name) {
                    Ok(file) => return Ok(DownloadTransfer {
                        final_path: self.final_path, pinned: self.pinned, stage_name: name,
                        file: Some(file), limit: self.limit, expected, received: 0,
                    }),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error),
                }
            }
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "cannot allocate a download staging file"));
        }
        #[cfg(not(windows))]
        {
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
}

/// Incremental sink: memory is proportional to the caller's chunk, not the file.
/// Failure or cancellation poisons the transfer and removes the staging file.
/// Drop attempts the same cleanup; a process crash may leave a .part file.
pub struct DownloadTransfer {
    final_path: PathBuf,
    #[cfg(not(windows))]
    partial: Option<PathBuf>,
    #[cfg(windows)]
    pinned: windows::PinnedDirectory,
    #[cfg(windows)]
    stage_name: String,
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
    /// On Windows, rename the still-open file relative to the pinned directory,
    /// with ReplaceIfExists=false. No copy or overwrite fallback.
    pub fn finish(mut self) -> io::Result<SavedDownload> {
        if self.expected.is_some_and(|length| length != self.received) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "download length mismatch"));
        }
        #[cfg(windows)]
        {
            let file = self.file.as_ref().ok_or_else(|| io::Error::other("download is no longer active"))?;
            file.sync_all().map_err(|err| windows::operation_error("flush staging stream", err))?;
            let filename = self.final_path.file_name().ok_or_else(|| invalid("missing filename"))?;
            self.pinned.publish(file, &self.stage_name, filename)?;
            // Publication renamed the exact file, so Drop must not delete it.
            drop(self.file.take());
            return Ok(SavedDownload { path: self.final_path.clone(), bytes: self.received, cleanup_warning: None });
        }
        #[cfg(not(windows))]
        {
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
    }

    fn discard(&mut self) -> io::Result<()> {
        #[cfg(windows)]
        {
            if let Some(file) = self.file.take() {
                // Delete only the file object this transfer acquired. Never
                // resolve a pathname again during error/cancel cleanup.
                windows::discard(&file)?;
            }
            return Ok(());
        }
        #[cfg(not(windows))]
        {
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

#[cfg(not(windows))]
fn mark_untrusted(_path: &Path) -> io::Result<()> {
    // Portable state/transfer tests only; Windows is the sole active product target.
    Ok(())
}


#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    //! The standalone Windows tests use rustc without a Cargo dependency.
    //! Only the minimal Win32/NT declarations used here are bound directly.
    use super::{invalid, io, File, Path, PathBuf, Component, Write};
    use std::{ffi::{c_void, OsStr, OsString}, mem::size_of, os::windows::{
        ffi::{OsStrExt, OsStringExt}, fs::{MetadataExt, OpenOptionsExt}, io::{AsRawHandle, FromRawHandle},
    }, ptr::null_mut};
    use std::fs::OpenOptions;

    type Handle = *mut c_void;
    const REPARSE: u32 = 0x400;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_LIST_DIRECTORY: u32 = 1;
    const FILE_TRAVERSE: u32 = 0x20;
    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const DELETE: u32 = 0x1_0000;
    const SYNCHRONIZE: u32 = 0x10_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const SHARE_READ: u32 = 1;
    const SHARE_WRITE: u32 = 2;
    const SHARE_DELETE: u32 = 4;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
    const FILE_OPEN: u32 = 1;
    const FILE_CREATE: u32 = 2;
    const FILE_DIRECTORY_FILE: u32 = 1;
    const FILE_NON_DIRECTORY_FILE: u32 = 0x40;
    const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x20;
    const FILE_OPEN_REPARSE_POINT: u32 = 0x20_0000;
    const OBJ_CASE_INSENSITIVE: u32 = 0x40;
    const OBJ_DONT_REPARSE: u32 = 0x1000;

    #[repr(C)]
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: *mut u16,
    }
    #[repr(C)]
    struct ObjectAttributes {
        length: u32,
        root_directory: Handle,
        object_name: *mut UnicodeString,
        attributes: u32,
        security_descriptor: *mut c_void,
        security_quality_of_service: *mut c_void,
    }
    #[repr(C)]
    struct IoStatusBlock { status_or_pointer: usize, information: usize }

    // Native FILE_RENAME_INFORMATION has a trailing UTF-16 array. On
    // Windows x64 the union is four bytes; flags=0 is ReplaceIfExists=FALSE.
    // Allow two extra UTF-16 units for native minimum size/padding and NUL.
    #[repr(C)]
    struct RenameInfo {
        flags: u32,
        root_directory: Handle,
        file_name_length: u32,
        file_name: [u16; 257],
    }

    #[repr(C)]
    struct RenameInfoBase {
        flags: u32,
        root_directory: Handle,
        file_name_length: u32,
        file_name: [u16; 1],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetVolumeInformationByHandleW(file: Handle, volume_name: *mut u16, volume_size: u32,
            serial: *mut u32, max_component: *mut u32, flags: *mut u32,
            filesystem_name: *mut u16, filesystem_size: u32) -> i32;
        fn GetFinalPathNameByHandleW(file: Handle, path: *mut u16, size: u32, flags: u32) -> u32;
        fn SetFileInformationByHandle(file: Handle, class: i32, data: *const c_void, size: u32) -> i32;
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtCreateFile(
            file: *mut Handle, access: u32, attrs: *mut ObjectAttributes,
            status: *mut IoStatusBlock, allocation: *mut i64, file_attributes: u32,
            share: u32, disposition: u32, options: u32,
            ea_buffer: *mut c_void, ea_length: u32,
        ) -> i32;
        fn NtSetInformationFile(file: Handle, status: *mut IoStatusBlock,
            information: *const c_void, length: u32, information_class: i32) -> i32;
        fn RtlNtStatusToDosError(status: i32) -> u32;
    }

    pub(super) fn operation_error(operation: &'static str, error: io::Error) -> io::Error {
        // Windows API errors have no local path; retain category and code.
        io::Error::new(error.kind(), format!("{operation}: {error}"))
    }

    fn native_error(operation: &'static str, status: i32) -> io::Error {
        // SAFETY: pure NTSTATUS-to-Win32 mapping.
        let code = unsafe { RtlNtStatusToDosError(status) };
        let error = io::Error::from_raw_os_error(code as i32);
        io::Error::new(error.kind(), format!("{operation}: NTSTATUS 0x{:08X}; {error}", status as u32))
    }

    // No name-based reopen through the mutable directory tree. NT's
    // RootDirectory member resolves each single component against the
    // previously acquired directory handle. OBJ_DONT_REPARSE forbids
    // redirection, and opening the actual reparse object is rejected below.
    fn relative(parent: &File, name: &OsStr, access: u32, share: u32, disposition: u32, options: u32) -> io::Result<File> {
        let mut units: Vec<u16> = name.encode_wide().collect();
        let length = u16::try_from(units.len().checked_mul(2).ok_or_else(|| invalid("name too long"))?)
            .map_err(|_| invalid("name too long"))?;
        if units.is_empty() || units.contains(&0) { return Err(invalid("invalid relative name")); }
        let mut name = UnicodeString { length, maximum_length: length, buffer: units.as_mut_ptr() };
        let mut attrs = ObjectAttributes {
            length: size_of::<ObjectAttributes>() as u32, root_directory: parent.as_raw_handle(),
            object_name: &mut name, attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
            security_descriptor: null_mut(), security_quality_of_service: null_mut(),
        };
        let mut file = null_mut();
        let mut status = IoStatusBlock { status_or_pointer: 0, information: 0 };
        // SAFETY: structures match NT ABI, buffer is live and length counted,
        // parent owns live directory handle, optional allocation/EA are null.
        let result = unsafe { NtCreateFile(&mut file, access | SYNCHRONIZE, &mut attrs, &mut status,
            null_mut(), FILE_ATTRIBUTE_NORMAL, share, disposition,
            options | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT, null_mut(), 0) };
        if result < 0 {
            // SAFETY: pure conversion of an NTSTATUS to the Win32 error code.
            return Err(io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(result) } as i32));
        }
        if file.is_null() { return Err(io::Error::other("missing Windows file handle")); }
        // SAFETY: NtCreateFile succeeded and transferred ownership of the handle.
        Ok(unsafe { File::from_raw_handle(file) })
    }

    fn handle_path(file: &File, flags: u32) -> io::Result<PathBuf> {
        let mut units = vec![0u16; 32768];
        // SAFETY: live handle and bounded writable UTF-16 buffer.
        let n = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), units.as_mut_ptr(), units.len() as u32, flags) };
        if n == 0 { return Err(io::Error::last_os_error()); }
        if n as usize >= units.len() { return Err(invalid("Windows path too long")); }
        Ok(OsString::from_wide(&units[..n as usize]).into())
    }

    fn check_directory(file: &File) -> io::Result<()> {
        let info = file.metadata()?;
        if !info.is_dir() || info.file_attributes() & REPARSE != 0 {
            return Err(invalid("download directories must not be reparse points"));
        }
        Ok(())
    }

    pub(super) struct PinnedDirectory {
        // Deny delete on every opened ancestor while streaming. The
        // directory objects (not path lookups) are used for writes/rename.
        ancestors: Vec<File>,
        pub(super) path: PathBuf,
    }

    impl PinnedDirectory {
        pub(super) fn open(folder: &Path) -> io::Result<Self> {
            let mut children = folder.components();
            let Some(Component::Prefix(prefix)) = children.next() else { return Err(invalid("missing drive")); };
            let std::path::Prefix::Disk(letter) = prefix.kind() else { return Err(invalid("not a local drive")); };
            if !matches!(children.next(), Some(Component::RootDir)) { return Err(invalid("missing root")); }
            let root = format!("{}:\\", char::from(letter));
            let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
            // SAFETY: NUL-terminated drive-root string.
            if unsafe { GetDriveTypeW(wide.as_ptr()) } != 3 { return Err(invalid("downloads require a fixed local drive")); }
            let drive = OpenOptions::new().access_mode(FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES)
                .share_mode(SHARE_READ | SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(&root)?;
            check_directory(&drive)?;
            // Fail before streaming if the volume cannot carry MOTW. Require
            // NTFS, the Windows filesystem for which the rename/ADS behavior
            // and test fixture are defined.
            let mut filesystem = [0u16; 32];
            let mut features = 0u32;
            // SAFETY: valid drive handle, optional outputs null, live and
            // correctly sized filesystem-name/flags output buffers.
            if unsafe { GetVolumeInformationByHandleW(drive.as_raw_handle(), null_mut(), 0,
                null_mut(), null_mut(), &mut features, filesystem.as_mut_ptr(), filesystem.len() as u32) } == 0
            {
                return Err(io::Error::last_os_error());
            }
            let end = filesystem.iter().position(|unit| *unit == 0).ok_or_else(|| invalid("invalid volume response"))?;
            if features & 0x0004_0000 == 0 || !String::from_utf16_lossy(&filesystem[..end]).eq_ignore_ascii_case("NTFS") {
                return Err(invalid("downloads require local NTFS with named streams"));
            }
            // VOLUME_NAME_GUID=1 is unavailable on network volumes. Requiring
            // the volume root (rather than a subdirectory) also rejects SUBST
            // aliases that point elsewhere in a volume.
            let guid = handle_path(&drive, 1)?;
            if guid.components().count() != 2 || !matches!(guid.components().next(),
                Some(Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Verbatim(_)))
            {
                return Err(invalid("download drive is not a local volume root"));
            }
            // Reject a changed/mapped DOS root even if it aliases another
            // volume's root. The subsequent traversal is entirely handle-relative.
            let canonical = handle_path(&drive, 0)?;
            let expected = format!("\\\\?\\{}:\\", char::from(letter));
            if !canonical.as_os_str().to_string_lossy().eq_ignore_ascii_case(&expected) {
                return Err(invalid("download drive mapping changed"));
            }
            let mut ancestors = vec![drive];
            for component in children {
                if ancestors.len() >= 128 { return Err(invalid("download folder is too deeply nested")); }
                let Component::Normal(child) = component else { return Err(invalid("invalid directory component")); };
                let next = relative(ancestors.last().unwrap(), child,
                    FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES,
                    SHARE_READ | SHARE_WRITE, FILE_OPEN, FILE_DIRECTORY_FILE)?;
                check_directory(&next)?;
                ancestors.push(next);
            }
            let path = handle_path(ancestors.last().unwrap(), 0)?;
            if !super::local_drive_display(&path, letter) { return Err(invalid("download directory changed volume")); }
            Ok(Self { ancestors, path })
        }

        fn dir(&self) -> &File { self.ancestors.last().expect("pinned directory") }

        pub(super) fn ensure_absent(&self, name: &OsStr) -> io::Result<()> {
            match relative(self.dir(), name, FILE_READ_ATTRIBUTES, SHARE_READ | SHARE_WRITE | SHARE_DELETE, FILE_OPEN, 0) {
                Ok(_) => Err(io::Error::new(io::ErrorKind::AlreadyExists, "download destination already exists")),
                Err(error) if error.raw_os_error() == Some(2) => Ok(()), // ERROR_FILE_NOT_FOUND only
                Err(error) => Err(error),
            }
        }

        pub(super) fn create_stage(&self, name: &str) -> io::Result<File> {
            let file = relative(self.dir(), OsStr::new(name), GENERIC_WRITE | DELETE | FILE_READ_ATTRIBUTES,
                0, FILE_CREATE, FILE_NON_DIRECTORY_FILE)?;
            let metadata = file.metadata();
            if !metadata.is_ok_and(|m| m.is_file() && m.file_attributes() & REPARSE == 0) {
                let _ = discard(&file);
                return Err(invalid("invalid download staging object"));
            }
            Ok(file)
        }

        pub(super) fn publish(&self, file: &File, stage: &str, name: &OsStr) -> io::Result<()> {
            // Exclusive ADS creation via the pinned directory. The main
            // stream remains open with no sharing, so no replacement of the
            // staging name is possible. Sharing DELETE on the ADS permits
            // renaming the main file, and denying writes protects MOTW until
            // publication. Fail closed on filesystems without named streams.
            let zone_name = format!("{stage}:Zone.Identifier");
            let mut zone = relative(self.dir(), OsStr::new(&zone_name), GENERIC_WRITE,
                SHARE_DELETE, FILE_CREATE, FILE_NON_DIRECTORY_FILE)
                .map_err(|err| operation_error("create MOTW stream", err))?;
            zone.write_all(b"[ZoneTransfer]\r\nZoneId=3\r\n")
                .map_err(|err| operation_error("write MOTW stream", err))?;
            zone.sync_all().map_err(|err| operation_error("flush MOTW stream", err))?;

            let units: Vec<u16> = name.encode_wide().collect();
            if units.is_empty() || units.len() > 255 { return Err(invalid("invalid destination name")); }
            // Win32 SetFileInformationByHandle(FileRenameInfo) returned
            // ERROR_INVALID_PARAMETER with a non-null RootDirectory in Windows
            // CI. Use the documented native same-directory form instead:
            // RootDirectory=NULL + simple leaf, with the source handle retained.
            // The kernel keeps the original parent; no pathname is reopened.
            // https://learn.microsoft.com/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_file_rename_information
            let mut info = RenameInfo { flags: 0, root_directory: null_mut(),
                file_name_length: (units.len() * 2) as u32, file_name: [0;257] };
            info.file_name[..units.len()].copy_from_slice(&units);
            // Native contract requires sizeof(FILE_RENAME_INFORMATION) plus
            // the exact filename byte length; buffer includes padding/NUL.
            let length = size_of::<RenameInfoBase>() + units.len() * 2;
            debug_assert!(length <= size_of::<RenameInfo>());
            let mut status = IoStatusBlock { status_or_pointer: 0, information: 0 };
            // SAFETY: live synchronous DELETE-capable source handle; simple
            // validated leaf, exact byte count and aligned repr(C) buffer.
            // FileRenameInformation=10, ReplaceIfExists=FALSE. No existing
            // destination, regardless of object type, can be overwritten.
            let result = unsafe { NtSetInformationFile(file.as_raw_handle(), &mut status,
                (&info as *const RenameInfo).cast(), length as u32, 10) };
            if result < 0 {
                return Err(native_error("publish same-directory rename", result));
            }
            Ok(())
        }
    }

    pub(super) fn discard(file: &File) -> io::Result<()> {
        let delete: u8 = 1;
        // SAFETY: live handle opened for DELETE; FILE_DISPOSITION_INFO is
        // one Windows BOOLEAN. Class 4 schedules deletion at close by identity.
        if unsafe { SetFileInformationByHandle(file.as_raw_handle(), 4, (&delete as *const u8).cast(), size_of::<u8>() as u32) } == 0 {
            return Err(operation_error("discard staging stream", io::Error::last_os_error()));
        }
        Ok(())
    }
}

#[cfg(windows)]
fn local_drive_display(path: &Path, letter: u8) -> bool {
    matches!(path.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), std::path::Prefix::VerbatimDisk(found) if found.eq_ignore_ascii_case(&letter)))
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

    #[cfg(windows)]
    #[test]
    fn pinned_parent_and_staging_file_cannot_be_replaced_during_transfer() {
        let fixture = Fixture::new();
        let folder = fixture.path("approved");
        let moved = fixture.path("moved");
        fs::create_dir(&folder).unwrap();
        let final_path = folder.join("file.bin");
        let approved = DownloadOffer::new("file.bin").confirm(&final_path, 64).unwrap();
        assert!(fs::rename(&folder, &moved).is_err(), "approved directory is pinned at consent");
        let mut transfer = approved.start(Some(3)).unwrap();
        let stage = fs::read_dir(&folder).unwrap().next().unwrap().unwrap().path();
        assert!(fs::rename(&stage, folder.join("replacement.part")).is_err(), "stage is pinned");
        assert!(fs::remove_file(&stage).is_err(), "stage cannot be removed by pathname");
        assert!(fs::rename(&folder, &moved).is_err(), "parent remains pinned while streaming");
        transfer.push(b"new").unwrap();
        transfer.finish().unwrap();
        assert_eq!(fs::read(&final_path).unwrap(), b"new");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        // No pin leaks after the transfer has finished.
        fs::rename(&folder, &moved).unwrap();
        assert_eq!(fs::read(moved.join("file.bin")).unwrap(), b"new");
    }

    #[cfg(windows)]
    #[test]
    fn directory_reparse_points_and_nested_reparse_points_are_refused() {
        let fixture = Fixture::new();
        let real = fixture.path("target");
        let alias = fixture.path("alias");
        fs::create_dir(&real).unwrap();
        fs::create_dir(real.join("nested")).unwrap();
        // A junction is a reparse point and doesn't need symbolic-link
        // privilege. The test paths are generated local synthetic fixtures.
        let output = std::process::Command::new("cmd.exe")
            .args(["/D", "/C", "mklink", "/J"])
            .arg(&alias).arg(&real).output().expect("create test junction");
        assert!(output.status.success(), "junction fixture failed");
        assert!(DownloadOffer::new("file.bin").confirm(&alias.join("file.bin"), 64).is_err());
        assert!(DownloadOffer::new("file.bin").confirm(&alias.join("nested").join("file.bin"), 64).is_err());
        assert_eq!(fs::read_dir(real.join("nested")).unwrap().count(), 0);
        fs::remove_dir(&alias).unwrap();
    }

}
