//! Stream negotiation, track loading, T-15s gapless preload, and Opus 160 fallback splice.

use crate::host::DesktopHost;
use crate::playback_gate::{
    ActiveStreamMeta, AudioEngineState, LoadTicket, OffsetTranscodeSpec, PlaybackGate, StreamMode,
};
use crate::range_source::HttpRangeMediaSource;
use std::sync::{Arc, PoisonError};
use timbre_backend_api::TimbreApiBackend;
use timbre_client_kernel::{
    Backend, CacheStore, ClientMediaCaps, Fallible, ServerId, StreamDecision, Track,
    TranscodeCodec, TranscodeRequest,
};
use timbre_edge_audio_dsp::{AudioSource, FallbackSplice, LoadTrack, PreloadTrack};
use timbre_ui_gpui::host::{AppHost, PlayTrackOutcome};

fn desktop_media_caps() -> ClientMediaCaps {
    ClientMediaCaps {
        direct_play_codecs: vec![
            "flac".to_owned(),
            "alac".to_owned(),
            "pcm".to_owned(),
            "mp3".to_owned(),
            "aac".to_owned(),
            "vorbis".to_owned(),
            "opus".to_owned(),
        ],
        transcode_targets: vec![
            TranscodeCodec::Opus,
            TranscodeCodec::Aac,
            TranscodeCodec::Mp3,
        ],
        max_bitrate_kbps: None,
        max_channels: None,
        max_sample_rate: None,
    }
}

impl DesktopHost {
    pub(crate) fn open_track_source(
        &self,
        server_id: &ServerId,
        backend_opt: Option<Arc<TimbreApiBackend>>,
        track: &Track,
        track_key: u64,
        start_offset_ms: u64,
    ) -> Fallible<(LoadTrack, ActiveStreamMeta)> {
        if let Some(bytes) = self.storage.read_offline_blob(server_id, &track.id)? {
            return Ok((
                LoadTrack {
                    track_key,
                    source: AudioSource::from_bytes(bytes, track.codec.clone()),
                    replay_gain: track.replay_gain,
                    duration_ms: track.duration_ms,
                    start_offset_ms,
                },
                ActiveStreamMeta {
                    server_id: server_id.clone(),
                    track: track.clone(),
                    track_key,
                    duration_ms: track.duration_ms,
                    origin_ms: 0,
                    mode: StreamMode::Range,
                },
            ));
        }

        let backend = backend_opt.ok_or_else(crate::events::failures::offline_only)?;
        if track.id.is_remote() {
            return self.open_remote_track_source(
                server_id,
                backend,
                track,
                track_key,
                start_offset_ms,
            );
        }
        match backend.stream_decision(&track.id, &desktop_media_caps())? {
            StreamDecision::Direct { source } => {
                let media = HttpRangeMediaSource::new(
                    backend,
                    track.id.clone(),
                    source.size,
                    Arc::clone(&self.logger),
                );
                let duration_ms = track.duration_ms.max(source.duration_ms);
                Ok((
                    LoadTrack {
                        track_key,
                        source: AudioSource::from_random_access(media, Some(source.container)),
                        replay_gain: track.replay_gain,
                        duration_ms,
                        start_offset_ms,
                    },
                    ActiveStreamMeta {
                        server_id: server_id.clone(),
                        track: track.clone(),
                        track_key,
                        duration_ms,
                        origin_ms: 0,
                        mode: StreamMode::Range,
                    },
                ))
            }
            StreamDecision::Transcode { target, source, .. } => {
                let spec = OffsetTranscodeSpec {
                    codec: target.codec,
                    container: target.container.clone(),
                    bitrate_kbps: Some(target.bitrate_kbps),
                    max_channels: Some(target.channels),
                    max_sample_rate: Some(target.sample_rate),
                };
                let chunk = backend.stream_transcode(
                    &track.id,
                    &TranscodeRequest {
                        codec: spec.codec,
                        bitrate_kbps: spec.bitrate_kbps,
                        max_channels: spec.max_channels,
                        max_sample_rate: spec.max_sample_rate,
                        offset_ms: start_offset_ms,
                        estimate_length: false,
                    },
                )?;
                let duration_ms = track.duration_ms.max(source.duration_ms);
                Ok((
                    LoadTrack {
                        track_key,
                        source: AudioSource::from_bytes(chunk.data, Some(target.container)),
                        replay_gain: track.replay_gain,
                        duration_ms,
                        start_offset_ms: 0,
                    },
                    ActiveStreamMeta {
                        server_id: server_id.clone(),
                        track: track.clone(),
                        track_key,
                        duration_ms,
                        origin_ms: chunk.actual_start_ms,
                        mode: StreamMode::OffsetTranscode(spec),
                    },
                ))
            }
        }
    }

