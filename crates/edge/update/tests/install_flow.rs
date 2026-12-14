//! Download and install: digest checked before unpacking, unsafe archive
//! entries refused, package-manager installs left alone, and the `.old` swap.

#![expect(
    clippy::unwrap_used,
    reason = "fixture helpers outside #[test] functions"
)]

mod common;

use common::{Entry, FakeTransport, redirect, response, tar_gz_archive, temp_dir, zip_archive};
use std::fs;
use timbre_edge_http::sha256_hex;
use timbre_edge_update::{
    ArchiveKind, Platform, Version, apply_update, extract_binary, failures, remove_stale,
};

const BASE: &str = "https://github.com/gettimbre/timbre-client/releases/download/v0.1.4";
const CDN: &str = "https://release-assets.githubusercontent.com/github-production-release-asset/1";

fn platform(archive: ArchiveKind) -> Platform {
    Platform {
        target: "x86_64-pc-windows-msvc",
        archive,
        binary: "timbre-desktop.exe",
    }
}

fn archive_for(kind: ArchiveKind, entries: &[Entry<'_>]) -> Vec<u8> {
    match kind {
        ArchiveKind::Zip => zip_archive(entries),
        ArchiveKind::TarGz => tar_gz_archive(entries),
    }
}

/// Serves `SHA256SUMS.txt` listing `digest` and the archive behind one CDN redirect.
fn release(p: &Platform, archive: &[u8], digest: &str) -> FakeTransport {
    let t = FakeTransport::default();
    let asset = p.asset_name("v0.1.4");
    let sums = format!("{digest}  {asset}\n{}  other.tar.gz\n", "0".repeat(64));
    t.route(
        "GET",
        &format!("{BASE}/SHA256SUMS.txt"),
        response(200, &[], sums.as_bytes()),
    );
    t.route(
        "GET",
        &format!("{BASE}/{asset}"),
        redirect(&format!("{CDN}?sig=abc")),
    );
    t.route(
        "GET",
        &format!("{CDN}?sig=abc"),
        response(200, &[], archive),
    );
    t
}

fn v(text: &str) -> Version {
    Version::parse(text).unwrap()
}

fn standalone_exe(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = temp_dir(tag).join("timbre").join("bin");
    fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("timbre-desktop.exe");
    fs::write(&exe, b"OLD BUILD").unwrap();
    (dir, exe)
}

#[test]
fn full_update_swaps_the_executable_and_keeps_the_previous_as_old() {
    for kind in [ArchiveKind::Zip, ArchiveKind::TarGz] {
        let p = platform(kind);
        let archive = archive_for(
            kind,
            &[
                Entry::File("timbre-desktop.exe", b"NEW BUILD"),
                Entry::File("LICENSE", b"MIT"),
            ],
        );
        let t = release(&p, &archive, &sha256_hex(&archive));
        let (dir, exe) = standalone_exe("full");
        apply_update(&t, &v("0.1.4"), &v("0.1.3"), &p, &exe).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"NEW BUILD");
        assert_eq!(
            fs::read(dir.join("timbre-desktop.exe.old")).unwrap(),
            b"OLD BUILD"
        );
        assert!(!dir.join("timbre-desktop.exe.new").exists());
        assert!(!dir.join("LICENSE").exists());
        assert_eq!(remove_stale(&exe), 1);
        assert!(!dir.join("timbre-desktop.exe.old").exists());
        fs::remove_dir_all(dir.parent().unwrap().parent().unwrap()).unwrap();
    }
}

#[test]
fn digest_mismatch_is_refused_before_the_archive_is_opened() {
    let p = platform(ArchiveKind::Zip);
    // Unpacking this would fail with archive_invalid; the digest check must come first.
    let hostile = zip_archive(&[Entry::File("../timbre-desktop.exe", b"PWN")]);
    let wrong = sha256_hex(b"something else");
    let (dir, exe) = standalone_exe("mismatch");
    let err = apply_update(
        &release(&p, &hostile, &wrong),
        &v("0.1.4"),
        &v("0.1.3"),
        &p,
        &exe,
    )
    .unwrap_err();
    assert_eq!(err.code, failures::HASH_MISMATCH);
    assert_eq!(fs::read(&exe).unwrap(), b"OLD BUILD");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    let err = apply_update(
        &release(&p, &hostile, &sha256_hex(&hostile)),
        &v("0.1.4"),
        &v("0.1.3"),
        &p,
        &exe,
    )
    .unwrap_err();
    assert_eq!(err.code, failures::ARCHIVE_INVALID);
    assert_eq!(fs::read(&exe).unwrap(), b"OLD BUILD");
}

#[test]
fn missing_platform_line_in_sums_is_refused() {
    let p = platform(ArchiveKind::Zip);
    let archive = zip_archive(&[Entry::File("timbre-desktop.exe", b"NEW")]);
    let t = FakeTransport::default();
    t.route(
        "GET",
        &format!("{BASE}/SHA256SUMS.txt"),
        response(
            200,
            &[],
            format!("{}  other.zip\n", sha256_hex(&archive)).as_bytes(),
        ),
    );
    let (_dir, exe) = standalone_exe("nosum");
    let err = apply_update(&t, &v("0.1.4"), &v("0.1.3"), &p, &exe).unwrap_err();
    assert_eq!(err.code, failures::SUMS_INVALID);
    assert_eq!(t.urls().len(), 1);
}

