//! Pure GPUI desktop shell (`TimbreApp`).
//!
//! Preserves strict zero-rebuild isolation for continuously animating leaf
//! elements (`AmbientView`, `SphereView`, `LyricsView`, `ScrubberView`,
//! `ClockLabelView`) and cached workspace panes (`SidebarPaneView`,
//! `StagePaneView`, `DrawerPaneView`) via `AnyView::cached(...)`, while
//! running all host network/storage work off the UI thread.

mod actions_art;
mod actions_connect;
mod actions_library;
mod actions_library_detail;
mod actions_library_sort;
mod actions_mutations;
mod actions_nav;
mod actions_playback;
mod actions_playback_load;
mod actions_poll;
mod actions_provider_writes;
mod actions_queue;
mod actions_recovery;
mod actions_remote;
mod actions_sources;
mod actions_sources_auth;
mod actions_sources_auth_flow;
mod actions_sources_items;
mod actions_sources_library;
mod actions_sources_setup;
mod actions_station;
mod actions_stream;
mod album_detail;
mod album_tracks;
mod albums;
mod albums_grid;
pub mod art_cache;
mod art_decode;
mod art_lru;
mod art_tracker;
mod artists;
mod artists_header;
mod cached_panes;
pub mod cover_art;
mod drawer;
mod drawer_queue;
mod drawer_queue_row;
mod ellipsis;
mod expand;
mod expand_sheet;
mod favorites;
mod folders;
mod hero_flight;
mod init;
mod init_inputs;
mod init_leaves;
pub mod layout;
pub mod motion;
mod onboarding;
mod playlists;
mod playlists_header;
mod recovery;
mod recovery_tls;
mod remote_album;
mod remote_artist;
mod remote_artist_parts;
mod remote_facts;
mod remote_item_row;
mod remote_picker;
mod remote_related;
mod remote_row_parts;
mod remote_stage;
mod remote_tracks;
mod search;
mod search_remote;
pub mod search_results;
mod search_suggest;
mod settings;
mod shortcuts;
mod sidebar;
mod sidebar_nav;
mod sidebar_pinned;
mod sources;
mod sources_auth;
mod sources_collections;
mod sources_library;
mod sources_link;
mod sources_setup;
mod sources_setup_card;
pub mod state;
mod station_panel;
mod surface;
pub mod text_input;
mod tooltip;
mod tracks;
mod tracks_row;
mod transport;
mod transport_controls;
pub(crate) mod volume_slider;
pub mod widgets;
mod widgets_buttons;
mod widgets_links;
mod window_chrome;