    pub(crate) fn play_track_impl(
        &self,
        track: &Track,
        track_key: u64,
        start_offset_ms: u64,
    ) -> Fallible<PlayTrackOutcome> {
        let Some(ticket) = self.playback_gate.begin_load(track_key) else {
            return Ok(PlayTrackOutcome::Superseded);
        };
        if self.active_output_device().is_none() {
            // Reopen the OS default audio device on this background thread if the sink
            // was parked after a disconnect or headless launch.
            self.output_link.reopen_if_parked();
        }
        let (server_id, backend_opt) = self.active_backend()?;
        let (request, meta) =
            self.open_track_source(&server_id, backend_opt, track, track_key, start_offset_ms)?;
        self.commit_loaded_track(ticket, request, meta)
    }

    fn commit_loaded_track(
        &self,
        ticket: LoadTicket,
        request: LoadTrack,
        meta: ActiveStreamMeta,
    ) -> Fallible<PlayTrackOutcome> {
        let mut guard = self
            .audio_engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !self.playback_gate.can_commit_load(ticket) || !self.has_active_server(&meta.server_id) {
            meta.cancel_background_stream();
            return Ok(PlayTrackOutcome::Superseded);
        }
        let gen_id = commit_loaded_track_state(&mut guard, &self.playback_gate, request, meta)?;
        Ok(PlayTrackOutcome::Started { generation: gen_id })
    }

    fn commit_preloaded_track(&self, request: PreloadTrack, meta: ActiveStreamMeta) -> Fallible {
        let mut guard = self
            .audio_engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if guard.engine.preload_next_checked(request)? {
            if let Some(prev) = guard.preloaded_stream.replace(meta) {
                prev.cancel_background_stream();
            }
        } else {
            meta.cancel_background_stream();
        }
        Ok(())
    }

