/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

//! Narrow Nimbo laboratory download broker. The subscription lives only in
//! the trusted networking process. No page/IPC entry point accepts a path.
use std::io;
use std::sync::{Arc, Mutex, mpsc};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bytes::Bytes;
use futures::{Stream, StreamExt};
use http::{HeaderMap, Method, StatusCode, header};
use net_traits::request::{Destination, Request, RequestMode};
use servo_base::id::WebViewId;
use tokio::sync::oneshot;

use crate::fetch::methods::CancellationListener;

pub const MAX_BYTES: u64 = 128 * 1024 * 1024;
const CONSENT_TIMEOUT: Duration = Duration::from_secs(25);
const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(120);

pub type Factory = Box<dyn FnOnce() -> io::Result<Box<dyn ResponseSink>> + Send>;
type Wake = Arc<dyn Fn() + Send + Sync>;

struct Subscriber { sender: mpsc::SyncSender<Offer>, wake: Wake }
static SUBSCRIBER: Mutex<Option<Subscriber>> = Mutex::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Exactly one host inbox. Dropping an inbox drops/rejects queued offers.
/// There is no callback from content or route to start a second request.
pub struct Inbox(mpsc::Receiver<Offer>);

pub fn subscribe() -> io::Result<Inbox> {
    subscribe_with_waker(|| {})
}

pub fn subscribe_with_waker(wake: impl Fn() + Send + Sync + 'static) -> io::Result<Inbox> {
    let mut slot = SUBSCRIBER.lock().map_err(|_| io::Error::other("download inbox poisoned"))?;
    if slot.is_some() {
        return Err(io::Error::other("download inbox already registered"));
    }
    let (tx, rx) = mpsc::sync_channel(1);
    *slot = Some(Subscriber { sender: tx, wake: Arc::new(wake) });
    Ok(Inbox(rx))
}

impl Inbox {
    pub fn poll(&self) -> Option<Offer> {
        self.0.try_recv().ok()
    }

    pub fn is_busy(&self) -> bool {
        ACTIVE.load(Ordering::Acquire)
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        if let Ok(mut slot) = SUBSCRIBER.lock() {
            *slot = None;
        }
    }
}

/// Disk implementation supplied by trusted chrome, not by the page.
/// On error or cancellation Drop must clean up any incomplete staging file.
pub trait ResponseSink: Send {
    fn push(&mut self, chunk: &[u8]) -> io::Result<()>;
    fn finish(self: Box<Self>) -> io::Result<()>;
}

pub struct Offer {
    pub source_url: String,
    pub source_webview: WebViewId,
    pub filename_hint: String,
    pub expected: Option<u64>,
    approval: oneshot::Sender<Approval>,
}

struct Approval {
    max_bytes: u64,
    factory: Factory,
    completion: mpsc::Sender<io::Result<()>>,
    cancelled: Arc<AtomicBool>,
}

impl Offer {
    pub fn expired(&self) -> bool { self.approval.is_closed() }

    /// The caller must have presented the source and exact absolute
    /// destination and obtained user consent before calling this.
    /// The sink factory executes only after consent is received by the
    /// original response, never after a timeout.
    pub fn approve(self, max_bytes: u64, factory: Factory) -> io::Result<Completion> {
        if max_bytes == 0 || max_bytes > MAX_BYTES ||
            self.expected.is_some_and(|length| length > max_bytes)
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid download limit"));
        }
        let (completion, result) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.approval.send(Approval { max_bytes, factory, completion, cancelled: cancelled.clone() })
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "download offer expired"))?;
        Ok(Completion { result, cancelled })
    }

    /// No file can be created by a rejected offer.
    pub fn reject(self) {}
}

/// One completion handle, with independent chrome cancellation. Dropping
/// the handle (for example when a tab closes) cancels an uncommitted transfer.
pub struct Completion {
    result: mpsc::Receiver<io::Result<()>>,
    cancelled: Arc<AtomicBool>,
}

