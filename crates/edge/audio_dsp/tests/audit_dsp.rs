//! Regression tests for `StreamWriter` drop wake-up, non-seekable `StreamSource`,
//! long (>10 s) Ogg Opus bisection seeking, bare Ogg Opus EOS pages, and smooth
//! 4 ms mid-track ReplayGain ramping.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    reason = "integration test assertions"
)]

mod support;

use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use support::{encode_ogg_opus, encode_wav_pcm16, pull_audio_frames, sine_wave};
use timbre_client_kernel::{AudioDsp, NoopLogger, PlaybackClock, ReplayGain};
use timbre_edge_audio_dsp::{
    AudioEngine, AudioEvent, AudioSource, GainConfig, LoadTrack, PCM_RING_SECONDS, ReplayGainMode,
    StreamSource,
};

const TIMEOUT: Duration = Duration::from_secs(5);
const LONG_TIMEOUT: Duration = Duration::from_secs(30);

#[test]
fn dropped_stream_writer_wakes_reader_and_non_seekable_stream_rejects_seek() {
    let (writer, mut stream) = StreamSource::channel(Some(1_024), false);
    assert_eq!(stream.stream_position().unwrap(), 0);
    let seek_err = stream
        .seek(SeekFrom::Start(16))
        .expect_err("non-seekable StreamSource must reject Start seek");
    assert_eq!(seek_err.kind(), ErrorKind::Unsupported);

    let dropper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        drop(writer);
    });

    let started = Instant::now();
    let mut buf = [0u8; 32];
    let read_err = stream
        .read(&mut buf)
        .expect_err("dropping last StreamWriter must wake reader with error");
    dropper.join().unwrap();

    assert_eq!(read_err.kind(), ErrorKind::Other);
    assert!(
        started.elapsed() < TIMEOUT,
        "reader took too long to wake on dropped writer"
    );
}

