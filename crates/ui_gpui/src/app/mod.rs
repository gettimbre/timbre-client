//! Pure GPUI desktop shell (`TimbreApp`).
//!
//! Preserves strict zero-rebuild isolation for all continuously animating leaf
//! elements (`AmbientView`, `SphereView`, `LyricsView`, `ScrubberView`,
//! `ClockLabelView`) via `AnyView::cached(...)`, while running all host
//! network/storage work off the UI thread via `background_executor()`.

mod actions_connect;
mod actions_library;
mod actions_library_sort;
mod actions_mutations;
mod actions_playback;
mod actions_poll;
mod actions_queue;
mod actions_recovery;
mod album_detail;
mod album_tracks;
mod albums;
mod albums_grid;
pub mod art_cache;
mod artists;
mod artists_header;
pub mod cover_art;
mod drawer;
mod drawer_queue;
mod drawer_queue_row;
mod ellipsis;
mod expand;
mod favorites;
mod folders;
mod init;
mod init_leaves;
mod onboarding;
mod playlists;
mod recovery;
mod search;
mod search_results;
mod settings;
mod sidebar;
mod sidebar_pinned;
pub mod state;
mod surface;
pub mod text_input;
mod tracks;
mod tracks_row;
mod transport;
mod volume_slider;
pub mod widgets;
mod window_chrome;

use crate::app::art_cache::ArtGpuCache;
use crate::app::state::{AppViewState, NavSection, ShortcutAction, resolve_shortcut};
use crate::app::text_input::TextInput;
use crate::host::AppHost;
use crate::theme::{ThemeTokens, tokens_for_with_palette};
use crate::views::{
    AmbientView, ClockLabelView, LyricsView, ScrubberView, SphereView, cached_fill,
};
use gpui::{
    AnyView, Context, Entity, FocusHandle, KeyDownEvent, Render, Subscription,
    UniformListScrollHandle, Window, div, prelude::*, px,
};
use std::sync::Arc;
use timbre_client_core::PlaybackSession;
use timbre_client_kernel::{SmokedPalette, ThemeMode};

/// Root GPUI desktop application view hosting onboarding, workspace panes,
/// zero-rebuild animating leaves, recovery surfaces, and Expand overlay.
pub struct TimbreApp {
    pub(crate) host: Arc<dyn AppHost>,
    pub(crate) focus: FocusHandle,
    pub(crate) _focus_subs: Vec<Subscription>,
    pub(crate) state: AppViewState,
    pub(crate) playback: PlaybackSession,
    pub(crate) art_cache: Entity<ArtGpuCache>,
    pub(crate) ambient: Entity<AmbientView>,
    pub(crate) brand_sphere: Entity<SphereView>,
    pub(crate) onboarding_sphere: Entity<SphereView>,
    pub(crate) recovery_full_sphere: Entity<SphereView>,
    pub(crate) recovery_tls_sphere: Entity<SphereView>,
    pub(crate) recovery_toast_sphere: Entity<SphereView>,
    pub(crate) recovery_banner_sphere: Entity<SphereView>,
    pub(crate) search_bar_sphere: Entity<SphereView>,
    pub(crate) search_empty_sphere: Entity<SphereView>,
    pub(crate) drawer_lyrics: Entity<LyricsView>,
    pub(crate) expand_lyrics: Entity<LyricsView>,
    pub(crate) scrubber: Entity<ScrubberView>,
    pub(crate) bar_elapsed_label: Entity<ClockLabelView>,
    pub(crate) bar_duration_label: Entity<ClockLabelView>,
    pub(crate) server_url_input: Entity<TextInput>,
    pub(crate) credential_input: Entity<TextInput>,
    pub(crate) search_input: Entity<TextInput>,
    pub(crate) new_playlist_input: Entity<TextInput>,
    pub(crate) album_grid_scroll: UniformListScrollHandle,
    pub(crate) artists_scroll: UniformListScrollHandle,
    pub(crate) tracks_scroll: UniformListScrollHandle,
    pub(crate) queue_scroll: UniformListScrollHandle,
}

