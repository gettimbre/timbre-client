//! Rolling-file and stderr logger for the desktop binary. Lines are formatted
//! and redacted on the caller's thread and written by one background thread, so
//! a slow disk never stalls the UI thread or an audio worker.

use crate::events::log_events;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use timbre_client_kernel::{Level, LogEvent, Logger, Redactor, Value};
use timbre_edge_diagnostics::{LogRing, RotatingFile};

pub(crate) const LOG_FILE: &str = "timbre-desktop.log";
/// Logs of builds that did not redact.
const OLD_LOG_FILES: [&str; 2] = ["timbre.log", "timbre.log.prev"];
pub(crate) const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
pub(crate) const LOG_FILES: usize = 3;
const RING_LINES: usize = 400;
const QUEUE_LINES: usize = 1024;
const LEVEL_ENV: &str = "TIMBRE_LOG";
const FLUSH_WAIT: Duration = Duration::from_secs(2);

enum Msg {
    Line(String),
    Flush(SyncSender<()>),
}

/// Everything the panic hook and the diagnostics port share with the logger.
pub(crate) struct LogContext {
    pub(crate) logs_dir: PathBuf,
    pub(crate) ring: LogRing,
    pub(crate) redactor: Redactor,
}

impl LogContext {
    pub(crate) fn new(data_dir: &Path) -> Self {
        Self {
            logs_dir: data_dir.join("logs"),
            ring: LogRing::new(RING_LINES),
            redactor: Redactor::from_env(),
        }
    }
}

fn write_out(file: &Mutex<RotatingFile>, line: &str) {
    {
        let mut stderr = std::io::stderr().lock();
        let _ = stderr.write_all(line.as_bytes());
    }
    file.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .write_line(line);
}

/// Threshold from `TIMBRE_LOG` (`error`, `warn`, `info`, `debug`, `trace`);
/// anything else keeps `info`.
fn threshold_from(raw: Option<&str>) -> Level {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("error") => Level::Error,
        Some("warn") => Level::Warn,
        Some("debug") => Level::Debug,
        Some("trace") => Level::Trace,
        _ => Level::Info,
    }
}

const fn rank(level: Level) -> u8 {
    match level {
        Level::Error => 0,
        Level::Warn => 1,
        Level::Info => 2,
        Level::Debug => 3,
        Level::Trace => 4,
    }
}

/// Compact structured rolling-file and stderr logger for the desktop binary.
pub(crate) struct DesktopLogger {
    threshold: Level,
    context: Arc<LogContext>,
    file: Arc<Mutex<RotatingFile>>,
    queue: Option<SyncSender<Msg>>,
    writer: Option<JoinHandle<()>>,
    dropped: Arc<AtomicU64>,
}

impl DesktopLogger {
    pub(crate) fn new(context: Arc<LogContext>) -> Self {
        let raw = std::env::var(LEVEL_ENV).ok();
        Self::with_threshold(context, threshold_from(raw.as_deref()))
    }

    fn with_threshold(context: Arc<LogContext>, threshold: Level) -> Self {
        for old in OLD_LOG_FILES {
            let _ = fs::remove_file(context.logs_dir.join(old));
        }
        let file = Arc::new(Mutex::new(RotatingFile::open(
            context.logs_dir.join(LOG_FILE),
            MAX_LOG_BYTES,
            LOG_FILES,
        )));
        let dropped = Arc::new(AtomicU64::new(0));
        let (tx, rx) = sync_channel::<Msg>(QUEUE_LINES);
        let writer_file = Arc::clone(&file);
        let writer_dropped = Arc::clone(&dropped);
        let writer = std::thread::Builder::new()
            .name("timbre-log".to_owned())
            .spawn(move || drain(&rx, &writer_file, &writer_dropped))
            .ok();
        Self {
            threshold,
            context,
            file,
            queue: writer.is_some().then_some(tx),
            writer,
            dropped,
        }
    }

    /// Wait briefly until every queued line is on disk, before the process exits.
    pub(crate) fn flush(&self) {
        let Some(queue) = &self.queue else { return };
        let (done_tx, done_rx) = sync_channel(1);
        if queue.send(Msg::Flush(done_tx)).is_ok() {
            let _ = done_rx.recv_timeout(FLUSH_WAIT);
        }
    }
}

fn drain(rx: &Receiver<Msg>, file: &Mutex<RotatingFile>, dropped: &AtomicU64) {
    while let Ok(msg) = rx.recv() {
        let line = match msg {
            Msg::Line(line) => line,
            Msg::Flush(done) => {
                let _ = done.send(());
                continue;
            }
        };
        let lost = dropped.swap(0, Ordering::Relaxed);
        if lost > 0 {
            let event = log_events::LOG_LINES_DROPPED.as_str();
            write_out(
                file,
                &format!("{} [Warn] {event} count={lost}\n", unix_secs_now()),
            );
        }
        write_out(file, &line);
    }
}

