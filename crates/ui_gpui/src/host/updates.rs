//! Desktop self-update and admin server-update status port.

use crate::failures::UPDATES_UNSUPPORTED;
use timbre_client_kernel::{
    ClientFailure, Fallible, PROVIDERS_UPDATE_COMMAND, RecoveryKind, ServerUpdateStatus,
};
use timbre_edge_update::is_newer;

/// Server id of the sidecar this app runs itself.
pub const LOCAL_SERVER_ID: &str = "local";

/// What the Settings pane and banner know about desktop updates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateStatus {
    /// Version of the running build.
    pub current: String,
    /// Newest published version from the last check.
    pub latest: Option<String>,
    /// Release page URL for `latest`.
    pub release_url: Option<String>,
    /// Parsed plain-text changelog highlights for `latest`.
    pub release_notes: Vec<String>,
    /// Publish timestamp for `latest`, when known.
    pub published_at: Option<String>,
    /// Version the banner was hidden for.
    pub dismissed_version: Option<String>,
    /// Non-empty right after an upgrade until the user dismisses "What's New".
    pub whats_new_version: Option<String>,
    /// Bullet points for the current build's "What's New" modal.
    pub whats_new_notes: Vec<String>,
    /// Whether the client checks by itself once a day.
    pub auto_check: bool,
    /// `TIMBRE_NO_UPDATE_CHECK` turned automatic checks off.
    pub env_disabled: bool,
    /// Package-manager command when one owns the install.
    pub command: Option<String>,
    /// Name of the package manager that owns the install.
    pub manager: Option<String>,
    /// Advice for a managed install without a command (`WinGet`).
    pub hint: Option<String>,
    /// Releases ship an archive for this platform.
    pub platform_supported: bool,
    /// Unix seconds of the last successful check, `0` for never.
    pub checked_at: u64,
}

impl UpdateStatus {
    /// A newer release than the running build is known.
    pub fn available(&self) -> bool {
        self.latest
            .as_deref()
            .is_some_and(|latest| is_newer(latest, &self.current))
    }

    /// The banner shows unless the user hid it for exactly this version.
    pub fn banner_visible(&self) -> bool {
        self.available() && self.dismissed_version != self.latest
    }

    /// `Update & Restart` is offered (standalone install on a released platform).
    pub fn can_self_update(&self) -> bool {
        self.manager.is_none() && self.platform_supported
    }
}

/// One server-side component with a newer release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerUpdateLine {
    /// `Server` or `Plugins`.
    pub label: &'static str,
    /// Newer version.
    pub latest: String,
    /// Command the admin runs on the server host.
    pub command: &'static str,
}

/// Lines for components whose `latest` is strictly newer than `current`.
pub fn server_update_lines(status: &ServerUpdateStatus) -> Vec<ServerUpdateLine> {
    let mut lines = Vec::new();
    let mut push = |label, current: Option<&str>, latest: Option<&str>, command| {
        if let (Some(current), Some(latest)) = (current, latest)
            && is_newer(latest, current)
        {
            lines.push(ServerUpdateLine {
                label,
                latest: latest.to_owned(),
                command,
            });
        }
    };
    push(
        "Server",
        status.server.current.as_deref(),
        status.server.latest.as_deref(),
        status.install.command(),
    );
    push(
        "Plugins",
        status.providers.current.as_deref(),
        status.providers.latest.as_deref(),
        PROVIDERS_UPDATE_COMMAND,
    );
    lines
}

/// Lines shown while connected to `server_id`. The local sidecar is updated
/// together with the app, so a command for it would only mislead.
pub fn visible_server_lines(server_id: &str, status: &ServerUpdateStatus) -> Vec<ServerUpdateLine> {
    if server_id == LOCAL_SERVER_ID {
        return Vec::new();
    }
    server_update_lines(status)
}

/// Update operations layered onto [`super::AppHost`]; the defaults describe
/// a host without self-update.
pub trait UpdateHost: Send + Sync {
    /// Cached status; never touches the network.
    fn update_status(&self) -> UpdateStatus {
        UpdateStatus::default()
    }

    /// An automatic check is enabled and the daily interval has passed.
    fn auto_check_due(&self) -> bool {
        false
    }

    /// Ask GitHub for the latest release (blocking; run off the UI thread).
    ///
    /// # Errors
    /// Returns a network or policy failure; the cached status stays.
    fn check_for_update(&self) -> Fallible<UpdateStatus> {
        Ok(self.update_status())
    }

    /// Turn automatic checks on or off.
    fn set_update_auto_check(&self, _enabled: bool) -> UpdateStatus {
        self.update_status()
    }

    /// Hide the banner for `version`.
    fn dismiss_update(&self, _version: &str) -> UpdateStatus {
        self.update_status()
    }

    /// Record that the user dismissed the post-upgrade "What's New" modal.
    fn dismiss_whats_new(&self, _version: &str) -> UpdateStatus {
        self.update_status()
    }

    /// Download, verify, and swap in the latest release, then start it.
    /// The caller quits the current process on success.
    ///
    /// # Errors
    /// Returns a verification, install, or relaunch failure.
    fn install_update_and_relaunch(&self) -> Fallible {
        Err(Box::new(ClientFailure::new(
            UPDATES_UNSUPPORTED,
            RecoveryKind::Internal,
            "This build cannot update itself.",
        )))
    }

    /// Admin update status of the connected server; `None` when the server
    /// is old, the user is not an admin, or no server is connected.
    ///
    /// # Errors
    /// Returns a network failure other than `403`/`404`.
    fn server_update_status(&self) -> Fallible<Option<ServerUpdateStatus>> {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::{UpdateStatus, server_update_lines, visible_server_lines};
    use timbre_client_kernel::{ComponentVersions, ServerInstall, ServerUpdateStatus};

    fn versions(current: &str, latest: Option<&str>) -> ComponentVersions {
        ComponentVersions {
            current: Some(current.to_owned()),
            latest: latest.map(str::to_owned),
        }
    }

    #[test]
    fn banner_shows_only_for_a_newer_undismissed_version() {
        let mut status = UpdateStatus {
            current: "0.1.3".to_owned(),
            latest: Some("0.1.4".to_owned()),
            platform_supported: true,
            ..UpdateStatus::default()
        };
        assert!(status.banner_visible() && status.can_self_update());
        status.dismissed_version = Some("0.1.4".to_owned());
        assert!(!status.banner_visible() && status.available());
        status.latest = Some("0.1.5".to_owned());
        assert!(status.banner_visible());
        status.latest = Some("0.1.3".to_owned());
        assert!(!status.available());
        status.manager = Some("WinGet".to_owned());
        assert!(!status.can_self_update());
    }

    #[test]
    fn server_lines_need_a_strictly_newer_version() {
        let status = ServerUpdateStatus {
            check_enabled: true,
            server: versions("0.1.4", Some("0.1.5")),
            install: ServerInstall::Docker,
            providers: versions("0.1.3", Some("0.1.3")),
        };
        let lines = server_update_lines(&status);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].label, "Server");
        assert_eq!(visible_server_lines("home-1a2b", &status).len(), 1);
        assert_eq!(visible_server_lines("local", &status), Vec::new());
        assert_eq!(
            lines[0].command,
            "docker compose pull && docker compose up -d"
        );
        let older = ServerUpdateStatus {
            server: versions("0.1.5", Some("0.1.4")),
            providers: versions("0.1.2", None),
            ..status
        };
        assert_eq!(server_update_lines(&older), Vec::new());
    }
}
