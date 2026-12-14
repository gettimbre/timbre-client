//! Release build target of the running executable.

use crate::archive::ArchiveKind;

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
    use super::Platform;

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
