//! Monotonic playback/seek gate and active offset-sliced stream metadata.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use timbre_client_kernel::{ServerId, Track, TranscodeCodec};
use timbre_edge_audio_dsp::AudioEngine;

/// Ticket proving a `play_track` request was current when it began network I/O.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LoadTicket {
    pub(crate) track_key: u64,
    pub(crate) stop_epoch: u64,
}

/// Ticket proving a `seek_ms` request was latest-wins when it began network I/O.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SeekTicket {
    pub(crate) track_key: u64,
    pub(crate) stop_epoch: u64,
    pub(crate) seek_seq: u64,
}

#[derive(Default)]
struct GateInner {
    high_water_key: u64,
    desired_key: Option<u64>,
    stop_epoch: u64,
    seek_seq: u64,
}

/// Monotonic playback and seek gate eliminating track-key races, check-then-lock
/// TOCTOU windows, and audio resurrection after `stop()` or `logout()`.
#[derive(Default)]
pub(crate) struct PlaybackGate {
    inner: Mutex<GateInner>,
    desired_paused: AtomicBool,
}

impl PlaybackGate {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Record explicit user play/pause intent so a track finishing async load
    /// honors a pause pressed while buffering without producing an audible blip.
    pub(crate) fn set_paused(&self, paused: bool) {
        self.desired_paused.store(paused, Ordering::Release);
    }

    /// Whether the user requested playback to stay paused.
    pub(crate) fn is_paused(&self) -> bool {
        self.desired_paused.load(Ordering::Acquire)
    }

    /// Claim `track_key` synchronously on the UI thread before spawning async
    /// stream negotiation. Stale keys below `high_water_key` are ignored.
    pub(crate) fn claim_track(&self, track_key: u64) {
        let mut g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if track_key > g.high_water_key {
            g.high_water_key = track_key;
            g.desired_key = Some(track_key);
            g.seek_seq = g.seek_seq.saturating_add(1);
            self.desired_paused.store(false, Ordering::Release);
        }
    }

    /// Record that a gapless preloaded track promoted seamlessly to `track_key`.
    pub(crate) fn promote_gapless(&self, track_key: u64) {
        let mut g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if track_key >= g.high_water_key {
            g.high_water_key = track_key;
            g.desired_key = Some(track_key);
        }
    }

    /// Validate or monotonically claim `track_key` at the start of `play_track`.
    /// Returns `None` if a newer track or `stop()`/`logout()` already superseded it.
    pub(crate) fn begin_load(&self, track_key: u64) -> Option<LoadTicket> {
        let mut g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if g.desired_key == Some(track_key) {
            return Some(LoadTicket {
                track_key,
                stop_epoch: g.stop_epoch,
            });
        }
        if track_key > g.high_water_key {
            g.high_water_key = track_key;
            g.desired_key = Some(track_key);
            g.seek_seq = g.seek_seq.saturating_add(1);
            self.desired_paused.store(false, Ordering::Release);
            return Some(LoadTicket {
                track_key,
                stop_epoch: g.stop_epoch,
            });
        }
        None
    }

    /// Re-verify inside `audio_engine.lock()` that `ticket` is still active and
    /// was not invalidated by a newer track selection, `stop()`, or `logout()`.
    pub(crate) fn can_commit_load(&self, ticket: LoadTicket) -> bool {
        let g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        g.desired_key == Some(ticket.track_key) && g.stop_epoch == ticket.stop_epoch
    }

    /// Check whether `track_key` is still the active desired track (for fallback splices).
    pub(crate) fn is_track_active(&self, track_key: u64) -> bool {
        let g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        g.desired_key == Some(track_key)
    }

    /// Invalidate all in-flight track loads and seeks on `stop()` or `logout()`.
    pub(crate) fn on_stop(&self) {
        let mut g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        g.desired_key = None;
        g.stop_epoch = g.stop_epoch.saturating_add(1);
        g.seek_seq = g.seek_seq.saturating_add(1);
        self.desired_paused.store(false, Ordering::Release);
    }

    /// Claim a monotonic latest-wins seek sequence synchronously on the UI thread.
    pub(crate) fn claim_seek(&self) -> u64 {
        let mut g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        g.seek_seq = g.seek_seq.saturating_add(1);
        g.seek_seq
    }

