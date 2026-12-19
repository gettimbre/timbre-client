//! Unit tests for `lyrics_motion` presets, cascading bead wave, lift and pop
//! envelopes, instrumental marker suppression, interlude dots, clarity easing,
//! and playhead smoothing.

use super::*;
use crate::lyrics::LyricsEngine;
use timbre_client_kernel::{LyricsLine, LyricsTrack, WordCue};

fn sample_engine() -> LyricsEngine {
    LyricsEngine::new(LyricsTrack {
        language: Some("en".to_owned()),
        description: None,
        synced: true,
        lines: vec![
            LyricsLine {
                start_ms: Some(6_000),
                text: "First line after intro".to_owned(),
                words: vec![
                    WordCue {
                        start_ms: 6_000,
                        text: "First ".to_owned(),
                    },
                    WordCue {
                        start_ms: 6_500,
                        text: "line".to_owned(),
                    },
                ],
            },
            LyricsLine {
                start_ms: Some(14_000),
                text: "After instrumental break".to_owned(),
                words: Vec::new(),
            },
            LyricsLine {
                start_ms: Some(16_000),
                text: "(ooh yeah)".to_owned(),
                words: Vec::new(),
            },
        ],
    })
}

#[test]
fn preset_round_trips_legacy_aliases_and_feature_flags_match_spec() {
    assert_eq!(LyricsMotionPreset::default(), LyricsMotionPreset::Flow);
    assert_eq!(LyricsMotionPreset::ALL.len(), 4);
    for preset in LyricsMotionPreset::ALL {
        assert_eq!(LyricsMotionPreset::parse(preset.as_str()), Some(preset));
        assert_ne!(preset.label(), "");
        assert_ne!(preset.description(), "");
    }
    assert_eq!(
        LyricsMotionPreset::parse("apple_wave"),
        Some(LyricsMotionPreset::Flow)
    );
    assert_eq!(
        LyricsMotionPreset::parse("wave"),
        Some(LyricsMotionPreset::Flow)
    );
    assert_eq!(
        LyricsMotionPreset::parse("gentle"),
        Some(LyricsMotionPreset::Spotlight)
    );
    assert_eq!(LyricsMotionPreset::parse("unknown"), None);

    assert!(LyricsMotionPreset::Flow.uses_cascade());
    assert!(LyricsMotionPreset::Flow.uses_word_progress());
    assert!(LyricsMotionPreset::Flow.uses_sweep());
    assert!(LyricsMotionPreset::Flow.uses_lift());
    assert!(LyricsMotionPreset::Flow.uses_glyph_glow());
    assert!(!LyricsMotionPreset::Flow.uses_vivid_accent());
    assert!(LyricsMotionPreset::Flow.uses_interlude_dots());
    assert!(LyricsMotionPreset::Flow.uses_optical_softness());

    assert!(!LyricsMotionPreset::Spotlight.uses_cascade());
    assert!(!LyricsMotionPreset::Spotlight.uses_word_progress());
    assert!(!LyricsMotionPreset::Spotlight.uses_sweep());
    assert!(!LyricsMotionPreset::Spotlight.uses_lift());
    assert!(!LyricsMotionPreset::Spotlight.uses_glyph_glow());
    assert!(!LyricsMotionPreset::Spotlight.uses_interlude_dots());
    assert!(LyricsMotionPreset::Spotlight.uses_optical_softness());

    assert!(!LyricsMotionPreset::Kinetic.uses_cascade());
    assert!(LyricsMotionPreset::Kinetic.uses_word_progress());
    assert!(LyricsMotionPreset::Kinetic.uses_sweep());
    assert!(LyricsMotionPreset::Kinetic.uses_lift());
    assert!(LyricsMotionPreset::Kinetic.uses_glyph_glow());
    assert!(LyricsMotionPreset::Kinetic.uses_vivid_accent());
    assert!(LyricsMotionPreset::Kinetic.uses_interlude_dots());
    assert!(!LyricsMotionPreset::Kinetic.uses_optical_softness());

    assert!(!LyricsMotionPreset::Minimal.uses_cascade());
    assert!(!LyricsMotionPreset::Minimal.uses_word_progress());
    assert!(!LyricsMotionPreset::Minimal.uses_sweep());
    assert!(!LyricsMotionPreset::Minimal.uses_lift());
    assert!(!LyricsMotionPreset::Minimal.uses_glyph_glow());
    assert!(!LyricsMotionPreset::Minimal.uses_interlude_dots());
    assert!(!LyricsMotionPreset::Minimal.uses_optical_softness());

    let (k, c) = LyricsMotionPreset::Kinetic.spring_params();
    let zeta = c / (2.0 * k.sqrt());
    assert!(
        (zeta - 0.78).abs() < 0.02,
        "expected Kinetic damping ratio near 0.78, got {zeta}"
    );
    assert!(
        LyricsMotionPreset::Minimal.focus_settle_rate()
            > LyricsMotionPreset::Flow.focus_settle_rate()
    );
    assert!(
        LyricsMotionPreset::Flow.focus_settle_rate()
            > LyricsMotionPreset::Spotlight.focus_settle_rate()
    );
}

