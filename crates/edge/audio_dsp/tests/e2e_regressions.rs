//! Regression tests for gapless T-2s track-scoped seek, pre-stitched queue
//! generation cancellation, paused EOF seek, mid-stream decode error abort,
//! and sample-rate change stale-ring draining.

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
    encode_flac_pcm16, encode_wav_pcm16, frames_outlasting_ring, frames_to_ms, hold_tail,
    pull_audio_frames, render_until_event, sine_wave, wait_for_ring_frames,
};
use timbre_client_kernel::{AudioDsp, NoopLogger, PlaybackClock, PlaybackState, ReplayGain};
use timbre_edge_audio_dsp::{
    AudioEngine, AudioEvent, AudioSource, LoadTrack, PreloadTrack, ReplayGainMode, SeekResult,
    StreamSource,
};

const TIMEOUT: Duration = Duration::from_secs(5);

#[test]
fn seek_ms_for_track_reports_stitched_ahead_instead_of_seeking_track_b() {
    let rate = 48_000u32;
    // 500 ms Track A fits completely inside the 2 s PCM ring so Track B stitches immediately.
    let flac_a = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, 24_000));
    let flac_b = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 880.0, 0.5, 0, 24_000));

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();

    let (source_a, held_a) = hold_tail(&flac_a, "flac");
    engine
        .load(LoadTrack {
            track_key: 10,
            source: source_a,
            replay_gain: ReplayGain::default(),
            duration_ms: 500,
            start_offset_ms: 0,
        })
        .unwrap();
    engine
        .preload_next(PreloadTrack {
            track_key: 20,
            source: AudioSource::from_bytes(flac_b, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 500,
            queue_generation: 1,
        })
        .unwrap();
    held_a.release();
    engine.play();

    // Pull 100 ms of Track A once the decoder finished Track A and stitched Track B.
    let _ = pull_audio_frames(&mut sink, 4_800, 256, TIMEOUT);
    wait_for_ring_frames(&sink, 24_000, TIMEOUT);
    assert_eq!(sink.active_track_key(), 10);

    // Track-scoped seek for Track A must report TrackStitchedAhead without disturbing Track B.
    let outcome = engine.seek_ms_for_track(10, 200).unwrap();
    assert_eq!(outcome, SeekResult::TrackStitchedAhead);
    assert_eq!(sink.active_track_key(), 10);

    // Track A still plays to its end and transitions cleanly to Track B at sample 0.
    let _ = pull_audio_frames(&mut sink, 19_200, 256, TIMEOUT);
    assert_eq!(sink.active_track_key(), 20);
    assert_eq!(clock.snapshot().position_samples, 0);
}

