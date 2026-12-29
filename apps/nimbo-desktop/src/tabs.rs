//! Tab strip state. Generic over the engine view so that it can be tested without one.
use std::time::{Duration, Instant};

use crate::address::{Destination, Page};
use crate::profile::{DEFAULT_ZOOM_MILLI, SavedSession, SavedTab};

const MAX_CLOSED: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TabId(u64);

pub struct Tab<V> {
    pub id: TabId,
    pub destination: Destination,
    pub title: String,
    /// The live engine view. `None` for internal pages and suspended tabs.
    pub view: Option<V>,
    pub pinned: bool,
    /// Retained independently of the engine view, even while suspended.
    zoom_milli: u16,
    pub loading: bool,
    /// A page was requested and has not replaced the current one yet.
    pub navigating: bool,
    pub playing: bool,
    /// The user typed into the page: suspending it could lose a form.
    pub edited: bool,
    pub crashed: bool,
    pub blocked: u32,
    pub last_active: Instant,
}

impl<V> Tab<V> {
    /// The renderer also reports URL changes for same-document history
    /// (pushState, replaceState, fragments). They do not prove that a draft
    /// was discarded. Keep the conservative edit guard for this live view.
    pub fn report_url(&mut self, url: url::Url) {
        self.destination = Destination::Web(url);
    }

    pub fn page_zoom(&self) -> f32 {
        f32::from(self.zoom_milli) / 1000.0
    }

    /// A compact integer avoids floating-point persistence and keeps the
    /// exact same bounded value when the view is destroyed or restored.
    pub fn set_page_zoom(&mut self, scale: f32) -> bool {
        if !scale.is_finite() {
            return false;
        }
        let next = (scale.clamp(0.25, 5.0) * 1000.0).round() as u16;
        let changed = next != self.zoom_milli;
        self.zoom_milli = next;
        changed
    }

    pub fn is_suspended(&self) -> bool {
        self.view.is_none() && matches!(self.destination, Destination::Web(_))
    }

    pub fn label(&self) -> &str {
        match (&self.destination, self.title.is_empty()) {
            (Destination::Page(page), _) => page.title(),
            (Destination::Web(url), true) => url.host_str().unwrap_or(url.as_str()),
            (_, false) => &self.title,
        }
    }
}

struct Closed {
    index: usize,
    saved: SavedTab,
}

pub struct Tabs<V> {
    list: Vec<Tab<V>>,
    active: usize,
    next: u64,
    closed: Vec<Closed>,
}

impl<V> Default for Tabs<V> {
    fn default() -> Self {
        Self { list: Vec::new(), active: 0, next: 1, closed: Vec::new() }
    }
}

