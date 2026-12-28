//! Local-only user data: settings, bookmarks, history and the last session.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::{DeserializeOwned, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};

use crate::address::{Destination, SearchEngine};

pub const MAX_HISTORY: usize = 5_000;
const HISTORY_COMPACT_AFTER: usize = 256;
const MAX_HISTORY_LINE: usize = 64 * 1024;
const MAX_HISTORY_IMPORT_FILE: u64 = 32 * 1024 * 1024;
/// Bounds are for one explicit bookmark import, not a global bookmark limit.
const MAX_BOOKMARK_FILE: u64 = 8 * 1024 * 1024;
const MAX_IMPORT_BYTES: u64 = 64 * 1024 * 1024;
const MAX_IMPORT_ENTRIES: usize = 10_000;
const MAX_PROFILE_SCAN_ENTRIES: usize = 4096;
const MAX_PROFILE_FILES: usize = 128;
const MAX_IMPORTED_URL: usize = 8192;
const MAX_IMPORTED_TITLE: usize = 4096;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Theme {
    System,
    Light,
    /// Nimbo is dark unless the user picks otherwise.
    #[default]
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    /// Accent color as sRGB bytes.
    pub accent: [u8; 3],
    pub search: SearchEngine,
    pub show_bookmarks_bar: bool,
    /// Tabs in a column on the left instead of a row on top.
    pub vertical_tabs: bool,
    pub restore_session: bool,
    pub block_ads: bool,
    /// Hosts where the user turned the blocker off.
    pub shield_exceptions: BTreeSet<String>,
    /// Suspend background tabs idle for this many minutes; 0 disables it.
    pub suspend_after_minutes: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            accent: [37, 99, 235],
            search: SearchEngine::default(),
            show_bookmarks_bar: true,
            vertical_tabs: false,
            restore_session: true,
            block_ads: true,
            shield_exceptions: BTreeSet::new(),
            suspend_after_minutes: 10,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub title: String,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Visit {
    pub title: String,
    pub address: String,
    /// Seconds since the Unix epoch.
    pub at: u64,
}

/// Counts only; no URLs or titles are disclosed in the import result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryImportReport {
    pub read: usize,
    pub imported: usize,
    pub skipped: usize,
    pub duplicate_or_older: usize,
}

// Chrome's documented portability export uses UNIX microseconds and a
// "Browser History" array. Do not inspect Typed Url, sessions, client IDs,
// favicons, encrypted entries, or any other export fields.
#[derive(Deserialize)]
struct ChromeHistoryExport {
    #[serde(rename = "Browser History", deserialize_with = "read_chrome_history_entries")]
    history: ChromeHistoryBatch,
}

struct ChromeHistoryBatch {
    visits: BTreeMap<(u64, String), String>,
    read: usize,
    skipped: usize,
}

fn read_chrome_history_entries<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<ChromeHistoryBatch, D::Error> {
    struct Entries;
    impl<'de> Visitor<'de> for Entries {
        type Value = ChromeHistoryBatch;
        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("Chrome Browser History array")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<ChromeHistoryBatch, A::Error> {
            let mut batch = ChromeHistoryBatch { visits: BTreeMap::new(), read: 0, skipped: 0 };
            // Reject implausibly future records so a damaged export cannot
            // evict the real recent history merely with a huge timestamp.
            let latest = SystemTime::now().duration_since(UNIX_EPOCH)
                .map_or(86_400, |now| now.as_secs().saturating_add(86_400));
            // Consume one entry at a time; keep only the newest MAX_HISTORY
            // unique entries, independent of the order of the export file.
            while let Some(item) = seq.next_element::<serde_json::Value>()? {
                batch.read += 1;
                let Some(address) = item["url"].as_str().and_then(canonical_import_url) else {
                    batch.skipped += 1;
                    continue;
                };
                let Some(micros) = item["time_usec"].as_u64() else {
                    batch.skipped += 1;
                    continue;
                };
                let title = item["title"].as_str().unwrap_or_default();
                if title.len() > MAX_IMPORTED_TITLE || address.len() > MAX_IMPORTED_URL || micros / 1_000_000 > latest {
                    batch.skipped += 1;
                    continue;
                }
                // Nimbo's persisted timestamps have second resolution.
                let key = (micros / 1_000_000, address);
                batch.visits.entry(key).or_insert_with(|| title.to_owned());
                if batch.visits.len() > MAX_HISTORY {
                    batch.visits.pop_first();
                }
            }
            Ok(batch)
        }
    }
    deserializer.deserialize_seq(Entries)
}

pub const DEFAULT_ZOOM_MILLI: u16 = 1000;

fn default_zoom_milli() -> u16 { DEFAULT_ZOOM_MILLI }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub address: String,
    pub title: String,
    pub pinned: bool,
    /// Per-tab zoom, in thousandths. Old session files omit this field.
    #[serde(default = "default_zoom_milli")]
    pub zoom_milli: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SavedSession {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
}

/// Exclusive Windows lease for a running persistent browser profile. Hold
/// this across Profile::open, all profile writes and the engine's shutdown.
/// The file is never truncated, replaced or removed: Windows releases the
/// exclusive handle automatically when the owning process exits or crashes.
#[cfg(windows)]
#[derive(Debug)]
pub struct ProfileLease {
    _file: File,
}

#[cfg(windows)]
impl ProfileLease {
    pub fn for_profile(dir: Option<&Path>) -> io::Result<Option<Self>> {
        dir.map(Self::acquire).transpose()
    }

    pub fn acquire(dir: &Path) -> io::Result<Self> {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
        let lock_error = || io::Error::new(io::ErrorKind::InvalidInput, "O arquivo de bloqueio do perfil não é um arquivo local comum.");
        let lock_name = "nimbo-profile.lock";
        // Create a fresh folder one component at a time. Do not implicitly
        // descend a network drive or reparse point while creating the root.
        if dir.as_os_str().is_empty() || dir.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return Err(lock_error());
        }
        if let Some(std::path::Component::Prefix(prefix)) = dir.components().next()
            && (!matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)) || !dir.is_absolute())
        {
            return Err(lock_error());
        }
        let absolute = std::path::absolute(dir)?;
        let lock_path = absolute.join(lock_name);
        let drive = exchange_local_drive(&lock_path)?;
        if !windows_local_drive(drive, false) {
            return Err(exchange_path_error());
        }
        let ancestors: Vec<_> = absolute.ancestors().collect();
        for ancestor in ancestors.into_iter().rev() {
            if ancestor.parent().is_none() { continue; }
            match fs::symlink_metadata(ancestor) {
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    match fs::create_dir(ancestor) {
                        Ok(()) => {}
                        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(error),
                    }
                }
                Err(_) if hidden_from_sandbox(ancestor) => continue,
                Err(error) => return Err(error),
            }
            if !ordinary_metadata(ancestor).is_some_and(|m| m.is_dir()) {
                return Err(lock_error());
            }
        }
        // OPEN_REPARSE_POINT means that even if a final-component link is
        // substituted, the handle is to the link itself, not its target.
        // A noninheritable File handle with no sharing is the actual lease;
        // the persistent filename itself is not an ownership indicator.
        let file = OpenOptions::new().read(true).write(true).create(true)
            .share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&lock_path)
            .map_err(|error| {
                // ERROR_SHARING_VIOLATION=32, ERROR_LOCK_VIOLATION=33.
                if matches!(error.raw_os_error(), Some(32 | 33)) {
                    io::Error::new(io::ErrorKind::WouldBlock, "Este perfil do Nimbo já está em uso; feche a outra janela para continuar.")
                } else {
                    error
                }
            })?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(lock_error());
        }
        Ok(Self { _file: file })
    }
}

pub struct Profile {
    /// `None` in private mode: nothing is read from or written to disk.
    dir: Option<PathBuf>,
    pub settings: Settings,
    pub bookmarks: Vec<Bookmark>,
    pub history: Vec<Visit>,
    pub session: SavedSession,
    history_overflow: usize,
    history_needs_repair: bool,
    /// Problems found while loading, to be shown to the user.
    pub warnings: Vec<String>,
}

