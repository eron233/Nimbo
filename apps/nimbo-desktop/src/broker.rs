//! The narrow channel between the broker and the sandboxed browser (`src/sandbox.rs`).
//!
//! The sandboxed browser cannot open the user's files or the password vault. For the few
//! things that need them it asks the broker over two inherited pipes. Every request ends in
//! a native Windows dialog that the user answers, so a page that takes over the browser can
//! annoy the user with dialogs but cannot read or write a file the user did not pick, and
//! never receives a password: the vault only lists sites and user names.
//!
//! Frame: u32 JSON length, u32 data length (little-endian), the JSON, then the raw data.
#![cfg(windows)]
#![allow(unsafe_code)]

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::native_file_dialog::{self, FileChoice};

/// Child argument followed by the two inherited handle values: reply pipe, request pipe.
pub const CHANNEL_FLAG: &str = "--canal";
const MAX_JSON: u32 = 1 << 20;
/// Largest file the broker reads or writes for the browser; Nimbo's own limits are lower.
pub const MAX_DATA: u32 = 64 << 20;

/// A file exchange started from the browser settings.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exchange {
    ImportHistory,
    ImportBookmarks,
    ExportBookmarks,
    ExportHistory,
}

impl Exchange {
    pub fn from_choice(choice: FileChoice) -> Self {
        match choice {
            FileChoice::ImportHistory => Self::ImportHistory,
            FileChoice::ImportBookmarks => Self::ImportBookmarks,
            FileChoice::ExportBookmarks => Self::ExportBookmarks,
            FileChoice::ExportHistory => Self::ExportHistory,
        }
    }

    fn choice(self) -> FileChoice {
        match self {
            Self::ImportHistory => FileChoice::ImportHistory,
            Self::ImportBookmarks => FileChoice::ImportBookmarks,
            Self::ExportBookmarks => FileChoice::ExportBookmarks,
            Self::ExportHistory => FileChoice::ExportHistory,
        }
    }

    fn imports(self) -> bool {
        matches!(self, Self::ImportHistory | Self::ImportBookmarks)
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
pub enum Request {
    /// Show an open dialog and reply with the chosen file's bytes.
    Import { exchange: Exchange, owner: isize },
    /// Show a save dialog and write the attached bytes to a new file there.
    Export { exchange: Exchange, owner: isize },
    /// The bytes of the file named with `--import-history` when Nimbo started; once.
    StartupImport,
    /// Manage the password vault through its own native dialogs.
    Vault { operation: VaultOperation, owner: isize },
    /// Ask where to save a download; the browser already showed its source.
    DownloadChoose { suggestion: String, owner: isize },
    /// The response was accepted: create the staging file. `expected` is its declared length.
    DownloadBegin { expected: Option<u64> },
    /// Bytes of the response, attached.
    DownloadChunk,
    /// Publish the file under its chosen name.
    DownloadFinish,
    /// Discard the download and any partial file.
    DownloadCancel,
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
pub enum VaultOperation {
    List,
    Save { site: String, user: String },
    Remove { origin: String, user: String },
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
pub enum Response {
    /// The bytes follow the JSON.
    Data,
    Saved,
    Cancelled,
    Failed(String),
    /// Sites and user names in the vault, never passwords.
    Credentials { keys: Vec<(String, String)>, notice: Option<String> },
    Downloaded { bytes: u64, cleanup_warning: bool },
}

fn write_frame(writer: &mut impl Write, message: &impl Serialize, data: &[u8]) -> io::Result<()> {
    let json = serde_json::to_vec(message).map_err(io::Error::other)?;
    if json.len() > MAX_JSON as usize || data.len() > MAX_DATA as usize {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "mensagem grande demais"));
    }
    let mut header = [0u8; 8];
    header[..4].copy_from_slice(&(json.len() as u32).to_le_bytes());
    header[4..].copy_from_slice(&(data.len() as u32).to_le_bytes());
    writer.write_all(&header)?;
    writer.write_all(&json)?;
    writer.write_all(data)?;
    writer.flush()
}

/// `Ok(None)` when the other side closed the channel between messages.
fn read_frame<T: DeserializeOwned>(reader: &mut impl Read) -> io::Result<Option<(T, Vec<u8>)>> {
    let mut header = [0u8; 8];
    let mut filled = 0;
    while filled < header.len() {
        match reader.read(&mut header[filled..]) {
            Ok(0) if filled == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {},
            // A closed anonymous pipe reports ERROR_BROKEN_PIPE.
            Err(error) if filled == 0 && error.raw_os_error() == Some(109) => return Ok(None),
            Err(error) => return Err(error),
        }
    }
    let json_len = u32::from_le_bytes(header[..4].try_into().expect("four bytes"));
    let data_len = u32::from_le_bytes(header[4..].try_into().expect("four bytes"));
    if json_len > MAX_JSON || data_len > MAX_DATA {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "mensagem grande demais"));
    }
    let mut json = vec![0; json_len as usize];
    reader.read_exact(&mut json)?;
    let mut data = vec![0; data_len as usize];
    reader.read_exact(&mut data)?;
    let message = serde_json::from_slice(&json).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Some((message, data)))
}

