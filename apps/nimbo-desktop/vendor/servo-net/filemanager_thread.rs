/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::io::BufRead;
use std::ops::Index;
use std::sync::Arc;
use std::sync::atomic::{self, AtomicBool, AtomicUsize, Ordering};

use bytes::Bytes;
use embedder_traits::{EmbedderControlResponse, GenericEmbedderProxy};
use headers::{ContentLength, ContentRange, ContentType, HeaderMap, HeaderMapExt, Range};
use mime::Mime;
use net_traits::blob_url_store::{BlobBuf, BlobTokenCommunicator, BlobURLStoreError};
use net_traits::filemanager_thread::{
    FileManagerResult, FileManagerThreadError, FileManagerThreadMsg, FileTokenCheck,
    GetTokenForFileReply, ReadFileProgress, RelativePos,
};
use net_traits::response::{Response, ResponseBody};
use parking_lot::{Mutex, RwLock};
use profile_traits::generic_callback::GenericCallback;
use rustc_hash::FxHashMap;
use servo_arc::Arc as ServoArc;
use servo_base::generic_channel::GenericSender;
use servo_url::ImmutableOrigin;
use tokio::sync::mpsc::UnboundedSender as TokioSender;
use tokio::task::yield_now;
use uuid::Uuid;

use crate::async_runtime::spawn_task;
use crate::embedder::NetToEmbedderMsg;
use crate::fetch::methods::{CancellationListener, Data, RangeRequestBounds};
use crate::protocols::get_range_request_bounds;

#[path = "nimbo_blob_capability.rs"]
mod nimbo_blob_capability;
use nimbo_blob_capability::CapabilitySet;

pub const FILE_CHUNK_SIZE: usize = 32768; // 32 KB

/// FileManagerStore's entry
struct FileStoreEntry {
    /// Origin of the entry's "creator"
    origin: ImmutableOrigin,
    /// Backend implementation
    file_impl: FileImpl,
    /// Number of FileID holders that the ID is used to
    /// index this entry in `FileManagerStore`.
    /// Reference holders include a FileStoreEntry or
    /// a script-side File-based Blob
    refs: AtomicUsize,
    /// UUIDs only become valid blob URIs when explicitly requested
    /// by the user with createObjectURL. Validity can be revoked as well.
    /// (The UUID is the one that maps to this entry in `FileManagerStore`)
    is_valid_url: AtomicBool,
    /// UUIDs of fetch instances that acquired an interest in this file,
    /// when the url was still valid.
    outstanding_tokens: CapabilitySet<Uuid>,
}

/// File backend implementation
#[derive(Clone)]
enum FileImpl {
    /// In-memory Blob buffer object
    Memory(BlobBuf),
    /// A reference to parent entry in `FileManagerStore`,
    /// representing a sliced version of the parent entry data
    Sliced(Uuid, RelativePos),
}

#[derive(Clone)]
pub struct FileManager {
    store: Arc<FileManagerStore>,
    blob_token_communicator: Arc<Mutex<BlobTokenCommunicator>>,
}

impl FileManager {
    pub fn new(
        _embedder_proxy: GenericEmbedderProxy<NetToEmbedderMsg>,
        blob_token_communicator: Arc<Mutex<BlobTokenCommunicator>>,
    ) -> FileManager {
        FileManager {
            store: Arc::new(FileManagerStore::new()),
            blob_token_communicator,
        }
    }

    fn read_file(
        &self,
        sender: GenericCallback<FileManagerResult<ReadFileProgress>>,
        id: Uuid,
        origin: ImmutableOrigin,
    ) {
        let store = self.store.clone();
        spawn_task(async move {
            if let Err(e) = store.try_read_file(&sender, id, origin).await {
                let _ = sender.send(Err(FileManagerThreadError::BlobURLStoreError(e)));
            }
        });
    }

    pub(crate) fn get_token_for_file(&self, file_id: &Uuid) -> FileTokenCheck {
        self.store.get_token_for_file(file_id)
    }

