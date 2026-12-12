//! End-to-end headless tests for 0-sample gapless FLAC->FLAC, WAV->FLAC
//! (continuous Rubato resampling), and Opus->Opus transitions with exact
//! `PlaybackClock` boundary alignment.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    reason = "integration test assertions"
)]

mod support;

use std::f64::consts::TAU;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use support::{
    encode_flac_pcm16, encode_ogg_opus, encode_wav_pcm16, hold_tail, pull_audio_frames,
    render_until_event, sine_wave, wait_for_ring_frames,
};
use timbre_client_kernel::{AudioDsp, NoopLogger, PlaybackClock, ReplayGain};
use timbre_edge_audio_dsp::{
    AudioEngine, AudioEvent, AudioSource, LoadTrack, PreloadTrack, ReplayGainMode,
};

const TIMEOUT: Duration = Duration::from_secs(5);

#[test]
fn gapless_flac_to_flac_has_zero_sample_error_and_exact_clock_transition() {
    let rate = 48_000u32;
    let freq = 440.0;
    let amp = 0.5f32;
    let frames_a = 24_000usize; // 0.5 s
    let frames_b = 24_000usize; // 0.5 s

    let pcm_a = sine_wave(rate, 2, freq, amp, 0, frames_a);
    let pcm_b = sine_wave(rate, 2, freq, amp, frames_a as u64, frames_b);
    let flac_a = encode_flac_pcm16(rate, 2, &pcm_a);
    let flac_b = encode_flac_pcm16(rate, 2, &pcm_b);

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();

    let (source_a, held_a) = hold_tail(&flac_a, "flac");
    engine
        .load(LoadTrack {
            track_key: 101,
            source: source_a,
            replay_gain: ReplayGain::default(),
            duration_ms: 500,
            start_offset_ms: 0,
        })
        .unwrap();
    engine
        .preload_next(PreloadTrack {
            track_key: 202,
            source: AudioSource::from_bytes(flac_b, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 500,
            queue_generation: 1,
        })
        .unwrap();
    held_a.release();
    engine.play();

    // Pull up to 1 frame BEFORE the exact Track A -> Track B boundary.
    let mut rendered = pull_audio_frames(&mut sink, frames_a - 1, 256, TIMEOUT);
    assert_eq!(sink.active_track_key(), 101);
    wait_for_ring_frames(&sink, frames_a as u64, TIMEOUT);
    assert_eq!(clock.snapshot().position_samples, (frames_a - 1) as u64);

    // Pull the final 1 frame of Track A: clock must transition right at sample `frames_a`.
    let boundary_one = pull_audio_frames(&mut sink, 1, 1, TIMEOUT);
    rendered.extend_from_slice(&boundary_one);
    assert_eq!(sink.active_track_key(), 202);
    assert_eq!(clock.snapshot().position_samples, 0);

    // Pull all of Track B.
    let tail_b = pull_audio_frames(&mut sink, frames_b, 256, TIMEOUT);
    rendered.extend_from_slice(&tail_b);
    assert_eq!(rendered.len(), (frames_a + frames_b) * 2);
    assert_eq!(clock.snapshot().position_samples, frames_b as u64);

    // Verify ZERO silence gap and ZERO phase discontinuity right across the seam.
    let mut max_err = 0.0f64;
    for frame in (frames_a - 512)..(frames_a + 512) {
        let expected = f64::from(amp) * (TAU * freq * (frame as f64) / f64::from(rate)).sin();
        let l = rendered[frame * 2];
        let r = rendered[frame * 2 + 1];
        assert!(l.is_finite() && r.is_finite());
        max_err = max_err
            .max((f64::from(l) - expected).abs())
            .max((f64::from(r) - expected).abs());
    }
    assert!(
        max_err < 2e-4,
        "FLAC->FLAC seam phase error too high: {max_err}"
    );

    let mut events = engine.drain_events();
    render_until_event(&mut engine, &mut sink, &mut events, TIMEOUT, |e| {
        matches!(e, AudioEvent::TrackEnded { track_key: 202, .. })
    });
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackStarted { track_key: 101, .. }))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackEnded { track_key: 101, .. }))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackStarted { track_key: 202, .. }))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackEnded { track_key: 202, .. }))
    );
}

