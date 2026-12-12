//! Behavioral tests for bounded `StreamSource`, Matroska/WebM Opus decoding
//! & seeking, and non-seekable `Timed` `X-Timbre-Start-Ms` residual trimming.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "integration test fixtures and assertions"
)]

mod support;

use opus_pure::{Application, MAX_PACKET_BYTES, OpusEncoder};
use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant};
use support::{encode_wav_pcm16, frames_outlasting_ring, frames_to_ms, sine_wave};
use timbre_client_kernel::{AudioDsp, NoopLogger, PlaybackClock, PlaybackState, ReplayGain};
use timbre_edge_audio_dsp::{AudioEngine, AudioSource, LoadTrack, StreamSource};

const TIMEOUT: Duration = Duration::from_secs(5);

fn ebml_vint_size(len: usize) -> Vec<u8> {
    if len < 0x7F {
        vec![0x80 | (len as u8)]
    } else if len < 0x3FFF {
        (0x4000 | (len as u16)).to_be_bytes().to_vec()
    } else if len < 0x1F_FFFF {
        (0x0020_0000 | (len as u32)).to_be_bytes()[1..].to_vec()
    } else {
        (0x1000_0000 | (len as u32)).to_be_bytes().to_vec()
    }
}

fn ebml_elem(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(id.len() + 4 + payload.len());
    out.extend_from_slice(id);
    out.extend_from_slice(&ebml_vint_size(payload.len()));
    out.extend_from_slice(payload);
    out
}

fn ebml_uint(id: &[u8], val: u64) -> Vec<u8> {
    let bytes = val.to_be_bytes();
    let first_nz = bytes.iter().position(|&b| b != 0).unwrap_or(7);
    ebml_elem(id, &bytes[first_nz..])
}

fn ebml_f64(id: &[u8], val: f64) -> Vec<u8> {
    ebml_elem(id, &val.to_be_bytes())
}

fn build_opus_head(channels: u8, pre_skip: u16, mapping_family: u8) -> Vec<u8> {
    let mut head = Vec::with_capacity(19);
    head.extend_from_slice(b"OpusHead");
    head.push(1); // version
    head.push(channels);
    head.extend_from_slice(&pre_skip.to_le_bytes());
    head.extend_from_slice(&48_000u32.to_le_bytes());
    head.extend_from_slice(&0i16.to_le_bytes()); // output_gain_q8
    head.push(mapping_family);
    head
}