impl Completion {
    pub fn poll(&self) -> Option<io::Result<()>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(io::Error::other("download broker closed"))),
        }
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}
impl Drop for Completion {
    fn drop(&mut self) { self.cancel(); }
}

struct Active(Option<Wake>);
impl Active {
    fn acquire() -> Option<Self> {
        ACTIVE.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok().map(|_| Self(None))
    }
}
impl Drop for Active {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
        if let Some(wake) = &self.0 { wake(); }
    }
}

pub(crate) fn is_download_navigation(request: &Request, headers: &HeaderMap) -> bool {
    request.mode == RequestMode::Navigate && request.destination == Destination::Document &&
        headers.get_all(header::CONTENT_DISPOSITION).iter().any(|value| {
            value.as_bytes().split(|&c| c == b';').next().is_some_and(|token| {
                token.trim_ascii().eq_ignore_ascii_case(b"attachment")
            })
        })
}

// Conservative subset of RFC 6266; unsafe/ambiguous names fall back to
// "download". The path validator in chrome is still mandatory.
fn filename_hint(headers: &HeaderMap) -> String {
    let mut headers = headers.get_all(header::CONTENT_DISPOSITION).iter();
    let Some(value) = headers.next().and_then(|v| v.to_str().ok()) else {
        return "download".into();
    };
    if headers.next().is_some() {
        return "download".into();
    }
    let mut filename = None;
    for param in value.split(';').skip(1) {
        let Some((key, raw)) = param.trim().split_once('=') else { continue };
        if key.trim().eq_ignore_ascii_case("filename") {
            if filename.is_some() {
                return "download".into();
            }
            let raw = raw.trim();
            let candidate = raw.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(raw);
            if candidate.is_empty() || candidate.len() > 255 ||
                !candidate.bytes().all(|b| b.is_ascii_graphic() || b == b' ') ||
                candidate.contains(['"', '\\', '/', ':'])
            {
                return "download".into();
            }
            filename = Some(candidate.to_owned());
        }
        // filename* is deliberately unsupported; no percent-decoding of paths.
    }
    filename.unwrap_or_else(|| "download".into())
}

fn expected_length(headers: &HeaderMap) -> Option<Option<u64>> {
    let mut lengths = headers.get_all(header::CONTENT_LENGTH).iter();
    let length = match lengths.next() {
        Some(value) => {
            let text = value.to_str().ok()?;
            if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some(text.parse::<u64>().ok()?)
        }
        None => None,
    };
    if lengths.next().is_some() || length.is_some_and(|bytes| bytes > MAX_BYTES) {
        return None;
    }
    // Only explicit length or HTTP chunking: close-delimited streams cannot
    // distinguish complete responses from a dropped connection.
    let mut encodings = headers.get_all(header::TRANSFER_ENCODING).iter();
    match (length, encodings.next()) {
        (Some(_), None) => Some(length),
        (None, Some(enc)) if enc.as_bytes().eq_ignore_ascii_case(b"chunked") &&
            encodings.next().is_none() => Some(None),
        _ => None,
    }
}

