//! Regression tests for RT sink fades, generation boundaries, worker error
//! cleanup, `stop()` -> `play()` draining, and `StallDetected` emission.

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
    AudioEngine, AudioEvent, AudioSource, FallbackSplice, LoadTrack, ReplayGainMode, StreamSource,
};

const TIMEOUT: Duration = Duration::from_secs(5);

#[test]
fn failed_splice_fallback_clears_active_emits_error_and_shuts_down_cleanly() {
    let rate = 48_000u32;
    let flac = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, 48_000));
    let (writer, stream) = StreamSource::channel(Some(flac.len() as u64), false);
    writer.push_chunk(&flac[..flac.len() / 4]);

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 42,
            source: AudioSource::from_stream(stream, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 1_000,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();
    let _ = pull_audio_frames(&mut sink, 4_800, 256, TIMEOUT);

    // Splice with corrupt/unparseable bytes -> open fails after cancelling active source.
    engine
        .splice_fallback(FallbackSplice {
            track_key: 42,
            source: AudioSource::from_bytes(
                b"not-valid-audio-bytes".to_vec(),
                Some("opus".to_owned()),
            ),
            actual_start_ms: 300,
            replay_gain: ReplayGain::default(),
            duration_ms: 1_000,
        })
        .unwrap();

    let deadline = Instant::now() + TIMEOUT;
    let mut saw_error = false;
    let mut buf = [0.0f32; 256 * 2];
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut buf);
        for ev in engine.drain_events() {
            if matches!(ev, AudioEvent::DecoderError { track_key: 42, .. }) {
                saw_error = true;
            }
        }
        if saw_error && clock.state() == PlaybackState::Stopped {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(saw_error, "failed splice_fallback must emit DecoderError");
    assert_eq!(
        clock.state(),
        PlaybackState::Stopped,
        "clock must transition to Stopped after failed splice_fallback"
    );

    // Worker must be cleanly idle (NOT spinning 100% on cancelled outgoing source)
    // and shutdown() must join promptly.
    let shut_start = Instant::now();
    engine.shutdown();
    assert!(
        shut_start.elapsed() < TIMEOUT,
        "shutdown hung after failed splice_fallback"
    );
}

