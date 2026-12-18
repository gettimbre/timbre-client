//! Backend-decoupled host port (`AppHost`) wired by the desktop composition root.
//!
//! Keeps `timbre-ui-gpui` strictly independent of `crates/backends/*` while
//! exposing connection, catalog sync, offline downloads, real audio playback,
//! device switching, artwork retrieval, and persisted UI preferences.

mod diagnostics;
mod lyrics;
mod media_controls;
mod providers;
mod types;
mod updates;

pub use diagnostics::DiagnosticsHost;
pub use lyrics::LyricsHost;
pub use media_controls::MediaControlsHost;
pub use providers::{CachedMixFeed, ProviderHost};
pub use types::{
    ArtworkAsset, ConnectParams, ConnectedSession, FavoritesSnapshot, PlayTrackOutcome,
    SavedServer, SyncSummary, UiPrefs, derive_server_id,
};
pub use updates::{
    LOCAL_SERVER_ID, ServerUpdateLine, UpdateHost, UpdateStatus, server_update_lines,
    visible_server_lines,
};

use crate::failures::LOCAL_UNSUPPORTED;
use std::sync::Arc;
use timbre_client_kernel::{
    Album, AlbumDetail, AlbumId, AlbumSort, ArtId, Artist, ArtistDetail, ArtistId, AudioDeviceInfo,
    AudioEvent, Capabilities, ClientFailure, Fallible, FavoriteKind, Folder, FolderId, LibraryRoot,
    Logger, LyricsTrack, PlaybackClock, Playlist, PlaylistId, PlaylistSummary, RecoveryKind,
    ReplayGainMode, SavePlayQueue, ScanStatus, SearchEntry, ServerId, Track, TrackId,
};

