use log::{LevelFilter, Metadata, Record};
use std::io::Write;
use std::sync::Once;

static INIT: Once = Once::new();
static LOGGER: RedactedLogger = RedactedLogger;

struct RedactedLogger;

const SUPPRESSED_TARGETS: &[&str] = &[
    "reqwest",
    "tauri",
    "rusqlite",
    "hyper",
    "hyper_util",
    "h2",
    "rustls",
    "tokio",
    "tao",
    "wry",
    "mio",
    "want",
];

impl log::Log for RedactedLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        if metadata.level() > log::Level::Warn {
            return false;
        }
        let target = metadata.target();
        if SUPPRESSED_TARGETS.iter().any(|prefix| target.starts_with(prefix))
            && metadata.level() > log::Level::Error
        {
            return false;
        }
        true
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        // Emit only crate target and severity level; never log arbitrary third-party
        // format payloads that could contain URLs, SQL statements, or window titles.
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(
            stderr,
            "[crate][{}] {}",
            record.level(),
            record.target()
        );
    }

    fn flush(&self) {
        let _ = std::io::stderr().flush();
    }
}

/// Initializes the redacted logger, crate-level log filters, and a location-only
/// panic hook. Safe to call multiple times (idempotent via `Once`).
pub fn init_logging() {
    INIT.call_once(|| {
        let _ = log::set_logger(&LOGGER);
        log::set_max_level(LevelFilter::Warn);

        std::panic::set_hook(Box::new(|info| {
            let mut stderr = std::io::stderr().lock();
            if let Some(loc) = info.location() {
                let _ = writeln!(
                    stderr,
                    "[panic] unhandled_panic at {}:{}",
                    loc.file(),
                    loc.line()
                );
            } else {
                let _ = writeln!(stderr, "[panic] unhandled_panic at unknown_location");
            }
        }));
    });
}

/// Emits a static/redacted lifecycle event to stderr (never stdout, preserving
/// native messaging binary framing). Callers must pass only static categories,
/// never keys, passphrases, SQL, URLs, paths, or window/app titles.
pub fn log_event(component: &str, event: &str) {
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "[{component}] {event}");
}

/// Emits a redacted error category to stderr without raw error payloads.
pub fn log_category_err(component: &str, category: &str) {
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "[{component}] error={category}");
}
