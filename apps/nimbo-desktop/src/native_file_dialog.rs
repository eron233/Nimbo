//! Explicit Windows file selection for trusted browser chrome. Never used
//! for a webpage file upload or by a renderer-supplied path.
use std::io;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FileChoice {
    ImportHistory,
    ImportBookmarks,
    ExportBookmarks,
    ExportHistory,
}

#[cfg(windows)]
#[derive(Clone, Copy)]
struct Spec<'a> {
    title: &'a str,
    label: &'a str,
    pattern: &'a str,
    extension: &'a str,
    suggested: &'a str,
    save: bool,
}

#[cfg(windows)]
impl FileChoice {
    fn spec(self) -> Spec<'static> {
        match self {
            Self::ImportHistory => Spec {
                title: "Importar histórico do Chrome",
                label: "Histórico exportado pelo Chrome (*.json)",
                pattern: "*.json",
                extension: "json",
                suggested: "",
                save: false,
            },
            Self::ImportBookmarks => Spec {
                title: "Importar favoritos de um arquivo HTML",
                label: "Favoritos HTML (*.html;*.htm)",
                pattern: "*.html;*.htm",
                extension: "html",
                suggested: "",
                save: false,
            },
            Self::ExportBookmarks => Spec {
                title: "Exportar favoritos",
                label: "Favoritos HTML (*.html)",
                pattern: "*.html",
                extension: "html",
                suggested: "nimbo-favoritos.html",
                save: true,
            },
            Self::ExportHistory => Spec {
                title: "Exportar histórico",
                label: "Histórico JSON (*.json)",
                pattern: "*.json",
                extension: "json",
                suggested: "nimbo-historico.json",
                save: true,
            },
        }
    }
}

#[cfg(windows)]
fn filter_utf16(spec: Spec<'_>) -> Vec<u16> {
    spec.label.encode_utf16().chain([0]).chain(spec.pattern.encode_utf16()).chain([0, 0]).collect()
}

/// Accept only one fully qualified local-drive path. The actual file operation
/// must independently reject reparse points, invalid file types and remote
/// volumes. This check is not a guarantee that a drive letter is local.
#[cfg(windows)]
fn decode_selection(buffer: &[u16]) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use std::path::{Component, Prefix};
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "Escolha um único arquivo em uma unidade local.");
    let end = buffer.iter().position(|unit| *unit == 0).ok_or_else(invalid)?;
    if end == 0 || end > 32767 || buffer[end+1..].iter().any(|unit| *unit != 0) {
        return Err(invalid());
    }
    let path = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..end]));
    let mut components = path.components();
    if !path.is_absolute()
        || !matches!(components.next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        || components.next() != Some(Component::RootDir)
    {
        return Err(invalid());
    }
    let mut file = false;
    for component in components {
        match component {
            Component::Normal(part) if !part.as_encoded_bytes().contains(&b':') => file = true,
            _ => return Err(invalid()),
        }
    }
    if !file { return Err(invalid()); }
    Ok(path)
}

