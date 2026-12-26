/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::net::IpAddr;

use net::connector::CACertificates;
use net::protocols::ProtocolRegistry;
use net::resource_thread::new_core_resource_thread;
use net::test::parse_hostsfile;
use net_traits::CoreResourceMsg;
use profile_traits::mem::ProfilerChan as MemProfilerChan;
use profile_traits::time::ProfilerChan;
use servo_base::generic_channel;

use crate::create_generic_embedder_proxy;

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

#[test]
fn test_exit() {
    let (tx, _rx) = generic_channel::channel().unwrap();
    let (mtx, _mrx) = generic_channel::channel().unwrap();
    let (sender, receiver) = generic_channel::oneshot().unwrap();
    let (resource_thread, _private_resource_thread) = new_core_resource_thread(
        None,
        ProfilerChan(Some(tx)),
        MemProfilerChan(mtx),
        create_generic_embedder_proxy(),
        None,
        CACertificates::Default,
        false, /* ignore_certificate_errors */
        std::sync::Arc::new(ProtocolRegistry::default()),
    );
    resource_thread.send(CoreResourceMsg::Exit(sender)).unwrap();
    receiver.recv().unwrap();
    // Workaround for https://github.com/servo/servo/issues/32912
    #[cfg(windows)]
    std::thread::sleep(std::time::Duration::from_millis(100));
}

#[test]
fn test_parse_hostsfile() {
    let mock_hosts_file_content = "127.0.0.1 foo.bar.com\n127.0.0.2 servo.test.server";
    let hosts_table = parse_hostsfile(mock_hosts_file_content);
    assert_eq!(2, hosts_table.len());
    assert_eq!(ip("127.0.0.1"), *hosts_table.get("foo.bar.com").unwrap());
    assert_eq!(
        ip("127.0.0.2"),
        *hosts_table.get("servo.test.server").unwrap()
    );
}

#[test]
fn test_parse_malformed_hostsfile() {
    let mock_hosts_file_content =
        "malformed file\n127.0.0.1 foo.bar.com\nservo.test.server 127.0.0.1";
    let hosts_table = parse_hostsfile(mock_hosts_file_content);
    assert_eq!(1, hosts_table.len());
    assert_eq!(ip("127.0.0.1"), *hosts_table.get("foo.bar.com").unwrap());
}

#[test]
fn test_parse_hostsfile_with_line_comment() {
    let mock_hosts_file_content =
        "# this is a line comment\n127.0.0.1 foo.bar.com\n# anothercomment";
    let hosts_table = parse_hostsfile(mock_hosts_file_content);
    assert_eq!(1, hosts_table.len());
    assert_eq!(ip("127.0.0.1"), *hosts_table.get("foo.bar.com").unwrap());
}

#[test]
fn test_parse_hostsfile_with_end_of_line_comment() {
    let mock_hosts_file_content =
        "127.0.0.1 foo.bar.com # line ending comment\n127.0.0.2 servo.test.server #comment";
    let hosts_table = parse_hostsfile(mock_hosts_file_content);
    assert_eq!(2, hosts_table.len());
    assert_eq!(ip("127.0.0.1"), *hosts_table.get("foo.bar.com").unwrap());
    assert_eq!(
        ip("127.0.0.2"),
        *hosts_table.get("servo.test.server").unwrap()
    );
}

#[test]
fn test_parse_hostsfile_with_2_hostnames_for_1_address() {
    let mock_hosts_file_content = "127.0.0.1 foo.bar.com baz.bar.com";
    let hosts_table = parse_hostsfile(mock_hosts_file_content);
    assert_eq!(2, hosts_table.len());
    assert_eq!(ip("127.0.0.1"), *hosts_table.get("foo.bar.com").unwrap());
    assert_eq!(ip("127.0.0.1"), *hosts_table.get("baz.bar.com").unwrap());
}

#[test]
fn test_parse_hostsfile_with_4_hostnames_for_1_address() {
    let mock_hosts_file_content = "127.0.0.1 moz.foo.com moz.bar.com moz.baz.com moz.moz.com";
    let hosts_table = parse_hostsfile(mock_hosts_file_content);
    assert_eq!(4, hosts_table.len());
    assert_eq!(ip("127.0.0.1"), *hosts_table.get("moz.foo.com").unwrap());
    assert_eq!(ip("127.0.0.1"), *hosts_table.get("moz.bar.com").unwrap());
    assert_eq!(ip("127.0.0.1"), *hosts_table.get("moz.baz.com").unwrap());
    assert_eq!(ip("127.0.0.1"), *hosts_table.get("moz.moz.com").unwrap());
}

