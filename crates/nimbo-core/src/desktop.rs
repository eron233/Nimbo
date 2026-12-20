//! Platform-independent command model for the offline desktop prototype.
use crate::{CoreError, Page, Session};

#[derive(Debug, Clone, Copy)]
pub enum Command {
    NewTab,
    CloseTab,
    Select(usize),
    Back,
    Forward,
    Documents,
    About,
}

pub struct DesktopModel {
    session: Session,
}

impl DesktopModel {
    pub fn new() -> Result<Self, CoreError> {
        let mut session = Session::new();
        session.open(Page::NewTab)?;
        Ok(Self { session })
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn execute(&mut self, command: Command) -> Result<(), CoreError> {
        if let Command::NewTab = command {
            self.session.open(Page::NewTab)?;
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
            Command::Documents | Command::About => {
                let fixture = match command {
                    Command::Documents => "documents",
                    _ => "about",
                };
                let page = Page::Fixture(fixture.into());
                if self.session.tab(id)?.page() != &page {
                    let nav = self.session.start_navigation(id, page)?;
                    self.session.finish_navigation(id, nav)?;
                }
            }
            Command::NewTab | Command::Select(_) => unreachable!(),
        }
        Ok(())
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.session.tabs().iter().position(|tab| Some(tab.id()) == self.session.active())
    }

    pub fn active_page(&self) -> Option<&Page> {
        self.session.active().and_then(|id| self.session.tab(id).ok()).map(|tab| tab.page())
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
        Page::NewTab => "nimbo://newtab",
        Page::Fixture(name) if name == "documents" => "nimbo://documents",
        Page::Fixture(name) if name == "about" => "nimbo://about",
        Page::Fixture(_) => "nimbo://fixture",
    }
}

pub fn body(page: &Page) -> &str {
    match page {
        Page::NewTab => "Welcome to Nimbo.\r\n\r\nThis offline laboratory demonstrates native tabs and local navigation.\r\nChoose Documents or About to explore a synthetic page.",
        Page::Fixture(name) if name == "documents" => "Documents\r\n\r\nSynthetic local page. No files or websites are opened.\r\nTry Back, Forward, or opening another tab.",
        Page::Fixture(name) if name == "about" => "About Nimbo\r\n\r\nIndependent Rust browser project.\r\nPre-alpha laboratory: no web engine, network, ads or accounts.",
        Page::Fixture(_) => "Local fixture.",
    }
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
}
