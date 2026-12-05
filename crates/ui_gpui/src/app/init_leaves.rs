//! Leaf entity construction helpers (`AmbientView`, `SphereView`,
//! `LyricsView`, `ScrubberView`, `ClockLabelView`, and `TextInput`).

use crate::app::TimbreApp;
use crate::app::text_input::TextInput;
use crate::host::AppHost;
use crate::scrubber_element::SeekCallback;
use crate::views::{AmbientView, ClockLabelView, LyricsView, ScrubberView, SphereView};
use gpui::{Context, Entity, Window, prelude::*};
use std::sync::Arc;
use timbre_client_core::LyricsEngine;
use timbre_client_kernel::{LyricsTrack, SphereMode, ThemeMode};

pub(crate) struct LeafViews {
    pub(crate) ambient: Entity<AmbientView>,
    pub(crate) brand_sphere: Entity<SphereView>,
    pub(crate) onboarding_sphere: Entity<SphereView>,
    pub(crate) recovery_full_sphere: Entity<SphereView>,
    pub(crate) recovery_tls_sphere: Entity<SphereView>,
    pub(crate) recovery_toast_sphere: Entity<SphereView>,
    pub(crate) recovery_banner_sphere: Entity<SphereView>,
    pub(crate) search_bar_sphere: Entity<SphereView>,
    pub(crate) search_empty_sphere: Entity<SphereView>,
    pub(crate) expand_sphere: Entity<SphereView>,
    pub(crate) drawer_lyrics: Entity<LyricsView>,
    pub(crate) expand_lyrics: Entity<LyricsView>,
    pub(crate) scrubber: Entity<ScrubberView>,
    pub(crate) expand_scrubber: Entity<ScrubberView>,
    pub(crate) bar_elapsed_label: Entity<ClockLabelView>,
    pub(crate) bar_duration_label: Entity<ClockLabelView>,
    pub(crate) expand_elapsed_label: Entity<ClockLabelView>,
    pub(crate) expand_duration_label: Entity<ClockLabelView>,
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
    let empty_lyrics = Arc::new(LyricsEngine::new(LyricsTrack {
        language: None,
        description: None,
        synced: false,
        lines: Vec::new(),
    }));
    let weak_seek = cx.weak_entity();
    let seek_cb: SeekCallback = Arc::new(move |ms, cx| {
        let _ = weak_seek.update(cx, |app, cx| app.action_seek_ms(ms, cx));
    });

    let bar_elapsed_label = cx.new(|cx| {
        let mut v = ClockLabelView::new(theme, false);
        v.set_secs(initial_elapsed_secs, cx);
        v
    });
    let expand_elapsed_label = cx.new(|cx| {
        let mut v = ClockLabelView::new(theme, false);
        v.set_secs(initial_elapsed_secs, cx);
        v
    });

    LeafViews {
        ambient: cx.new(|_| AmbientView::new(theme, None, true)),
        brand_sphere: new_sphere("app-brand-sphere", sphere_mode, 24.0, theme, cx),
        onboarding_sphere: new_sphere("onboarding-sphere", SphereMode::Exploring, 56.0, theme, cx),
        recovery_full_sphere: new_sphere(
            "recovery-full-sphere",
            SphereMode::Offline,
            64.0,
            theme,
            cx,
        ),
        recovery_tls_sphere: new_sphere("tls-lock-sphere", SphereMode::Locked, 36.0, theme, cx),
        recovery_toast_sphere: new_sphere(
            "recovery-toast-sphere",
            SphereMode::Transcoding,
            24.0,
            theme,
            cx,
        ),
        recovery_banner_sphere: new_sphere(
            "recovery-banner-sphere",
            SphereMode::Locked,
            22.0,
            theme,
            cx,
        ),
        search_bar_sphere: new_sphere("search-bar-sphere", SphereMode::Exploring, 22.0, theme, cx),
        search_empty_sphere: new_sphere(
            "search-empty-sphere",
            SphereMode::Drifting,
            44.0,
            theme,
            cx,
        ),
        expand_sphere: new_sphere("expand-sphere", sphere_mode, 22.0, theme, cx),
        drawer_lyrics: cx.new(|_| {
            LyricsView::with_options(
                "drawer-lyrics",
                0,
                Arc::clone(&empty_lyrics),
                Arc::clone(&clock),
                theme,
                16.0,
                32.0,
                Some(Arc::clone(&seek_cb)),
            )
        }),
        expand_lyrics: cx.new(|_| {
            LyricsView::with_options(
                "expand-lyrics",
                0,
                empty_lyrics,
                Arc::clone(&clock),
                theme,
                28.0,
                52.0,
                Some(Arc::clone(&seek_cb)),
            )
        }),
        scrubber: cx.new(|_| {
            ScrubberView::with_on_seek(
                "bar-scrubber",
                Arc::clone(&clock),
                theme,
                Arc::clone(&seek_cb),
            )
        }),
        expand_scrubber: cx
            .new(|_| ScrubberView::with_on_seek("exp-scrubber", clock, theme, seek_cb)),
        bar_elapsed_label,
        bar_duration_label: cx.new(|_| ClockLabelView::new(theme, true)),
        expand_elapsed_label,
        expand_duration_label: cx.new(|_| ClockLabelView::new(theme, true)),
    }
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
                embedded: false,
                radius_px: 4.0,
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
                embedded: false,
                radius_px: 4.0,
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
                radius_px: 8.0,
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
                radius_px: 4.0,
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
    cx: &mut Context<TimbreApp>,
) -> Entity<SphereView> {
    cx.new(|_| SphereView::new(id, mode, size_px, theme, true))
}

impl TimbreApp {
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
            SphereMode::Searching
        };

        self.ambient
            .update(cx, |v, cx| v.set_state(theme, pal, true, cx));
        for (entity, mode) in [
            (&self.brand_sphere, sphere_mode),
            (&self.onboarding_sphere, onboarding_mode),
            (&self.recovery_full_sphere, full_mode),
            (&self.recovery_tls_sphere, tls_mode),
            (&self.recovery_toast_sphere, toast_mode),
            (&self.recovery_banner_sphere, banner_mode),
            (&self.search_bar_sphere, search_mode),
            (&self.search_empty_sphere, SphereMode::Drifting),
            (&self.expand_sphere, sphere_mode),
        ] {
            entity.update(cx, |v, cx| v.set_state(mode, theme, true, cx));
        }
        for v in [&self.drawer_lyrics, &self.expand_lyrics] {
            v.update(cx, |v, cx| v.set_theme(theme, cx));
        }
        for v in [&self.scrubber, &self.expand_scrubber] {
            v.update(cx, |v, cx| v.set_theme(theme, cx));
        }
        for v in [
            &self.bar_elapsed_label,
            &self.bar_duration_label,
            &self.expand_elapsed_label,
            &self.expand_duration_label,
        ] {
            v.update(cx, |v, cx| v.set_theme(theme, cx));
        }
        for input in [
            &self.server_url_input,
            &self.credential_input,
            &self.search_input,
            &self.new_playlist_input,
        ] {
            input.update(cx, |input, cx| input.set_theme(theme, cx));
        }
    }
}