    pub(crate) fn preload_next_impl(
        &self,
        track: &Track,
        track_key: u64,
        queue_generation: u64,
    ) -> Fallible {
        let (server_id, backend_opt) = self.active_backend()?;
        if let Some(bytes) = self.storage.read_offline_blob(&server_id, &track.id)? {
            return self.commit_preloaded_track(
                PreloadTrack {
                    track_key,
                    source: AudioSource::from_bytes(bytes, track.codec.clone()),
                    replay_gain: track.replay_gain,
                    duration_ms: track.duration_ms,
                    queue_generation,
                },
                ActiveStreamMeta {
                    server_id,
                    track: track.clone(),
                    track_key,
                    duration_ms: track.duration_ms,
                    origin_ms: 0,
                    mode: StreamMode::Range,
                },
            );
        }

        let Some(backend) = backend_opt else {
            return Ok(());
        };
        if track.id.is_remote() {
            let (req, meta) = self.open_remote_preload_source(
                &server_id,
                backend,
                track,
                track_key,
                queue_generation,
            )?;
            return self.commit_preloaded_track(req, meta);
        }
        match backend.stream_decision(&track.id, &desktop_media_caps())? {
            StreamDecision::Direct { source } => {
                let media = HttpRangeMediaSource::new(
                    backend,
                    track.id.clone(),
                    source.size,
                    Arc::clone(&self.logger),
                );
                let duration_ms = track.duration_ms.max(source.duration_ms);
                self.commit_preloaded_track(
                    PreloadTrack {
                        track_key,
                        source: AudioSource::from_random_access(media, Some(source.container)),
                        replay_gain: track.replay_gain,
                        duration_ms,
                        queue_generation,
                    },
                    ActiveStreamMeta {
                        server_id,
                        track: track.clone(),
                        track_key,
                        duration_ms,
                        origin_ms: 0,
                        mode: StreamMode::Range,
                    },
                )
            }
            StreamDecision::Transcode { target, source, .. } => {
                let spec = OffsetTranscodeSpec {
                    codec: target.codec,
                    container: target.container.clone(),
                    bitrate_kbps: Some(target.bitrate_kbps),
                    max_channels: Some(target.channels),
                    max_sample_rate: Some(target.sample_rate),
                };
                let chunk = backend.stream_transcode(
                    &track.id,
                    &TranscodeRequest {
                        codec: spec.codec,
                        bitrate_kbps: spec.bitrate_kbps,
                        max_channels: spec.max_channels,
                        max_sample_rate: spec.max_sample_rate,
                        offset_ms: 0,
                        estimate_length: false,
                    },
                )?;
                let duration_ms = track.duration_ms.max(source.duration_ms);
                self.commit_preloaded_track(
                    PreloadTrack {
                        track_key,
                        source: AudioSource::from_bytes(chunk.data, Some(target.container)),
                        replay_gain: track.replay_gain,
                        duration_ms,
                        queue_generation,
                    },
                    ActiveStreamMeta {
                        server_id,
                        track: track.clone(),
                        track_key,
                        duration_ms,
                        origin_ms: chunk.actual_start_ms,
                        mode: StreamMode::OffsetTranscode(spec),
                    },
                )
            }
        }
    }

    pub(crate) fn splice_opus_fallback_impl(
        &self,
        track: &Track,
        track_key: u64,
        target_ms: u64,
    ) -> Fallible {
        if track.id.is_remote() || !self.playback_gate.is_track_active(track_key) {
            return Ok(());
        }
        let (server_id, backend) = self.require_online_backend()?;
        let spec = OffsetTranscodeSpec {
            codec: TranscodeCodec::Opus,
            container: "ogg".to_owned(),
            bitrate_kbps: Some(160),
            max_channels: Some(2),
            max_sample_rate: Some(48_000),
        };
        let chunk = backend.stream_transcode(
            &track.id,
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
        if !self.playback_gate.is_track_active(track_key) || !self.has_active_server(&server_id) {
            return Ok(());
        }
        guard.engine.splice_fallback(FallbackSplice {
            track_key,
            source: AudioSource::from_bytes(chunk.data, Some(spec.container.clone())),
            actual_start_ms: chunk.actual_start_ms,
            replay_gain: track.replay_gain,
            duration_ms: track.duration_ms,
        })?;
        if let Some(prev) = guard.active_stream.replace(ActiveStreamMeta {
            server_id,
            track: track.clone(),
            track_key,
            duration_ms: track.duration_ms,
            origin_ms: chunk.actual_start_ms,
            mode: StreamMode::OffsetTranscode(spec),
        }) {
            prev.cancel_background_stream();
        }
        Ok(())
    }
}

/// Commit a loaded track into [`AudioEngineState`], honoring a pause requested
/// while the track was loading so no audible blip occurs.
pub(crate) fn commit_loaded_track_state(
    state: &mut AudioEngineState,
    gate: &PlaybackGate,
    request: LoadTrack,
    meta: ActiveStreamMeta,
) -> Fallible<u64> {
    let paused = gate.is_paused();
    if paused {
        state.engine.pause();
    }
    let gen_id = state.engine.load_at_origin(request, meta.origin_ms)?;
    if let Some(prev) = state.active_stream.replace(meta) {
        prev.cancel_background_stream();
    }
    if let Some(prev) = state.preloaded_stream.take() {
        prev.cancel_background_stream();
    }
    if !paused {
        state.engine.play();
    }
    Ok(gen_id)
}
