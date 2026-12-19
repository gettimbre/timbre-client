//! Single-instance advisory file lock backed by `std::fs::File::try_lock`.
//!
//! The lock file is never unlinked in `Drop`: unlinking would race with a
//! second process opening a fresh inode for the same path. The OS kernel
//! releases the advisory lock automatically on exit or crash.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LOCK_FILE_NAME: &str = "timbre.instance.lock";
const RELAUNCH_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
const RELAUNCH_POLL_INTERVAL: Duration = Duration::from_millis(50);

pub(crate) enum InstanceLock {
    Acquired(File),
    AlreadyRunning,
    Failed(io::Error),
}

pub(crate) fn acquire(data_dir: &Path) -> InstanceLock {
    acquire_at(&lock_path(data_dir))
}

/// Acquire the instance lock, retrying briefly when relaunched after a
/// self-update so the exiting process has time to drop its file handle.
pub(crate) fn acquire_for_startup(data_dir: &Path, wait_on_relaunch: bool) -> InstanceLock {
    if !wait_on_relaunch {
        return acquire(data_dir);
    }
    let deadline = Instant::now() + RELAUNCH_WAIT_TIMEOUT;
    loop {
        match acquire(data_dir) {
            InstanceLock::AlreadyRunning if Instant::now() < deadline => {
                std::thread::sleep(RELAUNCH_POLL_INTERVAL);
            }
            outcome => return outcome,
        }
    }
}

fn lock_path(data_dir: &Path) -> PathBuf {
    data_dir.join(LOCK_FILE_NAME)
}

fn acquire_at(path: &Path) -> InstanceLock {
    if let Some(parent) = path.parent()
        && let Err(err) = fs::create_dir_all(parent)
    {
        return InstanceLock::Failed(err);
    }
    let file = match OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
    {
        Ok(file) => file,
        Err(err) => return InstanceLock::Failed(err),
    };
    match file.try_lock() {
        Ok(()) => InstanceLock::Acquired(file),
        Err(TryLockError::WouldBlock) => InstanceLock::AlreadyRunning,
        Err(TryLockError::Error(err)) => InstanceLock::Failed(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_lock_dir(label: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "timbre-instance-lock-{label}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn second_instance_sees_already_running_and_reacquires_after_drop() {
        let dir = temp_lock_dir("basic");
        let path = lock_path(&dir);

        let first = match acquire(&dir) {
            InstanceLock::Acquired(file) => file,
            InstanceLock::AlreadyRunning => panic!("first lock must succeed"),
            InstanceLock::Failed(err) => panic!("first lock failed: {err}"),
        };
        assert!(matches!(acquire(&dir), InstanceLock::AlreadyRunning));

        drop(first);
        assert!(
            path.exists(),
            "lock file must stay on disk across release to avoid unlink races"
        );
        assert!(matches!(acquire(&dir), InstanceLock::Acquired(_)));

        let _ = fs::remove_dir_all(&dir);
    }
}
