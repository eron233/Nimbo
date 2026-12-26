//! Additional contracts exercise Servo's actual public APIs against loopback.
//! Not a replacement for WPT, physical hardware or OS-process/site-isolation tests.
use super::{Bench, serve};
use servo::{JSValue, LoadStatus, StorageType, WebView};
use nimbo::site_data::SiteDataSelection;
use url::Url;
use std::time::{Duration, Instant};

fn opened(bench: &Bench, address: &str, title: &str) -> WebView {
    let view = bench.host.open(&bench.servo, Url::parse(address).unwrap());
    bench.spin("independent WebView completed", |_| {
        view.load_status() == LoadStatus::Complete
            && view.page_title().as_deref() == Some(title)
    });
    view
}

// Optional exclusion fixtures: do not turn an unavailable upstream Web API
// into a false successful test of that store. The test browser uses data=None
// and only synthetic keys/cache names. Production clearing never runs JS.
fn wait_fixture(bench: &Bench, view: &WebView, state: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let value = bench.script(view, state);
        if value == JSValue::String("ready".into()) {
            return true;
        }
        if value == JSValue::String("error".into()) || value == JSValue::String("missing".into()) {
            return false;
        }
    }
    false
}

fn seed_excluded_stores(bench: &Bench, view: &WebView) -> (bool, bool) {
    let idb = if bench.script(view, "typeof indexedDB !== 'undefined'") == JSValue::Boolean(true) {
        bench.script(view, r#"(() => {
            window.nimboIdbFixture = 'pending';
            try {
                const request = indexedDB.open('nimbo-clear-exclusion', 1);
                request.onupgradeneeded = () => request.result.createObjectStore('fixture');
                request.onerror = () => window.nimboIdbFixture = 'error';
                request.onsuccess = () => {
                    const database = request.result;
                    const tx = database.transaction('fixture', 'readwrite');
                    tx.objectStore('fixture').put('sentinel', 'key');
                    tx.oncomplete = () => { database.close(); window.nimboIdbFixture = 'ready'; };
                    tx.onerror = () => { database.close(); window.nimboIdbFixture = 'error'; };
                };
            } catch (_) { window.nimboIdbFixture = 'error'; }
        })(); 0"#);
        wait_fixture(bench, view, "window.nimboIdbFixture") && read_idb_fixture(bench, view)
    } else { false };
    if !idb {
        println!("inconclusive: IndexedDB exclusion fixture not supported or could not be seeded");
    }
    let cache = if bench.script(view, "typeof caches !== 'undefined'") == JSValue::Boolean(true) {
        bench.script(view, r#"(() => {
            window.nimboCacheFixture = 'pending';
            try {
                caches.open('nimbo-clear-exclusion').then(() => caches.has('nimbo-clear-exclusion')).then(
                    present => window.nimboCacheFixture = present ? 'ready' : 'missing',
                    () => window.nimboCacheFixture = 'error'
                );
            } catch (_) { window.nimboCacheFixture = 'error'; }
        })(); 0"#);
        wait_fixture(bench, view, "window.nimboCacheFixture")
    } else { false };
    if !cache {
        println!("inconclusive: CacheStorage exclusion fixture not supported or could not be seeded");
    }
    (idb, cache)
}

fn read_idb_fixture(bench: &Bench, view: &WebView) -> bool {
    bench.script(view, r#"(() => {
            window.nimboIdbFixture = 'pending';
            try {
                const request = indexedDB.open('nimbo-clear-exclusion', 1);
                request.onupgradeneeded = () => { request.transaction.abort(); window.nimboIdbFixture = 'missing'; };
                request.onerror = () => window.nimboIdbFixture = 'error';
                request.onsuccess = () => {
                    const database = request.result;
                    const tx = database.transaction('fixture', 'readonly');
                    const item = tx.objectStore('fixture').get('key');
                    item.onsuccess = () => window.nimboIdbFixture = item.result === 'sentinel' ? 'ready' : 'missing';
                    item.onerror = () => window.nimboIdbFixture = 'error';
                    tx.oncomplete = () => database.close();
                };
            } catch (_) { window.nimboIdbFixture = 'error'; }
        })(); 0"#);
    wait_fixture(bench, view, "window.nimboIdbFixture")
}