// --- Browser side ----------------------------------------------------------------------------

static CLIENT: OnceLock<Mutex<(File, File)>> = OnceLock::new();

/// Adopts the two pipe handles the broker passed. Call once, in the sandboxed browser.
pub fn connect(replies: &str, requests: &str, broker: &str) -> io::Result<()> {
    let parse = |value: &str| value.parse::<usize>().map_err(|_| io::Error::from(io::ErrorKind::InvalidInput));
    let (replies, requests) = (parse(replies)?, parse(requests)?);
    let broker = broker.parse::<u32>().map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    BROKER_PROCESS.store(broker, std::sync::atomic::Ordering::Relaxed);
    use std::os::windows::io::FromRawHandle;
    // SAFETY: the broker made exactly these two values inheritable for this process and
    // passed them on its command line; nothing else in this process owns them.
    let files = unsafe { (File::from_raw_handle(replies as _), File::from_raw_handle(requests as _)) };
    CLIENT.set(Mutex::new(files)).map_err(|_| io::Error::from(io::ErrorKind::AlreadyExists))
}

static BROKER_PROCESS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Whether this browser has a broker to ask.
pub fn connected() -> bool {
    CLIENT.get().is_some()
}

/// Sends one request and waits for its reply. Blocks while the user answers a dialog.
pub fn call(request: &Request, data: &[u8]) -> io::Result<(Response, Vec<u8>)> {
    let client = CLIENT.get().ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "sem processo intermediário"))?;
    let mut pipes = client.lock().map_err(|_| io::Error::other("canal indisponível"))?;
    let (replies, requests) = &mut *pipes;
    // The broker shows the file and vault dialogs. Windows lets a background process bring a
    // window to the front only when the foreground one allows it, and that is this browser.
    // SAFETY: takes a process id by value and only changes who may set the foreground window.
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(BROKER_PROCESS.load(std::sync::atomic::Ordering::Relaxed)) };
    write_frame(requests, request, data)?;
    // The broker's dialog is owned by this browser's window, so Windows sends that window
    // messages (to disable and activate it) while the dialog opens and closes. Waiting for the
    // reply without handling them would leave both processes waiting on each other. Read the
    // reply on a helper thread and keep handling this thread's messages, as a modal dialog does.
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| read_frame::<Response>(replies));
        while !reader.is_finished() {
            pump_messages();
        }
        reader.join().map_err(|_| io::Error::other("canal indisponível"))?
    })?
    .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
}

/// Handles this thread's pending window messages, then waits briefly for more.
fn pump_messages() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, PostQuitMessage, QS_ALLINPUT,
        TranslateMessage, WM_QUIT,
    };
    // SAFETY: MSG is plain data; the calls only read and dispatch this thread's own queue.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            if message.message == WM_QUIT {
                // Leave the quit request for the browser's own loop.
                PostQuitMessage(message.wParam as i32);
                return;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 20, QS_ALLINPUT);
    }
}

/// Writes `bytes` to a new file in the profile's `Temp` folder, for Nimbo's own import code,
/// which reads only ordinary files. The caller removes it afterwards.
pub fn save_exchange(profile: &Path, extension: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let (path, mut file) = new_exchange_file(profile, extension)?;
    file.write_all(bytes)?;
    Ok(path)
}