    /// Capture a [`SeekTicket`] if `seek_seq` is still latest and a track is active.
    pub(crate) fn begin_seek(&self, seek_seq: u64) -> Option<SeekTicket> {
        let g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if g.seek_seq != seek_seq {
            return None;
        }
        let track_key = g.desired_key?;
        Some(SeekTicket {
            track_key,
            stop_epoch: g.stop_epoch,
            seek_seq,
        })
    }

    /// Re-verify inside `audio_engine.lock()` that `ticket` is still the latest
    /// seek on the same track and stop epoch.
    pub(crate) fn can_commit_seek(&self, ticket: SeekTicket) -> bool {
        let g = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        g.seek_seq == ticket.seek_seq
            && g.desired_key == Some(ticket.track_key)
            && g.stop_epoch == ticket.stop_epoch
    }
}

/// Server transcode profile needed to re-fetch an earlier slice on backward seek.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OffsetTranscodeSpec {
    pub(crate) codec: TranscodeCodec,
    pub(crate) container: String,
    pub(crate) bitrate_kbps: Option<u32>,
    pub(crate) max_channels: Option<u8>,
    pub(crate) max_sample_rate: Option<u32>,
}

/// Transport mode backing the currently loaded audio stream.
#[derive(Clone, Debug)]
pub(crate) enum StreamMode {
    /// Random-access local file, offline blob, or HTTP `Range` stream.
    Range,
    /// Offset-sliced buffered transcode (reload server slice when seeking before `origin_ms`).
    OffsetTranscode(OffsetTranscodeSpec),
    /// Non-seekable server-timed stream (`X-Timbre-Start-Ms`); any seek cancels and reloads.
    Timed { cancel: Arc<AtomicBool> },
}

/// Active stream metadata stored alongside [`AudioEngine`] under one lock.
#[derive(Clone, Debug)]
pub(crate) struct ActiveStreamMeta {
    pub(crate) server_id: ServerId,
    pub(crate) track: Track,
    pub(crate) track_key: u64,
    pub(crate) duration_ms: u64,
    pub(crate) origin_ms: u64,
    pub(crate) mode: StreamMode,
}

impl ActiveStreamMeta {
    /// Cancel any background incremental HTTP body pump backing this stream.
    pub(crate) fn cancel_background_stream(&self) {
        if let StreamMode::Timed { cancel } = &self.mode {
            cancel.store(true, Ordering::Release);
        }
    }

    /// Whether this stream is a non-seekable server-timed stream whose seeks
    /// must cancel the active HTTP body and reload at `target_ms`.
    pub(crate) const fn is_timed(&self) -> bool {
        matches!(self.mode, StreamMode::Timed { .. })
    }

    /// Returns the transcode profile if seeking to `target_ms` falls before this
    /// offset-sliced stream's `origin_ms` and requires a fresh server transcode.
    pub(crate) fn needs_backward_reload(&self, target_ms: u64) -> Option<&OffsetTranscodeSpec> {
        let StreamMode::OffsetTranscode(spec) = &self.mode else {
            return None;
        };
        (target_ms < self.origin_ms).then_some(spec)
    }
}

/// Audio engine paired with active stream metadata so load, splice, seek, and
/// stop transitions update both atomically under one mutex.
pub(crate) struct AudioEngineState {
    pub(crate) engine: AudioEngine,
    pub(crate) active_stream: Option<ActiveStreamMeta>,
    pub(crate) preloaded_stream: Option<ActiveStreamMeta>,
}

#[cfg(test)]
mod tests {
    use super::{ActiveStreamMeta, OffsetTranscodeSpec, PlaybackGate, StreamMode};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use timbre_client_kernel::{AlbumId, ReplayGain, ServerId, Track, TrackId, TranscodeCodec};

    fn sample_track() -> Track {
        Track {
            id: TrackId::new("trk-1").expect("track id"),
            title: "Track".to_owned(),
            sort_name: None,
            album_id: AlbumId::new("alb-1").expect("album id"),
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
            size: 10_000_000,
            bitrate_kbps: Some(160),
            sample_rate: Some(48_000),
            channels: Some(2),
            bit_depth: None,
            suffix: "ogg".to_owned(),
            container: Some("ogg".to_owned()),
            codec: Some("opus".to_owned()),
            validator: None,
            created_at_ms: 0,
        }
    }

