//! Unit tests for `lyrics_paint` layout, hierarchy, and token helpers.

use super::*;
use timbre_client_kernel::{LyricsLine, WordCue};

#[test]
fn computes_scroll_target_line_attenuation_and_click_to_seek_hit_testing() {
    let target = target_scroll_offset(4, 48.0, 400.0);
    assert!((target - (192.0 - 144.0)).abs() < 1e-4);

    assert_eq!(line_distance_alpha(3, Some(3)), 1.0);
    assert!(line_distance_alpha(2, Some(3)) > line_distance_alpha(0, Some(3)));
    assert!(
        line_distance_alpha(4, Some(3)) > line_distance_alpha(2, Some(3)),
        "upcoming line should invite the eye slightly stronger than past line"
    );
    assert!(line_distance_alpha(0, None) > 0.75);

    assert!(
        line_distance_alpha_for_preset(4, Some(3), LyricsMotionPreset::Spotlight)
            < line_distance_alpha_for_preset(4, Some(3), LyricsMotionPreset::Flow),
        "Spotlight should attenuate inactive lines more deeply than Flow"
    );
    assert_eq!(
        line_distance_alpha_for_preset(3, Some(3), LyricsMotionPreset::Spotlight),
        1.0
    );

    let targets = vec![(1_000, 100.0, 148.0), (4_200, 148.0, 196.0)];
    assert_eq!(resolve_clicked_timestamp(&targets, 120.0), Some(1_000));
    assert_eq!(resolve_clicked_timestamp(&targets, 175.0), Some(4_200));
    assert_eq!(resolve_clicked_timestamp(&targets, 250.0), None);
}

#[test]
fn preserves_verbatim_enhanced_lrc_syllables_and_leading_spaces() {
    let syllables = LyricsLine {
        start_ms: Some(1_000),
        text: "Hold onto ".to_owned(),
        words: vec![
            WordCue {
                start_ms: 1_000,
                text: "Hold ".to_owned(),
            },
            WordCue {
                start_ms: 1_300,
                text: "on".to_owned(),
            },
            WordCue {
                start_ms: 1_600,
                text: "to ".to_owned(),
            },
        ],
    };
    let (toks, insert_spaces) = line_word_tokens(&syllables);
    assert_eq!(toks, vec!["Hold ", "on", "to "]);
    assert!(
        !insert_spaces,
        "verbatim syllable splits must not gain synthetic spaces"
    );

    let leading_space = LyricsLine {
        start_ms: Some(2_000),
        text: "Hold onto".to_owned(),
        words: vec![
            WordCue {
                start_ms: 2_000,
                text: "Hold".to_owned(),
            },
            WordCue {
                start_ms: 2_400,
                text: " onto".to_owned(),
            },
        ],
    };
    let (toks2, insert_spaces2) = line_word_tokens(&leading_space);
    assert_eq!(toks2, vec!["Hold", " onto"]);
    assert!(!insert_spaces2, "leading-space cues must not double-space");

    let trimmed_words = LyricsLine {
        start_ms: Some(3_000),
        text: "Eternal blue machine".to_owned(),
        words: vec![
            WordCue {
                start_ms: 3_000,
                text: "Eternal".to_owned(),
            },
            WordCue {
                start_ms: 3_600,
                text: "blue".to_owned(),
            },
            WordCue {
                start_ms: 4_200,
                text: "machine".to_owned(),
            },
        ],
    };
    let (toks3, insert_spaces3) = line_word_tokens(&trimmed_words);
    assert_eq!(toks3, vec!["Eternal", "blue", "machine"]);
    assert!(insert_spaces3, "pre-trimmed word tokens require space gaps");
}

#[test]
fn glyph_glow_and_kinetic_accent_respect_theme_polarity() {
    let mono = lyric_word_glow_color(ThemeMode::Mono, None, 1.0, 1.0);
    assert!(mono.is_some_and(|c| c.a > 0.0 && c.a < 0.08));

    let aura = lyric_word_glow_color(
        ThemeMode::Song,
        Some(gpui::hsla(0.08, 0.55, 0.64, 1.0)),
        1.0,
        1.0,
    );
    assert!(aura.is_some_and(|c| c.a > 0.0 && c.s > 0.0));
    assert!(lyric_word_glow_color(ThemeMode::Light, None, 1.0, 1.0).is_none());
    assert!(lyric_word_glow_color(ThemeMode::Mono, None, 0.0, 1.0).is_none());

    let plain = lyric_word_color_styled(ThemeMode::Song, None, false, 1.0, 1.0, 1.0);
    let kinetic = lyric_word_color_styled(
        ThemeMode::Song,
        Some(gpui::hsla(0.06, 0.65, 0.66, 1.0)),
        true,
        1.0,
        1.0,
        1.0,
    );
    assert_eq!(plain.s, 0.0);
    assert!(kinetic.s > 0.4);
}

