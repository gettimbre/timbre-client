//! Regression tests for stopped-clock seek, offset-sliced backward seek,
//! T-2s stitched-track seek reload, and paused initial load handling.

use super::{apply_stopped_clock, commit_backward_transcode_reload, commit_stitched_seek_reload};
use crate::host_stream::commit_loaded_track_state;
use crate::playback_gate::{
    ActiveStreamMeta, AudioEngineState, OffsetTranscodeSpec, PlaybackGate, StreamMode,
};
use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_client_kernel::{
    AlbumId, AudioDsp, Level, LogEvent, Logger, PlaybackClock, PlaybackState, ReplayGain, ServerId,
    Track, TrackId, TranscodeCodec, Value,
};
use timbre_edge_audio_dsp::{
    AudioEngine, AudioSource, LoadTrack, PreloadTrack, SeekResult, StreamSource,
};

const TIMEOUT: Duration = Duration::from_secs(5);

struct NullLogger;
impl Logger for NullLogger {
    fn enabled(&self, _: Level, _: LogEvent) -> bool {
        false
    }

    fn emit(&self, _: Level, _: LogEvent, _: &[(&str, Value<'_>)]) {}
}

pub(crate) fn make_wav_pcm16(sample_rate: u32, duration_ms: u64) -> Vec<u8> {
    let frames = usize::try_from((u64::from(sample_rate) * duration_ms) / 1_000).unwrap_or(0);
    let data_bytes = frames * 4;
    let data_u32 = u32::try_from(data_bytes).unwrap_or(0);
    let mut out = Vec::with_capacity(44 + data_bytes);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_u32.to_le_bytes());
    for i in 0..frames {
        let s = if (i / 24) % 2 == 0 {
            6_000i16
        } else {
            -6_000i16
        };
        out.extend_from_slice(&s.to_le_bytes());
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

pub(crate) fn sample_track() -> Track {
    Track {
        id: TrackId::new("trk-seek").expect("track id"),
        title: "Seekable".to_owned(),
        sort_name: None,
        album_id: AlbumId::new("alb-seek").expect("album id"),
        album: "Album".to_owned(),
        display_artist: "Artist".to_owned(),
        display_album_artist: "Artist".to_owned(),
        display_composer: String::new(),
        credits: Vec::new(),
        track_number: Some(1),
        disc_number: Some(1),
        year: Some(2024),
        genres: Vec::new(),
        musicbrainz_id: None,
        isrc: Vec::new(),
        moods: Vec::new(),
        bpm: None,
        comment: None,
        media_type: None,
        explicit_status: None,
        movements: Vec::new(),
        groupings: Vec::new(),
        works: Vec::new(),
        show_movement: None,
        replay_gain: ReplayGain::default(),
        cover_art_id: None,
        duration_ms: 240_000,
        size: 1_000_000,
        bitrate_kbps: Some(160),
        sample_rate: Some(48_000),
        channels: Some(2),
        bit_depth: None,
        suffix: "wav".to_owned(),
        container: Some("wav".to_owned()),
        codec: Some("pcm".to_owned()),
        validator: None,
        created_at_ms: 0,
    }
}

#[test]
fn stopped_clock_preserves_resume_position_and_supports_forward_step() {
    let clock = PlaybackClock::new();
    apply_stopped_clock(&clock, 240_000, 90_000);
    let snap = clock.snapshot();
    assert_eq!(snap.state, PlaybackState::Stopped);
    assert_eq!(snap.duration_ms, 240_000);
    assert_eq!(snap.position_ms, 90_000);

    // Seeking forward +5s on a stopped restored track must advance 90_000 -> 95_000.
    let next_ms = snap.position_ms.saturating_add(5_000).min(snap.duration_ms);
    apply_stopped_clock(&clock, snap.duration_ms, next_ms);
    assert_eq!(clock.position_ms(), 95_000);

    // Once playing, stopped-clock updates must not overwrite active playback.
    clock.set_state(PlaybackState::Playing);
    apply_stopped_clock(&clock, 0, 0);
    assert_eq!(clock.position_ms(), 95_000);
}

#[test]
fn backward_transcode_reload_moves_before_origin_ms_while_preserving_pause() {
    let clock = Arc::new(PlaybackClock::new());
    let logger: Arc<dyn Logger> = Arc::new(NullLogger);
    let (engine, mut sink) = AudioEngine::new(48_000, Arc::clone(&clock), logger).expect("eng");
    let spec = OffsetTranscodeSpec {
        codec: TranscodeCodec::Opus,
        container: "wav".to_owned(),
        bitrate_kbps: Some(160),
        max_channels: Some(2),
        max_sample_rate: Some(48_000),
    };
    let gate = PlaybackGate::new();
    gate.claim_track(11);

    let mut state = AudioEngineState {
        engine,
        active_stream: Some(ActiveStreamMeta {
            server_id: ServerId::new("srv-seek").expect("server id"),
            track: sample_track(),
            track_key: 11,
            duration_ms: 240_000,
            origin_ms: 60_000,
            mode: StreamMode::OffsetTranscode(spec.clone()),
        }),
        preloaded_stream: None,
    };

    // Start playing an offset-sliced stream at origin_ms = 60_000, then pause.
    let slice_60s = make_wav_pcm16(48_000, 300);
    state
        .engine
        .load_at_origin(
            LoadTrack {
                track_key: 11,
                source: AudioSource::from_bytes(slice_60s, Some("wav".to_owned())),
                replay_gain: ReplayGain::default(),
                duration_ms: 240_000,
                start_offset_ms: 0,
            },
            60_000,
        )
        .expect("load at 60s");
    state.engine.play();

    let mut pcm = vec![0.0f32; 480 * 2];
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut pcm);
        if clock.position_ms() >= 60_000 && clock.state() == PlaybackState::Playing {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(clock.position_ms() >= 60_000);

    // Pause before performing a backward seek to 12_000 ms (< 60_000 ms origin).
    gate.set_paused(true);
    state.engine.pause();
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut pcm);
        if clock.state() == PlaybackState::Paused {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(clock.state(), PlaybackState::Paused);

    let seek_seq = gate.claim_seek();
    let ticket = gate.begin_seek(seek_seq).expect("seek ticket");
    let slice_12s = make_wav_pcm16(48_000, 300);
    let committed =
        commit_backward_transcode_reload(&mut state, &gate, ticket, &spec, slice_12s, 12_000)
            .expect("reload");
    assert!(committed);
    assert_eq!(
        state.active_stream.as_ref().map(|m| m.origin_ms),
        Some(12_000)
    );

    // Pump sink while paused: clock must jump to 12_000 ms (< old 60_000 ms origin)
    // AND remain Paused without outputting audible playback.
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut pcm);
        if clock.position_ms() == 12_000 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(clock.position_ms(), 12_000);
    assert_eq!(clock.state(), PlaybackState::Paused);
}

#[test]
fn stitched_ahead_seek_reloads_track_a_at_target_while_honoring_pause() {
    let clock = Arc::new(PlaybackClock::new());
    let logger: Arc<dyn Logger> = Arc::new(NullLogger);
    let (engine, mut sink) = AudioEngine::new(48_000, Arc::clone(&clock), logger).expect("eng");
    let gate = PlaybackGate::new();
    gate.claim_track(21);

    let wav_a = make_wav_pcm16(48_000, 600);
    let wav_b = make_wav_pcm16(48_000, 600);
    let meta_a = ActiveStreamMeta {
        server_id: ServerId::new("srv-gap").expect("server id"),
        track: sample_track(),
        track_key: 21,
        duration_ms: 600,
        origin_ms: 0,
        mode: StreamMode::Range,
    };
    let mut state = AudioEngineState {
        engine,
        active_stream: Some(meta_a.clone()),
        preloaded_stream: None,
    };

    // Withhold A's last byte until B is queued, or a fast worker can finish A
    // before the preload arrives and there is nothing to stitch.
    let (a_writer, a_stream) = StreamSource::channel(Some(wav_a.len() as u64), true);
    let (a_head, a_tail) = wav_a.split_at(wav_a.len() - 1);
    a_writer.push_chunk(a_head);
    state
        .engine
        .load(LoadTrack {
            track_key: 21,
            source: AudioSource::from_stream(a_stream, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 600,
            start_offset_ms: 0,
        })
        .expect("load A");
    state
        .engine
        .preload_next(PreloadTrack {
            track_key: 22,
            source: AudioSource::from_bytes(wav_b, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 600,
            queue_generation: 1,
        })
        .expect("preload B");
    a_writer.push_chunk(a_tail);
    a_writer.finish();
    state.engine.play();

    let mut pcm = vec![0.0f32; 480 * 2];
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut pcm);
        if sink.active_track_key() == 21 && clock.position_ms() >= 50 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let deadline = Instant::now() + TIMEOUT;
    while sink.consumed_ring_frames() + sink.buffered_frames() as u64 <= 28_800 {
        assert!(Instant::now() < deadline, "Track B never stitched");
        std::thread::sleep(Duration::from_millis(1));
    }

    // Pause while Track A is still at the DAC and Track B is stitched ahead in the worker.
    gate.set_paused(true);
    state.engine.pause();
    for _ in 0..16 {
        let _ = sink.render_pcm(&mut pcm);
    }
    assert_eq!(sink.active_track_key(), 21);
    assert_eq!(
        state.engine.seek_ms_for_track(21, 200).expect("seek"),
        SeekResult::TrackStitchedAhead
    );

    let seek_seq = gate.claim_seek();
    let ticket = gate.begin_seek(seek_seq).expect("ticket");
    let reloaded = commit_stitched_seek_reload(
        &mut state,
        &gate,
        ticket,
        LoadTrack {
            track_key: 21,
            source: AudioSource::from_bytes(wav_a, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 600,
            start_offset_ms: 200,
        },
        meta_a,
    )
    .expect("commit stitched reload");
    assert!(reloaded);

    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let _ = sink.render_pcm(&mut pcm);
        assert!(pcm.iter().all(|s| s.abs() < 1e-6));
        if sink.active_track_key() == 21 && clock.position_ms() == 200 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(sink.active_track_key(), 21);
    assert_eq!(clock.position_ms(), 200);
    assert_eq!(clock.state(), PlaybackState::Paused);
}

#[test]
fn pausing_during_initial_load_prevents_audible_blip_on_commit() {
    let clock = Arc::new(PlaybackClock::new());
    let logger: Arc<dyn Logger> = Arc::new(NullLogger);
    let (engine, mut sink) = AudioEngine::new(48_000, Arc::clone(&clock), logger).expect("eng");
    let gate = PlaybackGate::new();
    gate.claim_track(33);
    // User pauses while network negotiation is still in flight.
    gate.set_paused(true);

    let mut state = AudioEngineState {
        engine,
        active_stream: None,
        preloaded_stream: None,
    };
    let wav = make_wav_pcm16(48_000, 500);
    let meta = ActiveStreamMeta {
        server_id: ServerId::new("srv-pause").expect("server id"),
        track: sample_track(),
        track_key: 33,
        duration_ms: 500,
        origin_ms: 0,
        mode: StreamMode::Range,
    };
    let _ = commit_loaded_track_state(
        &mut state,
        &gate,
        LoadTrack {
            track_key: 33,
            source: AudioSource::from_bytes(wav, Some("wav".to_owned())),
            replay_gain: ReplayGain::default(),
            duration_ms: 500,
            start_offset_ms: 0,
        },
        meta,
    )
    .expect("commit paused load");

    let mut pcm = vec![0.0f32; 480 * 2];
    let deadline = Instant::now() + TIMEOUT;
    for rendered in 1.. {
        let _ = sink.render_pcm(&mut pcm);
        assert!(
            pcm.iter().all(|s| s.abs() < 1e-6),
            "paused load commit must produce zero audible blip"
        );
        if rendered >= 30 && sink.active_track_key() == 33 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "paused load never reached the sink"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(sink.active_track_key(), 33);
    assert_eq!(clock.state(), PlaybackState::Paused);
}
