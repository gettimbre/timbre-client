//! Headless DSP tests for cubic volume scaling, pause/resume cosine fades,
//! stale `queue_generation` preload cancellation, tight <=15 ms fallback
//! splicing, and live output sample-rate switching.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    reason = "integration test assertions"
)]

mod support;

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use support::{
    encode_flac_pcm16, encode_ogg_opus, encode_wav_pcm16, frames_outlasting_ring, frames_to_ms,
    pull_audio_frames, sine_wave, wait_for_ring_frames,
};
use timbre_client_kernel::{AudioDsp, NoopLogger, PlaybackClock, PlaybackState, ReplayGain};
use timbre_edge_audio_dsp::{
    AudioEngine, AudioEvent, AudioSource, FallbackSplice, LoadTrack, PreloadTrack, ReplayGainMode,
    StreamSource,
};

const TIMEOUT: Duration = Duration::from_secs(5);

#[test]
fn volume_applies_cubic_curve_and_updates_clock() {
    let rate = 48_000u32;
    let wav = encode_wav_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.8, 0, 48_000));
    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 1,
            source: AudioSource::from_bytes(wav, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 1_000,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();

    // Full volume (1.0^3 = 1.0) -> peak ~0.8.
    let full = pull_audio_frames(&mut sink, 6_000, 256, TIMEOUT);
    let peak_full = peak_abs(&full[2_000 * 2..]);
    assert!(
        (peak_full - 0.8).abs() < 0.01,
        "expected ~0.8, got {peak_full}"
    );
    assert_eq!(clock.volume_milli(), 1_000);

    // Half slider (0.5^3 = 0.125) -> peak ~0.10.
    engine.set_volume(0.5);
    assert_eq!(clock.volume_milli(), 500);
    let half = pull_audio_frames(&mut sink, 8_000, 256, TIMEOUT);
    let peak_half = peak_abs(&half[4_000 * 2..]);
    assert!(
        (peak_half - 0.1).abs() < 0.01,
        "cubic 0.5^3 volume expected ~0.1, got {peak_half}"
    );

    // Zero volume (0.0^3 = 0.0) -> silent.
    engine.set_volume(0.0);
    assert_eq!(clock.volume_milli(), 0);
    let zero = pull_audio_frames(&mut sink, 6_000, 256, TIMEOUT);
    assert!(peak_abs(&zero[3_000 * 2..]) < 1e-6);
}

#[test]
fn pause_and_resume_fade_smoothly_and_freeze_clock() {
    let rate = 48_000u32;
    let flac = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, 48_000));
    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 10,
            source: AudioSource::from_bytes(flac, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 1_000,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();

    let _ = pull_audio_frames(&mut sink, 4_800, 256, TIMEOUT);
    assert_eq!(clock.state(), PlaybackState::Playing);
    // The fixed callback counts below must never underrun.
    wait_for_ring_frames(&sink, 48_000 - 1, TIMEOUT);

    // Pause -> 8 ms cosine fade-out (~384 frames) then pure silence and frozen clock.
    engine.pause();
    let mut transition = Vec::new();
    let mut block = [0.0f32; 256 * 2];
    for _ in 0..8 {
        let _ = sink.render_pcm(&mut block);
        transition.extend_from_slice(&block);
    }
    assert_eq!(clock.state(), PlaybackState::Paused);
    let paused_samples = clock.snapshot().position_samples;
    assert!(peak_abs(&transition[transition.len() - 512..]) < 1e-6);

    // Additional callbacks while paused stay silent and keep playhead frozen.
    for _ in 0..4 {
        let _ = sink.render_pcm(&mut block);
        assert!(peak_abs(&block) < 1e-6);
    }
    assert_eq!(clock.snapshot().position_samples, paused_samples);

    // Resume -> 8 ms cosine fade-in back to full amplitude with no step click.
    engine.play();
    for _ in 0..10 {
        let _ = sink.render_pcm(&mut block);
        transition.extend_from_slice(&block);
    }
    assert_eq!(clock.state(), PlaybackState::Playing);
    assert!(clock.snapshot().position_samples > paused_samples);
    assert!(peak_abs(&transition[transition.len() - 512..]) > 0.45);
    assert_no_step_clicks(&transition, 0.20);
}

