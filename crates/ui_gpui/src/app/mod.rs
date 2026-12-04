//! Full Round 5 pure GPUI desktop shell (`TimbreApp`).
//!
//! Preserves strict zero-rebuild isolation for all continuously animating leaf
//! elements (`AmbientView`, `SphereView`, `LyricsView`, `ScrubberView`,
//! `ClockLabelView`) via `AnyView::cached(...)`, while running all host
//! network/storage work off the UI thread via `background_executor()`.

mod actions_connect;
mod actions_library;
mod actions_mutations;
mod actions_playback;
mod actions_poll;
mod actions_recovery;
mod album_detail;
mod albums;
pub mod art_cache;
mod artists;
mod drawer;
mod expand;
mod favorites;
mod folders;
mod init;
mod onboarding;
mod playlists;
mod recovery;
mod search;
mod settings;
mod sidebar;
pub mod state;
pub mod text_input;
mod tracks;
mod transport;
pub mod widgets;

use crate::app::art_cache::ArtGpuCache;
use crate::app::state::{AppViewState, NavSection, ShortcutAction, resolve_shortcut};
use crate::app::text_input::TextInput;
use crate::host::AppHost;
use crate::theme::tokens_for;
use crate::views::{
    AmbientView, ClockLabelView, LyricsView, ScrubberView, SphereView, cached_fill,
};
use gpui::{
    AnyView, Context, Entity, FocusHandle, KeyDownEvent, Render, UniformListScrollHandle, Window,
    div, prelude::*, px,
};
use std::sync::Arc;
use timbre_client_core::PlaybackSession;
use timbre_client_kernel::{SmokedPalette, SphereMode, ThemeMode};
use timbre_edge_palette::fallback_palette_for_album;

