//! The `.old` rename dance. Windows refuses to overwrite or delete a running
//! executable but lets it be renamed, so the live file moves aside to
//! `<exe>.old` and the staged file takes its name; the `.old` is removed on
//! the next start.

use crate::events::failures;
use crate::owner;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};

fn failed(step: &str, err: &std::io::Error) -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            failures::INSTALL_FAILED,
            RecoveryKind::Internal,
            "The update could not be installed.",
        )
        .with_detail(format!("{step}: {err}")),
    )
}

fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.file_name().map_or_else(OsString::new, OsString::from);
    name.push(suffix);
    exe.with_file_name(name)
}

fn nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

/// Held for the whole swap; a second updater on the same file gives up
/// instead of renaming over a half-written staged file.
fn lock(exe: &Path) -> Fallible<fs::File> {
    let path = sibling(exe, ".update.lock");
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|err| failed("open lock", &err))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => Err(Box::new(
            ClientFailure::new(
                failures::INSTALL_FAILED,
                RecoveryKind::Internal,
                "Another update of this copy of Timbre is already running.",
            )
            .with_detail(path.display().to_string()),
        )),
        Err(fs::TryLockError::Error(err)) => Err(failed("lock", &err)),
    }
}

fn write_staged(path: &Path, bytes: &[u8], current: &Path) -> std::io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    owner::copy_owner(current, &file)
}

/// `<exe>.old` or a parked `<exe>.<n>.old`.
fn is_old_copy(exe_name: &str, candidate: &str) -> bool {
    candidate
        .strip_prefix(exe_name)
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| rest.strip_suffix("old"))
        .is_some_and(|middle| {
            middle.is_empty()
                || middle
                    .strip_suffix('.')
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// When `exe` is gone but `.old` copies are next to it (a swap stopped
/// between its two renames), rename the newest one back.
fn restore_missing(exe: &Path) -> std::io::Result<()> {
    if fs::symlink_metadata(exe).is_ok() {
        return Ok(());
    }
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name().and_then(|n| n.to_str())) else {
        return Ok(());
    };
    let newest = fs::read_dir(dir)?
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|n| is_old_copy(name, n))
        })
        .filter_map(|entry| {
            let meta = entry.metadata().ok().filter(fs::Metadata::is_file)?;
            Some((meta.modified().ok()?, entry.path()))
        })
        .max_by_key(|(modified, _)| *modified);
    match newest {
        Some((_, old)) => fs::rename(old, exe),
        None => Ok(()),
    }
}

/// Put `bytes` in place of `exe`, keeping the previous file as `<exe>.old`.
///
/// On Unix the target is hard-linked to `.old` and the staged file renamed
/// over it, so `exe` always exists. Windows cannot rename over a running
/// executable, so there `exe` is missing between the two renames; a missing
/// `exe` is restored from the newest `.old` before the next swap and at
/// start-up.
///
/// # Errors
/// Returns `update.install_failed`; on a failed final rename the previous
/// executable is moved back.
pub fn swap_executable(exe: &Path, bytes: &[u8]) -> Fallible {
    let _lock = lock(exe)?;
    let old = sibling(exe, ".old");
    restore_missing(exe).map_err(|err| failed("restore .old", &err))?;
    let staged = sibling(exe, &format!(".{}-{}.new", std::process::id(), nanos()));
    if let Err(err) = write_staged(&staged, bytes, exe) {
        let _ = fs::remove_file(&staged);
        return Err(failed("stage", &err));
    }
    if old.exists() && fs::remove_file(&old).is_err() {
        // A previous .old can still be running; it can be renamed but not deleted.
        let parked = sibling(exe, &format!(".{}.old", nanos()));
        if let Err(err) = fs::rename(&old, &parked) {
            let _ = fs::remove_file(&staged);
            return Err(failed("park previous .old", &err));
        }
    }
    if cfg!(unix) && fs::hard_link(exe, &old).is_ok() {
        if let Err(err) = fs::rename(&staged, exe) {
            let _ = fs::remove_file(&old);
            let _ = fs::remove_file(&staged);
            return Err(failed("move update in", &err));
        }
        return Ok(());
    }
    if let Err(err) = fs::rename(exe, &old) {
        let _ = fs::remove_file(&staged);
        return Err(failed("move current aside", &err));
    }
    if let Err(err) = fs::rename(&staged, exe) {
        let _ = fs::rename(&old, exe);
        let _ = fs::remove_file(&staged);
        return Err(failed("move update in", &err));
    }
    Ok(())
}

/// Put back an `exe` an interrupted swap left missing, then remove
/// `<exe>.old`, `<exe>.<n>.old`, and `<exe>.<id>.new` leftovers next to
/// `exe`, returning how many went away. Files still locked stay for later,
/// and nothing is touched while another update holds the lock.
pub fn remove_stale(exe: &Path) -> usize {
    let Ok(_lock) = lock(exe) else {
        return 0;
    };
    if restore_missing(exe).is_err() {
        return 0;
    }
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name().and_then(|n| n.to_str())) else {
        return 0;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let prefix = format!("{name}.");
    let mut removed = 0;
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(candidate) = file_name.to_str() else {
            continue;
        };
        let stale = candidate.starts_with(&prefix)
            && Path::new(candidate).extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("old") || ext.eq_ignore_ascii_case("new")
            });
        let is_file = entry.file_type().is_ok_and(|t| t.is_file());
        if stale && is_file && fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Environment flag set on a relaunched self-updated process so it waits
/// briefly for the exiting instance to release its advisory lock.
pub const RELAUNCH_WAIT_ENV: &str = "TIMBRE_RELAUNCH_WAIT";

/// Start `exe` again with this process's arguments.
///
/// # Errors
/// Returns `update.install_failed` when the new process cannot start.
pub fn relaunch(exe: &Path) -> Fallible {
    std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .env(RELAUNCH_WAIT_ENV, "1")
        .spawn()
        .map(drop)
        .map_err(|err| failed("relaunch", &err))
}
