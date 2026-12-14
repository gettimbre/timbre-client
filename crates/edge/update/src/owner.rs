//! Carry the replaced executable's owner, mode and access list over to the
//! staged file, so an update run by another account (sudo, an elevated
//! shell) does not hand the binary to that account or widen who may run or
//! change it.

use std::fs::File;
use std::io;
use std::path::Path;

#[cfg(unix)]
pub(crate) fn copy_owner(current: &Path, _staged: &Path, staged_file: &File) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, fchown};
    let meta = std::fs::metadata(current)?;
    let ours = staged_file.metadata()?;
    if (meta.uid(), meta.gid()) != (ours.uid(), ours.gid()) {
        fchown(staged_file, Some(meta.uid()), Some(meta.gid())).map_err(|err| {
            io::Error::new(
                err.kind(),
                format!(
                    "cannot give the new file the owner {}:{} of the current one ({err})",
                    meta.uid(),
                    meta.gid()
                ),
            )
        })?;
    }
    staged_file.set_permissions(std::fs::Permissions::from_mode(meta.mode() & 0o7777))
}

/// `PowerShell` copies only the access list (`Access` section) through the
/// .NET `File` API, which needs no module autoload; the paths travel in
/// environment variables so no path is parsed as script text.
#[cfg(windows)]
const COPY_ACL: &str = "$ErrorActionPreference = 'Stop'; \
    $src = [IO.File]::GetAccessControl($env:TIMBRE_ACL_SRC, 'Access'); \
    $dst = [IO.File]::GetAccessControl($env:TIMBRE_ACL_DST, 'Access'); \
    $dst.SetSecurityDescriptorSddlForm($src.GetSecurityDescriptorSddlForm('Access'), 'Access'); \
    [IO.File]::SetAccessControl($env:TIMBRE_ACL_DST, $dst)";

#[cfg(windows)]
pub(crate) fn copy_owner(current: &Path, staged: &Path, _staged_file: &File) -> io::Result<()> {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let shell = Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let out = std::process::Command::new(shell)
        .args(["-NoProfile", "-NonInteractive", "-Command", COPY_ACL])
        .env("TIMBRE_ACL_SRC", current)
        .env("TIMBRE_ACL_DST", staged)
        // A PowerShell 7 parent's module path breaks 5.1's built-in modules.
        .env_remove("PSModulePath")
        .stdin(std::process::Stdio::null())
        .output()?;
    if out.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "cannot copy the access list of the current file: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )))
    }
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn copy_owner(_current: &Path, _staged: &Path, _staged_file: &File) -> io::Result<()> {
    Ok(())
}
