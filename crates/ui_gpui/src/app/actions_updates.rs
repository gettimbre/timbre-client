//! Desktop update check, banner dismissal, install-and-relaunch, and the
//! admin server-update block. Host calls run on the background executor.

use crate::app::TimbreApp;
use crate::host::{AppHost, ServerUpdateLine, UpdateStatus, visible_server_lines};
use gpui::{ClipboardItem, Context};
use std::sync::Arc;
use timbre_client_kernel::Fallible;

/// Update UI state owned by [`TimbreApp`].
#[derive(Clone, Debug, Default)]
pub(crate) struct UpdatesUi {
    pub(crate) status: UpdateStatus,
    pub(crate) server_lines: Vec<ServerUpdateLine>,
    pub(crate) checking: bool,
    pub(crate) installing: bool,
    pub(crate) whats_new_open: bool,
    /// Result line under the buttons (`Up to date`, or a failure).
    pub(crate) note: Option<String>,
    /// Command most recently copied, for the `Copied` label.
    pub(crate) copied: Option<String>,
}

impl UpdatesUi {
    pub(crate) fn new(status: UpdateStatus) -> Self {
        let whats_new_open = status.whats_new_version.is_some();
        Self {
            status,
            whats_new_open,
            ..Self::default()
        }
    }

    pub(crate) fn banner_visible(&self) -> bool {
        self.status.banner_visible() || !self.server_lines.is_empty()
    }
}

impl TimbreApp {
    fn spawn_update_work<T, Work, Apply>(&self, work: Work, apply: Apply, cx: &mut Context<Self>)
    where
        T: Send + 'static,
        Work: FnOnce(Arc<dyn AppHost>) -> T + Send + 'static,
        Apply: FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    {
        let host = Arc::clone(&self.host);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { work(host) })
                .await;
            let _ = this.update(cx, |app, cx| apply(app, result, cx));
        })
        .detach();
    }

    /// Daily check on start-up, skipped when disabled or not yet due.
    pub(crate) fn start_auto_update_check(&mut self, cx: &mut Context<Self>) {
        if self.host.auto_check_due() {
            self.run_update_check(false, cx);
        }
    }

    pub(crate) fn action_update_check_now(&mut self, cx: &mut Context<Self>) {
        self.run_update_check(true, cx);
        self.refresh_server_updates(cx);
    }

    fn run_update_check(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.updates.checking || self.updates.installing {
            return;
        }
        self.updates.checking = true;
        self.updates.note = None;
        cx.notify();
        self.spawn_update_work(
            |host| host.check_for_update(),
            move |app, res: Fallible<UpdateStatus>, cx| {
                app.updates.checking = false;
                match res {
                    Ok(status) => {
                        if manual && !status.available() {
                            app.updates.note = Some("Timbre is up to date.".to_owned());
                        }
                        app.updates.status = status;
                    }
                    Err(err) if manual => app.updates.note = Some(err.public_message),
                    Err(_) => {}
                }
                cx.notify();
            },
            cx,
        );
    }

    /// Fetch the admin server block; quietly empty for non-admins and old servers.
    pub(crate) fn refresh_server_updates(&mut self, cx: &mut Context<Self>) {
        let connection = &self.state.connection;
        let Some(server) = connection
            .connected_server
            .as_ref()
            .filter(|_| !connection.offline_mode)
        else {
            self.updates.server_lines.clear();
            return;
        };
        let server_id = server.server_id.clone();
        self.spawn_scoped(
            |host| host.server_update_status(),
            move |app, res, cx| {
                app.updates.server_lines = match res {
                    Ok(Some(status)) => visible_server_lines(server_id.as_str(), &status),
                    Ok(None) | Err(_) => Vec::new(),
                };
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn action_update_set_auto(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.updates.status = self.host.set_update_auto_check(enabled);
        cx.notify();
        if enabled {
            self.start_auto_update_check(cx);
        }
    }

    /// Hide the banner for the current latest version; server lines are
    /// hidden for this session only.
    pub(crate) fn action_update_dismiss(&mut self, cx: &mut Context<Self>) {
        if let Some(latest) = self.updates.status.latest.clone() {
            self.updates.status = self.host.dismiss_update(&latest);
        }
        self.updates.server_lines.clear();
        cx.notify();
    }

    pub(crate) fn action_open_whats_new(&mut self, cx: &mut Context<Self>) {
        self.state.settings_open = false;
        self.updates.whats_new_open = true;
        cx.notify();
    }

    pub(crate) fn action_dismiss_whats_new(&mut self, cx: &mut Context<Self>) {
        self.updates.whats_new_open = false;
        let version = self
            .updates
            .status
            .whats_new_version
            .clone()
            .unwrap_or_else(|| self.updates.status.current.clone());
        self.updates.status = self.host.dismiss_whats_new(&version);
        cx.notify();
    }

    pub(crate) fn action_update_copy(&mut self, command: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
        self.updates.copied = Some(command);
        cx.notify();
    }

    pub(crate) fn action_update_install(&mut self, cx: &mut Context<Self>) {
        if self.updates.installing || !self.updates.status.can_self_update() {
            return;
        }
        self.updates.installing = true;
        self.updates.note = None;
        cx.notify();
        self.spawn_update_work(
            |host| host.install_update_and_relaunch(),
            |app, res: Fallible, cx| match res {
                Ok(()) => cx.quit(),
                Err(err) => {
                    app.updates.installing = false;
                    app.updates.note = Some(err.public_message);
                    cx.notify();
                }
            },
            cx,
        );
    }
}
