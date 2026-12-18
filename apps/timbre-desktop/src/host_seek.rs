//! Stop invalidation, stopped-clock resume, gapless promotion bookkeeping,
//! T-2s stitched-track seek reloading, and offset-sliced backward seek reloading.

use crate::host::DesktopHost;
use crate::playback_gate::{
    ActiveStreamMeta, AudioEngineState, OffsetTranscodeSpec, PlaybackGate, SeekTicket,
};
use std::sync::PoisonError;
use timbre_client_kernel::{Backend, Fallible, PlaybackState, ServerId, TranscodeRequest};
use timbre_edge_audio_dsp::{AudioSource, LoadTrack, SeekResult};

enum SeekReloadAction {
    BackwardTranscode(ActiveStreamMeta, OffsetTranscodeSpec),
    TimedReload(ActiveStreamMeta),
    StitchedAhead(ActiveStreamMeta),
}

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
        if let Some(prev) = guard.active_stream.take() {
            prev.cancel_background_stream();
        }
        if let Some(prev) = guard.preloaded_stream.take() {
            prev.cancel_background_stream();
        }
        guard.engine.stop()
    }

    pub(crate) fn notify_gapless_promoted_impl(&self, track_key: u64) {
        let mut guard = self
            .audio_engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.playback_gate.promote_gapless(track_key);
        if guard
            .preloaded_stream
            .as_ref()
            .is_some_and(|meta| meta.track_key == track_key)
        {
            if let Some(prev) = guard.active_stream.take() {
                prev.cancel_background_stream();
            }
            guard.active_stream = guard.preloaded_stream.take();
        } else if guard
            .active_stream
            .as_ref()
            .is_some_and(|meta| meta.track_key != track_key)
            && let Some(prev) = guard.active_stream.take()
        {
            prev.cancel_background_stream();
        }
    }

    pub(crate) fn set_stopped_clock_impl(&self, duration_ms: u64, position_ms: u64) {
        apply_stopped_clock(&self.clock, duration_ms, position_ms);
    }

    fn plan_seek_reload(
        &self,
        ticket: SeekTicket,
        target_ms: u64,
    ) -> Fallible<Option<SeekReloadAction>> {
        let (backward_reload, seek_handle) = {
            let guard = self
                .audio_engine
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !self.playback_gate.can_commit_seek(ticket) {
                return Ok(None);
            }
            if let Some(meta) = &guard.active_stream
                && meta.track_key == ticket.track_key
            {
                if meta.is_timed() {
                    // Cancel the active timed stream promptly before opening a new slice.
                    meta.cancel_background_stream();
                    (Some(SeekReloadAction::TimedReload(meta.clone())), None)
                } else if let Some(spec) = meta.needs_backward_reload(target_ms) {
                    (
                        Some(SeekReloadAction::BackwardTranscode(
                            meta.clone(),
                            spec.clone(),
                        )),
                        None,
                    )
                } else {
                    (None, Some(guard.engine.seek_handle()))
                }
            } else {
                (None, Some(guard.engine.seek_handle()))
            }
        };

        if let Some(action) = backward_reload {
            return Ok(Some(action));
        }
        let Some(handle) = seek_handle else {
            return Ok(None);
        };
        // Execute track-scoped seek outside `audio_engine` mutex so UI
        // event polling, play/pause, volume, and stop never stall on HTTP seeks.
        match handle.seek_ms_for_track(ticket.track_key, target_ms)? {
            SeekResult::Applied(_) => Ok(None),
            SeekResult::TrackStitchedAhead => {
                let guard = self
                    .audio_engine
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if !self.playback_gate.can_commit_seek(ticket) {
                    return Ok(None);
                }
                Ok(guard
                    .active_stream
                    .as_ref()
                    .filter(|meta| meta.track_key == ticket.track_key)
                    .cloned()
                    .map(SeekReloadAction::StitchedAhead))
            }
        }
    }

    pub(crate) fn seek_ms_claimed_impl(&self, target_ms: u64, seek_seq: u64) -> Fallible {
        let Some(ticket) = self.playback_gate.begin_seek(seek_seq) else {
            return Ok(());
        };
        let Some(action) = self.plan_seek_reload(ticket, target_ms)? else {
            return Ok(());
        };
        match action {
            SeekReloadAction::BackwardTranscode(meta, spec) => {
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
            }
            SeekReloadAction::TimedReload(meta) => {
                let (active_server_id, backend) = self.require_online_backend()?;
                if active_server_id != meta.server_id {
                    return Ok(());
                }
                let (request, new_meta) = crate::host_stream_remote::open_timed_track_source(
                    &meta.server_id,
                    &backend,
                    &meta.track,
                    ticket.track_key,
                    target_ms,
                )?;
                let mut guard = self
                    .audio_engine
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if !self.has_active_server(&meta.server_id) {
                    new_meta.cancel_background_stream();
                    return Ok(());
                }
                let _ = commit_stitched_seek_reload(
                    &mut guard,
                    &self.playback_gate,
                    ticket,
                    request,
                    new_meta,
                )?;
            }
            SeekReloadAction::StitchedAhead(meta) => {
                // Decoder already stitched Track B ahead in the 2 s ring while Track A is
                // still audible at the DAC: reload Track A at `target_ms` without unpausing.
                let (active_server_id, backend_opt) = self.active_backend()?;
                if active_server_id != meta.server_id {
                    return Ok(());
                }
                let (request, new_meta) = self.open_track_source(
                    &meta.server_id,
                    backend_opt,
                    &meta.track,
                    ticket.track_key,
                    target_ms,
                )?;
                let mut guard = self
                    .audio_engine
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if !self.has_active_server(&meta.server_id) {
                    new_meta.cancel_background_stream();
                    return Ok(());
                }
                let _ = commit_stitched_seek_reload(
                    &mut guard,
                    &self.playback_gate,
                    ticket,
                    request,
                    new_meta,
                )?;
            }
        }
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
    if gate.is_paused() {
        state.engine.pause();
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
    if let Some(prev) = state.preloaded_stream.take() {
        prev.cancel_background_stream();
    }
    Ok(true)
}

/// Commit a reloaded active track after `seek_ms_for_track` reported that the
/// decoder had already stitched past `ticket.track_key`, or after reloading a
/// non-seekable `Timed` stream at `target_ms`, honoring paused state.
pub(crate) fn commit_stitched_seek_reload(
    state: &mut AudioEngineState,
    gate: &PlaybackGate,
    ticket: SeekTicket,
    request: LoadTrack,
    new_meta: ActiveStreamMeta,
) -> Fallible<bool> {
    if !gate.can_commit_seek(ticket) || new_meta.track_key != ticket.track_key {
        new_meta.cancel_background_stream();
        return Ok(false);
    }
    if gate.is_paused() {
        state.engine.pause();
    }
    let _ = state.engine.load_at_origin(request, new_meta.origin_ms)?;
    if let Some(prev) = state.active_stream.replace(new_meta) {
        prev.cancel_background_stream();
    }
    if let Some(prev) = state.preloaded_stream.take() {
        prev.cancel_background_stream();
    }
    Ok(true)
}

#[cfg(test)]
#[path = "host_seek_tests.rs"]
pub(crate) mod tests;
