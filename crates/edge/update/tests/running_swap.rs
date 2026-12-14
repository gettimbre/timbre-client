//! The `.old` swap replaces an executable while a process started from it
//! is still running (the case Windows makes hard), and stale `.old` files
//! from earlier swaps are cleaned up, including one still locked.

#![expect(
    clippy::unwrap_used,
    reason = "fixture helpers outside #[test] functions"
)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use timbre_edge_update::{remove_stale, swap_executable};

fn long_running_tool() -> (PathBuf, Vec<&'static str>) {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot")
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        (
            root.join("System32").join("PING.EXE"),
            vec!["-n", "60", "127.0.0.1"],
        )
    } else {
        (PathBuf::from("/bin/sleep"), vec!["60"])
    }
}

fn start_copy(dir: &Path, name: &str) -> (PathBuf, Child) {
    let (tool, args) = long_running_tool();
    let exe = dir.join(name);
    fs::copy(&tool, &exe).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let child = Command::new(&exe)
        .args(args)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    (exe, child)
}

#[test]
fn swaps_a_running_executable_and_cleans_up_afterwards() {
    let dir = common::temp_dir("running");
    let name = if cfg!(windows) {
        "timbre-desktop.exe"
    } else {
        "timbre-desktop"
    };
    let (exe, mut first) = start_copy(&dir, name);
    let original = fs::read(&exe).unwrap();
    if cfg!(windows) {
        // A running image cannot be overwritten in place; this is why the swap renames.
        assert!(fs::write(&exe, b"x").is_err());
    }

    swap_executable(&exe, b"NEW BUILD 1").unwrap();
    assert_eq!(fs::read(&exe).unwrap(), b"NEW BUILD 1");
    let old = dir.join(format!("{name}.old"));
    assert_eq!(fs::read(&old).unwrap(), original);

    // A second update while the first process still runs from `.old`.
    swap_executable(&exe, b"NEW BUILD 2").unwrap();
    assert_eq!(fs::read(&exe).unwrap(), b"NEW BUILD 2");
    assert_eq!(fs::read(&old).unwrap(), b"NEW BUILD 1");
    let parked: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| Path::new(n).extension().is_some_and(|e| e == "old"))
        .collect();
    let expected_old = if cfg!(windows) { 2 } else { 1 };
    assert_eq!(parked.len(), expected_old, "{parked:?}");

    let removed_while_running = remove_stale(&exe);
    if cfg!(windows) {
        assert_eq!(
            removed_while_running, 1,
            "the running image stays until it exits"
        );
    }
    first.kill().unwrap();
    first.wait().unwrap();
    remove_stale(&exe);
    let mut left: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left, [name.to_owned(), format!("{name}.update.lock")]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn stale_cleanup_leaves_unrelated_files_alone() {
    let dir = common::temp_dir("stale");
    let exe = dir.join("timbre-desktop.exe");
    for name in [
        "timbre-desktop.exe",
        "timbre-desktop.exe.old",
        "timbre-desktop.exe.17.OLD",
        "timbre-desktop.exe.new",
        "timbre.exe.old",
        "notes.old",
        "timbre-desktop.exe.old.txt",
    ] {
        fs::write(dir.join(name), b"x").unwrap();
    }
    assert_eq!(remove_stale(&exe), 3);
    let mut left: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            "notes.old",
            "timbre-desktop.exe",
            "timbre-desktop.exe.old.txt",
            "timbre-desktop.exe.update.lock",
            "timbre.exe.old"
        ]
    );
    fs::remove_dir_all(&dir).unwrap();
}