#[test]
fn opus_long_seek_over_ten_seconds_bisects_pages_accurately() {
    let rate = 48_000u32;
    // 14 s multi-page Opus file: 0..10 s is 220 Hz, 10..14 s is 1320 Hz.
    let mut pcm = sine_wave(rate, 2, 220.0, 0.5, 0, 10 * rate as usize);
    pcm.extend_from_slice(&sine_wave(rate, 2, 1_320.0, 0.5, 0, 4 * rate as usize));
    let opus = encode_ogg_opus(2, 128_000, &pcm, None);
    // Ensure stream spans many Ogg pages (well over 100 KiB) so bisection runs multiple steps.
    assert!(opus.len() > 120_000, "opus len={}", opus.len());

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 500,
            source: AudioSource::from_bytes(opus, Some("opus".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 14_000,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();
    let _ = pull_audio_frames(&mut sink, 2_400, 256, TIMEOUT);

    // Seek to 11.5 s (>10 s) into the 1320 Hz segment.
    let seek_gen = engine.seek(11_500).unwrap();
    let mut post = Vec::new();
    let mut block = [0.0f32; 256 * 2];
    let deadline = Instant::now() + TIMEOUT;
    let mut got_frames = 0usize;
    while got_frames < 4_800 {
        assert!(Instant::now() < deadline, "timed out seeking >10 s in Opus");
        if sink.active_generation() == seek_gen && sink.buffered_frames() < 256 {
            thread::sleep(Duration::from_millis(2));
            continue;
        }
        let _ = sink.render_pcm(&mut block);
        if sink.active_generation() == seek_gen && block.iter().any(|s| s.abs() > 0.05) {
            post.extend_from_slice(&block);
            got_frames += 256;
        } else {
            thread::sleep(Duration::from_millis(2));
        }
    }

    let zcr = zero_crossing_rate(&post[1_000 * 2..], rate);
    assert!(
        (zcr - 1_320.0).abs() < 80.0,
        "expected ~1320 Hz after 11.5 s Opus seek, got {zcr}"
    );
    let pos_ms = clock.snapshot().position_ms;
    assert!(
        (11_550..=11_750).contains(&pos_ms),
        "expected PlaybackClock near 11_600 ms, got {pos_ms}"
    );
}

#[test]
fn opus_bare_eos_page_trims_to_exact_granule_without_error() {
    let rate = 48_000u32;
    let full_frames = 24_000usize; // 0.5 s
    let pcm = sine_wave(rate, 2, 440.0, 0.5, 0, full_frames);
    let raw_opus = encode_ogg_opus(2, 160_000, &pcm, None);

    // Rewrite the final Ogg page to clear EOS, then append a bare EOS page
    // (`seg_count == 0`, `header_type == 0x04`) trimming 777 samples off the end.
    let trim_off = 777u64;
    let (bare_eos_opus, expected_frames) = rewrite_with_bare_eos_page(&raw_opus, trim_off);

    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 600,
            source: AudioSource::from_bytes(bare_eos_opus, Some("opus".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 0,
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();

    let expected_usize = usize::try_from(expected_frames).unwrap();
    let _ = pull_audio_frames(&mut sink, expected_usize, 256, TIMEOUT);

    let deadline = Instant::now() + TIMEOUT;
    let mut saw_end = false;
    let mut saw_err = false;
    let mut extra = [0.0f32; 64];
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut extra);
        for ev in engine.drain_events() {
            match ev {
                AudioEvent::TrackEnded { track_key: 600, .. } => saw_end = true,
                AudioEvent::DecoderError { .. } => saw_err = true,
                _ => {}
            }
        }
        if saw_end {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(!saw_err, "bare EOS page must not emit DecoderError");
    assert!(saw_end, "bare EOS page must emit TrackEnded cleanly");
    assert_eq!(
        sink.consumed_ring_frames(),
        expected_frames,
        "bare EOS page must trim to exact EOS granule"
    );
}

#[test]
fn mid_track_gain_change_ramps_smoothly_without_step_click() {
    let rate = 48_000u32;
    // Constant DC-like low-frequency 50 Hz wave at 0.8 amplitude so an abrupt
    // -18 dB gain step would cause a huge >0.65 single-sample jump, whereas a
    // 4 ms ramp limits single-sample deltas cleanly.
    // ReplayGain is applied before the PCM ring, so audio already buffered keeps
    // the old gain. The track outlasts the ring by 2 s: the worker then blocks on
    // backpressure and has to take the gain change mid-track, however fast it runs.
    let ring_frames = usize::try_from(rate.max(96_000)).unwrap() * PCM_RING_SECONDS;
    let track_frames = ring_frames + 2 * rate as usize;
    let wav = encode_wav_pcm16(rate, 2, &sine_wave(rate, 2, 50.0, 0.8, 0, track_frames));
    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(rate, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine start");
    engine.set_replay_gain_mode(ReplayGainMode::Off).unwrap();
    engine
        .load(LoadTrack {
            track_key: 700,
            source: AudioSource::from_bytes(wav, Some("wav".to_owned())),
            replay_gain: ReplayGain {
                track_gain: Some(-18.0),
                track_peak: Some(0.8),
                ..ReplayGain::default()
            },
            duration_ms: u64::try_from(track_frames * 1_000 / rate as usize).unwrap(),
            start_offset_ms: 0,
        })
        .unwrap();
    engine.play();

    let mut rendered = pull_audio_frames(&mut sink, 4_800, 256, TIMEOUT);
    engine
        .set_gain_config(GainConfig {
            mode: ReplayGainMode::Track,
            preamp_db: 0.0,
        })
        .unwrap();
    let rest = track_frames - 4_800 - 2_400;
    rendered.extend_from_slice(&pull_audio_frames(&mut sink, rest, 256, LONG_TIMEOUT));

    // Peak must drop to ~0.8 * 10^(-18/20) ~= 0.10 without any abrupt step click.
    let tail_peak = rendered[rendered.len() - 4_000..]
        .iter()
        .fold(0.0f32, |acc, &s| acc.max(s.abs()));
    assert!(
        tail_peak < 0.15 && tail_peak > 0.05,
        "expected ramped -18 dB tail peak ~0.10, got {tail_peak}"
    );
    for pair in rendered[2_000 * 2..].windows(4).step_by(2) {
        assert!(
            (pair[2] - pair[0]).abs() < 0.05,
            "abrupt gain step click: {} -> {}",
            pair[0],
            pair[2]
        );
    }
}

fn rewrite_with_bare_eos_page(src: &[u8], trim_off: u64) -> (Vec<u8>, u64) {
    let mut out = src.to_vec();
    let mut off = 0usize;
    let mut last_off = 0usize;
    let mut pre_skip = 0u64;
    let mut page_idx = 0usize;
    while off + 27 <= out.len() && &out[off..off + 4] == b"OggS" {
        let seg_count = usize::from(out[off + 26]);
        let payload_len: usize = out[off + 27..off + 27 + seg_count]
            .iter()
            .map(|&s| usize::from(s))
            .sum();
        if page_idx == 0 {
            let pkt = &out[off + 27 + seg_count..off + 27 + seg_count + payload_len];
            pre_skip = u64::from(u16::from_le_bytes([pkt[10], pkt[11]]));
        }
        last_off = off;
        off += 27 + seg_count + payload_len;
        page_idx += 1;
    }

    let last_granule = u64::from_le_bytes(out[last_off + 6..last_off + 14].try_into().unwrap());
    let serial = u32::from_le_bytes(out[last_off + 14..last_off + 18].try_into().unwrap());
    let seq = u32::from_le_bytes(out[last_off + 18..last_off + 22].try_into().unwrap());
    let seg_count = usize::from(out[last_off + 26]);
    let payload_len: usize = out[last_off + 27..last_off + 27 + seg_count]
        .iter()
        .map(|&s| usize::from(s))
        .sum();
    let last_end = last_off + 27 + seg_count + payload_len;

    // Clear EOS bit on the last audio page and update its CRC.
    out[last_off + 5] &= !0x04;
    out[last_off + 22..last_off + 26].copy_from_slice(&[0u8; 4]);
    let crc = ogg_crc32(&out[last_off..last_end]);
    out[last_off + 22..last_off + 26].copy_from_slice(&crc.to_le_bytes());

    // Append a bare EOS page (`seg_count == 0`) with trimmed granule.
    let target_granule = last_granule - trim_off;
    let mut bare = [0u8; 27];
    bare[..4].copy_from_slice(b"OggS");
    bare[5] = 0x04; // EOS
    bare[6..14].copy_from_slice(&target_granule.to_le_bytes());
    bare[14..18].copy_from_slice(&serial.to_le_bytes());
    bare[18..22].copy_from_slice(&(seq + 1).to_le_bytes());
    bare[26] = 0; // 0 segments
    let bare_crc = ogg_crc32(&bare);
    bare[22..26].copy_from_slice(&bare_crc.to_le_bytes());
    out.extend_from_slice(&bare);

    (out, target_granule - pre_skip)
}

fn ogg_crc32(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &byte in data {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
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
    (crossings as f64) / (2.0 * (frames as f64) / f64::from(sample_rate))
}