impl<V> Tabs<V> {
    pub fn iter(&self) -> impl Iterator<Item = &Tab<V>> {
        self.list.iter()
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn active(&self) -> Option<&Tab<V>> {
        self.list.get(self.active)
    }

    pub fn active_mut(&mut self) -> Option<&mut Tab<V>> {
        self.list.get_mut(self.active)
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab<V>> {
        self.list.iter_mut().find(|t| t.id == id)
    }

    pub fn find_mut(&mut self, matches: impl Fn(&V) -> bool) -> Option<&mut Tab<V>> {
        self.list.iter_mut().find(|t| t.view.as_ref().is_some_and(&matches))
    }

    pub fn open(&mut self, destination: Destination, activate: bool) -> TabId {
        let index = if self.list.is_empty() { 0 } else { self.active + 1 };
        self.insert(index, destination, String::new(), false, DEFAULT_ZOOM_MILLI, activate)
    }

    fn insert(&mut self, index: usize, destination: Destination, title: String, pinned: bool, zoom_milli: u16, activate: bool) -> TabId {
        let id = TabId(self.next);
        self.next += 1;
        // Pinned tabs stay together at the start of the strip.
        let first_unpinned = self.list.iter().take_while(|t| t.pinned).count();
        let index = if pinned { index.min(first_unpinned) } else { index.clamp(first_unpinned, self.list.len()) };
        let was_empty = self.list.is_empty();
        self.list.insert(index, Tab {
            id, destination, title, view: None, pinned, zoom_milli: zoom_milli.clamp(250, 5000), loading: false, navigating: false, playing: false,
            edited: false, crashed: false, blocked: 0, last_active: Instant::now(),
        });
        if activate {
            self.leave();
            self.active = index;
        } else if !was_empty && index <= self.active {
            self.active += 1;
        }
        id
    }

    /// Idle time counts from the moment a tab stops being the visible one.
    fn leave(&mut self) {
        if let Some(tab) = self.active_mut() {
            tab.last_active = Instant::now();
        }
    }

    pub fn activate(&mut self, id: TabId) {
        if let Some(index) = self.list.iter().position(|t| t.id == id) {
            self.leave();
            self.active = index;
        }
    }

    pub fn activate_index(&mut self, index: usize) {
        if let Some(id) = self.list.get(index).map(|t| t.id) {
            self.activate(id);
        }
    }

    /// Move the selection, wrapping at both ends.
    pub fn cycle(&mut self, forward: bool) {
        let n = self.list.len();
        if n > 0 {
            self.activate_index((self.active + if forward { 1 } else { n - 1 }) % n);
        }
    }

    pub fn close(&mut self, id: TabId) {
        let Some(index) = self.list.iter().position(|t| t.id == id) else { return };
        let tab = self.list.remove(index);
        if index < self.active || self.active >= self.list.len() {
            self.active = self.active.saturating_sub(1);
        }
        if !matches!(tab.destination, Destination::Page(Page::NewTab)) {
            self.closed.push(Closed { index, saved: save(&tab) });
            if self.closed.len() > MAX_CLOSED {
                self.closed.remove(0);
            }
        }
    }

    pub fn reopen(&mut self) -> Option<TabId> {
        let Closed { index, saved } = self.closed.pop()?;
        let destination = Destination::parse(&saved.address)?;
        Some(self.insert(index, destination, saved.title, saved.pinned, saved.zoom_milli, true))
    }

    pub fn toggle_pin(&mut self, id: TabId) {
        let Some(from) = self.list.iter().position(|t| t.id == id) else { return };
        let active = self.active().map(|t| t.id);
        let mut tab = self.list.remove(from);
        tab.pinned = !tab.pinned;
        let to = self.list.iter().take_while(|t| t.pinned).count();
        self.list.insert(to, tab);
        self.active = self.list.iter().position(|t| Some(t.id) == active).unwrap_or(0);
    }

    /// Background tabs whose engine view can be released without losing user work.
    pub fn idle(&self, now: Instant, limit: Duration) -> Vec<TabId> {
        self.idle_excluding(now, limit, &[])
    }

    /// A trusted browser operation (download, permission or dialog) can
    /// protect a background tab even when the tab itself is otherwise idle.
    pub fn idle_excluding(&self, now: Instant, limit: Duration, protected: &[TabId]) -> Vec<TabId> {
        self.list
            .iter()
            .enumerate()
            .filter(|(i, t)| {
                *i != self.active && t.view.is_some() && !t.pinned && !t.playing && !t.edited
                    && !t.loading && !t.navigating && !protected.contains(&t.id)
                    && now.saturating_duration_since(t.last_active) >= limit
            })
            .map(|(_, t)| t.id)
            .collect()
    }

    /// When more than `keep` background tabs hold a live engine view, the oldest ones that
    /// can be released without losing user work, oldest first. Each live page costs about
    /// 250 MB (29/12/2026, ten tabs in tools/top-sites); a released tab loads again when shown.
    pub fn beyond_live_budget(&self, keep: usize, protected: &[TabId]) -> Vec<TabId> {
        let live = self.list.iter().enumerate().filter(|(i, t)| *i != self.active && t.view.is_some()).count();
        let excess = live.saturating_sub(keep);
        if excess == 0 {
            return Vec::new();
        }
        let eligible = self.idle_excluding(Instant::now(), Duration::ZERO, protected);
        let mut oldest: Vec<_> = self.list.iter().filter(|t| eligible.contains(&t.id)).map(|t| (t.last_active, t.id)).collect();
        oldest.sort_by_key(|(at, _)| *at);
        oldest.into_iter().take(excess).map(|(_, id)| id).collect()
    }

    pub fn save(&self) -> SavedSession {
        SavedSession { tabs: self.list.iter().map(save).collect(), active: self.active }
    }

    /// Restored tabs start suspended; only the active one will be loaded.
    pub fn restore(&mut self, session: &SavedSession) {
        let mut active = None;
        for (i, tab) in session.tabs.iter().enumerate() {
            if let Some(destination) = Destination::parse(&tab.address) {
                let id = self.insert(self.list.len(), destination, tab.title.clone(), tab.pinned, tab.zoom_milli, false);
                if i == session.active {
                    active = Some(id);
                }
            }
        }
        if let Some(id) = active {
            self.activate(id);
        }
    }
}

fn save<V>(tab: &Tab<V>) -> SavedTab {
    SavedTab { address: tab.destination.address().to_owned(), title: tab.title.clone(), pinned: tab.pinned, zoom_milli: tab.zoom_milli }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn web(name: &str) -> Destination {
        Destination::parse(&format!("https://{name}.example/")).unwrap()
    }
    fn strip(tabs: &Tabs<()>) -> Vec<String> {
        tabs.iter().map(|t| t.label().trim_end_matches(".example").to_owned()).collect()
    }
    fn three() -> (Tabs<()>, [TabId; 3]) {
        let mut tabs = Tabs::default();
        let ids = ["a", "b", "c"].map(|n| tabs.open(web(n), true));
        (tabs, ids)
    }

    #[test]
    fn new_tab_opens_beside_the_active_one() {
        let (mut tabs, [a, ..]) = three();
        tabs.activate(a);
        tabs.open(web("d"), false);
        assert_eq!(strip(&tabs), ["a", "d", "b", "c"]);
        assert_eq!(tabs.active().unwrap().id, a);
    }

    #[test]
    fn closing_keeps_a_sensible_selection() {
        let (mut tabs, [a, b, c]) = three();
        tabs.activate(b);
        tabs.close(b);
        assert_eq!(tabs.active().unwrap().id, c);
        tabs.close(c);
        assert_eq!(tabs.active().unwrap().id, a);
        tabs.close(a);
        assert!(tabs.active().is_none());
    }

    #[test]
    fn closing_a_tab_on_the_left_keeps_the_active_tab() {
        let (mut tabs, [a, _, c]) = three();
        tabs.close(a);
        assert_eq!(tabs.active().unwrap().id, c);
    }

    #[test]
    fn last_closed_tab_reopens_in_place_even_from_empty() {
        let (mut tabs, [a, b, c]) = three();
        tabs.close(b);
        tabs.reopen().unwrap();
        assert_eq!(strip(&tabs), ["a", "b", "c"]);
        assert_eq!(tabs.active().unwrap().label(), "b.example");
        let b = tabs.active().unwrap().id;
        for id in [a, b, c] {
            tabs.close(id);
        }
        tabs.reopen().unwrap();
        assert_eq!(strip(&tabs), ["c"]);
        assert!(tabs.active().is_some());
    }

    #[test]
    fn cycling_wraps_both_ways() {
        let (mut tabs, [a, _, c]) = three();
        tabs.cycle(true);
        assert_eq!(tabs.active().unwrap().id, a);
        tabs.cycle(false);
        assert_eq!(tabs.active().unwrap().id, c);
    }

    #[test]
    fn pinned_tabs_lead_and_selection_follows() {
        let (mut tabs, [_, _, c]) = three();
        tabs.toggle_pin(c);
        assert_eq!(strip(&tabs), ["c", "a", "b"]);
        assert_eq!(tabs.active().unwrap().id, c);
        tabs.toggle_pin(c);
        assert_eq!(strip(&tabs), ["c", "a", "b"]);
    }

    #[test]
    fn only_safe_background_tabs_are_idle() {
        let mut tabs = Tabs::default();
        let ids: Vec<_> = (0..7).map(|i| tabs.open(web(&format!("t{i}")), true)).collect();
        for id in &ids {
            tabs.get_mut(*id).unwrap().view = Some(());
        }
        tabs.get_mut(ids[1]).unwrap().playing = true;
        tabs.get_mut(ids[2]).unwrap().edited = true;
        tabs.get_mut(ids[3]).unwrap().loading = true;
        tabs.get_mut(ids[4]).unwrap().view = None;
        tabs.get_mut(ids[5]).unwrap().pinned = true;
        let limit = Duration::from_secs(60);
        assert!(tabs.idle(Instant::now(), limit).is_empty());
        assert_eq!(tabs.idle(Instant::now() + limit, limit), [ids[0]]);
    }

    #[test]
    fn only_the_most_recent_background_tabs_stay_live() {
        let mut tabs = Tabs::default();
        let ids: Vec<_> = (0..6).map(|i| tabs.open(web(&format!("t{i}")), true)).collect();
        for (n, id) in ids.iter().enumerate() {
            let tab = tabs.get_mut(*id).unwrap();
            tab.view = Some(());
            tab.last_active = Instant::now() - Duration::from_secs(100 - n as u64);
        }
        tabs.get_mut(ids[0]).unwrap().edited = true;
        // Five live background tabs, two kept: the three oldest go, except the edited one.
        assert_eq!(tabs.beyond_live_budget(2, &[]), [ids[1], ids[2], ids[3]]);
        assert_eq!(tabs.beyond_live_budget(2, &[ids[2]]), [ids[1], ids[3], ids[4]]);
        assert!(tabs.beyond_live_budget(5, &[]).is_empty());
    }

    #[test]
    fn renderer_url_change_preserves_edits_in_same_live_view() {
        let (mut tabs, [a, b, c]) = three();
        for id in [a, b, c] {
            tabs.get_mut(id).unwrap().view = Some(());
        }
        let changed = url::Url::parse("https://a.example/#draft").unwrap();
        let editing = tabs.get_mut(a).unwrap();
        editing.edited = true;
        editing.report_url(changed.clone());
        assert_eq!(editing.destination, Destination::Web(changed));
        assert!(editing.edited, "a renderer URL notification is not proof a draft was discarded");
        assert_eq!(tabs.idle(Instant::now(), Duration::ZERO), [b]);
    }

    #[test]
    fn renderer_url_change_does_not_protect_an_unedited_tab() {
        let (mut tabs, [a, b, _]) = three();
        let tab = tabs.get_mut(a).unwrap();
        tab.view = Some(());
        tab.report_url(url::Url::parse("https://a.example/next").unwrap());
        assert!(!tab.edited);
        assert!(tabs.idle(Instant::now(), Duration::ZERO).contains(&a));
        assert!(!tabs.idle(Instant::now(), Duration::ZERO).contains(&b));
    }

    #[test]
    fn still_navigating_background_tab_is_not_idle() {
        let (mut tabs, [a, b, c]) = three();
        for id in [a, b, c] {
            tabs.get_mut(id).unwrap().view = Some(());
        }
        tabs.get_mut(b).unwrap().navigating = true;
        assert_eq!(tabs.idle(Instant::now(), Duration::ZERO), [a]);
    }

    #[test]
    fn manual_or_timed_suspension_respects_browser_owned_operations() {
        let (mut tabs, [a, b, c]) = three();
        for id in [a, b, c] {
            tabs.get_mut(id).unwrap().view = Some(());
        }
        let now = Instant::now() + Duration::from_secs(60);
        for limit in [Duration::ZERO, Duration::from_secs(30)] {
            assert_eq!(tabs.idle_excluding(now, limit, &[a]), [b]);
            assert!(tabs.idle_excluding(now, limit, &[a,b]).is_empty());
        }
    }

    #[test]
    fn saved_zoom_survives_restore_suspend_and_reopen() {
        let session: SavedSession = serde_json::from_value(serde_json::json!({
            "tabs": [
                {"address": "https://a.example/", "title": "", "pinned": false, "zoom_milli": 1331},
                {"address": "https://b.example/", "title": "", "pinned": false}
            ],
            "active": 0
        })).unwrap();
        let mut tabs: Tabs<()> = Tabs::default();
        tabs.restore(&session);
        let a = tabs.active().unwrap().id;
        tabs.get_mut(a).unwrap().view = Some(());
        tabs.activate_index(1);
        tabs.get_mut(a).unwrap().view.take();
        tabs.activate(a);
        let snapshot = serde_json::to_value(tabs.save()).unwrap();
        assert_eq!(snapshot["tabs"][0]["zoom_milli"], 1331);
        assert_eq!(snapshot["tabs"][1]["zoom_milli"], 1000);
        tabs.close(a);
        tabs.reopen().unwrap();
        let snapshot = serde_json::to_value(tabs.save()).unwrap();
        assert_eq!(snapshot["tabs"][0]["zoom_milli"], 1331);
    }

    #[test]
    fn restored_zoom_is_bounded() {
        let session: SavedSession = serde_json::from_value(serde_json::json!({
            "tabs": [
                {"address": "https://a.example/", "title": "", "pinned": false, "zoom_milli": 0},
                {"address": "https://b.example/", "title": "", "pinned": false, "zoom_milli": 6000}
            ], "active": 0
        })).unwrap();
        let mut tabs: Tabs<()> = Tabs::default();
        tabs.restore(&session);
        let snapshot = serde_json::to_value(tabs.save()).unwrap();
        assert_eq!(snapshot["tabs"][0]["zoom_milli"], 250);
        assert_eq!(snapshot["tabs"][1]["zoom_milli"], 5000);
    }

    #[test]
    fn session_round_trips_and_skips_invalid_entries() {
        let (mut tabs, [_, b, _]) = three();
        tabs.activate(b);
        let mut saved = tabs.save();
        let mut copy: Tabs<()> = Tabs::default();
        copy.restore(&saved);
        assert_eq!(copy.save(), saved);
        assert!(copy.iter().all(|t| t.is_suspended()));

        saved.tabs[0].address = "javascript:alert(1)".into();
        let mut copy: Tabs<()> = Tabs::default();
        copy.restore(&saved);
        assert_eq!(strip(&copy), ["b", "c"]);
        assert_eq!(copy.active().unwrap().label(), "b.example");
    }
}
