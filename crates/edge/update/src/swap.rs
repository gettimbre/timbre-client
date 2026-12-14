//! The `.old` rename dance. Windows refuses to overwrite or delete a running
//! executable but lets it be renamed, so the live file moves aside to
//! `<exe>.old` and the staged file takes its name; the `.old` is removed on
//! the next start.

use crate::events::failures;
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

fn write_staged(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if path.exists() {
        fs::remove_file(path)?;
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Put `bytes` in place of `exe`, keeping the previous file as `<exe>.old`.
///
/// # Errors
/// Returns `update.install_failed`; on a failed final rename the previous
/// executable is moved back.
pub fn swap_executable(exe: &Path, bytes: &[u8]) -> Fallible {
    let staged = sibling(exe, ".new");
    write_staged(&staged, bytes).map_err(|err| failed("stage", &err))?;
    let old = sibling(exe, ".old");
    if old.exists() && fs::remove_file(&old).is_err() {
        // A previous .old can still be running; it can be renamed but not deleted.
        let parked = sibling(exe, &format!(".{}.old", nanos()));
        fs::rename(&old, &parked).map_err(|err| failed("park previous .old", &err))?;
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

/// Remove `<exe>.old`, `<exe>.<n>.old`, and `<exe>.new` leftovers next to
/// `exe`, returning how many went away. Files still locked stay for later.
pub fn remove_stale(exe: &Path) -> usize {
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name().and_then(|n| n.to_str())) else {
        return 0;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let prefix = format!("{name}.");
    let staged = format!("{name}.new");
    let mut removed = 0;
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(candidate) = file_name.to_str() else {
            continue;
        };
        let stale = candidate == staged
            || (candidate.starts_with(&prefix)
                && Path::new(candidate)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("old")));
        let is_file = entry.file_type().is_ok_and(|t| t.is_file());
        if stale && is_file && fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Start `exe` again with this process's arguments.
///
/// # Errors
/// Returns `update.install_failed` when the new process cannot start.
pub fn relaunch(exe: &Path) -> Fallible {
    std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .spawn()
        .map(drop)
        .map_err(|err| failed("relaunch", &err))
}