use crate::app::art_cache::ArtGpuCache;
use crate::app::cached_panes::{DrawerPaneView, OverlayHostView, SidebarPaneView, StagePaneView};
use crate::app::expand_sheet::ExpandSheetView;
use crate::app::hero_flight::{DetailCoverProbe, HeroFlightView};
use crate::app::state::{AppViewState, Route, SmoothScrollStates};
use crate::app::text_input::TextInput;
use crate::host::AppHost;
use crate::theme::{ThemeTokens, tokens_for_with_palette};
use crate::views::{
    AmbientView, ClockLabelView, DrawerTabProbe, LyricsView, RailView, ScrubberView,
    SidebarNavProbe, SphereView, VolumeSliderView, cached_fill,
};
use gpui::{
    AnyElement, AnyView, Context, Entity, FocusHandle, MouseButton, MouseDownEvent,
    NavigationDirection, Render, ScrollHandle, Subscription, UniformListScrollHandle, Window, div,
    prelude::*, px,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use timbre_client_core::PlaybackSession;
use timbre_client_kernel::{SmokedPalette, ThemeMode};

pub use init_leaves::{should_animate_ambient, should_animate_sphere};
pub use tracks_row::tracks_window_range;

/// Root GPUI desktop application view hosting onboarding, cached workspace
/// panes, zero-rebuild animating leaves, recovery surfaces, and Expand overlay.
pub struct TimbreApp {
    pub(crate) host: Arc<dyn AppHost>,
    pub(crate) focus: FocusHandle,
    pub(crate) _focus_subs: Vec<Subscription>,
    pub(crate) state: AppViewState,
    pub(crate) playback: PlaybackSession,
    pub(crate) art_cache: Entity<ArtGpuCache>,
    pub(crate) sidebar_pane: Entity<SidebarPaneView>,
    pub(crate) stage_pane: Entity<StagePaneView>,
    pub(crate) drawer_pane: Entity<DrawerPaneView>,
    pub(crate) overlay_host: Entity<OverlayHostView>,
    pub(crate) expand_sheet: Entity<ExpandSheetView>,
    pub(crate) hero_flight_view: Entity<HeroFlightView>,
    pub(crate) sidebar_rail: Entity<RailView>,
    pub(crate) drawer_rail: Entity<RailView>,
    pub(crate) sidebar_nav_probe: Rc<Cell<SidebarNavProbe>>,
    pub(crate) drawer_tab_probe: Rc<Cell<DrawerTabProbe>>,
    pub(crate) detail_cover_probe: Rc<Cell<DetailCoverProbe>>,
    pub(crate) measured_stage_width_px: Rc<Cell<Option<f32>>>,
    pub(crate) ambient: Entity<AmbientView>,
    pub(crate) expand_ambient: Entity<AmbientView>,
    pub(crate) brand_sphere: Entity<SphereView>,
    pub(crate) onboarding_sphere: Entity<SphereView>,
    pub(crate) recovery_full_sphere: Entity<SphereView>,
    pub(crate) recovery_tls_sphere: Entity<SphereView>,
    pub(crate) recovery_toast_sphere: Entity<SphereView>,
    pub(crate) recovery_banner_sphere: Entity<SphereView>,
    pub(crate) search_empty_sphere: Entity<SphereView>,
    pub(crate) drawer_lyrics: Entity<LyricsView>,
    pub(crate) expand_lyrics: Entity<LyricsView>,
    pub(crate) scrubber: Entity<ScrubberView>,
    pub(crate) volume_slider: Entity<VolumeSliderView>,
    pub(crate) bar_elapsed_label: Entity<ClockLabelView>,
    pub(crate) bar_duration_label: Entity<ClockLabelView>,
    pub(crate) server_url_input: Entity<TextInput>,
    pub(crate) credential_input: Entity<TextInput>,
    pub(crate) search_input: Entity<TextInput>,
    pub(crate) new_playlist_input: Entity<TextInput>,
    pub(crate) provider_link_input: Entity<TextInput>,
    /// Inputs of the open Configure section, keyed by config field key.
    pub(crate) setup_inputs: Vec<(String, Entity<TextInput>)>,
    pub(crate) album_grid_scroll: UniformListScrollHandle,
    pub(crate) artists_scroll: UniformListScrollHandle,
    pub(crate) tracks_scroll: UniformListScrollHandle,
    pub(crate) playlist_scroll: UniformListScrollHandle,
    pub(crate) folders_scroll: UniformListScrollHandle,
    pub(crate) queue_scroll: UniformListScrollHandle,
    pub(crate) album_detail_scroll: ScrollHandle,
    pub(crate) artist_detail_scroll: ScrollHandle,
    pub(crate) search_scroll: ScrollHandle,
    pub(crate) sources_scroll: ScrollHandle,
    pub(crate) remote_scroll: ScrollHandle,
    pub(crate) favorites_scroll: ScrollHandle,
    pub(crate) playlists_list_scroll: ScrollHandle,
    pub(crate) settings_devices_scroll: ScrollHandle,
    pub(crate) smooth_scrolls: SmoothScrollStates,
}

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

    fn has_stranded_input_focus(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.state.has_stranded_input_focus(
            self.server_url_input.read(cx).is_focused(window),
            self.credential_input.read(cx).is_focused(window),
            self.search_input.read(cx).is_focused(window),
            self.new_playlist_input.read(cx).is_focused(window),
        ) || self
            .state
            .has_stranded_link_input_focus(self.provider_link_input.read(cx).is_focused(window))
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
        // Keep Pure Dark strictly monochrome inside Expand; Aura and Light use
        // the immersive dark velvet song palette when cover art is available.
        if self.state.theme == ThemeMode::Mono {
            return (ThemeMode::Mono, None);
        }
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

    pub(crate) fn render_main_stage(
        &mut self,
        window: &mut Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(full) = self.state.recovery.full_page.as_ref() {
            return self
                .render_full_page_recovery(full, tokens, cx)
                .into_any_element();
        }
        match &self.state.route {
            Route::Albums { detail: Some(_) } => self.render_album_detail_stage(window, tokens, cx),
            Route::Albums { detail: None } => self
                .render_albums_view(window, tokens, cx)
                .into_any_element(),
            Route::Tracks => self
                .render_tracks_view(window, tokens, cx)
                .into_any_element(),
            Route::Artists => self
                .render_artists_view(window, tokens, cx)
                .into_any_element(),
            Route::Folders => self.render_folders_view(tokens, cx).into_any_element(),
            Route::Favorites => self
                .render_favorites_view(window, tokens, cx)
                .into_any_element(),
            Route::Playlists => self
                .render_playlists_view(window, tokens, cx)
                .into_any_element(),
            Route::Sources => self.render_sources_view(tokens, cx).into_any_element(),
            Route::Remote(page) => {
                let page = page.clone();
                self.render_remote_stage(&page, window, tokens, cx)
            }
            Route::Search => self
                .render_search_view(window, tokens, cx)
                .into_any_element(),
        }
    }
}

impl Render for TimbreApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.state.sources.needs_link_focus {
            self.state.sources.needs_link_focus = false;
            if self.state.sources.active_link_needs_input() && self.state.route == Route::Sources {
                let handle = self.provider_link_input.read(cx).focus_handle().clone();
                handle.focus(window);
            }
        }
        if self.state.needs_root_focus || self.has_stranded_input_focus(window, cx) {
            self.state.needs_root_focus = false;
            self.focus.focus(window);
        }
        let tokens = self.theme_tokens(cx);
        let connected = self.state.connection.connected_server.is_some();

        // Keep the root div transparent so `AmbientGradientElement`'s straight-alpha
        // pixels let Windows Acrylic blur shine through smoothly.
        let body = if connected {
            self.render_connected_layers(&tokens, cx)
        } else if let Some(full) = self.state.recovery.full_page.as_ref() {
            div()
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .child(crate::app::window_chrome::render_frameless_topbar(
                    None, &tokens, cx,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_h(px(0.0))
                        .child(self.render_full_page_recovery(full, &tokens, cx)),
                )
                .into_any_element()
        } else {
            self.render_onboarding(window, &tokens, cx)
                .into_any_element()
        };

        let mut root = div()
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .relative()
            .text_color(tokens.ink_primary)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                    if this.state.connection.connected_server.is_some()
                        && this.state.recovery.tls_prompt.is_none()
                    {
                        this.go_back(Some(window), cx);
                    }
                }),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .child(AnyView::from(self.ambient.clone()).cached(cached_fill())),
            )
            .child(body);

        let has_overlay = (self.state.settings_open && connected)
            || self.state.recovery.toast.is_some()
            || self.state.recovery.tls_prompt.is_some();
        if has_overlay {
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .child(AnyView::from(self.overlay_host.clone())),
            );
        }
        root
    }
}