    pub(crate) fn refresh_token_for_file(&self, file_id: &Uuid, held: &Uuid) -> Option<Uuid> {
        self.store.refresh_token_for_file(file_id, held)
    }

    pub(crate) fn invalidate_token(&self, token: &FileTokenCheck, file_id: &Uuid) {
        self.store.invalidate_token(token, file_id);
    }

    /// Read a file for the Fetch implementation.
    /// It gets the required headers synchronously and reads the actual content
    /// in a separate thread.
    #[expect(clippy::too_many_arguments)]
    pub(crate) fn fetch_file(
        &self,
        done_sender: &mut TokioSender<Data>,
        cancellation_listener: Arc<CancellationListener>,
        id: Uuid,
        file_token: &FileTokenCheck,
        origin: ImmutableOrigin,
        response: &mut Response,
        range: Option<Range>,
    ) -> Result<(), BlobURLStoreError> {
        self.fetch_blob_buf(
            done_sender,
            cancellation_listener,
            &id,
            file_token,
            &origin,
            BlobBounds::Unresolved(range),
            response,
        )
    }

    pub fn promote_memory(
        &self,
        id: Uuid,
        blob_buf: BlobBuf,
        set_valid: bool,
        origin: ImmutableOrigin,
    ) {
        self.store.promote_memory(id, blob_buf, set_valid, origin);
    }

    /// Message handler
    pub fn handle(&self, msg: FileManagerThreadMsg) {
        match msg {
            FileManagerThreadMsg::SelectFiles(.., response_sender) => {
                // Nimbo laboratory: the upstream picker can return paths
                // and the store reopens those paths later, rather than
                // retaining a user-selected handle. Do not even invoke the
                // picker (including its automated current_paths bypass).
                // In-memory Blob/File objects remain available.
                let _ = response_sender.send(EmbedderControlResponse::FilePicker(None));
            },
            FileManagerThreadMsg::ReadFile(sender, id, origin) => {
                self.read_file(sender, id, origin);
            },
            FileManagerThreadMsg::PromoteMemory(id, blob_buf, set_valid, origin) => {
                self.promote_memory(id, blob_buf, set_valid, origin);
            },
            FileManagerThreadMsg::AddSlicedURLEntry(id, rel_pos, sender, origin) => {
                self.store.add_sliced_url_entry(id, rel_pos, sender, origin);
            },
            FileManagerThreadMsg::DecRef(id, origin, sender) => {
                let _ = sender.send(self.store.dec_ref(&id, &origin));
            },
            FileManagerThreadMsg::RevokeBlobURL(id, origin, sender) => {
                let _ = sender.send(self.store.set_blob_url_validity(false, &id, &origin));
            },
            FileManagerThreadMsg::ActivateBlobURL(id, sender, origin) => {
                let _ = sender.send(self.store.set_blob_url_validity(true, &id, &origin));
            },
            FileManagerThreadMsg::GetTokenForFile(id, sender) => {
                let token = match self.get_token_for_file(&id) {
                    FileTokenCheck::Required(token) => Some(token),
                    _ => None,
                };

                let communicator = self.blob_token_communicator.lock();
                if sender.send(GetTokenForFileReply {
                    token,
                    revoke_sender: communicator.revoke_sender.clone(),
                    refresh_sender: communicator.refresh_token_sender.clone(),
                }).is_err() && let Some(token) = token {
                    self.invalidate_token(&FileTokenCheck::Required(token), &id);
                }
            },
            FileManagerThreadMsg::RevokeTokenForFile(token, id) => {
                self.invalidate_token(&FileTokenCheck::Required(token), &id);
            },
        }
    }

