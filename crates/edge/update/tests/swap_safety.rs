//! The swap holds a lock, stages under a name of its own, recovers from a
//! swap cut short, and hands the new file the old one's owner and mode.

#![expect(
    clippy::unwrap_used,
    reason = "fixture helpers outside #[test] functions"
)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use timbre_edge_update::{failures, remove_stale, swap_executable};

fn exe_in(dir: &Path) -> PathBuf {
    let exe = dir.join("timbre-desktop.exe");
    fs::write(&exe, b"OLD BUILD").unwrap();
    exe
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_second_update_gives_up_while_the_lock_is_held() {
    let dir = common::temp_dir("lock");
    let exe = exe_in(&dir);
    let held = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("timbre-desktop.exe.update.lock"))
        .unwrap();
    held.lock().unwrap();

    let err = swap_executable(&exe, b"NEW BUILD").unwrap_err();
    assert_eq!(err.code, failures::INSTALL_FAILED);
    assert!(
        err.public_message.contains("already running"),
        "{}",
        err.public_message
    );
    assert_eq!(fs::read(&exe).unwrap(), b"OLD BUILD");
    assert_eq!(remove_stale(&exe), 0, "cleanup must wait for the lock");

    drop(held);
    swap_executable(&exe, b"NEW BUILD").unwrap();
    assert_eq!(fs::read(&exe).unwrap(), b"NEW BUILD");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn another_updaters_staged_file_is_left_alone() {
    let dir = common::temp_dir("staged");
    let exe = exe_in(&dir);
    let foreign = dir.join("timbre-desktop.exe.new");
    fs::write(&foreign, b"HALF WRITTEN BY SOMEONE ELSE").unwrap();

    swap_executable(&exe, b"NEW BUILD").unwrap();
    assert_eq!(fs::read(&exe).unwrap(), b"NEW BUILD");
    assert_eq!(fs::read(&foreign).unwrap(), b"HALF WRITTEN BY SOMEONE ELSE");
    assert_eq!(
        names(&dir),
        [
            "timbre-desktop.exe",
            "timbre-desktop.exe.new",
            "timbre-desktop.exe.old",
            "timbre-desktop.exe.update.lock"
        ]
    );

    fs::write(dir.join("timbre-desktop.exe.77-123.new"), b"x").unwrap();
    assert_eq!(remove_stale(&exe), 3);
    assert_eq!(
        names(&dir),
        ["timbre-desktop.exe", "timbre-desktop.exe.update.lock"]
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_swap_cut_short_is_repaired_by_the_next_one() {
    let dir = common::temp_dir("cut");
    let exe = exe_in(&dir);
    // The state a crash between the two renames leaves on Windows.
    fs::rename(&exe, dir.join("timbre-desktop.exe.old")).unwrap();
    fs::write(dir.join("timbre-desktop.exe.9-9.new"), b"PARTIAL").unwrap();

    swap_executable(&exe, b"NEW BUILD").unwrap();
    assert_eq!(fs::read(&exe).unwrap(), b"NEW BUILD");
    assert_eq!(
        fs::read(dir.join("timbre-desktop.exe.old")).unwrap(),
        b"OLD BUILD"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn the_target_never_disappears_and_keeps_its_mode() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = common::temp_dir("unix");
    let exe = exe_in(&dir);
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o710)).unwrap();

    let done = Arc::new(AtomicBool::new(false));
    let watcher = {
        let (exe, done) = (exe.clone(), Arc::clone(&done));
        std::thread::spawn(move || {
            let mut missing = 0_u32;
            while !done.load(Ordering::Relaxed) {
                if fs::symlink_metadata(&exe).is_err() {
                    missing += 1;
                }
            }
            missing
        })
    };
    for round in 0..200_u32 {
        swap_executable(&exe, format!("BUILD {round}").as_bytes()).unwrap();
    }
    done.store(true, Ordering::Relaxed);
    assert_eq!(watcher.join().unwrap(), 0, "target was missing mid-swap");

    let mode = fs::metadata(&exe).unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode, 0o710);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_missing_target_comes_back_from_the_newest_old_copy() {
    let dir = common::temp_dir("newest");
    let exe = exe_in(&dir);
    fs::remove_file(&exe).unwrap();
    let older = dir.join("timbre-desktop.exe.old");
    fs::write(&older, b"OLDER BUILD").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    fs::write(dir.join("timbre-desktop.exe.123.old"), b"NEWER BUILD").unwrap();

    assert_eq!(remove_stale(&exe), 1, "only the older copy goes away");
    assert_eq!(fs::read(&exe).unwrap(), b"NEWER BUILD");
    assert_eq!(
        names(&dir),
        ["timbre-desktop.exe", "timbre-desktop.exe.update.lock"]
    );
    fs::remove_dir_all(dir).unwrap();
}
