//! Windows-only browser-owned credential vault.
//!
//! DPAPI provides authenticated protection at rest for the current Windows user.
//! The DPAPI entropy also binds ciphertext to the canonical profile directory;
//! moving or copying a vault to a different profile is deliberately not a migration.
//! There is no plaintext fallback, custom cryptography, machine-wide key, import,
//! network access or access to any other browser's credentials. This is not a
//! defence against malware running as the same Windows user.
//!
//! The browser parent must derive the origin from trusted navigation state,
//! request explicit user consent before storing/filling a credential, and never
//! give renderer processes the vault path or arbitrary lookup capability. Private
//! windows must not construct the persistent vault. These integration gates are
//! outside this independent module.
#![cfg(windows)]
#![deny(unsafe_op_in_unsafe_fn)]

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU64, Ordering};

use url::Url;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, GetDriveTypeW,
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use zeroize::{Zeroize, Zeroizing};

pub mod management;

const OUTER_MAGIC: &[u8; 8] = b"NMBVLT1\0";
const PAYLOAD_MAGIC: &[u8; 8] = b"NMBCRD1\0";
const ENTROPY: &[u8] = b"Nimbo credential vault / DPAPI / v1"; // domain separation, not a secret
const MAX_PLAIN: usize = 1024 * 1024;
const MAX_BLOB: usize = MAX_PLAIN + 64 * 1024;
const MAX_FILE: usize = 12 + MAX_BLOB;
const MAX_ENTRIES: usize = 512;
const MAX_ORIGIN: usize = 2048;
const MAX_USERNAME: usize = 1024;
const MAX_PASSWORD: usize = 16 * 1024;
const DRIVE_FIXED: u32 = 3; // GetDriveTypeW documented return value
static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "invalid vault input")
}

fn corrupt() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid or unsupported vault data")
}