    pub fn fetch_file_in_chunks(
        &self,
        done_sender: &mut TokioSender<Data>,
        mut reader: impl BufRead + Send + 'static,
        res_body: ServoArc<Mutex<ResponseBody>>,
        cancellation_listener: Arc<CancellationListener>,
        range: RelativePos,
    ) {
        let done_sender = done_sender.clone();
        spawn_task(async move {
            loop {
                if cancellation_listener.cancelled() {
                    *res_body.lock() = ResponseBody::Done(vec![]);
                    let _ = done_sender.send(Data::Cancelled);
                    return;
                }
                let length = {
                    let buffer = reader.fill_buf().unwrap();
                    let mut buffer_len = buffer.len();
                    if let ResponseBody::Receiving(ref mut body) = *res_body.lock() {
                        let offset = usize::min(
                            {
                                if let Some(end) = range.end {
                                    // HTTP Range requests are specified with closed ranges,
                                    // while Rust uses half-open ranges. We add +1 here so
                                    // we don't skip the last requested byte.
                                    let remaining_bytes =
                                        end as usize - range.start as usize - body.len() + 1;
                                    if remaining_bytes <= FILE_CHUNK_SIZE {
                                        // This is the last chunk so we set buffer
                                        // len to 0 to break the reading loop.
                                        buffer_len = 0;
                                        remaining_bytes
                                    } else {
                                        FILE_CHUNK_SIZE
                                    }
                                } else {
                                    FILE_CHUNK_SIZE
                                }
                            },
                            buffer.len(),
                        );
                        let chunk = &buffer[0..offset];
                        body.extend_from_slice(chunk);
                        let _ = done_sender.send(Data::Payload(Bytes::copy_from_slice(chunk)));
                    }
                    buffer_len
                };
                if length == 0 {
                    let mut body = res_body.lock();
                    let completed_body = match *body {
                        ResponseBody::Receiving(ref mut body) => std::mem::take(body),
                        _ => vec![],
                    };
                    *body = ResponseBody::Done(completed_body);
                    let _ = done_sender.send(Data::Done);
                    break;
                }
                reader.consume(length);
                yield_now().await
            }
        });
    }

    #[expect(clippy::too_many_arguments)]
    fn fetch_blob_buf(
        &self,
        done_sender: &mut TokioSender<Data>,
        cancellation_listener: Arc<CancellationListener>,
        id: &Uuid,
        file_token: &FileTokenCheck,
        origin_in: &ImmutableOrigin,
        bounds: BlobBounds,
        response: &mut Response,
    ) -> Result<(), BlobURLStoreError> {
        if cancellation_listener.cancelled() {
            let _ = done_sender.send(Data::Cancelled);
            return Ok(());
        }
        let file_impl = self.store.get_impl(id, file_token, origin_in)?;
        /*
           Only Fetch Blob Range Request would have unresolved range, and only in that case we care about range header.
        */
        let mut is_range_requested = false;
        match file_impl {
            FileImpl::Memory(buf) => {
                let bounds = match bounds {
                    BlobBounds::Unresolved(range) => {
                        if range.is_some() {
                            is_range_requested = true;
                        }
                        get_range_request_bounds(range, buf.size)
                    },
                    BlobBounds::Resolved(bounds) => bounds,
                };
                let range = bounds
                    .get_final(Some(buf.size))
                    .map_err(|_| BlobURLStoreError::InvalidRange)?;

                let range = range.to_abs_blob_range(buf.size as usize);
                let len = range.len() as u64;
                let content_range = if is_range_requested {
                    ContentRange::bytes(range.start as u64..range.end as u64, buf.size).ok()
                } else {
                    None
                };

                set_blob_response_headers(
                    &mut response.headers,
                    len,
                    buf.type_string.parse().unwrap_or(mime::TEXT_PLAIN),
                    content_range,
                );

                let mut bytes = vec![];
                bytes.extend_from_slice(buf.bytes.index(range));

                let _ = done_sender.send(Data::Payload(Bytes::copy_from_slice(&bytes)));
                let _ = done_sender.send(Data::Done);

                Ok(())
            },
            FileImpl::Sliced(parent_id, inner_rel_pos) => {
                // Next time we don't need to check validity since
                // we have already done that for requesting URL if necessary.
                let bounds = RangeRequestBounds::Final(
                    RelativePos::full_range().slice_inner(&inner_rel_pos),
                );
                self.fetch_blob_buf(
                    done_sender,
                    cancellation_listener,
                    &parent_id,
                    file_token,
                    origin_in,
                    BlobBounds::Resolved(bounds),
                    response,
                )
            },
        }
    }
}

