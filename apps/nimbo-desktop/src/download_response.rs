//! Trusted chrome adapter for the original Servo HTTP response. No URL is
//! fetched by this module; it only accepts offers from the in-process network
//! broker. This laboratory path is not a renderer IPC handler.
use crate::downloads::{DownloadOffer, DownloadTransfer, SavedDownload};
use net::nimbo_download_response as response;
use std::{io, path::Path, sync::mpsc};

pub use response::MAX_BYTES;

pub struct DownloadInbox(response::Inbox);

impl DownloadInbox {
    pub fn subscribe() -> io::Result<Self> {
        response::subscribe().map(Self)
    }

    pub fn subscribe_with_waker(wake: impl Fn() + Send + Sync + 'static) -> io::Result<Self> {
        response::subscribe_with_waker(wake).map(Self)
    }

    pub fn is_busy(&self) -> bool {
        self.0.is_busy()
    }

    pub fn poll(&self) -> Option<PendingDownload> {
        self.0.poll().map(|offer| {
            let name = DownloadOffer::new(&offer.filename_hint);
            PendingDownload { offer, name }
        })
    }
}

/// Caller must visibly present the actual source and exact destination,
/// and only invoke approve after explicit user confirmation. A page never
/// chooses the destination. Dropping the pending offer is rejection.
pub struct PendingDownload {
    offer: response::Offer,
    name: DownloadOffer,
}

impl PendingDownload {
    pub fn expired(&self) -> bool { self.offer.expired() }

    pub fn source_webview(&self) -> servo::WebViewId {
        self.offer.source_webview
    }

    pub fn source_url(&self) -> &str {
        &self.offer.source_url
    }

    pub fn suggestion(&self) -> &str {
        self.name.suggestion()
    }

    pub fn expected(&self) -> Option<u64> {
        self.offer.expected
    }

    pub fn approve(self, destination: &Path, limit: u64) -> io::Result<DownloadCompletion> {
        let Self { offer, name } = self;
        if limit > MAX_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "limit exceeds laboratory maximum"));
        }
        // Validate the browser-selected exact local destination before sending
        // the one-use approval. Only the accepted response creates a file.
        let expected = offer.expected;
        let approved = name.confirm(destination, limit)?;
        let (saved, result) = mpsc::channel();
        let done = offer.approve(limit, Box::new(move || {
            let transfer = approved.start(expected)?;
            Ok(Box::new(Sink { transfer, saved }))
        }))?;
        Ok(DownloadCompletion { done, result })
    }

    pub fn reject(self) {
        self.offer.reject();
    }
}

struct Sink {
    transfer: DownloadTransfer,
    saved: mpsc::Sender<SavedDownload>,
}

impl response::ResponseSink for Sink {
    fn push(&mut self, chunk: &[u8]) -> io::Result<()> {
        self.transfer.push(chunk)
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        let Sink { transfer, saved } = *self;
        let result = transfer.finish()?;
        let _ = saved.send(result);
        Ok(())
    }
}

pub struct DownloadCompletion {
    done: response::Completion,
    result: mpsc::Receiver<SavedDownload>,
}

impl DownloadCompletion {
    pub fn cancel(&self) { self.done.cancel(); }

    /// Poll once from the UI thread. None means the transfer is still active.
    /// A ready result must be consumed once and the handle then discarded.
    pub fn poll(&self) -> Option<io::Result<SavedDownload>> {
        self.done.poll().map(|result| {
            result?;
            self.result.try_recv().map_err(io::Error::other)
        })
    }
}