/// Build a minimal valid `WebM` (`A_OPUS`) file with `SegmentInfo`, `Tracks`, `Cues`,
/// and one `Cluster` per 200 ms so Symphonia's MKV demuxer can decode and seek it.
fn build_webm_opus(duration_ms: u64, pre_skip: u16, mapping_family: u8) -> Vec<u8> {
    let mut encoder = OpusEncoder::new(48_000, 2, Application::Audio).unwrap();
    let frame_samples = 960usize; // 20 ms at 48 kHz
    let total_packets = usize::try_from(duration_ms / 20).unwrap().max(1);
    let pcm = sine_wave(48_000, 2, 440.0, 0.35, 0, total_packets * frame_samples);
    let mut packets = Vec::with_capacity(total_packets);
    let mut pkt_buf = vec![0u8; MAX_PACKET_BYTES];
    for i in 0..total_packets {
        let slice = &pcm[i * frame_samples * 2..(i + 1) * frame_samples * 2];
        let n = encoder.encode(slice, frame_samples, &mut pkt_buf).unwrap();
        packets.push(pkt_buf[..n].to_vec());
    }

    // EBML Header (DocType = "webm", Version = 2, ReadVersion = 2).
    let mut ebml_body = Vec::new();
    ebml_body.extend(ebml_elem(&[0x42, 0x82], b"webm"));
    ebml_body.extend(ebml_uint(&[0x42, 0x87], 2));
    ebml_body.extend(ebml_uint(&[0x42, 0x85], 2));
    let ebml_hdr = ebml_elem(&[0x1A, 0x45, 0xDF, 0xA3], &ebml_body);

    // SegmentInfo (TimestampScale = 1_000_000 ns = 1 ms, Duration = duration_ms).
    let mut info_body = Vec::new();
    info_body.extend(ebml_uint(&[0x2A, 0xD7, 0xB1], 1_000_000));
    info_body.extend(ebml_f64(&[0x44, 0x89], duration_ms as f64));
    info_body.extend(ebml_elem(&[0x4D, 0x80], b"timbre-test")); // MuxingApp
    info_body.extend(ebml_elem(&[0x57, 0x41], b"timbre-test")); // WritingApp
    let info_elem = ebml_elem(&[0x15, 0x49, 0xA9, 0x66], &info_body);

    // Tracks -> TrackEntry (#1, audio, A_OPUS, CodecPrivate = OpusHead).
    let mut audio_body = Vec::new();
    audio_body.extend(ebml_f64(&[0xB5], 48_000.0));
    audio_body.extend(ebml_uint(&[0x9F], 2));
    let mut track_entry = Vec::new();
    track_entry.extend(ebml_uint(&[0xD7], 1)); // TrackNumber = 1
    track_entry.extend(ebml_uint(&[0x73, 0xC5], 1)); // TrackUID = 1
    track_entry.extend(ebml_uint(&[0x83], 2)); // TrackType = audio
    track_entry.extend(ebml_elem(&[0x86], b"A_OPUS")); // CodecID
    track_entry.extend(ebml_elem(
        &[0x63, 0xA2],
        &build_opus_head(2, pre_skip, mapping_family),
    ));
    track_entry.extend(ebml_elem(&[0xE1], &audio_body));
    let tracks_elem = ebml_elem(&[0x16, 0x54, 0xAE, 0x6B], &ebml_elem(&[0xAE], &track_entry));

    // Build clusters (10 packets = 200 ms each) and record relative positions for Cues.
    let mut clusters_blob = Vec::new();
    let mut cue_offsets: Vec<(u64, usize)> = Vec::new();
    for (ci, chunk) in packets.chunks(10).enumerate() {
        let cluster_ts_ms = (ci as u64) * 200;
        let mut c_body = Vec::new();
        c_body.extend(ebml_uint(&[0xE7], cluster_ts_ms));
        for (pi, pkt) in chunk.iter().enumerate() {
            let rel_ms = i16::try_from(pi * 20).unwrap();
            let mut sb = Vec::with_capacity(4 + pkt.len());
            sb.push(0x81); // track number 1 (VINT)
            sb.extend_from_slice(&rel_ms.to_be_bytes());
            sb.push(0x80); // keyframe flag
            sb.extend_from_slice(pkt);
            c_body.extend(ebml_elem(&[0xA3], &sb));
        }
        cue_offsets.push((cluster_ts_ms, clusters_blob.len()));
        clusters_blob.extend(ebml_elem(&[0x1F, 0x43, 0xB6, 0x75], &c_body));
    }

    // Build Cues placed right after Tracks so Symphonia reads Cues before Clusters.
    // Compute exact cluster base offset inside Segment data via 2-pass fixpoint.
    let build_cues = |cluster_base: usize| -> Vec<u8> {
        let mut cues_body = Vec::new();
        for &(ts_ms, rel_pos) in &cue_offsets {
            let mut pos_body = Vec::new();
            pos_body.extend(ebml_uint(&[0xF7], 1)); // CueTrack = 1
            pos_body.extend(ebml_uint(&[0xF1], (cluster_base + rel_pos) as u64));
            let mut point_body = Vec::new();
            point_body.extend(ebml_uint(&[0xB3], ts_ms)); // CueTime
            point_body.extend(ebml_elem(&[0xB7], &pos_body)); // CueTrackPositions
            cues_body.extend(ebml_elem(&[0xBB], &point_body)); // CuePoint
        }
        ebml_elem(&[0x1C, 0x53, 0xBB, 0x6B], &cues_body)
    };
    let mut cues_elem = build_cues(info_elem.len() + tracks_elem.len());
    for _ in 0..3 {
        let base = info_elem.len() + tracks_elem.len() + cues_elem.len();
        cues_elem = build_cues(base);
    }

    let mut seg_body = Vec::with_capacity(
        info_elem.len() + tracks_elem.len() + cues_elem.len() + clusters_blob.len(),
    );
    seg_body.extend(info_elem);
    seg_body.extend(tracks_elem);
    seg_body.extend(cues_elem);
    seg_body.extend(clusters_blob);
    let seg_elem = ebml_elem(&[0x18, 0x53, 0x80, 0x67], &seg_body);

    let mut out = Vec::with_capacity(ebml_hdr.len() + seg_elem.len());
    out.extend(ebml_hdr);
    out.extend(seg_elem);
    out
}

