//! Pull the one executable out of a verified release archive. Every entry is
//! checked first; a single traversal, absolute, or link entry rejects the
//! whole archive even when the executable itself looks fine.

use crate::events::failures;
use flate2::read::GzDecoder;
use std::io::{Cursor, Read};
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};

/// Largest executable accepted out of an archive.
pub const MAX_BINARY_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ENTRIES: usize = 64;
const S_IFMT: u32 = 0o170_000;
const S_IFLNK: u32 = 0o120_000;

/// Container format of a release archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveKind {
    /// `.zip` (Windows builds).
    Zip,
    /// `.tar.gz` (Linux and macOS builds).
    TarGz,
}

impl ArchiveKind {
    /// File extension used in asset names.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::TarGz => "tar.gz",
        }
    }
}

fn invalid(detail: impl Into<String>) -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            failures::ARCHIVE_INVALID,
            RecoveryKind::Internal,
            "The downloaded update archive is not safe to unpack.",
        )
        .with_detail(detail.into()),
    )
}

/// `true` for a relative path made of plain components only.
pub fn entry_path_ok(name: &str) -> bool {
    if name.is_empty() || name.len() > 255 || name.contains('\0') {
        return false;
    }
    if name.starts_with('/') || name.starts_with('\\') || name.contains(':') {
        return false;
    }
    let trimmed = name.strip_suffix('/').unwrap_or(name);
    trimmed
        .split(['/', '\\'])
        .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Return the bytes of the root-level entry named `binary`.
///
/// # Errors
/// Returns `update.archive_invalid` for any unsafe entry, a missing or
/// duplicated executable, an oversized executable, or a corrupt archive.
pub fn extract_binary(bytes: &[u8], kind: ArchiveKind, binary: &str) -> Fallible<Vec<u8>> {
    match kind {
        ArchiveKind::Zip => extract_zip(bytes, binary),
        ArchiveKind::TarGz => extract_tar_gz(bytes, binary),
    }
}

/// Return all root-level regular file entries whose names match `predicate`.
///
/// Every entry in the archive is validated for traversal, symlinks, and count
/// before any matching file is returned.
///
/// # Errors
/// Returns `update.archive_invalid` for any unsafe entry, duplicate matching
/// names, an oversized entry, or a corrupt archive.
pub fn extract_matching(
    bytes: &[u8],
    kind: ArchiveKind,
    predicate: impl Fn(&str) -> bool,
) -> Fallible<Vec<(String, Vec<u8>)>> {
    match kind {
        ArchiveKind::Zip => extract_zip_matching(bytes, predicate),
        ArchiveKind::TarGz => extract_tar_gz_matching(bytes, predicate),
    }
}

fn read_capped(reader: impl Read, declared: u64) -> Fallible<Vec<u8>> {
    if declared > MAX_BINARY_BYTES {
        return Err(invalid("executable too large"));
    }
    let mut out = Vec::new();
    reader
        .take(MAX_BINARY_BYTES + 1)
        .read_to_end(&mut out)
        .map_err(|err| invalid(err.to_string()))?;
    if u64::try_from(out.len()).unwrap_or(u64::MAX) > MAX_BINARY_BYTES {
        return Err(invalid("executable too large"));
    }
    Ok(out)
}

fn extract_zip(bytes: &[u8], binary: &str) -> Fallible<Vec<u8>> {
    let mut zip =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|err| invalid(err.to_string()))?;
    if zip.len() > MAX_ENTRIES {
        return Err(invalid("too many entries"));
    }
    let mut found = None;
    for idx in 0..zip.len() {
        let entry = zip
            .by_index_raw(idx)
            .map_err(|err| invalid(err.to_string()))?;
        let name = entry
            .name()
            .map_err(|err| invalid(err.to_string()))?
            .into_owned();
        if !entry_path_ok(&name) {
            return Err(invalid(format!("entry path {name:?}")));
        }
        let is_link =
            entry.is_symlink() || entry.unix_mode().is_some_and(|m| m & S_IFMT == S_IFLNK);
        if is_link {
            return Err(invalid(format!("link entry {name:?}")));
        }
        if name == binary {
            if found.is_some() {
                return Err(invalid("executable listed twice"));
            }
            found = Some(idx);
        }
    }
    let idx = found.ok_or_else(|| invalid(format!("no {binary} in archive")))?;
    let entry = zip.by_index(idx).map_err(|err| invalid(err.to_string()))?;
    let declared = entry.size();
    read_capped(entry, declared)
}

fn extract_tar_gz(bytes: &[u8], binary: &str) -> Fallible<Vec<u8>> {
    let mut archive = tar::Archive::new(GzDecoder::new(bytes));
    let entries = archive.entries().map_err(|err| invalid(err.to_string()))?;
    let mut found: Option<Vec<u8>> = None;
    for (count, entry) in entries.enumerate() {
        if count >= MAX_ENTRIES {
            return Err(invalid("too many entries"));
        }
        let entry = entry.map_err(|err| invalid(err.to_string()))?;
        let name = String::from_utf8(entry.path_bytes().into_owned())
            .map_err(|_| invalid("entry path is not UTF-8"))?;
        let name = name.strip_prefix("./").unwrap_or(&name).to_owned();
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            return Err(invalid(format!("entry {name:?} of type {kind:?}")));
        }
        if !entry_path_ok(&name) {
            return Err(invalid(format!("entry path {name:?}")));
        }
        if kind.is_file() && name == binary {
            if found.is_some() {
                return Err(invalid("executable listed twice"));
            }
            let declared = entry.size();
            found = Some(read_capped(entry, declared)?);
        }
    }
    found.ok_or_else(|| invalid(format!("no {binary} in archive")))
}

