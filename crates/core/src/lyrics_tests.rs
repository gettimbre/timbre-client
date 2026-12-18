//! Unit tests for `LyricsEngine`, `SpringScroll`, viewport fade, and sync offset calibration.

use super::*;
use timbre_client_kernel::{LyricsLine, LyricsTrack, WordCue};

#[test]
fn enhanced_lrc_tracks_leading_text_and_word_illumination() {
    let track = LyricsTrack {
        language: Some("en".to_owned()),
        description: None,
        synced: true,
        lines: vec![
            LyricsLine {
                start_ms: Some(1_000),
                text: "Hold onto the light".to_owned(),
                words: vec![
                    WordCue {
                        start_ms: 1_000,
                        text: "Hold".to_owned(),
                    },
                    WordCue {
                        start_ms: 1_500,
                        text: "onto".to_owned(),
                    },
                    WordCue {
                        start_ms: 2_000,
                        text: "the light".to_owned(),
                    },
                ],
            },
            LyricsLine {
                start_ms: Some(3_000),
                text: "Falling into blue".to_owned(),
                words: Vec::new(),
            },
        ],
    };
    let engine = LyricsEngine::new(track);
    assert_eq!(engine.active_line(500), None);
    assert_eq!(engine.active_line(1_000), Some(0));
    assert_eq!(engine.active_line(3_200), Some(1));

    let words = engine.word_progress(0, 1_750, 10_000);
    assert_eq!(words.len(), 3);
    assert_eq!(words[0].text, "Hold");
    assert!((words[0].progress - 1.0).abs() < 1e-5);
    assert!((words[1].progress - 0.5).abs() < 1e-5);
    assert!((words[2].progress - 0.0).abs() < 1e-5);

    let plain = engine.word_progress(1, 4_500, 6_000);
    assert_eq!(plain.len(), 3);
    assert!((plain[0].progress - 1.0).abs() < 1e-5);
    assert!((plain[1].progress - 0.5).abs() < 1e-5);
    assert!((plain[2].progress - 0.0).abs() < 1e-5);
}

#[test]
fn duplicate_timestamps_both_end_at_next_strictly_greater_timestamp() {
    let track = LyricsTrack {
        language: None,
        description: None,
        synced: true,
        lines: vec![
            LyricsLine {
                start_ms: Some(1_000),
                text: "Voice A".to_owned(),
                words: Vec::new(),
            },
            LyricsLine {
                start_ms: Some(1_000),
                text: "Voice B".to_owned(),
                words: Vec::new(),
            },
            LyricsLine {
                start_ms: Some(4_000),
                text: "Next line".to_owned(),
                words: Vec::new(),
            },
        ],
    };
    let engine = LyricsEngine::new(track);
    assert_eq!(engine.line_window(0, 60_000), Some((1_000, 4_000)));
    assert_eq!(engine.line_window(1, 60_000), Some((1_000, 4_000)));
    assert_eq!(engine.line_window(2, 60_000), Some((4_000, 60_000)));
}

#[test]
fn spring_converges_without_overshoot_or_nan_and_edges_attenuate() {
    let mut spring = SpringScroll::new(0.0);
    let mut max_seen = 0.0_f32;
    for _ in 0..180 {
        let p = spring.step(240.0, 1.0 / 60.0);
        assert!(p.is_finite());
        max_seen = max_seen.max(p);
    }
    assert!((spring.position() - 240.0).abs() < 0.5);
    assert!(
        max_seen <= 241.0,
        "critically damped spring overshot: {max_seen}"
    );

    let before_nan = spring.position();
    assert_eq!(spring.step(f32::NAN, 0.016), before_nan);

    assert_eq!(viewport_edge_alpha(0.0, 400.0, 80.0), 0.0);
    assert_eq!(viewport_edge_alpha(200.0, 400.0, 80.0), 1.0);
    assert_eq!(viewport_edge_alpha(400.0, 400.0, 80.0), 0.0);
    assert!((viewport_edge_alpha(40.0, 400.0, 80.0) - 0.5).abs() < 1e-5);
}

