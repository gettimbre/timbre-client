//! Global desktop keyboard shortcut dispatch (including TLS modal gating,
//! `Alt+Left` back navigation, `Ctrl+B` sidebar collapse, `Ctrl+,` settings,
//! transport next/prev, volume steps, mute, and like).

use crate::app::TimbreApp;
use crate::app::state::{Route, ShortcutAction, resolve_shortcut};
use crate::app::tooltip::TipExt;
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, KeyDownEvent, Window, div, prelude::*};
use timbre_client_core::UiScale;

impl TimbreApp {
    pub(crate) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.recovery.tls_prompt.is_some() {
            if event.keystroke.key == "escape" {
                self.handle_escape(window, cx);
            }
            return;
        }
        let mods = &event.keystroke.modifiers;
        if mods.alt && !mods.control && !mods.platform {
            if event.keystroke.key == "left" && self.state.connection.connected_server.is_some() {
                self.go_back(Some(window), cx);
            }
            return;
        }
        let ctrl_or_cmd = mods.control || mods.platform;
        let focused_input = self.any_text_input_focused(window, cx);
        let Some(action) = resolve_shortcut(&event.keystroke.key, ctrl_or_cmd, focused_input)
        else {
            return;
        };
        let connected = self.state.connection.connected_server.is_some();
        match action {
            ShortcutAction::TogglePlay => self.action_toggle_play(cx),
            ShortcutAction::OpenSearch if connected => {
                self.navigate(Route::Search, Some(window), cx);
            }
            ShortcutAction::ToggleExpand if connected => {
                self.toggle_expand(None, window, cx);
            }
            ShortcutAction::ToggleSidebar if connected => self.toggle_sidebar(cx),
            ShortcutAction::ToggleSettings if connected => {
                self.toggle_settings(None, Some(window), cx);
            }
            ShortcutAction::PrevTrack if connected => self.action_prev_track(cx),
            ShortcutAction::NextTrack if connected => self.action_next_track(false, cx),
            ShortcutAction::VolumeUp if connected => {
                let next = (self.playback.volume() + 0.05).clamp(0.0, 1.0);
                self.action_set_volume(next, cx);
            }
            ShortcutAction::VolumeDown if connected => {
                let next = (self.playback.volume() - 0.05).clamp(0.0, 1.0);
                self.action_set_volume(next, cx);
            }
            ShortcutAction::ToggleMute if connected => {
                let vol = self.playback.volume();
                self.action_toggle_mute(vol, cx);
            }
            ShortcutAction::ToggleLike if connected => {
                if let Some(tid) = self.playback.active_track().map(|t| t.id.clone()) {
                    self.action_toggle_track_favorite(&tid, cx);
                }
            }
            ShortcutAction::SeekBackward => self.step_seek_relative(-5_000, cx),
            ShortcutAction::SeekForward => self.step_seek_relative(5_000, cx),
            ShortcutAction::ScaleUp => {
                self.action_set_ui_scale(self.state.ui_scale.larger(), cx);
            }
            ShortcutAction::ScaleDown => {
                self.action_set_ui_scale(self.state.ui_scale.smaller(), cx);
            }
            ShortcutAction::ScaleReset => self.action_set_ui_scale(UiScale::default(), cx),
            ShortcutAction::Escape => self.handle_escape(window, cx),
            _ => {}
        }
    }

    fn step_seek_relative(&mut self, delta_ms: i64, cx: &mut Context<Self>) {
        if self.playback.active_track().is_none() {
            return;
        }
        let pos = self.effective_seek_base_ms();
        let target = if delta_ms < 0 {
            pos.saturating_sub(delta_ms.unsigned_abs())
        } else {
            let dur = self.active_duration_ms();
            if dur == 0 {
                return;
            }
            let max_target = dur.saturating_sub(250).max(1);
            pos.saturating_add(delta_ms.unsigned_abs()).min(max_target)
        };
        self.action_seek_ms(target, cx);
    }

    /// Toggle left navigation sidebar visibility and persist UI preferences.
    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        let next = !self.state.sidebar_open;
        self.state.sidebar_open = next;
        let delta =
            crate::app::layout::SIDEBAR_WIDTH_PX - crate::app::layout::COLLAPSED_SIDEBAR_GUTTER_PX;
        if let Some(w) = self.measured_stage_width_px.get() {
            let shifted = if next {
                (w - delta).max(0.0)
            } else {
                w + delta
            };
            self.measured_stage_width_px.set(Some(shifted));
        }
        self.persist_ui_prefs();
        cx.notify();
    }

    pub(crate) fn render_workspace_topbar_left(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = self.state.theme;
        let show_sidebar_btn = !self.state.sidebar_open;
        let show_back = self.state.recovery.full_page.is_none() && self.state.can_go_back();
        (show_sidebar_btn || show_back).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .when(show_sidebar_btn, |row| {
                    row.child(
                        div()
                            .id("top-show-sidebar")
                            .w(px(32.0))
                            .h(px(32.0))
                            .rounded(px(8.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(tokens.control_fill))
                            .tip("Show sidebar (Ctrl+B)", theme)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)))
                            .child(icon(Icon::Split, 15.0, tokens.ink_primary)),
                    )
                })
                .when(show_back, |row| {
                    row.child(
                        div()
                            .id("top-back-library")
                            .w(px(32.0))
                            .h(px(32.0))
                            .rounded(px(8.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(tokens.control_fill))
                            .tip("Back (Alt+Left)", theme)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.go_back(Some(window), cx);
                            }))
                            .child(icon(Icon::ChevronLeft, 16.0, tokens.ink_primary)),
                    )
                })
                .into_any_element()
        })
    }
}