impl Profile {
    pub fn private() -> Self {
        Self {
            dir: None,
            settings: Settings::default(),
            bookmarks: Vec::new(),
            history: Vec::new(),
            session: SavedSession::default(),
            history_overflow: 0,
            history_needs_repair: false,
            warnings: Vec::new(),
        }
    }

    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let mut warnings = Vec::new();
        let settings = load(dir, "settings.json", &mut warnings)?;
        let bookmarks = load(dir, "bookmarks.json", &mut warnings)?;
        let session = load(dir, "session.json", &mut warnings)?;
        let mut profile = Self { dir: Some(dir.to_owned()), settings, bookmarks, history: Vec::new(), session, history_overflow: 0, history_needs_repair: false, warnings };
        profile.load_history()?;
        Ok(profile)
    }

    pub fn is_private(&self) -> bool {
        self.dir.is_none()
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    pub fn save_settings(&self) -> io::Result<()> {
        self.save("settings.json", &self.settings)
    }

    pub fn save_session(&mut self, session: SavedSession) -> io::Result<()> {
        if session == self.session {
            return Ok(());
        }
        self.save("session.json", &session)?;
        self.session = session;
        Ok(())
    }

    pub fn is_bookmarked(&self, address: &str) -> bool {
        self.bookmarks.iter().any(|b| b.address == address)
    }

    /// Add the address, or remove it when already present.
    pub fn toggle_bookmark(&mut self, title: &str, address: &str) -> io::Result<()> {
        let mut next = self.bookmarks.clone();
        if self.is_bookmarked(address) {
            next.retain(|b| b.address != address);
        } else {
            next.push(Bookmark { title: title.to_owned(), address: address.to_owned() });
        }
        self.save("bookmarks.json", &next)?;
        self.bookmarks = next;
        Ok(())
    }

    /// Explicitly import Chrome/Edge bookmark JSON, without reading any other
    /// browser files. Keep the source untouched, limit memory/work, and save
    /// the complete batch before exposing it in this profile.
    pub fn import_bookmarks(&mut self, folders: &[PathBuf]) -> io::Result<usize> {
        if self.is_private() {
            return Ok(0);
        }
        let files = bookmark_sources(folders)?;
        let mut seen: BTreeSet<String> = self.bookmarks.iter().filter_map(|b| canonical_import_url(&b.address)).collect();
        let mut added = Vec::new();
        let mut bytes_read = 0;
        for path in files {
            let Some(meta) = ordinary_metadata(&path) else { continue };
            if !meta.is_file() {
                continue;
            }
            if meta.len() > MAX_BOOKMARK_FILE || bytes_read + meta.len() > MAX_IMPORT_BYTES {
                return Err(import_limit());
            }
            let Ok(file) = File::open(&path) else { continue };
            // The source could grow after metadata was inspected.
            let budget = MAX_BOOKMARK_FILE.min(MAX_IMPORT_BYTES - bytes_read);
            let mut bytes = Vec::new();
            file.take(budget + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > budget {
                return Err(import_limit());
            }
            bytes_read += bytes.len() as u64;
            let Ok(file) = serde_json::from_slice::<serde_json::Value>(&bytes) else { continue };
            let mut pending: Vec<&serde_json::Value> = file["roots"].as_object().into_iter()
                .flat_map(|roots| roots.values().rev()).collect();
            while let Some(item) = pending.pop() {
                if let Some(address) = item["url"].as_str().and_then(canonical_import_url) {
                    let title = item["name"].as_str().unwrap_or_default();
                    if title.len() <= MAX_IMPORTED_TITLE && seen.insert(address.clone()) {
                        if added.len() >= MAX_IMPORT_ENTRIES {
                            return Err(import_limit());
                        }
                        added.push(Bookmark { title: title.to_owned(), address });
                    }
                }
                if let Some(children) = item["children"].as_array() {
                    pending.extend(children.iter().rev());
                }
            }
        }
        let count = added.len();
        if count != 0 {
            let mut next = self.bookmarks.clone();
            next.extend(added);
            self.save("bookmarks.json", &next)?;
            self.bookmarks = next;
        }
        Ok(count)
    }

    /// Import an explicit UTF-8 Netscape bookmark export, without opening it as
    /// a web page. Nimbo stores flat bookmarks, so folder nesting is flattened.
    pub fn import_bookmarks_html(&mut self, source: &Path) -> io::Result<usize> {
        self.require_export_profile()?;
        validate_exchange_path(source, true)?;
        let metadata = ordinary_metadata(source).filter(|m| m.is_file())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Escolha um arquivo HTML de favoritos comum."))?;
        if metadata.len() > MAX_BOOKMARK_FILE {
            return Err(import_limit());
        }
        let mut bytes = Vec::new();
        File::open(source)?.take(MAX_BOOKMARK_FILE + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BOOKMARK_FILE {
            return Err(import_limit());
        }
        let text = std::str::from_utf8(&bytes).map_err(|_| bookmark_html_error())?;
        let mut seen: BTreeSet<String> = self.bookmarks.iter()
            .filter_map(|bookmark| canonical_import_url(&bookmark.address)).collect();
        let added = parse_bookmark_html(text, &mut seen)?;
        let count = added.len();
        if count != 0 {
            let mut next = self.bookmarks.clone();
            next.extend(added);
            self.save("bookmarks.json", &next)?;
            self.bookmarks = next;
        }
        Ok(count)
    }

    /// Write a portable bookmark HTML export to a NEW local file. Never
    /// overwrite an existing path, even if another writer races this export.
    pub fn export_bookmarks_html(&self, destination: &Path) -> io::Result<usize> {
        self.require_export_profile()?;
        validate_exchange_path(destination, false)?;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"<!DOCTYPE NETSCAPE-Bookmark-file-1>\r\n<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\r\n<TITLE>Bookmarks</TITLE>\r\n<H1>Bookmarks</H1>\r\n<DL><p>\r\n");
        let mut count = 0;
        let mut seen = BTreeSet::new();
        for bookmark in &self.bookmarks {
            let Some(address) = canonical_import_url(&bookmark.address) else { continue };
            if bookmark.title.len() > MAX_IMPORTED_TITLE || !seen.insert(address.clone()) {
                continue;
            }
            if count == MAX_IMPORT_ENTRIES {
                return Err(import_limit());
            }
            let address = escape_bookmark_html(&address);
            let title = escape_bookmark_html(&bookmark.title);
            write!(bytes, "    <DT><A HREF=\"{address}\">{title}</A>\r\n")?;
            if bytes.len() as u64 > MAX_BOOKMARK_FILE - 16 {
                return Err(import_limit());
            }
            count += 1;
        }
        bytes.extend_from_slice(b"</DL><p>\r\n");
        write_new_atomic_with(destination, |file| file.write_all(&bytes))?;
        Ok(count)
    }

    /// Explicit JSON export of Nimbo's bounded history, compatible with the
    /// documented Chrome history import. This exports no browser credentials,
    /// cookie stores, client IDs or unrelated profile data. Stored URL paths
    /// and queries can themselves contain sensitive data: keep exports private.
    pub fn export_chrome_history(&self, destination: &Path) -> io::Result<usize> {
        self.require_export_profile()?;
        validate_exchange_path(destination, false)?;
        let mut count = 0;
        write_new_atomic_with(destination, |file| {
            let mut writer = io::BufWriter::new(file);
            let mut remaining = MAX_HISTORY_IMPORT_FILE;
            let prefix = b"{\"Browser History\":[";
            writer.write_all(prefix)?;
            remaining -= prefix.len() as u64;
            for visit in self.history.iter().rev().take(MAX_HISTORY).rev() {
                let Some(address) = canonical_import_url(&visit.address) else { continue };
                let Some(time_usec) = visit.at.checked_mul(1_000_000) else { continue };
                if visit.title.len() > MAX_IMPORTED_TITLE {
                    continue;
                }
                let record = serde_json::to_vec(&serde_json::json!({
                    "title": visit.title, "url": address, "time_usec": time_usec
                }))?;
                let separator = u64::from(count != 0);
                if record.len() as u64 + separator + 2 > remaining {
                    return Err(history_import_limit());
                }
                if count != 0 { writer.write_all(b",")?; }
                writer.write_all(&record)?;
                remaining -= record.len() as u64 + separator;
                count += 1;
            }
            writer.write_all(b"]}")?;
            writer.flush()
        })?;
        Ok(count)
    }

    fn require_export_profile(&self) -> io::Result<()> {
        if self.is_private() {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Importação e exportação indisponíveis no modo privado."));
        }
        Ok(())
    }

    /// Import only a user-selected Chrome History JSON export. Never open
    /// Chrome/Edge databases, authentication stores, or background services.
    /// The existing bounded history is merged by timestamp and canonical URL.
    pub fn import_chrome_history(&mut self, source: &Path) -> io::Result<HistoryImportReport> {
        let Some(destination) = self.dir.as_ref().map(|dir| dir.join("history.jsonl")) else {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Importação de histórico indisponível no modo privado."));
        };
        validate_exchange_path(source, true)?;
        let metadata = ordinary_metadata(source).filter(|m| m.is_file())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Escolha um arquivo JSON de histórico comum, não um link ou pasta."))?;
        if source == destination || fs::canonicalize(source).ok().zip(fs::canonicalize(&destination).ok())
            .is_some_and(|(source, target)| source == target)
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "O arquivo de origem não pode ser o histórico ativo do Nimbo."));
        }
        if metadata.len() > MAX_HISTORY_IMPORT_FILE {
            return Err(history_import_limit());
        }
        let file = File::open(source)?;
        let mut reader = BufReader::new(file).take(MAX_HISTORY_IMPORT_FILE + 1);
        // serde ignores unrelated top-level fields without storing them.
        let parsed = serde_json::from_reader::<_, ChromeHistoryExport>(&mut reader);
        if reader.limit() == 0 {
            return Err(history_import_limit());
        }
        let batch = parsed.map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "O arquivo não é uma exportação JSON de histórico do Chrome válida."))?.history;
        drop(reader);

        let seen: BTreeSet<(u64, String)> = self.history.iter().filter_map(|visit|
            canonical_import_url(&visit.address).map(|address| (visit.at, address))).collect();
        let mut merged: Vec<(Visit, bool)> = self.history.iter().cloned().map(|visit| (visit, false)).collect();
        for ((at, address), title) in batch.visits {
            if !seen.contains(&(at, address.clone())) {
                merged.push((Visit { title, address, at }, true));
            }
        }
        merged.sort_by_key(|(visit, _)| visit.at);
        let excess = merged.len().saturating_sub(MAX_HISTORY);
        merged.drain(..excess);
        let imported = merged.iter().filter(|(_, added)| *added).count();
        let report = HistoryImportReport {
            read: batch.read,
            imported,
            skipped: batch.skipped,
            duplicate_or_older: batch.read - batch.skipped - imported,
        };
        if imported != 0 {
            let next: Vec<_> = merged.into_iter().map(|(visit, _)| visit).collect();
            write_history_snapshot(&destination, &next)?;
            self.history = next;
            self.history_overflow = 0;
            self.history_needs_repair = false;
        }
        Ok(report)
    }

    /// Append one line per visit, compacting in batches while the browser runs.
    /// Private mode records nothing.
    pub fn record_visit(&mut self, title: &str, address: &str) -> io::Result<()> {
        let Some(path) = self.dir.as_ref().map(|dir| dir.join("history.jsonl")) else { return Ok(()) };
        if self.history_needs_repair {
            self.compact_history(&path)?;
        }
        if self.history.last().is_some_and(|v| v.address == address && v.title == title) {
            return Ok(());
        }
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let visit = Visit { title: title.to_owned(), address: address.to_owned(), at };
        let mut line = serde_json::to_vec(&visit)?;
        line.push(b'\n');
        if line.len() > MAX_HISTORY_LINE {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Visita excede o limite de tamanho do histórico."));
        }
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        if let Err(error) = file.write_all(&line) {
            // A failed write can have produced a partial line. Repair from the
            // known in-memory history before accepting another append.
            self.history_needs_repair = true;
            return Err(error);
        }
        drop(file);
        self.history.push(visit);
        if self.history.len() > MAX_HISTORY {
            self.history.remove(0);
            self.history_overflow += 1;
        }
        if self.history_overflow >= HISTORY_COMPACT_AFTER {
            self.compact_history(&path)?;
        }
        Ok(())
    }

    pub fn clear_history(&mut self) -> io::Result<()> {
        if let Some(dir) = &self.dir {
            remove_if_present(&dir.join("history.jsonl"))?;
        }
        self.history.clear();
        self.history_overflow = 0;
        self.history_needs_repair = false;
        Ok(())
    }

    /// Extra filter lists dropped by the user in `<profile>/filters/*.txt`.
    pub fn filter_lists(&self) -> Vec<String> {
        let Some(dir) = &self.dir else { return Vec::new() };
        let Ok(entries) = fs::read_dir(dir.join("filters")) else { return Vec::new() };
        entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "txt"))
            .filter_map(|p| fs::read_to_string(p).ok())
            .collect()
    }

    fn load_history(&mut self) -> io::Result<()> {
        let Some(path) = self.dir.as_ref().map(|d| d.join("history.jsonl")) else { return Ok(()) };
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let mut reader = BufReader::new(file);
        let mut recent = VecDeque::with_capacity(128);
        let mut line = Vec::new();
        let mut repair = false;
        loop {
            line.clear();
            // A corrupt or very large line must not allocate arbitrary memory.
            let read = (&mut reader).take(MAX_HISTORY_LINE as u64 + 1).read_until(b'\n', &mut line)?;
            if read == 0 {
                break;
            }
            let terminated = line.last() == Some(&b'\n');
            if read > MAX_HISTORY_LINE {
                if !terminated {
                    reader.skip_until(b'\n')?;
                }
                repair = true;
                continue;
            }
            // A complete JSON record can survive a crash without its trailing
            // newline. Preserve it but repair the delimiter before appending.
            if !terminated {
                repair = true;
            }
            match serde_json::from_slice::<Visit>(&line) {
                Ok(visit) => {
                    if recent.len() == MAX_HISTORY {
                        recent.pop_front();
                        repair = true;
                    }
                    recent.push_back(visit);
                }
                Err(_) => repair = true,
            }
        }
        drop(reader);
        self.history = recent.into();
        if repair {
            self.compact_history(&path)?;
        }
        Ok(())
    }

    fn compact_history(&mut self, path: &Path) -> io::Result<()> {
        write_history_snapshot(path, &self.history)?;
        self.history_overflow = 0;
        self.history_needs_repair = false;
        Ok(())
    }

    fn save<T: Serialize>(&self, name: &str, value: &T) -> io::Result<()> {
        match &self.dir {
            Some(dir) => write_atomic(&dir.join(name), &serde_json::to_vec_pretty(value)?),
            None => Ok(()),
        }
    }
}