/// Deliberately no Debug, Display, Clone, or implicit dereference. Borrow
/// plaintext only for an explicit, approved browser-parent operation.
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(value: String) -> io::Result<Self> {
        let value = Zeroizing::new(value);
        if value.is_empty() || value.len() > MAX_PASSWORD || value.contains('\0') {
            return Err(invalid());
        }
        Ok(Self(value))
    }

    /// Decode a native password field with one exact allocation. The caller
    /// must wipe the UTF-16 input buffer; this value wipes its own allocation.
    pub fn from_utf16(value: &[u16]) -> io::Result<Self> {
        if value.is_empty() || value.len() > MAX_PASSWORD || value.contains(&0) {
            return Err(invalid());
        }
        let bytes = char::decode_utf16(value.iter().copied()).try_fold(0usize, |n, c| {
            c.map(|c| n + c.len_utf8()).map_err(|_| invalid())
        })?;
        if bytes > MAX_PASSWORD { return Err(invalid()); }
        let mut text = Zeroizing::new(String::with_capacity(bytes));
        for c in char::decode_utf16(value.iter().copied()) {
            text.push(c.map_err(|_| invalid())?);
        }
        Ok(Self(text))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// Browser-parent credential storage. No in-memory cache of decrypted records.
/// Every operation opens a short-lived exclusive Windows file lock, validates
/// and decrypts the existing envelope, and drops temporary secrets afterward.
pub struct Vault {
    directory: PathBuf,
    file: PathBuf,
    lock_file: PathBuf,
    entropy: Vec<u8>,
}

struct Record {
    origin: String,
    username: String,
    secret: Secret,
}

impl Vault {
    /// Use an existing, trusted profile directory on a fixed local Windows drive.
    /// No directory creation, secret reads or writes at construction.
    pub fn open(profile: &Path) -> io::Result<Self> {
        if !profile.is_absolute() || !fixed_drive(profile) {
            return Err(invalid());
        }
        let directory = profile.canonicalize()?;
        if !directory.is_dir() || !fixed_drive(&directory) {
            return Err(invalid());
        }
        // The path is not a key; additional entropy prevents accidentally
        // activating another profile's vault copied by the same Windows user.
        let mut entropy = ENTROPY.to_vec();
        for unit in directory.as_os_str().encode_wide() {
            entropy.extend_from_slice(&unit.to_le_bytes());
        }
        let file = directory.join("credentials.dpapi");
        let lock_file = directory.join("credentials.lock");
        Ok(Self { directory, file, lock_file, entropy })
    }

    /// Insert or replace a credential for this canonical HTTPS origin and
    /// exact username. The caller must present and verify the consent prompt.
    pub fn put(&mut self, url: &str, username: &str, secret: Secret) -> io::Result<()> {
        let origin = origin(url)?;
        check_username(username)?;
        let _lock = self.lock()?;
        let mut records = self.load()?;
        if let Some(record) = records.iter_mut().find(|r| r.origin == origin && r.username == username) {
            record.secret = secret;
        } else {
            if records.len() >= MAX_ENTRIES {
                return Err(invalid());
            }
            records.push(Record { origin, username: username.to_owned(), secret });
        }
        self.persist(&records)
    }

    /// Exact canonical HTTPS origin and username only. Never expose to a page
    /// before the trusted browser checks the actual document and user consent.
    pub fn get(&self, url: &str, username: &str) -> io::Result<Option<Secret>> {
        let origin = origin(url)?;
        check_username(username)?;
        let _lock = self.lock()?;
        Ok(self.load()?.into_iter()
            .find(|record| record.origin == origin && record.username == username)
            .map(|record| record.secret))
    }

    pub fn remove(&mut self, url: &str, username: &str) -> io::Result<bool> {
        let origin = origin(url)?;
        check_username(username)?;
        let _lock = self.lock()?;
        let mut records = self.load()?;
        if let Some(index) = records.iter().position(|record| record.origin == origin && record.username == username) {
            records.swap_remove(index);
            self.persist(&records)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Explicit local management only; return identifiers, never secrets.
    pub fn list(&self) -> io::Result<Vec<management::CredentialKey>> {
        let _lock = self.lock()?;
        let mut keys: Vec<_> = self.load()?.into_iter().map(|record| {
            management::CredentialKey { origin: record.origin, username: record.username }
        }).collect();
        keys.sort_unstable();
        Ok(keys)
    }

    fn lock(&self) -> io::Result<File> {
        // A persistent empty file provides a stable rendezvous. Share mode 0
        // excludes another cooperating browser process; Windows releases the
        // handle automatically on crash, avoiding stale create_new locks.
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(false)
            .share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&self.lock_file)?;
        check_regular(&file)?;
        Ok(file)
    }

    fn load(&self) -> io::Result<Vec<Record>> {
        let file = match OpenOptions::new().read(true).share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&self.file)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        check_regular(&file)?;
        if file.metadata()?.len() > MAX_FILE as u64 {
            return Err(corrupt());
        }
        let mut envelope = Vec::new();
        file.take(MAX_FILE as u64 + 1).read_to_end(&mut envelope)?;
        let plaintext = unseal(&envelope, &self.entropy)?;
        decode(&plaintext)
    }

    fn persist(&self, records: &[Record]) -> io::Result<()> {
        let plaintext = encode(records)?;
        let envelope = seal(&plaintext, &self.entropy)?;
        // Exclusive, same-directory staging. The old ciphertext isn't touched
        // until the fully written, flushed replacement is ready.
        for _ in 0..128 {
            let path = self.directory.join(format!(".credentials-{}-{}.tmp",
                std::process::id(), NEXT_TMP.fetch_add(1, Ordering::Relaxed)));
            let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            let mut staged = Staging(Some(path));
            // Close before replacing or before staging cleanup on an IO error.
            let write = file.write_all(&envelope).and_then(|()| file.sync_all());
            drop(file);
            write?;
            let source = wide(staged.0.as_ref().expect("staging path"))?;
            let target = wide(&self.file)?;
            // SAFETY: both arguments are valid NUL-terminated paths in the
            // same directory. No COPY_ALLOWED, so no copy/delete fallback.
            if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } == 0 {
                return Err(io::Error::last_os_error());
            }
            staged.0 = None; // source was moved
            return Ok(());
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "cannot allocate vault staging file"))
    }
}

struct Staging(Option<PathBuf>);
impl Drop for Staging {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() { let _ = fs::remove_file(path); }
    }
}