impl TimbreApp {
    pub(crate) fn any_text_input_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.server_url_input.read(cx).is_focused(window)
            || self.credential_input.read(cx).is_focused(window)
            || self.search_input.read(cx).is_focused(window)
            || self.new_playlist_input.read(cx).is_focused(window)
    }

    /// Detect when a `TextInput` still owns GPUI window focus after the view
    /// hosting it was unmounted (for example switching tabs from Search or
    /// opening Expand), which would otherwise drop all root keyboard shortcuts.
    fn has_stranded_input_focus(&self, window: &Window, cx: &Context<Self>) -> bool {
        let connected = self.state.connected_server.is_some();
        let onboarding_mounted = !connected && self.state.full_page_recovery.is_none();
        let workspace_mounted =
            connected && !self.state.expand_open && self.state.full_page_recovery.is_none();
        let search_mounted = workspace_mounted && self.state.nav == NavSection::Search;
        let playlist_mounted = workspace_mounted && self.state.nav == NavSection::Playlists;

        (!onboarding_mounted
            && (self.server_url_input.read(cx).is_focused(window)
                || self.credential_input.read(cx).is_focused(window)))
            || (!search_mounted && self.search_input.read(cx).is_focused(window))
            || (!playlist_mounted && self.new_playlist_input.read(cx).is_focused(window))
    }

    pub(crate) fn active_song_palette(&self, cx: &Context<Self>) -> Option<SmokedPalette> {
        if self.state.theme != ThemeMode::Song {
            return None;
        }
        self.playing_track_palette(cx)
    }

    pub(crate) fn effective_track_palette(&self, cx: &Context<Self>) -> Option<SmokedPalette> {
        if self.state.theme == ThemeMode::Mono {
            return None;
        }
        self.playing_track_palette(cx)
    }

    pub(crate) fn playing_track_palette(&self, cx: &Context<Self>) -> Option<SmokedPalette> {
        let track = self.playback.active_track()?;
        let art_id = track.cover_art_id.as_ref()?;
        self.art_cache.read(cx).palette(art_id)
    }

    pub(crate) fn expand_theme_and_palette(
        &self,
        cx: &Context<Self>,
    ) -> (ThemeMode, Option<SmokedPalette>) {
        if let Some(pal) = self.playing_track_palette(cx) {
            (ThemeMode::Song, Some(pal))
        } else {
            (self.state.theme, None)
        }
    }

    pub(crate) fn expand_tokens(&self, cx: &Context<Self>) -> ThemeTokens {
        let (theme, pal) = self.expand_theme_and_palette(cx);
        tokens_for_with_palette(theme, pal)
    }

    pub(crate) fn theme_tokens(&self, cx: &Context<Self>) -> ThemeTokens {
        tokens_for_with_palette(self.state.theme, self.effective_track_palette(cx))
    }

    pub(crate) fn sync_ambient_palette(&self, cx: &mut Context<Self>) {
        self.sync_leaf_views(cx);
    }

    pub(crate) fn sync_clock_labels(
        &self,
        elapsed_secs: u64,
        duration_ms: u64,
        cx: &mut Context<Self>,
    ) {
        let dur_secs = duration_ms / 1_000;
        self.bar_elapsed_label
            .update(cx, |v, cx| v.set_secs(elapsed_secs, cx));
        self.bar_duration_label
            .update(cx, |v, cx| v.set_secs(dur_secs, cx));
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ctrl_or_cmd = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        let focused_input = self.any_text_input_focused(window, cx);
        let Some(action) = resolve_shortcut(&event.keystroke.key, ctrl_or_cmd, focused_input)
        else {
            return;
        };
        match action {
            ShortcutAction::TogglePlay => self.action_toggle_play(cx),
            ShortcutAction::OpenSearch => {
                if self.state.connected_server.is_some() {
                    self.state.nav = NavSection::Search;
                    self.state.expand_open = false;
                    self.state.settings_open = false;
                    let handle = self.search_input.read(cx).focus_handle().clone();
                    handle.focus(window);
                    self.sync_leaf_views(cx);
                    cx.notify();
                }
            }
            ShortcutAction::ToggleExpand => {
                if self.state.connected_server.is_some() {
                    self.state.expand_open = !self.state.expand_open;
                    self.state.settings_open = false;
                    self.focus.focus(window);
                    self.sync_leaf_views(cx);
                    cx.notify();
                }
            }
            ShortcutAction::SeekBackward => {
                let pos = self.host.clock().position_ms();
                self.action_seek_ms(pos.saturating_sub(5_000), cx);
            }
            ShortcutAction::SeekForward => {
                let snap = self.host.clock().snapshot();
                let dur = self.active_duration_ms().max(snap.duration_ms);
                let target = if dur > 0 {
                    snap.position_ms.saturating_add(5_000).min(dur)
                } else {
                    snap.position_ms.saturating_add(5_000)
                };
                self.action_seek_ms(target, cx);
            }
            ShortcutAction::Escape => {
                if self.state.tls_prompt.is_some() {
                    self.state.tls_prompt = None;
                } else if self.state.expand_open {
                    self.state.expand_open = false;
                } else if self.state.settings_open {
                    self.state.settings_open = false;
                }
                self.focus.focus(window);
                self.sync_leaf_views(cx);
                cx.notify();
            }
        }
    }

    pub(crate) fn render_main_stage(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if let Some(full) = self.state.full_page_recovery.clone() {
            return self.render_full_page_recovery(&full, cx).into_any_element();
        }
        match self.state.nav {
            NavSection::Search => self.render_search_view(window, cx).into_any_element(),
            NavSection::Albums => self.render_albums_view(window, cx).into_any_element(),
            NavSection::Artists => self.render_artists_view(window, cx).into_any_element(),
            NavSection::Tracks => self.render_tracks_view(window, cx).into_any_element(),
            NavSection::Folders => self.render_folders_view(cx).into_any_element(),
            NavSection::Favorites => self.render_favorites_view(window, cx).into_any_element(),
            NavSection::Playlists => self.render_playlists_view(cx).into_any_element(),
        }
    }
}

