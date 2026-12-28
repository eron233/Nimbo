// Release builds on Windows open without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![deny(unsafe_code)]

mod arguments;
mod browser;
mod input;
mod native_file_dialog;
#[cfg(windows)]
mod sandbox;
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
    #[cfg(windows)]
    let (args, sandbox_warning) = isolate(args)?;
    #[cfg(not(windows))]
    let sandbox_warning: Option<String> = None;
    let args = arguments(args.into_iter())?;
    if !nimbo::gate::isolated() && !system::end_pages_with_browser() {
        eprintln!("Nimbo: as páginas podem continuar abertas se o navegador for encerrado à força");
    }
    let dir = profile_dir(&args)?;
    // Acquire before Profile::open (which may repair persisted files) and
    // drop after App/Browser/Servo. A private or content process never locks.
    #[cfg(windows)]
    let _lease = profile::ProfileLease::for_profile(dir.as_deref())
        .map_err(|e| format!("não foi possível reservar o perfil: {e}"))?;
    let mut profile = match &dir {
        None => Profile::private(),
        Some(dir) => Profile::open(dir).map_err(|e| format!("não foi possível abrir o perfil em {}: {e}", dir.display()))?,
    };
    profile.warnings.extend(sandbox_warning);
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

fn profile_dir(args: &arguments::Arguments) -> Result<Option<std::path::PathBuf>, Box<dyn Error>> {
    if args.private {
        return Ok(None);
    }
    Ok(Some(args.profile.clone().or_else(profile::default_dir).ok_or("não foi possível localizar a pasta de perfil; use --profile")?))
}

/// Decides this process's role on Windows. The first `nimbo.exe` is a broker: it starts the
/// browser in its sandbox, waits for it and exits with its code, never returning here. The
/// browser it starts proves from its own token that it is contained before opening the
/// internet. Returns the arguments left for the browser and, when the sandbox could not be
/// prepared, a warning for it to show.
#[cfg(windows)]
fn isolate(mut args: Vec<String>) -> Result<(Vec<String>, Option<String>), Box<dyn Error>> {
    if args.first().is_some_and(|a| a == sandbox::CHILD_FLAG) {
        args.remove(0);
        if !sandbox::contained() {
            return Err("o processo isolado não está no contêiner do Windows; nada foi aberto".into());
        }
        if sandbox::is_attack(&args) {
            std::process::exit(sandbox::attack(&args[1..]) as i32);
        }
        nimbo::gate::mark_isolated();
        net::allow_public_network();
        return Ok((args, None));
    }
    if args.first().is_some_and(|a| a == sandbox::SELFTEST_FLAG) {
        let report = args.get(1).ok_or("--testar-isolamento precisa do caminho do relatório")?;
        let passed = sandbox::selftest(std::path::Path::new(report))?;
        std::process::exit(if passed { 0 } else { 2 });
    }
    if sandbox::unsandboxed_requested() {
        return Ok((args, None));
    }
    let parsed = arguments(args.clone().into_iter())?;
    let dir = profile_dir(&parsed)?;
    // The sandboxed browser cannot read the user's files, so a history file named on the
    // command line is copied into its profile first and removed once it closes.
    let mut copied = None;
    let mut child_args = Vec::with_capacity(args.len());
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        child_args.push(arg.clone());
        if arg == "--import-history"
            && let (Some(source), Some(dir)) = (rest.next(), &dir)
        {
            let target = dir.join("Temp").join("import-history.json");
            std::fs::create_dir_all(target.parent().unwrap_or(dir))?;
            std::fs::copy(source, &target).map_err(|e| format!("Não foi possível ler {source}: {e}"))?;
            child_args.push(target.to_string_lossy().into_owned());
            copied = Some(target);
        }
    }
    let result = sandbox::run(sandbox::Launch { profile: dir.as_deref(), arguments: child_args });
    if let Some(copied) = copied {
        let _ = std::fs::remove_file(copied);
    }
    match result {
        Ok(code) => std::process::exit(code as i32),
        Err(error) => {
            eprintln!("Nimbo: isolamento indisponível: {error}");
            Ok((args, Some(format!("O isolamento do Windows não pôde ser preparado ({error}). Os sites da internet continuam bloqueados nesta janela."))))
        },
    }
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
