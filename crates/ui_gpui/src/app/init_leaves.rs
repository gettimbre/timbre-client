//! Leaf entity construction helpers (`AmbientView`, `SphereView`,
//! `LyricsView`, `ScrubberView`, `ClockLabelView`, and `TextInput`) with
//! strict idle-settle animation gating.

use crate::app::TimbreApp;
use crate::app::text_input::TextInput;
use crate::app::volume_slider::VolumeCallback;
use crate::host::AppHost;
use crate::scrubber_element::SeekCallback;
use crate::views::{
    AmbientView, ClockLabelView, LyricsView, ScrubberView, SphereView, VolumeSliderView,
    empty_lyrics_engine,
};
use gpui::{Context, Entity, Window, prelude::*};
use std::sync::Arc;
use timbre_client_kernel::{PlaybackClock, PlaybackState, SphereMode, ThemeMode};

/// Returns `true` only when the ambient background should continuously drift.
/// Color crossfades on theme or track changes still settle automatically inside
/// `AmbientGradientElement` even when this returns `false`.
pub const fn should_animate_ambient(theme: ThemeMode, has_palette: bool, playing: bool) -> bool {
    matches!(theme, ThemeMode::Song) && has_palette && playing
}

/// Returns `true` only for active sphere states so idle exploring, offline,
/// locked, and static empty-state spheres settle to zero frame requests.
pub const fn should_animate_sphere(mode: SphereMode) -> bool {
    matches!(
        mode,
        SphereMode::Playing
            | SphereMode::Scanning
            | SphereMode::Syncing
            | SphereMode::Downloading
            | SphereMode::Searching
            | SphereMode::Transcoding
    )
}

pub(crate) struct LeafViews {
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
}

pub(crate) struct InputEntities {
    pub(crate) server_url: Entity<TextInput>,
    pub(crate) credential: Entity<TextInput>,
    pub(crate) search: Entity<TextInput>,
    pub(crate) new_playlist: Entity<TextInput>,
}

pub(crate) fn create_leaf_views(
    host: &Arc<dyn AppHost>,
    theme: ThemeMode,
    sphere_mode: SphereMode,
    initial_elapsed_secs: u64,
    initial_volume: f32,
    reduce_motion: bool,
    cx: &mut Context<TimbreApp>,
) -> LeafViews {
    let clock = host.clock();
    let weak_seek = cx.weak_entity();
    let seek_cb: SeekCallback = Arc::new(move |ms, cx| {
        let _ = weak_seek.update(cx, |app, cx| app.action_seek_ms(ms, cx));
    });
    let weak_vol_prev = cx.weak_entity();
    let vol_preview: VolumeCallback = Arc::new(move |next: f32, cx| {
        let _ = weak_vol_prev.update(cx, |app, _| app.action_preview_volume(next));
    });
    let weak_vol_commit = cx.weak_entity();
    let vol_commit: VolumeCallback = Arc::new(move |next: f32, cx| {
        let _ = weak_vol_commit.update(cx, |app, cx| app.action_set_volume(next, cx));
    });
    let (drawer_lyrics, expand_lyrics) =
        create_lyrics_leaves(&clock, theme, reduce_motion, &seek_cb, cx);
    let bar_elapsed_label = cx.new(|cx| {
        let mut v = ClockLabelView::new(theme, false);
        v.set_secs(initial_elapsed_secs, cx);
        v
    });
    let volume_slider = cx.new(|_| {
        VolumeSliderView::new(
            "bar-vol-slider",
            initial_volume,
            theme,
            vol_preview,
            vol_commit,
        )
    });

    let sp = |id, mode, sz, anim, cx: &mut Context<TimbreApp>| {
        cx.new(|_| SphereView::new(id, mode, sz, theme, anim))
    };
    LeafViews {
        ambient: cx.new(|cx| {
            let mut v = AmbientView::new(theme, None, false);
            v.set_snap_palette(reduce_motion, cx);
            v
        }),
        expand_ambient: cx.new(|cx| {
            let mut v = AmbientView::with_id("expand-ambient-bg", theme, None, false);
            v.set_snap_palette(reduce_motion, cx);
            v
        }),
        brand_sphere: sp(
            "app-brand-sphere",
            sphere_mode,
            22.0,
            !reduce_motion && should_animate_sphere(sphere_mode),
            cx,
        ),
        onboarding_sphere: sp("onboarding-sphere", SphereMode::Exploring, 56.0, false, cx),
        recovery_full_sphere: sp("recovery-full-sphere", SphereMode::Offline, 64.0, false, cx),
        recovery_tls_sphere: sp("tls-lock-sphere", SphereMode::Locked, 36.0, false, cx),
        recovery_toast_sphere: sp(
            "recovery-toast-sphere",
            SphereMode::Transcoding,
            24.0,
            false,
            cx,
        ),
        recovery_banner_sphere: sp(
            "recovery-banner-sphere",
            SphereMode::Locked,
            22.0,
            false,
            cx,
        ),
        search_empty_sphere: sp("search-empty-sphere", SphereMode::Drifting, 40.0, false, cx),
        drawer_lyrics,
        expand_lyrics,
        scrubber: cx.new(|_| ScrubberView::with_on_seek("bar-scrubber", clock, theme, seek_cb)),
        volume_slider,
        bar_elapsed_label,
        bar_duration_label: cx.new(|_| ClockLabelView::new(theme, true)),
    }
}