#[test]
fn focus_levels_snap_on_init_and_ease_smoothly_between_lines() {
    let mut focus = Vec::new();
    assert!(!step_focus_levels(
        &mut focus,
        4,
        Some(1),
        14.0,
        0.016,
        false
    ));
    assert_eq!(focus, vec![0.0, 1.0, 0.0, 0.0]);

    assert!(step_focus_levels(
        &mut focus,
        4,
        Some(2),
        14.0,
        0.016,
        false
    ));
    assert!(focus[1] > 0.0 && focus[1] < 1.0);
    assert!(focus[2] > 0.0 && focus[2] < 1.0);

    for _ in 0..80 {
        step_focus_levels(&mut focus, 4, Some(2), 14.0, 0.016, false);
    }
    assert_eq!(focus, vec![0.0, 0.0, 1.0, 0.0]);

    assert!(!step_focus_levels(
        &mut focus,
        4,
        Some(0),
        14.0,
        0.016,
        true
    ));
    assert_eq!(focus, vec![1.0, 0.0, 0.0, 0.0]);
}

#[test]
fn dot_colors_and_optical_soften_scale_properly() {
    assert_eq!(optical_soften_spread(3, Some(3)), 0.0);
    assert_eq!(optical_soften_spread(2, Some(3)), 0.0);
    assert_eq!(optical_soften_spread(1, Some(3)), 0.45);
    assert_eq!(optical_soften_spread(0, Some(3)), 0.75);
    assert_eq!(optical_soften_spread(0, None), 0.0);

    assert!(crate::theme::lyric_dot_color(ThemeMode::Light, None, 1.0).l < 0.3);
    assert!(crate::theme::lyric_dot_color(ThemeMode::Mono, None, 1.0).l > 0.8);
}

#[test]
fn long_paint_gap_snaps_wave_focus_clarity_and_playhead() {
    use crate::lyrics_shape::ShapedLyricLine;
    use crate::lyrics_state::{PAINT_GAP_SNAP_THRESHOLD, should_snap_after_gap};
    use std::time::{Duration, Instant};

    let t0 = Instant::now();
    assert!(should_snap_after_gap(None, t0));
    assert!(!should_snap_after_gap(
        Some(t0),
        t0 + Duration::from_millis(16)
    ));
    assert!(!should_snap_after_gap(
        Some(t0),
        t0 + Duration::from_millis(250)
    ));
    assert!(!should_snap_after_gap(
        Some(t0),
        t0 + PAINT_GAP_SNAP_THRESHOLD
    ));
    assert!(should_snap_after_gap(
        Some(t0),
        t0 + PAINT_GAP_SNAP_THRESHOLD + Duration::from_millis(1)
    ));

    let mut state = LyricsPaintState::empty();
    for idx in 0u8..8 {
        state.lines.push(ShapedLyricLine {
            start_ms: Some(u64::from(idx) * 2_000),
            top_y: f32::from(idx) * 48.0,
            height_px: 48.0,
            row_height_px: 48.0,
            max_ascent: 20.0,
            max_descent: 6.0,
            is_background: false,
            interlude_before: None,
            words: Vec::new(),
        });
    }

    // First paint snaps cleanly to line 0.
    let (scroll0, _, moving0) = state.step_motion(
        0.0,
        (0, 8),
        48.0,
        Some(0),
        false,
        LyricsMotionPreset::Flow,
        false,
        t0,
    );
    assert_eq!(scroll0, 0.0);
    assert!(!moving0);
    assert_eq!(state.focus[0], 1.0);

    // Prime playhead extrapolation on a normal 16ms frame.
    let t1 = t0 + Duration::from_millis(16);
    assert_eq!(state.sample_playhead(1_000, 1, true, 120_000, t0), 1_000);
    let extrap = state.sample_playhead(1_000, 1, true, 120_000, t1);
    assert!(extrap > 1_000, "normal frame should extrapolate playhead");

    // Simulate a 12s off-workspace Wayland pause where frame callbacks stopped.
    let t_resume = t1 + Duration::from_secs(12);
    assert_eq!(
        state.sample_playhead(1_000, 1, true, 120_000, t_resume),
        1_000,
        "long paint gap must clear stale playhead extrapolation"
    );
    let (scroll_after, _, moving_after) = state.step_motion(
        288.0,
        (4, 8),
        48.0,
        Some(6),
        true,
        LyricsMotionPreset::Flow,
        false,
        t_resume,
    );
    assert_eq!(
        scroll_after, 288.0,
        "long paint gap must snap straight to live scroll target without crawling"
    );
    assert!(!moving_after, "snapped resume must report settled motion");
    assert_eq!(state.focus[0], 0.0);
    assert_eq!(state.focus[6], 1.0);
    assert_eq!(state.clarity, 1.0);
}
