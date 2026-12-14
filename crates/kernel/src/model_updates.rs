//! Read-only update status a connected server reports to admins
//! (`GET /api/v1/updates`).

/// How the server binary was installed, as the server reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerInstall {
    /// Installer script or unpacked archive; `timbre update` works.
    Standalone,
    /// Container image.
    Docker,
    /// Scoop package.
    Scoop,
    /// Homebrew formula.
    Homebrew,
    /// `WinGet` package.
    Winget,
}

impl ServerInstall {
    /// Parse the wire spelling; unknown values read as standalone.
    pub fn parse(raw: &str) -> Self {
        match raw {
            "docker" => Self::Docker,
            "scoop" => Self::Scoop,
            "homebrew" => Self::Homebrew,
            "winget" => Self::Winget,
            _ => Self::Standalone,
        }
    }

    /// Upgrade command for this install. Built on the client so a server
    /// answer cannot put arbitrary text in front of an admin's clipboard.
    pub const fn command(self) -> &'static str {
        match self {
            Self::Standalone => "timbre update",
            Self::Docker => "docker compose pull && docker compose up -d",
            Self::Scoop => "scoop update timbre",
            Self::Homebrew => "brew upgrade timbre",
            Self::Winget => "winget upgrade timbre",
        }
    }
}

/// Current and latest version of one server-side component.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComponentVersions {
    /// Running version, when known.
    pub current: Option<String>,
    /// Newest published version from the server's cached check.
    pub latest: Option<String>,
}

/// Server and plugin update status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerUpdateStatus {
    /// Whether the server checks for updates at all.
    pub check_enabled: bool,
    /// The server binary.
    pub server: ComponentVersions,
    /// How the server was installed.
    pub install: ServerInstall,
    /// Installed provider plugins.
    pub providers: ComponentVersions,
}

/// Command that updates the server's provider plugins.
pub const PROVIDERS_UPDATE_COMMAND: &str = "timbre providers update";
