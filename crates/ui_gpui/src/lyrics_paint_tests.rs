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