impl Drop for DesktopLogger {
    fn drop(&mut self) {
        self.queue = None;
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

fn unix_secs_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Logger for DesktopLogger {
    fn enabled(&self, level: Level, _event: LogEvent) -> bool {
        rank(level) <= rank(self.threshold)
    }

    fn emit(&self, level: Level, event: LogEvent, fields: &[(&'static str, Value<'_>)]) {
        use std::fmt::Write as _;
        if !self.enabled(level, event) {
            return;
        }
        let mut line = String::with_capacity(128);
        let _ = write!(line, "{} [{level:?}] {}", unix_secs_now(), event.as_str());
        for (key, value) in fields {
            let _ = write!(line, " {key}={value:?}");
        }
        let mut line = self.context.redactor.apply(&line);
        self.context.ring.push(&line);
        line.push('\n');

        // Errors go straight to disk: the panic hook logs one right before the
        // process may exit, and the queue would lose it.
        let queued = match (&self.queue, level) {
            (Some(queue), lvl) if lvl != Level::Error => queue.try_send(Msg::Line(line)),
            _ => Err(TrySendError::Disconnected(Msg::Line(line))),
        };
        match queued {
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Disconnected(Msg::Line(line))) => write_out(&self.file, &line),
            Ok(()) | Err(TrySendError::Disconnected(Msg::Flush(_))) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DesktopLogger, LOG_FILE, LogContext, threshold_from};
    use crate::events::log_events;
    use std::fs;
    use std::sync::Arc;
    use timbre_client_kernel::{Level, LogValue, Logger};

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("timbre_log_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn desktop_logger_persists_structured_lines_to_rolling_file() {
        let dir = temp_dir("persist");
        let logger = DesktopLogger::with_threshold(Arc::new(LogContext::new(&dir)), Level::Info);
        logger.emit(
            Level::Info,
            log_events::HOST_STARTED,
            &[("ok", true.log_value())],
        );
        logger.flush();
        let contents = fs::read_to_string(dir.join("logs").join(LOG_FILE)).expect("log file");
        assert!(contents.contains("[Info] desktop.host_started ok=Bool(true)"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn log_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("mode");
        let logger = DesktopLogger::with_threshold(Arc::new(LogContext::new(&dir)), Level::Info);
        logger.flush();
        let mode = fs::metadata(dir.join("logs").join(LOG_FILE))
            .expect("log file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        drop(logger);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn debug_is_off_by_default_and_env_can_enable_it() {
        assert_eq!(threshold_from(None), Level::Info);
        assert_eq!(threshold_from(Some("nonsense")), Level::Info);
        assert_eq!(threshold_from(Some(" DEBUG ")), Level::Debug);

        let dir = temp_dir("threshold");
        let logger = DesktopLogger::with_threshold(Arc::new(LogContext::new(&dir)), Level::Info);
        assert!(!logger.enabled(Level::Debug, log_events::HOST_STARTED));
        assert!(logger.enabled(Level::Warn, log_events::HOST_STARTED));
        logger.emit(Level::Debug, log_events::STREAM_READ_FAILED, &[]);
        logger.emit(Level::Error, log_events::HOST_START_FAILED, &[]);
        drop(logger);
        let contents = fs::read_to_string(dir.join("logs").join(LOG_FILE)).expect("log file");
        assert!(!contents.contains("desktop.stream_read_failed"));
        assert!(contents.contains("[Error] desktop.host_start_failed"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_secret_reaches_the_file_or_the_memory_tail() {
        let dir = temp_dir("secret");
        fs::create_dir_all(dir.join("logs")).expect("logs dir");
        fs::write(dir.join("logs").join("timbre.log"), "old raw log").expect("old log");
        let context = Arc::new(LogContext::new(&dir));
        let logger = DesktopLogger::with_threshold(Arc::clone(&context), Level::Info);
        let secret = "S3cr3tValue9xQ";
        for text in [
            format!("X-Timbre-Key: {secret}"),
            format!("Authorization: Bearer {secret}"),
            format!("Cookie: a=1; media-user-token={secret}"),
            format!("https://cdn.example/a?token={secret}"),
            format!("/home/{secret}/Music"),
        ] {
            for level in [Level::Error, Level::Warn] {
                logger.emit(
                    level,
                    log_events::HOST_STARTED,
                    &[("detail", text.as_str().log_value())],
                );
            }
        }
        logger.flush();
        let contents = fs::read_to_string(dir.join("logs").join(LOG_FILE)).expect("log file");
        assert_eq!(contents.lines().count(), 10);
        assert!(!contents.contains(secret), "{contents}");
        assert!(!context.ring.tail(100).concat().contains(secret));
        assert!(!dir.join("logs").join("timbre.log").exists());
        drop(logger);
        let _ = fs::remove_dir_all(&dir);
    }
}
