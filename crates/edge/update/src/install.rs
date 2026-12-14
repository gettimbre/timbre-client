//! Who owns the running executable. Package-manager installs are never
//! replaced in place; the user gets the manager's own command instead.

use crate::archive::ArchiveKind;
use std::path::Path;

/// How the running executable was installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallKind {
    /// `install.ps1` / `install.sh` or a hand-unpacked archive.
    Standalone,
    /// Scoop (`...\scoop\apps\...`).
    Scoop,
    /// Homebrew (`/opt/homebrew`, `Cellar`, `Caskroom`, `/home/linuxbrew`).
    Homebrew,
    /// `WinGet` (`...\Microsoft\WinGet\Packages\...` or `WindowsApps`).
    Winget,
}

impl InstallKind {
    /// Classify an executable path.
    pub fn detect(exe: &Path) -> Self {
        let text = exe
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        if text.contains("/scoop/apps/") {
            Self::Scoop
        } else if text.contains("/microsoft/winget/packages/") || text.contains("/windowsapps/") {
            Self::Winget
        } else if text.starts_with("/opt/homebrew/")
            || text.starts_with("/home/linuxbrew/")
            || text.contains("/cellar/")
            || text.contains("/caskroom/")
        {
            Self::Homebrew
        } else {
            Self::Standalone
        }
    }

    /// A package manager owns the file, so it is never replaced in place.
    pub const fn is_managed(self) -> bool {
        !matches!(self, Self::Standalone)
    }

    /// Package-manager command that upgrades the desktop client. No `WinGet`
    /// package of the client is published, so there is no id to name.
    pub const fn command(self) -> Option<&'static str> {
        match self {
            Self::Standalone | Self::Winget => None,
            Self::Scoop => Some("scoop update timbre-desktop"),
            Self::Homebrew => Some("brew upgrade --cask timbre-desktop"),
        }
    }

    /// Plain advice for a managed install that has no command to copy.
    pub const fn hint(self) -> Option<&'static str> {
        match self {
            Self::Winget => Some(
                "Installed with WinGet: update it with WinGet, or download the latest release.",
            ),
            Self::Standalone | Self::Scoop | Self::Homebrew => None,
        }
    }

    /// Short label for the Settings pane.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Standalone => "standalone",
            Self::Scoop => "Scoop",
            Self::Homebrew => "Homebrew",
            Self::Winget => "WinGet",
        }
    }
}

/// Release build target of this binary and its archive format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Platform {
    /// Rust target triple used in asset names.
    pub target: &'static str,
    /// Archive container of that target.
    pub archive: ArchiveKind,
    /// Executable name inside the archive.
    pub binary: &'static str,
}

impl Platform {
    /// The platform this binary was built for, when releases ship one.
    pub const fn current() -> Option<Self> {
        if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
            Some(Self {
                target: "x86_64-pc-windows-msvc",
                archive: ArchiveKind::Zip,
                binary: "timbre-desktop.exe",
            })
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Some(Self {
                target: "x86_64-unknown-linux-gnu",
                archive: ArchiveKind::TarGz,
                binary: "timbre-desktop",
            })
        } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            Some(Self {
                target: "aarch64-apple-darwin",
                archive: ArchiveKind::TarGz,
                binary: "timbre-desktop",
            })
        } else {
            None
        }
    }

    /// Asset name for `tag` (`v0.1.4`), matching the release workflow.
    pub fn asset_name(&self, tag: &str) -> String {
        format!(
            "timbre-desktop-{tag}-{}.{}",
            self.target,
            self.archive.extension()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{InstallKind, Platform};
    use std::path::Path;

    #[test]
    fn package_managers_are_recognised() {
        let cases = [
            (
                r"C:\Users\a\scoop\apps\timbre-desktop\current\timbre-desktop.exe",
                InstallKind::Scoop,
            ),
            (
                r"D:\Scoop\Apps\timbre-desktop\0.1.3\timbre-desktop.exe",
                InstallKind::Scoop,
            ),
            (
                r"C:\Users\a\AppData\Local\Microsoft\WinGet\Packages\x\timbre-desktop.exe",
                InstallKind::Winget,
            ),
            (
                "/opt/homebrew/Caskroom/timbre-desktop/0.1.3/timbre-desktop",
                InstallKind::Homebrew,
            ),
            (
                "/usr/local/Cellar/timbre-desktop/0.1.3/bin/timbre-desktop",
                InstallKind::Homebrew,
            ),
            (
                "/home/linuxbrew/.linuxbrew/bin/timbre-desktop",
                InstallKind::Homebrew,
            ),
            (
                r"C:\Users\a\AppData\Local\timbre\bin\timbre-desktop.exe",
                InstallKind::Standalone,
            ),
            ("/home/a/.local/bin/timbre-desktop", InstallKind::Standalone),
            ("/usr/local/bin/timbre-desktop", InstallKind::Standalone),
        ];
        for (path, kind) in cases {
            assert_eq!(InstallKind::detect(Path::new(path)), kind, "{path}");
        }
        assert_eq!(InstallKind::Standalone.command(), None);
        assert!(!InstallKind::Standalone.is_managed());
        assert!(InstallKind::Winget.is_managed());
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
    fn asset_names_match_the_release_workflow() {
        let windows = Platform {
            target: "x86_64-pc-windows-msvc",
            archive: crate::ArchiveKind::Zip,
            binary: "timbre-desktop.exe",
        };
        assert_eq!(
            windows.asset_name("v0.1.3"),
            "timbre-desktop-v0.1.3-x86_64-pc-windows-msvc.zip"
        );
        assert!(Platform::current().is_some() || cfg!(not(target_arch = "x86_64")));
    }
}
