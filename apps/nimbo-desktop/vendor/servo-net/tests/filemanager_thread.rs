/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::time::Duration;

use embedder_traits::{
    EmbedderControlId, EmbedderControlResponse, FilePickerRequest, FilterPattern,
};
use net::async_runtime::init_async_runtime;
use net::filemanager_thread::FileManager;
use net_traits::blob_url_store::BlobTokenCommunicator;
use net_traits::filemanager_thread::FileManagerThreadMsg;
use servo_base::id::{TEST_PIPELINE_ID, TEST_WEBVIEW_ID};
use servo_base::Epoch;
use servo_config::prefs::Preferences;
use servo_url::ServoUrl;

use crate::create_generic_embedder_proxy_and_receiver;

#[test]
fn test_file_picker_denies_automatic_paths_before_embedder_callback() {
    let _runtime = init_async_runtime();
    let mut preferences = Preferences::default();
    preferences.dom_testing_html_input_element_select_files_enabled = true;
    servo_config::prefs::set(preferences);

    let (embedder_proxy, embedder_receiver) = create_generic_embedder_proxy_and_receiver();
    let filemanager = FileManager::new(embedder_proxy, BlobTokenCommunicator::stub_for_testing());
    let origin = ServoUrl::parse("http://localhost").unwrap().origin();
    let (result_sender, result_receiver) = crossbeam_channel::unbounded();
    let callback = profile_traits::generic_callback::GenericCallback::new(move |msg| {
        result_sender.send(msg.unwrap()).unwrap();
    }).unwrap();
    let control_id = EmbedderControlId {
        webview_id: TEST_WEBVIEW_ID,
        pipeline_id: TEST_PIPELINE_ID,
        index: Epoch(0),
    };
    let existing = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/test.jpeg").canonicalize().unwrap();
    let file_picker_request = FilePickerRequest {
        origin,
        current_paths: vec![existing],
        filter_patterns: vec![FilterPattern(".jpeg".to_string())],
        allow_select_multiple: false,
        accept_current_paths_for_testing: true,
        select_directory: false,
    };
    filemanager.handle(FileManagerThreadMsg::SelectFiles(
        control_id,
        file_picker_request,
        callback,
    ));
    assert!(matches!(
        result_receiver.recv_timeout(Duration::from_secs(5)).unwrap(),
        EmbedderControlResponse::FilePicker(None)
    ));
    assert!(embedder_receiver.try_recv().is_err(), "must not invoke the picker");
}
