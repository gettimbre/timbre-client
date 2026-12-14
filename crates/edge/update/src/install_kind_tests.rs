use super::InstallKind;
use std::path::Path;

const SCOOP_FILES: &[&str] = &["manifest.json", "install.json"];

fn kind(path: &str, prefix: Option<&str>, siblings: &[&str]) -> InstallKind {
    let probe = |p: &Path| {
        p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| siblings.contains(&n))
    };
    InstallKind::classify(Path::new(path), prefix, &probe)
}

type Case = (
    &'static str,
    Option<&'static str>,
    &'static [&'static str],
    InstallKind,
);

/// Shared with the server's `InstallKind::classify` tests.
const CASES: &[Case] = &[
    (
        r"C:\Users\a\scoop\apps\timbre-desktop\current\timbre-desktop.exe",
        None,
        &[],
        InstallKind::Scoop,
    ),
    (
        r"\\?\C:\Users\a\scoop\apps\timbre-desktop\0.1.3\timbre-desktop.exe",
        None,
        &[],
        InstallKind::Scoop,
    ),
    (
        r"D:\Tools\apps\timbre-desktop\current\timbre-desktop.exe",
        None,
        SCOOP_FILES,
        InstallKind::Scoop,
    ),
    (
        r"D:\Tools\apps\timbre-desktop\current\timbre-desktop.exe",
        None,
        &["manifest.json"],
        InstallKind::Standalone,
    ),
    (
        r"D:\Tools\apps\timbre-desktop\current\timbre-desktop.exe",
        None,
        &[],
        InstallKind::Standalone,
    ),
    (
        r"D:\Tools\apps\timbre-desktop\0.1.4\timbre-desktop.exe",
        None,
        SCOOP_FILES,
        InstallKind::Scoop,
    ),
    (
        r"D:\Tools\apps\timbre-desktop\beta\timbre-desktop.exe",
        None,
        SCOOP_FILES,
        InstallKind::Standalone,
    ),
    (
        "/home/a/scoopy/apps/timbre-desktop",
        None,
        &[],
        InstallKind::Standalone,
    ),
    (
        r"C:\Users\a\AppData\Local\Microsoft\WinGet\Packages\Timbre_x\timbre-desktop.exe",
        None,
        &[],
        InstallKind::Winget,
    ),
    (
        r"C:\Users\a\AppData\Local\Microsoft\WinGet\Links\timbre-desktop.exe",
        None,
        &[],
        InstallKind::Winget,
    ),
    (
        r"C:\Program Files\WinGet\Packages\Timbre.Desktop_Microsoft.Winget.Source_8wekyb3d8bbwe\timbre-desktop.exe",
        None,
        &[],
        InstallKind::Winget,
    ),
    (
        r"C:\Program Files\WinGet\Links\timbre-desktop.exe",
        None,
        &[],
        InstallKind::Winget,
    ),
    (
        r"C:\Program Files (x86)\WinGet\Packages\Timbre.Desktop_x\timbre-desktop.exe",
        None,
        &[],
        InstallKind::Winget,
    ),
    (
        r"C:\tools\wingetpackages\timbre-desktop.exe",
        None,
        &[],
        InstallKind::Standalone,
    ),
    (
        "/opt/homebrew/Cellar/timbre-desktop/0.1.3/bin/timbre-desktop",
        None,
        &[],
        InstallKind::Homebrew,
    ),
    (
        "/usr/local/Cellar/timbre-desktop/0.1.3/bin/timbre-desktop",
        None,
        &[],
        InstallKind::Homebrew,
    ),
    (
        "/home/linuxbrew/.linuxbrew/Cellar/timbre-desktop/0.1.3/bin/timbre-desktop",
        None,
        &[],
        InstallKind::Homebrew,
    ),
    (
        "/home/u/.linuxbrew/Cellar/timbre-desktop/0.1.4/bin/timbre-desktop",
        None,
        &[],
        InstallKind::Homebrew,
    ),
    (
        "/usr/local/Homebrew/Cellar/timbre-desktop/0.1.4/bin/timbre-desktop",
        None,
        &[],
        InstallKind::Homebrew,
    ),
    (
        "/opt/homebrew/Caskroom/timbre-desktop/0.1.4/timbre-desktop",
        None,
        &[],
        InstallKind::Homebrew,
    ),
    (
        "/srv/brew/bin/timbre-desktop",
        Some("/srv/brew"),
        &[],
        InstallKind::Homebrew,
    ),
    (
        "/srv/brew/bin/timbre-desktop",
        Some("/srv/brewery"),
        &[],
        InstallKind::Standalone,
    ),
    (
        "/srv/brew/bin/timbre-desktop",
        Some("brew"),
        &[],
        InstallKind::Standalone,
    ),
    (
        "/srv/brew/bin/timbre-desktop",
        Some(""),
        &[],
        InstallKind::Standalone,
    ),
    (
        "/home/a/my-cellar/timbre-desktop",
        None,
        &[],
        InstallKind::Standalone,
    ),
    (
        "/usr/local/bin/timbre-desktop",
        None,
        &[],
        InstallKind::Standalone,
    ),
    (
        r"C:\Users\a\AppData\Local\timbre\bin\timbre-desktop.exe",
        None,
        &[],
        InstallKind::Standalone,
    ),
];

#[test]
fn server_vectors_classify_the_same() {
    let cases = CASES;
    for (path, prefix, siblings, expected) in cases {
        assert_eq!(
            kind(path, *prefix, siblings),
            *expected,
            "{path} {prefix:?} {siblings:?}"
        );
    }
}

#[test]
fn managed_installs_name_no_guessed_command() {
    assert_eq!(InstallKind::Standalone.command(), None);
    assert!(!InstallKind::Standalone.is_managed());
    for managed in [
        InstallKind::Scoop,
        InstallKind::Homebrew,
        InstallKind::Winget,
    ] {
        assert!(managed.is_managed(), "{managed:?}");
    }
    assert_eq!(InstallKind::Winget.command(), None);
    assert!(
        InstallKind::Winget
            .hint()
            .is_some_and(|h| !h.contains("winget upgrade"))
    );
    assert_eq!(
        InstallKind::Scoop.command(),
        Some("scoop update timbre-desktop")
    );
    assert_eq!(
        InstallKind::Homebrew.command(),
        Some("brew upgrade --cask timbre-desktop")
    );
}

#[test]
fn scoop_layout_is_probed_next_to_the_real_exe() {
    let root = std::env::temp_dir().join(format!("timbre-kind-{}", std::process::id()));
    let dir = root.join("apps").join("timbre-desktop").join("current");
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("timbre-desktop.exe");
    assert_eq!(InstallKind::detect(&exe), InstallKind::Standalone);
    for name in ["manifest.json", "install.json"] {
        std::fs::write(dir.join(name), b"{}").unwrap();
    }
    assert_eq!(InstallKind::detect(&exe), InstallKind::Scoop);
    std::fs::remove_dir_all(root).unwrap();
}
