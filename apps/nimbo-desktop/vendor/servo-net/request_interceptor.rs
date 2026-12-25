/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use content_security_policy::Destination;
use embedder_traits::{GenericEmbedderProxy, WebResourceRequest, WebResourceResponseMsg};
use net_traits::http_status::HttpStatus;
use net_traits::request::Request;
use net_traits::response::{Response, ResponseBody};
use net_traits::{NetworkError, ResourceFetchTimingContainer};

use crate::embedder::NetToEmbedderMsg;

#[path = "nimbo_interception.rs"]
mod decisions;
use decisions::{Interception, Outcome, Reply};

#[derive(Clone)]
pub struct RequestInterceptor {
    embedder_proxy: GenericEmbedderProxy<NetToEmbedderMsg>,
}

impl RequestInterceptor {
    pub fn new(embedder_proxy: GenericEmbedderProxy<NetToEmbedderMsg>) -> RequestInterceptor {
        RequestInterceptor { embedder_proxy }
    }

    pub(crate) async fn intercept_request(
        &self,
        request: &mut Request,
        response: &mut Option<Response>,
        timing_info: &ResourceFetchTimingContainer,
    ) {
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let is_for_main_frame = matches!(request.destination, Destination::Document);
        let web_resource_request = WebResourceRequest {
            method: request.method.clone(),
            // Nimbo: the policy must see the address about to be contacted,
            // including any redirected target, not the first URL in the list.
            url: request.current_url(),
            headers: request.headers.clone(),
            destination: request.destination,
            referrer_url: request.referrer.to_url().cloned(),
            is_for_main_frame,
            is_redirect: request.redirect_count > 0,
        };

        self.embedder_proxy
            .send(NetToEmbedderMsg::WebResourceRequested(
                request.target_webview_id,
                web_resource_request,
                sender,
            ));

        // No reply is not permission. A disconnected/stalled embedder, or
        // incomplete synthetic response, must not fall through to a socket.
        let mut decision = Interception::default();
        let mut accumulated_body = Vec::new();
        loop {
            let message = tokio::time::timeout(
                std::time::Duration::from_secs(30),
                receiver.recv(),
            )
            .await
            .ok()
            .flatten();

            let reply = match &message {
                Some(WebResourceResponseMsg::Start(_)) => Reply::Start,
                Some(WebResourceResponseMsg::SendBodyData(_)) => Reply::Body,
                Some(WebResourceResponseMsg::FinishLoad) => Reply::Finish,
                Some(WebResourceResponseMsg::CancelLoad) => Reply::Cancel,
                Some(WebResourceResponseMsg::DoNotIntercept) => Reply::Allow,
                None => Reply::Closed,
            };
            match decision.consume(reply) {
                Outcome::Allow => return,
                Outcome::Reject => {
                    *response = Some(Response::network_error(NetworkError::LoadCancelled));
                    return;
                },
                Outcome::Override => {
                    if let Some(response) = response.as_mut() {
                        *response.body.lock() =
                            ResponseBody::Done(accumulated_body.into_iter().flatten().collect());
                    } else {
                        *response = Some(Response::network_error(NetworkError::LoadCancelled));
                    }
                    return;
                },
                Outcome::Continue => {},
            }

            match message {
                Some(WebResourceResponseMsg::Start(webresource_response)) => {
                    let timing = timing_info.inner().clone();
                    let mut response_override =
                        Response::new(webresource_response.url.into(), timing);
                    response_override.headers = webresource_response.headers;
                    response_override.status = HttpStatus::new(
                        webresource_response.status_code,
                        webresource_response.status_message,
                    );
                    *response = Some(response_override);
                },
                Some(WebResourceResponseMsg::SendBodyData(data)) => {
                    accumulated_body.push(data);
                },
                _ => unreachable!("only Start and Body continue interception"),
            }
        }
    }
}