/// Root GPUI desktop application view hosting onboarding, workspace panes,
/// zero-rebuild animating leaves, recovery surfaces, and Expand overlay.
pub struct TimbreApp {
    pub(crate) host: Arc<dyn AppHost>,
    pub(crate) focus: FocusHandle,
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
    pub(crate) search_sphere: Entity<SphereView>,
    pub(crate) drawer_lyrics: Entity<LyricsView>,
    pub(crate) expand_lyrics: Entity<LyricsView>,
    pub(crate) scrubber: Entity<ScrubberView>,
    pub(crate) expand_scrubber: Entity<ScrubberView>,
    pub(crate) bar_elapsed_label: Entity<ClockLabelView>,
    pub(crate) bar_duration_label: Entity<ClockLabelView>,
    pub(crate) expand_elapsed_label: Entity<ClockLabelView>,
    pub(crate) expand_duration_label: Entity<ClockLabelView>,
    pub(crate) server_url_input: Entity<TextInput>,
    pub(crate) credential_input: Entity<TextInput>,
    pub(crate) search_input: Entity<TextInput>,
    pub(crate) new_playlist_input: Entity<TextInput>,
    pub(crate) album_list_scroll: UniformListScrollHandle,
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
        let track = self.playback.active_track()?;
        if let Some(art_id) = &track.cover_art_id
            && let Some(pal) = self.art_cache.read(cx).palette(art_id)
        {
            return Some(pal);
        }
        Some(fallback_palette_for_album(track.album_id.as_str()))
    }

    pub(crate) fn sync_ambient_palette(&self, cx: &mut Context<Self>) {
        let theme = self.state.theme;
        let pal = self.active_song_palette(cx);
        self.ambient
            .update(cx, |view, cx| view.set_state(theme, pal, true, cx));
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
        self.expand_elapsed_label
            .update(cx, |v, cx| v.set_secs(elapsed_secs, cx));
        self.expand_duration_label
            .update(cx, |v, cx| v.set_secs(dur_secs, cx));
    }

    pub(crate) fn sync_leaf_views(&self, cx: &mut Context<Self>) {
        let theme = self.state.theme;
        let pal = self.active_song_palette(cx);
        let sphere_mode = self
            .state
            .active_sphere_mode(self.playback.is_fallback_active());
        let onboarding_mode = if self.state.busy_connecting {
            SphereMode::Syncing
        } else {
            SphereMode::Exploring
        };
        let full_mode = self
            .state
            .full_page_recovery
            .as_ref()
            .map_or(SphereMode::Offline, |f| f.sphere_mode);
        let tls_mode = self
            .state
            .tls_prompt
            .as_ref()
            .map_or(SphereMode::Locked, |p| p.dialog.sphere_mode);
        let toast_mode = self
            .state
            .toast_recovery
            .as_ref()
            .map_or(SphereMode::Transcoding, |t| t.sphere_mode);
        let banner_mode = self
            .state
            .folder_banner
            .as_ref()
            .map_or(SphereMode::Locked, |b| b.sphere_mode);
        let search_mode = if self.state.search_query.trim().is_empty() {
            SphereMode::Exploring
        } else {
            SphereMode::Drifting
        };

        self.ambient
            .update(cx, |v, cx| v.set_state(theme, pal, true, cx));
        self.brand_sphere
            .update(cx, |v, cx| v.set_state(sphere_mode, theme, true, cx));
        self.onboarding_sphere
            .update(cx, |v, cx| v.set_state(onboarding_mode, theme, true, cx));
        self.recovery_full_sphere
            .update(cx, |v, cx| v.set_state(full_mode, theme, true, cx));
        self.recovery_tls_sphere
            .update(cx, |v, cx| v.set_state(tls_mode, theme, true, cx));
        self.recovery_toast_sphere
            .update(cx, |v, cx| v.set_state(toast_mode, theme, true, cx));
        self.recovery_banner_sphere
            .update(cx, |v, cx| v.set_state(banner_mode, theme, true, cx));
        self.search_sphere
            .update(cx, |v, cx| v.set_state(search_mode, theme, true, cx));
        self.drawer_lyrics
            .update(cx, |v, cx| v.set_theme(theme, cx));
        self.expand_lyrics
            .update(cx, |v, cx| v.set_theme(theme, cx));
        self.scrubber.update(cx, |v, cx| v.set_theme(theme, cx));
        self.expand_scrubber
            .update(cx, |v, cx| v.set_theme(theme, cx));
        self.bar_elapsed_label
            .update(cx, |v, cx| v.set_theme(theme, cx));
        self.bar_duration_label
            .update(cx, |v, cx| v.set_theme(theme, cx));
        self.expand_elapsed_label
            .update(cx, |v, cx| v.set_theme(theme, cx));
        self.expand_duration_label
            .update(cx, |v, cx| v.set_theme(theme, cx));
        self.server_url_input
            .update(cx, |input, cx| input.set_theme(theme, cx));
        self.credential_input
            .update(cx, |input, cx| input.set_theme(theme, cx));
        self.search_input
            .update(cx, |input, cx| input.set_theme(theme, cx));
        self.new_playlist_input
            .update(cx, |input, cx| input.set_theme(theme, cx));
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

    fn render_main_stage(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if let Some(full) = self.state.full_page_recovery.clone() {
            return self.render_full_page_recovery(&full, cx).into_any_element();
        }
        match self.state.nav {
            NavSection::Search => self.render_search_view(cx).into_any_element(),
            NavSection::Albums => self.render_albums_view(window, cx).into_any_element(),
            NavSection::Artists => self.render_artists_view(cx).into_any_element(),
            NavSection::Tracks => self.render_tracks_view(cx).into_any_element(),
            NavSection::Folders => self.render_folders_view(cx).into_any_element(),
            NavSection::Favorites => self.render_favorites_view(cx).into_any_element(),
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
        let tokens = tokens_for(self.state.theme);
        let connected = self.state.connected_server.is_some();

        let mut root = div()
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .bg(tokens.on_accent)
            .text_color(tokens.ink_primary)
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .child(AnyView::from(self.ambient.clone()).cached(cached_fill())),
            );

        if connected && self.state.expand_open {
            // Skip workspace behind Expand so translucent layers never bleed through.
            root = root.child(self.render_expand_overlay(cx));
        } else if connected {
            let main_stage = self.render_main_stage(window, cx);
            root = root.child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .flex()
                            .when(self.state.sidebar_open, |row| {
                                row.child(self.render_sidebar(cx))
                            })
                            .child(div().flex_1().min_w(px(0.0)).h_full().child(main_stage))
                            .when(self.state.right_drawer_open, |row| {
                                row.child(self.render_right_drawer(cx))
                            }),
                    )
                    .child(self.render_transport_bar(cx)),
            );
        } else if let Some(full) = self.state.full_page_recovery.clone() {
            root = root.child(self.render_full_page_recovery(&full, cx));
        } else {
            root = root.child(self.render_onboarding(cx));
        }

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
