//! Who owns the running executable. Package-manager installs are never
//! replaced in place; the user gets the manager's own command instead.
//!
//! The rules and test vectors match the server's `InstallKind::classify`,
//! so both sides call the same layout by the same name.

use std::path::{Path, PathBuf};

/// Environment variable Homebrew sets to its install prefix.
pub const HOMEBREW_PREFIX_ENV: &str = "HOMEBREW_PREFIX";

/// How the running executable was installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallKind {
    /// `install.ps1` / `install.sh` or a hand-unpacked archive.
    Standalone,
    /// Scoop: `<root>/apps/<app>/(current|<version>)/`.
    Scoop,
    /// Homebrew: a `Cellar` or `Caskroom` tree, or under `HOMEBREW_PREFIX`.
    Homebrew,
    /// `WinGet`: `.../WinGet/Packages/...` or `.../WinGet/Links/...`.
    Winget,
}

/// Lowercased path components with `\` read as `/` and a `\\?\` prefix
/// dropped.
fn components(path: &Path) -> Vec<String> {
    let text = path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    let text = text.strip_prefix("//?/").unwrap_or(&text);
    text.split('/')
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

fn has_pair(parts: &[String], first: &str, second: &[&str]) -> bool {
    parts
        .windows(2)
        .any(|w| matches!(w, [a, b] if a == first && second.contains(&b.as_str())))
}

/// `[..., "apps", <app>, current|<version>, <exe>]` with the
/// `manifest.json` and `install.json` Scoop writes next to the exe.
fn scoop_layout(exe: &Path, parts: &[String], is_file: &dyn Fn(&Path) -> bool) -> bool {
    let [.., apps, _app, version, _exe] = parts else {
        return false;
    };
    let versioned = version == "current" || version.starts_with(|c: char| c.is_ascii_digit());
    if apps != "apps" || !versioned {
        return false;
    }
    exe.parent().is_some_and(|dir| {
        is_file(&dir.join("manifest.json")) && is_file(&dir.join("install.json"))
    })
}

fn under_prefix(parts: &[String], prefix: Option<&str>) -> bool {
    let Some(prefix) = prefix.filter(|p| Path::new(p).is_absolute() || p.starts_with('/')) else {
        return false;
    };
    let prefix = components(Path::new(prefix));
    !prefix.is_empty() && parts.starts_with(&prefix)
}

impl InstallKind {
    /// Classify the executable at `exe` against the real filesystem and
    /// `HOMEBREW_PREFIX`.
    pub fn detect(exe: &Path) -> Self {
        let prefix = std::env::var(HOMEBREW_PREFIX_ENV).ok();
        Self::classify(exe, prefix.as_deref(), &|path| path.is_file())
    }

    /// Classify `exe` with an explicit Homebrew prefix and file probe.
    pub fn classify(
        exe: &Path,
        homebrew_prefix: Option<&str>,
        is_file: &dyn Fn(&Path) -> bool,
    ) -> Self {
        let parts = components(exe);
        let text = format!("/{}/", parts.join("/"));
        if has_pair(&parts, "scoop", &["apps"]) || scoop_layout(exe, &parts, is_file) {
            Self::Scoop
        } else if has_pair(&parts, "winget", &["packages", "links"]) {
            Self::Winget
        } else if parts.iter().any(|p| p == "cellar" || p == "caskroom")
            || text.starts_with("/opt/homebrew/")
            || text.starts_with("/home/linuxbrew/")
            || under_prefix(&parts, homebrew_prefix)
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

/// The running executable. On Unix its symlinks are resolved, so a
/// Homebrew link in `/opt/homebrew/bin` shows the cask it points into.
///
/// # Errors
/// When the operating system cannot say.
pub fn running_exe() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    if cfg!(windows) {
        Ok(exe)
    } else {
        exe.canonicalize()
    }
}

#[cfg(test)]
#[path = "install_kind_tests.rs"]
mod tests;
