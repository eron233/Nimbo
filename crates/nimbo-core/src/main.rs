//! Offline smoke-test executable. This is not a web browser.
#![forbid(unsafe_code)]

use nimbo_core::{Activity, Page, Session};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::new();
    let home = session.open(Page::NewTab)?;
    let docs = session.open(Page::Fixture("document".into()))?;

    let navigation = session.start_navigation(docs, Page::Fixture("pending".into()))?;
    session.redirect_navigation(docs, navigation, Page::Fixture("page2".into()))?;
    session.finish_navigation(docs, navigation)?;
    let moved_back = session.back(docs)?;
    session.set_activity(docs, Activity { audio: true, ..Activity::default() })?;
    session.activate(home)?;

    println!("Nimbo laboratory: offline tab model only");
    println!("tabs={}, active={:?}, back={moved_back}", session.tabs().len(), session.active().map(|id| id.get()));
    println!("document={:?}", session.tab(docs)?.page());
    println!("audio tab discard candidate={}", session.eligible_for_discard(docs)?);
    Ok(())
}
