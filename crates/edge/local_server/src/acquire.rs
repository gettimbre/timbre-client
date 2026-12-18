//! Verified acquisition and discovery of the local `timbre` binary and
//! `timbre-providers` plugins from official GitHub Releases.

use crate::config::{discover_plugins, ensure_private_dir, plugin_id_from_file_name, write_atomic};
use crate::events::{failures, log_events};
use std::path::{Path, PathBuf};
use timbre_client_kernel::{ClientFailure, Fallible, Level, LogValue, Logger, RecoveryKind};
use timbre_edge_update::{
    ArchiveKind, CURRENT_VERSION, ReleaseRepo, UpdateTransport, download_verified_archive_for_repo,
    extract_binary, extract_matching, latest_version_for_repo,
};

/// Optional environment override pointing directly at a local `timbre` binary.
pub const SERVER_BIN_ENV: &str = "TIMBRE_LOCAL_SERVER_BIN";
/// Optional environment override pointing at a directory of `provider-*` binaries.
pub const PLUGINS_DIR_ENV: &str = "TIMBRE_LOCAL_PLUGINS_DIR";

/// Names the client version that installed the files next to it.
const STAMP_FILE: &str = ".client-version";

fn is_current(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(STAMP_FILE)).is_ok_and(|stamp| stamp.trim() == CURRENT_VERSION)
}

fn mark_current(dir: &Path) {
    let _ = std::fs::write(dir.join(STAMP_FILE), CURRENT_VERSION);
}

#[derive(Clone, Copy)]
struct TargetSpec {
    triple: &'static str,
    archive: ArchiveKind,
    server_binary: &'static str,
}

const fn current_target() -> Option<TargetSpec> {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some(TargetSpec {
            triple: "x86_64-pc-windows-msvc",
            archive: ArchiveKind::Zip,
            server_binary: "timbre.exe",
        })
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TargetSpec {
            triple: "x86_64-unknown-linux-gnu",
            archive: ArchiveKind::TarGz,
            server_binary: "timbre",
        })
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TargetSpec {
            triple: "aarch64-apple-darwin",
            archive: ArchiveKind::TarGz,
            server_binary: "timbre",
        })
    } else {
        None
    }
}

const fn server_binary_name() -> &'static str {
    if cfg!(windows) {
        "timbre.exe"
    } else {
        "timbre"
    }
}

/// Locate an existing `timbre` binary or download and verify the latest
/// official release into `<root>/bin/timbre[.exe]`.
///
/// Resolution order:
/// 1. `TIMBRE_LOCAL_SERVER_BIN` environment variable
/// 2. Sibling `timbre[.exe]` next to the running `timbre-desktop` executable
/// 3. Managed `<root>/bin/timbre[.exe]`, refreshed once after a client update
/// 4. `timbre[.exe]` on `PATH`
/// 5. Verified download from `gettimbre/timbre` GitHub Releases
///
/// # Errors
/// Returns `local_server.binary_missing` on unsupported platforms or propagates
/// download/verification/I/O failures.
pub(crate) fn resolve_or_download_server(
    root: &Path,
    transport: &dyn UpdateTransport,
    logger: &dyn Logger,
) -> Fallible<PathBuf> {
    if let Some(env_path) = std::env::var_os(SERVER_BIN_ENV)
        && !env_path.is_empty()
    {
        let path = PathBuf::from(env_path);
        if path.is_file() {
            return Ok(path);
        }
        return Err(Box::new(
            ClientFailure::new(
                failures::BINARY_MISSING,
                RecoveryKind::Internal,
                "The configured TIMBRE_LOCAL_SERVER_BIN file does not exist.",
            )
            .with_detail(path.display().to_string()),
        ));
    }

    let bin_name = server_binary_name();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(bin_name);
        if sibling.is_file() {
            return Ok(sibling);
        }
    }

    let managed = root.join("bin").join(bin_name);
    if managed.is_file() {
        let bin_dir = root.join("bin");
        if !is_current(&bin_dir)
            && let Some(target) = current_target()
        {
            // The installed server still works, so a failed download only waits
            // for the next start.
            match download_server(&managed, target, transport, logger) {
                Ok(()) => mark_current(&bin_dir),
                Err(err) => refresh_failed(ReleaseRepo::Server, &err, logger),
            }
        }
        return Ok(managed);
    }

    if let Some(found) = find_on_path(bin_name) {
        return Ok(found);
    }

    let Some(target) = current_target() else {
        return Err(Box::new(ClientFailure::new(
            failures::BINARY_MISSING,
            RecoveryKind::Internal,
            "No prebuilt local Timbre server exists for this platform.",
        )));
    };
    download_server(&managed, target, transport, logger)?;
    mark_current(&root.join("bin"));
    Ok(managed)
}

