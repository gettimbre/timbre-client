//! Setup wizard Configure actions: open/close the section, save drafts with
//! `PUT /config`, reset one stored key, and the enable switch.

use crate::app::TimbreApp;
use crate::app::motion::SEARCH_BODY_OMEGA;
use crate::app::text_input::TextInput;
use gpui::{AppContext, Context, Window};
use timbre_client_core::auth_flows::{build_update, initial_draft};
use timbre_client_kernel::server_code::PROVIDERS_FORBIDDEN as FORBIDDEN;
use timbre_client_kernel::{
    ClientFailure, ConfigField, ProviderConfig, ProviderHealth, ProviderSetupState,
};

impl TimbreApp {
    /// Open Configure for `provider_id`, or close it when it is already open.
    pub(crate) fn action_toggle_configure(
        &mut self,
        provider_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.sources.setup.expanded.as_deref() == Some(&provider_id) {
            let had_focus = self
                .setup_inputs
                .iter()
                .any(|(_, i)| i.read(cx).is_focused(window));
            self.state.sources.setup.collapse();
            self.setup_inputs.clear();
            if had_focus {
                self.focus.focus(window, cx);
            }
            cx.notify();
            return;
        }
        let fields = self
            .state
            .sources
            .provider(&provider_id)
            .map_or_else(Vec::new, |p| p.setup.config_fields.clone());
        self.state.sources.setup.collapse();
        self.state.sources.setup.expanded = Some(provider_id.clone());
        self.rebuild_setup_inputs(&fields, window, cx);
        let reduce = self.state.reduce_motion;
        self.state
            .sources
            .setup
            .configure_motion
            .trigger(8.0, 0.28, SEARCH_BODY_OMEGA, reduce);
        cx.notify();
        let pid = provider_id.clone();
        self.spawn_scoped(
            move |host| host.provider_config(&pid),
            move |app, res, cx| {
                match res {
                    Ok(cfg) => app.apply_provider_config(cfg),
                    Err(err) => app.note_setup_failure(&provider_id, &err),
                }
                cx.notify();
            },
            cx,
        );
    }

    fn rebuild_setup_inputs(
        &mut self,
        fields: &[ConfigField],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.state.theme;
        self.setup_inputs = fields
            .iter()
            .map(|field| {
                let placeholder = if field.secret && field.is_set {
                    "Configured. Type to replace".to_owned()
                } else {
                    field
                        .placeholder
                        .clone()
                        .or_else(|| field.default_value.clone())
                        .unwrap_or_default()
                };
                let initial = initial_draft(field);
                let id = format!("setup-in-{}", field.key);
                let secret = field.secret;
                let input = cx.new(|cx| {
                    TextInput::new(id, placeholder, initial, secret, theme, 8.0, window, cx)
                });
                (field.key.clone(), input)
            })
            .collect();
    }

    /// Save the open Configure drafts; the server restarts only this plugin.
    pub(crate) fn action_save_provider_config(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.state.sources.setup.expanded.clone() else {
            return;
        };
        if self.state.sources.setup.saving {
            return;
        }
        let fields = self
            .state
            .sources
            .provider(&pid)
            .map_or_else(Vec::new, |p| p.setup.config_fields.clone());
        let drafts: Vec<(String, String)> = self
            .setup_inputs
            .iter()
            .map(|(k, i)| (k.clone(), i.read(cx).value().to_owned()))
            .collect();
        let setup = &mut self.state.sources.setup;
        setup.config_notice = None;
        let update = match build_update(&fields, &drafts) {
            Ok(update) => update,
            Err(missing) => {
                setup.config_error = Some(format!("Fill in: {}", missing.join(", ")));
                cx.notify();
                return;
            }
        };
        if update.values.is_empty() {
            setup.config_error = None;
            setup.config_notice = Some("Nothing changed.".to_owned());
            cx.notify();
            return;
        }
        setup.saving = true;
        setup.config_error = None;
        cx.notify();
        let pid_work = pid.clone();
        self.spawn_scoped(
            move |host| host.put_provider_config(&pid_work, &update),
            move |app, res, cx| {
                let same_open = app.state.sources.setup.expanded.as_deref() == Some(&pid);
                if same_open {
                    app.state.sources.setup.saving = false;
                }
                match res {
                    Ok(cfg) => {
                        let fields = cfg.setup.config_fields.clone();
                        app.apply_provider_config(cfg);
                        if same_open {
                            app.state.sources.setup.config_notice = Some(
                                "Saved. The source restarted with the new settings.".to_owned(),
                            );
                            app.refill_setup_inputs(&fields, cx);
                        }
                        app.action_refresh_providers(cx);
                    }
                    Err(err) => app.note_setup_failure(&pid, &err),
                }
                cx.notify();
            },
            cx,
        );
    }

