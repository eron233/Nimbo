//! Turns what the user types in the address bar into a destination. Never executes input.
use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use url::Url;

/// Pages drawn by the interface itself, without a web process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Page {
    NewTab,
    History,
    Bookmarks,
    Settings,
}

impl Page {
    pub const ALL: [Page; 4] = [Page::NewTab, Page::History, Page::Bookmarks, Page::Settings];

    pub fn address(self) -> &'static str {
        match self {
            Page::NewTab => "nimbo://newtab",
            Page::History => "nimbo://history",
            Page::Bookmarks => "nimbo://bookmarks",
            Page::Settings => "nimbo://settings",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Page::NewTab => "Nova aba",
            Page::History => "Histórico",
            Page::Bookmarks => "Favoritos",
            Page::Settings => "Configurações",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    Page(Page),
    Web(Url),
}

impl Destination {
    /// Inverse of [`Destination::address`] for stored addresses: no search fallback.
    pub fn parse(address: &str) -> Option<Self> {
        if let Some(page) = Page::ALL.into_iter().find(|p| p.address() == address) {
            return Some(Self::Page(page));
        }
        let url = Url::parse(address).ok()?;
        matches!(url.scheme(), "http" | "https" | "file").then_some(Self::Web(url))
    }

    pub fn address(&self) -> &str {
        match self {
            Self::Page(page) => page.address(),
            Self::Web(url) => url.as_str(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SearchEngine {
    #[default]
    DuckDuckGo,
    Google,
    Bing,
    Brave,
}

impl SearchEngine {
    pub const ALL: [SearchEngine; 4] = [Self::DuckDuckGo, Self::Google, Self::Bing, Self::Brave];

    pub fn name(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Google => "Google",
            Self::Bing => "Bing",
            Self::Brave => "Brave Search",
        }
    }

    pub fn search(self, terms: &str) -> Url {
        let base = match self {
            Self::DuckDuckGo => "https://duckduckgo.com/",
            Self::Google => "https://www.google.com/search",
            Self::Bing => "https://www.bing.com/search",
            Self::Brave => "https://search.brave.com/search",
        };
        Url::parse_with_params(base, [("q", terms)]).expect("constant search address")
    }
}

/// Resolve typed text. Returns `None` only for blank input.
pub fn resolve(input: &str, engine: SearchEngine) -> Option<Destination> {
    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    if let Some(destination) = Destination::parse(text) {
        return Some(destination);
    }
    // `user@host` is more likely an e-mail address than a site; search for it.
    if !text.contains(char::is_whitespace) && !text.contains('@') {
        for scheme in ["http", "https"] {
            if let Ok(url) = Url::parse(&format!("{scheme}://{text}"))
                && let Some(host) = url.host_str()
                && scheme_for(text, host) == Some(scheme)
            {
                return Some(Destination::Web(url));
            }
        }
    }
    Some(Destination::Web(engine.search(text)))
}

/// Local addresses use HTTP; anything that looks like a domain uses HTTPS.
fn scheme_for(typed: &str, host: &str) -> Option<&'static str> {
    if host == "localhost" || host.ends_with(".localhost") {
        return Some("http");
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if bare.parse::<IpAddr>().is_ok() {
        // The URL parser turns "42" into 0.0.0.42; require the address to be written out.
        let written = typed.starts_with('[') || typed.split(['/', ':']).next()?.split('.').count() == 4;
        return written.then_some("http");
    }
    let (name, tld) = host.trim_end_matches('.').rsplit_once('.')?;
    let valid = !name.is_empty() && tld.len() >= 2 && (tld.starts_with("xn--") || tld.chars().all(|c| c.is_ascii_alphabetic()));
    valid.then_some("https")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(input: &str) -> String {
        resolve(input, SearchEngine::DuckDuckGo).unwrap().address().to_owned()
    }

    #[test]
    fn blank_input_goes_nowhere() {
        assert_eq!(resolve("   ", SearchEngine::Google), None);
    }

    #[test]
    fn domains_default_to_https() {
        assert_eq!(go("example.com"), "https://example.com/");
        assert_eq!(go(" exemplo.com.br/a?b=1 "), "https://exemplo.com.br/a?b=1");
        assert_eq!(go("example.com:8443/x"), "https://example.com:8443/x");
        assert_eq!(go("http://example.com"), "http://example.com/");
    }

    #[test]
    fn local_addresses_use_http() {
        assert_eq!(go("localhost:3000"), "http://localhost:3000/");
        assert_eq!(go("127.0.0.1:8080/a"), "http://127.0.0.1:8080/a");
        assert_eq!(go("[::1]:9000"), "http://[::1]:9000/");
    }

    #[test]
    fn everything_else_is_a_search() {
        for text in ["rust", "42", "3.14", "a.b c", "como fazer pão?", "eu@exemplo.com", "nota.1"] {
            assert!(go(text).starts_with("https://duckduckgo.com/?q="), "{text} -> {}", go(text));
        }
        assert_eq!(go("a & b"), "https://duckduckgo.com/?q=a+%26+b");
    }

    #[test]
    fn script_and_data_schemes_never_become_destinations() {
        for text in ["javascript:alert(1)", "JavaScript:alert(1)", "data:text/html,<b>x", "vbscript:x", "nimbo://unknown"] {
            assert!(go(text).starts_with("https://duckduckgo.com/?q="), "{text} -> {}", go(text));
            assert_eq!(Destination::parse(text), None);
        }
    }

    #[test]
    fn internal_pages_round_trip() {
        for page in Page::ALL {
            assert_eq!(resolve(page.address(), SearchEngine::Bing), Some(Destination::Page(page)));
        }
    }
}
