//! Download, verify, unpack, and swap. The archive digest is compared
//! against `SHA256SUMS.txt` before a single entry is read.

use crate::archive::extract_binary;
use crate::events::failures;
use crate::install::Platform;
use crate::install_kind::InstallKind;
use crate::policy;
use crate::sums::{MAX_SUMS_BYTES, Sums, digests_match};
use crate::swap::swap_executable;
use crate::transport::{self, Limits, UpdateTransport, bad_response};
use crate::version::Version;
use http::Method;
use std::path::Path;
use std::time::Duration;
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};
use timbre_edge_http::sha256_hex;

/// Largest release archive downloaded.
pub const MAX_ARCHIVE_BYTES: usize = 256 * 1024 * 1024;

const SUMS_LIMITS: Limits = Limits {
    max_bytes: MAX_SUMS_BYTES,
    timeout: Duration::from_secs(30),
};
const ARCHIVE_LIMITS: Limits = Limits {
    max_bytes: MAX_ARCHIVE_BYTES,
    timeout: Duration::from_mins(15),
};

fn download_for(
    transport: &dyn UpdateTransport,
    repo: policy::ReleaseRepo,
    version: &Version,
    asset: &str,
    limits: Limits,
) -> Fallible<Vec<u8>> {
    let url = policy::asset_url_for(repo, version, asset)?;
    let response = transport::fetch(transport, &Method::GET, url, &[], limits)?;
    if response.status != 200 {
        return Err(bad_response(format!("{asset}: status {}", response.status)));
    }
    Ok(response.body.to_vec())
}

/// Fetch `asset` from `repo`'s `version` release and verify its SHA-256 digest
/// against that release's `SHA256SUMS.txt` before returning the raw archive bytes.
///
/// # Errors
/// Returns `update.sums_invalid`, `update.hash_mismatch`, or a download failure.
pub fn download_verified_archive_for_repo(
    transport: &dyn UpdateTransport,
    repo: policy::ReleaseRepo,
    version: &Version,
    asset: &str,
) -> Fallible<Vec<u8>> {
    let sums_bytes = download_for(transport, repo, version, "SHA256SUMS.txt", SUMS_LIMITS)?;
    let sums_text = std::str::from_utf8(&sums_bytes)
        .map_err(|_| bad_response("SHA256SUMS.txt is not UTF-8"))?;
    let sums = Sums::parse(sums_text)?;
    let expected = sums.digest_of(asset).ok_or_else(|| {
        Box::new(
            ClientFailure::new(
                failures::SUMS_INVALID,
                RecoveryKind::Internal,
                "The release checksum list does not cover this platform.",
            )
            .with_detail(asset.to_owned()),
        )
    })?;
    let archive = download_for(transport, repo, version, asset, ARCHIVE_LIMITS)?;
    let actual = sha256_hex(&archive);
    if !digests_match(expected, &actual) {
        return Err(Box::new(
            ClientFailure::new(
                failures::HASH_MISMATCH,
                RecoveryKind::Internal,
                "The downloaded release archive does not match its published checksum.",
            )
            .with_detail(format!("{asset}: expected {expected}, got {actual}")),
        ));
    }
    Ok(archive)
}

/// Fetch the `version` archive for `platform`, check it against the
/// release's `SHA256SUMS.txt`, and return the executable inside.
///
/// # Errors
/// Returns `update.sums_invalid`, `update.hash_mismatch` (before any
/// unpacking), `update.archive_invalid`, or a download failure.
pub fn download_verified_binary(
    transport: &dyn UpdateTransport,
    version: &Version,
    platform: &Platform,
) -> Fallible<Vec<u8>> {
    let asset = platform.asset_name(&version.tag());
    let archive = download_verified_archive_for_repo(
        transport,
        policy::ReleaseRepo::Client,
        version,
        &asset,
    )?;
    extract_binary(&archive, platform.archive, platform.binary)
}

/// Replace the standalone executable at `exe` with the verified `version`.
///
/// # Errors
/// Returns `update.managed_install` for package-manager installs,
/// `update.not_newer` for a non-upgrade, or any verification or swap failure.
pub fn apply_update(
    transport: &dyn UpdateTransport,
    version: &Version,
    current: &Version,
    platform: &Platform,
    exe: &Path,
) -> Fallible {
    let kind = InstallKind::detect(exe);
    if kind.is_managed() {
        let advice = kind.command().or(kind.hint()).unwrap_or_default();
        return Err(Box::new(
            ClientFailure::new(
                failures::MANAGED_INSTALL,
                RecoveryKind::Internal,
                format!("{} manages this install. {advice}", kind.label()),
            )
            .with_detail(advice.to_owned()),
        ));
    }
    if version <= current {
        return Err(Box::new(ClientFailure::new(
            failures::NOT_NEWER,
            RecoveryKind::Internal,
            "The offered release is not newer than this build.",
        )));
    }
    let binary = download_verified_binary(transport, version, platform)?;
    swap_executable(exe, &binary)
}