    #[test]
    fn monotonic_gate_rejects_out_of_order_loads_and_stop_resurrection() {
        let gate = PlaybackGate::new();

        // UI claims Track 2 then rapidly claims Track 3 before background tasks run.
        gate.claim_track(2);
        gate.claim_track(3);
        assert_eq!(
            gate.begin_load(2),
            None,
            "stale Track 2 must not overwrite Track 3"
        );

        let t3 = gate.begin_load(3).expect("latest Track 3 allowed");
        assert!(gate.can_commit_load(t3));

        // Out-of-order late claim for Track 2 must never downgrade Track 3.
        gate.claim_track(2);
        assert!(gate.can_commit_load(t3));

        // stop() or logout() invalidates in-flight Track 3 so it cannot resurrect audio.
        gate.on_stop();
        assert!(!gate.can_commit_load(t3));
        assert_eq!(gate.begin_load(3), None);

        // Next freshly allocated Track 4 succeeds cleanly in the new stop epoch.
        gate.claim_track(4);
        let t4 = gate.begin_load(4).expect("Track 4 succeeds after stop");
        assert!(gate.can_commit_load(t4));
    }

    #[test]
    fn seek_tickets_enforce_latest_wins_and_invalidate_on_stop_or_track_change() {
        let gate = PlaybackGate::new();
        gate.claim_track(1);
        let s1 = gate.claim_seek();
        let s2 = gate.claim_seek();
        assert_eq!(gate.begin_seek(s1), None, "superseded seek must abort");

        let ticket = gate.begin_seek(s2).expect("latest seek starts");
        assert!(gate.can_commit_seek(ticket));

        let s3 = gate.claim_seek();
        assert!(
            !gate.can_commit_seek(ticket),
            "newer seek invalidates prior seek"
        );
        let t3 = gate.begin_seek(s3).expect("s3 active");
        gate.on_stop();
        assert!(!gate.can_commit_seek(t3), "stop invalidates in-flight seek");
    }

    #[test]
    fn offset_sliced_stream_requests_backward_reload_only_before_origin_ms() {
        let meta = ActiveStreamMeta {
            server_id: ServerId::new("srv-1").expect("server id"),
            track: sample_track(),
            track_key: 7,
            duration_ms: 240_000,
            origin_ms: 45_000,
            mode: StreamMode::OffsetTranscode(OffsetTranscodeSpec {
                codec: TranscodeCodec::Opus,
                container: "ogg".to_owned(),
                bitrate_kbps: Some(160),
                max_channels: Some(2),
                max_sample_rate: Some(48_000),
            }),
        };
        assert!(meta.needs_backward_reload(0).is_some());
        assert!(meta.needs_backward_reload(44_999).is_some());
        assert!(meta.needs_backward_reload(45_000).is_none());
        assert!(meta.needs_backward_reload(120_000).is_none());
        assert!(!meta.is_timed());

        let cancel = Arc::new(AtomicBool::new(false));
        let timed = ActiveStreamMeta {
            mode: StreamMode::Timed {
                cancel: Arc::clone(&cancel),
            },
            ..meta
        };
        assert!(timed.is_timed());
        timed.cancel_background_stream();
        assert!(cancel.load(Ordering::Acquire));
    }

    #[test]
    fn desired_paused_tracks_pause_during_load_and_resets_on_new_track() {
        let gate = PlaybackGate::new();
        assert!(!gate.is_paused());

        gate.claim_track(1);
        assert!(!gate.is_paused());

        gate.set_paused(true);
        assert!(gate.is_paused(), "pause while loading must remain recorded");

        // Stale lower track claim must not clear desired_paused.
        gate.claim_track(1);
        assert!(gate.is_paused());

        // Selecting a fresh track resets desired_paused back to false.
        gate.claim_track(2);
        assert!(!gate.is_paused());

        gate.set_paused(true);
        gate.on_stop();
        assert!(!gate.is_paused());
    }
}