#[test]
fn cascade_wave_orders_lead_by_direction_never_collides_and_kinetic_bounces() {
    let mut wave = CascadeWave::new();
    wave.step(10, 0.0, 0, 8, 52.0, LyricsMotionPreset::Flow, true, 0.0);

    for _ in 0..8 {
        wave.step(
            10,
            52.0,
            1,
            7,
            52.0,
            LyricsMotionPreset::Flow,
            false,
            1.0 / 120.0,
        );
    }
    assert!(wave.offset_for(1) > wave.offset_for(2));
    for idx in 1..6 {
        assert!(
            wave.offset_for(idx) >= wave.offset_for(idx + 1),
            "forward cascade must only stretch gaps, never compress"
        );
    }

    let mut max_pos = 0.0_f32;
    for _ in 0..150 {
        let (p, _) = wave.step(
            10,
            52.0,
            1,
            7,
            52.0,
            LyricsMotionPreset::Flow,
            false,
            1.0 / 120.0,
        );
        max_pos = max_pos.max(p);
    }
    assert!((wave.position() - 52.0).abs() < 0.2);
    assert!(max_pos <= 52.5, "Flow spring overshot: {max_pos}");

    for _ in 0..8 {
        wave.step(
            10,
            0.0,
            1,
            7,
            52.0,
            LyricsMotionPreset::Flow,
            false,
            1.0 / 120.0,
        );
    }
    assert!(wave.offset_for(6) < wave.offset_for(5));
    for idx in 1..6 {
        assert!(
            wave.offset_for(idx) >= wave.offset_for(idx + 1),
            "backward cascade must keep lines strictly ordered"
        );
    }

    wave.snap_all(0.0);
    wave.step(
        10,
        300.0,
        1,
        7,
        52.0,
        LyricsMotionPreset::Flow,
        false,
        1.0 / 60.0,
    );
    assert!((wave.offset_for(1) - wave.offset_for(6)).abs() < 1e-4);

    // Kinetic underdamped spring subtly overshoots target then settles cleanly.
    let mut kinetic = CascadeWave::new();
    kinetic.step(10, 0.0, 0, 8, 52.0, LyricsMotionPreset::Kinetic, true, 0.0);
    let mut k_max = 0.0_f32;
    for _ in 0..180 {
        let (p, _) = kinetic.step(
            10,
            52.0,
            1,
            7,
            52.0,
            LyricsMotionPreset::Kinetic,
            false,
            1.0 / 120.0,
        );
        k_max = k_max.max(p);
    }
    assert!(
        k_max > 52.5 && k_max < 56.0,
        "expected subtle lively bounce overshoot, got {k_max}"
    );
    assert!((kinetic.position() - 52.0).abs() < 0.2);
}

#[test]
fn lift_and_kinetic_pop_envelopes_differ_in_character() {
    assert_eq!(word_lift_envelope(0.0), 0.0);
    assert_eq!(word_pop_envelope(0.0), 0.0);
    let lift_peak = word_lift_envelope(0.45);
    let lift_end = word_lift_envelope(1.0);
    assert!(
        lift_peak > 0.85,
        "expected lively attack peak, got {lift_peak}"
    );
    assert!(
        lift_end > 0.25 && lift_end < lift_peak,
        "expected soft settle, got {lift_end}"
    );
    let pop_early = word_pop_envelope(0.15);
    let pop_mid = word_pop_envelope(0.55);
    assert!(
        pop_early > 0.80,
        "expected snappy early pop peak, got {pop_early}"
    );
    assert!(
        pop_mid < pop_early * 0.55,
        "expected crisp pop decay, got {pop_mid}"
    );
    assert!(
        LyricsMotionPreset::Kinetic.word_lift_px(28.0, 0.15).abs()
            > LyricsMotionPreset::Flow.word_lift_px(28.0, 0.15).abs()
    );
    assert_eq!(LyricsMotionPreset::Spotlight.word_lift_px(28.0, 0.45), 0.0);
    assert_eq!(LyricsMotionPreset::Minimal.word_lift_px(28.0, 0.45), 0.0);
    assert!((eased_sweep_progress(0.0)).abs() < 1e-5);
    assert!((eased_sweep_progress(1.0) - 1.0).abs() < 1e-5);
}