#[test]
fn test_parse_hostsfile_with_tabs_instead_spaces() {
    let mock_hosts_file_content = "127.0.0.1\tfoo.bar.com\n127.0.0.2\tservo.test.server";
    let hosts_table = parse_hostsfile(mock_hosts_file_content);
    assert_eq!(2, hosts_table.len());
    assert_eq!(ip("127.0.0.1"), *hosts_table.get("foo.bar.com").unwrap());
    assert_eq!(
        ip("127.0.0.2"),
        *hosts_table.get("servo.test.server").unwrap()
    );
}

#[test]
fn test_parse_hostsfile_with_valid_ipv4_addresses() {
    let mock_hosts_file_content =
        "255.255.255.255 foo.bar.com\n169.0.1.201 servo.test.server\n192.168.5.0 servo.foo.com";
    let hosts_table = parse_hostsfile(mock_hosts_file_content);
    assert_eq!(3, hosts_table.len());
}

#[test]
fn test_parse_hostsfile_with_invalid_ipv4_addresses() {
    let mock_hosts_file_content = "256.255.255.255 foo.bar.com\n169.0.1000.201 servo.test.server \
                                   \n192.168.5.500 servo.foo.com\n192.abc.100.2 test.servo.com";
    let hosts_table = parse_hostsfile(mock_hosts_file_content);
    assert_eq!(0, hosts_table.len());
}

#[test]
fn test_parse_hostsfile_with_valid_ipv6_addresses() {
    let mock_hosts_file_content = "2001:0db8:0000:0000:0000:ff00:0042:8329 foo.bar.com\n\
                                   2001:db8:0:0:0:ff00:42:8329 moz.foo.com\n\
                                   2001:db8::ff00:42:8329 foo.moz.com moz.moz.com\n\
                                   0000:0000:0000:0000:0000:0000:0000:0001 bar.moz.com\n\
                                   ::1 foo.bar.baz baz.foo.com\n\
                                   2001:0DB8:85A3:0042:1000:8A2E:0370:7334 baz.bar.moz\n\
                                   :: unspecified.moz.com";
    let hosts_table = parse_hostsfile(mock_hosts_file_content);
    assert_eq!(9, hosts_table.len());
}

#[test]
fn test_parse_hostsfile_with_invalid_ipv6_addresses() {
    let mock_hosts_file_content = "12001:0db8:0000:0000:0000:ff00:0042:8329 foo.bar.com\n\
                                   2001:zdb8:0:0:0:gg00:42:t329 moz.foo.com\n\
                                   2002:0DB8:85A3:0042:1000:8A2E:0370:7334/1289 baz3.bar.moz";
    let hosts_table = parse_hostsfile(mock_hosts_file_content);
    assert_eq!(0, hosts_table.len());
}

#[test]
fn test_parse_hostsfile_with_end_of_line_whitespace() {
    let mock_hosts_file_content = "127.0.0.1 foo.bar.com \n\
                                   2001:db8:0:0:0:ff00:42:8329 moz.foo.com\n \
                                   127.0.0.2 servo.test.server ";
    let hosts_table = parse_hostsfile(mock_hosts_file_content);
    assert_eq!(3, hosts_table.len());
    assert_eq!(ip("127.0.0.1"), *hosts_table.get("foo.bar.com").unwrap());
    assert_eq!(
        ip("2001:db8:0:0:0:ff00:42:8329"),
        *hosts_table.get("moz.foo.com").unwrap()
    );
    assert_eq!(
        ip("127.0.0.2"),
        *hosts_table.get("servo.test.server").unwrap()
    );
}

