//! Leaf entity construction helpers (`AmbientView`, `SphereView`,
//! `LyricsView`, `ScrubberView`, `ClockLabelView`, and `TextInput`) with
//! strict idle-settle animation gating.

use crate::app::TimbreApp;
use crate::app::volume_slider::VolumeCallback;
use crate::frame_clock::software_render;
use crate::host::AppHost;
use crate::lyrics_preview::LyricsPreviewView;
use crate::scrubber_element::SeekCallback;
use crate::views::{
    AmbientView, ClockLabelView, LyricsOffsetCallback, LyricsView, ScrubberView, SphereView,
    VolumeSliderView, empty_lyrics_engine,
};
use gpui::{Context, Entity, Subscription, Window, prelude::*};
use std::sync::Arc;
use timbre_client_core::{LyricsMotionPreset, RightTab};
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
    pub(crate) recovery_toast_sphere: Entity<SphereView>,
    pub(crate) drawer_lyrics: Entity<LyricsView>,
    pub(crate) expand_lyrics: Entity<LyricsView>,
    pub(crate) lyrics_preview: Entity<LyricsPreviewView>,
    pub(crate) scrubber: Entity<ScrubberView>,
    pub(crate) volume_slider: Entity<VolumeSliderView>,
    pub(crate) bar_elapsed_label: Entity<ClockLabelView>,
    pub(crate) bar_duration_label: Entity<ClockLabelView>,
}

pub(crate) fn create_leaf_views(
    host: &Arc<dyn AppHost>,
    theme: ThemeMode,
    initial_elapsed_secs: u64,
    initial_volume: f32,
    reduce_motion: bool,
    lyrics_motion: LyricsMotionPreset,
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
    let weak_offset = cx.weak_entity();
    let offset_cb: LyricsOffsetCallback = Arc::new(move |offset_ms, cx| {
        let _ = weak_offset.update(cx, |app, cx| app.action_set_lyrics_offset(offset_ms, cx));
    });
    let (drawer_lyrics, expand_lyrics) = create_lyrics_leaves(
        &clock,
        theme,
        reduce_motion,
        lyrics_motion,
        &seek_cb,
        &offset_cb,
        cx,
    );
    let lyrics_preview = cx.new(|_| LyricsPreviewView::new(theme, lyrics_motion, reduce_motion));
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
        recovery_toast_sphere: sp(
            "recovery-toast-sphere",
            SphereMode::Transcoding,
            24.0,
            false,
            cx,
        ),
        drawer_lyrics,
        expand_lyrics,
        lyrics_preview,
        scrubber: cx.new(|_| ScrubberView::with_on_seek("bar-scrubber", clock, theme, seek_cb)),
        volume_slider,
        bar_elapsed_label,
        bar_duration_label: cx.new(|_| ClockLabelView::new(theme, true)),
    }
}

pub(crate) fn observe_lyrics_activation(
    window: &mut Window,
    cx: &mut Context<TimbreApp>,
) -> Subscription {
    cx.observe_window_activation(window, |this, window, cx| {
        if window.is_window_active() && this.host.clock().state() == PlaybackState::Playing {
            this.notify_visible_lyrics_leaves(cx);
        }
    })
}

fn create_lyrics_leaves(
    clock: &Arc<PlaybackClock>,
    theme: ThemeMode,
    reduce_motion: bool,
    lyrics_motion: LyricsMotionPreset,
    seek_cb: &SeekCallback,
    offset_cb: &LyricsOffsetCallback,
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
            18.0,
            32.0,
            Some(Arc::clone(seek_cb)),
        );
        v.set_on_offset_change(Some(Arc::clone(offset_cb)));
        v.set_motion_preset(lyrics_motion, cx);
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
            31.0,
            52.0,
            Some(Arc::clone(seek_cb)),
        );
        v.set_on_offset_change(Some(Arc::clone(offset_cb)));
        v.set_motion_preset(lyrics_motion, cx);
        v.set_reduce_motion(reduce_motion, cx);
        v
    });
    (drawer, expand)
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
        let reduce = self.state.reduce_motion || software_render(cx);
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
        let drawer_accent = (theme == ThemeMode::Song).then_some(accent_color);
        let expand_accent =
            (expand_theme == ThemeMode::Song).then(|| self.expand_tokens(cx).accent);
        self.sidebar_rail
            .update(cx, |r, cx| r.set_style(accent_color, reduce, cx));
        self.drawer_rail
            .update(cx, |r, cx| r.set_style(accent_color, reduce, cx));
        let lyrics_motion = self.state.lyrics_motion;
        let preview_motion = self.state.preview_lyrics_motion.unwrap_or(lyrics_motion);
        self.drawer_lyrics.update(cx, |v, cx| {
            v.set_theme(theme, cx);
            v.set_accent(drawer_accent, cx);
            v.set_motion_preset(lyrics_motion, cx);
            v.set_reduce_motion(reduce, cx);
            v.set_hidden(workspace_covered, cx);
            v.set_playing(playing, cx);
        });
        self.expand_lyrics.update(cx, |v, cx| {
            v.set_theme(expand_theme, cx);
            v.set_accent(expand_accent, cx);
            v.set_motion_preset(lyrics_motion, cx);
            v.set_reduce_motion(reduce, cx);
            v.set_playing(playing, cx);
        });
        self.lyrics_preview.update(cx, |v, cx| {
            v.set_appearance(theme, drawer_accent, cx);
            v.set_preset(preview_motion, cx);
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
            &self.provider_link_input,
        ]
        .into_iter()
        .chain(self.setup_inputs.iter().map(|(_, i)| i))
        {
            input.update(cx, |input, cx| {
                input.set_theme_and_palette(theme, accent_pal, cx);
            });
        }
        self.sync_mpris_state();
    }

    pub(crate) fn notify_visible_lyrics_leaves(&self, cx: &mut Context<Self>) {
        if !self.state.playback.has_lyrics {
            return;
        }
        let workspace_covered = self.state.expand_open && self.state.expand_controls_dark;
        if self.state.right_drawer_open
            && self.state.right_tab == RightTab::Lyrics
            && !workspace_covered
        {
            self.drawer_lyrics.update(cx, |_, cx| cx.notify());
        }
        if self.state.expand_mounted {
            self.expand_lyrics.update(cx, |_, cx| cx.notify());
        }
    }

    fn sync_sphere_leaves(
        &self,
        theme: ThemeMode,
        accent_pal: Option<timbre_client_kernel::SmokedPalette>,
        reduce: bool,
        cx: &mut Context<Self>,
    ) {
        let toast_mode = self
            .state
            .recovery
            .toast
            .as_ref()
            .map_or(SphereMode::Transcoding, |t| t.sphere_mode);
        let toast_animate =
            !reduce && self.state.recovery.toast.is_some() && should_animate_sphere(toast_mode);
        self.recovery_toast_sphere.update(cx, |v, cx| {
            v.set_state_with_palette(toast_mode, theme, accent_pal, toast_animate, cx);
        });
    }
}
