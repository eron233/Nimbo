// Release builds on Windows open without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![deny(unsafe_code)]

mod browser;
mod input;
mod system;
mod ui;

use std::any::Any;
use std::error::Error;
use std::panic::catch_unwind;
use std::path::PathBuf;
use std::process::ExitCode;

use nimbo::address::{self, Destination};
use nimbo::profile::{self, Profile};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use browser::{Browser, Wake};

/// First argument of the processes that Servo starts to run pages.
const CONTENT_PROCESS: &str = "--content-process";
const USAGE: &str = "Uso: nimbo [--private] [--profile PASTA] [ENDEREÇO...]";

#[derive(Default)]
struct Arguments {
    private: bool,
    profile: Option<PathBuf>,
    open: Vec<String>,
}

fn arguments(mut args: impl Iterator<Item = String>) -> Result<Arguments, String> {
    let mut parsed = Arguments::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--private" => parsed.private = true,
            "--profile" => parsed.profile = Some(args.next().ok_or("--profile precisa de uma pasta")?.into()),
            _ if arg.starts_with("--") => return Err(format!("opção desconhecida: {arg}\n{USAGE}")),
            _ => parsed.open.push(arg),
        }
    }
    Ok(parsed)
}

struct App {
    proxy: EventLoopProxy<Wake>,
    start: Option<(Profile, Vec<Destination>)>,
    browser: Option<Browser>,
    error: Option<Box<dyn Error>>,
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let Some((profile, open)) = self.start.take() else { return };
        match Browser::new(event_loop, &self.proxy, profile, open) {
            Ok(browser) => self.browser = Some(browser),
            Err(error) => {
                self.error = Some(error);
                event_loop.exit();
            },
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, wake: Wake) {
        if let Some(browser) = &mut self.browser {
            browser.on_wake(event_loop, wake);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let Some(browser) = &mut self.browser {
            browser.on_window_event(event_loop, event);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(browser) = &mut self.browser {
            event_loop.set_control_flow(browser.on_idle().map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Drop the engine while the display connection is still open.
        self.browser = None;
    }
}

fn run(args: Vec<String>) -> Result<(), Box<dyn Error>> {
    rustls::crypto::aws_lc_rs::default_provider().install_default().map_err(|_| "não foi possível iniciar a criptografia")?;
    if let [flag, token] = args.as_slice()
        && flag == CONTENT_PROCESS
    {
        servo::run_content_process(token.clone());
        return Ok(());
    }
    let args = arguments(args.into_iter())?;
    if !system::end_pages_with_browser() {
        eprintln!("Nimbo: as páginas podem continuar abertas se o navegador for encerrado à força");
    }
    let profile = if args.private {
        Profile::private()
    } else {
        let dir = args.profile.or_else(profile::default_dir).ok_or("não foi possível localizar a pasta de perfil; use --profile")?;
        Profile::open(&dir).map_err(|e| format!("não foi possível abrir o perfil em {}: {e}", dir.display()))?
    };
    let open = args.open.iter().filter_map(|a| address::resolve(a, profile.settings.search)).collect();
    let event_loop = EventLoop::<Wake>::with_user_event().build()?;
    let mut app = App { proxy: event_loop.create_proxy(), start: Some((profile, open)), browser: None, error: None };
    event_loop.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let is_page = args.first().is_some_and(|a| a == CONTENT_PROCESS);
    // The engine panics on some start failures, such as missing graphics libraries.
    let result = catch_unwind(|| run(args)).unwrap_or_else(|panic| Err(panic_message(&*panic).into()));
    let Err(error) = result else { return ExitCode::SUCCESS };
    eprintln!("Nimbo: {error}");
    if !is_page {
        system::alert(&format!("O Nimbo precisou fechar.\n\n{error}"));
    }
    ExitCode::FAILURE
}

fn panic_message(panic: &(dyn Any + Send)) -> String {
    let text = panic.downcast_ref::<String>().map(String::as_str).or_else(|| panic.downcast_ref::<&str>().copied());
    text.unwrap_or("falha interna").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Arguments, String> {
        arguments(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn reads_options_and_addresses() {
        let args = parse(&["--private", "a.example", "--profile", "/tmp/x", "b.example"]).unwrap();
        assert!(args.private);
        assert_eq!(args.profile, Some("/tmp/x".into()));
        assert_eq!(args.open, ["a.example", "b.example"]);
    }

    #[test]
    fn panics_keep_their_message() {
        assert_eq!(panic_message(&"fixed"), "fixed");
        assert_eq!(panic_message(&String::from("built")), "built");
        assert_eq!(panic_message(&7), "falha interna");
    }

    #[test]
    fn rejects_unknown_or_incomplete_options() {
        assert!(parse(&["--nope"]).is_err());
        assert!(parse(&["--profile"]).is_err());
    }
}
