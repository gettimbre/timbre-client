//! Leaf entity construction helpers (`AmbientView`, `SphereView`,
//! `LyricsView`, `ScrubberView`, `ClockLabelView`, and `TextInput`) with
//! strict idle-settle animation gating.

use crate::app::TimbreApp;
use crate::app::text_input::TextInput;
use crate::host::AppHost;
use crate::scrubber_element::SeekCallback;
use crate::views::{
    AmbientView, ClockLabelView, LyricsView, ScrubberView, SphereView, empty_lyrics_engine,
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
    cx: &mut Context<TimbreApp>,
) -> LeafViews {
    let clock = host.clock();
    let weak_seek = cx.weak_entity();
    let seek_cb: SeekCallback = Arc::new(move |ms, cx| {
        let _ = weak_seek.update(cx, |app, cx| app.action_seek_ms(ms, cx));
    });
    let (drawer_lyrics, expand_lyrics) = create_lyrics_leaves(&clock, theme, &seek_cb, cx);
    let bar_elapsed_label = cx.new(|cx| {
        let mut v = ClockLabelView::new(theme, false);
        v.set_secs(initial_elapsed_secs, cx);
        v
    });

    LeafViews {
        ambient: cx.new(|_| AmbientView::new(theme, None, false)),
        brand_sphere: new_sphere(
            "app-brand-sphere",
            sphere_mode,
            24.0,
            theme,
            should_animate_sphere(sphere_mode),
            cx,
        ),
        onboarding_sphere: new_sphere(
            "onboarding-sphere",
            SphereMode::Exploring,
            56.0,
            theme,
            false,
            cx,
        ),
        recovery_full_sphere: new_sphere(
            "recovery-full-sphere",
            SphereMode::Offline,
            64.0,
            theme,
            false,
            cx,
        ),
        recovery_tls_sphere: new_sphere(
            "tls-lock-sphere",
            SphereMode::Locked,
            36.0,
            theme,
            false,
            cx,
        ),
        recovery_toast_sphere: new_sphere(
            "recovery-toast-sphere",
            SphereMode::Transcoding,
            24.0,
            theme,
            false,
            cx,
        ),
        recovery_banner_sphere: new_sphere(
            "recovery-banner-sphere",
            SphereMode::Locked,
            22.0,
            theme,
            false,
            cx,
        ),
        search_empty_sphere: new_sphere(
            "search-empty-sphere",
            SphereMode::Drifting,
            40.0,
            theme,
            false,
            cx,
        ),
        drawer_lyrics,
        expand_lyrics,
        scrubber: cx.new(|_| ScrubberView::with_on_seek("bar-scrubber", clock, theme, seek_cb)),
        bar_elapsed_label,
        bar_duration_label: cx.new(|_| ClockLabelView::new(theme, true)),
    }
}

fn create_lyrics_leaves(
    clock: &Arc<PlaybackClock>,
    theme: ThemeMode,
    seek_cb: &SeekCallback,
    cx: &mut Context<TimbreApp>,
) -> (Entity<LyricsView>, Entity<LyricsView>) {
    let empty_lyrics = empty_lyrics_engine();
    let drawer = cx.new(|_| {
        LyricsView::with_options(
            "drawer-lyrics",
            0,
            Arc::clone(&empty_lyrics),
            Arc::clone(clock),
            theme,
            16.0,
            32.0,
            Some(Arc::clone(seek_cb)),
        )
    });
    let expand = cx.new(|_| {
        LyricsView::with_options(
            "expand-lyrics",
            0,
            empty_lyrics,
            Arc::clone(clock),
            theme,
            28.0,
            52.0,
            Some(Arc::clone(seek_cb)),
        )
    });
    (drawer, expand)
}

struct InputSpec {
    id: &'static str,
    placeholder: &'static str,
    initial: String,
    masked: bool,
    embedded: bool,
    radius_px: f32,
}

fn new_input(
    spec: InputSpec,
    theme: ThemeMode,
    window: &mut Window,
    cx: &mut Context<TimbreApp>,
) -> Entity<TextInput> {
    cx.new(|cx| {
        let mut input = TextInput::new(
            spec.id,
            spec.placeholder,
            spec.initial,
            spec.masked,
            theme,
            spec.radius_px,
            window,
            cx,
        );
        if spec.embedded {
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
    InputEntities {
        server_url: new_input(
            InputSpec {
                id: "onboarding-url",
                placeholder: "https://127.0.0.1:4533",
                initial: initial_url,
                masked: false,
                embedded: true,
                radius_px: 10.0,
            },
            theme,
            window,
            cx,
        ),
        credential: new_input(
            InputSpec {
                id: "onboarding-cred",
                placeholder: "Device key (tbk_...)",
                initial: String::new(),
                masked: true,
                embedded: true,
                radius_px: 10.0,
            },
            theme,
            window,
            cx,
        ),
        search: new_input(
            InputSpec {
                id: "global-search-input",
                placeholder: "Search albums, artists, tracks, folders...",
                initial: String::new(),
                masked: false,
                embedded: true,
                radius_px: 9.0,
            },
            theme,
            window,
            cx,
        ),
        new_playlist: new_input(
            InputSpec {
                id: "new-playlist-input",
                placeholder: "New playlist name",
                initial: String::new(),
                masked: false,
                embedded: false,
                radius_px: 8.0,
            },
            theme,
            window,
            cx,
        ),
    }
}

fn new_sphere(
    id: &'static str,
    mode: SphereMode,
    size_px: f32,
    theme: ThemeMode,
    animate: bool,
    cx: &mut Context<TimbreApp>,
) -> Entity<SphereView> {
    cx.new(|_| SphereView::new(id, mode, size_px, theme, animate))
}

impl TimbreApp {
    pub(crate) fn sync_leaf_views(&self, cx: &mut Context<Self>) {
        let theme = self.state.theme;
        let playing = self.state.playback.playback_state == PlaybackState::Playing;
        let (ambient_theme, ambient_pal) = if self.state.expand_open {
            self.expand_theme_and_palette(cx)
        } else {
            (theme, self.active_song_palette(cx))
        };
        let accent_pal = self.effective_track_palette(cx);
        let bar_theme = if self.state.expand_open {
            ambient_theme
        } else {
            theme
        };
        let bar_pal = if self.state.expand_open {
            ambient_pal
        } else {
            accent_pal
        };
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

        let ambient_animate = should_animate_ambient(ambient_theme, ambient_pal.is_some(), playing);
        self.ambient.update(cx, |v, cx| {
            v.set_state(ambient_theme, ambient_pal, ambient_animate, cx);
        });
        let toast_animate =
            self.state.recovery.toast.is_some() && should_animate_sphere(toast_mode);
        for (entity, mode, animate) in [
            (
                &self.brand_sphere,
                sphere_mode,
                should_animate_sphere(sphere_mode),
            ),
            (
                &self.onboarding_sphere,
                onboarding_mode,
                should_animate_sphere(onboarding_mode),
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
        self.drawer_lyrics
            .update(cx, |v, cx| v.set_theme(theme, cx));
        self.expand_lyrics
            .update(cx, |v, cx| v.set_theme(ambient_theme, cx));
        self.scrubber
            .update(cx, |v, cx| v.set_theme_and_palette(bar_theme, bar_pal, cx));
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
}