    /// Clear one stored value (`DELETE /config/{KEY}`).
    pub(crate) fn action_reset_config_key(&mut self, key: String, cx: &mut Context<Self>) {
        let Some(pid) = self.state.sources.setup.expanded.clone() else {
            return;
        };
        if self.state.sources.setup.saving {
            return;
        }
        self.state.sources.setup.saving = true;
        self.state.sources.setup.config_notice = None;
        cx.notify();
        let pid_work = pid.clone();
        self.spawn_scoped(
            move |host| host.delete_provider_config_key(&pid_work, &key),
            move |app, res, cx| {
                let same_open = app.state.sources.setup.expanded.as_deref() == Some(&pid);
                if same_open {
                    app.state.sources.setup.saving = false;
                }
                match res {
                    Ok(cfg) => {
                        let fields = cfg.setup.config_fields.clone();
                        app.apply_provider_config(cfg);
                        if same_open {
                            app.state.sources.setup.config_notice =
                                Some("Value cleared. The source restarted.".to_owned());
                            app.refill_setup_inputs(&fields, cx);
                        }
                        app.action_refresh_providers(cx);
                    }
                    Err(err) => app.note_setup_failure(&pid, &err),
                }
                cx.notify();
            },
            cx,
        );
    }

    /// Flip the enable switch of `provider_id`.
    pub(crate) fn action_toggle_provider_enabled(
        &mut self,
        provider_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(enabled) = self
            .state
            .sources
            .provider(&provider_id)
            .map(|p| p.setup.enabled)
        else {
            return;
        };
        let setup = &mut self.state.sources.setup;
        if !setup.toggling.insert(provider_id.clone()) {
            return;
        }
        setup.card_error = None;
        if enabled
            && let Some(flow) = &setup.flow
            && flow.provider_id == provider_id
        {
            setup.end_flow();
        }
        cx.notify();
        let pid = provider_id.clone();
        self.spawn_scoped(
            move |host| host.set_provider_enabled(&pid, !enabled),
            move |app, res, cx| {
                app.state.sources.setup.toggling.remove(&provider_id);
                match res {
                    Ok(cfg) => {
                        app.apply_provider_config(cfg);
                        app.action_refresh_providers(cx);
                    }
                    Err(err) => app.note_setup_failure(&provider_id, &err),
                }
                cx.notify();
            },
            cx,
        );
    }

    /// Merge a config body into the provider list so the card updates at once.
    pub(crate) fn apply_provider_config(&mut self, cfg: ProviderConfig) {
        self.state.sources.setup.manage_denied.remove(&cfg.id);
        if let Some(p) = self
            .state
            .sources
            .providers
            .iter_mut()
            .find(|p| p.id == cfg.id)
        {
            if !cfg.setup.enabled {
                p.health = ProviderHealth::Disabled;
            } else if p.health == ProviderHealth::Disabled {
                p.health = match cfg.setup.setup_state {
                    ProviderSetupState::Error => ProviderHealth::Failed,
                    ProviderSetupState::Starting => ProviderHealth::Starting,
                    _ => ProviderHealth::Ready,
                };
            }
            p.setup = cfg.setup;
        }
    }

    /// Replace input values after a save without rebuilding the entities.
    fn refill_setup_inputs(&mut self, fields: &[ConfigField], cx: &mut Context<Self>) {
        for (key, input) in &self.setup_inputs {
            if let Some(field) = fields.iter().find(|f| &f.key == key) {
                let value = initial_draft(field);
                let placeholder = if field.secret && field.is_set {
                    "Configured. Type to replace".to_owned()
                } else {
                    field.placeholder.clone().unwrap_or_default()
                };
                let secret = field.secret;
                input.update(cx, |input, cx| {
                    input.set_value(value, cx);
                    input.configure(placeholder, secret, cx);
                });
            }
        }
    }

    fn note_setup_failure(&mut self, provider_id: &str, err: &ClientFailure) {
        let setup = &mut self.state.sources.setup;
        let message = if err.server_code.as_deref() == Some(FORBIDDEN) {
            setup.manage_denied.insert(provider_id.to_owned());
            "Only an admin with providers.manage can change this source.".to_owned()
        } else {
            err.public_message.clone()
        };
        if setup.expanded.as_deref() == Some(provider_id) {
            setup.config_error = Some(message);
        } else {
            setup.card_error = Some((provider_id.to_owned(), message));
        }
    }
}