fn verify_excluded_stores(bench: &Bench, view: &WebView, (idb, cache): (bool, bool)) {
    if idb {
        assert!(read_idb_fixture(bench, view), "supported-site-data clearing unexpectedly removed IndexedDB fixture");
        println!("ok: supported-site-data clearing leaves the synthetic IndexedDB fixture untouched");
    }
    if cache {
        bench.script(view, r#"(() => {
            window.nimboCacheFixture = 'pending';
            try {
                caches.has('nimbo-clear-exclusion').then(
                    present => window.nimboCacheFixture = present ? 'ready' : 'missing',
                    () => window.nimboCacheFixture = 'error'
                );
            } catch (_) { window.nimboCacheFixture = 'error'; }
        })(); 0"#);
        assert!(wait_fixture(bench, view, "window.nimboCacheFixture"), "supported-site-data clearing unexpectedly removed CacheStorage fixture");
        println!("ok: supported-site-data clearing leaves the synthetic CacheStorage fixture untouched");
    }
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

    let excluded = seed_excluded_stores(bench, &left);

    // Each selected category must clear independently without touching
    // the other three. These are local synthetic data, not a saved profile.
    let select = |cookies, local_storage, session_storage, http_cache| SiteDataSelection {
        cookies, local_storage, session_storage, http_cache,
    };
    let selected = nimbo::engine::clear_selected_site_data(&bench.servo, select(true, false, false, false));
    assert_eq!(selected.cookies_remaining, Some(0));
    assert_eq!(selected.local_storage_remaining, None);
    assert_eq!(selected.session_storage_remaining, None);
    assert_eq!(selected.http_cache_remaining, None);
    assert_eq!(bench.script(&right, "!document.cookie.includes('nimbo_contract=')"), JSValue::Boolean(true));
    assert_eq!(bench.script(&left, "localStorage.getItem('nimbo-contract')"), JSValue::String("local-a".into()));
    assert_eq!(bench.script(&left, "sessionStorage.getItem('nimbo-contract')"), JSValue::String("session-a".into()));
    assert!(bench.servo.network_manager().cache_entries().iter().any(|entry| entry.key() == cache_key));
    bench.script(&left, "document.cookie = 'nimbo_contract=cookie-a; Path=/'; 0");

    let selected = nimbo::engine::clear_selected_site_data(&bench.servo, select(false, true, false, false));
    assert_eq!(selected.local_storage_remaining, Some(0));
    assert_eq!(selected.cookies_remaining, None);
    assert_eq!(selected.session_storage_remaining, None);
    assert_eq!(selected.http_cache_remaining, None);
    assert_eq!(bench.script(&left, "localStorage.getItem('nimbo-contract') === null"), JSValue::Boolean(true));
    assert_eq!(bench.script(&cross, "localStorage.getItem('nimbo-contract') === null"), JSValue::Boolean(true));
    assert_eq!(bench.script(&right, "document.cookie.includes('nimbo_contract=cookie-a')"), JSValue::Boolean(true));
    assert_eq!(bench.script(&left, "sessionStorage.getItem('nimbo-contract')"), JSValue::String("session-a".into()));
    assert!(bench.servo.network_manager().cache_entries().iter().any(|entry| entry.key() == cache_key));
    bench.script(&left, "localStorage.setItem('nimbo-contract', 'local-a'); 0");

    let selected = nimbo::engine::clear_selected_site_data(&bench.servo, select(false, false, true, false));
    assert_eq!(selected.session_storage_remaining, Some(0));
    assert_eq!(selected.cookies_remaining, None);
    assert_eq!(selected.local_storage_remaining, None);
    assert_eq!(selected.http_cache_remaining, None);
    assert_eq!(bench.script(&left, "sessionStorage.getItem('nimbo-contract') === null"), JSValue::Boolean(true));
    assert_eq!(bench.script(&left, "localStorage.getItem('nimbo-contract')"), JSValue::String("local-a".into()));
    assert_eq!(bench.script(&right, "document.cookie.includes('nimbo_contract=cookie-a')"), JSValue::Boolean(true));
    assert!(bench.servo.network_manager().cache_entries().iter().any(|entry| entry.key() == cache_key));
    bench.script(&left, "sessionStorage.setItem('nimbo-contract', 'session-a'); 0");

    let selected = nimbo::engine::clear_selected_site_data(&bench.servo, select(false, false, false, true));
    assert_eq!(selected.http_cache_remaining, Some(0));
    assert_eq!(selected.cookies_remaining, None);
    assert_eq!(selected.local_storage_remaining, None);
    assert_eq!(selected.session_storage_remaining, None);
    assert_eq!(bench.script(&left, "localStorage.getItem('nimbo-contract')"), JSValue::String("local-a".into()));
    assert_eq!(bench.script(&left, "sessionStorage.getItem('nimbo-contract')"), JSValue::String("session-a".into()));
    assert_eq!(bench.script(&right, "document.cookie.includes('nimbo_contract=cookie-a')"), JSValue::Boolean(true));
    let empty = nimbo::engine::clear_selected_site_data(&bench.servo, SiteDataSelection::default());
    assert_eq!(empty, nimbo::site_data::SiteDataSnapshot::default());
    assert_eq!(bench.script(&left, "sessionStorage.getItem('nimbo-contract')"), JSValue::String("session-a".into()));
    println!("ok: selective site-data clearing only affects chosen categories");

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
    verify_excluded_stores(bench, &left, excluded);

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
