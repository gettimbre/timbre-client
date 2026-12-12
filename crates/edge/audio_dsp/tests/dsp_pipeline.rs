//! Headless DSP tests for channel/sample-rate transitions, ReplayGain + peak
//! clamping + soft clipping, seek generation bumps, and stall-recovery Opus
//! fallback splicing over an abortable streaming source.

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
    hold_tail, pull_audio_frames, sine_wave,
};
use timbre_client_kernel::{AudioDsp, NoopLogger, PlaybackClock, ReplayGain};
use timbre_edge_audio_dsp::{
    AudioEngine, AudioEvent, AudioSource, FallbackSplice, GainConfig, LoadTrack, PreloadTrack,
    ReplayGainMode, StreamSource,
};

const TIMEOUT: Duration = Duration::from_secs(5);

#[test]
fn channel_and_sample_rate_transitions_stay_finite_and_accurate() {
    let out_rate = 48_000u32;
    let mono_44k = encode_wav_pcm16(44_100, 1, &sine_wave(44_100, 1, 440.0, 0.5, 0, 11_025));
    let stereo_48k = encode_flac_pcm16(48_000, 2, &sine_wave(48_000, 2, 550.0, 0.5, 0, 12_000));
    let stereo_96k = encode_flac_pcm16(96_000, 2, &sine_wave(96_000, 2, 660.0, 0.5, 0, 24_000));
    let stereo_48k_2 = encode_wav_pcm16(48_000, 2, &sine_wave(48_000, 2, 330.0, 0.5, 0, 12_000));

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(out_rate, Arc::clone(&clock), Arc::new(NoopLogger)).unwrap();
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine.play();

    // Track 1: Mono 44.1 kHz (0.25s = 12_000 out frames), preloading Track 2: Stereo 48 kHz.
    let (source_1, held_1) = hold_tail(&mono_44k, "wav");
    engine
        .load(LoadTrack {
            track_key: 1,
            source: source_1,
            replay_gain: ReplayGain::default(),
            duration_ms: 250,
            start_offset_ms: 0,
        })
        .unwrap();
    engine
        .preload_next(PreloadTrack {
            track_key: 2,
            source: AudioSource::from_bytes(stereo_48k, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 250,
            queue_generation: 1,
        })
        .unwrap();
    held_1.release();

    let seg1_2 = pull_audio_frames(&mut sink, 24_000, 256, TIMEOUT);
    assert_finite_nonzero(&seg1_2[2_000 * 2..10_000 * 2], "mono 44.1k->48k");
    // Mono upmix duplicates L == R with zero channel imbalance.
    for frame in 2_000..10_000 {
        assert!((seg1_2[frame * 2] - seg1_2[frame * 2 + 1]).abs() < 1e-5);
    }
    assert_finite_nonzero(&seg1_2[14_000 * 2..22_000 * 2], "stereo 48k");

    // Track 3: Stereo 96 kHz -> Track 4: Stereo 48 kHz.
    let (source_3, held_3) = hold_tail(&stereo_96k, "flac");
    engine
        .load(LoadTrack {
            track_key: 3,
            source: source_3,
            replay_gain: ReplayGain::default(),
            duration_ms: 250,
            start_offset_ms: 0,
        })
        .unwrap();
    engine
        .preload_next(PreloadTrack {
            track_key: 4,
            source: AudioSource::from_bytes(stereo_48k_2, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 250,
            queue_generation: 2,
        })
        .unwrap();
    held_3.release();

    let seg3_4 = pull_audio_frames(&mut sink, 24_000, 256, TIMEOUT);
    assert_finite_nonzero(&seg3_4[2_000 * 2..10_000 * 2], "stereo 96k->48k");
    assert_finite_nonzero(&seg3_4[14_000 * 2..22_000 * 2], "stereo 48k return");
    assert!(clock.snapshot().position_ms >= 240);
}

#[test]
fn replay_gain_minus_6db_peak_clamp_and_24db_soft_clip() {
    let rate = 48_000u32;
    let wav_09 = encode_wav_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.9, 0, 12_000));

    // Case 1: -6.0 dB halves amplitude (~0.501187 * 0.9 = 0.4511).
    let peak_neg6 = render_peak_with_rg(
        wav_09.clone(),
        ReplayGain {
            track_gain: Some(-6.0),
            track_peak: Some(0.9),
            ..ReplayGain::default()
        },
    );
    let expected_neg6 = 0.9 * 10f32.powf(-6.0 / 20.0);
    assert!(
        (peak_neg6 - expected_neg6).abs() < 0.005,
        "-6 dB expected {expected_neg6}, got {peak_neg6}"
    );

    // Case 2: +6.0 dB with peak = 0.9 clamps gain to 1.0 / 0.9 so output peak <= 1.0.
    let peak_clamped = render_peak_with_rg(
        wav_09.clone(),
        ReplayGain {
            track_gain: Some(6.0),
            track_peak: Some(0.9),
            ..ReplayGain::default()
        },
    );
    assert!(
        peak_clamped <= 1.0 && peak_clamped > 0.97,
        "peak clamp should reach ~0.99 without exceeding 1.0, got {peak_clamped}"
    );

    // Case 3: +24.0 dB with no peak tag soft-clips smoothly within [-1.0, 1.0], zero NaN.
    let peak_hot = render_peak_with_rg(
        wav_09,
        ReplayGain {
            track_gain: Some(24.0),
            track_peak: None,
            ..ReplayGain::default()
        },
    );
    assert!(
        peak_hot > 0.98 && peak_hot <= 1.0,
        "+24 dB soft clip must saturate smoothly in (0.98, 1.0], got {peak_hot}"
    );
}