#[test]
fn test_blob_refresh_ipc_requires_existing_exact_scope_and_survives_denial() {
    use std::time::Duration;
    use net_traits::BlobTokenRefreshRequest;
    use net_traits::blob_url_store::BlobBuf;
    use net_traits::filemanager_thread::FileManagerThreadMsg;
    use servo_url::ServoUrl;
    use uuid::Uuid;

    let timeout = Duration::from_secs(5);
    let (tx, _rx) = generic_channel::channel().unwrap();
    let (mtx, _mrx) = generic_channel::channel().unwrap();
    let (resource, _private) = new_core_resource_thread(
        None,
        ProfilerChan(Some(tx)),
        MemProfilerChan(mtx),
        create_generic_embedder_proxy(),
        None,
        CACertificates::Default,
        false,
        std::sync::Arc::new(ProtocolRegistry::default()),
    );
    let origin = ServoUrl::parse("http://localhost").unwrap().origin();
    let file = Uuid::new_v4();
    let other = Uuid::new_v4();
    for id in [file, other] {
        let body = BlobBuf {
            filename: None,
            type_string: "text/plain".into(),
            size: 1,
            bytes: vec![42],
        };
        resource.send(CoreResourceMsg::ToFileManager(
            FileManagerThreadMsg::PromoteMemory(id, body, true, origin.clone())
        )).unwrap();
    }
    let (sender, receiver) = generic_channel::channel().unwrap();
    resource.send(CoreResourceMsg::ToFileManager(
        FileManagerThreadMsg::GetTokenForFile(file, sender)
    )).unwrap();
    let grant = receiver.try_recv_timeout(timeout).unwrap();
    let token = grant.token.unwrap();

    let refresh = |id, held| {
        let (new_token_sender, receiver) = generic_channel::channel().unwrap();
        grant.refresh_sender.send(CoreResourceMsg::RefreshTokenForFile(
            BlobTokenRefreshRequest { blob_id: id, current_token: held, new_token_sender }
        )).unwrap();
        receiver.try_recv_timeout(timeout).unwrap()
    };

    assert_eq!(refresh(Uuid::new_v4(), token), None, "unknown ID");
    assert_eq!(refresh(other, token), None, "different known ID");
    assert_eq!(refresh(file, Uuid::new_v4()), None, "unknown token");
    let (sender, receiver) = generic_channel::channel().unwrap();
    resource.send(CoreResourceMsg::ToFileManager(
        FileManagerThreadMsg::RevokeBlobURL(file, origin, sender)
    )).unwrap();
    receiver.try_recv_timeout(timeout).unwrap().unwrap();

    // A held token preserves a revoked URL during transfer; new issuance does not.
    let (sender, receiver) = generic_channel::channel().unwrap();
    resource.send(CoreResourceMsg::ToFileManager(
        FileManagerThreadMsg::GetTokenForFile(file, sender)
    )).unwrap();
    assert!(receiver.try_recv_timeout(timeout).unwrap().token.is_none());
    let replacement = refresh(file, token).expect("live held claim can refresh after URL revoke");
    assert_ne!(token, replacement);

    resource.send(CoreResourceMsg::ToFileManager(
        FileManagerThreadMsg::RevokeTokenForFile(token, file)
    )).unwrap();
    // Wait on the same resource channel to ensure revocation preceded refresh.
    let (sender, receiver) = generic_channel::channel().unwrap();
    resource.send(CoreResourceMsg::ToFileManager(
        FileManagerThreadMsg::GetTokenForFile(file, sender)
    )).unwrap();
    let _ = receiver.try_recv_timeout(timeout).unwrap();
    assert_eq!(refresh(file, token), None, "revoked token cannot refresh");
    assert!(refresh(file, replacement).is_some(), "broker remains live after denials");

    let (sender, receiver) = generic_channel::oneshot().unwrap();
    resource.send(CoreResourceMsg::Exit(sender)).unwrap();
    receiver.recv().unwrap();
}

