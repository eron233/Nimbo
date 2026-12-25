// Release builds on Windows open without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![deny(unsafe_code)]

mod arguments;
mod browser;
mod input;
mod native_file_dialog;
mod system;
mod ui;
#[cfg(windows)]
mod vault_dialog;

use std::any::Any;
use std::error::Error;
use std::panic::catch_unwind;
use std::process::ExitCode;

use nimbo::address::{self, Destination};
use nimbo::profile::{self, Profile};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use arguments::arguments;
use browser::{Browser, Wake};

/// First argument of the processes that Servo starts to run pages.
const CONTENT_PROCESS: &str = "--content-process";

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
    let dir = if args.private {
        None
    } else {
        Some(args.profile.or_else(profile::default_dir).ok_or("não foi possível localizar a pasta de perfil; use --profile")?)
    };
    // Acquire before Profile::open (which may repair persisted files) and
    // drop after App/Browser/Servo. A private or content process never locks.
    #[cfg(windows)]
    let _lease = profile::ProfileLease::for_profile(dir.as_deref())
        .map_err(|e| format!("não foi possível reservar o perfil: {e}"))?;
    let mut profile = match &dir {
        None => Profile::private(),
        Some(dir) => Profile::open(dir).map_err(|e| format!("não foi possível abrir o perfil em {}: {e}", dir.display()))?,
    };
    if let Some(source) = &args.import_history {
        let result = profile.import_chrome_history(source)
            .map_err(|error| format!("Não foi possível importar o histórico: {error}"))?;
        profile.warnings.push(format!(
            "Histórico: {} visitas importadas; {} registros ignorados; {} duplicados ou antigos.",
            result.imported, result.skipped, result.duplicate_or_older,
        ));
    }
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

    #[test]
    fn panics_keep_their_message() {
        assert_eq!(panic_message(&"fixed"), "fixed");
        assert_eq!(panic_message(&String::from("built")), "built");
        assert_eq!(panic_message(&7), "falha interna");
    }
}