/// Platform profile folder, overridden by `NIMBO_PROFILE`.
pub fn default_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("NIMBO_PROFILE").filter(|v| !v.is_empty()) {
        return Some(dir.into());
    }
    if cfg!(windows) {
        return Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Nimbo").join("Profile"));
    }
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")))?;
    Some(base.join("nimbo"))
}

/// Where Chrome and Edge keep their profiles on Windows.
pub fn other_browsers() -> Vec<PathBuf> {
    let Some(base) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return Vec::new() };
    ["Google/Chrome/User Data", "Microsoft/Edge/User Data"].into_iter().map(|p| base.join(p)).collect()
}

static SANDBOXED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Called once the browser has checked that it runs inside its AppContainer.
pub fn mark_sandboxed() {
    SANDBOXED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// A folder above the profile that the sandbox does not let this process see, such as
/// the user's own folder. Only inside the sandbox: there the broker created the profile,
/// and this process can no more plant a link in such a folder than read it.
fn hidden_from_sandbox(path: &Path) -> bool {
    SANDBOXED.load(std::sync::atomic::Ordering::Relaxed) && matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::PermissionDenied)
}

/// Restrict import to ordinary local files and directories. In particular, Windows
/// junctions and other reparse points are not followed into unrelated locations.
fn ordinary_metadata(path: &Path) -> Option<fs::Metadata> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if metadata.file_type().is_symlink() {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return None;
        }
    }
    Some(metadata)
}

fn bookmark_sources(folders: &[PathBuf]) -> io::Result<Vec<PathBuf>> {
    let mut sources = Vec::new();
    let mut scanned = 0;
    for root in folders {
        if !ordinary_metadata(root).is_some_and(|m| m.is_dir()) {
            continue;
        }
        let Ok(entries) = fs::read_dir(root) else { continue };
        for entry in entries {
            scanned += 1;
            if scanned > MAX_PROFILE_SCAN_ENTRIES {
                return Err(import_limit());
            }
            let Ok(entry) = entry else { continue };
            let profile = entry.path();
            if !ordinary_metadata(&profile).is_some_and(|m| m.is_dir()) {
                continue;
            }
            let path = profile.join("Bookmarks");
            if ordinary_metadata(&path).is_some_and(|m| m.is_file()) && !sources.contains(&path) {
                if sources.len() >= MAX_PROFILE_FILES {
                    return Err(import_limit());
                }
                sources.push(path);
            }
        }
    }
    sources.sort();
    Ok(sources)
}

fn canonical_import_url(address: &str) -> Option<String> {
    if address.len() > MAX_IMPORTED_URL {
        return None;
    }
    let Destination::Web(url) = Destination::parse(address)? else { return None };
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none()
        || !url.username().is_empty() || url.password().is_some()
    {
        return None;
    }
    Some(url.to_string())
}

fn bookmark_html_error() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Arquivo HTML de favoritos Netscape UTF-8 inválido ou não suportado.")
}