/// A new, empty file in the profile's `Temp` folder.
pub fn new_exchange_file(profile: &Path, extension: &str) -> io::Result<(PathBuf, File)> {
    let folder = profile.join("Temp");
    std::fs::create_dir_all(&folder)?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    for attempt in 0..16u32 {
        let path = folder.join(format!("troca-{stamp:x}-{attempt}.{extension}"));
        match File::options().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// The browser's end of a download that the broker writes.
pub struct RemoteDownload {
    finished: bool,
}

impl RemoteDownload {
    /// Asks the broker to create the staging file for an accepted response.
    pub fn begin(expected: Option<u64>) -> io::Result<Self> {
        match call(&Request::DownloadBegin { expected }, &[])? {
            (Response::Saved, _) => Ok(Self { finished: false }),
            (Response::Failed(message), _) => Err(io::Error::other(message)),
            _ => Err(io::Error::other("resposta inesperada")),
        }
    }
}

impl nimbo::download_response::Destination for RemoteDownload {
    fn push(&mut self, chunk: &[u8]) -> io::Result<()> {
        for piece in chunk.chunks(1 << 20) {
            match call(&Request::DownloadChunk, piece)? {
                (Response::Saved, _) => {},
                (Response::Failed(message), _) => return Err(io::Error::other(message)),
                _ => return Err(io::Error::other("resposta inesperada")),
            }
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> io::Result<nimbo::downloads::SavedDownload> {
        self.finished = true;
        match call(&Request::DownloadFinish, &[])? {
            (Response::Downloaded { bytes, cleanup_warning }, _) => Ok(nimbo::downloads::SavedDownload {
                path: PathBuf::new(),
                bytes,
                cleanup_warning: cleanup_warning.then(|| "limpeza pendente".to_owned()),
            }),
            (Response::Failed(message), _) => Err(io::Error::other(message)),
            _ => Err(io::Error::other("resposta inesperada")),
        }
    }
}

impl Drop for RemoteDownload {
    fn drop(&mut self) {
        if !self.finished {
            let _ = call(&Request::DownloadCancel, &[]);
        }
    }
}

// --- Broker side -----------------------------------------------------------------------------

/// What the broker knows about the browser it serves.
pub struct Context {
    pub profile: Option<PathBuf>,
    pub child_process: u32,
    pub startup_import: Option<Vec<u8>>,
    pub download: Option<Download>,
}

/// The one download the broker writes for the browser, before and after the response starts.
pub enum Download {
    Chosen(nimbo::downloads::ApprovedDownload),
    Writing(nimbo::downloads::DownloadTransfer),
}

/// Answers requests until the browser closes its end. Runs on its own thread: the native
/// dialogs need a COM apartment, which `native_file_dialog` sets up on that thread.
pub fn serve(mut requests: File, mut replies: File, mut context: Context) {
    loop {
        let (request, data) = match read_frame::<Request>(&mut requests) {
            Ok(Some(frame)) => frame,
            // Closed, or a malformed frame: a broken browser gets no more answers.
            Ok(None) | Err(_) => return,
        };
        let (response, reply_data) = answer(request, data, &mut context);
        if write_frame(&mut replies, &response, &reply_data).is_err() {
            return;
        }
    }
}

fn answer(request: Request, data: Vec<u8>, context: &mut Context) -> (Response, Vec<u8>) {
    match request {
        Request::Import { exchange, owner } if exchange.imports() => {
            match native_file_dialog::choose(checked_owner(owner, context.child_process), exchange.choice()) {
                Ok(Some(path)) => match read_limited(&path) {
                    Ok(bytes) => (Response::Data, bytes),
                    Err(error) => (Response::Failed(error.to_string()), Vec::new()),
                },
                Ok(None) => (Response::Cancelled, Vec::new()),
                Err(error) => (Response::Failed(error.to_string()), Vec::new()),
            }
        },
        Request::Export { exchange, owner } if !exchange.imports() => {
            if context.profile.is_none() {
                return (Response::Failed("Exportação indisponível na janela privada.".into()), Vec::new());
            }
            match native_file_dialog::choose(checked_owner(owner, context.child_process), exchange.choice()) {
                Ok(Some(path)) => match write_new(&path, &data) {
                    Ok(()) => (Response::Saved, Vec::new()),
                    Err(error) => (Response::Failed(error.to_string()), Vec::new()),
                },
                Ok(None) => (Response::Cancelled, Vec::new()),
                Err(error) => (Response::Failed(error.to_string()), Vec::new()),
            }
        },
        Request::Import { .. } | Request::Export { .. } => (Response::Failed("pedido inválido".into()), Vec::new()),
        Request::StartupImport => match context.startup_import.take() {
            Some(bytes) => (Response::Data, bytes),
            None => (Response::Cancelled, Vec::new()),
        },
        Request::DownloadChoose { suggestion, owner } => {
            if context.download.is_some() {
                return (Response::Failed("Já há um download em andamento.".into()), Vec::new());
            }
            match native_file_dialog::choose_download(checked_owner(owner, context.child_process), &suggestion) {
                Ok(Some(path)) => match nimbo::downloads::DownloadOffer::new(&suggestion).confirm(&path, nimbo::download_response::MAX_BYTES) {
                    Ok(approved) => {
                        context.download = Some(Download::Chosen(approved));
                        (Response::Saved, Vec::new())
                    },
                    Err(_) => (Response::Failed("Destino inválido, já existente ou oferta expirada. Nenhum arquivo foi substituído.".into()), Vec::new()),
                },
                Ok(None) => (Response::Cancelled, Vec::new()),
                Err(error) => (Response::Failed(error.to_string()), Vec::new()),
            }
        },
        Request::DownloadBegin { expected } => match context.download.take() {
            Some(Download::Chosen(approved)) => match approved.start(expected) {
                Ok(transfer) => {
                    context.download = Some(Download::Writing(transfer));
                    (Response::Saved, Vec::new())
                },
                Err(error) => (Response::Failed(error.to_string()), Vec::new()),
            },
            other => {
                context.download = other;
                (Response::Failed("pedido inválido".into()), Vec::new())
            },
        },
        Request::DownloadChunk => match &mut context.download {
            Some(Download::Writing(transfer)) => match transfer.push(&data) {
                Ok(()) => (Response::Saved, Vec::new()),
                Err(error) => {
                    // Dropping the transfer removes the partial file.
                    context.download = None;
                    (Response::Failed(error.to_string()), Vec::new())
                },
            },
            _ => (Response::Failed("pedido inválido".into()), Vec::new()),
        },
        Request::DownloadFinish => match context.download.take() {
            Some(Download::Writing(transfer)) => match transfer.finish() {
                Ok(saved) => (Response::Downloaded { bytes: saved.bytes, cleanup_warning: saved.cleanup_warning.is_some() }, Vec::new()),
                Err(error) => (Response::Failed(error.to_string()), Vec::new()),
            },
            other => {
                context.download = other;
                (Response::Failed("pedido inválido".into()), Vec::new())
            },
        },
        Request::DownloadCancel => {
            context.download = None;
            (Response::Saved, Vec::new())
        },
        Request::Vault { operation, owner } => {
            let owner = checked_owner(owner, context.child_process);
            match crate::vault_dialog::manage_wire(owner, context.profile.as_deref(), operation) {
                Ok((keys, notice)) => (Response::Credentials { keys, notice }, Vec::new()),
                Err(_) => (Response::Failed("O cofre não pôde ser aberto ou alterado.".into()), Vec::new()),
            }
        },
    }
}

/// A dialog owner only if it is a window of the browser this broker started.
fn checked_owner(owner: isize, child_process: u32) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindow};
    let window = owner as windows_sys::Win32::Foundation::HWND;
    let mut process = 0u32;
    // SAFETY: both calls accept any value and only read window ownership.
    let belongs = unsafe { IsWindow(window) != 0 && GetWindowThreadProcessId(window, &mut process) != 0 };
    if belongs && process == child_process { owner } else { 0 }
}

fn read_limited(path: &Path) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Escolha um arquivo comum."));
    }
    let mut bytes = Vec::new();
    file.take(u64::from(MAX_DATA) + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_DATA as usize {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Arquivo grande demais."));
    }
    Ok(bytes)
}

/// Writes a new file; an existing one is never replaced.
fn write_new(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut file = File::options().write(true).create_new(true).open(path).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            io::Error::new(io::ErrorKind::AlreadyExists, "Já existe um arquivo com esse nome; nada foi substituído.")
        } else {
            error
        }
    })?;
    file.write_all(data)?;
    file.sync_all()
}

