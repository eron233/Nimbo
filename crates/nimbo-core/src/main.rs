//! Offline smoke-test executable. This is not a web browser.
#![forbid(unsafe_code)]

use nimbo_core::desktop::{address, Command, DesktopModel, LocalDestination};
use nimbo_core::{Activity, Page, Session};
use std::io::{self, Read, Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    match args.next() {
        None => {}
        Some(arg) if arg == "--desktop-script" && args.next().is_none() => {
            return desktop_script(io::stdin().lock(), io::stdout().lock());
        }
        _ => return Err("usage: nimbo-lab [--desktop-script]".into()),
    }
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

fn desktop_script(input: impl Read, mut output: impl Write) -> Result<(), Box<dyn std::error::Error>> {
    const MAX_BYTES: usize = 8192;
    const MAX_COMMANDS: usize = 128;
    let mut source = String::new();
    input.take(MAX_BYTES as u64 + 1).read_to_string(&mut source)?;
    if source.len() > MAX_BYTES {
        return Err("desktop script exceeds 8192 bytes".into());
    }
    enum Step { Command(Command), ListMarks, History }
    let mut commands = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let line = line.trim();
        let destination = |input| LocalDestination::from_address(input)
            .ok_or_else(|| format!("unknown local address at line {}", index + 1));
        let step = if line == "list-marks" {
            Step::ListMarks
        } else if line == "history" {
            Step::History
        } else {
            Step::Command(match line {
                "" => continue,
                "new" => Command::NewTab,
                "close" => Command::CloseTab,
                "reopen" => Command::ReopenTab,
                "next" => Command::CycleTab { backwards: false },
                "prev" => Command::CycleTab { backwards: true },
                "back" => Command::Back,
                "forward" => Command::Forward,
                "clear-history" => Command::ClearHistory,
                "documents" => Command::Documents,
                "about" => Command::About,
                "mark" => Command::MarkCurrent,
                command if command.starts_with("go ") => Command::Navigate(destination(&command[3..])?),
                command if command.starts_with("unmark ") => Command::Unmark(destination(&command[7..])?),
                command if command.starts_with("open-mark ") => Command::OpenMark(destination(&command[10..])?),
                _ => return Err(format!("unknown offline command at line {}", index + 1).into()),
            })
        };
        if commands.len() == MAX_COMMANDS {
            return Err("desktop script exceeds 128 commands".into());
        }
        commands.push(step);
    }
    let mut model = DesktopModel::new()?;
    for step in std::iter::once(None).chain(commands.into_iter().map(Some)) {
        match step {
            Some(Step::Command(command)) => model.execute(command)?,
            Some(Step::ListMarks) => {
                let pages = model.favorites().map(LocalDestination::address).collect::<Vec<_>>();
                writeln!(output, "favorites={}", pages.join(","))?;
            }
            Some(Step::History) => {
                let session = model.session();
                let tab = session.tab(session.active().ok_or("missing tab identity")?)?;
                write!(output, "history=")?;
                for (index, (page, current)) in tab.history_entries().enumerate() {
                    let separator = if index == 0 { "" } else { "," };
                    let marker = if current { "*" } else { "" };
                    write!(output, "{separator}{marker}{}", address(page))?;
                }
                writeln!(output)?;
            }
            None => {}
        }
        let id = model.session().active().ok_or("missing tab identity")?;
        let selected = model.selected_index().ok_or("missing tab selection")? + 1;
        let page = model.active_page().map(address).ok_or("missing page")?;
        writeln!(output, "tabs={} selected={selected} id={} address={page}", model.session().tabs().len(), id.get())?;
    }
    Ok(())
}