fn starts_html_ascii(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

/// Read only the line records emitted by common bookmark exporters. Never
/// evaluate markup, scripts, images, favicons, or resolve any external URLs.
fn parse_bookmark_html(text: &str, seen: &mut BTreeSet<String>) -> io::Result<Vec<Bookmark>> {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if !lines.next().is_some_and(|line| line.trim().eq_ignore_ascii_case("<!DOCTYPE NETSCAPE-Bookmark-file-1>")) {
        return Err(bookmark_html_error());
    }
    let mut in_comment = false;
    let mut added = Vec::new();
    let mut records = 0;
    let mut has_list = false;
    let mut depth = 0usize;
    for line in lines {
        let mut line = line.trim();
        // Standard export headers contain multi-line comments.
        if in_comment {
            let Some(end) = line.find("-->") else { continue };
            line = line[end + 3..].trim_start();
            in_comment = false;
        }
        if line.starts_with("<!--") {
            if let Some(end) = line.find("-->") {
                line = line[end + 3..].trim_start();
            } else {
                in_comment = true;
                continue;
            }
        }
        // Restrict to a safe, explicit subset of the Netscape export syntax.
        // An arbitrary web page or an embedded raw-text script is not accepted.
        if line.is_empty() { continue; }
        if starts_html_ascii(line, "<DL>") {
            if has_list && depth == 0 { return Err(bookmark_html_error()); }
            has_list = true;
            depth += 1;
            continue;
        }
        if starts_html_ascii(line, "</DL>") {
            depth = depth.checked_sub(1).ok_or_else(bookmark_html_error)?;
            continue;
        }
        if starts_html_ascii(line, "<DT><A") && line.as_bytes().get(6).is_some_and(u8::is_ascii_whitespace) {
            if depth == 0 { return Err(bookmark_html_error()); }
            records += 1;
            if records > MAX_IMPORT_ENTRIES { return Err(import_limit()); }
            let Some((href, title)) = bookmark_anchor(&line[6..]) else { return Err(bookmark_html_error()) };
            let (Some(address), Some(title)) = (decode_bookmark_html(href), decode_bookmark_html(title)) else { continue };
            let Some(address) = canonical_import_url(&address) else { continue };
            if title.len() <= MAX_IMPORTED_TITLE && seen.insert(address.clone()) {
                added.push(Bookmark { title, address });
            }
            continue;
        }
        // Folder labels, metadata, separators and optional descriptions are
        // intentionally ignored because Nimbo's bookmark model has no folders.
        if ["<META ", "<TITLE>", "<H1>", "<H1 ", "<DT><H3>", "<DT><H3 ", "<DD>", "<DD ", "<HR>", "<HR ", "<DT><HR>", "<DT><HR ", "<P>", "</P>"]
            .iter().any(|tag| starts_html_ascii(line, tag))
        {
            continue;
        }
        return Err(bookmark_html_error());
    }
    if in_comment || !has_list || depth != 0 { return Err(bookmark_html_error()); }
    Ok(added)
}

/// Strict quoted attributes only, matching browser-generated Netscape records.
/// Ignore all attributes except HREF, which must be unique.
fn bookmark_anchor(mut text: &str) -> Option<(&str, &str)> {
    let mut href = None;
    loop {
        text = text.trim_start();
        if let Some(title) = text.strip_prefix('>') {
            let title = title.trim_end();
            let end = title.len().checked_sub(4)?;
            if !title.get(end..)?.eq_ignore_ascii_case("</A>") { return None; }
            let title = title.get(..end)?;
            if title.contains('<') || title.contains('>') { return None; }
            return Some((href?, title));
        }
        let end = text.find(|c: char| c.is_ascii_whitespace() || c == '=')?;
        let name = text.get(..end)?;
        if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') { return None; }
        text = text[end..].trim_start().strip_prefix('=')?.trim_start();
        let quote = text.as_bytes().first().copied()?;
        if !matches!(quote, b'\'' | b'"') { return None; }
        text = &text[1..];
        let end = text.find(quote as char)?;
        let value = &text[..end];
        if name.eq_ignore_ascii_case("HREF") {
            if href.replace(value).is_some() { return None; }
        }
        text = &text[end + 1..];
        if !text.as_bytes().first().is_some_and(|b| *b == b'>' || b.is_ascii_whitespace()) { return None; }
    }
}

fn decode_bookmark_html(mut text: &str) -> Option<String> {
    // Bounds also prevent repeated allocation on giant bogus entity strings.
    if text.len() > MAX_IMPORTED_URL * 8 { return None; }
    let mut out = String::new();
    while let Some(index) = text.find('&') {
        out.push_str(&text[..index]);
        text = &text[index + 1..];
        // Chromium writes raw ampersands in URL attributes (it escapes only
        // double quotes). Preserve ordinary query separators and unknown
        // names; decode the emitted core HTML entities and numeric entities.
        let Some(end) = text.as_bytes().iter().take(16).position(|b| *b == b';') else {
            out.push('&');
            continue;
        };
        let entity = &text[..end];
        let character = match entity {
            "amp" | "AMP" => '&',
            "lt" | "LT" => '<',
            "gt" | "GT" => '>',
            "quot" | "QUOT" => '"',
            "apos" => '\'',
            "nbsp" => '\u{00a0}',
            _ if entity.starts_with("#x") || entity.starts_with("#X") =>
                char::from_u32(u32::from_str_radix(&entity[2..], 16).ok()?)?,
            _ if entity.starts_with('#') => char::from_u32(entity[1..].parse().ok()?)?,
            _ => { out.push('&'); continue; },
        };
        if character == '\0' { return None; }
        out.push(character);
        text = &text[end + 1..];
    }
    out.push_str(text);
    Some(out)
}

fn escape_bookmark_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Explicit exchange uses ordinary local paths, never device namespaces,
/// alternate data streams, network prefixes, links or reparse point ancestors.
fn validate_exchange_path(path: &Path, source: bool) -> io::Result<()> {
    let invalid = exchange_path_error;
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        // Reject disallowed raw prefixes before absolutizing the path and
        // reject parent traversal before Windows can normalize it away.
        if path.components().any(|component| matches!(component, Component::ParentDir)) {
            return Err(invalid());
        }
        if let Some(Component::Prefix(prefix)) = path.components().next()
            && (!matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) || !path.is_absolute())
        {
            return Err(invalid());
        }
    }
    let absolute = std::path::absolute(path)?;
    #[cfg(windows)]
    {
        let drive = exchange_local_drive(&absolute)?;
        if !windows_local_drive(drive, source) {
            return Err(invalid());
        }
    }
    if absolute.file_name().is_none() { return Err(invalid()); }
    let start = if source { absolute.as_path() } else { absolute.parent().ok_or_else(invalid)? };
    let ancestors: Vec<_> = start.ancestors().collect();
    for ancestor in ancestors.into_iter().rev() {
        // Windows drive prefixes (e.g. C:) are not filesystem directories.
        if ancestor.parent().is_none() { continue; }
        let Some(metadata) = ordinary_metadata(ancestor) else {
            if hidden_from_sandbox(ancestor) { continue; }
            return Err(invalid());
        };
        if ancestor != absolute && !metadata.is_dir() { return Err(invalid()); }
    }
    Ok(())
}

fn exchange_path_error() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "Escolha um arquivo local comum, sem links ou caminhos de dispositivo.")
}

#[cfg(windows)]
fn exchange_local_drive(path: &Path) -> io::Result<u8> {
    use std::path::{Component, Prefix};
    let invalid = exchange_path_error;
    let mut components = path.components();
    let drive = match components.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
            _ => return Err(invalid()),
        },
        _ => return Err(invalid()),
    };
    if components.next() != Some(Component::RootDir) { return Err(invalid()); }
    for component in components {
        match component {
            Component::Normal(name) => {
                let name = name.to_str().ok_or_else(invalid)?;
                let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
                let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
                    || ((stem.starts_with("COM") || stem.starts_with("LPT"))
                        && stem.get(3..).is_some_and(|suffix| matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")));
                if reserved || name.ends_with([' ', '.']) ||
                    name.chars().any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
                {
                    return Err(invalid());
                }
            },
            _ => return Err(invalid()),
        }
    }
    if path.file_name().is_none() { return Err(invalid()); }
    Ok(drive)
}

/// Check Windows' classification before traversing even the first ancestor.
/// A mapped network drive can look like a local drive letter to Path.
#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_local_drive(letter: u8, source: bool) -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" { fn GetDriveTypeW(root: *const u16) -> u32; }
    if !letter.is_ascii_alphabetic() { return false; }
    let root = [u16::from(letter.to_ascii_uppercase()), b':' as u16, b'\\' as u16, 0];
    // SAFETY: root is a live, NUL-terminated, four-unit drive path; this
    // synchronous Win32 function reads it and returns a drive classification.
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    local_drive_kind(kind, source)
}

#[cfg(windows)]
fn local_drive_kind(kind: u32, source: bool) -> bool {
    // DRIVE_REMOVABLE=2, DRIVE_FIXED=3, DRIVE_REMOTE=4,
    // DRIVE_CDROM=5, DRIVE_RAMDISK=6. Unknown/no-root/remote fail closed.
    matches!(kind, 2 | 3 | 6) || (source && kind == 5)
}

fn import_limit() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Importação de favoritos excedeu os limites de segurança; nenhum favorito foi alterado.")
}

/// A damaged file is set aside, never deleted without a durable copy, and
/// defaults are used in its place. If it cannot be preserved, abort opening
/// the profile instead of risking an overwrite of the original.
fn load<T: DeserializeOwned + Default>(dir: &Path, name: &str, warnings: &mut Vec<String>) -> io::Result<T> {
    let path = dir.join(name);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(io::Error::new(e.kind(), format!("Não foi possível ler {name}: {e}"))),
    };
    match serde_json::from_slice(&bytes) {
        Ok(value) => Ok(value),
        Err(_) => {
            let kept = preserve_damaged(dir, name, &bytes)?;
            fs::remove_file(&path)?;
            warnings.push(format!("{name} estava danificado e foi guardado como {kept}."));
            Ok(T::default())
        }
    }
}