#[test]
fn seek_generation_bump_fades_drains_stale_frames_and_aligns_clock() {
    let rate = 48_000u32;
    // First 1.0 s is 220 Hz, the rest is 1760 Hz so stale vs post-seek audio
    // is unmistakably distinguishable by zero-crossing frequency!
    // A track that fits the PCM ring can be fully decoded before the seek
    // arrives, and a seek after decoder EOF aborts the track instead.
    let track_frames = 48_000 + frames_outlasting_ring(rate);
    let mut pcm = sine_wave(rate, 2, 220.0, 0.5, 0, 48_000);
    pcm.extend_from_slice(&sine_wave(rate, 2, 1_760.0, 0.5, 0, track_frames - 48_000));
    let flac = encode_flac_pcm16(rate, 2, &pcm);

    let clock = Arc::new(PlaybackClock::new());
    let (engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine
        .load(LoadTrack {
            track_key: 77,
            source: AudioSource::from_bytes(flac, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: frames_to_ms(track_frames, rate),
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();

    // Render 200 ms of the 220 Hz section.
    let pre = pull_audio_frames(&mut sink, 9_600, 256, TIMEOUT);
    let pre_zcr = zero_crossing_rate(&pre[2_000 * 2..8_000 * 2], rate);
    assert!(
        (pre_zcr - 220.0).abs() < 25.0,
        "expected ~220 Hz before seek, got {pre_zcr}"
    );

    // Seek into the 1760 Hz section at 1200 ms.
    let seek_gen = engine.seek(1_200).unwrap();

    // Pull callbacks until sink switches to `seek_gen` and delivers 100 ms of audio.
    let mut post = Vec::new();
    let mut block = [0.0f32; 256 * 2];
    let deadline = Instant::now() + TIMEOUT;
    let mut post_gen_frames = 0usize;
    while post_gen_frames < 4_800 {
        assert!(Instant::now() < deadline, "timed out waiting for seek");
        // Rendering an underrun here would record silence that a real-time
        // callback never sees, and drag the tail frequency below 1760 Hz.
        if sink.active_generation() == seek_gen && sink.buffered_frames() < 256 {
            thread::sleep(Duration::from_millis(2));
            continue;
        }
        let _ = sink.render_pcm(&mut block);
        post.extend_from_slice(&block);
        if sink.active_generation() == seek_gen {
            let energy: f32 = block.iter().map(|s| s * s).sum();
            if energy > 1e-4 {
                post_gen_frames += 256;
            }
        } else {
            thread::sleep(Duration::from_millis(2));
        }
    }

    // All samples must be finite and smooth (no full-scale step click > 0.35).
    for pair in post.windows(4).step_by(2) {
        assert!(pair[0].is_finite() && pair[2].is_finite());
        assert!(
            (pair[2] - pair[0]).abs() < 0.35,
            "abrupt step click during seek fade: {} -> {}",
            pair[0],
            pair[2]
        );
    }

    // Tail of post-seek output must be pure 1760 Hz (zero stale 220 Hz leaked).
    let tail_start = post.len() - 4_000 * 2;
    let post_zcr = zero_crossing_rate(&post[tail_start..], rate);
    assert!(
        (post_zcr - 1_760.0).abs() < 80.0,
        "expected ~1760 Hz after seek, got {post_zcr}"
    );

    // PlaybackClock must reflect 1200 ms + post-seek rendered audio.
    let pos_ms = clock.snapshot().position_ms;
    assert!(
        (1_250..=1_450).contains(&pos_ms),
        "expected sought PlaybackClock near 1300 ms, got {pos_ms}"
    );
}

#[test]
fn stall_recovery_splices_opus_fallback_smoothly_and_emits_event() {
    let rate = 48_000u32;
    // Build a 1.0 s FLAC stream, push only the first ~250 ms into a live StreamSource,
    // and leave the stream stalled (un-finished) so the decoder blocks waiting on chunks!
    let full_flac = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, 48_000));
    let prefix_len = full_flac.len() / 4;
    let (writer, stream_src) = StreamSource::channel(Some(full_flac.len() as u64), false);
    writer.push_chunk(&full_flac[..prefix_len]);

    // Build real Opus 160 kbps fallback stream starting at 600 ms (`drift > 15 ms` -> 20 ms dip).
    let opus_pcm = sine_wave(rate, 2, 660.0, 0.5, 0, 24_000);
    let opus_fallback = encode_ogg_opus(2, 160_000, &opus_pcm, None);

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 55,
            source: AudioSource::from_stream(stream_src, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 1_000,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();

    // Render 150 ms of lossless FLAC audio before the stalled stream runs dry.
    let _pre = pull_audio_frames(&mut sink, 7_200, 256, TIMEOUT);

    // Trigger Opus 160 fallback splice while the FLAC StreamSource is stalled!
    engine
        .splice_fallback(FallbackSplice {
            track_key: 55,
            source: AudioSource::from_bytes(opus_fallback, Some("opus".to_owned())),
            actual_start_ms: 600,
            replay_gain: ReplayGain::default(),
            duration_ms: 1_000,
        })
        .unwrap();

    // Pull audio at realistic callback cadence until FallbackSpliced is observed
    // and 150 ms of Opus audio has played.
    let mut spliced_pcm = Vec::new();
    let mut block = [0.0f32; 256 * 2];
    let mut saw_fallback = false;
    let mut post_frames = 0usize;
    let deadline = Instant::now() + TIMEOUT;
    while !saw_fallback || post_frames < 7_200 {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for fallback splice"
        );
        let before = sink.consumed_ring_frames();
        let _ = sink.render_pcm(&mut block);
        let after = sink.consumed_ring_frames();
        spliced_pcm.extend_from_slice(&block);
        if after > before && saw_fallback {
            let n = usize::try_from(after - before).unwrap().min(256);
            post_frames += n;
        } else if after == before {
            thread::sleep(Duration::from_millis(2));
        }
        for ev in engine.drain_events() {
            if matches!(
                ev,
                AudioEvent::FallbackSpliced {
                    track_key: 55,
                    actual_start_ms: 600,
                    ..
                }
            ) {
                saw_fallback = true;
            }
        }
    }

    assert!(saw_fallback, "expected AudioEvent::FallbackSpliced");
    assert_finite_nonzero(&spliced_pcm[spliced_pcm.len() - 4_096..], "opus fallback");
    for pair in spliced_pcm.windows(4).step_by(2) {
        assert!(
            (pair[2] - pair[0]).abs() < 0.25,
            "abrupt step click across 20 ms fallback splice: {} -> {}",
            pair[0],
            pair[2]
        );
    }
}

fn render_peak_with_rg(wav: Vec<u8>, rg: ReplayGain) -> f32 {
    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) = AudioEngine::new(48_000, clock, Arc::new(NoopLogger)).unwrap();
    engine
        .set_gain_config(GainConfig {
            mode: ReplayGainMode::Track,
            preamp_db: 0.0,
        })
        .unwrap();
    engine
        .load(LoadTrack {
            track_key: 1,
            source: AudioSource::from_bytes(wav, Some("wav".to_owned())),
            replay_gain: rg,
            duration_ms: 250,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();

    let rendered = pull_audio_frames(&mut sink, 10_000, 256, TIMEOUT);
    let mut peak = 0.0f32;
    for &s in &rendered[2_000 * 2..9_000 * 2] {
        assert!(s.is_finite(), "non-finite sample in ReplayGain output");
        peak = peak.max(s.abs());
    }
    peak
}

fn assert_finite_nonzero(samples: &[f32], label: &str) {
    let mut max_abs = 0.0f32;
    for &s in samples {
        assert!(s.is_finite(), "{label} contained non-finite sample");
        max_abs = max_abs.max(s.abs());
    }
    assert!(max_abs > 0.1, "{label} unexpectedly silent (max={max_abs})");
}

fn zero_crossing_rate(stereo: &[f32], sample_rate: u32) -> f64 {
    let frames = stereo.len() / 2;
    let mut crossings = 0usize;
    for i in 1..frames {
        let prev = stereo[(i - 1) * 2];
        let curr = stereo[i * 2];
        if (prev < 0.0 && curr >= 0.0) || (prev >= 0.0 && curr < 0.0) {
            crossings += 1;
        }
    }
    let duration_secs = (frames as f64) / f64::from(sample_rate);
    // 2 zero crossings per full sine period.
    (crossings as f64) / (2.0 * duration_secs)
}
