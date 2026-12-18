//! Remote provider audio stream routing (`Bytes`, `Timed`, and `ClientDrm`)
//! with bounded incremental chunk delivery and prompt cancellation.

use crate::host::DesktopHost;
use crate::playback_gate::{ActiveStreamMeta, StreamMode};
use crate::range_source::HttpRangeMediaSource;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use timbre_backend_api::TimbreApiBackend;
use timbre_client_kernel::{
    Backend, CacheStore, ClientFailure, Delivery, Fallible, RecoveryKind, ServerId, StreamHead,
    Track, server_code,
};
use timbre_edge_audio_dsp::{
    AudioSource, DEFAULT_STREAM_BUFFER_BYTES, LoadTrack, PreloadTrack, StreamSource, StreamWriter,
};
use timbre_edge_http::StreamConsumer;

/// Fallback sources the server named for the last few opened track keys, so a
/// gapless-promoted preload still reports where it plays from.
#[derive(Default)]
pub(crate) struct PlaybackSources(Mutex<VecDeque<(u64, String)>>);

impl PlaybackSources {
    const KEEP: usize = 4;

    fn record(&self, track_key: u64, source: Option<String>) {
        let mut slots = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        slots.retain(|(key, _)| *key != track_key);
        if let Some(source) = source {
            if slots.len() >= Self::KEEP {
                slots.pop_front();
            }
            slots.push_back((track_key, source));
        }
    }

    pub(crate) fn get(&self, track_key: u64) -> Option<String> {
        let slots = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        slots
            .iter()
            .find(|(key, _)| *key == track_key)
            .map(|(_, source)| source.clone())
    }
}

struct StreamWriterConsumer {
    writer: StreamWriter,
    cancel: Arc<AtomicBool>,
}

impl StreamConsumer for StreamWriterConsumer {
    fn on_chunk(&mut self, chunk: &[u8]) -> bool {
        self.writer
            .push_chunk_blocking(chunk, || self.cancel.load(Ordering::Acquire))
    }

    fn on_eof(&mut self) {
        self.writer.finish();
    }

    fn on_error(&mut self, message: String) {
        self.writer.fail(message);
    }
}

/// Map a server `Content-Type` header into an `audio_dsp` container hint.
pub(crate) fn container_hint_from_mime(mime: &str) -> Option<String> {
    let base = mime.split(';').next().unwrap_or(mime).trim();
    let hint = match base.to_ascii_lowercase().as_str() {
        "audio/webm" | "video/webm" => "webm",
        "audio/x-matroska" | "audio/matroska" | "video/x-matroska" => "mkv",
        "audio/ogg" | "application/ogg" | "audio/opus" => "ogg",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/mp4" | "audio/m4a" | "audio/x-m4a" => "m4a",
        "audio/aac" | "audio/aacp" => "aac",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/aiff" | "audio/x-aiff" => "aiff",
        _ => return None,
    };
    Some(hint.to_owned())
}

fn client_drm_failure() -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            timbre_backend_api::failures::CLIENT_DRM,
            RecoveryKind::ClientDrm,
            "This track requires client-side DRM playback, which is not supported.",
        )
        .with_http_status(409)
        .with_server_code(server_code::STREAM_CLIENT_DRM),
    )
}

impl DesktopHost {
    fn known_remote_delivery(&self, server_id: &ServerId, track: &Track) -> Option<Delivery> {
        let entity = self
            .storage
            .federated_entity(server_id, track.id.as_str())
            .ok()
            .flatten()?;
        entity
            .sources
            .iter()
            .filter(|link| link.is_strong())
            .max_by_key(|link| link.delivery.rank(link.source == "local"))
            .map(|link| link.delivery)
    }

