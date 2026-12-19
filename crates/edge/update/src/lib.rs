//! Tier-1 verified self-update of `timbre-desktop`: release lookup with an
//! `ETag` cache, HTTPS-only GitHub allowlist checked on every redirect hop,
//! `SHA256SUMS.txt` verification before unpacking, entry-checked archive
//! reading, and the `.old` executable swap.

mod apply;
mod archive;
mod cache;
mod check;
mod events;
mod install;
mod install_kind;
mod notes;
mod owner;
pub mod policy;
mod sums;
mod swap;
mod transport;
mod version;

pub use apply::{
    MAX_ARCHIVE_BYTES, apply_update, download_verified_archive_for_repo, download_verified_binary,
};
pub use archive::{ArchiveKind, MAX_BINARY_BYTES, entry_path_ok, extract_binary, extract_matching};
pub use cache::{CHECK_INTERVAL_SECS, NO_UPDATE_CHECK_ENV, UpdateCache, env_disabled};
pub use check::{CheckSource, LatestRelease, check_latest, latest_version_for_repo};
pub use events::{failures, log_events};
pub use install::Platform;
pub use install_kind::{HOMEBREW_PREFIX_ENV, InstallKind, running_exe};
pub use notes::{bundled_notes_for, extract_bullets};
pub use policy::ReleaseRepo;
pub use sums::{Sums, digests_match};
pub use swap::{RELAUNCH_WAIT_ENV, relaunch, remove_stale, swap_executable};
pub use transport::UpdateTransport;
pub use version::{Version, is_newer};

/// Version of this build.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