#[test]
fn set_queue_generation_cancels_pre_stitched_track_b_but_preserves_audible_track_b() {
    let rate = 48_000u32;
    let flac_a = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, 24_000));
    let flac_b = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 880.0, 0.5, 0, 24_000));

    // Subcase 1: bump queue_generation while DAC is still in Track A and Track B is already stitched.
    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    let (source_a, held_a) = hold_tail(&flac_a, "flac");
    engine
        .load(LoadTrack {
            track_key: 1,
            source: source_a,
            replay_gain: ReplayGain::default(),
            duration_ms: 500,
            start_offset_ms: 0,
        })
        .unwrap();
    engine
        .preload_next(PreloadTrack {
            track_key: 2,
            source: AudioSource::from_bytes(flac_b.clone(), Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 500,
            queue_generation: 2,
        })
        .unwrap();
    held_a.release();
    engine.play();

    let _ = pull_audio_frames(&mut sink, 2_400, 256, TIMEOUT);
    wait_for_ring_frames(&sink, 24_000, TIMEOUT);
    assert_eq!(sink.active_track_key(), 1);

    // Queue mutated while Track B is already stitched ahead in the ring.
    engine.set_queue_generation(3);
    thread::sleep(Duration::from_millis(20));

    // Drain remaining 21_600 frames of Track A plus extra callbacks past the boundary.
    let _ = pull_audio_frames(&mut sink, 21_600, 256, TIMEOUT);
    let mut extra = [0.0f32; 256 * 2];
    let mut events = engine.drain_events();
    for _ in 0..20 {
        let _ = sink.render_pcm(&mut extra);
        events.extend(engine.drain_events());
    }
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackEnded { track_key: 1, .. })),
        "Track A must finish cleanly"
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackStarted { track_key: 2, .. })),
        "cancelled pre-stitched Track B must never start: {events:?}"
    );
    assert!(
        extra.iter().all(|s| s.abs() < 1e-5),
        "cancelled pre-stitched Track B must never leak audio past Track A"
    );

    // Subcase 2: once DAC has crossed into Track B, set_queue_generation must NOT abort Track B.
    let clock2 = Arc::new(PlaybackClock::new());
    let (mut engine2, mut sink2) =
        AudioEngine::new(rate, Arc::clone(&clock2), Arc::new(NoopLogger)).expect("engine2");
    engine2.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    let (source_a2, held_a2) = hold_tail(&flac_a, "flac");
    engine2
        .load(LoadTrack {
            track_key: 11,
            source: source_a2,
            replay_gain: ReplayGain::default(),
            duration_ms: 500,
            start_offset_ms: 0,
        })
        .unwrap();
    engine2
        .preload_next(PreloadTrack {
            track_key: 22,
            source: AudioSource::from_bytes(flac_b, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 500,
            queue_generation: 2,
        })
        .unwrap();
    held_a2.release();
    engine2.play();

    // Cross into Track B (24_000 + 2_400 frames).
    let _ = pull_audio_frames(&mut sink2, 26_400, 256, TIMEOUT);
    assert_eq!(sink2.active_track_key(), 22);

    engine2.set_queue_generation(3);
    let rest = pull_audio_frames(&mut sink2, 21_600, 256, TIMEOUT);
    let peak = rest.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
    assert!(peak > 0.3, "already-audible Track B must keep playing");

    let mut events2 = engine2.drain_events();
    render_until_event(&mut engine2, &mut sink2, &mut events2, TIMEOUT, |e| {
        matches!(e, AudioEvent::TrackEnded { track_key: 22, .. })
    });
    assert!(
        events2
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackEnded { track_key: 22, .. })),
        "already-audible Track B must finish naturally"
    );
}

