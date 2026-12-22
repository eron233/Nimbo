//! Local-only user data: settings, bookmarks, history and the last session.
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::address::{Destination, SearchEngine};

pub const MAX_HISTORY: usize = 5_000;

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
            warnings: Vec::new(),
        }
    }

    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let mut warnings = Vec::new();
        let settings = load(dir, "settings.json", &mut warnings);
        let bookmarks = load(dir, "bookmarks.json", &mut warnings);
        let session = load(dir, "session.json", &mut warnings);
        let mut profile = Self { dir: Some(dir.to_owned()), settings, bookmarks, history: Vec::new(), session, warnings };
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
        self.session = session;
        self.save("session.json", &self.session)
    }

    pub fn is_bookmarked(&self, address: &str) -> bool {
        self.bookmarks.iter().any(|b| b.address == address)
    }

    /// Add the address, or remove it when already present.
    pub fn toggle_bookmark(&mut self, title: &str, address: &str) -> io::Result<()> {
        if self.is_bookmarked(address) {
            self.bookmarks.retain(|b| b.address != address);
        } else {
            self.bookmarks.push(Bookmark { title: title.to_owned(), address: address.to_owned() });
        }
        self.save("bookmarks.json", &self.bookmarks)
    }

    /// Add the bookmarks of every Chrome or Edge profile found in `folders`, without their
    /// subfolders. Only reads those browsers' files. Returns how many were new.
    pub fn import_bookmarks(&mut self, folders: &[PathBuf]) -> io::Result<usize> {
        let before = self.bookmarks.len();
        for profile in folders.iter().filter_map(|f| fs::read_dir(f).ok()).flatten().flatten() {
            let Ok(bytes) = fs::read(profile.path().join("Bookmarks")) else { continue };
            let Ok(file) = serde_json::from_slice::<serde_json::Value>(&bytes) else { continue };
            for root in file["roots"].as_object().into_iter().flat_map(|roots| roots.values()) {
                self.add_imported(root);
            }
        }
        let added = self.bookmarks.len() - before;
        if added > 0 {
            self.save("bookmarks.json", &self.bookmarks)?;
        }
        Ok(added)
    }

    fn add_imported(&mut self, item: &serde_json::Value) {
        if let Some(address) = item["url"].as_str()
            && matches!(Destination::parse(address), Some(Destination::Web(_)))
            && !self.is_bookmarked(address)
        {
            self.bookmarks.push(Bookmark { title: item["name"].as_str().unwrap_or_default().to_owned(), address: address.to_owned() });
        }
        for child in item["children"].as_array().into_iter().flatten() {
            self.add_imported(child);
        }
    }

    /// Append one line per visit instead of rewriting the file. Private mode records nothing.
    pub fn record_visit(&mut self, title: &str, address: &str) -> io::Result<()> {
        let Some(dir) = &self.dir else { return Ok(()) };
        if self.history.last().is_some_and(|v| v.address == address && v.title == title) {
            return Ok(());
        }
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let visit = Visit { title: title.to_owned(), address: address.to_owned(), at };
        let mut line = serde_json::to_vec(&visit)?;
        line.push(b'\n');
        OpenOptions::new().create(true).append(true).open(dir.join("history.jsonl"))?.write_all(&line)?;
        self.history.push(visit);
        if self.history.len() > MAX_HISTORY {
            self.history.remove(0);
        }
        Ok(())
    }

    pub fn clear_history(&mut self) -> io::Result<()> {
        self.history.clear();
        match &self.dir {
            Some(dir) => remove_if_present(&dir.join("history.jsonl")),
            None => Ok(()),
        }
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
        let mut lines = 0;
        for line in BufReader::new(file).split(b'\n') {
            lines += 1;
            // A torn last line after a crash loses that visit only.
            if let Ok(visit) = serde_json::from_slice(&line?) {
                self.history.push(visit);
            }
        }
        let excess = self.history.len().saturating_sub(MAX_HISTORY);
        self.history.drain(..excess);
        if lines > self.history.len() {
            let mut bytes = Vec::new();
            for visit in &self.history {
                serde_json::to_writer(&mut bytes, visit)?;
                bytes.push(b'\n');
            }
            write_atomic(&path, &bytes)?;
        }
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

/// A damaged file is set aside, never deleted, and defaults are used in its place.
fn load<T: DeserializeOwned + Default>(dir: &Path, name: &str, warnings: &mut Vec<String>) -> T {
    let path = dir.join(name);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return T::default(),
        Err(e) => {
            warnings.push(format!("Não foi possível ler {name}: {e}"));
            return T::default();
        },
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        let kept = format!("{name}.danificado");
        let _ = fs::rename(&path, dir.join(&kept));
        warnings.push(format!("{name} estava danificado e foi guardado como {kept}."));
        T::default()
    })
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    let mut file = File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)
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
    fn private_mode_records_no_history() {
        let mut p = Profile::private();
        p.record_visit("a", "https://a.example/").unwrap();
        assert!(p.history.is_empty());
    }
}