#[cfg(windows)]
fn safe_suggestion(value: &str) -> &str {
    let stem = value.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| stem.strip_prefix(prefix)
            .is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")));
    if value.is_empty() || value.encode_utf16().count() > 255 || reserved
        || value.starts_with(' ') || value.ends_with([' ', '.'])
        || value.chars().any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        "download"
    } else {
        value
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use super::*;
    use windows::core::{PCWSTR, PWSTR, HRESULT};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        Common::COMDLG_FILTERSPEC, FileOpenDialog, FileSaveDialog, IFileDialog,
        FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
        FOS_NOCHANGEDIR, FOS_NODEREFERENCELINKS, FOS_PATHMUSTEXIST,
        FOS_NOREADONLYRETURN, FOS_NOTESTFILECREATE, SIGDN_FILESYSPATH,
    };

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // Balances the successful CoInitializeEx on this UI thread.
            unsafe { CoUninitialize(); }
        }
    }

    struct ResultPath(PWSTR);
    impl Drop for ResultPath {
        fn drop(&mut self) {
            // IShellItem::GetDisplayName returns a CoTaskMemAlloc string.
            unsafe { CoTaskMemFree(Some(self.0.0.cast())); }
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn convert(error: windows::core::Error) -> io::Error {
        // Do not echo a selected path or private content into diagnostics.
        io::Error::other(format!("Diálogo de arquivo do Windows falhou ({:#010X}).", error.code().0 as u32))
    }

    pub fn choose(owner: isize, choice: FileChoice) -> io::Result<Option<PathBuf>> {
        choose_spec(owner, choice.spec())
    }

    pub fn choose_download(owner: isize, suggestion: &str) -> io::Result<Option<PathBuf>> {
        choose_spec(owner, Spec {
            title: "Salvar download",
            label: "Todos os arquivos (*.*)",
            pattern: "*.*",
            extension: "",
            suggested: safe_suggestion(suggestion),
            save: true,
        })
    }

    fn choose_spec(owner: isize, spec: Spec<'_>) -> io::Result<Option<PathBuf>> {
        // SAFETY: main browser thread only. COM interfaces remain in this
        // apartment; owned UTF-16 strings live through each synchronous call.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok().map_err(convert)?;
            let _apartment = Apartment;
            let class = if spec.save { &FileSaveDialog } else { &FileOpenDialog };
            let dialog: IFileDialog = CoCreateInstance(class, None, CLSCTX_INPROC_SERVER).map_err(convert)?;
            let mut options = FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR
                | FOS_DONTADDTORECENT | FOS_NODEREFERENCELINKS;
            options |= if spec.save { FOS_NOREADONLYRETURN | FOS_NOTESTFILECREATE } else { FOS_FILEMUSTEXIST };
            dialog.SetOptions(options).map_err(convert)?;
            let filter = filter_utf16(spec);
            let pattern = filter.iter().position(|u| *u == 0).expect("filter separator") + 1;
            let types = [COMDLG_FILTERSPEC {
                pszName: PCWSTR(filter.as_ptr()),
                pszSpec: PCWSTR(filter.as_ptr().add(pattern)),
            }];
            dialog.SetFileTypes(&types).map_err(convert)?;
            dialog.SetFileTypeIndex(1).map_err(convert)?;
            let title = wide(spec.title);
            dialog.SetTitle(PCWSTR(title.as_ptr())).map_err(convert)?;
            if spec.save {
                let extension = wide(spec.extension);
                let suggested = wide(spec.suggested);
                if !spec.extension.is_empty() {
                    dialog.SetDefaultExtension(PCWSTR(extension.as_ptr())).map_err(convert)?;
                }
                dialog.SetFileName(PCWSTR(suggested.as_ptr())).map_err(convert)?;
            }
            match dialog.Show(Some(HWND(owner as *mut _))) {
                Ok(()) => {}
                Err(error) if error.code() == HRESULT(0x800704C7u32 as i32) => return Ok(None),
                Err(error) => return Err(convert(error)),
            }
            let item = dialog.GetResult().map_err(convert)?;
            let result = ResultPath(item.GetDisplayName(SIGDN_FILESYSPATH).map_err(convert)?);
            if result.0.is_null() {
                return Err(io::Error::other("O diálogo não retornou um arquivo."));
            }
            // The OS returned an owned, NUL-terminated string. Copy only
            // after checking its length; the guard frees it on all exits.
            let units = result.0.as_wide();
            if units.len() > 32767 {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "Caminho de arquivo muito longo."));
            }
            let selected: Vec<u16> = units.iter().copied().chain([0]).collect();
            decode_selection(&selected).map(Some)
        }
    }
}

#[cfg(windows)]
pub use imp::{choose, choose_download};

#[cfg(not(windows))]
pub fn choose(_: isize, _: FileChoice) -> io::Result<Option<PathBuf>> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "O seletor nativo está disponível apenas no Windows."))
}

#[cfg(not(windows))]
pub fn choose_download(_: isize, _: &str) -> io::Result<Option<PathBuf>> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "O seletor nativo está disponível apenas no Windows."))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn buffer(path: &str) -> Vec<u16> {
        path.encode_utf16().chain([0; 8]).collect()
    }

    #[test]
    fn single_native_selection_preserves_unicode() {
        assert_eq!(decode_selection(&buffer(r"C:\Users\Test\Histórico.json")).unwrap(),
            PathBuf::from(r"C:\Users\Test\Histórico.json"));
    }

    #[test]
    fn ambiguous_and_remote_destinations_are_rejected() {
        for path in [r"\\server\share\history.json", r"\\?\UNC\server\share\history.json",
                     r"\\.\NUL", r"C:\data\history.json:stream", r"data\history.json",
                     r"C:\data\..\history.json", ""] {
            assert!(decode_selection(&buffer(path)).is_err(), "{path}");
        }
        assert!(decode_selection(&[b'C' as u16, b':' as u16]).is_err());
        assert!(decode_selection(&"C:\\data\0first.json\0".encode_utf16().collect::<Vec<_>>()).is_err());
    }

    #[test]
    fn download_suggestion_is_only_a_safe_basename() {
        for value in ["", "..", "CON.txt", "LPT1.txt", "bad/name", "bad\\name", "bad:name", "bad.", " bad"] {
            assert_eq!(safe_suggestion(value), "download");
        }
        assert_eq!(safe_suggestion("relatório.pdf"), "relatório.pdf");
    }

    #[test]
    fn native_filters_have_two_terminators_and_no_wildcard_all_files() {
        for kind in [FileChoice::ImportHistory, FileChoice::ImportBookmarks,
                     FileChoice::ExportBookmarks, FileChoice::ExportHistory] {
            let spec = kind.spec();
            let filter = filter_utf16(spec);
            assert_eq!(&filter[filter.len()-2..], &[0, 0]);
            let strings: Vec<_> = filter.split(|u| *u == 0).filter(|s| !s.is_empty()).collect();
            assert_eq!(strings.len(), 2);
            assert!(!String::from_utf16_lossy(strings[1]).contains("*.*"));
            assert_eq!(spec.save, matches!(kind, FileChoice::ExportBookmarks | FileChoice::ExportHistory));
        }
    }
}