    /// Open a remote provider track directly by delivery class without an extra
    /// `/decision` round-trip (`Bytes` -> Range, `Timed` -> bounded stream, `ClientDrm` -> 409).
    pub(crate) fn open_remote_track_source(
        &self,
        server_id: &ServerId,
        backend: Arc<TimbreApiBackend>,
        track: &Track,
        track_key: u64,
        start_offset_ms: u64,
    ) -> Fallible<(LoadTrack, ActiveStreamMeta)> {
        match self.known_remote_delivery(server_id, track) {
            Some(Delivery::ClientDrm) => return Err(client_drm_failure()),
            Some(Delivery::Timed) => {
                return self.open_timed_recorded(
                    server_id,
                    &backend,
                    track,
                    track_key,
                    start_offset_ms,
                );
            }
            Some(Delivery::Bytes) | None => {}
        }

        match backend.stream_head(&track.id)? {
            StreamHead::Bytes {
                total_size,
                content_type,
                playback_source,
                ..
            } => {
                self.playback_sources.record(track_key, playback_source);
                let media = HttpRangeMediaSource::new(
                    backend,
                    track.id.clone(),
                    total_size,
                    Arc::clone(&self.logger),
                );
                let hint =
                    container_hint_from_mime(&content_type).or_else(|| track.container.clone());
                Ok((
                    LoadTrack {
                        track_key,
                        source: AudioSource::from_random_access(media, hint),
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
                ))
            }
            StreamHead::Timed { .. } => {
                self.open_timed_recorded(server_id, &backend, track, track_key, start_offset_ms)
            }
        }
    }

    fn open_timed_recorded(
        &self,
        server_id: &ServerId,
        backend: &TimbreApiBackend,
        track: &Track,
        track_key: u64,
        start_offset_ms: u64,
    ) -> Fallible<(LoadTrack, ActiveStreamMeta)> {
        let (load, meta, source) =
            open_timed_with_source(server_id, backend, track, track_key, start_offset_ms)?;
        self.playback_sources.record(track_key, source);
        Ok((load, meta))
    }

    /// Preload the next remote track cleanly for gapless transitions.
    pub(crate) fn open_remote_preload_source(
        &self,
        server_id: &ServerId,
        backend: Arc<TimbreApiBackend>,
        track: &Track,
        track_key: u64,
        queue_generation: u64,
    ) -> Fallible<(PreloadTrack, ActiveStreamMeta)> {
        let (load, meta) =
            self.open_remote_track_source(server_id, backend, track, track_key, 0)?;
        Ok((
            PreloadTrack {
                track_key: load.track_key,
                source: load.source,
                replay_gain: load.replay_gain,
                duration_ms: load.duration_ms,
                queue_generation,
            },
            meta,
        ))
    }
}

/// Open an incremental bounded `Timed` stream at `start_offset_ms`, returning
/// immediately once response headers (`X-Timbre-Start-Ms`, `Content-Type`) arrive.
pub(crate) fn open_timed_track_source(
    server_id: &ServerId,
    backend: &TimbreApiBackend,
    track: &Track,
    track_key: u64,
    start_offset_ms: u64,
) -> Fallible<(LoadTrack, ActiveStreamMeta)> {
    open_timed_with_source(server_id, backend, track, track_key, start_offset_ms)
        .map(|(load, meta, _)| (load, meta))
}

fn open_timed_with_source(
    server_id: &ServerId,
    backend: &TimbreApiBackend,
    track: &Track,
    track_key: u64,
    start_offset_ms: u64,
) -> Fallible<(LoadTrack, ActiveStreamMeta, Option<String>)> {
    let (writer, stream_source) = StreamSource::bounded_channel(None, DEFAULT_STREAM_BUFFER_BYTES);
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_check = Arc::clone(&cancel);
    let consumer = Box::new(StreamWriterConsumer {
        writer,
        cancel: Arc::clone(&cancel),
    });
    let opened = backend.open_stream_timed(
        &track.id,
        start_offset_ms,
        Arc::new(move || cancel_check.load(Ordering::Acquire)),
        consumer,
    )?;
    let hint = opened
        .container
        .or_else(|| container_hint_from_mime(&opened.content_type))
        .or_else(|| track.container.clone());
    // Catalog items can come without a length; the opened source knows it.
    let duration_ms = if track.duration_ms > 0 {
        track.duration_ms
    } else {
        opened.duration_ms.unwrap_or(0)
    };
    Ok((
        LoadTrack {
            track_key,
            source: AudioSource::from_stream(stream_source, hint),
            replay_gain: track.replay_gain,
            duration_ms,
            start_offset_ms,
        },
        ActiveStreamMeta {
            server_id: server_id.clone(),
            track: track.clone(),
            track_key,
            duration_ms,
            origin_ms: opened.actual_start_ms,
            mode: StreamMode::Timed { cancel },
        },
        opened.playback_source,
    ))
}
