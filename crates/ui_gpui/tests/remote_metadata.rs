//! Behavioral tests for remote track metadata in Expand (preview length,
//! stream quality, exact date, label, key, loudness) and for remote lyrics
//! selection, line tracking and fade-in.

use std::time::{Duration, Instant};
use timbre_client_core::LyricsEngine;
use timbre_client_kernel::{
    AudioFormat, EntityMetadata, Loudness, LyricsLine, LyricsTrack, PreviewInfo,
};
use timbre_ui_gpui::app::state::format_meta::{
    format_preview_note, format_stream_quality, plays_preview, remote_track_detail_lines,
};
use timbre_ui_gpui::lyrics_element::lyrics_intro_alpha;
use timbre_ui_gpui::views::pick_lyrics_track;

fn line(start_ms: Option<u64>, text: &str) -> LyricsLine {
    LyricsLine {
        start_ms,
        text: text.to_owned(),
        words: Vec::new(),
    }
}

#[test]
fn preview_and_rich_metadata_read_as_detail_lines() {
    let meta = EntityMetadata {
        release_date: Some("2019-11-29".to_owned()),
        label: Some("Warp".to_owned()),
        musical_key: Some("F# minor".to_owned()),
        bpm: Some(122),
        loudness: Some(Loudness {
            replay_gain_db: Some(-6.5),
            peak: None,
            lufs: Some(-11.2),
        }),
        preview: Some(PreviewInfo {
            is_preview: true,
            full_duration_ms: Some(214_000),
        }),
        formats: vec![AudioFormat {
            codec: "flac".to_owned(),
            bitrate_kbps: None,
            sample_rate_hz: Some(96_000),
            bit_depth: Some(24),
            lossless: Some(true),
        }],
        ..EntityMetadata::default()
    };
    assert_eq!(
        format_preview_note(&meta, 30_000).as_deref(),
        Some("30s preview of 3:34")
    );
    assert_eq!(
        remote_track_detail_lines(&meta, 30_000),
        vec![
            "30s preview of 3:34  \u{00b7}  Lossless  \u{00b7}  FLAC 24/96".to_owned(),
            "29 November 2019  \u{00b7}  Warp  \u{00b7}  F# minor  \u{00b7}  122 BPM  \u{00b7}  -11.2 LUFS"
                .to_owned(),
        ]
    );

    let lossy = EntityMetadata {
        formats: vec![AudioFormat {
            codec: "aac".to_owned(),
            bitrate_kbps: Some(256),
            sample_rate_hz: Some(44_100),
            bit_depth: None,
            lossless: Some(false),
        }],
        ..EntityMetadata::default()
    };
    assert_eq!(
        format_stream_quality(&lossy).as_deref(),
        Some("AAC 256 kbps")
    );
    assert_eq!(format_preview_note(&lossy, 30_000), None);
    assert!(!plays_preview(&lossy, 30_000, false));
}

#[test]
fn the_preview_label_goes_away_once_the_full_track_plays() {
    let with_full = |full_duration_ms| EntityMetadata {
        preview: Some(PreviewInfo {
            is_preview: true,
            full_duration_ms,
        }),
        ..EntityMetadata::default()
    };
    assert!(plays_preview(&with_full(Some(214_000)), 30_000, false));
    assert!(plays_preview(&with_full(None), 30_000, false));
    // Resolved to another source.
    assert!(!plays_preview(&with_full(Some(214_000)), 30_000, true));
    // Full length, whatever the catalog flag says.
    assert!(!plays_preview(&with_full(Some(188_000)), 188_000, false));
    assert!(!plays_preview(&with_full(None), 188_000, false));
}

#[test]
fn remote_lyrics_prefer_synced_follow_playback_and_fade_in() {
    let plain = LyricsTrack {
        language: None,
        description: None,
        synced: false,
        lines: vec![line(None, "Headlights on"), line(None, "Outro")],
    };
    let synced = LyricsTrack {
        language: Some("en".to_owned()),
        description: None,
        synced: true,
        lines: vec![
            line(Some(1_200), "Headlights on"),
            line(Some(5_400), "Coming home"),
        ],
    };
    let empty_synced = LyricsTrack {
        language: None,
        description: None,
        synced: true,
        lines: Vec::new(),
    };

    let chosen = pick_lyrics_track(&[empty_synced.clone(), plain.clone(), synced.clone()])
        .expect("synced lyrics are picked");
    assert_eq!(chosen, synced);
    assert_eq!(
        pick_lyrics_track(&[empty_synced.clone(), plain.clone()]),
        Some(plain),
        "plain lyrics show when no synced track has lines"
    );
    assert_eq!(pick_lyrics_track(&[empty_synced]), None);

    let engine = LyricsEngine::new(chosen);
    assert_eq!(engine.active_line(800), None);
    assert_eq!(engine.active_line(1_300), Some(0));
    assert_eq!(engine.active_line(6_000), Some(1));

    let t0 = Instant::now();
    let (start_alpha, running) = lyrics_intro_alpha(Some(t0), false, t0);
    assert!(running);
    assert!(
        start_alpha < 0.05,
        "lyrics start transparent: {start_alpha}"
    );
    let (mid_alpha, _) = lyrics_intro_alpha(Some(t0), false, t0 + Duration::from_millis(90));
    assert!(mid_alpha > start_alpha && mid_alpha < 1.0);
    assert_eq!(
        lyrics_intro_alpha(Some(t0), false, t0 + Duration::from_secs(1)),
        (1.0, false)
    );
    assert_eq!(lyrics_intro_alpha(Some(t0), true, t0), (1.0, false));
}