#[test]
fn test_serialized_resource_handle_loses_admin_and_http_cookie_privilege() {
    use cookie::Cookie;
    use std::time::Duration;
    use net_traits::{CookieOperationId, CookieSource, ResourceThreads};
    use servo_url::ServoUrl;

    let timeout = Duration::from_secs(5);
    let (tx, _rx) = generic_channel::channel().unwrap();
    let (mtx, _mrx) = generic_channel::channel().unwrap();
    let (proxy, embedder_receiver) = crate::create_generic_embedder_proxy_and_receiver();
    let (trusted, private, mut runtime) = net::resource_thread::new_resource_threads(
        None,
        ProfilerChan(Some(tx)),
        MemProfilerChan(mtx),
        proxy,
        None,
        None,
        false,
        std::sync::Arc::new(ProtocolRegistry::default()),
    );

    let url = ServoUrl::parse("http://localhost/").unwrap();
    let mut secret = Cookie::new("protected", "synthetic");
    secret.set_http_only(true);
    trusted.set_cookie_for_url_sync(url.clone(), secret, CookieSource::HTTP);
    trusted.set_cookie_for_url_sync(url.clone(), Cookie::new("visible", "synthetic"), CookieSource::HTTP);

    assert_eq!(trusted.cookies_for_url(url.clone(), CookieSource::HTTP).len(), 2);
    assert_eq!(trusted.cookies_for_url(url.clone(), CookieSource::NonHTTP).len(), 1);
    assert!(private.cookies_for_url(url.clone(), CookieSource::HTTP).is_empty());

    // Use actual IPC serialization, even in this same-process fixture:
    // a ResourceThreads clone is trusted; its wire representation is not.
    let (wire_tx, wire_rx) = ipc_channel::ipc::channel::<ResourceThreads>().unwrap();
    wire_tx.send(trusted.clone()).unwrap();
    let renderer = wire_rx.recv().unwrap();
    assert!(renderer.cookies_for_url(url.clone(), CookieSource::HTTP).is_empty());

    let read_raw = |source| {
        let (sender, receiver) = generic_channel::channel().unwrap();
        renderer.core_thread.send(CoreResourceMsg::GetCookieStringForUrl(
            url.clone(), sender, source,
        )).unwrap();
        receiver.try_recv_timeout(timeout).unwrap()
    };

    assert!(read_raw(CookieSource::HTTP).is_none());
    let ordinary = read_raw(CookieSource::NonHTTP).unwrap();
    assert!(ordinary.contains("visible=synthetic"));
    assert!(!ordinary.contains("protected"));

    // A renderer using the core sender cannot clear the global jar or
    // impersonate a trusted embedder cookie-operation callback.
    renderer.core_thread.send(CoreResourceMsg::DeleteCookies(None, None)).unwrap();
    renderer.core_thread.send(CoreResourceMsg::EmbedderClearCookies(CookieOperationId(99))).unwrap();
    // Barrier on the same renderer channel.
    assert!(read_raw(CookieSource::NonHTTP).unwrap().contains("visible=synthetic"));
    assert_eq!(trusted.cookies_for_url(url.clone(), CookieSource::HTTP).len(), 2);
    assert!(embedder_receiver.try_recv().is_err(), "forged embedder callback was emitted");

    trusted.clear_cookies();
    assert!(trusted.cookies_for_url(url, CookieSource::HTTP).is_empty());
    let (sender, receiver) = generic_channel::oneshot().unwrap();
    trusted.core_thread.send(CoreResourceMsg::Exit(sender)).unwrap();
    receiver.recv().unwrap();
    runtime.shutdown();
}

#[test]
fn test_resource_broker_rejects_unresolvable_origin_before_network() {
    use std::time::Duration;
    use net_traits::blob_url_store::UrlWithBlobClaim;
    use net_traits::request::{Referrer, RequestBuilder};
    use net_traits::{FetchChannels, FetchResponseMsg};
    use servo_url::ServoUrl;
    use servo_base::generic_channel::GenericCallback;

    let (tx, _rx) = generic_channel::channel().unwrap();
    let (mtx, _mrx) = generic_channel::channel().unwrap();
    let (resource, _private) = new_core_resource_thread(
        None,
        ProfilerChan(Some(tx)),
        MemProfilerChan(mtx),
        create_generic_embedder_proxy(),
        None,
        CACertificates::Default,
        false,
        std::sync::Arc::new(ProtocolRegistry::default()),
    );
    // RequestBuilder defaults to Origin::Client with no client. Sending this
    // raw builder used to reach an upstream unreachable! before networking.
    let url = ServoUrl::parse("http://127.0.0.1:1/").unwrap();
    let request = RequestBuilder::new(None, UrlWithBlobClaim::new(url, None), Referrer::NoReferrer);
    let (tx, rx) = crossbeam_channel::unbounded();
    let callback = GenericCallback::new(move |message| {
        if let Ok(message) = message {
            let _ = tx.send(message);
        }
    }).unwrap();
    resource.send(CoreResourceMsg::Fetch(request, FetchChannels::ResponseMsg(callback))).unwrap();
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        FetchResponseMsg::ProcessResponse(_, Err(_))
    ));
    assert!(matches!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        FetchResponseMsg::ProcessResponseEOF(_, Err(_), _)
    ));
    let (sender, receiver) = generic_channel::oneshot().unwrap();
    resource.send(CoreResourceMsg::Exit(sender)).unwrap();
    receiver.recv().unwrap();
}
