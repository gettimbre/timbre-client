//! Panic hook: backtrace, build, system, and open screen go to the log and to a
//! `pending-crash-*.json` file for the next start.

use crate::events::log_events;
use crate::logger::LogContext;
use std::backtrace::Backtrace;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, TryLockError};
use std::time::{SystemTime, UNIX_EPOCH};
use timbre_client_kernel::{Level, LogValue, Logger};
use timbre_edge_diagnostics::{ProblemReport, Summary, store_pending};
use timbre_edge_update::CURRENT_VERSION;

const LOG_LINES: usize = 80;

static SCREEN: Mutex<String> = Mutex::new(String::new());
static OS: OnceLock<String> = OnceLock::new();

pub(crate) fn note_screen(name: &str) {
    let mut screen = SCREEN.lock().unwrap_or_else(PoisonError::into_inner);
    if *screen != name {
        name.clone_into(&mut screen);
    }
}

pub(crate) fn current_screen() -> String {
    match SCREEN.try_lock() {
        Ok(screen) => screen.clone(),
        Err(TryLockError::Poisoned(err)) => err.into_inner().clone(),
        Err(TryLockError::WouldBlock) => String::new(),
    }
}

/// System name with its version. The version needs a file or a child process,
/// so [`detect_os`] resolves it ahead of time.
pub(crate) fn os_name() -> &'static str {
    OS.get().map_or(std::env::consts::OS, String::as_str)
}

pub(crate) fn detect_os() {
    let _ = OS.get_or_init(|| {
        let found = read_os_version();
        if found.is_empty() {
            std::env::consts::OS.to_owned()
        } else {
            found
        }
    });
}

#[cfg(target_os = "linux")]
fn read_os_version() -> String {
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map_or_default(|value| value.trim_matches('"'));
    format!("Linux {name}").trim().to_owned()
}

#[cfg(target_os = "macos")]
fn read_os_version() -> String {
    std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .map_or_else(
            |_| String::new(),
            |out| format!("macOS {}", String::from_utf8_lossy(&out.stdout).trim()),
        )
}

#[cfg(target_os = "windows")]
fn read_os_version() -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("cmd")
        .args(["/C", "ver"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_or_else(
            |_| String::new(),
            |out| String::from_utf8_lossy(&out.stdout).trim().to_owned(),
        )
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn read_os_version() -> String {
    String::new()
}

pub(crate) fn unix_secs_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Facts about this process for a report.
pub(crate) fn summary(log_tail: Vec<String>) -> Summary {
    Summary {
        client_version: CURRENT_VERSION.to_owned(),
        os: os_name().to_owned(),
        screen: current_screen(),
        at: unix_secs_now(),
        log_tail,
    }
}

fn record_panic(
    context: &LogContext,
    crash_dir: &std::path::Path,
    logger: &dyn Logger,
    location: &str,
    message: &str,
    backtrace: &str,
) {
    let facts = summary(context.ring.try_tail(LOG_LINES));
    logger.emit(
        Level::Error,
        log_events::PANIC_RECORDED,
        &[
            ("version", facts.client_version.as_str().log_value()),
            ("os", facts.os.as_str().log_value()),
            ("arch", std::env::consts::ARCH.log_value()),
            ("screen", facts.screen.as_str().log_value()),
            ("location", location.log_value()),
            ("message", message.log_value()),
            ("backtrace", backtrace.log_value()),
        ],
    );
    let at = facts.at;
    let report = ProblemReport::crash(&facts, message, location, backtrace, &context.redactor);
    let _ = store_pending(crash_dir, at, &report);
}

/// Replace the default hook. It is not chained: it would print the raw panic
/// message, and the logger already writes a redacted copy to stderr.
pub(crate) fn install_panic_hook(
    context: Arc<LogContext>,
    crash_dir: PathBuf,
    logger: Arc<dyn Logger>,
) {
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map_or_else(|| "unknown".to_owned(), ToString::to_string);
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "non-string panic payload".to_owned());
        let backtrace = Backtrace::force_capture().to_string();
        record_panic(
            &context,
            &crash_dir,
            logger.as_ref(),
            &location,
            &payload,
            &backtrace,
        );
    }));
}

#[cfg(test)]
mod tests {
    use super::{detect_os, note_screen, os_name, record_panic};
    use crate::logger::{DesktopLogger, LogContext};
    use std::fs;
    use std::sync::Arc;
    use timbre_edge_diagnostics::pending_crashes;

    #[test]
    fn a_panic_leaves_a_redacted_crash_file_for_the_next_start() {
        let dir = std::env::temp_dir().join(format!("timbre_crash_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let context = Arc::new(LogContext::new(&dir));
        let logger = DesktopLogger::new(Arc::clone(&context));
        detect_os();
        note_screen("sources");
        record_panic(
            &context,
            &dir.join("crashes"),
            &logger,
            "app.rs:1:2",
            "boom X-Timbre-Key: S3cr3tValue9xQ",
            "0: f at /home/aryn/app.rs",
        );
        let found = pending_crashes(&dir.join("crashes"));
        assert_eq!(found.len(), 1);
        let json = found[0].report.to_json();
        for kept in ["sources", "app.rs:1:2", "boom", os_name()] {
            assert!(json.contains(kept), "{kept} missing in {json}");
        }
        assert!(!json.contains("S3cr3t") && !json.contains("aryn"), "{json}");
        drop(logger);
        let _ = fs::remove_dir_all(&dir);
    }
}
