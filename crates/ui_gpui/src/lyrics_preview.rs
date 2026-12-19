//! Live animated mini-lyrics preview embedded inside the Settings popover.
//!
//! Renders the real [`SpringLyricsElement`] against a self-contained looping
//! sample track so hovering or selecting any of the four [`LyricsMotionPreset`]
//! options immediately demonstrates its scroll physics, word illumination,
//! lift/pop envelope, accent highlight, and depth hierarchy.

use crate::lyrics_element::SpringLyricsElement;
use crate::scale::px;
use gpui::{Context, Hsla, Render, Window, canvas, div, hsla, prelude::*};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use timbre_client_core::{LyricsEngine, LyricsMotionPreset};
use timbre_client_kernel::{
    LyricsLine, LyricsTrack, PlaybackClock, PlaybackState, ThemeMode, WordCue,
};

const PREVIEW_LOOP_MS: u64 = 13_800;
const PREVIEW_SHOWCASE_START_MS: u64 = 1_650;
const PREVIEW_TRACK_KEY: u64 = 0x5052_4556_4945_5732;

fn cue_line(start_ms: u64, words: &[(u64, &str)]) -> LyricsLine {
    let text = words.iter().map(|(_, s)| *s).collect::<String>();
    let cues = words
        .iter()
        .map(|&(ms, s)| WordCue {
            start_ms: ms,
            text: s.to_owned(),
        })
        .collect();
    LyricsLine {
        start_ms: Some(start_ms),
        text,
        words: cues,
    }
}

/// Build the looping 4-line sample lyrics engine demonstrating word sweep,
/// kinetic pop, whole-line spotlight crossfade, backing-vocal sizing, and
/// a real 4.8 s interlude dot pause.
pub fn sample_preview_lyrics_engine() -> Arc<LyricsEngine> {
    Arc::new(LyricsEngine::new(LyricsTrack {
        language: Some("en".to_owned()),
        description: None,
        synced: true,
        lines: vec![
            cue_line(
                0,
                &[
                    (0, "Hold "),
                    (360, "onto "),
                    (740, "the "),
                    (1_040, "quiet "),
                    (1_480, "glow"),
                ],
            ),
            cue_line(
                2_200,
                &[
                    (2_200, "Light "),
                    (2_580, "moves "),
                    (2_980, "across "),
                    (3_420, "the "),
                    (3_760, "glass"),
                ],
            ),
            cue_line(
                4_400,
                &[
                    (4_400, "(breathing "),
                    (4_860, "in "),
                    (5_140, "the "),
                    (5_400, "space)"),
                ],
            ),
            cue_line(
                11_200,
                &[
                    (11_200, "Every "),
                    (11_680, "word "),
                    (12_160, "finds "),
                    (12_620, "its "),
                    (12_980, "pulse"),
                ],
            ),
        ],
    }))
}

/// Self-contained animated lyrics preview leaf used inside Settings.
pub struct LyricsPreviewView {
    engine: Arc<LyricsEngine>,
    clock: Arc<PlaybackClock>,
    theme: ThemeMode,
    accent: Option<Hsla>,
    preset: LyricsMotionPreset,
    reduce_motion: bool,
    started_at: Arc<Mutex<Instant>>,
}

impl LyricsPreviewView {
    /// Create a preview view initialized at `preset`.
    pub fn new(theme: ThemeMode, preset: LyricsMotionPreset, reduce_motion: bool) -> Self {
        let clock = Arc::new(PlaybackClock::new());
        clock.set_track(PREVIEW_LOOP_MS, 48_000);
        clock.set_state(PlaybackState::Playing);
        Self {
            engine: sample_preview_lyrics_engine(),
            clock,
            theme,
            accent: None,
            preset,
            reduce_motion,
            started_at: Arc::new(Mutex::new(Instant::now())),
        }
    }

    /// Update theme and optional Aura accent tint.
    pub fn set_appearance(
        &mut self,
        theme: ThemeMode,
        accent: Option<Hsla>,
        cx: &mut Context<Self>,
    ) {
        if self.theme == theme && self.accent == accent {
            return;
        }
        self.theme = theme;
        self.accent = accent;
        cx.notify();
    }

    /// Update reduced-motion setting.
    pub fn set_reduce_motion(&mut self, reduce: bool, cx: &mut Context<Self>) {
        if self.reduce_motion == reduce {
            return;
        }
        self.reduce_motion = reduce;
        self.clock.set_state(if reduce {
            PlaybackState::Paused
        } else {
            PlaybackState::Playing
        });
        cx.notify();
    }

    /// Switch the previewed preset and jump just ahead of the line 0 -> line 1
    /// transition so its motion signature plays unmistakably right away.
    pub fn set_preset(&mut self, preset: LyricsMotionPreset, cx: &mut Context<Self>) {
        if self.preset == preset {
            return;
        }
        self.preset = preset;
        if let Ok(mut guard) = self.started_at.lock() {
            let offset = Duration::from_millis(PREVIEW_SHOWCASE_START_MS);
            *guard = Instant::now()
                .checked_sub(offset)
                .unwrap_or_else(Instant::now);
        }
        self.clock.seek_ms(PREVIEW_SHOWCASE_START_MS);
        cx.notify();
    }
}

impl Render for LyricsPreviewView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let clock = Arc::clone(&self.clock);
        let started_at = Arc::clone(&self.started_at);
        let reduce = self.reduce_motion;
        let bg = match self.theme {
            ThemeMode::Light => hsla(0.0, 0.0, 0.0, 0.035),
            ThemeMode::Mono => hsla(0.0, 0.0, 1.0, 0.035),
            ThemeMode::Song => self.accent.map_or_else(
                || hsla(0.0, 0.0, 1.0, 0.04),
                |a| hsla(a.h, a.s * 0.25, 0.14, 0.55),
            ),
        };
        let border = match self.theme {
            ThemeMode::Light => hsla(0.0, 0.0, 0.0, 0.07),
            ThemeMode::Mono | ThemeMode::Song => hsla(0.0, 0.0, 1.0, 0.07),
        };

        let driver = canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                if reduce {
                    return;
                }
                let elapsed = started_at
                    .lock()
                    .ok()
                    .map_or(0, |t0| u64::try_from(t0.elapsed().as_millis()).unwrap_or(0));
                let pos_ms = elapsed % PREVIEW_LOOP_MS;
                let prev_ms = clock.position_ms();
                if pos_ms < prev_ms || pos_ms.abs_diff(prev_ms) > 120 {
                    clock.seek_ms(pos_ms);
                } else {
                    let delta = pos_ms.saturating_sub(prev_ms);
                    clock.advance_samples(delta.saturating_mul(48));
                }
                window.request_animation_frame();
            },
        )
        .absolute()
        .size_0();

        div()
            .relative()
            .w_full()
            .h(px(136.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(border)
            .bg(bg)
            .px(px(16.0))
            .py(px(6.0))
            .overflow_hidden()
            .child(driver)
            .child(
                SpringLyricsElement::new(
                    "settings-lyrics-preview",
                    PREVIEW_TRACK_KEY,
                    Arc::clone(&self.engine),
                    Arc::clone(&self.clock),
                    self.theme,
                )
                .typography(16.5, 29.0)
                .accent(self.accent)
                .motion_preset(self.preset)
                .reduce_motion(self.reduce_motion),
            )
    }
}
