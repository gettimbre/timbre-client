//! Empirical tests verifying Symphonia 0.6.1 decodes non-seekable streaming
//! HLS containers (`fmp4` AAC-LC including post-seek non-zero `tfdt`, raw
//! `adts` AAC, and concatenated `mp3` segments) over `StreamSource`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "integration test fixtures and assertions"
)]

use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_client_kernel::{AudioDsp, NoopLogger, PlaybackClock, PlaybackState, ReplayGain};
use timbre_edge_audio_dsp::{AudioEngine, AudioSource, LoadTrack, StreamSource};

const LC_FMP4_NOMFRA: &[u8] = include_bytes!("fixtures/lc_fmp4_nomfra.mp4");
const LC_ADTS: &[u8] = include_bytes!("fixtures/lc_adts.aac");
const SINE_MP3: &[u8] = include_bytes!("fixtures/sine_mp3.mp3");

/// Byte offset where `ftyp+moov` ends and the first `moof` starts in `LC_FMP4_NOMFRA`.
const FMP4_INIT_END: usize = 728;
/// Byte offset of fragment 2 (`moof+mdat` with non-zero `tfdt`) in `LC_FMP4_NOMFRA`.
const FMP4_FRAG2_START: usize = 1949;

fn feed_and_drain(
    bytes: Vec<u8>,
    hint: &str,
    duration_ms: u64,
    start_offset_ms: u64,
    origin_ms: u64,
) -> (usize, f32, u64) {
    let clock = Arc::new(PlaybackClock::new());
    let (engine, mut sink) =
        AudioEngine::new(48_000, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine");

    let (writer, source) = StreamSource::bounded_channel(None, 256 * 1024);
    let feed = std::thread::spawn(move || {
        for chunk in bytes.chunks(512) {
            assert!(writer.push_chunk_blocking(chunk, || false));
        }
        writer.finish();
    });

    engine
        .load_at_origin(
            LoadTrack {
                track_key: 1,
                source: AudioSource::from_stream(source, Some(hint.to_owned())),
                replay_gain: ReplayGain::default(),
                duration_ms,
                start_offset_ms,
            },
            origin_ms,
        )
        .expect("load timed stream");
    engine.play();

    let mut total_frames = 0_usize;
    let mut peak = 0.0_f32;
    let mut first_pos_ms = None;
    let mut saw_playing = false;
    let mut trailing_silent = 0_usize;
    let mut buf = vec![0.0_f32; 480 * 2];
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut buf);
        let state = clock.state();
        if state == PlaybackState::Playing {
            saw_playing = true;
            let block_peak = buf.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));
            if block_peak > 1e-4 {
                if first_pos_ms.is_none() {
                    first_pos_ms = Some(clock.position_ms());
                }
                peak = peak.max(block_peak);
                total_frames += buf.len() / 2;
                trailing_silent = 0;
            } else if total_frames > 0 {
                trailing_silent += 1;
                if trailing_silent >= 15 {
                    break;
                }
            }
        } else if saw_playing && state == PlaybackState::Stopped {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    feed.join().expect("feeder thread");
    assert!(
        saw_playing,
        "stream must enter Playing state without decode error"
    );
    (total_frames, peak, first_pos_ms.unwrap_or(0))
}

#[test]
fn non_seekable_fmp4_aac_lc_and_post_seek_tfdt_decode_cleanly() {
    let (frames, peak, first_pos) = feed_and_drain(LC_FMP4_NOMFRA.to_vec(), "fmp4", 300, 0, 0);
    assert!(peak > 0.05, "expected audible sine PCM, got peak={peak}");
    assert!(
        frames >= 4_800,
        "expected >= 100 ms decoded PCM from 300 ms fMP4, got {frames} frames"
    );
    assert!(first_pos <= 60, "expected start near 0 ms, got {first_pos}");

    // Post-seek HLS slice: `init` + fragment 2 only (non-zero `tfdt`!) at origin_ms = 20_000.
    let mut post_seek = Vec::new();
    post_seek.extend_from_slice(&LC_FMP4_NOMFRA[..FMP4_INIT_END]);
    post_seek.extend_from_slice(&LC_FMP4_NOMFRA[FMP4_FRAG2_START..]);
    let (seek_frames, seek_peak, seek_pos) =
        feed_and_drain(post_seek, "fmp4", 60_000, 20_000, 20_000);
    assert!(
        seek_peak > 0.05,
        "post-seek fMP4 fragment must produce audible PCM, got peak={seek_peak}"
    );
    assert!(
        seek_frames >= 960,
        "post-seek fMP4 fragment must decode frames, got {seek_frames}"
    );
    assert!(
        (19_980..=20_100).contains(&seek_pos),
        "clock must anchor at origin_ms=20_000 regardless of tfdt, got {seek_pos}"
    );
}

#[test]
fn non_seekable_concatenated_adts_and_mp3_hls_segments_decode_cleanly() {
    let mut adts_two = Vec::with_capacity(LC_ADTS.len() * 2);
    adts_two.extend_from_slice(LC_ADTS);
    adts_two.extend_from_slice(LC_ADTS);
    let (adts_frames, adts_peak, _) = feed_and_drain(adts_two, "aac", 500, 0, 0);
    assert!(
        adts_peak > 0.05,
        "ADTS must decode audible sine, got {adts_peak}"
    );
    assert!(
        adts_frames >= 9_600,
        "two concatenated ADTS segments must both decode, got {adts_frames} frames"
    );

    let mut mp3_two = Vec::with_capacity(SINE_MP3.len() * 2);
    mp3_two.extend_from_slice(SINE_MP3);
    mp3_two.extend_from_slice(SINE_MP3);
    let (mp3_frames, mp3_peak, _) = feed_and_drain(mp3_two, "mp3", 500, 0, 0);
    assert!(
        mp3_peak > 0.05,
        "MP3 must decode audible sine, got {mp3_peak}"
    );
    assert!(
        mp3_frames >= 9_600,
        "two concatenated MP3 segments must both decode, got {mp3_frames} frames"
    );
}