#[test]
fn stale_queue_generation_cancels_preloaded_and_late_tracks() {
    let rate = 48_000u32;
    let flac_a = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, 12_000));
    let flac_b = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 880.0, 0.5, 0, 12_000));
    let flac_stale = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 660.0, 0.5, 0, 12_000));

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 1,
            source: AudioSource::from_bytes(flac_a, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 250,
            start_offset_ms: 0,
        })
        .unwrap();
    engine
        .preload_next(PreloadTrack {
            track_key: 2,
            source: AudioSource::from_bytes(flac_b, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 250,
            queue_generation: 3,
        })
        .unwrap();

    // User edits queue -> bump generation to 4, cancelling Track 2!
    engine.set_queue_generation(4);
    // Late stale preload at generation 3 must be ignored automatically.
    engine
        .preload_next(PreloadTrack {
            track_key: 3,
            source: AudioSource::from_bytes(flac_stale, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 250,
            queue_generation: 3,
        })
        .unwrap();
    assert_eq!(engine.queue_generation(), 4);

    engine.play();
    let _ = pull_audio_frames(&mut sink, 12_000, 256, TIMEOUT);

    // Drain until Track 1 ends and verify neither Track 2 nor Track 3 ever starts.
    let deadline = Instant::now() + TIMEOUT;
    let mut block = [0.0f32; 256 * 2];
    let mut events = Vec::new();
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut block);
        events.extend(engine.drain_events());
        if events
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackEnded { track_key: 1, .. }))
        {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackEnded { track_key: 1, .. })),
        "Track 1 must finish cleanly"
    );
    assert!(
        !events.iter().any(|e| matches!(
            e,
            AudioEvent::TrackStarted {
                track_key: 2 | 3,
                ..
            }
        )),
        "stale preloaded tracks must never play after queue_generation bump: {events:?}"
    );
}