fn create_lyrics_leaves(
    clock: &Arc<PlaybackClock>,
    theme: ThemeMode,
    reduce_motion: bool,
    seek_cb: &SeekCallback,
    cx: &mut Context<TimbreApp>,
) -> (Entity<LyricsView>, Entity<LyricsView>) {
    let empty_lyrics = empty_lyrics_engine();
    let drawer = cx.new(|cx| {
        let mut v = LyricsView::with_options(
            "drawer-lyrics",
            0,
            Arc::clone(&empty_lyrics),
            Arc::clone(clock),
            theme,
            16.0,
            32.0,
            Some(Arc::clone(seek_cb)),
        );
        v.set_reduce_motion(reduce_motion, cx);
        v
    });
    let expand = cx.new(|cx| {
        let mut v = LyricsView::with_options(
            "expand-lyrics",
            0,
            empty_lyrics,
            Arc::clone(clock),
            theme,
            28.0,
            52.0,
            Some(Arc::clone(seek_cb)),
        );
        v.set_reduce_motion(reduce_motion, cx);
        v
    });
    (drawer, expand)
}

type InputSpec = (&'static str, &'static str, bool, bool, f32);

fn new_input(
    (id, placeholder, masked, embedded, radius_px): InputSpec,
    initial: String,
    theme: ThemeMode,
    window: &mut Window,
    cx: &mut Context<TimbreApp>,
) -> Entity<TextInput> {
    cx.new(|cx| {
        let mut input = TextInput::new(
            id,
            placeholder,
            initial,
            masked,
            theme,
            radius_px,
            window,
            cx,
        );
        if embedded {
            input.set_embedded(true);
        }
        input
    })
}

pub(crate) fn create_inputs(
    initial_url: String,
    theme: ThemeMode,
    window: &mut Window,
    cx: &mut Context<TimbreApp>,
) -> InputEntities {
    let empty = String::new;
    InputEntities {
        server_url: new_input(
            (
                "onboarding-url",
                "https://127.0.0.1:4533",
                false,
                true,
                10.0,
            ),
            initial_url,
            theme,
            window,
            cx,
        ),
        credential: new_input(
            ("onboarding-cred", "Device key (tbk_...)", true, true, 10.0),
            empty(),
            theme,
            window,
            cx,
        ),
        search: new_input(
            (
                "global-search-input",
                "Search albums, artists, tracks, folders...",
                false,
                true,
                9.0,
            ),
            empty(),
            theme,
            window,
            cx,
        ),
        new_playlist: new_input(
            ("new-playlist-input", "New playlist name", false, false, 8.0),
            empty(),
            theme,
            window,
            cx,
        ),
    }
}