#[test]
fn offset_clamping_stepping_formatting_and_inverse_seek() {
    assert_eq!(clamp_lyrics_offset_ms(0), 0);
    assert_eq!(clamp_lyrics_offset_ms(20_000), LYRICS_OFFSET_MAX_MS);
    assert_eq!(clamp_lyrics_offset_ms(-20_000), LYRICS_OFFSET_MIN_MS);

    assert_eq!(step_lyrics_offset_ms(0, 1), 250);
    assert_eq!(step_lyrics_offset_ms(0, -1), -250);
    assert_eq!(step_lyrics_offset_ms(14_750, 2), LYRICS_OFFSET_MAX_MS);
    assert_eq!(step_lyrics_offset_ms(-14_750, -2), LYRICS_OFFSET_MIN_MS);

    assert_eq!(format_lyrics_offset(0), "0.0s");
    assert_eq!(format_lyrics_offset(250), "+0.25s");
    assert_eq!(format_lyrics_offset(-250), "-0.25s");
    assert_eq!(format_lyrics_offset(500), "+0.5s");
    assert_eq!(format_lyrics_offset(-1_000), "-1.0s");
    assert_eq!(format_lyrics_offset(1_750), "+1.75s");
    assert_eq!(format_lyrics_offset(15_000), "+15.0s");
    assert_eq!(format_lyrics_offset(-15_000), "-15.0s");

    // Round-trip between click-to-seek and effective lyric position.
    assert_eq!(seek_position_for_lyric(10_500, 500), 10_000);
    assert_eq!(effective_lyrics_position_ms(10_000, 500), Some(10_500));
    assert_eq!(seek_position_for_lyric(9_500, -500), 10_000);
    assert_eq!(effective_lyrics_position_ms(10_000, -500), Some(9_500));
    assert_eq!(seek_position_for_lyric(200, 1_000), 0);
}

#[test]
fn lyrics_engine_applies_positive_and_negative_offsets_including_zero_guard() {
    let track = LyricsTrack {
        language: Some("en".to_owned()),
        description: None,
        synced: true,
        lines: vec![
            LyricsLine {
                start_ms: Some(0),
                text: "Opening breath".to_owned(),
                words: Vec::new(),
            },
            LyricsLine {
                start_ms: Some(2_000),
                text: "First chorus line".to_owned(),
                words: vec![
                    WordCue {
                        start_ms: 2_000,
                        text: "First ".to_owned(),
                    },
                    WordCue {
                        start_ms: 2_500,
                        text: "chorus ".to_owned(),
                    },
                    WordCue {
                        start_ms: 3_000,
                        text: "line".to_owned(),
                    },
                ],
            },
            LyricsLine {
                start_ms: Some(5_000),
                text: "Closing line".to_owned(),
                words: Vec::new(),
            },
        ],
    };
    let engine = LyricsEngine::new(track);

    // Negative offset holds back even a line stamped at 0ms until audio reaches +offset.
    assert_eq!(engine.active_line_with_offset(0, -500), None);
    assert_eq!(engine.active_line_with_offset(499, -500), None);
    assert_eq!(engine.active_line_with_offset(500, -500), Some(0));
    assert_eq!(engine.line_progress_with_offset(0, 200, -500, 10_000), 0.0);

    // Positive +500ms advances lyrics by 0.5s relative to audio.
    assert_eq!(engine.active_line_with_offset(1_500, 500), Some(1));
    assert_eq!(engine.active_line_with_offset(4_500, 500), Some(2));
    let words = engine.word_progress_with_offset(1, 2_250, 500, 10_000);
    // Effective time is 2_750ms -> "First " = 1.0, "chorus " = 0.5, "line" = 0.0.
    assert!((words[0].progress - 1.0).abs() < 1e-5);
    assert!((words[1].progress - 0.5).abs() < 1e-5);
    assert!((words[2].progress - 0.0).abs() < 1e-5);

    // Negative -500ms delays lyrics by 0.5s relative to audio.
    assert_eq!(engine.active_line_with_offset(2_400, -500), Some(0));
    assert_eq!(engine.active_line_with_offset(2_500, -500), Some(1));
    let subzero_words = engine.word_progress_with_offset(0, 100, -500, 10_000);
    assert!(subzero_words.iter().all(|w| w.progress == 0.0));
}
