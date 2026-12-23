use nimbo_core::desktop::{DesktopModel, MAX_SNAPSHOT_BYTES};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf, Prefix},
    time::{SystemTime, UNIX_EPOCH},
};

const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const REPARSE_POINT: u32 = 0x400;

pub struct SessionFile {
    path: PathBuf,
    last_saved: Option<Vec<u8>>,
    _lock: File,
}

impl SessionFile {
    pub fn open(path: &Path) -> Result<(Self, DesktopModel), String> {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.contains(':') && !name.ends_with([' ', '.']))
            .ok_or("Expected a regular session filename")?;
        let parent = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let parent =
            fs::canonicalize(parent).map_err(|error| format!("Session directory: {error}"))?;
        if !matches!(parent.components().next(),
            Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        {
            return Err("Expected a local Windows drive for the session file".into());
        }
        let path = parent.join(name);
        let lock_path = parent.join(format!("{name}.lock"));
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(lock_path)
            .map_err(|error| format!("Session access lock: {error}"))?;
        regular_file(&lock)?;
        let original = read_snapshot(&path)?;
        let model = match original.as_deref() {
            Some(bytes) => DesktopModel::from_snapshot(bytes).map_err(|error| error.to_string())?,
            None => DesktopModel::new().map_err(|error| error.to_string())?,
        };
        Ok((
            Self {
                path,
                last_saved: original,
                _lock: lock,
            },
            model,
        ))
    }

    pub fn has_snapshot(&self) -> bool {
        self.last_saved.is_some()
    }

    pub fn save(&mut self, model: &DesktopModel) -> Result<(), String> {
        let bytes = model.snapshot().map_err(|error| error.to_string())?;
        if self.last_saved.as_deref() == Some(bytes.as_slice()) {
            return Ok(());
        }
        if read_snapshot(&self.path)? != self.last_saved {
            return Err(
                "Session file changed outside this window; current file was preserved".into(),
            );
        }

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_nanos();
        let temporary = self
            .path
            .with_extension(format!("nimbo-{}-{nonce}.tmp", std::process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| format!("Create temporary session file: {error}"))?;
        let written = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        if let Err(error) = written.and_then(|_| fs::rename(&temporary, &self.path)) {
            let _ = fs::remove_file(&temporary);
            return Err(format!("Replace session snapshot: {error}"));
        }
        self.last_saved = Some(bytes);
        Ok(())
    }
}

#[derive(Debug)]
pub struct ProfileName(String);

impl ProfileName {
    pub fn parse(text: &std::ffi::OsStr) -> Result<Self, String> {
        let name = text
            .to_str()
            .filter(|name| {
                (1..=32).contains(&name.len())
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            })
            .ok_or("Profile names need 1–32 ASCII letters, digits, hyphens or underscores")?;
        Ok(Self(name.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn session_path(&self, root: Option<&Path>) -> Result<PathBuf, String> {
        let root = match root {
            Some(root) => root.to_path_buf(),
            None => PathBuf::from(
                std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is unavailable")?,
            )
            .join("Nimbo")
            .join("Profiles"),
        };
        fs::create_dir_all(&root).map_err(|error| format!("Create profile root: {error}"))?;
        let directory = root.join(format!("profile-{}", self.0));
        match fs::create_dir(&directory) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(format!("Create profile directory: {error}")),
        }
        let metadata = fs::symlink_metadata(&directory).map_err(|error| error.to_string())?;
        if !metadata.is_dir() || metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err("Nimbo profile must use a regular directory".into());
        }
        Ok(directory.join("session.nms"))
    }
}

fn regular_file(file: &File) -> Result<(), String> {
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
        return Err("Session path does not name a regular file".into());
    }
    Ok(())
}

fn read_snapshot(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Open session snapshot: {error}")),
    };
    regular_file(&file)?;
    let mut bytes = Vec::new();
    file.take((MAX_SNAPSHOT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Read session snapshot: {error}"))?;
    if bytes.len() > MAX_SNAPSHOT_BYTES {
        return Err("Session snapshot exceeds the size limit".into());
    }
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbo_core::desktop::{Command, LocalDestination};

    #[test]
    fn locks_replaces_and_preserves_unexpected_contents() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("nimbo-session-file-{}-{nonce}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("test.nms");
        let lock = directory.join("test.nms.lock");
        {
            let (mut file, model) = SessionFile::open(&path).unwrap();
            assert!(!file.has_snapshot());
            assert!(SessionFile::open(&path).is_err());
            file.save(&model).unwrap();
        }
        {
            let (mut file, mut model) = SessionFile::open(&path).unwrap();
            assert!(file.has_snapshot());
            model.execute(Command::Documents).unwrap();
            file.save(&model).unwrap();
            model.execute(Command::About).unwrap();
            file.save(&model).unwrap();
        }
        {
            let (mut file, mut restored) = SessionFile::open(&path).unwrap();
            assert_eq!(
                restored.active_page().map(nimbo_core::desktop::address),
                Some(LocalDestination::About.address())
            );
            fs::write(&path, b"unexpected external change").unwrap();
            restored.execute(Command::Documents).unwrap();
            assert!(file.save(&restored).is_err());
        }
        assert!(SessionFile::open(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"unexpected external change");
        fs::remove_file(&path).unwrap();
        fs::remove_file(&lock).unwrap();
        fs::remove_dir(&directory).unwrap();
    }
}