/// Consume the original network response rather than replaying the request.
/// Never accumulate a whole response or hand attachment bytes to the document.
/// Unapproved, unsupported, errored and cancelled responses are discarded.
pub(crate) async fn receive(
    request: &Request,
    status: StatusCode,
    headers: &HeaderMap,
    body: impl Stream<Item = io::Result<Bytes>> + Unpin,
    cancellation: &CancellationListener,
) {
    let url = request.current_url();
    let Some(source_webview) = request.target_webview_id else { return };
    let host = url.host_str().unwrap_or_default();
    // No expansion of the laboratory egress policy. Gate already checked the
    // request before connecting. Scope this hook independently to loopback.
    let is_loopback = host.eq_ignore_ascii_case("localhost") ||
        host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|addr| addr.is_loopback());
    if url.as_str().len() > 2048 || !is_loopback || !matches!(url.scheme(), "http" | "https") ||
        request.method != Method::GET || status != StatusCode::OK ||
        request.body.is_some() ||
        headers.contains_key(header::CONTENT_RANGE) ||
        headers.contains_key(header::CONTENT_ENCODING) ||
        cancellation.cancelled()
    {
        return;
    }
    let Some(expected) = expected_length(headers) else { return };
    let Some(mut active) = Active::acquire() else { return };
    let (tx, rx) = oneshot::channel();
    let offer = Offer {
        source_url: url.to_string(),
        source_webview,
        filename_hint: filename_hint(headers),
        expected,
        approval: tx,
    };
    let wake = SUBSCRIBER.lock().ok().and_then(|slot| {
        slot.as_ref().and_then(|subscriber| {
            subscriber.sender.try_send(offer).ok().map(|_| subscriber.wake.clone())
        })
    });
    let Some(wake) = wake else { return };
    active.0 = Some(wake.clone());
    // Notify chrome without keeping the subscriber mutex locked.
    wake();

    let consent = tokio::select! {
        approval = tokio::time::timeout(CONSENT_TIMEOUT, rx) => approval.ok().and_then(Result::ok),
        _ = wait_cancelled(cancellation, None) => None,
    };
    let Some(Approval { max_bytes, factory, completion, cancelled }) = consent else { return };
    let result = save(body, expected, max_bytes, factory, cancellation, &cancelled).await;
    let _ = completion.send(result);
}

fn is_cancelled(cancellation: &CancellationListener, local: Option<&AtomicBool>) -> bool {
    cancellation.cancelled() || local.is_some_and(|flag| flag.load(Ordering::Acquire))
}

async fn wait_cancelled(cancellation: &CancellationListener, local: Option<&AtomicBool>) {
    while !is_cancelled(cancellation, local) {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "download cancelled")
}

async fn save(
    mut body: impl Stream<Item = io::Result<Bytes>> + Unpin,
    expected: Option<u64>,
    max_bytes: u64,
    factory: Factory,
    cancellation: &CancellationListener,
    local: &AtomicBool,
) -> io::Result<()> {
    if is_cancelled(cancellation, Some(local)) {
        return Err(cancelled());
    }
    let mut sink = tokio::task::spawn_blocking(factory).await.map_err(io::Error::other)??;
    let deadline = tokio::time::Instant::now() + TRANSFER_TIMEOUT;
    let mut received = 0u64;
    loop {
        if is_cancelled(cancellation, Some(local)) {
            return Err(cancelled());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "download transfer timeout"));
        }
        let until = deadline.min(tokio::time::Instant::now() + IDLE_TIMEOUT);
        let chunk = tokio::select! {
            result = tokio::time::timeout_at(until, body.next()) =>
                result.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "download body timeout"))?,
            _ = wait_cancelled(cancellation, Some(local)) => return Err(cancelled()),
        };
        let Some(chunk) = chunk else { break };
        let chunk = chunk?;
        received = received.checked_add(chunk.len() as u64)
            .filter(|length| *length <= max_bytes && expected.is_none_or(|expected| *length <= expected))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "download exceeded length or limit"))?;
        // Backpressure: one decoded chunk at a time; don't block Servo's
        // networking workers on disk I/O or queue the whole download.
        sink = tokio::task::spawn_blocking(move || {
            sink.push(&chunk)?;
            Ok::<_, io::Error>(sink)
        }).await.map_err(io::Error::other)??;
    }
    if is_cancelled(cancellation, Some(local)) {
        return Err(cancelled());
    }
    if expected.is_some_and(|length| received != length) {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "download length mismatch"));
    }
    // Commit point after successful transport EOF. An already-started disk
    // publication cannot be rolled back by a late navigation cancellation.
    tokio::task::spawn_blocking(move || sink.finish()).await.map_err(io::Error::other)?
}