fn check_regular(file: &File) -> io::Result<()> {
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(invalid());
    }
    Ok(())
}

fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let mut units: Vec<u16> = path.as_os_str().encode_wide().collect();
    if units.contains(&0) { return Err(invalid()); }
    units.push(0);
    Ok(units)
}

fn fixed_drive(path: &Path) -> bool {
    let drive = match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
            _ => return false,
        },
        _ => return false,
    };
    let root = [u16::from(drive), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: NUL-terminated local drive root, no borrowed output.
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED }
}

fn origin(value: &str) -> io::Result<String> {
    if value.len() > 16 * 1024 { return Err(invalid()); }
    let url = Url::parse(value).map_err(|_| invalid())?;
    if url.scheme() != "https" || url.host().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err(invalid());
    }
    let origin = url.origin().ascii_serialization();
    if origin.len() > MAX_ORIGIN { return Err(invalid()); }
    Ok(origin)
}

fn check_username(username: &str) -> io::Result<()> {
    if username.len() > MAX_USERNAME || username.contains('\0') { return Err(invalid()); }
    Ok(())
}

fn encode(records: &[Record]) -> io::Result<Zeroizing<Vec<u8>>> {
    if records.len() > MAX_ENTRIES { return Err(invalid()); }
    // Reserve exactly once, avoiding reallocations of a buffer with plaintext.
    let total = records.iter().try_fold(12usize, |size, record| {
        size.checked_add(12)
            .and_then(|n| n.checked_add(record.origin.len()))
            .and_then(|n| n.checked_add(record.username.len()))
            .and_then(|n| n.checked_add(record.secret.expose().len()))
            .filter(|n| *n <= MAX_PLAIN)
            .ok_or_else(invalid)
    })?;
    let mut bytes = Zeroizing::new(Vec::with_capacity(total));
    bytes.extend_from_slice(PAYLOAD_MAGIC);
    bytes.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for record in records {
        for field in [record.origin.as_bytes(), record.username.as_bytes(), record.secret.expose().as_bytes()] {
            let total = bytes.len().checked_add(4).and_then(|n| n.checked_add(field.len())).ok_or_else(invalid)?;
            if total > MAX_PLAIN { return Err(invalid()); }
            bytes.extend_from_slice(&(field.len() as u32).to_le_bytes());
            bytes.extend_from_slice(field);
        }
    }
    Ok(bytes)
}

fn decode(mut bytes: &[u8]) -> io::Result<Vec<Record>> {
    if bytes.len() > MAX_PLAIN || take(&mut bytes, PAYLOAD_MAGIC.len())? != PAYLOAD_MAGIC {
        return Err(corrupt());
    }
    let count = read_len(&mut bytes)?;
    if count > MAX_ENTRIES { return Err(corrupt()); }
    let mut records = Vec::<Record>::with_capacity(count);
    for _ in 0..count {
        let raw_origin = read_text(&mut bytes, MAX_ORIGIN)?;
        let canonical = origin(raw_origin).map_err(|_| corrupt())?;
        if canonical != raw_origin { return Err(corrupt()); }
        let username = read_text(&mut bytes, MAX_USERNAME)?.to_owned();
        check_username(&username).map_err(|_| corrupt())?;
        if records.iter().any(|r| r.origin == canonical && r.username == username) {
            return Err(corrupt());
        }
        let secret = Secret::new(read_text(&mut bytes, MAX_PASSWORD)?.to_owned()).map_err(|_| corrupt())?;
        records.push(Record { origin: canonical, username, secret });
    }
    if !bytes.is_empty() { return Err(corrupt()); }
    Ok(records)
}

fn take<'a>(bytes: &mut &'a [u8], size: usize) -> io::Result<&'a [u8]> {
    let (first, rest) = bytes.split_at_checked(size).ok_or_else(corrupt)?;
    *bytes = rest;
    Ok(first)
}

fn read_len(bytes: &mut &[u8]) -> io::Result<usize> {
    let len: [u8; 4] = take(bytes, 4)?.try_into().map_err(|_| corrupt())?;
    Ok(u32::from_le_bytes(len) as usize)
}