fn preserve_damaged(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<String> {
    for attempt in 0..1024 {
        let kept = if attempt == 0 { format!("{name}.danificado") } else { format!("{name}.danificado.{attempt}") };
        let path = dir.join(&kept);
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        if let Err(error) = file.write_all(bytes).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        return Ok(kept);
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "Não foi possível guardar outra cópia do arquivo danificado."))
}

fn history_import_limit() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Arquivo de histórico excede 32 MiB; nenhum registro foi alterado.")
}

fn write_history_snapshot(path: &Path, visits: &[Visit]) -> io::Result<()> {
    write_atomic_with(path, |file| {
        // Stream the bounded history to avoid a second in-memory copy.
        let mut writer = io::BufWriter::new(file);
        for visit in visits {
            serde_json::to_writer(&mut writer, visit)?;
            writer.write_all(b"\n")?;
        }
        writer.flush()
    })
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_with(path, |file| file.write_all(bytes))
}

fn write_atomic_with(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy();
    // Do not truncate another writer's temporary file or an interrupted
    // previous write. Keep the temporary on the same volume as its target.
    for _ in 0..1024 {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = path.with_file_name(format!("{name}.nimbo-{}-{sequence}.tmp", std::process::id()));
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&temporary) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let result = write(&mut file).and_then(|_| file.sync_all());
        drop(file);
        let result = result.and_then(|_| fs::rename(&temporary, path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        return result;
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "Não foi possível criar arquivo temporário do perfil."))
}