fn refresh_failed(repo: ReleaseRepo, err: &ClientFailure, logger: &dyn Logger) {
    logger.emit(
        Level::Warn,
        log_events::REFRESH_FAILED,
        &[
            ("repo", repo.slug().log_value()),
            ("code", err.code.as_str().log_value()),
            ("detail", err.public_message.as_str().log_value()),
        ],
    );
}

fn download_server(
    managed: &Path,
    target: TargetSpec,
    transport: &dyn UpdateTransport,
    logger: &dyn Logger,
) -> Fallible {
    logger.emit(
        Level::Info,
        log_events::DOWNLOAD_STARTED,
        &[("repo", ReleaseRepo::Server.slug().log_value())],
    );
    let version = latest_version_for_repo(transport, ReleaseRepo::Server)?;
    let asset = format!(
        "timbre-{}-{}.{}",
        version.tag(),
        target.triple,
        target.archive.extension()
    );
    let archive =
        download_verified_archive_for_repo(transport, ReleaseRepo::Server, &version, &asset)?;
    let binary = extract_binary(&archive, target.archive, target.server_binary)?;
    write_atomic(managed, &binary, true)?;
    Ok(())
}

/// Ensure a plugins directory exists and populate it from verified
/// `gettimbre/timbre-providers` GitHub Releases if empty or installed by
/// another client version.
///
/// Download errors are logged and do not block starting the local server so
/// offline restarts and local-library usage continue working.
pub(crate) fn ensure_plugins_dir(
    root: &Path,
    transport: &dyn UpdateTransport,
    logger: &dyn Logger,
) -> PathBuf {
    if let Some(env_dir) = std::env::var_os(PLUGINS_DIR_ENV)
        && !env_dir.is_empty()
    {
        return PathBuf::from(env_dir);
    }
    let plugins_dir = root.join("plugins");
    if ensure_private_dir(&plugins_dir).is_err() {
        return plugins_dir;
    }
    let already_installed = discover_plugins(&plugins_dir).is_ok_and(|list| !list.is_empty());
    if already_installed && is_current(&plugins_dir) {
        return plugins_dir;
    }
    let downloaded = download_providers(&plugins_dir, transport, logger);
    if downloaded.is_ok() {
        mark_current(&plugins_dir);
    }
    if let Err(err) = downloaded {
        logger.emit(
            Level::Warn,
            log_events::PLUGINS_WARNING,
            &[
                ("code", err.code.as_str().log_value()),
                ("detail", err.public_message.as_str().log_value()),
            ],
        );
    }
    plugins_dir
}

fn download_providers(
    plugins_dir: &Path,
    transport: &dyn UpdateTransport,
    logger: &dyn Logger,
) -> Fallible {
    let Some(target) = current_target() else {
        return Ok(());
    };
    logger.emit(
        Level::Info,
        log_events::DOWNLOAD_STARTED,
        &[("repo", ReleaseRepo::Providers.slug().log_value())],
    );
    let version = latest_version_for_repo(transport, ReleaseRepo::Providers)?;
    let asset = format!(
        "timbre-providers-{}-{}.{}",
        version.tag(),
        target.triple,
        target.archive.extension()
    );
    let archive =
        download_verified_archive_for_repo(transport, ReleaseRepo::Providers, &version, &asset)?;
    let extracted = extract_matching(&archive, target.archive, |name| {
        plugin_id_from_file_name(name).is_some()
    })?;
    for (name, bytes) in extracted {
        write_atomic(&plugins_dir.join(name), &bytes, true)?;
    }
    Ok(())
}

fn find_on_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}
