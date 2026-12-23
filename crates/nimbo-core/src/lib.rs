//! Offline laboratory model. No network, renderer, credentials or persistent storage.
#![forbid(unsafe_code)]

pub mod desktop;
pub mod dom;
pub mod raster;
pub mod style;
pub mod layout;
pub mod font;
pub mod worker;

use std::fmt;

pub const MAX_TABS: usize = 256;
pub const MAX_HISTORY: usize = 128;
pub const MAX_GROUP_BYTES: usize = 48;
pub const MAX_REDIRECTS: u8 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TabId(u64);

impl TabId {
    pub fn get(self) -> u64 {
        self.0
    }
}

/// Identifier local to a Session. Never reused within that session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NavigationId(u64);

impl NavigationId {
    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingNavigation {
    id: NavigationId,
    target: Page,
    redirects: u8,
}

impl PendingNavigation {
    pub fn id(&self) -> NavigationId {
        self.id
    }

    pub fn target(&self) -> &Page {
        &self.target
    }

    pub fn redirects(&self) -> u8 {
        self.redirects
    }
}

/// Only synthetic local documents are accepted in this prototype.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Page {
    NewTab,
    Fixture(String),
}

impl Page {
    fn validate(&self) -> Result<(), CoreError> {
        match self {
            Self::NewTab => Ok(()),
            Self::Fixture(name)
                if !name.is_empty()
                    && name.len() <= 128
                    && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') =>
            {
                Ok(())
            }
            Self::Fixture(_) => Err(CoreError::InvalidFixture),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Activity {
    pub audio: bool,
    pub call: bool,
    pub download: bool,
    pub unsaved_form: bool,
}

impl Activity {
    pub fn protected(self) -> bool {
        self.audio || self.call || self.download || self.unsaved_form
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    UnknownTab,
    InvalidFixture,
    InvalidGroupName,
    TabLimit,
    IdExhausted,
    StaleNavigation,
    RedirectLimit,
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

fn validate_group_name(name: &str) -> Result<&str, CoreError> {
    let name = name.trim();
    if name.is_empty() || name.len() > MAX_GROUP_BYTES || name.chars().any(char::is_control) {
        return Err(CoreError::InvalidGroupName);
    }
    Ok(name)
}


impl std::error::Error for CoreError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    id: TabId,
    history: Vec<Page>,
    cursor: usize,
    pinned: bool,
    group: Option<String>,
    activity: Activity,
    pending: Option<PendingNavigation>,
}

impl Tab {
    fn new(id: TabId, page: Page) -> Self {
        Self {
            id,
            history: vec![page],
            cursor: 0,
            pinned: false,
            group: None,
            activity: Activity::default(),
            pending: None,
        }
    }

    pub fn id(&self) -> TabId {
        self.id
    }

    pub fn page(&self) -> &Page {
        &self.history[self.cursor]
    }

    pub fn pending_navigation(&self) -> Option<&PendingNavigation> {
        self.pending.as_ref()
    }

    pub fn pinned(&self) -> bool {
        self.pinned
    }

    pub fn group(&self) -> Option<&str> { self.group.as_deref() }

    pub fn activity(&self) -> Activity {
        self.activity
    }

    pub fn can_go_back(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.cursor + 1 < self.history.len()
    }

    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    /// Committed pages in order; the flag marks the entry at the current cursor.
    pub fn history_entries(&self) -> impl Iterator<Item = (&Page, bool)> + '_ {
        self.history.iter().enumerate().map(move |(index, page)| (page, index == self.cursor))
    }

    fn commit(&mut self, page: Page) {
        self.pending = None;
        self.history.truncate(self.cursor + 1);
        self.history.push(page);
        if self.history.len() > MAX_HISTORY {
            self.history.remove(0);
        }
        self.cursor = self.history.len() - 1;
    }
}

#[derive(Debug)]
struct ClosedTab {
    group: Option<String>,
    history: Vec<Page>,
    cursor: usize,
}

/// In-memory window model for a single logical context.
/// The caller must provide real profile/origin isolation in later phases.
#[derive(Debug)]
pub struct Session {
    tabs: Vec<Tab>,
    active: Option<TabId>,
    next_id: u64,
    next_navigation_id: u64,
    last_closed: Option<ClosedTab>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            active: None,
            next_id: 1,
            next_navigation_id: 1,
            last_closed: None,
        }
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn active(&self) -> Option<TabId> {
        self.active
    }

    pub fn tab(&self, id: TabId) -> Result<&Tab, CoreError> {
        self.tabs.iter().find(|tab| tab.id == id).ok_or(CoreError::UnknownTab)
    }

    fn tab_mut(&mut self, id: TabId) -> Result<&mut Tab, CoreError> {
        self.tabs.iter_mut().find(|tab| tab.id == id).ok_or(CoreError::UnknownTab)
    }

    pub fn open(&mut self, page: Page) -> Result<TabId, CoreError> {
        page.validate()?;
        if self.tabs.len() >= MAX_TABS {
            return Err(CoreError::TabLimit);
        }
        let id = TabId(self.next_id);
        self.next_id = self.next_id.checked_add(1).ok_or(CoreError::IdExhausted)?;
        self.tabs.push(Tab::new(id, page));
        self.active = Some(id);
        Ok(id)
    }

    pub fn activate(&mut self, id: TabId) -> Result<(), CoreError> {
        self.tab(id)?;
        self.active = Some(id);
        Ok(())
    }

    /// Move a tab to the end of its destination group while preserving its identity.
    pub fn assign_group(&mut self, id: TabId, name: Option<&str>) -> Result<(), CoreError> {
        let name = name.map(validate_group_name).transpose()?;
        let index = self.tabs.iter().position(|tab| tab.id == id).ok_or(CoreError::UnknownTab)?;
        if self.tabs[index].group() == name { return Ok(()); }

        let mut tab = self.tabs.remove(index);
        let insert_at = name.and_then(|name| self.group_end(name))
            .or_else(|| tab.group().and_then(|name| self.group_end(name)))
            .unwrap_or(index);
        tab.group = name.map(str::to_owned);
        self.tabs.insert(insert_at, tab);
        Ok(())
    }

    fn group_end(&self, name: &str) -> Option<usize> {
        self.tabs.iter().rposition(|tab| tab.group() == Some(name)).map(|index| index + 1)
    }

    /// Closing the active tab selects its right neighbor or the last remaining tab.
    /// Returns an error without modifying the session if the id is unknown.
    pub fn close(&mut self, id: TabId) -> Result<(), CoreError> {
        let index = self.tabs.iter().position(|tab| tab.id == id).ok_or(CoreError::UnknownTab)?;
        let closed = self.tabs.remove(index);
        self.last_closed = Some(ClosedTab { group: closed.group, history: closed.history, cursor: closed.cursor });
        if self.active == Some(id) {
            self.active = self.tabs.get(index).or_else(|| self.tabs.last()).map(Tab::id);
        }
        Ok(())
    }

    pub fn can_reopen_last_closed(&self) -> bool {
        self.last_closed.is_some() && self.tabs.len() < MAX_TABS && self.next_id < u64::MAX
    }

    /// Restore committed history, without reusing the closed tab's identity or live state.
    pub fn reopen_last_closed(&mut self) -> Result<Option<TabId>, CoreError> {
        if self.last_closed.is_none() {
            return Ok(None);
        }
        if self.tabs.len() >= MAX_TABS {
            return Err(CoreError::TabLimit);
        }
        let id = TabId(self.next_id);
        self.next_id = self.next_id.checked_add(1).ok_or(CoreError::IdExhausted)?;
        let closed = self.last_closed.take().expect("closed history checked above");
        let insert_at = closed.group.as_deref().and_then(|name| self.group_end(name))
            .unwrap_or(self.tabs.len());
        self.tabs.insert(insert_at, Tab {
            id,
            history: closed.history,
            cursor: closed.cursor,
            pinned: false,
            group: closed.group,
            activity: Activity::default(),
            pending: None,
        });
        self.active = Some(id);
        Ok(Some(id))
    }

    /// Start a local navigation; replaces any earlier pending request on the tab.
    /// The committed page and history remain unchanged until finish_navigation.
    pub fn start_navigation(&mut self, id: TabId, target: Page) -> Result<NavigationId, CoreError> {
        target.validate()?;
        self.tab(id)?;
        let navigation = NavigationId(self.next_navigation_id);
        self.next_navigation_id = self.next_navigation_id.checked_add(1).ok_or(CoreError::IdExhausted)?;
        self.tab_mut(id)?.pending = Some(PendingNavigation {
            id: navigation,
            target,
            redirects: 0,
        });
        Ok(navigation)
    }

    /// Update a pending target without adding history entries.
    pub fn redirect_navigation(
        &mut self,
        id: TabId,
        navigation: NavigationId,
        target: Page,
    ) -> Result<(), CoreError> {
        target.validate()?;
        let tab = self.tab_mut(id)?;
        let pending = tab.pending.as_mut().filter(|p| p.id == navigation).ok_or(CoreError::StaleNavigation)?;
        if pending.redirects >= MAX_REDIRECTS {
            return Err(CoreError::RedirectLimit);
        }
        pending.redirects += 1;
        pending.target = target;
        Ok(())
    }

    /// Accept only the currently pending request for this tab.
    pub fn finish_navigation(&mut self, id: TabId, navigation: NavigationId) -> Result<(), CoreError> {
        let tab = self.tab_mut(id)?;
        let target = tab.pending.as_ref().filter(|p| p.id == navigation).ok_or(CoreError::StaleNavigation)?.target.clone();
        tab.commit(target);
        Ok(())
    }

    /// Cancel without mutating the committed page or history.
    pub fn cancel_navigation(&mut self, id: TabId, navigation: NavigationId) -> Result<(), CoreError> {
        let tab = self.tab_mut(id)?;
        if tab.pending.as_ref().map(|p| p.id) != Some(navigation) {
            return Err(CoreError::StaleNavigation);
        }
        tab.pending = None;
        Ok(())
    }

    /// Commit a local synthetic navigation immediately, superseding pending work.
    /// This helper is for fixtures, not a network or security boundary.
    pub fn commit(&mut self, id: TabId, page: Page) -> Result<(), CoreError> {
        page.validate()?;
        self.tab_mut(id)?.commit(page);
        Ok(())
    }

    /// Drop other committed entries without changing the current page or pending navigation.
    pub fn clear_tab_history(&mut self, id: TabId) -> Result<(), CoreError> {
        let tab = self.tab_mut(id)?;
        tab.history.swap(0, tab.cursor);
        tab.history.truncate(1);
        tab.cursor = 0;
        Ok(())
    }

    pub fn back(&mut self, id: TabId) -> Result<bool, CoreError> {
        let tab = self.tab_mut(id)?;
        if !tab.can_go_back() {
            return Ok(false);
        }
        tab.pending = None;
        tab.cursor -= 1;
        Ok(true)
    }

    pub fn forward(&mut self, id: TabId) -> Result<bool, CoreError> {
        let tab = self.tab_mut(id)?;
        if !tab.can_go_forward() {
            return Ok(false);
        }
        tab.pending = None;
        tab.cursor += 1;
        Ok(true)
    }

    /// Pin state only; visual ordering is deliberately not implemented yet.
    pub fn set_pinned(&mut self, id: TabId, pinned: bool) -> Result<(), CoreError> {
        self.tab_mut(id)?.pinned = pinned;
        Ok(())
    }

    pub fn set_activity(&mut self, id: TabId, activity: Activity) -> Result<(), CoreError> {
        self.tab_mut(id)?.activity = activity;
        Ok(())
    }

    /// Preliminary conservative eligibility rule, not a real memory-discard operation.
    pub fn eligible_for_discard(&self, id: TabId) -> Result<bool, CoreError> {
        let tab = self.tab(id)?;
        Ok(self.active != Some(id) && !tab.pinned && !tab.activity.protected() && tab.pending.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Page {
        Page::Fixture(name.into())
    }

    #[test]
    fn new_session_is_empty() {
        let s = Session::new();
        assert!(s.tabs().is_empty());
        assert_eq!(s.active(), None);
    }

    #[test]
    fn opens_and_activates_distinct_tabs() {
        let mut s = Session::new();
        let a = s.open(Page::NewTab).unwrap();
        let b = s.open(fixture("docs")).unwrap();
        assert_ne!(a, b);
        assert_eq!(s.active(), Some(b));
        s.activate(a).unwrap();
        assert_eq!(s.active(), Some(a));
        assert_eq!(s.tab(b).unwrap().page(), &fixture("docs"));
    }

    #[test]
    fn closing_inactive_tab_keeps_selection() {
        let mut s = Session::new();
        let a = s.open(Page::NewTab).unwrap();
        let b = s.open(Page::NewTab).unwrap();
        s.close(a).unwrap();
        assert_eq!(s.active(), Some(b));
    }

    #[test]
    fn closing_active_selects_neighbor_then_last() {
        let mut s = Session::new();
        let a = s.open(Page::NewTab).unwrap();
        let b = s.open(Page::NewTab).unwrap();
        let c = s.open(Page::NewTab).unwrap();
        s.activate(b).unwrap();
        s.close(b).unwrap();
        assert_eq!(s.active(), Some(c));
        s.close(c).unwrap();
        assert_eq!(s.active(), Some(a));
        s.close(a).unwrap();
        assert_eq!(s.active(), None);
    }

    #[test]
    fn closed_ids_are_not_reused() {
        let mut s = Session::new();
        let old = s.open(Page::NewTab).unwrap();
        s.close(old).unwrap();
        let new = s.open(Page::NewTab).unwrap();
        assert_ne!(old, new);
        assert_eq!(s.activate(old), Err(CoreError::UnknownTab));
        assert_eq!(s.active(), Some(new));
    }

    #[test]
    fn back_and_forward_follow_committed_history() {
        let mut s = Session::new();
        let id = s.open(fixture("a")).unwrap();
        assert!(!s.back(id).unwrap());
        s.commit(id, fixture("b")).unwrap();
        assert!(s.back(id).unwrap());
        assert_eq!(s.tab(id).unwrap().page(), &fixture("a"));
        assert!(s.forward(id).unwrap());
        assert_eq!(s.tab(id).unwrap().page(), &fixture("b"));
        assert!(!s.forward(id).unwrap());
    }

    #[test]
    fn new_commit_after_back_truncates_forward_history() {
        let mut s = Session::new();
        let id = s.open(fixture("a")).unwrap();
        s.commit(id, fixture("b")).unwrap();
        s.back(id).unwrap();
        s.commit(id, fixture("c")).unwrap();
        assert!(!s.forward(id).unwrap());
        assert_eq!(s.tab(id).unwrap().history_len(), 2);
        assert_eq!(s.tab(id).unwrap().page(), &fixture("c"));
    }

    #[test]
    fn history_is_bounded() {
        let mut s = Session::new();
        let id = s.open(Page::NewTab).unwrap();
        for i in 0..MAX_HISTORY + 5 {
            s.commit(id, fixture(&format!("p{i}"))).unwrap();
        }
        assert_eq!(s.tab(id).unwrap().history_len(), MAX_HISTORY);
        for _ in 1..MAX_HISTORY {
            assert!(s.back(id).unwrap());
        }
        assert!(!s.back(id).unwrap());
    }

    #[test]
    fn invalid_fixture_does_not_mutate_history_or_selection() {
        let mut s = Session::new();
        let id = s.open(Page::NewTab).unwrap();
        assert_eq!(s.open(fixture("https://example.invalid")), Err(CoreError::InvalidFixture));
        assert_eq!(s.commit(id, fixture("")), Err(CoreError::InvalidFixture));
        assert_eq!(s.commit(id, fixture(&"a".repeat(129))), Err(CoreError::InvalidFixture));
        assert_eq!(s.active(), Some(id));
        assert_eq!(s.tab(id).unwrap().page(), &Page::NewTab);
        assert_eq!(s.tab(id).unwrap().history_len(), 1);
    }

    #[test]
    fn tab_limit_is_enforced() {
        let mut s = Session::new();
        for _ in 0..MAX_TABS {
            s.open(Page::NewTab).unwrap();
        }
        let active = s.active();
        assert_eq!(s.open(Page::NewTab), Err(CoreError::TabLimit));
        assert_eq!(s.tabs().len(), MAX_TABS);
        assert_eq!(s.active(), active);
    }

    #[test]
    fn active_and_pinned_tabs_are_not_discard_candidates() {
        let mut s = Session::new();
        let a = s.open(Page::NewTab).unwrap();
        let b = s.open(Page::NewTab).unwrap();
        assert!(s.eligible_for_discard(a).unwrap());
        assert!(!s.eligible_for_discard(b).unwrap());
        s.set_pinned(a, true).unwrap();
        assert!(!s.eligible_for_discard(a).unwrap());
    }

    #[test]
    fn each_protected_activity_prevents_eligibility() {
        let mut s = Session::new();
        let a = s.open(Page::NewTab).unwrap();
        s.open(Page::NewTab).unwrap();
        let activities = [
            Activity { audio: true, ..Activity::default() },
            Activity { call: true, ..Activity::default() },
            Activity { download: true, ..Activity::default() },
            Activity { unsaved_form: true, ..Activity::default() },
        ];
        for activity in activities {
            s.set_activity(a, activity).unwrap();
            assert!(!s.eligible_for_discard(a).unwrap());
        }
        s.set_activity(a, Activity::default()).unwrap();
        assert!(s.eligible_for_discard(a).unwrap());
    }

    #[test]
    fn separate_session_instances_do_not_share_state() {
        let mut a = Session::new();
        let mut b = Session::new();
        let x = a.open(fixture("one")).unwrap();
        let y = b.open(fixture("two")).unwrap();
        a.commit(x, fixture("three")).unwrap();
        assert_eq!(b.tab(y).unwrap().page(), &fixture("two"));
    }

    #[test]
    fn navigation_only_commits_on_finish() {
        let mut s = Session::new();
        let id = s.open(fixture("old")).unwrap();
        let n = s.start_navigation(id, fixture("next")).unwrap();
        let tab = s.tab(id).unwrap();
        assert_eq!(tab.page(), &fixture("old"));
        assert_eq!(tab.history_len(), 1);
        assert_eq!(tab.pending_navigation().unwrap().target(), &fixture("next"));
        s.finish_navigation(id, n).unwrap();
        assert_eq!(s.tab(id).unwrap().page(), &fixture("next"));
        assert_eq!(s.tab(id).unwrap().history_len(), 2);
        assert!(s.tab(id).unwrap().pending_navigation().is_none());
        assert_eq!(s.finish_navigation(id, n), Err(CoreError::StaleNavigation));
    }

    #[test]
    fn redirect_records_only_final_target() {
        let mut s = Session::new();
        let id = s.open(Page::NewTab).unwrap();
        let n = s.start_navigation(id, fixture("first")).unwrap();
        s.redirect_navigation(id, n, fixture("second")).unwrap();
        s.redirect_navigation(id, n, fixture("final")).unwrap();
        assert_eq!(s.tab(id).unwrap().pending_navigation().unwrap().redirects(), 2);
        s.finish_navigation(id, n).unwrap();
        assert_eq!(s.tab(id).unwrap().history_len(), 2);
        assert_eq!(s.tab(id).unwrap().page(), &fixture("final"));
        s.back(id).unwrap();
        assert_eq!(s.tab(id).unwrap().page(), &Page::NewTab);
    }

    #[test]
    fn cancellation_preserves_forward_history() {
        let mut s = Session::new();
        let id = s.open(fixture("a")).unwrap();
        s.commit(id, fixture("b")).unwrap();
        s.back(id).unwrap();
        let n = s.start_navigation(id, fixture("c")).unwrap();
        s.cancel_navigation(id, n).unwrap();
        assert!(s.forward(id).unwrap());
        assert_eq!(s.tab(id).unwrap().page(), &fixture("b"));
        assert_eq!(s.finish_navigation(id, n), Err(CoreError::StaleNavigation));
    }

    #[test]
    fn superseded_navigation_cannot_mutate_new_request() {
        let mut s = Session::new();
        let id = s.open(Page::NewTab).unwrap();
        let old = s.start_navigation(id, fixture("old")).unwrap();
        let new = s.start_navigation(id, fixture("new")).unwrap();
        assert_ne!(old, new);
        assert_eq!(s.finish_navigation(id, old), Err(CoreError::StaleNavigation));
        assert_eq!(s.cancel_navigation(id, old), Err(CoreError::StaleNavigation));
        assert_eq!(s.redirect_navigation(id, old, fixture("wrong")), Err(CoreError::StaleNavigation));
        s.finish_navigation(id, new).unwrap();
        assert_eq!(s.tab(id).unwrap().page(), &fixture("new"));
    }

    #[test]
    fn navigation_ids_do_not_apply_to_other_tabs() {
        let mut s = Session::new();
        let a = s.open(Page::NewTab).unwrap();
        let b = s.open(Page::NewTab).unwrap();
        let n = s.start_navigation(a, fixture("one")).unwrap();
        let m = s.start_navigation(b, fixture("two")).unwrap();
        assert_ne!(n, m);
        assert_eq!(s.finish_navigation(b, n), Err(CoreError::StaleNavigation));
        s.finish_navigation(b, m).unwrap();
        assert_eq!(s.tab(a).unwrap().pending_navigation().unwrap().id(), n);
    }

    #[test]
    fn redirect_limit_preserves_last_valid_target() {
        let mut s = Session::new();
        let id = s.open(Page::NewTab).unwrap();
        let n = s.start_navigation(id, fixture("initial")).unwrap();
        for i in 0..MAX_REDIRECTS {
            s.redirect_navigation(id, n, fixture(&format!("r{i}"))).unwrap();
        }
        let last = fixture(&format!("r{}", MAX_REDIRECTS - 1));
        assert_eq!(s.redirect_navigation(id, n, fixture("extra")), Err(CoreError::RedirectLimit));
        assert_eq!(s.tab(id).unwrap().pending_navigation().unwrap().target(), &last);
        s.cancel_navigation(id, n).unwrap();
        assert_eq!(s.tab(id).unwrap().page(), &Page::NewTab);
    }

    #[test]
    fn invalid_navigation_does_not_replace_valid_pending_target() {
        let mut s = Session::new();
        let id = s.open(Page::NewTab).unwrap();
        let n = s.start_navigation(id, fixture("valid")).unwrap();
        assert_eq!(s.start_navigation(id, fixture("https://example.invalid")), Err(CoreError::InvalidFixture));
        assert_eq!(s.redirect_navigation(id, n, fixture("")), Err(CoreError::InvalidFixture));
        s.finish_navigation(id, n).unwrap();
        assert_eq!(s.tab(id).unwrap().page(), &fixture("valid"));
    }

    #[test]
    fn history_movement_supersedes_pending_navigation() {
        let mut s = Session::new();
        let id = s.open(fixture("a")).unwrap();
        s.commit(id, fixture("b")).unwrap();
        let n = s.start_navigation(id, fixture("c")).unwrap();
        assert!(s.back(id).unwrap());
        assert_eq!(s.finish_navigation(id, n), Err(CoreError::StaleNavigation));
        assert_eq!(s.tab(id).unwrap().page(), &fixture("a"));
        let m = s.start_navigation(id, fixture("d")).unwrap();
        assert!(s.forward(id).unwrap());
        assert_eq!(s.finish_navigation(id, m), Err(CoreError::StaleNavigation));
    }

    #[test]
    fn closing_tab_rejects_late_completion() {
        let mut s = Session::new();
        let id = s.open(Page::NewTab).unwrap();
        let n = s.start_navigation(id, fixture("a")).unwrap();
        s.close(id).unwrap();
        assert_eq!(s.finish_navigation(id, n), Err(CoreError::UnknownTab));
    }

    #[test]
    fn pending_navigation_prevents_discard_eligibility() {
        let mut s = Session::new();
        let id = s.open(Page::NewTab).unwrap();
        s.open(Page::NewTab).unwrap();
        let n = s.start_navigation(id, fixture("loading")).unwrap();
        assert!(!s.eligible_for_discard(id).unwrap());
        s.cancel_navigation(id, n).unwrap();
        assert!(s.eligible_for_discard(id).unwrap());
    }
}

#[cfg(test)]
mod reopen_tests {
    use super::*;

    #[test]
    fn restores_only_committed_history_under_a_new_identity() {
        let mut s = Session::new();
        let other = s.open(Page::NewTab).unwrap();
        let tab = s.open(Page::Fixture("documents".into())).unwrap();
        let nav = s.start_navigation(tab, Page::Fixture("about".into())).unwrap();
        s.finish_navigation(tab, nav).unwrap();
        assert!(s.back(tab).unwrap());
        let pending = s.start_navigation(tab, Page::Fixture("pending".into())).unwrap();
        s.set_activity(tab, Activity { audio: true, ..Activity::default() }).unwrap();
        s.close(tab).unwrap();
        assert_eq!(s.active(), Some(other));
        let restored = s.reopen_last_closed().unwrap().unwrap();
        assert_ne!(restored, tab);
        assert_eq!(s.active(), Some(restored));
        assert_eq!(s.tab(restored).unwrap().page(), &Page::Fixture("documents".into()));
        assert!(s.tab(restored).unwrap().pending_navigation().is_none());
        assert_eq!(s.tab(restored).unwrap().activity(), Activity::default());
        assert_eq!(s.finish_navigation(tab, pending), Err(CoreError::UnknownTab));
        assert!(s.forward(restored).unwrap());
        assert_eq!(s.tab(restored).unwrap().page(), &Page::Fixture("about".into()));
        assert_eq!(s.tab(other).unwrap().page(), &Page::NewTab);
        assert_eq!(s.reopen_last_closed().unwrap(), None);
    }

    #[test]
    fn latest_closed_replaces_the_older_slot_and_stays_in_its_session() {
        let mut s = Session::new();
        assert_eq!(s.reopen_last_closed().unwrap(), None);
        let a = s.open(Page::Fixture("a".into())).unwrap();
        let b = s.open(Page::Fixture("b".into())).unwrap();
        s.close(a).unwrap();
        s.close(b).unwrap();
        assert_eq!(Session::new().reopen_last_closed().unwrap(), None);
        let restored = s.reopen_last_closed().unwrap().unwrap();
        assert_eq!(s.tab(restored).unwrap().page(), &Page::Fixture("b".into()));
        assert_eq!(s.reopen_last_closed().unwrap(), None);
    }

    #[test]
    fn tab_limit_does_not_consume_the_pending_reopen() {
        let mut s = Session::new();
        let closed = s.open(Page::Fixture("documents".into())).unwrap();
        s.close(closed).unwrap();
        for _ in 0..MAX_TABS {
            s.open(Page::NewTab).unwrap();
        }
        let active = s.active();
        assert_eq!(s.reopen_last_closed(), Err(CoreError::TabLimit));
        assert_eq!(s.active(), active);
        assert_eq!(s.tabs().len(), MAX_TABS);
        assert_eq!(s.last_closed.as_ref().unwrap().history, [Page::Fixture("documents".into())]);
    }
}

#[cfg(test)]
mod group_tests {
    use super::*;

    #[test]
    fn moving_ungrouping_and_reopening_keep_groups_contiguous() {
        let mut session = Session::new();
        let first = session.open(Page::NewTab).unwrap();
        let neighbor = session.open(Page::NewTab).unwrap();
        let middle = session.open(Page::NewTab).unwrap();
        let last = session.open(Page::NewTab).unwrap();
        session.assign_group(first, Some("Research")).unwrap();
        session.assign_group(middle, Some("Research")).unwrap();
        session.assign_group(last, Some("Research")).unwrap();
        let ids = |session: &Session| session.tabs().iter().map(Tab::id).collect::<Vec<_>>();
        assert_eq!(ids(&session), [first, middle, last, neighbor]);
        session.activate(middle).unwrap();
        session.assign_group(middle, None).unwrap();
        assert_eq!(ids(&session), [first, last, middle, neighbor]);
        assert_eq!(session.active(), Some(middle));
        session.close(first).unwrap();
        let reopened = session.reopen_last_closed().unwrap().unwrap();
        assert_eq!(session.tab(reopened).unwrap().group(), Some("Research"));
        assert_eq!(ids(&session), [last, reopened, middle, neighbor]);
        assert_eq!(session.assign_group(middle, Some("bad\0group")), Err(CoreError::InvalidGroupName));
        assert_eq!(ids(&session), [last, reopened, middle, neighbor]);
    }
}
