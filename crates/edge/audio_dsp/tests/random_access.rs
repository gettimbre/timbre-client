//! Headless regression tests for seekable `RandomAccessMedia` sources,
//! stale-track `splice_fallback` isolation, and server-offset `load_at_origin`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "integration test assertions"
)]

mod support;

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use support::{
    encode_ogg_opus, encode_wav_pcm16, frames_outlasting_ring, frames_to_ms, pull_audio_frames,
    sine_wave,
};
use timbre_client_kernel::{AudioDsp, NoopLogger, PlaybackClock, ReplayGain};
use timbre_edge_audio_dsp::{
    AbortToken, AudioEngine, AudioEvent, AudioSource, FallbackSplice, LoadTrack, RandomAccessMedia,
    ReplayGainMode,
};

const TIMEOUT: Duration = Duration::from_secs(5);

struct MemRangeMedia(Vec<u8>);

impl RandomAccessMedia for MemRangeMedia {
    fn byte_len(&self) -> Option<u64> {
        u64::try_from(self.0.len()).ok()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8], abort: &AbortToken) -> io::Result<usize> {
        abort.check()?;
        let start = usize::try_from(offset).unwrap_or(self.0.len());
        if start >= self.0.len() {
            return Ok(0);
        }
        let n = (self.0.len() - start).min(buf.len());
        buf[..n].copy_from_slice(&self.0[start..start + n]);
        Ok(n)
    }
}

#[test]
fn random_access_media_survives_seek_and_live_sample_rate_switch() {
    let rate = 48_000u32;
    // Outlasts the PCM ring so the seek and the rate switch reach a live decoder.
    let track_frames = frames_outlasting_ring(rate);
    let wav = encode_wav_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, track_frames));
    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();

    let media: Arc<dyn RandomAccessMedia> = Arc::new(MemRangeMedia(wav));
    engine
        .load(LoadTrack {
            track_key: 1,
            source: AudioSource::from_random_access(media, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: frames_to_ms(track_frames, rate),
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();
    let _ = pull_audio_frames(&mut sink, 4_800, 256, TIMEOUT);

    // Seeking must jump cleanly to ~1000ms without aborting the random-access source.
    let seek_gen = engine.seek(1_000).unwrap();
    let deadline = Instant::now() + TIMEOUT;
    let mut scratch = vec![0.0f32; 512];
    while Instant::now() < deadline {
        sink.render_pcm(&mut scratch);
        if clock.snapshot().generation_id >= seek_gen && clock.position_ms() >= 1_000 {
            break;
        }
    }
    assert!(
        clock.position_ms() >= 1_000,
        "expected seek to >=1000ms, got {}",
        clock.position_ms()
    );

    // Live output sample-rate switch re-seeks smoothly without DecoderError.
    engine.set_output_sample_rate(44_100);
    let _ = pull_audio_frames(&mut sink, 4_410, 256, TIMEOUT);
    let events = engine.drain_events();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AudioEvent::DecoderError { .. })),
        "unexpected decoder error after seek + rate switch: {events:?}"
    );
}

#[test]
fn stale_track_fallback_splice_does_not_interrupt_newer_track_and_origin_offset_applies() {
    let rate = 48_000u32;
    let opus = encode_ogg_opus(2, 160_000, &sine_wave(rate, 2, 330.0, 0.5, 0, 48_000), None);
    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();

    // Load transcoded track_key=20 starting at server origin 60_000 ms.
    engine
        .load_at_origin(
            LoadTrack {
                track_key: 20,
                source: AudioSource::from_bytes(opus.clone(), Some("ogg".to_owned())),
                replay_gain: ReplayGain::default(),
                duration_ms: 180_000,
                start_offset_ms: 0,
            },
            60_000,
        )
        .unwrap();
    engine.play();
    let _ = pull_audio_frames(&mut sink, 4_800, 256, TIMEOUT);
    assert!(
        clock.position_ms() >= 60_000,
        "origin_ms should offset clock to >=60_000ms, got {}",
        clock.position_ms()
    );

    // Dispatch a stale fallback for track_key=10 -> must be ignored completely!
    engine
        .splice_fallback(FallbackSplice {
            track_key: 10,
            source: AudioSource::from_bytes(opus, Some("ogg".to_owned())),
            actual_start_ms: 12_000,
            replay_gain: ReplayGain::default(),
            duration_ms: 180_000,
        })
        .unwrap();
    let _ = pull_audio_frames(&mut sink, 4_800, 256, TIMEOUT);
    let events = engine.drain_events();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AudioEvent::FallbackSpliced { track_key: 10, .. })),
        "stale fallback for track 10 must never splice over track 20: {events:?}"
    );
    assert!(
        clock.position_ms() >= 60_000,
        "track 20 playback position should continue past 60s, got {}",
        clock.position_ms()
    );
}