enum BlobBounds {
    Unresolved(Option<Range>),
    Resolved(RangeRequestBounds),
}

/// File manager's data store. It maintains a thread-safe mapping
/// from FileID to FileStoreEntry which might have different backend implementation.
/// Access to the content is encapsulated as methods of this struct.
struct FileManagerStore {
    entries: RwLock<FxHashMap<Uuid, FileStoreEntry>>,
}

impl FileManagerStore {
    fn new() -> Self {
        FileManagerStore {
            entries: RwLock::new(FxHashMap::default()),
        }
    }

    /// Copy out the file backend implementation content
    fn get_impl(
        &self,
        id: &Uuid,
        file_token: &FileTokenCheck,
        origin_in: &ImmutableOrigin,
    ) -> Result<FileImpl, BlobURLStoreError> {
        match self.entries.read().get(id) {
            Some(entry) => {
                if *origin_in != entry.origin {
                    Err(BlobURLStoreError::InvalidOrigin)
                } else {
                    match file_token {
                        FileTokenCheck::NotRequired => Ok(entry.file_impl.clone()),
                        FileTokenCheck::Required(token) => {
                            if entry.outstanding_tokens.contains(token) {
                                return Ok(entry.file_impl.clone());
                            }
                            Err(BlobURLStoreError::InvalidFileID)
                        },
                        FileTokenCheck::ShouldFail => Err(BlobURLStoreError::InvalidFileID),
                    }
                }
            },
            None => Err(BlobURLStoreError::InvalidFileID),
        }
    }

    fn backing_id(
        entries: &FxHashMap<Uuid, FileStoreEntry>,
        requested_id: &Uuid,
    ) -> Option<Uuid> {
        match &entries.get(requested_id)?.file_impl {
            FileImpl::Sliced(parent, _) => Some(*parent),
            FileImpl::Memory(_) => Some(*requested_id),
        }
    }

    fn invalidate_token(&self, token: &FileTokenCheck, file_id: &Uuid) {
        if let FileTokenCheck::Required(token) = token {
            let mut entries = self.entries.write();
            let Some(backing_id) = Self::backing_id(&entries, file_id) else { return; };
            if let Some(entry) = entries.get_mut(&backing_id) {
                if !entry.outstanding_tokens.revoke(*file_id, *token) {
                    return;
                }

                // Check if there are references left.
                let zero_refs = entry.refs.load(Ordering::Acquire) == 0;
                let no_outstanding_tokens = entry.outstanding_tokens.is_empty();
                let valid = entry.is_valid_url.load(Ordering::Acquire);
                if zero_refs && no_outstanding_tokens && !valid {
                    entries.remove(&backing_id);
                }
            }
        }
    }

    pub(crate) fn get_token_for_file(&self, file_id: &Uuid) -> FileTokenCheck {
        let mut entries = self.entries.write();
        let Some(backing_id) = Self::backing_id(&entries, file_id) else {
            return FileTokenCheck::ShouldFail;
        };
        // Check the originally requested entry, not merely a still-valid
        // backing parent. A directly revoked slice cannot mint a new claim.
        if !entries.get(file_id).is_some_and(|entry| entry.is_valid_url.load(Ordering::Acquire)) {
            return FileTokenCheck::ShouldFail;
        }
        if let Some(entry) = entries.get_mut(&backing_id) {
            let token = Uuid::new_v4();
            if entry.outstanding_tokens.issue(*file_id, token) {
                return FileTokenCheck::Required(token);
            }
        }
        FileTokenCheck::ShouldFail
    }