#[test]
fn archive_download_redirected_off_the_allowlist_is_refused() {
    let p = platform(ArchiveKind::Zip);
    let archive = zip_archive(&[Entry::File("timbre-desktop.exe", b"NEW")]);
    let t = FakeTransport::default();
    let asset = p.asset_name("v0.1.4");
    t.route(
        "GET",
        &format!("{BASE}/SHA256SUMS.txt"),
        response(
            200,
            &[],
            format!("{}  {asset}\n", sha256_hex(&archive)).as_bytes(),
        ),
    );
    t.route(
        "GET",
        &format!("{BASE}/{asset}"),
        redirect("https://mirror.evil.test/a.zip"),
    );
    let (_dir, exe) = standalone_exe("offlist");
    let err = apply_update(&t, &v("0.1.4"), &v("0.1.3"), &p, &exe).unwrap_err();
    assert_eq!(err.code, failures::URL_REFUSED);
    assert!(t.urls().iter().all(|u| !u.contains("evil")));
}

#[test]
fn unsafe_entries_reject_the_whole_archive() {
    let ok = Entry::File("timbre-desktop.exe", b"NEW");
    let cases: Vec<(&str, Vec<Entry<'_>>)> = vec![
        (
            "traversal",
            vec![
                Entry::File("timbre-desktop.exe", b"NEW"),
                Entry::File("../evil", b"x"),
            ],
        ),
        (
            "deep traversal",
            vec![
                Entry::File("a/../../evil", b"x"),
                Entry::File("timbre-desktop.exe", b"NEW"),
            ],
        ),
        (
            "absolute",
            vec![
                Entry::File("timbre-desktop.exe", b"NEW"),
                Entry::File("/etc/evil", b"x"),
            ],
        ),
        (
            "drive",
            vec![
                Entry::File("timbre-desktop.exe", b"NEW"),
                Entry::File("C:/evil", b"x"),
            ],
        ),
        (
            "backslash",
            vec![
                Entry::File("timbre-desktop.exe", b"NEW"),
                Entry::File("..\\evil", b"x"),
            ],
        ),
        (
            "symlink",
            vec![
                Entry::File("timbre-desktop.exe", b"NEW"),
                Entry::Link("LICENSE", "/etc/passwd"),
            ],
        ),
        (
            "symlinked binary",
            vec![Entry::Link("timbre-desktop.exe", "/bin/sh")],
        ),
        ("missing", vec![Entry::File("LICENSE", b"MIT")]),
        (
            "nested only",
            vec![Entry::File("sub/timbre-desktop.exe", b"NEW")],
        ),
    ];
    for kind in [ArchiveKind::Zip, ArchiveKind::TarGz] {
        let good = archive_for(kind, &[ok]);
        assert_eq!(
            extract_binary(&good, kind, "timbre-desktop.exe").unwrap(),
            b"NEW"
        );
        for (label, entries) in &cases {
            let bytes = archive_for(kind, entries);
            let err = extract_binary(&bytes, kind, "timbre-desktop.exe").unwrap_err();
            assert_eq!(err.code, failures::ARCHIVE_INVALID, "{kind:?} {label}");
        }
    }
}

#[test]
fn package_manager_installs_are_never_replaced() {
    let p = platform(ArchiveKind::Zip);
    for (tag, rel) in [
        ("scoop", "scoop/apps/timbre-desktop/current"),
        ("winget", "Microsoft/WinGet/Packages/timbre"),
        ("brew", "Caskroom/timbre-desktop/0.1.3"),
    ] {
        let root = temp_dir(tag);
        let dir = root.join(rel);
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("timbre-desktop.exe");
        fs::write(&exe, b"OLD BUILD").unwrap();
        let t = FakeTransport::default();
        let err = apply_update(&t, &v("0.1.4"), &v("0.1.3"), &p, &exe).unwrap_err();
        assert_eq!(err.code, failures::MANAGED_INSTALL, "{tag}");
        let advice = err.detail.unwrap_or_default();
        assert!(!advice.is_empty(), "{tag}");
        assert!(!advice.contains("winget upgrade"), "{tag}: {advice}");
        assert!(t.urls().is_empty(), "{tag} touched the network");
        assert_eq!(fs::read(&exe).unwrap(), b"OLD BUILD");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn same_or_older_release_is_not_installed() {
    let p = platform(ArchiveKind::Zip);
    let (_dir, exe) = standalone_exe("older");
    let t = FakeTransport::default();
    for offered in ["0.1.3", "0.1.2"] {
        let err = apply_update(&t, &v(offered), &v("0.1.3"), &p, &exe).unwrap_err();
        assert_eq!(err.code, failures::NOT_NEWER);
    }
    assert_eq!(t.urls(), Vec::<String>::new());
}
