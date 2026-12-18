//! Text input focus checks and the interface scale.

use crate::app::TimbreApp;
use gpui::{Context, Window};
use timbre_client_core::UiScale;

impl TimbreApp {
    pub(crate) fn any_text_input_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.server_url_input.read(cx).is_focused(window)
            || self.credential_input.read(cx).is_focused(window)
            || self.search_input.read(cx).is_focused(window)
            || self.new_playlist_input.read(cx).is_focused(window)
            || self.provider_link_input.read(cx).is_focused(window)
            || self
                .setup_inputs
                .iter()
                .any(|(_, i)| i.read(cx).is_focused(window))
    }

    pub(crate) fn has_stranded_input_focus(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.state.has_stranded_input_focus(
            self.server_url_input.read(cx).is_focused(window),
            self.credential_input.read(cx).is_focused(window),
            self.search_input.read(cx).is_focused(window),
            self.new_playlist_input.read(cx).is_focused(window),
        ) || self
            .state
            .has_stranded_link_input_focus(self.provider_link_input.read(cx).is_focused(window))
    }

    /// Apply the stored scale to this frame. The window size limits it, so a
    /// resize can change the factor too.
    pub(crate) fn apply_ui_scale(&self, window: &mut Window, cx: &mut Context<Self>) {
        if crate::scale::apply(self.state.ui_scale, window) {
            self.measured_stage_width_px.set(None);
            cx.defer(gpui::App::refresh_windows);
        }
    }

    pub(crate) fn action_set_ui_scale(&mut self, scale: UiScale, cx: &mut Context<Self>) {
        if self.state.ui_scale == scale {
            return;
        }
        self.state.ui_scale = scale;
        self.persist_ui_prefs();
        cx.notify();
    }
}
