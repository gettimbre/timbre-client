//! Redacted copy of the sidecar's output in the client's logs folder.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use timbre_client_kernel::Redactor;
use timbre_edge_diagnostics::RotatingFile;

const MAX_BYTES: u64 = 5 * 1024 * 1024;
const FILES: usize = 3;

/// Shared by the threads reading stdout and stderr.
#[derive(Clone)]
pub(crate) struct SidecarLog {
    file: Arc<Mutex<RotatingFile>>,
    redactor: Arc<Redactor>,
}

impl SidecarLog {
    pub(crate) fn open(path: &Path) -> Self {
        Self {
            file: Arc::new(Mutex::new(RotatingFile::open(
                path.to_path_buf(),
                MAX_BYTES,
                FILES,
            ))),
            redactor: Arc::new(Redactor::from_env()),
        }
    }

    pub(crate) fn write(&self, line: &str) {
        let mut clean = self.redactor.apply(line.trim_end());
        clean.push('\n');
        self.file
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .write_line(&clean);
    }

    /// Copy `source` until it closes, so the sidecar never blocks on a full pipe.
    pub(crate) fn drain(&self, source: impl Read) {
        let mut reader = BufReader::new(source);
        let mut raw = Vec::new();
        loop {
            raw.clear();
            match reader.read_until(b'\n', &mut raw) {
                Ok(0) | Err(_) => return,
                Ok(_) => self.write(&String::from_utf8_lossy(&raw)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SidecarLog;

    #[test]
    fn server_output_is_redacted_before_it_reaches_disk() {
        let dir = std::env::temp_dir().join(format!("timbre_sidecar_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("local-server.log");
        let log = SidecarLog::open(&path);
        log.drain(
            concat!(
                "{\"event\":\"http.listening\",\"addr\":\"127.0.0.1:41234\"}\n",
                "{\"event\":\"auth\",\"x-timbre-key\":\"S3cr3tValue9xQ\",\"n\":1}\n",
                "GET /rest/stream?t=S3cr3tValue9xQ\n",
            )
            .as_bytes(),
        );
        let text = std::fs::read_to_string(&path).expect("log");
        assert_eq!(text.lines().count(), 3);
        assert!(
            text.contains("127.0.0.1:41234") && !text.contains("S3cr3t"),
            "{text}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
