//! Text input focus checks.

use crate::app::TimbreApp;
use gpui::{Context, Window};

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
}