    fn refresh_token_for_file(&self, file_id: &Uuid, held: &Uuid) -> Option<Uuid> {
        let mut entries = self.entries.write();
        let backing_id = Self::backing_id(&entries, file_id)?;
        let entry = entries.get_mut(&backing_id)?;
        let replacement = Uuid::new_v4();
        // Only a live token for this exact URL may preserve a revoked entry.
        // Checking/issuing under the same lock avoids racing token revocation.
        entry.outstanding_tokens.refresh(*file_id, *held, replacement)
            .then_some(replacement)
    }

    fn insert(&self, id: Uuid, entry: FileStoreEntry) {
        self.entries.write().insert(id, entry);
    }

    fn remove(&self, id: &Uuid) {
        self.entries.write().remove(id);
    }

    fn inc_ref(&self, id: &Uuid, origin_in: &ImmutableOrigin) -> Result<(), BlobURLStoreError> {
        match self.entries.read().get(id) {
            Some(entry) => {
                if entry.origin == *origin_in {
                    entry.refs.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                } else {
                    Err(BlobURLStoreError::InvalidOrigin)
                }
            },
            None => Err(BlobURLStoreError::InvalidFileID),
        }
    }

    fn add_sliced_url_entry(
        &self,
        parent_id: Uuid,
        rel_pos: RelativePos,
        sender: GenericSender<Result<Uuid, BlobURLStoreError>>,
        origin_in: ImmutableOrigin,
    ) {
        match self.inc_ref(&parent_id, &origin_in) {
            Ok(_) => {
                let new_id = Uuid::new_v4();
                self.insert(
                    new_id,
                    FileStoreEntry {
                        origin: origin_in,
                        file_impl: FileImpl::Sliced(parent_id, rel_pos),
                        refs: AtomicUsize::new(1),
                        // Valid here since AddSlicedURLEntry implies URL creation
                        // from a BlobImpl::Sliced
                        is_valid_url: AtomicBool::new(true),
                        outstanding_tokens: Default::default(),
                    },
                );

                // We assume that the returned id will be held by BlobImpl::File
                let _ = sender.send(Ok(new_id));
            },
            Err(e) => {
                let _ = sender.send(Err(e));
            },
        }
    }

    async fn get_blob_buf(
        &self,
        sender: &GenericCallback<FileManagerResult<ReadFileProgress>>,
        id: &Uuid,
        file_token: &FileTokenCheck,
        origin_in: &ImmutableOrigin,
        rel_pos: RelativePos,
    ) -> Result<(), BlobURLStoreError> {
        let file_impl = self.get_impl(id, file_token, origin_in)?;
        match file_impl {
            FileImpl::Memory(buf) => {
                let range = rel_pos.to_abs_range(buf.size as usize);
                let buf = BlobBuf {
                    filename: None,
                    type_string: buf.type_string,
                    size: range.len() as u64,
                    bytes: buf.bytes.index(range).to_vec(),
                };

                let _ = sender.send(Ok(ReadFileProgress::Meta(buf)));
                let _ = sender.send(Ok(ReadFileProgress::EOF));

                Ok(())
            },
            FileImpl::Sliced(parent_id, inner_rel_pos) => {
                // Next time we don't need to check validity since
                // we have already done that for requesting URL if necessary
                Box::pin(self.get_blob_buf(
                    sender,
                    &parent_id,
                    file_token,
                    origin_in,
                    rel_pos.slice_inner(&inner_rel_pos),
                ))
                .await
            },
        }
    }

    // Convenient wrapper over get_blob_buf
    async fn try_read_file(
        &self,
        sender: &GenericCallback<FileManagerResult<ReadFileProgress>>,
        id: Uuid,
        origin_in: ImmutableOrigin,
    ) -> Result<(), BlobURLStoreError> {
        self.get_blob_buf(
            sender,
            &id,
            &FileTokenCheck::NotRequired,
            &origin_in,
            RelativePos::full_range(),
        )
        .await
    }