#[test]
fn bounded_stream_source_enforces_ram_cap_and_unblocks_producer_on_drop() {
    let cap = 8 * 1024;
    let chunk_size = 4 * 1024;
    let total_bytes = 256 * 1024;
    let (writer, mut reader) = StreamSource::bounded_channel(None, cap);
    let writer_bg = writer.clone();

    let producer = std::thread::spawn(move || {
        let chunk = vec![0x5Au8; chunk_size];
        for _ in 0..(total_bytes / chunk_size) {
            assert!(writer_bg.push_chunk_blocking(&chunk, || false));
            assert!(
                writer_bg.buffered_bytes() <= cap + chunk_size,
                "buffered bytes {} exceeded cap {}",
                writer_bg.buffered_bytes(),
                cap + chunk_size
            );
        }
        writer_bg.finish();
    });

    let mut read_total = 0usize;
    let mut buf = [0u8; 2048];
    loop {
        let n = reader.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        read_total += n;
    }
    producer.join().unwrap();
    assert_eq!(read_total, total_bytes);
    assert_eq!(writer.buffered_bytes(), 0);

    // Dropping reader wakes a blocked producer promptly.
    let (w2, r2) = StreamSource::bounded_channel(None, 4 * 1024);
    assert!(w2.push_chunk_blocking(&[1u8; 4 * 1024], || false));
    let w2_bg = w2.clone();
    let started = Instant::now();
    let blocked = std::thread::spawn(move || w2_bg.push_chunk_blocking(&[2u8; 4 * 1024], || false));
    std::thread::sleep(Duration::from_millis(20));
    drop(r2);
    assert!(!blocked.join().unwrap());
    assert!(started.elapsed() < TIMEOUT);
}