fn read_text<'a>(bytes: &mut &'a [u8], max: usize) -> io::Result<&'a str> {
    let len = read_len(bytes)?;
    if len > max { return Err(corrupt()); }
    std::str::from_utf8(take(bytes, len)?).map_err(|_| corrupt())
}

fn seal(plaintext: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>> {
    if plaintext.is_empty() || plaintext.len() > MAX_PLAIN { return Err(invalid()); }
    let encrypted = dpapi(plaintext, entropy, true, MAX_BLOB)?;
    let mut envelope = Vec::with_capacity(12 + encrypted.len());
    envelope.extend_from_slice(OUTER_MAGIC);
    envelope.extend_from_slice(&(encrypted.len() as u32).to_le_bytes());
    envelope.extend_from_slice(&encrypted);
    Ok(envelope)
}

fn unseal(mut envelope: &[u8], entropy: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
    if envelope.len() > MAX_FILE || take(&mut envelope, OUTER_MAGIC.len())? != OUTER_MAGIC {
        return Err(corrupt());
    }
    let len = read_len(&mut envelope)?;
    if len == 0 || len > MAX_BLOB || envelope.len() != len { return Err(corrupt()); }
    dpapi(envelope, entropy, false, MAX_PLAIN)
}

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    // DPAPI's input DATA_BLOB uses a mutable pointer type for historic C API
    // reasons; CryptProtectData/CryptUnprotectData only read these input buffers.
    CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() }
}

fn dpapi(input: &[u8], entropy: &[u8], protect: bool, maximum: usize) -> io::Result<Zeroizing<Vec<u8>>> {
    let input = blob(input);
    let entropy = blob(entropy);
    let mut output = DpapiOutput { raw: CRYPT_INTEGER_BLOB::default(), valid: false };
    // SAFETY: input, entropy and output live for the call; reserved/prompt
    // pointers are NULL; no UI or machine-scope flag. OS allocates output.
    let ok = unsafe {
        if protect {
            CryptProtectData(&input, null(), &entropy, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output.raw)
        } else {
            CryptUnprotectData(&input, null_mut(), &entropy, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output.raw)
        }
    };
    if ok == 0 { return Err(io::Error::last_os_error()); }
    output.valid = true;
    let length = output.raw.cbData as usize;
    if output.raw.pbData.is_null() || length == 0 || length > maximum {
        return Err(corrupt());
    }
    // SAFETY: successful DPAPI output points to this initialized buffer.
    let bytes = unsafe { std::slice::from_raw_parts(output.raw.pbData, length) };
    Ok(Zeroizing::new(bytes.to_vec()))
}

