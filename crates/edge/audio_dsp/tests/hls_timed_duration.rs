//! Concatenated HLS fMP4 segments played as a `Timed` stream: every segment
//! carries its own `sidx`, so the first one must not pass for the whole track.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures and assertions"
)]

use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_client_kernel::{AudioDsp, NoopLogger, PlaybackClock, ReplayGain};
use timbre_edge_audio_dsp::{
    AudioEngine, AudioEvent, AudioSource, LoadTrack, PreloadTrack, StreamSource,
};

/// `init.mp4` plus three AAC-LC segments of 45056, 44032 and 44032 samples at
/// 44.1 kHz, each `styp+sidx+moof+mdat`, as `ffmpeg -f hls` writes them.
const THREE_SEGMENTS: &[u8] = include_bytes!("fixtures/hls_three_segments.mp4");
const TOTAL_MS: u64 = 3_018;
const FIRST_SEGMENT_MS: u64 = 1_022;
const NEXT_WAV_FRAMES: u32 = 24_000;

fn silent_wav(frames: u32) -> Vec<u8> {
    let data_len = frames * 2;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&48_000_u32.to_le_bytes());
    wav.extend_from_slice(&96_000_u32.to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.resize(wav.len() + usize::try_from(data_len).unwrap(), 0);
    wav
}

struct Played {
    started_duration_ms: u64,
    last_position_ms: u64,
    events: Vec<AudioEvent>,
}

/// Play the fixture as track 1 until `done` matches an event.
fn play(duration_ms: u64, preload: bool, done: impl Fn(&AudioEvent) -> bool) -> Played {
    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(48_000, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine");
    let (writer, source) = StreamSource::bounded_channel(None, 256 * 1024);
    let feed = std::thread::spawn(move || {
        for chunk in THREE_SEGMENTS.chunks(512) {
            assert!(writer.push_chunk_blocking(chunk, || false));
        }
        // The tail stays open long enough for the preload to be queued.
        std::thread::sleep(Duration::from_millis(100));
        writer.finish();
    });
    engine
        .load(LoadTrack {
            track_key: 1,
            source: AudioSource::from_stream(source, Some("fmp4".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms,
            start_offset_ms: 0,
        })
        .expect("load");
    if preload {
        engine
            .preload_next(PreloadTrack {
                track_key: 2,
                source: AudioSource::from_bytes(
                    silent_wav(NEXT_WAV_FRAMES),
                    Some("wav".to_owned()),
                ),
                replay_gain: ReplayGain::default(),
                duration_ms: 500,
                queue_generation: 1,
            })
            .expect("preload");
    }
    engine.play();

    let mut played = Played {
        started_duration_ms: u64::MAX,
        last_position_ms: 0,
        events: Vec::new(),
    };
    let mut buf = vec![0.0_f32; 480 * 2];
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "no end: {:?}", played.events);
        if sink.active_track_key() == 1 {
            played.last_position_ms = played.last_position_ms.max(clock.position_ms());
        }
        let _ = sink.render_pcm(&mut buf);
        let fresh = engine.drain_events();
        for event in &fresh {
            if let AudioEvent::TrackStarted {
                track_key: 1,
                duration_ms,
                ..
            } = event
            {
                played.started_duration_ms = *duration_ms;
            }
        }
        let finished = fresh.iter().any(&done);
        played.events.extend(fresh);
        if finished {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    feed.join().expect("feeder");
    played
}

#[test]
fn unknown_duration_is_not_replaced_by_the_first_segment() {
    let played = play(0, false, |e| {
        matches!(e, AudioEvent::TrackEnded { track_key: 1, .. })
    });
    assert_eq!(played.started_duration_ms, 0);
    assert!(
        played.last_position_ms > FIRST_SEGMENT_MS * 2,
        "playhead stuck at {} ms",
        played.last_position_ms
    );
    assert!(
        played.last_position_ms.abs_diff(TOTAL_MS) <= 60,
        "all three segments must play, stopped at {} ms",
        played.last_position_ms
    );
}

#[test]
fn every_segment_plays_before_the_next_track_starts() {
    let played = play(TOTAL_MS, true, |e| {
        matches!(e, AudioEvent::TrackStarted { track_key: 2, .. })
    });
    assert_eq!(played.started_duration_ms, TOTAL_MS);
    assert!(
        played.last_position_ms.abs_diff(TOTAL_MS) <= 60,
        "next track started at {} ms",
        played.last_position_ms
    );
    let ended = played
        .events
        .iter()
        .position(|e| matches!(e, AudioEvent::TrackEnded { track_key: 1, .. }));
    let next = played
        .events
        .iter()
        .position(|e| matches!(e, AudioEvent::TrackStarted { track_key: 2, .. }));
    assert!(ended.is_some() && ended < next, "{:?}", played.events);
}