#[test]
fn webm_opus_decodes_seeks_and_rejects_family_255() {
    // Outlasts the PCM ring so the seek reaches a live decoder instead of one
    // that already hit EOF.
    let webm_ms = frames_to_ms(frames_outlasting_ring(48_000), 48_000);
    let webm = build_webm_opus(webm_ms, 312, 0);
    let clock = Arc::new(PlaybackClock::new());
    let (mut engine, mut sink) =
        AudioEngine::new(48_000, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine");

    engine
        .load(LoadTrack {
            track_key: 1,
            source: AudioSource::from_bytes(webm, Some("webm".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 0,
            start_offset_ms: 0,
        })
        .expect("load webm opus");
    engine.play();

    let mut pcm = vec![0.0f32; 960 * 2];
    let mut max_abs = 0.0f32;
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut pcm);
        for &s in &pcm {
            max_abs = max_abs.max(s.abs());
        }
        if max_abs > 0.05 && clock.snapshot().duration_ms >= webm_ms - 20 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        max_abs > 0.05,
        "expected audible WebM Opus PCM, got {max_abs}"
    );
    let dur_ms = clock.snapshot().duration_ms;
    assert!(
        dur_ms >= webm_ms - 20,
        "expected duration from SegmentInfo (~{webm_ms} ms), got {dur_ms}"
    );

    // Seeking to 400 ms on WebM Opus succeeds via Cues + 80 ms preroll.
    engine.seek(400).expect("seek webm opus");
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut pcm);
        if clock.position_ms() >= 380 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        clock.position_ms() >= 380,
        "expected position near 400ms, got {}",
        clock.position_ms()
    );

    // Mapping family 255 must be rejected explicitly (decode error event).
    let bad_webm = build_webm_opus(400, 312, 255);
    engine
        .load(LoadTrack {
            track_key: 2,
            source: AudioSource::from_bytes(bad_webm, Some("webm".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 400,
            start_offset_ms: 0,
        })
        .expect("submit bad webm");
    let mut saw_error = false;
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut pcm);
        for ev in engine.drain_events() {
            if matches!(
                ev,
                timbre_edge_audio_dsp::AudioEvent::DecoderError { track_key: 2, .. }
            ) {
                saw_error = true;
            }
        }
        if saw_error {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(saw_error, "Opus mapping family 255 must fail cleanly");
}

#[test]
fn non_seekable_timed_stream_trims_residual_and_clamps_clock_without_padding() {
    let wav = encode_wav_pcm16(48_000, 2, &sine_wave(48_000, 2, 440.0, 0.4, 0, 24_000));
    let clock = Arc::new(PlaybackClock::new());
    let (engine, mut sink) =
        AudioEngine::new(48_000, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine");

    // Case 1: origin_ms = 40_000, requested start_offset_ms = 40_120 -> trims 120 ms residual.
    let (w1, s1) = StreamSource::bounded_channel(None, 256 * 1024);
    let wav_clone = wav.clone();
    std::thread::spawn(move || {
        w1.push_chunk(&wav_clone);
        w1.finish();
    });
    engine
        .load_at_origin(
            LoadTrack {
                track_key: 10,
                source: AudioSource::from_stream(s1, Some("wav".to_owned())),
                replay_gain: ReplayGain::default(),
                duration_ms: 60_000,
                start_offset_ms: 40_120,
            },
            40_000,
        )
        .expect("load timed with residual");
    engine.play();

    let mut pcm = vec![0.0f32; 480 * 2];
    let mut first_audible_pos = None;
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut pcm);
        if pcm.iter().any(|s| s.abs() > 0.05) {
            first_audible_pos = Some(clock.position_ms());
            break;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    let pos = first_audible_pos.expect("timed stream must produce audible PCM");
    assert!(
        (40_110..=40_200).contains(&pos),
        "expected first audible sample near 40_120ms, got {pos}ms"
    );

    // Case 2: origin_ms = 42_500 > start_offset_ms = 42_000 -> clamps clock to 42_500 without padding.
    let (w2, s2) = StreamSource::bounded_channel(None, 256 * 1024);
    std::thread::spawn(move || {
        w2.push_chunk(&wav);
        w2.finish();
    });
    engine
        .load_at_origin(
            LoadTrack {
                track_key: 11,
                source: AudioSource::from_stream(s2, Some("wav".to_owned())),
                replay_gain: ReplayGain::default(),
                duration_ms: 60_000,
                start_offset_ms: 42_000,
            },
            42_500,
        )
        .expect("load timed ahead origin");
    let mut clamped_pos = None;
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut pcm);
        if sink.active_track_key() == 11
            && clock.state() == PlaybackState::Playing
            && pcm.iter().any(|s| s.abs() > 0.05)
        {
            clamped_pos = Some(clock.position_ms());
            break;
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    let pos2 = clamped_pos.expect("clamped stream must emit audio immediately");
    assert!(
        pos2 >= 42_500,
        "clock must clamp to origin_ms (42_500), got {pos2}"
    );
}
