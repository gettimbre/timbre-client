//! A broken next track must not hold up the end of the one before it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "integration test assertions"
)]

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use opus_pure::{Application, OggOpusWriter, OpusEncoder, OpusHead};
use support::{encode_wav_pcm16, frames_to_ms, hold_tail, render_until_event, sine_wave};
use timbre_client_kernel::{NoopLogger, PlaybackClock, PlaybackState, ReplayGain};
use timbre_edge_audio_dsp::{
    AudioEngine, AudioEvent, AudioSink, AudioSource, LoadTrack, PreloadTrack,
};

const RATE: u32 = 48_000;

/// An Ogg Opus stream with good headers and no decodable packet, so it opens
/// and then fails before giving any sound.
fn opus_broken_after_headers() -> Vec<u8> {
    let encoder = OpusEncoder::new(48_000, 2, Application::Audio).unwrap();
    let head = OpusHead::for_encoder(&encoder, 48_000);
    let mut writer = OggOpusWriter::new(Vec::new(), head).unwrap();
    for _ in 0..100 {
        // Code 3 packet that claims zero frames.
        writer
            .write_packet_with_duration(&[0x03, 0x00], 960)
            .unwrap();
    }
    writer.finish().unwrap()
}

/// Play a short track into `out_rate` with `next` preloaded behind it.
fn play_into(out_rate: u32, next: AudioSource) -> (AudioEngine, AudioSink, Arc<PlaybackClock>) {
    let frames = usize::try_from(RATE / 2).unwrap();
    let wav = encode_wav_pcm16(RATE, 2, &sine_wave(RATE, 2, 440.0, 0.5, 0, frames));
    let clock = Arc::new(PlaybackClock::new());
    let (engine, sink) =
        AudioEngine::new(out_rate, Arc::clone(&clock), Arc::new(NoopLogger)).unwrap();
    let (source, held) = hold_tail(&wav, "wav");
    engine
        .load(LoadTrack {
            track_key: 1,
            source,
            replay_gain: ReplayGain::default(),
            duration_ms: frames_to_ms(frames, RATE),
            start_offset_ms: 0,
        })
        .unwrap();
    engine
        .preload_next(PreloadTrack {
            track_key: 2,
            source: next,
            replay_gain: ReplayGain::default(),
            duration_ms: 500,
            queue_generation: 1,
        })
        .unwrap();
    engine.play();
    std::thread::sleep(Duration::from_millis(100));
    held.release();
    (engine, sink, clock)
}

const fn ended(event: &AudioEvent) -> bool {
    matches!(event, AudioEvent::TrackEnded { track_key: 1, .. })
}

#[test]
fn a_preload_that_fails_to_open_does_not_delay_the_end_of_the_track() {
    let junk = AudioSource::from_bytes(vec![0x55; 4_096], Some("wav".to_owned()));
    let started = Instant::now();
    let (mut engine, mut sink, _) = play_into(RATE, junk);
    let mut events = Vec::new();
    let limit = Duration::from_millis(1_800);
    render_until_event(&mut engine, &mut sink, &mut events, limit, |e| {
        matches!(e, AudioEvent::TrackStarted { track_key: 1, .. })
    });
    // Drained faster than real time, so only a wait can make this slow.
    let mut block = vec![0.0f32; 9_600];
    while !events.iter().any(ended) && started.elapsed() < limit {
        let _ = timbre_client_kernel::AudioDsp::render_pcm(&mut sink, &mut block);
        events.extend(engine.drain_events());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(events.iter().any(ended), "still waiting: {events:?}");
}

#[test]
fn a_stitched_track_that_fails_at_once_still_lets_the_previous_one_end() {
    // Resampled, so the end of track 1 is still inside the resampler when
    // track 2 takes over.
    let next = AudioSource::from_bytes(opus_broken_after_headers(), Some("ogg".to_owned()));
    let (mut engine, mut sink, clock) = play_into(44_100, next);
    let mut events = Vec::new();
    render_until_event(
        &mut engine,
        &mut sink,
        &mut events,
        Duration::from_secs(8),
        ended,
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::DecoderError { track_key: 2, .. })),
        "track 2 was not stitched: {events:?}"
    );
    assert!(
        events.iter().any(ended),
        "track 1 never ended, clock {:?}: {events:?}",
        clock.snapshot()
    );
    let mut block = [0.0f32; 256];
    for _ in 0..50 {
        let _ = timbre_client_kernel::AudioDsp::render_pcm(&mut sink, &mut block);
    }
    assert_eq!(clock.state(), PlaybackState::Stopped);
}