    fn dec_ref(&self, id: &Uuid, origin_in: &ImmutableOrigin) -> Result<(), BlobURLStoreError> {
        let (do_remove, opt_parent_id) = match self.entries.read().get(id) {
            Some(entry) => {
                if entry.origin == *origin_in {
                    let old_refs = entry.refs.fetch_sub(1, Ordering::Release);

                    if old_refs > 1 {
                        // not the last reference, no need to touch parent
                        (false, None)
                    } else {
                        // last reference, and if it has a reference to parent id
                        // dec_ref on parent later if necessary
                        let is_valid = entry.is_valid_url.load(Ordering::Acquire);

                        // Check if no fetch has acquired a token for this file.
                        let no_outstanding_tokens = entry.outstanding_tokens.is_empty();

                        // Can we remove this file?
                        let do_remove = !is_valid && no_outstanding_tokens;

                        if let FileImpl::Sliced(ref parent_id, _) = entry.file_impl {
                            (do_remove, Some(*parent_id))
                        } else {
                            (do_remove, None)
                        }
                    }
                } else {
                    return Err(BlobURLStoreError::InvalidOrigin);
                }
            },
            None => return Err(BlobURLStoreError::InvalidFileID),
        };

        // Trigger removing if its last reference is gone and it is
        // not a part of a valid Blob URL
        if do_remove {
            atomic::fence(Ordering::Acquire);
            self.remove(id);

            if let Some(parent_id) = opt_parent_id {
                return self.dec_ref(&parent_id, origin_in);
            }
        }

        Ok(())
    }

    fn promote_memory(
        &self,
        id: Uuid,
        blob_buf: BlobBuf,
        set_valid: bool,
        origin: ImmutableOrigin,
    ) {
        self.insert(
            id,
            FileStoreEntry {
                origin,
                file_impl: FileImpl::Memory(blob_buf),
                refs: AtomicUsize::new(1),
                is_valid_url: AtomicBool::new(set_valid),
                outstanding_tokens: Default::default(),
            },
        );
    }

    fn set_blob_url_validity(
        &self,
        validity: bool,
        id: &Uuid,
        origin_in: &ImmutableOrigin,
    ) -> Result<(), BlobURLStoreError> {
        let (do_remove, opt_parent_id, res) = match self.entries.read().get(id) {
            Some(entry) => {
                if entry.origin == *origin_in {
                    entry.is_valid_url.store(validity, Ordering::Release);

                    if !validity {
                        // Check if it is the last possible reference
                        // since refs only accounts for blob id holders
                        // and store entry id holders
                        let zero_refs = entry.refs.load(Ordering::Acquire) == 0;

                        // Check if no fetch has acquired a token for this file.
                        let no_outstanding_tokens = entry.outstanding_tokens.is_empty();

                        // Can we remove this file?
                        let do_remove = zero_refs && no_outstanding_tokens;

                        if let FileImpl::Sliced(ref parent_id, _) = entry.file_impl {
                            (do_remove, Some(*parent_id), Ok(()))
                        } else {
                            (do_remove, None, Ok(()))
                        }
                    } else {
                        (false, None, Ok(()))
                    }
                } else {
                    (false, None, Err(BlobURLStoreError::InvalidOrigin))
                }
            },
            None => (false, None, Err(BlobURLStoreError::InvalidFileID)),
        };

        if do_remove {
            atomic::fence(Ordering::Acquire);
            self.remove(id);

            if let Some(parent_id) = opt_parent_id {
                return self.dec_ref(&parent_id, origin_in);
            }
        }
        res
    }
}

fn set_blob_response_headers(
    headers: &mut HeaderMap,
    content_length: u64,
    mime: Mime,
    content_range: Option<ContentRange>,
) {
    headers.typed_insert(ContentLength(content_length));
    if let Some(content_range) = content_range {
        headers.typed_insert(content_range);
    }
    headers.typed_insert(ContentType::from(mime));
}
