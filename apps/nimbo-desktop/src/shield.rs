//! Native ad and tracker blocking.
use adblock::Engine;
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use url::Url;

/// Written for Nimbo; it is not derived from EasyList or any other published list.
const BUILT_IN: &str = include_str!("../assets/nimbo-filters.txt");

pub struct Shield {
    engine: Engine,
}

impl Shield {
    /// Built-in rules plus any extra lists, in Adblock Plus syntax.
    pub fn new(extra: impl IntoIterator<Item = String>) -> Self {
        let mut set = FilterSet::new(false);
        set.add_filter_list(BUILT_IN.to_owned(), ParseOptions::default());
        for list in extra {
            set.add_filter_list(list, ParseOptions::default());
        }
        Self { engine: Engine::new_with_filter_set(set) }
    }

    /// `page` is the top-level page that asked for the resource; `kind` is the fetch
    /// destination ("script", "image", ...). Page navigations are never blocked here.
    pub fn blocks(&self, url: &Url, page: &Url, kind: &str) -> bool {
        let kind = match kind {
            "document" => return false,
            "" => "xmlhttprequest",
            "style" => "stylesheet",
            "iframe" | "frame" => "subdocument",
            "audio" | "video" | "track" => "media",
            other => other,
        };
        Request::new(url.as_str(), page.as_str(), kind, "")
            .is_ok_and(|request| self.engine.check_network_request(&request).should_block())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks(shield: &Shield, url: &str, page: &str, kind: &str) -> bool {
        shield.blocks(&Url::parse(url).unwrap(), &Url::parse(page).unwrap(), kind)
    }

    #[test]
    fn blocks_third_party_ads_and_trackers() {
        let shield = Shield::new([]);
        for url in ["https://securepubads.g.doubleclick.net/tag/js/gpt.js", "https://www.google-analytics.com/analytics.js", "https://static.criteo.net/js/ld.js", "https://static.cloudflareinsights.com/beacon.min.js", "https://snap.licdn.com/li.lms-analytics/insight.min.js"] {
            assert!(blocks(&shield, url, "https://news.example/", "script"), "{url}");
        }
        assert!(blocks(&shield, "https://www.google-analytics.com/g/collect", "https://news.example/", ""));
    }

    #[test]
    fn blocks_first_party_measurement_scripts_that_loop() {
        let shield = Shield::new([]);
        assert!(blocks(&shield, "https://assets.aliexpress-media.com/g/ae-fe/cosmos/0.0.457/pc/gep-sdk.js", "https://www.aliexpress.us/", "script"));
        assert!(blocks(&shield, "https://www.microsoft.com/golf/etc.clientlibs/microsoft/components/structure/page/clientlibs/custom-oneds.ACSHASH4d.min.js", "https://www.microsoft.com/", "script"));
        assert!(!blocks(&shield, "https://assets.aliexpress-media.com/g/ae-fe/cosmos/0.0.457/pc/index.js", "https://www.aliexpress.us/", "script"));
    }

    #[test]
    fn keeps_ordinary_and_first_party_resources() {
        let shield = Shield::new([]);
        assert!(!blocks(&shield, "https://cdn.example/app.js", "https://news.example/", "script"));
        assert!(!blocks(&shield, "https://www.hotjar.com/app.js", "https://www.hotjar.com/", "script"));
        assert!(!blocks(&shield, "https://notdoubleclick.net/a.js", "https://news.example/", "script"));
    }

    #[test]
    fn never_blocks_a_page_the_user_opens() {
        let shield = Shield::new([]);
        assert!(!blocks(&shield, "https://www.hotjar.com/", "https://news.example/", "document"));
    }

    #[test]
    fn user_lists_add_rules_and_exceptions() {
        let shield = Shield::new(["||ads.test^\n@@||www.google-analytics.com^$domain=shop.example".to_owned()]);
        assert!(blocks(&shield, "http://ads.test/x.png", "http://site.example/", "image"));
        assert!(!blocks(&shield, "https://www.google-analytics.com/a.js", "https://shop.example/", "script"));
    }
}
