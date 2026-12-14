//! Carry the replaced executable's owner and mode over to the staged file,
//! so an update run by another account (sudo) does not hand the binary to
//! that account or widen who may run or change it. A custom Windows access
//! list is not carried over yet; see `AGENTS.md`.

use std::fs::File;
use std::io;
use std::path::Path;

#[cfg(unix)]
pub(crate) fn copy_owner(current: &Path, staged_file: &File) -> io::Result<()> {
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

#[cfg(not(unix))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "same signature as the Unix version, which can fail"
)]
pub(crate) fn copy_owner(_current: &Path, _staged_file: &File) -> io::Result<()> {
    Ok(())
}