#[test]
fn seeking_to_eof_while_paused_stays_paused_and_does_not_emit_track_ended() {
    let rate = 48_000u32;
    // Short 200 ms track (<= 250 ms margin) AND a long track (> 250 ms margin)
    // that outlasts the PCM ring, so the paused seek reaches a live decoder.
    let long_frames = frames_outlasting_ring(rate);
    let long_ms = frames_to_ms(long_frames, rate);
    let long_wav = encode_wav_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, long_frames));
    let short_wav = encode_wav_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, 9_600));

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();

    // Case 1: long track paused -> seek to exact EOF.
    engine
        .load(LoadTrack {
            track_key: 100,
            source: AudioSource::from_bytes(long_wav, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: long_ms,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();
    let _ = pull_audio_frames(&mut sink, 2_400, 256, TIMEOUT);
    engine.pause();
    let mut block = [0.0f32; 256 * 2];
    for _ in 0..12 {
        let _ = sink.render_pcm(&mut block);
    }
    assert_eq!(clock.state(), PlaybackState::Paused);
    let _ = engine.drain_events();

    let outcome = engine.seek_ms_for_track(100, long_ms).unwrap();
    assert!(matches!(outcome, SeekResult::Applied(_)), "{outcome:?}");
    for _ in 0..30 {
        let _ = sink.render_pcm(&mut block);
        assert!(block.iter().all(|s| s.abs() < 1e-6));
        thread::sleep(Duration::from_millis(2));
    }
    let evs = engine.drain_events();
    assert!(
        !evs.iter()
            .any(|e| matches!(e, AudioEvent::TrackEnded { .. })),
        "paused EOF seek must not emit TrackEnded: {evs:?}"
    );
    assert_eq!(clock.state(), PlaybackState::Paused);

    // Case 2: 200 ms track (hits immediate decoder EOF at seek) while paused.
    engine
        .load(LoadTrack {
            track_key: 101,
            source: AudioSource::from_bytes(short_wav, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 200,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();
    let _ = pull_audio_frames(&mut sink, 1_200, 256, TIMEOUT);
    engine.pause();
    for _ in 0..12 {
        let _ = sink.render_pcm(&mut block);
    }
    let _ = engine.drain_events();

    let _ = engine.seek(200).unwrap();
    for _ in 0..30 {
        let _ = sink.render_pcm(&mut block);
        thread::sleep(Duration::from_millis(2));
    }
    let evs_paused = engine.drain_events();
    assert!(
        !evs_paused
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackEnded { .. })),
        "immediate EOF while paused must hold TrackEnded until resume: {evs_paused:?}"
    );
    assert_eq!(clock.state(), PlaybackState::Paused);
}

#[test]
fn mid_stream_decode_error_emits_abort_track_without_stall_or_buffering_wedge() {
    let rate = 48_000u32;
    let flac = encode_flac_pcm16(
        rate,
        2,
        &sine_wave(rate, 2, 440.0, 0.5, 0, 3 * rate as usize),
    );
    let (writer, stream) = StreamSource::channel(Some(flac.len() as u64), false);
    // Push enough valid FLAC to start playing, then fail mid-stream.
    writer.push_chunk(&flac[..flac.len() / 5]);

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 77,
            source: AudioSource::from_stream(stream, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 3_000,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();

    let _ = pull_audio_frames(&mut sink, 2_400, 256, TIMEOUT);
    // The pushed prefix holds about 600 ms; once 500 ms of it is decoded the
    // render loop below cannot catch up with the worker.
    wait_for_ring_frames(&sink, 24_000, TIMEOUT);
    // Fail the underlying stream before the buffered audio runs out so the worker
    // hits a mid-stream read/decode error and emits AbortTrack right behind the audio.
    writer.fail("simulated mid-stream disconnect");

    let mut saw_err = false;
    let mut saw_stall = false;
    let mut block = [0.0f32; 256 * 2];
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut block);
        for ev in engine.drain_events() {
            match ev {
                AudioEvent::DecoderError { track_key: 77, .. } => saw_err = true,
                AudioEvent::StallDetected { track_key: 77, .. } => saw_stall = true,
                _ => {}
            }
        }
        if saw_err && clock.state() == PlaybackState::Stopped {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(saw_err, "mid-stream failure must emit DecoderError");
    assert!(
        !saw_stall,
        "mid-stream DecoderError must emit AbortTrack instead of triggering StallDetected"
    );
    assert_eq!(clock.state(), PlaybackState::Stopped);
}

#[test]
fn sample_rate_switch_drains_old_rate_tail_pcm_without_wrong_pitch_burst() {
    let rate = 48_000u32;
    // 500 ms WAV decodes completely into the 2 s ring so `self.active` becomes `None`
    // while 450 ms of 48 kHz tail PCM sits buffered in the ring.
    let wav = encode_wav_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, 24_000));
    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 55,
            source: AudioSource::from_bytes(wav, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 500,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();

    let _ = pull_audio_frames(&mut sink, 2_400, 256, TIMEOUT);
    wait_for_ring_frames(&sink, 24_000 - 1, TIMEOUT);
    // The worker clears `active` one loop pass after its last ring write.
    thread::sleep(Duration::from_millis(40));
    assert!(sink.buffered_frames() > 10_000);

    // Switch output DAC from 48 kHz -> 96 kHz while `self.active` is already `None`.
    sink.set_output_sample_rate(96_000);
    engine.set_output_sample_rate(96_000);

    let mut post_switch_frames = Vec::new();
    let mut saw_end = false;
    let mut block = [0.0f32; 256 * 2];
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline && !saw_end {
        let _ = sink.render_pcm(&mut block);
        post_switch_frames.extend_from_slice(&block);
        for ev in engine.drain_events() {
            if matches!(ev, AudioEvent::TrackEnded { track_key: 55, .. }) {
                saw_end = true;
            }
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(saw_end, "tail track must finish cleanly after rate switch");
    // Skip the 4 ms (384-frame at 96 kHz) anti-click DC decay tail from the last 48 kHz sample;
    // zero frames of the remaining 450 ms of stale 48 kHz tail PCM may play at 96 kHz.
    let decay_frames_96k = 384usize;
    let tail_peak = post_switch_frames[decay_frames_96k * 2..]
        .iter()
        .fold(0.0f32, |acc, &s| acc.max(s.abs()));
    assert!(
        tail_peak < 1e-6,
        "stale 48 kHz tail PCM leaked after 96 kHz rate switch (peak={tail_peak})"
    );
}