struct DpapiOutput {
    raw: CRYPT_INTEGER_BLOB,
    valid: bool,
}
impl Drop for DpapiOutput {
    fn drop(&mut self) {
        if !self.raw.pbData.is_null() {
            // SAFETY: DPAPI allocated the output. On success the length is
            // valid; wipe it before the required LocalFree. On error free any
            // returned allocation without trusting an unsuccessful length.
            unsafe {
                if self.valid {
                    std::slice::from_raw_parts_mut(self.raw.pbData, self.raw.cbData as usize).zeroize();
                }
                LocalFree(self.raw.pbData.cast());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    const FILE: &str = "credentials.dpapi";
    const URL: &str = "https://account.example.test";
    const PASSWORD: &str = "SYNTHETIC-NIMBO-PASSWORD-DO-NOT-USE";
    const USERNAME: &str = "SYNTHETIC-NIMBO-USER";

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            loop {
                let dir = std::env::temp_dir().join(format!("nimbo-vault-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
                match fs::create_dir(&dir) {
                    Ok(()) => return Self(dir),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("fixture: {e}"),
                }
            }
        }
        fn path(&self) -> PathBuf { self.0.join(FILE) }
    }
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    fn synthetic() -> Secret { Secret::new(PASSWORD.to_owned()).unwrap() }

    #[test]
    fn roundtrip_is_current_origin_only_and_ciphertext_has_no_plaintext() {
        let dir = Fixture::new();
        let mut vault = Vault::open(&dir.0).unwrap();
        assert!(!dir.path().exists());
        vault.put(URL, USERNAME, synthetic()).unwrap();
        drop(vault);
        let vault = Vault::open(&dir.0).unwrap();
        assert_eq!(vault.get(&format!("{URL}/sign-in?x=1"), USERNAME).unwrap().unwrap().expose(), PASSWORD);
        assert!(vault.get("https://other.example.test", USERNAME).unwrap().is_none());
        assert!(vault.get("https://account.example.test:8443", USERNAME).unwrap().is_none());
        assert!(vault.get(URL, "another-user").unwrap().is_none());

        let bytes = fs::read(dir.path()).unwrap();
        assert!(!bytes.windows(PASSWORD.len()).any(|w| w == PASSWORD.as_bytes()));
        assert!(!bytes.windows(USERNAME.len()).any(|w| w == USERNAME.as_bytes()));
        assert!(!bytes.windows(URL.len()).any(|w| w == URL.as_bytes()));
    }

    #[test]
    fn copying_ciphertext_to_another_profile_does_not_import_credentials() {
        let first = Fixture::new();
        let second = Fixture::new();
        let mut a = Vault::open(&first.0).unwrap();
        a.put(URL, USERNAME, synthetic()).unwrap();
        fs::copy(first.path(), second.path()).unwrap();
        let mut b = Vault::open(&second.0).unwrap();
        assert!(b.get(URL, USERNAME).is_err());
        assert!(b.put(URL, USERNAME, synthetic()).is_err());
        assert_eq!(a.get(URL, USERNAME).unwrap().unwrap().expose(), PASSWORD);
    }

    #[test]
    fn concurrent_cooperating_browser_cannot_enter_locked_vault() {
        let dir = Fixture::new();
        let first = Vault::open(&dir.0).unwrap();
        let mut second = Vault::open(&dir.0).unwrap();
        let locked = first.lock().unwrap();
        assert!(second.put(URL, USERNAME, synthetic()).is_err());
        assert!(!dir.path().exists());
        drop(locked);
        second.put(URL, USERNAME, synthetic()).unwrap();
        assert_eq!(first.get(URL, USERNAME).unwrap().unwrap().expose(), PASSWORD);
    }

    #[test]
    fn corruption_is_never_silently_reset_or_overwritten() {
        let dir = Fixture::new();
        let mut vault = Vault::open(&dir.0).unwrap();
        vault.put(URL, USERNAME, synthetic()).unwrap();
        let mut encrypted = fs::read(dir.path()).unwrap();
        let middle = encrypted.len() / 2;
        encrypted[middle] ^= 0x80;
        fs::write(dir.path(), &encrypted).unwrap();
        assert!(vault.get(URL, USERNAME).is_err());
        assert!(vault.put(URL, USERNAME, synthetic()).is_err());
        assert_eq!(fs::read(dir.path()).unwrap(), encrypted);
    }

    #[test]
    fn truncated_and_oversized_files_are_refused() {
        let dir = Fixture::new();
        let vault = Vault::open(&dir.0).unwrap();
        fs::write(dir.path(), b"truncated").unwrap();
        assert!(vault.get(URL, USERNAME).is_err());
        fs::write(dir.path(), vec![0; 2 * 1024 * 1024]).unwrap();
        assert!(vault.get(URL, USERNAME).is_err());
    }

    #[test]
    fn replace_and_remove_preserve_unrelated_credentials() {
        let dir = Fixture::new();
        let mut vault = Vault::open(&dir.0).unwrap();
        vault.put(URL, USERNAME, synthetic()).unwrap();
        vault.put(URL, "second-user", Secret::new("second-secret".into()).unwrap()).unwrap();
        vault.put(URL, USERNAME, Secret::new("new-secret".into()).unwrap()).unwrap();
        assert_eq!(vault.get(URL, USERNAME).unwrap().unwrap().expose(), "new-secret");
        assert_eq!(vault.get(URL, "second-user").unwrap().unwrap().expose(), "second-secret");
        assert!(vault.remove(URL, USERNAME).unwrap());
        assert!(!vault.remove(URL, USERNAME).unwrap());
        assert!(vault.get(URL, USERNAME).unwrap().is_none());
        assert_eq!(vault.get(URL, "second-user").unwrap().unwrap().expose(), "second-secret");
        assert!(!fs::read_dir(&dir.0).unwrap().any(|entry| entry.unwrap().file_name().to_string_lossy().ends_with(".tmp")));
    }

    #[test]
    fn insecure_origins_and_unbounded_values_are_refused_before_writing() {
        let dir = Fixture::new();
        let mut vault = Vault::open(&dir.0).unwrap();
        for url in ["http://account.example.test", "file:///secret", "https://user@account.example.test", "data:text/html,x"] {
            assert!(vault.put(url, USERNAME, synthetic()).is_err(), "{url}");
        }
        assert!(Secret::new(String::new()).is_err());
        assert!(Secret::new("x".repeat(16 * 1024 + 1)).is_err());
        assert!(vault.put(URL, &"u".repeat(1025), synthetic()).is_err());
        assert!(!dir.path().exists());
    }

    #[test]
    fn local_management_lists_only_keys_and_requires_consent_for_mutations() {
        use management::*;
        let dir = Fixture::new();
        let mut vault = persistent_vault(Some(&dir.0)).unwrap();
        let key = CredentialKey::manual("https://ACCOUNT.example.test:443/", USERNAME).unwrap();
        assert_eq!(key.origin(), URL);
        assert!(vault.list().unwrap().is_empty());
        assert!(!save_with_prompt(&mut vault, &key, |_| Ok(None)).unwrap());
        assert!(!dir.path().exists());
        assert!(save_with_prompt(&mut vault, &key, |seen| {
            assert!(seen == &key);
            Ok(Some(synthetic()))
        }).unwrap());
        let keys = vault.list().unwrap();
        assert_eq!(keys.len(), 1);
        assert!(keys[0] == key);
        assert!(!save_with_prompt(&mut vault, &key, |_| Ok(None)).unwrap());
        assert_eq!(vault.get(URL, USERNAME).unwrap().unwrap().expose(), PASSWORD);
        assert!(save_with_prompt(&mut vault, &key, |_| Ok(Some(Secret::new("synthetic-new".into()).unwrap()))).unwrap());
        assert_eq!(vault.get(URL, USERNAME).unwrap().unwrap().expose(), "synthetic-new");
        assert!(!remove_with_confirmation(&mut vault, &key, |_| false).unwrap());
        assert_eq!(vault.list().unwrap().len(), 1);
        assert!(remove_with_confirmation(&mut vault, &key, |shown| shown == &key).unwrap());
        assert!(vault.list().unwrap().is_empty());
    }

    #[test]
    fn management_refuses_private_profile_and_misleading_targets_before_prompt() {
        use management::*;
        assert!(persistent_vault(None).is_err());
        for input in ["http://account.example.test", "https://user@account.example.test",
            "https://account.example.test/path", "https://account.example.test/?q=x",
            "https://account.example.test/#123", "https://account.example.test/a/..",
            "https:///account.example.test", "https://account.example.test\\", "https://account.example.test/\n"]
        {
            assert!(CredentialKey::manual(input, USERNAME).is_err());
        }
        for user in ["", "name\nspoof", "name\u{202e}spoof"] {
            assert!(CredentialKey::manual(URL, user).is_err());
        }
        let legacy = CredentialKey { origin: URL.into(), username: "\nlegacy".into() };
        let dir = Fixture::new();
        let mut vault = persistent_vault(Some(&dir.0)).unwrap();
        assert!(save_with_prompt(&mut vault, &legacy, |_| panic!("invalid target should not prompt")).is_err());
        assert!(!dir.path().exists());
    }

    #[test]
    fn native_utf16_password_decoder_rejects_nul_and_invalid_surrogate() {
        assert!(Secret::from_utf16(&[]).is_err());
        assert!(Secret::from_utf16(&[0xD800]).is_err());
        assert!(Secret::from_utf16(&[b'a' as u16, 0, b'b' as u16]).is_err());
        let encoded: Vec<u16> = "SYNTHETIC-😀-PASSWORD".encode_utf16().collect();
        let decoded = Secret::from_utf16(&encoded).unwrap();
        assert_eq!(decoded.expose(), "SYNTHETIC-😀-PASSWORD");
    }

}