#[test]
fn failed_seek_clears_active_emits_error_and_stops_clock() {
    let rate = 48_000u32;
    // Outlasts the PCM ring so the decoder stays active when seek arrives.
    let track_frames = frames_outlasting_ring(rate);
    let pcm = sine_wave(rate, 2, 440.0, 0.5, 0, track_frames);
    let opus = encode_ogg_opus(2, 128_000, &pcm, None);
    let (writer, stream) = StreamSource::channel(Some(opus.len() as u64), false);
    writer.push_chunk(&opus);
    writer.finish();

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 99,
            source: AudioSource::from_stream(stream, Some("opus".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: frames_to_ms(track_frames, rate),
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();
    let _ = pull_audio_frames(&mut sink, 4_800, 256, TIMEOUT);

    // Seeking a non-seekable Ogg Opus StreamSource fails -> must emit DecoderError,
    // clear active, and transition PlaybackClock to Stopped (never wedged in Buffering).
    let _seek_gen = engine.seek(1_500).unwrap();
    let deadline = Instant::now() + TIMEOUT;
    let mut saw_error = false;
    let mut buf = [0.0f32; 256 * 2];
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut buf);
        for ev in engine.drain_events() {
            if matches!(ev, AudioEvent::DecoderError { track_key: 99, .. }) {
                saw_error = true;
            }
        }
        if saw_error && clock.state() == PlaybackState::Stopped {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(saw_error, "failed seek must emit DecoderError");
    assert_eq!(
        clock.state(),
        PlaybackState::Stopped,
        "sink must not stay wedged in Buffering after failed seek"
    );
}

#[test]
fn stop_followed_by_play_drains_ring_and_never_wedges_in_buffering() {
    let rate = 48_000u32;
    let wav = encode_wav_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, 48_000));
    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 7,
            source: AudioSource::from_bytes(wav, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 1_000,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();
    let _ = pull_audio_frames(&mut sink, 4_800, 256, TIMEOUT);

    // Stop drains ring and markers; calling play() without a track must stay Stopped.
    engine.stop().unwrap();
    let mut buf = [0.0f32; 256 * 2];
    for _ in 0..4 {
        let _ = sink.render_pcm(&mut buf);
    }
    assert_eq!(clock.state(), PlaybackState::Stopped);
    assert_eq!(sink.buffered_frames(), 0);

    engine.play();
    for _ in 0..8 {
        let _ = sink.render_pcm(&mut buf);
        assert!(
            buf.iter().all(|s| s.abs() < 1e-6),
            "stale audio leaked after stop() -> play()"
        );
    }
    assert_eq!(
        clock.state(),
        PlaybackState::Stopped,
        "stop() -> play() must never wedge PlaybackClock in Buffering"
    );
}

#[test]
fn generation_fade_out_never_leaks_next_gen_or_clicks_at_boundary() {
    let rate = 48_000u32;
    // Gen 1: short 60 ms (2_880 frames) 220 Hz track.
    let gen1_wav = encode_wav_pcm16(rate, 2, &sine_wave(rate, 2, 220.0, 0.6, 0, 2_880));
    // Gen 2: 200 ms 880 Hz track loaded right before gen-1 EndOfTrack so gen-1
    // FadeOutForGeneration hits gen-1 EndOfTrack -> gen-2 TrackStart (`limit == 0`).
    let gen2_wav = encode_wav_pcm16(rate, 2, &sine_wave(rate, 2, 880.0, 0.6, 0, 9_600));

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 1,
            source: AudioSource::from_bytes(gen1_wav, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 60,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();

    // Pull 58 ms (2_784 frames), leaving only 96 frames (2 ms < 8 ms fade) in gen 1.
    let mut rendered = pull_audio_frames(&mut sink, 2_784, 96, TIMEOUT);

    // Load gen 2 right before gen 1 ends and wait until all of gen 2 is in the ring.
    let gen2 = engine
        .load(LoadTrack {
            track_key: 2,
            source: AudioSource::from_bytes(gen2_wav, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 200,
            start_offset_ms: 0,
        })
        .unwrap();
    wait_for_ring_frames(&sink, 2_880 + 9_600 - 1, TIMEOUT);

    let mut block = [0.0f32; 256 * 2];
    let deadline = Instant::now() + TIMEOUT;
    let mut gen2_frames = 0usize;
    while gen2_frames < 4_800 {
        assert!(
            Instant::now() < deadline,
            "timed out transitioning to gen 2"
        );
        let _ = sink.render_pcm(&mut block);
        rendered.extend_from_slice(&block);
        if sink.active_generation() == gen2 && block.iter().any(|s| s.abs() > 0.1) {
            gen2_frames += 256;
        }
    }

    assert_eq!(sink.active_track_key(), 2);
    for pair in rendered.windows(4).step_by(2) {
        assert!(pair[0].is_finite() && pair[2].is_finite());
        assert!(
            (pair[2] - pair[0]).abs() < 0.30,
            "step click at gen1 EndOfTrack / gen2 fade boundary: {} -> {}",
            pair[0],
            pair[2]
        );
    }
}

#[test]
fn stall_detected_fires_on_mid_track_post_open_and_post_seek_stalls() {
    let rate = 48_000u32;
    let full_flac = encode_flac_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, 48_000));

    // Case 1: Post-open / pre-audio stall (StreamSource yields only header bytes -> >500 ms empty).
    let (writer1, stream1) = StreamSource::channel(Some(full_flac.len() as u64), false);
    writer1.push_chunk(&full_flac[..64]);

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 10,
            source: AudioSource::from_stream(stream1, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 1_000,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();

    // Empty frames count only after the decoder thread opens the track, so pace on a deadline.
    let mut buf = [0.0f32; 480 * 2]; // 10 ms per callback
    let mut stalls = Vec::new();
    let (deadline, mut after) = (Instant::now() + TIMEOUT, 0);
    while Instant::now() < deadline && after < 10 {
        let _ = sink.render_pcm(&mut buf);
        for ev in engine.drain_events() {
            if let AudioEvent::StallDetected { track_key, .. } = ev {
                stalls.push(track_key);
            }
        }
        after += usize::from(!stalls.is_empty());
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        stalls,
        vec![10],
        "post-open stall must emit StallDetected once"
    );

    // Case 2: Mid-track stall after playing audio over a live stream.
    let (writer2, stream2) = StreamSource::channel(Some(full_flac.len() as u64), false);
    writer2.push_chunk(&full_flac[..full_flac.len() / 5]);
    engine
        .load(LoadTrack {
            track_key: 20,
            source: AudioSource::from_stream(stream2, Some("flac".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 1_000,
            start_offset_ms: 0,
        })
        .unwrap();
    let _ = pull_audio_frames(&mut sink, 2_400, 256, TIMEOUT);

    // Keep pulling past the first chunk until ring underruns -> immediate mid-track StallDetected.
    let mut mid_stalled = false;
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline && !mid_stalled {
        let _ = sink.render_pcm(&mut buf);
        for ev in engine.drain_events() {
            if matches!(ev, AudioEvent::StallDetected { track_key: 20, .. }) {
                mid_stalled = true;
            }
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(mid_stalled, "mid-track underrun must emit StallDetected");

    // Case 3: Post-Seek stall: WavReader seeks directly to offset via SeekFrom::Start
    // (emitting `MarkerKind::Seek`), then stalls on `read()` past the buffered prefix,
    // exercising the 500 ms grace stall detector inside `FadeState::Silent`.
    let full_wav = encode_wav_pcm16(rate, 2, &sine_wave(rate, 2, 440.0, 0.5, 0, 96_000));
    let (writer3, stream3) = StreamSource::channel(None, true);
    writer3.push_chunk(&full_wav[..full_wav.len() / 4]);
    engine
        .load(LoadTrack {
            track_key: 30,
            source: AudioSource::from_stream(stream3, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 2_000,
            start_offset_ms: 0,
        })
        .unwrap();
    let _ = pull_audio_frames(&mut sink, 2_400, 256, TIMEOUT);

    let _ = engine.seek(1_200).unwrap();
    let mut post_seek_stalled = false;
    for _ in 0..70 {
        let _ = sink.render_pcm(&mut buf);
        for ev in engine.drain_events() {
            if matches!(ev, AudioEvent::StallDetected { track_key: 30, .. }) {
                post_seek_stalled = true;
            }
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(post_seek_stalled, "post-seek stall must emit StallDetected");
    assert_post_seek_fallback_recovers(&mut engine, &mut sink, &clock, rate);
}

fn assert_post_seek_fallback_recovers(
    engine: &mut AudioEngine,
    sink: &mut timbre_edge_audio_dsp::AudioSink,
    clock: &PlaybackClock,
    rate: u32,
) {
    let mut buf = vec![0.0f32; 512 * 2];
    let fb_opus = encode_ogg_opus(2, 160_000, &sine_wave(rate, 2, 880.0, 0.5, 0, 38_400), None);
    engine
        .splice_fallback(FallbackSplice {
            track_key: 30,
            source: AudioSource::from_bytes(fb_opus, Some("opus".to_owned())),
            actual_start_ms: 1_200,
            replay_gain: ReplayGain::default(),
            duration_ms: 2_000,
        })
        .unwrap();
    let mut spliced = false;
    let mut recovered_energy = 0.0f32;
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline && (!spliced || recovered_energy < 0.05) {
        let frames = sink.render_pcm(&mut buf);
        for &s in &buf[..frames * 2] {
            recovered_energy = recovered_energy.max(s.abs());
        }
        for ev in engine.drain_events() {
            if matches!(ev, AudioEvent::FallbackSpliced { track_key: 30, .. }) {
                spliced = true;
            }
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(spliced, "post-seek fallback must emit FallbackSpliced");
    assert!(recovered_energy > 0.05, "fallback must play audible PCM");
    assert_eq!(clock.state(), PlaybackState::Playing);
}
