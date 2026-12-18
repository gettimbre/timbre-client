//! Crash files written by the panic hook and picked up by the next start.

use crate::report::ProblemReport;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const PREFIX: &str = "pending-crash-";
/// Crash files kept; a crash loop must not fill the disk.
const MAX_PENDING: usize = 10;

static SEQ: AtomicU32 = AtomicU32::new(0);

/// A stored crash waiting to be sent.
#[derive(Clone, Debug)]
pub struct PendingCrash {
    path: PathBuf,
    /// The redacted report.
    pub report: ProblemReport,
}

impl PendingCrash {
    /// File name; names sort by time.
    #[must_use]
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned())
    }

    /// Delete the file once the report was delivered.
    pub fn discard(&self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Write `report` as `pending-crash-<unix>-<pid>-<n>.json` in `dir`.
///
/// # Errors
/// Returns the I/O error of the write.
pub fn store_pending(dir: &Path, at: u64, report: &ProblemReport) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let files = pending_files(dir);
    for old in files
        .iter()
        .take((files.len() + 1).saturating_sub(MAX_PENDING))
    {
        let _ = fs::remove_file(old);
    }
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!(
        "{PREFIX}{at:012}-{}-{seq}.json",
        std::process::id()
    ));
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&path)?;
    file.write_all(report.to_json().as_bytes())?;
    file.sync_all()?;
    Ok(path)
}

fn pending_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with(PREFIX) && name.ends_with(".json")
        })
        .map(|entry| entry.path())
        .collect();
    files.sort();
    files
}

/// Stored crashes, oldest first. Unreadable files are removed.
#[must_use]
pub fn pending_crashes(dir: &Path) -> Vec<PendingCrash> {
    let mut out = Vec::new();
    for path in pending_files(dir) {
        let parsed = fs::read_to_string(&path)
            .ok()
            .and_then(|text| ProblemReport::from_json(&text));
        match parsed {
            Some(report) => out.push(PendingCrash { path, report }),
            None => {
                let _ = fs::remove_file(&path);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::Summary;
    use timbre_client_kernel::Redactor;

    #[test]
    fn crashes_survive_a_restart_and_stay_bounded() {
        let dir = std::env::temp_dir().join(format!("timbre_pending_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert!(pending_crashes(&dir).is_empty());
        for n in 0..12_u64 {
            let report = ProblemReport::crash(
                &Summary::default(),
                &format!("boom {n}"),
                "a.rs:1",
                "bt",
                &Redactor::default(),
            );
            store_pending(&dir, n, &report).expect("store");
        }
        fs::write(dir.join("pending-crash-broken.json"), "{").expect("broken file");
        let found = pending_crashes(&dir);
        assert_eq!(found.len(), MAX_PENDING);
        assert!(found[9].report.to_json().contains("boom 11"));
        found[0].discard();
        assert_eq!(pending_crashes(&dir).len(), MAX_PENDING - 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
