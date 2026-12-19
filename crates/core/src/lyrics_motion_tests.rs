//! Unit tests for `lyrics_motion` presets, cascading bead wave, lift arc,
//! interlude dots, backing-vocal detection, clarity easing, and playhead smoothing.

use super::*;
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
fn preset_round_trips_and_feature_flags_match_spec() {
    assert_eq!(LyricsMotionPreset::default(), LyricsMotionPreset::AppleWave);
    for preset in LyricsMotionPreset::ALL {
        assert_eq!(LyricsMotionPreset::parse(preset.as_str()), Some(preset));
        assert_ne!(preset.label(), "");
        assert_ne!(preset.description(), "");
    }
    assert_eq!(LyricsMotionPreset::parse("unknown"), None);

    assert!(LyricsMotionPreset::AppleWave.uses_cascade());
    assert!(LyricsMotionPreset::AppleWave.uses_bloom());
    assert!(LyricsMotionPreset::AppleWave.uses_sweep());
    assert!(LyricsMotionPreset::AppleWave.uses_interlude_dots());
    assert!(LyricsMotionPreset::AppleWave.uses_optical_softness());

    assert!(!LyricsMotionPreset::Gentle.uses_cascade());
    assert!(LyricsMotionPreset::Gentle.uses_bloom());
    assert!(!LyricsMotionPreset::Gentle.uses_sweep());
    assert!(LyricsMotionPreset::Gentle.uses_lift());
    assert!(!LyricsMotionPreset::Gentle.uses_interlude_dots());

    assert!(!LyricsMotionPreset::Minimal.uses_cascade());
    assert!(!LyricsMotionPreset::Minimal.uses_bloom());
    assert!(!LyricsMotionPreset::Minimal.uses_sweep());
    assert!(!LyricsMotionPreset::Minimal.uses_lift());
    assert!(!LyricsMotionPreset::Minimal.uses_interlude_dots());
}

#[test]
fn cascade_wave_orders_lead_by_direction_never_collides_and_skips_long_jumps() {
    let mut wave = CascadeWave::new();
    wave.step(
        10,
        0.0,
        0,
        8,
        52.0,
        LyricsMotionPreset::AppleWave,
        true,
        0.0,
    );

    // Forward single-line step (52px): topmost visible line leads.
    for _ in 0..8 {
        wave.step(
            10,
            52.0,
            1,
            7,
            52.0,
            LyricsMotionPreset::AppleWave,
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

    // Converges cleanly without overshoot.
    let mut max_pos = 0.0_f32;
    for _ in 0..150 {
        let (p, _) = wave.step(
            10,
            52.0,
            1,
            7,
            52.0,
            LyricsMotionPreset::AppleWave,
            false,
            1.0 / 120.0,
        );
        max_pos = max_pos.max(p);
    }
    assert!((wave.position() - 52.0).abs() < 0.2);
    assert!(max_pos <= 52.5, "spring overshot: {max_pos}");

    // Backward step: bottommost visible line leads.
    for _ in 0..8 {
        wave.step(
            10,
            0.0,
            1,
            7,
            52.0,
            LyricsMotionPreset::AppleWave,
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

    // Long seek jump (> 2.2 * 52 = 114.4 px) moves all visible lines together.
    wave.snap_all(0.0);
    wave.step(
        10,
        300.0,
        1,
        7,
        52.0,
        LyricsMotionPreset::AppleWave,
        false,
        1.0 / 60.0,
    );
    assert!((wave.offset_for(1) - wave.offset_for(6)).abs() < 1e-4);
}

#[test]
fn lift_envelope_rises_at_attack_and_settles_softly() {
    assert_eq!(word_lift_envelope(0.0), 0.0);
    let peak = word_lift_envelope(0.45);
    let end = word_lift_envelope(1.0);
    assert!(peak > 0.85, "expected lively attack peak, got {peak}");
    assert!(end > 0.25 && end < peak, "expected soft settle, got {end}");
    assert!((eased_sweep_progress(0.0)).abs() < 1e-5);
    assert!((eased_sweep_progress(1.0) - 1.0).abs() < 1e-5);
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