fn extract_zip_matching(
    bytes: &[u8],
    predicate: impl Fn(&str) -> bool,
) -> Fallible<Vec<(String, Vec<u8>)>> {
    let mut zip =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|err| invalid(err.to_string()))?;
    if zip.len() > MAX_ENTRIES {
        return Err(invalid("too many entries"));
    }
    let mut matched: Vec<(String, usize)> = Vec::new();
    for idx in 0..zip.len() {
        let entry = zip
            .by_index_raw(idx)
            .map_err(|err| invalid(err.to_string()))?;
        let name = entry
            .name()
            .map_err(|err| invalid(err.to_string()))?
            .into_owned();
        if !entry_path_ok(&name) {
            return Err(invalid(format!("entry path {name:?}")));
        }
        let is_link =
            entry.is_symlink() || entry.unix_mode().is_some_and(|m| m & S_IFMT == S_IFLNK);
        if is_link {
            return Err(invalid(format!("link entry {name:?}")));
        }
        if !name.ends_with('/') && !name.contains(['/', '\\']) && predicate(&name) {
            if matched.iter().any(|(existing, _)| existing == &name) {
                return Err(invalid(format!("entry {name:?} listed twice")));
            }
            matched.push((name, idx));
        }
    }
    let mut out = Vec::with_capacity(matched.len());
    for (name, idx) in matched {
        let entry = zip.by_index(idx).map_err(|err| invalid(err.to_string()))?;
        let declared = entry.size();
        out.push((name, read_capped(entry, declared)?));
    }
    Ok(out)
}

fn extract_tar_gz_matching(
    bytes: &[u8],
    predicate: impl Fn(&str) -> bool,
) -> Fallible<Vec<(String, Vec<u8>)>> {
    let mut archive = tar::Archive::new(GzDecoder::new(bytes));
    let entries = archive.entries().map_err(|err| invalid(err.to_string()))?;
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for (count, entry) in entries.enumerate() {
        if count >= MAX_ENTRIES {
            return Err(invalid("too many entries"));
        }
        let entry = entry.map_err(|err| invalid(err.to_string()))?;
        let name = String::from_utf8(entry.path_bytes().into_owned())
            .map_err(|_| invalid("entry path is not UTF-8"))?;
        let name = name.strip_prefix("./").unwrap_or(&name).to_owned();
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            return Err(invalid(format!("entry {name:?} of type {kind:?}")));
        }
        if !entry_path_ok(&name) {
            return Err(invalid(format!("entry path {name:?}")));
        }
        if kind.is_file() && !name.contains(['/', '\\']) && predicate(&name) {
            if out.iter().any(|(existing, _)| existing == &name) {
                return Err(invalid(format!("entry {name:?} listed twice")));
            }
            let declared = entry.size();
            out.push((name, read_capped(entry, declared)?));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::entry_path_ok;

    #[test]
    fn entry_paths_must_stay_inside() {
        for ok in ["timbre-desktop", "LICENSE", "docs/README.md", "dir/"] {
            assert!(entry_path_ok(ok), "{ok}");
        }
        for bad in [
            "../timbre-desktop",
            "a/../../b",
            "/etc/passwd",
            "\\Windows\\x.exe",
            "C:/Windows/x.exe",
            "C:x.exe",
            "a\\..\\b",
            "timbre-desktop.exe:stream",
            "./x",
            "",
            "a//b",
        ] {
            assert!(!entry_path_ok(bad), "{bad}");
        }
    }

    #[test]
    fn extract_matching_pulls_only_root_matches_and_rejects_traversal() {
        use super::{ArchiveKind, extract_matching};
        use flate2::Compression;
        use flate2::write::GzEncoder;

        let build_tar_gz = |entries: &[(&str, &[u8])]| -> Vec<u8> {
            let gz = GzEncoder::new(Vec::new(), Compression::fast());
            let mut tar_builder = tar::Builder::new(gz);
            for (name, body) in entries {
                let mut hdr = tar::Header::new_gnu();
                hdr.set_size(u64::try_from(body.len()).unwrap());
                hdr.set_mode(0o755);
                hdr.set_cksum();
                tar_builder.append_data(&mut hdr, name, *body).unwrap();
            }
            tar_builder.into_inner().unwrap().finish().unwrap()
        };

        let archive = build_tar_gz(&[
            ("README.md", b"docs"),
            ("provider-spotify", b"bin-sp"),
            ("provider-yandex", b"bin-ym"),
            ("nested/provider-ignored", b"bin-sub"),
        ]);
        let got =
            extract_matching(&archive, ArchiveKind::TarGz, |n| n.starts_with("provider-")).unwrap();
        assert_eq!(
            got,
            vec![
                ("provider-spotify".to_owned(), b"bin-sp".to_vec()),
                ("provider-yandex".to_owned(), b"bin-ym".to_vec()),
            ]
        );
    }
}