fn write_new_atomic_with(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy();
    // Publish atomically via a hard link in the selected directory. Unlike
    // rename, this never replaces an existing file. On unsupported volumes
    // fail closed rather than create a partial export at the destination.
    for _ in 0..1024 {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = path.with_file_name(format!("{name}.nimbo-export-{}-{sequence}.tmp", std::process::id()));
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&temporary) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        let result = write(&mut file).and_then(|_| file.sync_all());
        drop(file);
        let result = result.and_then(|_| fs::hard_link(&temporary, path));
        let cleanup = fs::remove_file(&temporary);
        result?;
        return cleanup;
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "Não foi possível criar arquivo temporário de exportação."))
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("nimbo-test-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Self(dir)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn new_profiles_are_dark_and_saved_choices_are_kept() {
        assert_eq!(Settings::default().theme, Theme::Dark);
        let missing: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(missing.theme, Theme::Dark);
        let chosen: Settings = serde_json::from_str(r#"{"theme":"System"}"#).unwrap();
        assert_eq!(chosen.theme, Theme::System);
    }

    #[test]
    fn data_survives_reopening() {
        let dir = Temp::new("roundtrip");
        let mut p = Profile::open(&dir.0).unwrap();
        p.settings.theme = Theme::Light;
        p.settings.shield_exceptions.insert("loja.example".into());
        p.save_settings().unwrap();
        p.toggle_bookmark("Exemplo", "https://example.com/").unwrap();
        p.record_visit("Pão", "https://example.com/pao").unwrap();
        let session = SavedSession { tabs: vec![SavedTab { address: "nimbo://newtab".into(), title: "x".into(), pinned: true, zoom_milli: DEFAULT_ZOOM_MILLI }], active: 0 };
        p.save_session(session.clone()).unwrap();

        let q = Profile::open(&dir.0).unwrap();
        assert_eq!(q.settings, p.settings);
        assert_eq!(q.bookmarks, p.bookmarks);
        assert_eq!(q.history, p.history);
        assert_eq!(q.session, session);
        assert!(q.warnings.is_empty());
    }

    #[test]
    fn damaged_file_is_kept_aside_and_reported() {
        let dir = Temp::new("damaged");
        fs::create_dir_all(&dir.0).unwrap();
        fs::write(dir.0.join("bookmarks.json"), b"[{oops").unwrap();
        let p = Profile::open(&dir.0).unwrap();
        assert!(p.bookmarks.is_empty());
        assert_eq!(p.warnings.len(), 1);
        assert_eq!(fs::read(dir.0.join("bookmarks.json.danificado")).unwrap(), b"[{oops");
    }

    #[test]
    fn settings_from_an_older_version_keep_known_fields() {
        let dir = Temp::new("older");
        fs::create_dir_all(&dir.0).unwrap();
        fs::write(dir.0.join("settings.json"), br#"{"block_ads":false}"#).unwrap();
        let p = Profile::open(&dir.0).unwrap();
        assert!(!p.settings.block_ads);
        assert!(p.settings.restore_session);
    }

    #[test]
    fn torn_history_line_loses_only_that_visit_and_next_write_is_readable() {
        let dir = Temp::new("torn");
        let mut p = Profile::open(&dir.0).unwrap();
        p.record_visit("a", "https://a.example/").unwrap();
        OpenOptions::new().append(true).open(dir.0.join("history.jsonl")).unwrap().write_all(b"{\"title\":").unwrap();
        let mut p = Profile::open(&dir.0).unwrap();
        assert_eq!(p.history.len(), 1);
        p.record_visit("b", "https://b.example/").unwrap();
        assert_eq!(Profile::open(&dir.0).unwrap().history.len(), 2);
    }

    #[test]
    fn complete_history_record_without_newline_is_repaired_before_append() {
        let dir = Temp::new("history-tail");
        fs::create_dir_all(&dir.0).unwrap();
        let old = Visit { title: "a".into(), address: "https://a.example/".into(), at: 1 };
        fs::write(dir.0.join("history.jsonl"), serde_json::to_vec(&old).unwrap()).unwrap();
        let mut p = Profile::open(&dir.0).unwrap();
        assert_eq!(p.history, vec![old]);
        p.record_visit("b", "https://b.example/").unwrap();
        assert_eq!(Profile::open(&dir.0).unwrap().history.len(), 2);
    }

    #[test]
    fn live_history_file_does_not_grow_indefinitely_without_restarting() {
        let dir = Temp::new("history-live-bound");
        fs::create_dir_all(&dir.0).unwrap();
        let text: String = (0..MAX_HISTORY)
            .map(|i| format!("{{\"title\":\"\",\"address\":\"https://e.example/{i}\",\"at\":0}}\n"))
            .collect();
        fs::write(dir.0.join("history.jsonl"), text).unwrap();
        let mut p = Profile::open(&dir.0).unwrap();
        for i in 0..HISTORY_COMPACT_AFTER + 1 {
            p.record_visit("", &format!("https://new.example/{i}")).unwrap();
        }
        let lines = fs::read_to_string(dir.0.join("history.jsonl")).unwrap().lines().count();
        assert!(lines < MAX_HISTORY + HISTORY_COMPACT_AFTER);
        assert_eq!(p.history.len(), MAX_HISTORY);
        assert_eq!(Profile::open(&dir.0).unwrap().history, p.history);
    }

    #[test]
    fn oversized_history_line_is_skipped_without_losing_later_visits() {
        let dir = Temp::new("history-oversized");
        fs::create_dir_all(&dir.0).unwrap();
        let mut bytes = vec![b'x'; MAX_HISTORY_LINE * 2];
        bytes.push(b'\n');
        bytes.extend_from_slice(br#"{"title":"ok","address":"https://example.com/","at":1}"#);
        bytes.push(b'\n');
        fs::write(dir.0.join("history.jsonl"), bytes).unwrap();
        let p = Profile::open(&dir.0).unwrap();
        assert_eq!(p.history.len(), 1);
        assert_eq!(p.history[0].title, "ok");
        assert!(fs::metadata(dir.0.join("history.jsonl")).unwrap().len() < MAX_HISTORY_LINE as u64);
    }

    #[test]
    fn history_is_bounded_and_clearable() {
        let dir = Temp::new("bounded");
        fs::create_dir_all(&dir.0).unwrap();
        let line = |i: usize| format!("{{\"title\":\"\",\"address\":\"https://e.example/{i}\",\"at\":0}}\n");
        let text: String = (0..MAX_HISTORY + 7).map(line).collect();
        fs::write(dir.0.join("history.jsonl"), text).unwrap();
        let mut p = Profile::open(&dir.0).unwrap();
        assert_eq!(p.history.len(), MAX_HISTORY);
        assert_eq!(p.history[0].address, "https://e.example/7");
        p.clear_history().unwrap();
        assert!(Profile::open(&dir.0).unwrap().history.is_empty());
    }

    #[test]
    fn toggling_twice_removes_the_bookmark() {
        let mut p = Profile::private();
        p.toggle_bookmark("a", "https://a.example/").unwrap();
        assert!(p.is_bookmarked("https://a.example/"));
        p.toggle_bookmark("a", "https://a.example/").unwrap();
        assert!(p.bookmarks.is_empty());
    }

    #[test]
    fn chrome_bookmarks_are_added_once_and_scripts_are_left_out() {
        let dir = Temp::new("import");
        let chrome = dir.0.join("User Data");
        fs::create_dir_all(chrome.join("Default")).unwrap();
        fs::create_dir_all(chrome.join("Profile 1")).unwrap();
        let file = r#"{"roots":{"bookmark_bar":{"type":"folder","children":[
            {"type":"url","name":"Pão","url":"https://pao.example/"},
            {"type":"folder","name":"Pasta","children":[{"type":"url","name":"B","url":"https://b.example/"}]},
            {"type":"url","name":"x","url":"javascript:alert(1)"}]},"other":{"children":[]}},"version":1}"#;
        fs::write(chrome.join("Default/Bookmarks"), file).unwrap();
        fs::write(chrome.join("Profile 1/Bookmarks"), "{oops").unwrap();
        let folders = [chrome, dir.0.join("missing")];
        let mut p = Profile::open(&dir.0.join("nimbo")).unwrap();
        assert_eq!(p.import_bookmarks(&folders).unwrap(), 2);
        assert_eq!(p.import_bookmarks(&folders).unwrap(), 0);
        let q = Profile::open(&dir.0.join("nimbo")).unwrap();
        assert_eq!(q.bookmarks.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["Pão", "B"]);
    }

    #[test]
    fn private_mode_does_not_import_persisted_bookmarks() {
        let dir = Temp::new("private-import");
        fs::create_dir_all(dir.0.join("Default")).unwrap();
        fs::write(dir.0.join("Default/Bookmarks"), br#"{"roots":{"bookmark_bar":{"children":[{"url":"https://private.example/","name":"private"}]}}}"#).unwrap();
        let mut p = Profile::private();
        assert_eq!(p.import_bookmarks(&[dir.0.clone()]).unwrap(), 0);
        assert!(p.bookmarks.is_empty());
    }

    #[test]
    fn imported_http_urls_are_canonical_deduplicated_and_have_no_credentials() {
        let dir = Temp::new("import-schemes");
        fs::create_dir_all(dir.0.join("source/Default")).unwrap();
        let file = r#"{"roots":{"bookmark_bar":{"children":[
            {"url":"https://example.com","name":"A"},
            {"url":"https://EXAMPLE.com/","name":"duplicate"},
            {"url":"https://alice:secret@example.org/","name":"credential"},
            {"url":"file:///C:/Users/Synthetic/private.txt","name":"local file"},
            {"url":"javascript:alert(1)","name":"script"},
            {"url":"http://localhost:8080/","name":"local web"}
        ]}}}"#;
        fs::write(dir.0.join("source/Default/Bookmarks"), file).unwrap();
        let mut p = Profile::open(&dir.0.join("target")).unwrap();
        assert_eq!(p.import_bookmarks(&[dir.0.join("source")]).unwrap(), 2);
        assert_eq!(p.bookmarks.iter().map(|b| b.address.as_str()).collect::<Vec<_>>(),
            ["https://example.com/", "http://localhost:8080/"]);
        assert_eq!(p.import_bookmarks(&[dir.0.join("source")]).unwrap(), 0);
    }

    #[test]
    fn oversized_bookmark_file_aborts_entire_import_and_leaves_sources_intact() {
        let dir = Temp::new("import-cap");
        fs::create_dir_all(dir.0.join("source/Default")).unwrap();
        fs::create_dir_all(dir.0.join("source/Profile 1")).unwrap();
        let source = dir.0.join("source/Default/Bookmarks");
        let initial = br#"{"roots":{"other":{"children":[{"url":"https://example.com/","name":"A"}]}}}"#;
        fs::write(&source, initial).unwrap();
        File::create(dir.0.join("source/Profile 1/Bookmarks")).unwrap().set_len(MAX_BOOKMARK_FILE + 1).unwrap();
        let mut p = Profile::open(&dir.0.join("target")).unwrap();
        assert_eq!(p.import_bookmarks(&[dir.0.join("source")]).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert!(p.bookmarks.is_empty());
        assert!(!dir.0.join("target/bookmarks.json").exists());
        assert_eq!(fs::read(source).unwrap(), initial);
        assert_eq!(fs::metadata(dir.0.join("source/Profile 1/Bookmarks")).unwrap().len(), MAX_BOOKMARK_FILE + 1);
    }

    #[test]
    fn failed_import_does_not_change_in_memory_bookmarks() {
        let dir = Temp::new("failed-import");
        fs::create_dir_all(dir.0.join("source/Default")).unwrap();
        fs::write(dir.0.join("source/Default/Bookmarks"), br#"{"roots":{"other":{"children":[{"url":"https://example.com/","name":"A"}]}}}"#).unwrap();
        let mut p = Profile::open(&dir.0.join("target")).unwrap();
        let dest = dir.0.join("target/bookmarks.json");
        fs::create_dir(&dest).unwrap();
        assert!(p.import_bookmarks(&[dir.0.join("source")]).is_err());
        assert!(p.bookmarks.is_empty());
        fs::remove_dir(&dest).unwrap();
        assert_eq!(p.import_bookmarks(&[dir.0.join("source")]).unwrap(), 1);
        assert_eq!(Profile::open(&dir.0.join("target")).unwrap().bookmarks, p.bookmarks);
    }

    #[test]
    fn failed_session_save_can_be_retried_without_losing_snapshot() {
        let dir = Temp::new("session-retry");
        let mut p = Profile::open(&dir.0).unwrap();
        let session = SavedSession { tabs: vec![SavedTab { address: "nimbo://newtab".into(), title: "x".into(), pinned: true, zoom_milli: DEFAULT_ZOOM_MILLI }], active: 0 };
        fs::create_dir(dir.0.join("session.json")).unwrap();
        assert!(p.save_session(session.clone()).is_err());
        assert_eq!(p.session, SavedSession::default());
        fs::remove_dir(dir.0.join("session.json")).unwrap();
        p.save_session(session.clone()).unwrap();
        assert_eq!(Profile::open(&dir.0).unwrap().session, session);
    }

    #[test]
    fn repeated_damage_preserves_previous_and_current_originals() {
        let dir = Temp::new("damage-again");
        fs::create_dir_all(&dir.0).unwrap();
        fs::write(dir.0.join("bookmarks.json"), b"first corrupt").unwrap();
        Profile::open(&dir.0).unwrap();
        fs::write(dir.0.join("bookmarks.json"), b"second corrupt").unwrap();
        let p = Profile::open(&dir.0).unwrap();
        assert_eq!(fs::read(dir.0.join("bookmarks.json.danificado")).unwrap(), b"first corrupt");
        assert_eq!(fs::read(dir.0.join("bookmarks.json.danificado.1")).unwrap(), b"second corrupt");
        assert!(p.warnings[0].contains("bookmarks.json.danificado.1"));
    }

    #[test]
    fn unrelated_existing_temp_file_is_not_overwritten() {
        let dir = Temp::new("preexisting-temp");
        let mut p = Profile::open(&dir.0).unwrap();
        fs::write(dir.0.join("session.tmp"), b"previous interrupted write").unwrap();
        let session = SavedSession { tabs: vec![SavedTab { address: "nimbo://newtab".into(), title: "x".into(), pinned: false, zoom_milli: DEFAULT_ZOOM_MILLI }], active: 0 };
        p.save_session(session.clone()).unwrap();
        assert_eq!(fs::read(dir.0.join("session.tmp")).unwrap(), b"previous interrupted write");
        assert_eq!(Profile::open(&dir.0).unwrap().session, session);
    }

    #[test]
    fn chrome_history_export_import_is_explicit_bounded_and_idempotent() {
        let dir = Temp::new("chrome-history");
        fs::create_dir_all(&dir.0).unwrap();
        let source = dir.0.join("History.json");
        let fixture = br#"{"Browser History":[
            {"title":"novo","url":"https://example.com/b","time_usec":3000123,"client_id":"ignored","favicon_url":"https://not-fetched.example/"},
            {"title":"antigo","url":"https://EXAMPLE.com","time_usec":1000123},
            {"title":"same second","url":"https://example.com/","time_usec":1000456},
            "Your data is encrypted and cannot be exported",
            {"title":"unsafe","url":"javascript:alert(1)","time_usec":2000000},
            {"title":"secret","url":"https://alice:secret@example.com/","time_usec":2000000},
            {"title":"file","url":"file:///C:/Synthetic/private.txt","time_usec":2000000},
            {"title":"missing time","url":"https://valid.example/"},
            {"title":"future","url":"https://future.example/","time_usec":18446744073709551615}
        ],"Typed Url":[]}"#;
        fs::write(&source, fixture).unwrap();
        let mut p = Profile::open(&dir.0.join("profile")).unwrap();
        let report = p.import_chrome_history(&source).unwrap();
        assert_eq!((report.read, report.imported, report.skipped, report.duplicate_or_older), (9, 2, 6, 1));
        assert_eq!(p.history.iter().map(|v| (v.address.as_str(), v.at)).collect::<Vec<_>>(),
            [("https://example.com/", 1), ("https://example.com/b", 3)]);
        assert_eq!(p.import_chrome_history(&source).unwrap().imported, 0);
        let persisted = fs::read_to_string(dir.0.join("profile/history.jsonl")).unwrap();
        assert!(!persisted.contains("client_id"));
        assert!(!persisted.contains("not-fetched"));
        assert!(!persisted.contains("alice:secret"));
        assert_eq!(Profile::open(&dir.0.join("profile")).unwrap().history, p.history);
        assert_eq!(fs::read(&source).unwrap(), fixture);
    }

    #[test]
    fn chrome_history_keeps_most_recent_visits_across_existing_and_imported() {
        let dir = Temp::new("chrome-history-retention");
        fs::create_dir_all(&dir.0).unwrap();
        let source = dir.0.join("History.json");
        let visits: Vec<_> = (0..MAX_HISTORY + 10).rev().map(|i| serde_json::json!({
            "title": format!("visit {i}"), "url": format!("https://e.example/{i}"), "time_usec": (i as u64) * 1_000_000
        })).collect();
        fs::write(&source, serde_json::to_vec(&serde_json::json!({"Browser History": visits})).unwrap()).unwrap();
        let mut p = Profile::open(&dir.0.join("profile")).unwrap();
        p.record_visit("existing", "https://existing.example/").unwrap();
        let existing = p.history[0].clone();
        let report = p.import_chrome_history(&source).unwrap();
        assert_eq!(p.history.len(), MAX_HISTORY);
        assert_eq!(p.history[0].at, 11);
        assert_eq!(p.history.last(), Some(&existing));
        assert_eq!(report.imported, MAX_HISTORY - 1);
        assert_eq!(report.duplicate_or_older, 11);
        assert_eq!(Profile::open(&dir.0.join("profile")).unwrap().history, p.history);
    }

    #[test]
    fn private_history_import_never_reads_a_source() {
        let dir = Temp::new("private-history-import");
        let mut p = Profile::private();
        assert_eq!(p.import_chrome_history(&dir.0.join("nonexistent.json")).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(p.history.is_empty());
    }

    #[test]
    fn invalid_history_export_does_not_touch_existing_history() {
        let dir = Temp::new("invalid-history-import");
        fs::create_dir_all(&dir.0).unwrap();
        let source = dir.0.join("History.json");
        let mut p = Profile::open(&dir.0.join("profile")).unwrap();
        p.record_visit("existing", "https://existing.example/").unwrap();
        let before = p.history.clone();
        let persisted = fs::read(dir.0.join("profile/history.jsonl")).unwrap();
        for json in [br#"{"Typed Url":[]}"#.as_slice(), br#"{"Browser History":[{"url":"https://e.example/","time_usec":1}"#.as_slice()] {
            fs::write(&source, json).unwrap();
            assert!(p.import_chrome_history(&source).is_err());
            assert_eq!(p.history, before);
            assert_eq!(fs::read(dir.0.join("profile/history.jsonl")).unwrap(), persisted);
        }
        File::create(&source).unwrap().set_len(MAX_HISTORY_IMPORT_FILE + 1).unwrap();
        assert!(p.import_chrome_history(&source).is_err());
        assert_eq!(p.history, before);
    }

    #[test]
    fn failed_history_import_snapshot_is_retryable() {
        let dir = Temp::new("history-import-write");
        fs::create_dir_all(&dir.0).unwrap();
        let source = dir.0.join("History.json");
        fs::write(&source, br#"{"Browser History":[{"url":"https://e.example/","time_usec":1000000}]}"#).unwrap();
        let mut p = Profile::open(&dir.0.join("profile")).unwrap();
        let dest = dir.0.join("profile/history.jsonl");
        fs::create_dir(&dest).unwrap();
        assert!(p.import_chrome_history(&source).is_err());
        assert!(p.history.is_empty());
        fs::remove_dir(&dest).unwrap();
        assert_eq!(p.import_chrome_history(&source).unwrap().imported, 1);
        assert_eq!(Profile::open(&dir.0.join("profile")).unwrap().history, p.history);
    }

    #[test]
    fn netscape_html_import_flattened_deduplicated_and_safe() {
        let dir = Temp::new("html-import");
        fs::create_dir_all(&dir.0).unwrap();
        let source = dir.0.join("Bookmarks.html");
        let fixture = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<!-- This is an automatically generated file.
<DT><A HREF="https://comment.example/">not a record</A>
     Do Not Edit! -->
<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
<TITLE>Bookmarks</TITLE>
<H1>Bookmarks</H1>
<DL><p>
    <DT><H3 ADD_DATE="1" LAST_MODIFIED="2" PERSONAL_TOOLBAR_FOLDER="true">Bookmarks bar</H3>
    <DL><p>
        <DT><A HREF="https://example.com/?a=1&b=2" ADD_DATE="3" ICON="data:image/png;base64,abc">Pão &amp; café &#x1f60a;</A>
        <DT><A HREF="https://EXAMPLE.COM/?a=1&b=2">Duplicate</A>
        <DT><A HREF="javascript:alert(1)">No script</A>
        <DT><A HREF="file:///C:/Synthetic/private.txt">No file</A>
        <DT><A HREF="https://alice:secret@example.com/">No credentials</A>
        <DT><A HREF="https://valid.example/">Unicode &lt;&gt; &quot; &#39;</A>
    </DL><p>
</DL><p>
"#;
        fs::write(&source, fixture).unwrap();
        let mut p = Profile::open(&dir.0.join("profile")).unwrap();
        assert_eq!(p.import_bookmarks_html(&source).unwrap(), 2);
        assert_eq!(p.import_bookmarks_html(&source).unwrap(), 0);
        assert_eq!(p.bookmarks.iter().map(|b| (b.address.as_str(), b.title.as_str())).collect::<Vec<_>>(),
            [("https://example.com/?a=1&b=2", "Pão & café 😊"), ("https://valid.example/", "Unicode <> \" '")]);
        assert_eq!(fs::read_to_string(&source).unwrap(), fixture);
        assert_eq!(Profile::open(&dir.0.join("profile")).unwrap().bookmarks, p.bookmarks);
    }

    #[test]
    fn firefox_style_html_is_supported_and_roundtrips_escaped_titles() {
        let dir = Temp::new("html-roundtrip");
        let mut p = Profile::open(&dir.0.join("from")).unwrap();
        let source = dir.0.join("firefox.html");
        let fixture = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<meta http-equiv="content-type" content="text/html; charset=UTF-8">
<title>Bookmarks</title>
<h1>Bookmarks Menu</h1>
<dl><p>
    <dt><h3 add_date="1" last_modified="2">Folder</h3>
    <dl><p>
        <dt><a href='https://example.org/?a=1&amp;b=2' add_date="1" last_modified="2" icon_uri="https://not-fetched.example/favicon" tags="one,two">Olá &amp; &lt;html&gt; &#10; &quot;x&quot; &#39;y&#39;</a>
        <dd>ignored description
    </dl><p>
</dl><p>
"#;
        fs::write(&source, fixture).unwrap();
        assert_eq!(p.import_bookmarks_html(&source).unwrap(), 1);
        let destination = dir.0.join("bookmarks.html");
        assert_eq!(p.export_bookmarks_html(&destination).unwrap(), 1);
        let output = fs::read_to_string(&destination).unwrap();
        assert!(output.contains("Olá &amp; &lt;html&gt; &#10; &quot;x&quot; &#39;y&#39;"));
        assert!(!output.contains("not-fetched"));
        assert_eq!(p.export_bookmarks_html(&destination).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&destination).unwrap(), output);
        let mut q = Profile::open(&dir.0.join("into")).unwrap();
        assert_eq!(q.import_bookmarks_html(&destination).unwrap(), 1);
        assert_eq!(q.bookmarks, p.bookmarks);
    }

    #[test]
    fn malformed_or_oversized_html_aborts_and_save_failure_can_retry() {
        let dir = Temp::new("html-failure");
        let mut p = Profile::open(&dir.0.join("profile")).unwrap();
        let path = dir.0.join("source.html");
        let prefix = "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p>\n<DT><A HREF=\"https://example.com/\">A</A>\n";
        for suffix in ["<script>bad</script>\n</DL><p>", "</DL><p>\n<DT><A HREF=\"https://late.example/\">late</A>", "<DT><A HREF=\"https://a.example/\" HREF=\"https://b.example/\">bad</A>\n</DL><p>", ""] {
            fs::write(&path, format!("{prefix}{suffix}")).unwrap();
            assert!(p.import_bookmarks_html(&path).is_err());
            assert!(p.bookmarks.is_empty());
        }
        File::create(&path).unwrap().set_len(MAX_BOOKMARK_FILE + 1).unwrap();
        assert!(p.import_bookmarks_html(&path).is_err());
        fs::write(&path, format!("{prefix}</DL><p>")).unwrap();
        let dest = dir.0.join("profile/bookmarks.json");
        fs::create_dir(&dest).unwrap();
        assert!(p.import_bookmarks_html(&path).is_err());
        assert!(p.bookmarks.is_empty());
        fs::remove_dir(&dest).unwrap();
        assert_eq!(p.import_bookmarks_html(&path).unwrap(), 1);
    }

    #[test]
    fn private_exchange_is_denied_before_any_path_access() {
        let dir = Temp::new("private-html");
        let invalid = dir.0.join("missing.html");
        let mut p = Profile::private();
        assert_eq!(p.import_bookmarks_html(&invalid).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(p.export_bookmarks_html(&invalid).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(p.export_chrome_history(&invalid).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(!dir.0.exists());
    }

    #[test]
    fn history_json_export_roundtrips_and_never_overwrites() {
        let dir = Temp::new("history-export");
        let mut p = Profile::open(&dir.0.join("from")).unwrap();
        p.record_visit("A", "https://example.com/").unwrap();
        p.record_visit("B", "https://example.com/b").unwrap();
        p.record_visit("Skipped credentials", "https://alice:secret@example.com/").unwrap();
        p.record_visit("Skipped file", "file:///C:/Synthetic/private.txt").unwrap();
        let destination = dir.0.join("History.json");
        assert_eq!(p.export_chrome_history(&destination).unwrap(), 2);
        let output = fs::read_to_string(&destination).unwrap();
        assert!(!output.contains("secret"));
        assert!(!output.contains("private.txt"));
        assert_eq!(p.export_chrome_history(&destination).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&destination).unwrap(), output);
        let mut q = Profile::open(&dir.0.join("into")).unwrap();
        assert_eq!(q.import_chrome_history(&destination).unwrap().imported, 2);
        assert_eq!(q.history.as_slice(), &p.history[..2]);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 3);
    }

    #[cfg(windows)]
    #[test]
    fn exchange_rejects_windows_device_and_stream_paths_without_opening() {
        let dir = Temp::new("html-windows-paths");
        let mut p = Profile::open(&dir.0.join("profile")).unwrap();
        for invalid in [dir.0.join("file.html:stream"), dir.0.join("NUL.html"), PathBuf::from(r"\\.\NUL"), PathBuf::from(r"\\invalid.example\share\bookmarks.html")] {
            assert_eq!(p.import_bookmarks_html(&invalid).unwrap_err().kind(), io::ErrorKind::InvalidInput);
            assert_eq!(p.export_bookmarks_html(&invalid).unwrap_err().kind(), io::ErrorKind::InvalidInput);
            assert_eq!(p.import_chrome_history(&invalid).unwrap_err().kind(), io::ErrorKind::InvalidInput);
            assert_eq!(p.export_chrome_history(&invalid).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        }
    }

    #[cfg(windows)]
    #[test]
    fn exchange_windows_local_drive_policy_and_verbatim_disk_are_consistent() {
        assert_eq!(exchange_local_drive(Path::new(r"C:\Synthetic\Histórico.json")).unwrap(), b'C');
        assert_eq!(exchange_local_drive(Path::new(r"\\?\C:\Synthetic\Histórico.json")).unwrap(), b'C');
        for invalid in [r"\\?\UNC\fake.example\share\file.html", r"C:\Synthetic\..\file.html",
                        r"C:\Synthetic\CONIN$.json", r"C:\Synthetic\name. ", r"C:\Synthetic\a.html:stream"] {
            assert!(exchange_local_drive(Path::new(invalid)).is_err(), "{invalid}");
        }
        for kind in [0, 1, 4, 7] { // includes DRIVE_REMOTE, without contacting a real network
            assert!(!local_drive_kind(kind, true));
            assert!(!local_drive_kind(kind, false));
        }
        for kind in [2, 3, 6] {
            assert!(local_drive_kind(kind, true));
            assert!(local_drive_kind(kind, false));
        }
        assert!(local_drive_kind(5, true));
        assert!(!local_drive_kind(5, false));
    }

    #[cfg(windows)]
    #[test]
    fn profile_lease_blocks_second_writer_and_allows_independent_profile() {
        let dir = Temp::new("profile-lease");
        let a = dir.0.join("profile-a");
        let b = dir.0.join("profile-b");
        let first = ProfileLease::acquire(&a).unwrap();
        assert_eq!(ProfileLease::acquire(&a).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        let other = ProfileLease::acquire(&b).unwrap();
        assert!(ProfileLease::acquire(&a).is_err());
        // The persistent lock filename does not itself block reopening.
        drop(first);
        let again = ProfileLease::acquire(&a).unwrap();
        assert_eq!(ProfileLease::acquire(&a).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        drop(again);
        drop(other);
        assert!(a.join("nimbo-profile.lock").is_file());
        assert!(ProfileLease::acquire(&a).is_ok());
    }

    // The actual OS sharing rule must also hold between *processes*, not
    // just two File handles opened from the same Rust test process.
    #[cfg(windows)]
    #[test]
    fn profile_lease_cross_process_refusal_and_reopen() {
        use std::process::Command;
        let dir = Temp::new("profile-lease-cross-process");
        fs::create_dir_all(&dir.0).unwrap();
        fs::write(dir.0.join("fixture-marker"), b"nimbo synthetic lease fixture").unwrap();
        let owner = ProfileLease::acquire(&dir.0.join("profile-a")).unwrap();
        let probe = |mode: &str| {
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "profile::tests::profile_lease_child_probe", "--nocapture"])
                .env("NIMBO_QA_LEASE_MODE", mode)
                .env("NIMBO_QA_LEASE_PARENT", std::process::id().to_string())
                .output().unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && stdout.contains("NIMBO_QA_LEASE_PROBE_OK"),
                "child probe {mode} did not execute successfully: {stdout}\n{}",
                String::from_utf8_lossy(&output.stderr));
        };
        probe("blocked-a");
        probe("free-b");
        // Opening another profile in another process cannot release A.
        probe("blocked-a");
        drop(owner);
        probe("free-a");
    }

    #[cfg(windows)]
    #[test]
    fn profile_lease_child_probe() {
        let Some(mode) = std::env::var_os("NIMBO_QA_LEASE_MODE") else { return };
        let parent: u32 = std::env::var("NIMBO_QA_LEASE_PARENT").unwrap().parse().unwrap();
        // Only a known fixture under the test temp directory, not a supplied
        // path or actual user browser profile. The parent creates this marker.
        let root = std::env::temp_dir().join(format!("nimbo-test-{parent}-profile-lease-cross-process"));
        assert_eq!(fs::read(root.join("fixture-marker")).unwrap(), b"nimbo synthetic lease fixture");
        match mode.to_str().unwrap() {
            "blocked-a" => assert_eq!(ProfileLease::acquire(&root.join("profile-a")).unwrap_err().kind(), io::ErrorKind::WouldBlock),
            "free-a" => drop(ProfileLease::acquire(&root.join("profile-a")).unwrap()),
            "free-b" => drop(ProfileLease::acquire(&root.join("profile-b")).unwrap()),
            _ => panic!("unknown synthetic child probe"),
        }
        println!("NIMBO_QA_LEASE_PROBE_OK");
    }

    #[cfg(windows)]
    #[test]
    fn profile_lease_does_not_truncate_existing_file_or_use_directory() {
        let dir = Temp::new("profile-lease-types");
        fs::create_dir_all(&dir.0).unwrap();
        let file = dir.0.join("nimbo-profile.lock");
        fs::write(&file, b"synthetic old bytes").unwrap();
        drop(ProfileLease::acquire(&dir.0).unwrap());
        assert_eq!(fs::read(&file).unwrap(), b"synthetic old bytes");
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert!(ProfileLease::acquire(&dir.0).is_err());
        assert!(file.is_dir());
    }

    #[cfg(windows)]
    #[test]
    fn private_profile_requires_no_lease_or_persistent_root() {
        let dir = Temp::new("profile-lease-private");
        let p = Profile::private();
        assert!(p.dir().is_none());
        assert!(ProfileLease::for_profile(p.dir()).unwrap().is_none());
        assert!(!dir.0.exists());
    }

    #[cfg(windows)]
    #[test]
    fn profile_lease_does_not_follow_lock_reparse_point_when_supported() {
        use std::os::windows::fs::symlink_file;
        let dir = Temp::new("profile-lease-reparse");
        fs::create_dir_all(&dir.0).unwrap();
        let target = dir.0.join("synthetic-target");
        let link = dir.0.join("nimbo-profile.lock");
        fs::write(&target, b"synthetic").unwrap();
        match symlink_file(&target, &link) {
            Ok(()) => {
                assert!(ProfileLease::acquire(&dir.0).is_err());
                assert_eq!(fs::read(&target).unwrap(), b"synthetic");
                assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
            }
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied || error.raw_os_error() == Some(1314) => {
                eprintln!("Fixture de symlink indisponível por privilégio do executor Windows; verificação do tipo de arquivo continua coberta.");
            }
            Err(error) => panic!("Falha ao criar fixture de symlink: {error}"),
        }
    }

    #[test]
    fn private_mode_records_no_history() {
        let mut p = Profile::private();
        p.record_visit("a", "https://a.example/").unwrap();
        assert!(p.history.is_empty());
    }
}
