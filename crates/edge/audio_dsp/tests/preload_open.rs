//! A gapless preload whose source answers slowly must not starve the track
//! that is playing.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "integration test assertions"
)]

mod support;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use support::{
    encode_flac_pcm16, encode_wav_pcm16, frames_outlasting_ring, frames_to_ms, pull_audio_frames,
    render_until_event, sine_wave,
};
use timbre_client_kernel::{NoopLogger, PlaybackClock, ReplayGain};
use timbre_edge_audio_dsp::{
    AbortToken, AudioEngine, AudioEvent, AudioSource, LoadTrack, PCM_RING_SECONDS, PreloadTrack,
    RandomAccessMedia, ReplayGainMode,
};

const RATE: u32 = 48_000;

/// Range-backed media whose reads wait until `open` is set, like a fetch
/// over a link that has stalled.
struct GatedMedia {
    bytes: Vec<u8>,
    open: Arc<AtomicBool>,
}

impl RandomAccessMedia for GatedMedia {
    fn byte_len(&self) -> Option<u64> {
        u64::try_from(self.bytes.len()).ok()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8], abort: &AbortToken) -> io::Result<usize> {
        while !self.open.load(Ordering::Acquire) {
            abort.check()?;
            thread::sleep(Duration::from_millis(5));
        }
        let start = usize::try_from(offset).unwrap_or(self.bytes.len());
        if start >= self.bytes.len() {
            return Ok(0);
        }
        let n = (self.bytes.len() - start).min(buf.len());
        buf[..n].copy_from_slice(&self.bytes[start..start + n]);
        Ok(n)
    }
}

#[test]
fn a_stalled_preload_source_does_not_starve_the_playing_track() {
    let active_frames = frames_outlasting_ring(RATE);
    let active = encode_wav_pcm16(RATE, 2, &sine_wave(RATE, 2, 440.0, 0.5, 0, active_frames));
    let next = encode_flac_pcm16(RATE, 2, &sine_wave(RATE, 2, 660.0, 0.5, 0, 24_000));
    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(RATE, Arc::clone(&clock), Arc::new(NoopLogger)).unwrap();
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 1,
            source: AudioSource::from_bytes(active, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: frames_to_ms(active_frames, RATE),
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();
    let _ = pull_audio_frames(&mut sink, 4_800, 256, Duration::from_secs(5));

    let open = Arc::new(AtomicBool::new(false));
    let media: Arc<dyn RandomAccessMedia> = Arc::new(GatedMedia {
        bytes: next,
        open: Arc::clone(&open),
    });
    engine
        .preload_next(PreloadTrack {
            track_key: 2,
            source: AudioSource::from_random_access(media, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 500,
            queue_generation: 1,
        })
        .unwrap();

    // More than the ring holds: only a worker still decoding the active
    // track can supply it while the preload source is stalled.
    let ring_frames = usize::try_from(RATE).unwrap() * PCM_RING_SECONDS;
    let _ = pull_audio_frames(&mut sink, ring_frames + 24_000, 256, Duration::from_secs(5));
    let mut events = engine.drain_events();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AudioEvent::StallDetected { .. })),
        "the playing track stalled while the preload was opening: {events:?}"
    );

    open.store(true, Ordering::Release);
    let played = 4_800 + ring_frames + 24_000;
    let _ = pull_audio_frames(
        &mut sink,
        active_frames - played - 4_800,
        1_024,
        Duration::from_secs(5),
    );
    events.extend(engine.drain_events());
    render_until_event(
        &mut engine,
        &mut sink,
        &mut events,
        Duration::from_secs(10),
        |e| matches!(e, AudioEvent::TrackStarted { track_key: 2, .. }),
    );
    let generation_of = |key: u64| {
        events.iter().find_map(|e| match e {
            AudioEvent::TrackStarted {
                track_key,
                generation_id,
                ..
            } if *track_key == key => Some(*generation_id),
            _ => None,
        })
    };
    // A stitched successor plays on in the generation of the track before it.
    assert_eq!(
        generation_of(2),
        generation_of(1),
        "the preloaded track did not follow gaplessly: {events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AudioEvent::StallDetected { .. })),
        "playback stalled at the handover: {events:?}"
    );
}