impl Render for TimbreApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.state.needs_root_focus || self.has_stranded_input_focus(window, cx) {
            self.state.needs_root_focus = false;
            self.focus.focus(window);
        }
        let tokens = self.theme_tokens(cx);
        let connected = self.state.connected_server.is_some();

        // Keep the root div transparent so `AmbientGradientElement`'s straight-alpha
        // pixels let Windows Acrylic blur shine through smoothly.
        let body = if connected && self.state.expand_open {
            self.render_expand_shell(window, cx)
        } else if connected {
            self.render_connected_shell(window, &tokens, cx)
        } else if let Some(full) = self.state.full_page_recovery.clone() {
            div()
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .child(crate::app::window_chrome::render_frameless_topbar(
                    None, &tokens,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_h(px(0.0))
                        .child(self.render_full_page_recovery(&full, cx)),
                )
                .into_any_element()
        } else {
            self.render_onboarding(window, cx).into_any_element()
        };

        let mut root = div()
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .relative()
            .text_color(tokens.ink_primary)
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .child(AnyView::from(self.ambient.clone()).cached(cached_fill())),
            )
            .child(body);

        if self.state.settings_open && connected {
            root = root.child(self.render_settings_popover(cx));
        }
        if let Some(toast) = self.state.toast_recovery.clone() {
            root = root.child(self.render_toast_recovery(&toast, cx));
        }
        if let Some(tls) = self.state.tls_prompt.clone() {
            root = root.child(self.render_tls_dialog(&tls, cx));
        }
        root
    }
}