#[test]
fn instrumental_marker_detection_suppresses_duplicate_dots() {
    for marker in [
        "♪",
        "♫",
        "♪ ♪ ♪",
        "🎵",
        "🎶",
        "...",
        "…",
        "•••",
        "• • •",
        "[Instrumental]",
        "(Instrumental)",
        "  [instrumental break]  ",
        "(Interlude)",
        "[Music]",
        "(Guitar Solo)",
        "[♪]",
        "---",
    ] {
        assert!(
            is_instrumental_marker(marker),
            "expected instrumental marker for {marker:?}"
        );
    }
    for lyric in [
        "",
        "   ",
        "(ooh, yeah)",
        "and so low",
        "I'm instrumental to your heart",
        "Music saves me",
        "Solo",
    ] {
        assert!(
            !is_instrumental_marker(lyric),
            "unexpected instrumental marker for {lyric:?}"
        );
    }

    let track = LyricsEngine::new(LyricsTrack {
        language: Some("en".to_owned()),
        description: None,
        synced: true,
        lines: vec![
            LyricsLine {
                start_ms: Some(1_000),
                text: "and so low".to_owned(),
                words: Vec::new(),
            },
            LyricsLine {
                start_ms: Some(10_000),
                text: "♪".to_owned(),
                words: Vec::new(),
            },
            LyricsLine {
                start_ms: Some(20_000),
                text: "next verse returns".to_owned(),
                words: Vec::new(),
            },
            LyricsLine {
                start_ms: Some(30_000),
                text: "real gap after lyrics".to_owned(),
                words: Vec::new(),
            },
        ],
    });
    let gaps = detect_interludes(&track);
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].before_line, 3);
}

#[test]
fn detects_intro_and_mid_track_interludes_and_fades_before_entry() {
    let engine = sample_engine();
    let gaps = detect_interludes(&engine);
    assert_eq!(gaps.len(), 2);
    assert_eq!(gaps[0].before_line, 0);
    assert_eq!(gaps[0].start_ms, 0);
    assert_eq!(gaps[0].end_ms, 6_000);
    assert_eq!(gaps[1].before_line, 1);
    assert_eq!(gaps[1].start_ms, 7_500);
    assert_eq!(gaps[1].end_ms, 14_000);

    let early = interlude_dot_states(&gaps[0], 500, true, false).expect("early dots");
    assert!(early[0].alpha > early[2].alpha);

    let full = interlude_dot_states(&gaps[0], 5_000, true, false).expect("full dots");
    let late = interlude_dot_states(&gaps[0], 5_900, true, false).expect("exit fade dots");
    assert!(late[0].alpha < full[0].alpha * 0.4);
    assert!(interlude_dot_states(&gaps[0], 6_000, true, false).is_none());

    let paused = interlude_dot_states(&gaps[0], 2_000, false, false).expect("paused");
    let reduced = interlude_dot_states(&gaps[0], 2_000, true, true).expect("reduced");
    assert_eq!(paused[0].y_offset_px, 0.0);
    assert_eq!(reduced[0].y_offset_px, 0.0);
}

#[test]
fn backing_vocal_detection_is_conservative() {
    assert!(is_background_vocal_line("(ooh, yeah)"));
    assert!(is_background_vocal_line("  (echoing softly)  "));
    assert!(!is_background_vocal_line("()"));
    assert!(!is_background_vocal_line("Lead (with echo)"));
    assert!(!is_background_vocal_line("(first) (second)"));
    assert!(!is_background_vocal_line("[Chorus]"));
}

#[test]
fn clarity_reveals_faster_than_it_settles_and_playhead_smooths_capped() {
    let (revealed, moving) = step_clarity(0.0, true, 0.05, false);
    assert!(moving && revealed > 0.5);
    let (snapped, moving_snap) = step_clarity(0.2, false, 0.016, true);
    assert_eq!(snapped, 0.0);
    assert!(!moving_snap);

    let mut ph = SmoothPlayhead::default();
    assert_eq!(ph.sample(1_000, 1, true, 0.016, 10_000), 1_000);
    assert_eq!(ph.sample(1_000, 1, true, 0.016, 10_000), 1_016);
    for _ in 0..10 {
        ph.sample(1_000, 1, true, 0.016, 10_000);
    }
    assert_eq!(ph.sample(1_000, 1, true, 0.016, 10_000), 1_060);
    assert_eq!(ph.sample(1_042, 1, true, 0.016, 10_000), 1_042);
}