impl TimbreApp {
    pub(crate) fn sync_leaf_views(&self, cx: &mut Context<Self>) {
        let theme = self.state.theme;
        let playing = self.state.playback.playback_state == PlaybackState::Playing;
        let workspace_pal = self.active_song_palette(cx);
        let (expand_theme, expand_pal) = self.expand_theme_and_palette(cx);
        let accent_pal = self.effective_track_palette(cx);
        let bar_theme = if self.state.expand_bar_dark {
            expand_theme
        } else {
            theme
        };
        let bar_pal = if self.state.expand_bar_dark {
            expand_pal
        } else {
            accent_pal
        };
        let reduce = self.state.reduce_motion;
        let workspace_covered = self.state.expand_open && self.state.expand_controls_dark;
        let ambient_animate = !reduce
            && !workspace_covered
            && should_animate_ambient(theme, workspace_pal.is_some(), playing);
        let expand_ambient_animate = !reduce
            && self.state.expand_mounted
            && should_animate_ambient(expand_theme, expand_pal.is_some(), playing);
        self.ambient.update(cx, |v, cx| {
            v.set_state(theme, workspace_pal, ambient_animate, cx);
            v.set_snap_palette(reduce, cx);
        });
        self.expand_ambient.update(cx, |v, cx| {
            v.set_state(expand_theme, expand_pal, expand_ambient_animate, cx);
            v.set_snap_palette(reduce, cx);
        });
        self.sync_sphere_leaves(theme, accent_pal, reduce || workspace_covered, cx);
        let accent_color = self.theme_tokens(cx).accent;
        self.sidebar_rail
            .update(cx, |r, cx| r.set_style(accent_color, reduce, cx));
        self.drawer_rail
            .update(cx, |r, cx| r.set_style(accent_color, reduce, cx));
        self.drawer_lyrics.update(cx, |v, cx| {
            v.set_theme(theme, cx);
            v.set_reduce_motion(reduce, cx);
            v.set_hidden(workspace_covered, cx);
        });
        self.expand_lyrics.update(cx, |v, cx| {
            v.set_theme(expand_theme, cx);
            v.set_reduce_motion(reduce, cx);
        });
        self.scrubber
            .update(cx, |v, cx| v.set_theme_and_palette(bar_theme, bar_pal, cx));
        let volume = self.playback.volume();
        self.volume_slider
            .update(cx, |v, cx| v.set_state(volume, bar_theme, cx));
        for v in [&self.bar_elapsed_label, &self.bar_duration_label] {
            v.update(cx, |v, cx| v.set_theme_and_palette(bar_theme, bar_pal, cx));
        }
        for input in [
            &self.server_url_input,
            &self.credential_input,
            &self.search_input,
            &self.new_playlist_input,
        ] {
            input.update(cx, |input, cx| {
                input.set_theme_and_palette(theme, accent_pal, cx);
            });
        }
    }

    fn sync_sphere_leaves(
        &self,
        theme: ThemeMode,
        accent_pal: Option<timbre_client_kernel::SmokedPalette>,
        reduce: bool,
        cx: &mut Context<Self>,
    ) {
        let sphere_mode = self
            .state
            .active_sphere_mode(self.playback.is_fallback_active());
        let onboarding_mode = if self.state.connection.busy_connecting {
            SphereMode::Syncing
        } else {
            SphereMode::Exploring
        };
        let full_mode = self
            .state
            .recovery
            .full_page
            .as_ref()
            .map_or(SphereMode::Offline, |f| f.sphere_mode);
        let tls_mode = self
            .state
            .recovery
            .tls_prompt
            .as_ref()
            .map_or(SphereMode::Locked, |p| p.dialog.sphere_mode);
        let toast_mode = self
            .state
            .recovery
            .toast
            .as_ref()
            .map_or(SphereMode::Transcoding, |t| t.sphere_mode);
        let banner_mode = self
            .state
            .recovery
            .folder_banner
            .as_ref()
            .map_or(SphereMode::Locked, |b| b.sphere_mode);
        let toast_animate =
            !reduce && self.state.recovery.toast.is_some() && should_animate_sphere(toast_mode);
        for (entity, mode, animate) in [
            (
                &self.brand_sphere,
                sphere_mode,
                !reduce && should_animate_sphere(sphere_mode),
            ),
            (
                &self.onboarding_sphere,
                onboarding_mode,
                !reduce && should_animate_sphere(onboarding_mode),
            ),
            (&self.recovery_full_sphere, full_mode, false),
            (&self.recovery_tls_sphere, tls_mode, false),
            (&self.recovery_toast_sphere, toast_mode, toast_animate),
            (&self.recovery_banner_sphere, banner_mode, false),
            (&self.search_empty_sphere, SphereMode::Drifting, false),
        ] {
            entity.update(cx, |v, cx| {
                v.set_state_with_palette(mode, theme, accent_pal, animate, cx);
            });
        }
    }
}
