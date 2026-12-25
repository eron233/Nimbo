/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::future::{Future, ready};
use std::pin::Pin;

use net_traits::request::Request;
use net_traits::response::Response;
use net_traits::NetworkError;

use crate::fetch::methods::{DoneChannel, FetchContext};
use crate::protocols::ProtocolHandler;

/// Nimbo laboratory: no renderer-originated path is authorized for the
/// trusted ResourceManager to open. This blocks even direct protocol loads
/// that bypass the embedder's navigation policy. Re-enable only through a
/// trusted file broker issuing scoped read handles, never by URL alone.
#[derive(Default)]
pub struct FileProtocolHander {}

impl ProtocolHandler for FileProtocolHander {
    fn load<'a>(
        &'a self,
        _request: &'a mut Request,
        _done_chan: &mut DoneChannel,
        _context: &FetchContext,
    ) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>> {
        Box::pin(ready(Response::network_error(NetworkError::LoadCancelled)))
    }
}
