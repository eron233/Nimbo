//! Additional contracts exercise Servo's actual public APIs against loopback.
//! Not a replacement for WPT, physical hardware or OS-process/site-isolation tests.
use super::{Bench, serve};
use servo::{JSValue, LoadStatus, StorageType, WebView};
use url::Url;

fn opened(bench: &Bench, address: &str, title: &str) -> WebView {
    let view = bench.host.open(&bench.servo, Url::parse(address).unwrap());
    bench.spin("independent WebView completed", |_| {
        view.load_status() == LoadStatus::Complete
            && view.page_title().as_deref() == Some(title)
    });
    view
}

pub(super) fn exercise(bench: &Bench, base: &str) {
    let left = opened(bench, &format!("{base}/contract-cache"), "contract");
    let right = opened(bench, &format!("{base}/contract-cache"), "contract");

    // First prove storage actually exists. Two WebViews at the same HTTP
    // origin share localStorage/cookies, but not sessionStorage.
    assert_eq!(
        bench.script(&left, "localStorage.setItem('nimbo-contract', 'local-a'); sessionStorage.setItem('nimbo-contract', 'session-a'); document.cookie = 'nimbo_contract=cookie-a; Path=/'; localStorage.getItem('nimbo-contract')"),
        JSValue::String("local-a".into())
    );
    assert_eq!(bench.script(&left, "sessionStorage.getItem('nimbo-contract')"), JSValue::String("session-a".into()));
    assert_eq!(bench.script(&right, "localStorage.getItem('nimbo-contract')"), JSValue::String("local-a".into()));
    assert_eq!(bench.script(&right, "sessionStorage.getItem('nimbo-contract') === null"), JSValue::Boolean(true));
    assert_eq!(bench.script(&right, "document.cookie.includes('nimbo_contract=cookie-a')"), JSValue::Boolean(true));

    // Different ports on loopback are distinct origins for Web Storage.
    // HTTP cookies are intentionally host/path scoped, not port scoped;
    // do not claim this probes cookie partitioning or process isolation.
    let (other_base, _) = serve(std::net::Ipv4Addr::LOCALHOST.into());
    let cross = opened(bench, &format!("{other_base}/contract-cache"), "contract");
    assert_eq!(bench.script(&cross, "localStorage.getItem('nimbo-contract') === null"), JSValue::Boolean(true));
    assert_eq!(bench.script(&cross, "sessionStorage.getItem('nimbo-contract') === null"), JSValue::Boolean(true));
    assert_eq!(bench.script(&cross, "localStorage.setItem('nimbo-contract', 'local-b'); localStorage.getItem('nimbo-contract')"), JSValue::String("local-b".into()));
    assert_eq!(bench.script(&left, "localStorage.getItem('nimbo-contract')"), JSValue::String("local-a".into()));
    println!("ok: same-origin WebViews share only localStorage/cookies, distinct origins keep Web Storage separate");

    let sites = bench.servo.site_data_manager().site_data(StorageType::all());
    assert!(sites.iter().any(|s| s.name() == "127.0.0.1"
        && s.storage_types().contains(StorageType::Cookies | StorageType::Local | StorageType::Session)),
        "test data was not present in the engine's site-data inventory: {sites:?}");
    let cache_key = format!("{base}/contract-cache");
    bench.spin("cacheable fixture present in the native HTTP cache", |_| {
        bench.servo.network_manager().cache_entries().iter().any(|entry| entry.key() == cache_key)
    });

    // Use the same path as the browser privacy action, not a separate
    // JavaScript implementation. A page may recreate its own data later.
    let report = nimbo::engine::clear_supported_site_data(&bench.servo);
    assert_eq!(report.remaining_sites, 0, "supported site data remained after clearing");
    assert_eq!(report.remaining_cache_entries, 0, "HTTP cache remained after clearing");
    for view in [&left, &right, &cross] {
        assert_eq!(bench.script(view, "localStorage.getItem('nimbo-contract') === null"), JSValue::Boolean(true));
        assert_eq!(bench.script(view, "sessionStorage.getItem('nimbo-contract') === null"), JSValue::Boolean(true));
        assert_eq!(bench.script(view, "!document.cookie.includes('nimbo_contract=')"), JSValue::Boolean(true));
    }
    println!("ok: browser's privacy action clears cookies, Web Storage and the HTTP cache");

    // The native history API can support a dedicated future session reset;
    // no claim here that the UI's visit-history button clears this stack.
    bench.load(&left, &format!("{base}/one"));
    bench.load(&left, &format!("{base}/two"));
    left.go_back(1);
    bench.spin("native history traversal", |_| left.page_title().as_deref() == Some("one"));
    assert!(left.can_go_back() && left.can_go_forward());
    let retained = left.url().expect("current URL");
    left.clear_session_history();
    bench.spin("native history reset", |_| !left.can_go_back() && !left.can_go_forward());
    assert_eq!(left.url(), Some(retained));
    println!("ok: Servo's native session-history reset keeps the selected page and drops backward/forward entries");
}