#[test]
fn tight_fallback_splice_and_live_output_rate_switch_stay_aligned() {
    let rate = 48_000u32;
    let full_flac = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, 48_000));
    let (writer, stream_src) = StreamSource::channel(Some(full_flac.len() as u64), false);
    // Feed ~250 ms of lossless FLAC and leave stream open so worker blocks right after.
    writer.push_chunk(&full_flac[..full_flac.len() / 4]);

    let opus_pcm = sine_wave(rate, 2, 440.0, 0.5, 12_000, 36_000);
    let opus_fb = encode_ogg_opus(2, 160_000, &opus_pcm, None);

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 88,
            source: AudioSource::from_stream(stream_src, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 1_000,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();

    // Pull 100 ms so FLAC is actively playing while worker has buffered up to ~250 ms.
    let _ = pull_audio_frames(&mut sink, 4_800, 256, TIMEOUT);

    // Wait briefly so worker finishes decoding the first ~250 ms chunk and stalls on the next.
    thread::sleep(Duration::from_millis(20));
    let tail_ms = (sink.consumed_ring_frames() + sink.buffered_frames() as u64) * 1_000 / 48_000;
    // Request a tight splice within <= 15 ms of the buffered tail.
    let target_start_ms = tail_ms.saturating_sub(5);
    engine
        .splice_fallback(FallbackSplice {
            track_key: 88,
            source: AudioSource::from_bytes(opus_fb, Some("opus".to_owned())),
            actual_start_ms: target_start_ms,
            replay_gain: ReplayGain::default(),
            duration_ms: 1_000,
        })
        .unwrap();

    let mut saw_splice = false;
    let mut spliced = Vec::new();
    let mut block = [0.0f32; 256 * 2];
    let deadline = Instant::now() + TIMEOUT;
    let mut post_frames = 0usize;
    while !saw_splice || post_frames < 4_800 {
        assert!(
            Instant::now() < deadline,
            "timed out on tight fallback splice"
        );
        let before = sink.consumed_ring_frames();
        let _ = sink.render_pcm(&mut block);
        let after = sink.consumed_ring_frames();
        spliced.extend_from_slice(&block);
        if saw_splice && after > before {
            post_frames += usize::try_from(after - before).unwrap();
        } else if after == before {
            thread::sleep(Duration::from_millis(2));
        }
        for ev in engine.drain_events() {
            if matches!(ev, AudioEvent::FallbackSpliced { track_key: 88, .. }) {
                saw_splice = true;
            }
        }
    }
    assert!(
        saw_splice,
        "expected FallbackSpliced on tight <=15 ms splice"
    );
    assert_no_step_clicks(&spliced, 0.30);

    // Live output rate switch mid-track (48 kHz -> 96 kHz) updates PlaybackClock sample rate.
    let pos_before_ms = clock.snapshot().position_ms;
    sink.set_output_sample_rate(96_000);
    let mut switched = false;
    let deadline2 = Instant::now() + TIMEOUT;
    while Instant::now() < deadline2 {
        let _ = sink.render_pcm(&mut block);
        if clock.snapshot().sample_rate == 96_000 {
            switched = true;
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(
        switched,
        "PlaybackClock must update to 96 kHz after live rate switch"
    );
    assert!(
        clock.snapshot().position_ms >= pos_before_ms,
        "position_ms must remain monotonic across live DAC sample-rate switch"
    );
}

#[test]
fn seek_handle_returns_without_deadlock_on_parked_sink_and_preload_checked_filters_stale() {
    let rate = 48_000u32;
    // Outlasts the PCM ring so track 700 stays active while sink is parked.
    let long_frames = frames_outlasting_ring(rate);
    let flac_long = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.4, 0, long_frames));
    let flac_short = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 660.0, 0.4, 0, 12_000));
    let clock = Arc::new(PlaybackClock::new());
    let (engine, parked_sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine
        .load(LoadTrack {
            track_key: 700,
            source: AudioSource::from_bytes(flac_long, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: frames_to_ms(long_frames, rate),
            start_offset_ms: 0,
        })
        .unwrap();
    // A track-scoped seek finds 700 only once the worker has opened it.
    wait_for_ring_frames(&parked_sink, 0, TIMEOUT);
    // Stale preload returns false; current generation returns true.
    engine.set_queue_generation(5);
    assert!(
        !engine
            .preload_next_checked(PreloadTrack {
                track_key: 701,
                source: AudioSource::from_bytes(flac_short.clone(), Some("flac".to_owned())),
                replay_gain: ReplayGain::default(),
                duration_ms: 250,
                queue_generation: 4,
            })
            .unwrap()
    );
    assert!(
        engine
            .preload_next_checked(PreloadTrack {
                track_key: 702,
                source: AudioSource::from_bytes(flac_short, Some("flac".to_owned())),
                replay_gain: ReplayGain::default(),
                duration_ms: 250,
                queue_generation: 5,
            })
            .unwrap()
    );

    // Repeated seeks via detached handle while sink never drains must not deadlock.
    let seek_handle = engine.seek_handle();
    for target in [500_u64, 1_500, 2_500] {
        let res = seek_handle.seek_ms_for_track(700, target).unwrap();
        assert!(matches!(res, timbre_edge_audio_dsp::SeekResult::Applied(_)));
    }
}

fn peak_abs(samples: &[f32]) -> f32 {
    samples
        .iter()
        .copied()
        .fold(0.0f32, |acc, s| acc.max(s.abs()))
}

fn assert_no_step_clicks(stereo: &[f32], max_step: f32) {
    for pair in stereo.windows(4).step_by(2) {
        assert!(pair[0].is_finite() && pair[2].is_finite());
        assert!(
            (pair[2] - pair[0]).abs() < max_step,
            "abrupt step click: {} -> {}",
            pair[0],
            pair[2]
        );
    }
}
