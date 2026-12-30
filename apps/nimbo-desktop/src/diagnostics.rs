//! Opt-in diagnostic log for engine compatibility work. Off unless `NIMBO_DIAGNOSTICO=1`;
//! then it appends what Servo reports (page console, crashes, load states, requested
//! addresses) to `nimbo-diagnostico.log` in TEMP, which inside the sandbox is the profile's
//! own Temp folder. It names the sites visited, so it is only for test profiles.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

pub const VARIABLE: &str = "NIMBO_DIAGNOSTICO";
const LONGEST: usize = 600;

static LOG: OnceLock<Option<Mutex<File>>> = OnceLock::new();
static START: OnceLock<Instant> = OnceLock::new();

pub fn enabled() -> bool {
    file().is_some()
}

fn file() -> Option<&'static Mutex<File>> {
    LOG.get_or_init(|| {
        if !std::env::var(VARIABLE).is_ok_and(|v| v.split(',').next() == Some("1")) {
            return None;
        }
        START.get_or_init(Instant::now);
        let path = std::env::temp_dir().join("nimbo-diagnostico.log");
        OpenOptions::new().create(true).append(true).open(path).ok().map(Mutex::new)
    })
    .as_ref()
}

/// A named experiment after the 1, as in `NIMBO_DIAGNOSTICO=1,gc-padrao`; only with the log on,
/// so normal use never changes behaviour.
pub fn experiment(name: &str) -> bool {
    enabled() && std::env::var(VARIABLE).is_ok_and(|v| v.split(',').skip(1).any(|e| e.trim() == name))
}

/// One line, cut to a readable length; newlines become spaces.
pub fn note(kind: &str, text: &str) {
    let Some(file) = file() else { return };
    let ms = START.get_or_init(Instant::now).elapsed().as_millis();
    let mut line: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(LONGEST).collect();
    if text.chars().count() > LONGEST {
        line.push('…');
    }
    if let Ok(mut file) = file.lock() {
        let _ = writeln!(file, "{ms:>7} {kind} {line}");
        let _ = file.flush();
    }
}

/// Records panics before the default hook runs, so a crash of the whole browser leaves a reason.
pub fn watch_panics() {
    if !enabled() {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        note("panico", &format!("{} em {}: {info}", thread.name().unwrap_or("?"), info.location().map(|l| l.to_string()).unwrap_or_default()));
        previous(info);
    }));
}

/// Servo's own warnings and errors (network, parsing, layout, script), into the same log.
struct EngineLog;

impl log::Log for EngineLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            note(&format!("servo-{}", record.level()).to_lowercase(), &format!("{}: {}", record.target(), record.args()));
        }
    }
    fn flush(&self) {}
}

static ENGINE_LOG: EngineLog = EngineLog;

/// Sends Servo's warnings to the diagnostic log when it is on.
pub fn watch_engine() {
    if enabled() && log::set_logger(&ENGINE_LOG).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
}

/// Address without query or fragment, which can carry personal data.
pub fn address(url: &url::Url) -> String {
    let mut shown = url.clone();
    shown.set_query(None);
    shown.set_fragment(None);
    shown.to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn addresses_lose_their_query_and_fragment() {
        let url = url::Url::parse("https://exemplo.com.br/busca?q=segredo#parte").unwrap();
        assert_eq!(super::address(&url), "https://exemplo.com.br/busca");
    }
}