/// Reads the file named on the command line before the browser starts.
pub fn read_startup_import(path: &Path) -> io::Result<Vec<u8>> {
    read_limited(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_with_their_data() {
        let mut wire = Vec::new();
        write_frame(&mut wire, &Request::Export { exchange: Exchange::ExportHistory, owner: 7 }, b"abc").unwrap();
        write_frame(&mut wire, &Response::Cancelled, &[]).unwrap();
        let mut reader = wire.as_slice();
        let (request, data): (Request, Vec<u8>) = read_frame(&mut reader).unwrap().unwrap();
        assert_eq!(request, Request::Export { exchange: Exchange::ExportHistory, owner: 7 });
        assert_eq!(data, b"abc");
        let (response, data): (Response, Vec<u8>) = read_frame(&mut reader).unwrap().unwrap();
        assert_eq!(response, Response::Cancelled);
        assert!(data.is_empty());
        assert!(read_frame::<Response>(&mut reader).unwrap().is_none());
    }

    #[test]
    fn oversized_or_truncated_frames_are_refused() {
        let mut header = Vec::new();
        header.extend_from_slice(&(MAX_JSON + 1).to_le_bytes());
        header.extend_from_slice(&0u32.to_le_bytes());
        assert!(read_frame::<Response>(&mut header.as_slice()).is_err());
        let mut wire = Vec::new();
        write_frame(&mut wire, &Response::Saved, b"data").unwrap();
        wire.truncate(wire.len() - 1);
        assert!(read_frame::<Response>(&mut wire.as_slice()).is_err());
    }

    #[test]
    fn requests_of_the_wrong_direction_are_refused() {
        let mut context = Context { profile: None, child_process: 0, startup_import: None, download: None };
        let (response, _) = answer(Request::Import { exchange: Exchange::ExportHistory, owner: 0 }, Vec::new(), &mut context);
        assert_eq!(response, Response::Failed("pedido inválido".into()));
        let (response, _) = answer(Request::Export { exchange: Exchange::ImportBookmarks, owner: 0 }, Vec::new(), &mut context);
        assert_eq!(response, Response::Failed("pedido inválido".into()));
    }

    #[test]
    fn the_startup_import_is_given_once() {
        let mut context = Context { profile: None, child_process: 0, startup_import: Some(b"{}".to_vec()), download: None };
        assert_eq!(answer(Request::StartupImport, Vec::new(), &mut context), (Response::Data, b"{}".to_vec()));
        assert_eq!(answer(Request::StartupImport, Vec::new(), &mut context).0, Response::Cancelled);
    }

    fn chosen_download(dir: &Path, name: &str, limit: u64) -> Context {
        std::fs::create_dir_all(dir).unwrap();
        let approved = nimbo::downloads::DownloadOffer::new(name).confirm(&dir.join(name), limit).unwrap();
        Context { profile: None, child_process: 0, startup_import: None, download: Some(Download::Chosen(approved)) }
    }

    fn test_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("nimbo-broker-{name}-{}", std::process::id()))
    }

    #[test]
    fn a_brokered_download_is_written_chunk_by_chunk() {
        let dir = test_dir("download");
        let mut context = chosen_download(&dir, "arquivo.txt", 1024);
        assert_eq!(answer(Request::DownloadBegin { expected: Some(10) }, Vec::new(), &mut context).0, Response::Saved);
        assert_eq!(answer(Request::DownloadChunk, b"01234".to_vec(), &mut context).0, Response::Saved);
        assert_eq!(answer(Request::DownloadChunk, b"56789".to_vec(), &mut context).0, Response::Saved);
        assert_eq!(
            answer(Request::DownloadFinish, Vec::new(), &mut context).0,
            Response::Downloaded { bytes: 10, cleanup_warning: false },
        );
        assert_eq!(std::fs::read(dir.join("arquivo.txt")).unwrap(), b"0123456789");
        assert!(context.download.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_brokered_download_keeps_its_limits_and_order() {
        let dir = test_dir("limits");
        // Bytes before the response started, or a declared size over the limit, are refused.
        let mut context = chosen_download(&dir, "grande.bin", 4);
        assert!(matches!(answer(Request::DownloadChunk, b"x".to_vec(), &mut context).0, Response::Failed(_)));
        assert!(matches!(answer(Request::DownloadBegin { expected: Some(5) }, Vec::new(), &mut context).0, Response::Failed(_)));
        // A short body is not published, and cancelling leaves nothing behind.
        let mut context = chosen_download(&dir, "curto.bin", 4);
        answer(Request::DownloadBegin { expected: Some(4) }, Vec::new(), &mut context);
        answer(Request::DownloadChunk, b"ab".to_vec(), &mut context);
        assert!(matches!(answer(Request::DownloadFinish, Vec::new(), &mut context).0, Response::Failed(_)));
        assert!(!dir.join("curto.bin").exists());
        let mut context = chosen_download(&dir, "cancelado.bin", 4);
        answer(Request::DownloadBegin { expected: None }, Vec::new(), &mut context);
        answer(Request::DownloadChunk, b"ab".to_vec(), &mut context);
        assert_eq!(answer(Request::DownloadCancel, Vec::new(), &mut context).0, Response::Saved);
        assert!(!dir.join("cancelado.bin").exists());
        // A finish with no download is refused.
        assert!(matches!(answer(Request::DownloadFinish, Vec::new(), &mut context).0, Response::Failed(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn existing_files_are_never_replaced() {
        let dir = std::env::temp_dir().join(format!("nimbo-broker-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("x.json");
        write_new(&path, b"1").unwrap();
        assert!(write_new(&path, b"2").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"1");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