#[test]
fn gapless_opus_to_opus_trims_pre_skip_and_eos_padding_with_zero_gap() {
    let rate = 48_000u32;
    let freq = 440.0;
    let amp = 0.5f32;
    // Deliberately choose non-multiple of 960 (20 ms) Opus frame size to verify
    // exact RFC 7845 pre_skip + EOS granule end-trim arithmetic!
    let frames_a = 23_333usize;
    let frames_b = 23_333usize;

    let pcm_a = sine_wave(rate, 2, freq, amp, 0, frames_a);
    let pcm_b = sine_wave(rate, 2, freq, amp, frames_a as u64, frames_b);
    let opus_a = encode_ogg_opus(2, 256_000, &pcm_a, Some(&pcm_b));
    let opus_b = encode_ogg_opus(2, 256_000, &pcm_b, None);

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();

    let (source_a, held_a) = hold_tail(&opus_a, "opus");
    engine
        .load(LoadTrack {
            track_key: 11,
            source: source_a,
            replay_gain: ReplayGain::default(),
            duration_ms: 0,
            start_offset_ms: 0,
        })
        .unwrap();
    engine
        .preload_next(PreloadTrack {
            track_key: 22,
            source: AudioSource::from_bytes(opus_b, Some("opus".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 0,
            queue_generation: 1,
        })
        .unwrap();
    held_a.release();
    engine.play();

    // Pull up to 1 frame before exact Opus Track A end (`23_333 - 1`).
    let mut rendered = pull_audio_frames(&mut sink, frames_a - 1, 256, TIMEOUT);
    assert_eq!(sink.active_track_key(), 11);
    wait_for_ring_frames(&sink, frames_a as u64, TIMEOUT);
    assert_eq!(clock.snapshot().position_samples, (frames_a - 1) as u64);

    // Pull exact boundary frame -> PlaybackClock transitions to Track B at sample 0!
    let seam_frame = pull_audio_frames(&mut sink, 1, 1, TIMEOUT);
    rendered.extend_from_slice(&seam_frame);
    assert_eq!(sink.active_track_key(), 22);
    assert_eq!(clock.snapshot().position_samples, 0);

    // Pull all of Track B.
    let tail_b = pull_audio_frames(&mut sink, frames_b, 256, TIMEOUT);
    rendered.extend_from_slice(&tail_b);
    assert_eq!(rendered.len(), (frames_a + frames_b) * 2);

    // Ensure Track B finished with zero extra padded samples left in the ring.
    let deadline = Instant::now() + TIMEOUT;
    let mut saw_end_b = false;
    let mut extra_buf = [0.0f32; 64];
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut extra_buf);
        let events = engine.drain_events();
        if events
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackEnded { track_key: 22, .. }))
        {
            saw_end_b = true;
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(saw_end_b, "expected TrackEnded for Opus Track B");
    assert_eq!(
        sink.consumed_ring_frames(),
        (frames_a + frames_b) as u64,
        "Opus->Opus must emit zero extra padded samples"
    );

    // Check continuity across the seam (no silence gap and bounded lossy phase error).
    // Check RMS energy right at the seam window and step smoothness.
    let mut max_step = 0.0f32;
    let mut seam_energy = 0.0f64;
    for frame in (frames_a - 128)..(frames_a + 128) {
        let l = rendered[frame * 2];
        let prev = rendered[(frame - 1) * 2];
        assert!(l.is_finite());
        max_step = max_step.max((l - prev).abs());
        seam_energy += f64::from(l * l);
    }
    let rms = (seam_energy / 256.0).sqrt();
    assert!(
        rms > 0.25,
        "unexpected silence dip across Opus seam: rms={rms}"
    );
    assert!(
        max_step < 0.20,
        "unexpected phase jump/click across Opus seam: max_step={max_step}"
    );
}

#[test]
fn gapless_wav_to_flac_keeps_continuous_resampler_alive_at_44100_to_48000() {
    let src_rate = 44_100u32;
    let out_rate = 48_000u32;
    let freq = 440.0;
    let amp = 0.5f32;
    let frames_a = 22_050usize; // 0.5 s at 44.1 kHz
    let frames_b = 22_050usize; // 0.5 s at 44.1 kHz

    let pcm_a = sine_wave(src_rate, 2, freq, amp, 0, frames_a);
    let pcm_b = sine_wave(src_rate, 2, freq, amp, frames_a as u64, frames_b);
    let wav_a = encode_wav_pcm16(src_rate, 2, &pcm_a);
    let flac_b = encode_flac_pcm16(src_rate, 2, &pcm_b);

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(out_rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();

    let (source_a, held_a) = hold_tail(&wav_a, "wav");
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
            source: AudioSource::from_bytes(flac_b, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 500,
            queue_generation: 1,
        })
        .unwrap();
    held_a.release();
    engine.play();

    // 1.0 s total at 48 kHz = 48_000 output frames; seam is at 24_000 output frames.
    let rendered = pull_audio_frames(&mut sink, 48_000, 256, TIMEOUT);
    let seam = 24_000usize;
    let mut max_err = 0.0f64;
    for frame in (seam - 512)..(seam + 512) {
        let expected = f64::from(amp) * (TAU * freq * (frame as f64) / f64::from(out_rate)).sin();
        let l = rendered[frame * 2];
        assert!(l.is_finite());
        max_err = max_err.max((f64::from(l) - expected).abs());
    }
    assert!(
        max_err < 0.01,
        "continuous 44.1k->48k resampler seam glitch: max_err={max_err}"
    );

    let events = engine.drain_events();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackStarted { track_key: 1, .. }))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackEnded { track_key: 1, .. }))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::TrackStarted { track_key: 2, .. }))
    );
}
