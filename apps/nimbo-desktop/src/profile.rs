//! Local-only user data: settings, bookmarks, history and the last session.
use std::collections::{BTreeSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::address::{Destination, SearchEngine};

pub const MAX_HISTORY: usize = 5_000;
const HISTORY_COMPACT_AFTER: usize = 256;
const MAX_HISTORY_LINE: usize = 64 * 1024;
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
    #[default]
    System,
    Light,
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
            theme: Theme::System,
            accent: [37, 99, 235],
            search: SearchEngine::default(),
            show_bookmarks_bar: true,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub address: String,
    pub title: String,
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SavedSession {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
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
        write_atomic_with(path, |file| {
            // Stream the bounded history to avoid a second in-memory copy.
            let mut writer = io::BufWriter::new(file);
            for visit in &self.history {
                serde_json::to_writer(&mut writer, visit)?;
                writer.write_all(b"\n")?;
            }
            writer.flush()
        })?;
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
    fn data_survives_reopening() {
        let dir = Temp::new("roundtrip");
        let mut p = Profile::open(&dir.0).unwrap();
        p.settings.theme = Theme::Dark;
        p.settings.shield_exceptions.insert("loja.example".into());
        p.save_settings().unwrap();
        p.toggle_bookmark("Exemplo", "https://example.com/").unwrap();
        p.record_visit("Pão", "https://example.com/pao").unwrap();
        let session = SavedSession { tabs: vec![SavedTab { address: "nimbo://newtab".into(), title: "x".into(), pinned: true }], active: 0 };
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
        let session = SavedSession { tabs: vec![SavedTab { address: "nimbo://newtab".into(), title: "x".into(), pinned: true }], active: 0 };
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
        let session = SavedSession { tabs: vec![SavedTab { address: "nimbo://newtab".into(), title: "x".into(), pinned: false }], active: 0 };
        p.save_session(session.clone()).unwrap();
        assert_eq!(fs::read(dir.0.join("session.tmp")).unwrap(), b"previous interrupted write");
        assert_eq!(Profile::open(&dir.0).unwrap().session, session);
    }

    #[test]
    fn private_mode_records_no_history() {
        let mut p = Profile::private();
        p.record_visit("a", "https://a.example/").unwrap();
        assert!(p.history.is_empty());
    }
}
