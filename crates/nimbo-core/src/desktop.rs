//! Platform-independent command model for the offline desktop prototype.
use crate::{CoreError, Page, Session};

mod snapshot;
pub use snapshot::{SnapshotError, MAX_SNAPSHOT_BYTES};

#[derive(Debug, Clone, Copy)]
pub enum LocalDestination {
    NewTab,
    Documents,
    About,
}

impl LocalDestination {
    const ALL: [Self; 3] = [Self::NewTab, Self::Documents, Self::About];

    fn slot(self) -> usize {
        match self {
            Self::NewTab => 0,
            Self::Documents => 1,
            Self::About => 2,
        }
    }

    pub fn address(self) -> &'static str {
        match self {
            Self::NewTab => "nimbo://newtab",
            Self::Documents => "nimbo://documents",
            Self::About => "nimbo://about",
        }
    }

    pub fn from_address(input: &str) -> Option<Self> {
        match input {
            "nimbo://newtab" => Some(Self::NewTab),
            "nimbo://documents" => Some(Self::Documents),
            "nimbo://about" => Some(Self::About),
            _ => None,
        }
    }

    fn page(self) -> Page {
        match self {
            Self::NewTab => Page::NewTab,
            Self::Documents => Page::Fixture("documents".into()),
            Self::About => Page::Fixture("about".into()),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Command {
    NewTab,
    CloseTab,
    ReopenTab,
    Select(usize),
    CycleTab { backwards: bool },
    Back,
    Forward,
    ClearHistory,
    Navigate(LocalDestination),
    MarkCurrent,
    Unmark(LocalDestination),
    OpenMark(LocalDestination),
    Documents,
    About,
}

pub struct DesktopModel {
    session: Session,
    favorites: [bool; 3],
}

impl DesktopModel {
    pub fn new() -> Result<Self, CoreError> {
        let mut session = Session::new();
        session.open(Page::NewTab)?;
        Ok(Self { session, favorites: [false; 3] })
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn favorites(&self) -> impl Iterator<Item = LocalDestination> + '_ {
        LocalDestination::ALL.into_iter().filter(|page| self.favorites[page.slot()])
    }

    pub fn execute(&mut self, command: Command) -> Result<(), CoreError> {
        if let Command::NewTab = command {
            self.session.open(Page::NewTab)?;
            return Ok(());
        }
        if let Command::ReopenTab = command {
            self.session.reopen_last_closed()?;
            return Ok(());
        }
        if let Command::Select(index) = command {
            let id = self.session.tabs().get(index).ok_or(CoreError::UnknownTab)?.id();
            return self.session.activate(id);
        }
        let id = self.session.active().ok_or(CoreError::UnknownTab)?;
        match command {
            Command::CloseTab => {
                self.session.close(id)?;
                if self.session.tabs().is_empty() {
                    self.session.open(Page::NewTab)?;
                }
            }
            Command::Back => { self.session.back(id)?; }
            Command::Forward => { self.session.forward(id)?; }
            Command::ClearHistory => self.session.clear_tab_history(id)?,
            Command::Documents => return self.execute(Command::Navigate(LocalDestination::Documents)),
            Command::About => return self.execute(Command::Navigate(LocalDestination::About)),
            Command::MarkCurrent => {
                if let Some(page) = self.active_page().map(address).and_then(LocalDestination::from_address) {
                    self.favorites[page.slot()] = true;
                }
            }
            Command::Unmark(page) => self.favorites[page.slot()] = false,
            Command::OpenMark(page) => {
                if self.favorites[page.slot()] {
                    return self.execute(Command::Navigate(page));
                }
            }
            Command::Navigate(destination) => {
                let page = destination.page();
                if self.session.tab(id)?.page() != &page {
                    let nav = self.session.start_navigation(id, page)?;
                    self.session.finish_navigation(id, nav)?;
                }
            }
            Command::CycleTab { backwards } => {
                let index = self.selected_index().ok_or(CoreError::UnknownTab)?;
                let count = self.session.tabs().len();
                let target = if backwards {
                    if index == 0 { count - 1 } else { index - 1 }
                } else {
                    (index + 1) % count
                };
                return self.execute(Command::Select(target));
            }
            Command::NewTab | Command::ReopenTab | Command::Select(_) => unreachable!(),
        }
        Ok(())
    }

    pub fn active_group(&self) -> Option<&str> {
        self.session.active().and_then(|id| self.session.tab(id).ok()).and_then(crate::Tab::group)
    }

    pub fn set_active_group(&mut self, name: Option<&str>) -> Result<(), CoreError> {
        let id = self.session.active().ok_or(CoreError::UnknownTab)?;
        self.session.assign_group(id, name)
    }

    pub fn can_reopen_tab(&self) -> bool {
        self.session.can_reopen_last_closed()
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.session.tabs().iter().position(|tab| Some(tab.id()) == self.session.active())
    }

    pub fn active_page(&self) -> Option<&Page> {
        self.session.active().and_then(|id| self.session.tab(id).ok()).map(|tab| tab.page())
    }

    pub fn history_preview(&self) -> String {
        let Some(tab) = self.session.active().and_then(|id| self.session.tab(id).ok()) else {
            return String::new();
        };
        let Some(cursor) = tab.history_entries().position(|(_, current)| current) else {
            return String::new();
        };
        let total = tab.history_len();
        let start = cursor.saturating_sub(2).min(total.saturating_sub(5));
        let mut preview = format!("Tab history | {}/{total}", cursor + 1);
        for (page, current) in tab.history_entries().skip(start).take(5) {
            preview.push_str(if current { "\r\n> " } else { "\r\n  " });
            preview.push_str(address(page));
        }
        preview
    }

    pub fn can_go_back(&self) -> bool {
        self.session.active().and_then(|id| self.session.tab(id).ok()).is_some_and(|tab| tab.can_go_back())
    }

    pub fn can_go_forward(&self) -> bool {
        self.session.active().and_then(|id| self.session.tab(id).ok()).is_some_and(|tab| tab.can_go_forward())
    }
}

pub fn title(page: &Page) -> &str {
    match page {
        Page::NewTab => "New tab",
        Page::Fixture(name) if name == "documents" => "Documents",
        Page::Fixture(name) if name == "about" => "About Nimbo",
        Page::Fixture(_) => "Local fixture",
    }
}

pub fn address(page: &Page) -> &str {
    match page {
        Page::NewTab => LocalDestination::NewTab.address(),
        Page::Fixture(name) if name == "documents" => LocalDestination::Documents.address(),
        Page::Fixture(name) if name == "about" => LocalDestination::About.address(),
        Page::Fixture(_) => "nimbo://fixture",
    }
}

pub fn body(page: &Page) -> String {
    crate::dom::fixture_document(page)
        .map(|document| document.display_text())
        .unwrap_or_else(|_| "Local document could not be parsed.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_on_new_tab() {
        let model = DesktopModel::new().unwrap();
        assert_eq!(model.selected_index(), Some(0));
        assert_eq!(model.active_page(), Some(&Page::NewTab));
        assert!(!model.can_go_back());
    }

    #[test]
    fn commands_update_history() {
        let mut model = DesktopModel::new().unwrap();
        model.execute(Command::Documents).unwrap();
        model.execute(Command::About).unwrap();
        assert_eq!(model.active_page().map(address), Some("nimbo://about"));
        model.execute(Command::Back).unwrap();
        assert_eq!(model.active_page().map(address), Some("nimbo://documents"));
        assert!(model.can_go_forward());
        model.execute(Command::Forward).unwrap();
        assert_eq!(model.active_page().map(address), Some("nimbo://about"));
    }

    #[test]
    fn selection_preserves_each_tab() {
        let mut model = DesktopModel::new().unwrap();
        model.execute(Command::Documents).unwrap();
        model.execute(Command::NewTab).unwrap();
        model.execute(Command::About).unwrap();
        model.execute(Command::Select(0)).unwrap();
        assert_eq!(model.active_page().map(address), Some("nimbo://documents"));
        model.execute(Command::Select(1)).unwrap();
        assert_eq!(model.active_page().map(address), Some("nimbo://about"));
    }

    #[test]
    fn closing_last_tab_creates_new_tab() {
        let mut model = DesktopModel::new().unwrap();
        model.execute(Command::About).unwrap();
        model.execute(Command::CloseTab).unwrap();
        assert_eq!(model.session().tabs().len(), 1);
        assert_eq!(model.active_page(), Some(&Page::NewTab));
    }

    #[test]
    fn desktop_can_reopen_after_closing_its_last_tab() {
        let mut model = DesktopModel::new().unwrap();
        assert!(!model.can_reopen_tab());
        model.execute(Command::Documents).unwrap();
        model.execute(Command::About).unwrap();
        model.execute(Command::Back).unwrap();
        model.execute(Command::CloseTab).unwrap();
        assert_eq!(model.active_page(), Some(&Page::NewTab));
        assert!(model.can_reopen_tab());
        model.execute(Command::ReopenTab).unwrap();
        assert!(!model.can_reopen_tab());
        assert_eq!(model.active_page().map(address), Some("nimbo://documents"));
        model.execute(Command::Forward).unwrap();
        assert_eq!(model.active_page().map(address), Some("nimbo://about"));
    }

    #[test]
    fn cycles_tabs_at_both_edges_without_changing_history() {
        let mut model = DesktopModel::new().unwrap();
        model.execute(Command::Documents).unwrap();
        model.execute(Command::About).unwrap();
        model.execute(Command::Back).unwrap();
        let first = model.session().active();
        model.execute(Command::NewTab).unwrap();
        model.execute(Command::About).unwrap();
        model.execute(Command::NewTab).unwrap();
        let last = model.session().active();
        model.execute(Command::CycleTab { backwards: false }).unwrap();
        assert_eq!(model.session().active(), first);
        assert_eq!(model.active_page().map(address), Some("nimbo://documents"));
        assert!(model.can_go_forward());
        model.execute(Command::CycleTab { backwards: true }).unwrap();
        assert_eq!(model.session().active(), last);
        model.execute(Command::CycleTab { backwards: true }).unwrap();
        assert_eq!(model.selected_index(), Some(1));
        assert_eq!(model.active_page().map(address), Some("nimbo://about"));
        assert_eq!(model.session().tabs().len(), 3);
    }

    #[test]
    fn cycling_one_tab_preserves_it() {
        let mut model = DesktopModel::new().unwrap();
        let id = model.session().active();
        for backwards in [true, false] {
            model.execute(Command::CycleTab { backwards }).unwrap();
            assert_eq!(model.session().active(), id);
            assert_eq!(model.session().tabs().len(), 1);
        }
    }

    #[test]
    fn invalid_selection_preserves_active() {
        let mut model = DesktopModel::new().unwrap();
        assert_eq!(model.execute(Command::Select(99)), Err(CoreError::UnknownTab));
        assert_eq!(model.selected_index(), Some(0));
    }

    #[test]
    fn repeated_destination_does_not_duplicate_history() {
        let mut model = DesktopModel::new().unwrap();
        model.execute(Command::Documents).unwrap();
        model.execute(Command::Documents).unwrap();
        assert_eq!(model.session().tabs()[0].history_len(), 2);
    }

    #[test]
    fn body_is_projected_from_the_document_tree() {
        let page = Page::Fixture("documents".into());
        assert_eq!(body(&page), "Documents\r\nSynthetic local page. No files or websites are opened.\r\nTry Back, Forward, or opening another tab.");
        assert_eq!(body(&page), crate::dom::fixture_document(&page).unwrap().display_text());
    }
}

#[cfg(test)]
mod history_preview_tests {
    use super::*;

    #[test]
    fn preview_is_bounded_and_keeps_the_current_entry_visible() {
        let mut model = DesktopModel::new().unwrap();
        for _ in 0..8 {
            model.execute(Command::Documents).unwrap();
            model.execute(Command::About).unwrap();
        }
        for _ in 0..5 {
            model.execute(Command::Back).unwrap();
        }
        let preview = model.history_preview();
        assert_eq!(preview.lines().count(), 6);
        assert!(preview.lines().any(|line| line == "> nimbo://documents"));
        assert!(preview.starts_with("Tab history | 12/17\r\n"));
        model.execute(Command::NewTab).unwrap();
        assert_eq!(model.history_preview(), "Tab history | 1/1\r\n> nimbo://newtab");
    }
}
