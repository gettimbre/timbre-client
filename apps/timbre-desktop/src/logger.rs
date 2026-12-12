//! Rolling-file and stderr logger for the desktop binary. Lines are formatted
//! on the caller's thread and written by one background thread, so a slow disk
//! never stalls the UI thread or an audio worker.

use crate::events::log_events;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use timbre_client_kernel::{Level, LogEvent, Logger, Value};

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
const QUEUE_LINES: usize = 1024;
const LEVEL_ENV: &str = "TIMBRE_LOG";
const FLUSH_WAIT: Duration = Duration::from_secs(2);

enum Msg {
    Line(String),
    Flush(SyncSender<()>),
}

struct LogFileState {
    path: PathBuf,
    prev_path: PathBuf,
    file: Option<File>,
    written_bytes: u64,
}

impl LogFileState {
    fn open(data_dir: &Path) -> Self {
        let log_dir = data_dir.join("logs");
        let _ = fs::create_dir_all(&log_dir);
        let path = log_dir.join("timbre.log");
        let prev_path = log_dir.join("timbre.log.prev");
        let mut state = Self {
            path,
            prev_path,
            file: None,
            written_bytes: 0,
        };
        state.reopen();
        state
    }

    fn reopen(&mut self) {
        let mut options = OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&self.path).ok();
        // `mode` applies only on create; a log left by an older build keeps
        // its old bits otherwise.
        #[cfg(unix)]
        if let Some(f) = file.as_ref() {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
        }
        self.written_bytes = file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .map_or(0, |m| m.len());
        self.file = file;
    }

    fn write_line(&mut self, line: &str) {
        let next_bytes = self
            .written_bytes
            .saturating_add(u64::try_from(line.len()).unwrap_or(u64::MAX));
        if next_bytes > MAX_LOG_BYTES {
            self.file = None;
            let _ = fs::remove_file(&self.prev_path);
            let _ = fs::rename(&self.path, &self.prev_path);
            self.reopen();
        }
        if self.file.is_none() {
            self.reopen();
        }
        if let Some(file) = self.file.as_mut()
            && file.write_all(line.as_bytes()).is_ok()
        {
            let _ = file.flush();
            self.written_bytes = self
                .written_bytes
                .saturating_add(u64::try_from(line.len()).unwrap_or(0));
        }
    }
}

fn write_out(file: &Mutex<LogFileState>, line: &str) {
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
    file: Arc<Mutex<LogFileState>>,
    queue: Option<SyncSender<Msg>>,
    writer: Option<JoinHandle<()>>,
    dropped: Arc<AtomicU64>,
}

impl DesktopLogger {
    pub(crate) fn new(data_dir: &Path) -> Self {
        let raw = std::env::var(LEVEL_ENV).ok();
        Self::with_threshold(data_dir, threshold_from(raw.as_deref()))
    }

    fn with_threshold(data_dir: &Path, threshold: Level) -> Self {
        let file = Arc::new(Mutex::new(LogFileState::open(data_dir)));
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

fn drain(rx: &Receiver<Msg>, file: &Mutex<LogFileState>, dropped: &AtomicU64) {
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
    use super::{DesktopLogger, threshold_from};
    use crate::events::log_events;
    use std::fs;
    use timbre_client_kernel::{Level, LogValue, Logger};

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("timbre_log_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn desktop_logger_persists_structured_lines_to_rolling_file() {
        let dir = temp_dir("persist");
        let logger = DesktopLogger::with_threshold(&dir, Level::Info);
        logger.emit(
            Level::Info,
            log_events::HOST_STARTED,
            &[("ok", true.log_value())],
        );
        logger.flush();
        let contents = fs::read_to_string(dir.join("logs").join("timbre.log")).expect("log file");
        assert!(contents.contains("[Info] desktop.host_started ok=Bool(true)"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn log_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("mode");
        let logger = DesktopLogger::with_threshold(&dir, Level::Info);
        logger.flush();
        let mode = fs::metadata(dir.join("logs").join("timbre.log"))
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
        let logger = DesktopLogger::with_threshold(&dir, Level::Info);
        assert!(!logger.enabled(Level::Debug, log_events::HOST_STARTED));
        assert!(logger.enabled(Level::Warn, log_events::HOST_STARTED));
        logger.emit(Level::Debug, log_events::STREAM_FINISHED, &[]);
        logger.emit(Level::Error, log_events::HOST_START_FAILED, &[]);
        drop(logger);
        let contents = fs::read_to_string(dir.join("logs").join("timbre.log")).expect("log file");
        assert!(!contents.contains("desktop.stream_finished"));
        assert!(contents.contains("[Error] desktop.host_start_failed"));
        let _ = fs::remove_dir_all(&dir);
    }
}