/// Presentation-facing application host port implemented by `apps/timbre-desktop`.
pub trait AppHost:
    ProviderHost + UpdateHost + MediaControlsHost + DiagnosticsHost + LyricsHost + Send + Sync
{
    /// List persisted server profiles.
    fn saved_servers(&self) -> Vec<SavedServer>;

    /// Probe `GET /api/v1/capabilities` to discover auth modes and surface LAN TOFU pins.
    /// # Errors
    /// Returns a classified `ClientFailure` (including `TlsPinMismatch` on untrusted LAN certs).
    fn probe_server(&self, base_url: &str) -> Fallible<Capabilities>;

    /// Persist a trusted SHA-256 LAN TLS certificate fingerprint for `(server_id, host_port)`.
    /// # Errors
    /// Returns a storage failure if the pin cannot be saved.
    fn trust_tls_pin(&self, server_id: &ServerId, host_port: &str, sha256_hex: &str) -> Fallible;

    /// Connect, store credentials in OS keychain, verify `/api/v1/auth/me`, and run initial sync.
    /// # Errors
    /// Returns a classified failure on TLS, auth, network, or storage errors.
    fn connect_server(&self, params: ConnectParams) -> Fallible<ConnectedSession>;

    /// Reconnect to an already-saved server profile using its keychain credential.
    /// # Errors
    /// Returns `AuthRevoked` if the saved credential is missing or rejected, or a network error.
    fn connect_saved_server(&self, server_id: &ServerId) -> Fallible<ConnectedSession>;

    /// Start (and if needed install) the managed local sidecar server and connect to it.
    ///
    /// # Errors
    /// Returns a classified failure if local server acquisition, bootstrap, or connect fails.
    fn connect_local(&self) -> Fallible<ConnectedSession> {
        Err(Box::new(ClientFailure::new(
            LOCAL_UNSUPPORTED,
            RecoveryKind::Internal,
            "Standalone local mode is not supported by this host.",
        )))
    }

    /// Enter offline mode backed strictly by `server_id`'s local SQLite mirror and blobs.
    ///
    /// # Errors
    /// Returns a failure if the server profile does not exist locally.
    fn connect_offline(&self, server_id: &ServerId) -> Fallible<ConnectedSession>;

    /// Revoke the active device credential remotely (when reachable) and delete it from keychain.
    ///
    /// # Errors
    /// Returns a failure if credential deletion fails.
    fn logout(&self, server_id: &ServerId) -> Fallible;

    /// Execute an incremental multi-domain sync and flush any queued offline outbox mutations.
    ///
    /// # Errors
    /// Propagates backend, auth, or storage failures.
    fn sync_now(&self) -> Fallible<SyncSummary>;

    /// Trigger a server library scan (`full = true` rescans all tags).
    ///
    /// # Errors
    /// Propagates backend, permission, or network failures.
    fn trigger_scan(&self, full: bool) -> Fallible<ScanStatus>;

    /// Query current or last server library scan status.
    ///
    /// # Errors
    /// Propagates backend or network failures.
    fn scan_status(&self) -> Fallible<ScanStatus>;

    /// List albums ordered by `sort` from the local mirror (or live server when empty).
    ///
    /// # Errors
    /// Returns a storage or backend failure.
    fn list_albums(&self, sort: AlbumSort) -> Fallible<Vec<Album>>;

    /// Load one album and its ordered tracks.
    ///
    /// # Errors
    /// Returns `NotFound` when absent, or a storage/backend failure.
    fn album_detail(&self, album_id: &AlbumId) -> Fallible<AlbumDetail>;

    /// List artists from the local mirror.
    ///
    /// # Errors
    /// Returns a storage or backend failure.
    fn list_artists(&self) -> Fallible<Vec<Artist>>;

    /// Load one artist together with credited albums and tracks.
    ///
    /// # Errors
    /// Returns `NotFound` when absent, or a storage/backend failure.
    fn artist_detail(&self, artist_id: &ArtistId) -> Fallible<(ArtistDetail, Vec<Track>)>;

    /// List a page of mirrored tracks.
    ///
    /// # Errors
    /// Returns a storage failure.
    fn list_tracks(&self, limit: usize, offset: usize) -> Fallible<Vec<Track>>;

    /// List configured server music library roots.
    ///
    /// # Errors
    /// Returns a backend or offline failure.
    fn list_folders(&self) -> Fallible<Vec<LibraryRoot>>;

    /// Load direct children inside `folder_id`.
    ///
    /// # Errors
    /// Returns `NotFound`, offline, or backend failure.
    fn folder_detail(&self, folder_id: &FolderId) -> Fallible<Folder>;

    /// Load starred albums, tracks, and favorite entity keys.
    ///
    /// # Errors
    /// Returns a storage failure.
    fn list_favorites(&self) -> Fallible<FavoritesSnapshot>;

    /// List recently played albums ordered by most recent play timestamp.
    ///
    /// # Errors
    /// Returns a storage failure.
    fn recent_albums(&self, limit: usize) -> Fallible<Vec<Album>> {
        let _ = limit;
        Ok(Vec::new())
    }

    /// List visible playlist summaries.
    ///
    /// # Errors
    /// Returns a storage or backend failure.
    fn list_playlists(&self) -> Fallible<Vec<PlaylistSummary>>;

    /// Load one playlist and its hydrated tracks in playlist order.
    ///
    /// # Errors
    /// Returns `NotFound` or a storage/backend failure.
    fn playlist_detail(&self, playlist_id: &PlaylistId) -> Fallible<(Playlist, Vec<Track>)>;

    /// Load compact local search projection entries.
    ///
    /// # Errors
    /// Returns a storage failure.
    fn load_search_entries(&self) -> Fallible<Vec<SearchEntry>>;

    /// Hydrate one track by id from local mirror (or server fallback).
    ///
    /// # Errors
    /// Returns a storage or backend failure.
    fn track_by_id(&self, track_id: &TrackId) -> Fallible<Option<Track>>;

    /// Load lyrics tracks for `track_id` (checking offline bundle first, then server).
    ///
    /// # Errors
    /// Returns a backend or storage failure.
    fn track_lyrics(&self, track_id: &TrackId) -> Fallible<Vec<LyricsTrack>>;

    /// Return all track ids currently committed as offline bundles.
    ///
    /// # Errors
    /// Returns a storage failure.
    fn offline_track_ids(&self) -> Fallible<Vec<TrackId>>;

    /// Return the count of committed offline bundles for a specific `server_id`
    /// (works even before connecting so offline recovery prompts show exact counts).
    fn offline_track_count(&self, server_id: &ServerId) -> usize;

    /// Star or unstar a catalog entity via local mirror + outbox + live delivery.
    ///
    /// # Errors
    /// Returns a storage failure (transient network failures stay queued in outbox).
    fn toggle_favorite(&self, kind: FavoriteKind, entity_id: &str, starred: bool) -> Fallible;

    /// Set (`Some(1..=5)`) or clear (`None`) a rating via local mirror + outbox + live delivery.
    ///
    /// # Errors
    /// Returns a storage failure.
    fn set_rating(&self, kind: FavoriteKind, entity_id: &str, rating: Option<u8>) -> Fallible;

    /// Create a new playlist on the server and mirror it locally.
    ///
    /// # Errors
    /// Returns a backend or offline failure.
    fn create_playlist(&self, name: &str, track_ids: Vec<TrackId>) -> Fallible<PlaylistSummary>;

    /// Delete a playlist on the server and remove it from the local mirror.
    ///
    /// # Errors
    /// Returns a backend or storage failure.
    fn delete_playlist(&self, playlist_id: &PlaylistId) -> Fallible;

    /// Rename a playlist using optimistic concurrency (`expected_updated_at_ms`).
    ///
    /// # Errors
    /// Returns `Conflict` on concurrent edits or a backend failure.
    fn rename_playlist(
        &self,
        playlist_id: &PlaylistId,
        name: &str,
        expected_updated_at_ms: u64,
    ) -> Fallible<PlaylistSummary>;

    /// Persist play queue locally and push to `/api/v1/play-queue` when online.
    ///
    /// # Errors
    /// Returns a storage failure.
    fn save_play_queue(&self, queue: &SavePlayQueue) -> Fallible;

    /// Report currently playing track to `/api/v1/activity/now-playing` (best-effort when online).
    ///
    /// # Errors
    /// Returns a failure only on fatal auth errors.
    fn report_now_playing(&self, track_id: &TrackId, position_ms: u64) -> Fallible;

    /// Queue and attempt delivery of an idempotent scrobble via the outbox.
    ///
    /// # Errors
    /// Returns a storage failure if outbox persistence fails.
    fn submit_scrobble(&self, track_id: &TrackId, played_at_ms: u64) -> Fallible;

    /// Download one track resumably (`Range` + `If-Range`) and commit atomically offline.
    ///
    /// # Errors
    /// Returns a backend, network, or storage failure.
    fn download_track_offline(&self, track: &Track) -> Fallible;

    /// Download every track of an album offline, returning the count committed.
    ///
    /// # Errors
    /// Returns a backend, network, or storage failure.
    fn download_album_offline(&self, album_id: &AlbumId) -> Fallible<usize>;

    /// Claim `track_key` synchronously before spawning `play_track` so out-of-order
    /// background tasks cannot overwrite a newer track selection.
    fn claim_track_key(&self, track_key: u64);

    /// Inform the host that a gapless preloaded track promoted seamlessly to `track_key`.
    fn notify_gapless_promoted(&self, track_key: u64);

    /// Start playing `track` from `start_offset_ms` (offline blob first, else streamed).
    ///
    /// Returns [`PlayTrackOutcome::Superseded`] if a newer track selection, `stop()`,
    /// or `logout()` invalidated `track_key` before loading completed.
    ///
    /// # Errors
    /// Returns a stream negotiation, audio engine, or offline failure.
    fn play_track(
        &self,
        track: &Track,
        track_key: u64,
        start_offset_ms: u64,
    ) -> Fallible<PlayTrackOutcome>;

    /// Preload `track` for 0-sample gapless transition under `queue_generation`.
    ///
    /// # Errors
    /// Returns a stream or audio engine failure.
    fn preload_next(&self, track: &Track, track_key: u64, queue_generation: u64) -> Fallible;

    /// Splice an `Opus 160` fallback transcode at `target_ms` using `X-Timbre-Start-Ms`.
    ///
    /// # Errors
    /// Returns a backend or audio engine failure.
    fn splice_opus_fallback(&self, track: &Track, track_key: u64, target_ms: u64) -> Fallible;

    /// Inform the audio engine of a new queue generation to cancel stale preloads.
    fn set_queue_generation(&self, queue_generation: u64);

    /// Resume audible playback.
    fn play(&self);

    /// Pause playback with 8 ms cosine fade-out.
    fn pause(&self);

    /// Stop playback completely and clear active audio buffers.
    ///
    /// # Errors
    /// Returns an audio engine failure.
    fn stop(&self) -> Fallible;

    /// Claim a monotonic seek token synchronously on the UI thread so rapid
    /// background seek tasks apply latest-wins without racing.
    fn claim_seek(&self) -> u64;

    /// Seek within the active track to `ms` under a previously claimed `seek_seq`,
    /// reloading an offset-sliced transcoded or fallback stream when `ms` precedes
    /// its decoded origin.
    ///
    /// # Errors
    /// Returns a backend or audio engine failure.
    fn seek_ms_claimed(&self, ms: u64, seek_seq: u64) -> Fallible;

    /// Seek within the active track to `ms`.
    ///
    /// # Errors
    /// Returns a backend or audio engine failure.
    fn seek_ms(&self, ms: u64) -> Fallible {
        let seq = self.claim_seek();
        self.seek_ms_claimed(ms, seq)
    }

    /// Update [`PlaybackClock`] duration and playhead while `PlaybackState::Stopped`
    /// so restored sessions render accurate scrubber position and accept seek steps.
    fn set_stopped_clock(&self, duration_ms: u64, position_ms: u64);

    /// Update linear UI volume (`0.0..=1.0`, cubic `v^3` curve applied in DSP).
    fn set_volume(&self, volume: f32);

    /// Switch ReplayGain normalization mode.
    ///
    /// # Errors
    /// Returns an audio engine failure.
    fn set_replay_gain(&self, mode: ReplayGainMode) -> Fallible;

    /// Enumerate available desktop audio output devices.
    ///
    /// # Errors
    /// Returns an audio device enumeration failure.
    fn list_output_devices(&self) -> Fallible<Vec<AudioDeviceInfo>>;

    /// Currently active desktop audio output device, if initialized.
    fn active_output_device(&self) -> Option<AudioDeviceInfo>;

    /// Switch desktop audio output to `device_id` (`None` = OS default).
    ///
    /// # Errors
    /// Returns an audio device switch failure.
    fn switch_output_device(&self, device_id: Option<&str>) -> Fallible<AudioDeviceInfo>;

    /// Drain pending lock-free audio engine events without blocking.
    fn drain_audio_events(&self) -> Vec<AudioEvent>;

    /// Source the server reported in `X-Timbre-Playback-Source` for `track_key`.
    fn playback_source(&self, _track_key: u64) -> Option<String> {
        None
    }

    /// Shared lock-free [`PlaybackClock`] read directly by zero-rebuild GPUI elements.
    fn clock(&self) -> Arc<PlaybackClock>;

    /// Fetch cover artwork from disk cache or bounded singleflight network fetch,
    /// returning raw bytes plus extracted [`timbre_client_kernel::SmokedPalette`].
    ///
    /// # Errors
    /// Returns a storage or network failure (never negative-caching 5xx/503).
    fn fetch_artwork(&self, art_id: &ArtId, size_px: u32) -> Fallible<Option<ArtworkAsset>>;

    /// Load persisted desktop UI preferences and saved server profiles.
    fn load_ui_prefs(&self) -> UiPrefs;

    /// Persist desktop UI preferences and saved server profiles.
    fn save_ui_prefs(&self, prefs: &UiPrefs);

    /// Synchronously flush final desktop UI preferences before window teardown.
    fn save_ui_prefs_sync(&self, prefs: &UiPrefs) {
        self.save_ui_prefs(prefs);
    }

    /// Idempotently flush local writers and stop background audio workers on quit.
    fn shutdown(&self) {}

    /// Borrow the structured application logger.
    fn logger(&self) -> Arc<dyn Logger>;
}
