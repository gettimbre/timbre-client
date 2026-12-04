//! Stop invalidation, stopped-clock resume, gapless promotion bookkeeping,
//! and offset-sliced backward seek reloading for `DesktopHost`.

use crate::host::DesktopHost;
use crate::playback_gate::{AudioEngineState, OffsetTranscodeSpec, PlaybackGate, SeekTicket};
use std::sync::PoisonError;
use timbre_client_kernel::{Backend, Fallible, PlaybackState, ServerId, TranscodeRequest};
use timbre_edge_audio_dsp::{AudioSource, LoadTrack};

impl DesktopHost {
    pub(crate) fn has_active_server(&self, server_id: &ServerId) -> bool {
        self.session
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|active| active.server.server_id == *server_id)
    }

    pub(crate) fn stop_playback_and_invalidate(&self) -> Fallible {
        let mut guard = self
            .audio_engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.playback_gate.on_stop();
        guard.active_stream = None;
        guard.engine.stop()
    }

    pub(crate) fn notify_gapless_promoted_impl(&self, track_key: u64) {
        let mut guard = self
            .audio_engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.playback_gate.promote_gapless(track_key);
        // Preloaded tracks always start from origin 0, so clear any stale prior
        // offset-sliced metadata belonging to the outgoing track.
        if guard
            .active_stream
            .as_ref()
            .is_some_and(|meta| meta.track_key != track_key)
        {
            guard.active_stream = None;
        }
    }

    pub(crate) fn set_stopped_clock_impl(&self, duration_ms: u64, position_ms: u64) {
        apply_stopped_clock(&self.clock, duration_ms, position_ms);
    }

    pub(crate) fn seek_ms_claimed_impl(&self, target_ms: u64, seek_seq: u64) -> Fallible {
        let Some(ticket) = self.playback_gate.begin_seek(seek_seq) else {
            return Ok(());
        };

        let reload_job = {
            let guard = self
                .audio_engine
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !self.playback_gate.can_commit_seek(ticket) {
                return Ok(());
            }
            if let Some(meta) = &guard.active_stream
                && meta.track_key == ticket.track_key
                && let Some(spec) = meta.needs_backward_reload(target_ms)
            {
                Some((meta.clone(), spec.clone()))
            } else {
                let _ = guard.engine.seek(target_ms)?;
                return Ok(());
            }
        };

        let Some((meta, spec)) = reload_job else {
            return Ok(());
        };
        let (active_server_id, backend) = self.require_online_backend()?;
        if active_server_id != meta.server_id {
            return Ok(());
        }
        let chunk = backend.stream_transcode(
            &meta.track.id,
            &TranscodeRequest {
                codec: spec.codec,
                bitrate_kbps: spec.bitrate_kbps,
                max_channels: spec.max_channels,
                max_sample_rate: spec.max_sample_rate,
                offset_ms: target_ms,
                estimate_length: false,
            },
        )?;

        let mut guard = self
            .audio_engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !self.has_active_server(&meta.server_id) {
            return Ok(());
        }
        let _ = commit_backward_transcode_reload(
            &mut guard,
            &self.playback_gate,
            ticket,
            &spec,
            chunk.data,
            chunk.actual_start_ms,
        )?;
        Ok(())
    }
}

/// Update `clock` duration and position only while stopped (never mutating active playback).
pub(crate) fn apply_stopped_clock(
    clock: &timbre_client_kernel::PlaybackClock,
    duration_ms: u64,
    position_ms: u64,
) {
    let snap = clock.snapshot();
    if snap.state != PlaybackState::Stopped {
        return;
    }
    let rate = snap.sample_rate.max(1);
    let clamped_pos = if duration_ms > 0 {
        position_ms.min(duration_ms)
    } else {
        position_ms
    };
    let pos_samples =
        u64::try_from((u128::from(clamped_pos) * u128::from(rate)) / 1_000).unwrap_or(u64::MAX);
    let _ = clock.set_track_at(duration_ms, rate, pos_samples);
}

/// Commit a reloaded offset-sliced transcode slice under `AudioEngineState`'s
/// lock while preserving current play/pause state and rejecting stale tickets.
pub(crate) fn commit_backward_transcode_reload(
    state: &mut AudioEngineState,
    gate: &PlaybackGate,
    ticket: SeekTicket,
    spec: &OffsetTranscodeSpec,
    data: Vec<u8>,
    actual_start_ms: u64,
) -> Fallible<bool> {
    if !gate.can_commit_seek(ticket) {
        return Ok(false);
    }
    let Some(active) = state.active_stream.as_mut() else {
        return Ok(false);
    };
    if active.track_key != ticket.track_key {
        return Ok(false);
    }
    // `load_at_origin` keeps `SharedControl::playing` untouched, so a paused
    // stream stays paused at `actual_start_ms` and a playing stream resumes.
    let _ = state.engine.load_at_origin(
        LoadTrack {
            track_key: active.track_key,
            source: AudioSource::from_bytes(data, Some(spec.container.clone())),
            replay_gain: active.track.replay_gain,
            duration_ms: active.duration_ms,
            start_offset_ms: 0,
        },
        actual_start_ms,
    )?;
    active.origin_ms = actual_start_ms;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::{apply_stopped_clock, commit_backward_transcode_reload};
    use crate::playback_gate::{
        ActiveStreamMeta, AudioEngineState, OffsetTranscodeSpec, PlaybackGate,
    };
    use std::sync::Arc;
    use std::time::Duration;
    use timbre_client_kernel::{
        AlbumId, AudioDsp, Level, LogEvent, Logger, PlaybackClock, PlaybackState, ReplayGain,
        ServerId, Track, TrackId, TranscodeCodec, Value,
    };
    use timbre_edge_audio_dsp::{AudioEngine, AudioSource, LoadTrack};

    struct NullLogger;
    impl Logger for NullLogger {
        fn enabled(&self, _: Level, _: LogEvent) -> bool {
            false
        }

        fn emit(&self, _: Level, _: LogEvent, _: &[(&str, Value<'_>)]) {}
    }

    fn make_wav_pcm16(sample_rate: u32, duration_ms: u64) -> Vec<u8> {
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

    fn sample_track() -> Track {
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
                transcode: Some(spec.clone()),
            }),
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
        for _ in 0..80 {
            let _ = sink.render_pcm(&mut pcm);
            if clock.position_ms() >= 60_000 && clock.state() == PlaybackState::Playing {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(clock.position_ms() >= 60_000);

        // Pause before performing a backward seek to 12_000 ms (< 60_000 ms origin).
        state.engine.pause();
        for _ in 0..20 {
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
        for _ in 0..80 {
            let _ = sink.render_pcm(&mut pcm);
            if clock.position_ms() == 12_000 {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(clock.position_ms(), 12_000);
        assert_eq!(clock.state(), PlaybackState::Paused);
    }
}
