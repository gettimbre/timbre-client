//! Grouped sub-state containers owned by [`super::AppViewState`].

use crate::app::motion::MotionSlot;
use crate::host::{SavedServer, SyncSummary};
use std::collections::HashSet;
use std::time::Instant;
use timbre_client_core::{
    BannerRecovery, FullPageRecovery, PlaybackResilience, TlsDialogRecovery, ToastRecovery,
};
use timbre_client_kernel::{
    AlbumId, AudioDeviceInfo, AuthMode, Capabilities, PlaybackIncident, PlaybackState, PlaylistId,
    ScanStatus, ServerId, TlsMismatch,
};

/// Pending TLS certificate verification dialog state.
#[derive(Clone, Debug)]
pub struct PendingTlsPrompt {
    /// Target server profile id for persisting the pin.
    pub server_id: ServerId,
    /// Target URL to retry once trusted.
    pub base_url: String,
    /// Raw mismatch details (`host_port`, `observed_sha256`, `previous_sha256`).
    pub mismatch: TlsMismatch,
    /// Routed TLS dialog copy and actions.
    pub dialog: TlsDialogRecovery,
    /// `true` if approving should immediately retry connecting instead of probing.
    pub retry_connect: bool,
    /// When set, approving retries `connect_saved_server` for this server profile.
    pub retry_saved_server: Option<ServerId>,
}

/// Server connection, onboarding, sync, and background job flags.
#[expect(
    clippy::struct_excessive_bools,
    reason = "tracks independent concurrent server connection, sync, scan, and download flags"
)]
#[derive(Debug)]
pub struct ConnectionState {
    /// Saved server profiles.
    pub saved_servers: Vec<SavedServer>,
    /// Currently connected server (`None` shows onboarding).
    pub connected_server: Option<SavedServer>,
    /// Last server id whose cover art was loaded into `ArtGpuCache`, preserved
    /// across transient reconnects so switching servers always drops old textures.
    pub last_art_server_id: Option<ServerId>,
    /// `true` when operating in local offline mode.
    pub offline_mode: bool,
    /// Capabilities discovered from the onboarding URL probe.
    pub probed_caps: Option<Capabilities>,
    /// Selected onboarding auth mode.
    pub onboarding_auth_mode: AuthMode,
    /// Non-blocking inline onboarding status/error text.
    pub onboarding_status: Option<String>,
    /// `true` while connecting or probing server capabilities.
    pub busy_connecting: bool,
    /// `true` while delta sync is running.
    pub busy_syncing: bool,
    /// `true` when another sync was requested while `busy_syncing` was active.
    pub sync_queued: bool,
    /// `true` while server library scan is running.
    pub busy_scanning: bool,
    /// `true` while one background `scan_status` poll is already in flight.
    pub scan_poll_in_flight: bool,
    /// Consecutive `scan_status` poll failures before abandoning background polling.
    pub scan_poll_errors: u8,
    /// `true` while an offline download is running.
    pub busy_downloading: bool,
    /// Album ids with active in-flight offline downloads to prevent `.part` races.
    pub active_downloads: HashSet<AlbumId>,
    /// Playlist ids with in-flight delete requests to prevent duplicate DELETE calls.
    pub deleting_playlists: HashSet<PlaylistId>,
    /// Monotonic library refresh sequence for latest-wins snapshot application.
    pub refresh_seq: u64,
    /// Monotonic album sort sequence for latest-wins sort updates.
    pub album_sort_seq: u64,
    /// Latest sync summary.
    pub last_sync: Option<SyncSummary>,
    /// Latest scan status.
    pub scan_status: Option<ScanStatus>,
    /// Target server profile remembered across a failed saved-server connect.
    pub recovery_server_id: Option<ServerId>,
    /// Offline bundle count for [`Self::recovery_server_id`] when disconnected.
    pub recovery_offline_count: usize,
}

impl ConnectionState {
    /// Reset transient background job flags when a session epoch advances or reconnects.
    pub fn reset_transient_jobs(&mut self) {
        self.busy_syncing = false;
        self.sync_queued = false;
        self.busy_scanning = false;
        self.scan_poll_in_flight = false;
        self.scan_poll_errors = 0;
        self.busy_downloading = false;
        self.active_downloads.clear();
        self.deleting_playlists.clear();
    }
}

impl Default for ConnectionState {
    fn default() -> Self {
        Self {
            saved_servers: Vec::new(),
            connected_server: None,
            last_art_server_id: None,
            offline_mode: false,
            probed_caps: None,
            onboarding_auth_mode: AuthMode::ApiKey,
            onboarding_status: None,
            busy_connecting: false,
            busy_syncing: false,
            sync_queued: false,
            busy_scanning: false,
            scan_poll_in_flight: false,
            scan_poll_errors: 0,
            busy_downloading: false,
            active_downloads: HashSet::new(),
            deleting_playlists: HashSet::new(),
            refresh_seq: 0,
            album_sort_seq: 0,
            last_sync: None,
            scan_status: None,
            recovery_server_id: None,
            recovery_offline_count: 0,
        }
    }
}

/// Transport, output device, and audio-poll synchronization flags.
#[derive(Debug)]
pub struct PlaybackUiState {
    /// Whether the active track currently has synced or unsynced lyrics loaded.
    pub has_lyrics: bool,
    /// Per-track user calibration offset (milliseconds) for synced lyrics.
    pub lyrics_offset_ms: i32,
    /// Displayed integer elapsed seconds (notifies clock leaves only when changing).
    pub elapsed_secs: u64,
    /// Last observed transport playback state.
    pub playback_state: PlaybackState,
    /// Output devices enumerated from the host audio driver.
    pub output_devices: Vec<AudioDeviceInfo>,
    /// Currently active output device id (`None` = OS default).
    pub selected_output_device_id: Option<String>,
    /// Restored playhead position in milliseconds waiting to be consumed on play.
    pub pending_resume_ms: Option<u64>,
    /// Preloaded track key awaited for one poll tick after `TrackEnded`.
    pub awaiting_gapless_key: Option<u64>,
    /// Active track key with an in-flight Opus fallback splice request.
    pub fallback_in_flight_key: Option<u64>,
    /// Poll tick counter throttling background `scan_status` refreshes.
    pub scan_poll_ticks: u8,
    /// Track key whose background stream load is currently in flight.
    pub loading_track_key: Option<u64>,
    /// `true` once the active track has been committed to `AudioEngine`.
    pub engine_has_track: bool,
    /// Optimistic Play/Pause transition target and timestamp guarding against
    /// audio-fade lag on the next poll tick.
    pub pending_toggle: Option<(PlaybackState, Instant)>,
    /// Volume to restore when the mute button is pressed again.
    pub pre_mute_volume: Option<f32>,
    /// Optimistic in-flight seek `(target_ms, base_clock_gen, started_at)` so
    /// scrubbing and rapid arrow-key taps do not snap backward before audio lands.
    pub pending_seek: Option<(u64, u64, Instant)>,
    /// Last observed clock position and generation to repaint paused leaves when seeks settle.
    pub last_clock_pos_ms: u64,
    /// Last observed `PlaybackClock` generation id.
    pub last_clock_gen: u64,
    /// Monotonic latest-wins sequence for async play-album / play-track hydration.
    pub play_request_seq: u64,
    /// Monotonic latest-wins sequence for async output device switches.
    pub device_switch_seq: u64,
    /// Coalesces burst thumbnail `ArtLoaded` events into one deferred repaint per frame.
    pub art_notify_pending: bool,
    /// `(track_key, label)` of the server-reported fallback source of the active track.
    pub playback_source: Option<(u64, String)>,
    /// How the active stream was opened, and its retry budget.
    pub stream: StreamUiState,
}

/// How the active stream was opened, and the retries left for it.
#[derive(Debug, Default)]
pub struct StreamUiState {
    /// Retry and auto-skip budget of broken streams.
    pub resilience: PlaybackResilience,
    /// Offset the active stream was opened at.
    pub start_ms: u64,
    /// Opened by the player and not by a user action.
    pub auto_advance: bool,
}

impl Default for PlaybackUiState {
    fn default() -> Self {
        Self {
            has_lyrics: false,
            lyrics_offset_ms: 0,
            elapsed_secs: 0,
            playback_state: PlaybackState::Stopped,
            output_devices: Vec::new(),
            selected_output_device_id: None,
            pending_resume_ms: None,
            awaiting_gapless_key: None,
            fallback_in_flight_key: None,
            scan_poll_ticks: 0,
            loading_track_key: None,
            engine_has_track: false,
            pending_toggle: None,
            pre_mute_volume: None,
            pending_seek: None,
            last_clock_pos_ms: 0,
            last_clock_gen: 0,
            play_request_seq: 0,
            device_switch_seq: 0,
            art_notify_pending: false,
            playback_source: None,
            stream: StreamUiState::default(),
        }
    }
}

/// Active recovery prompts and banners.
#[derive(Debug, Default)]
pub struct RecoveryUiState {
    /// Active full-page recovery surface (`ServerUnreachable`, `AuthRevoked`, `NothingHere`).
    pub full_page: Option<FullPageRecovery>,
    /// Active non-blocking floating recovery toast (`StreamFallbackToast`, etc.).
    pub toast: Option<ToastRecovery>,
    /// Entrance spring transition for the floating recovery toast.
    pub toast_motion: MotionSlot,
    /// Inline folder permission banner (`ScanStatus.unreadable > 0`).
    pub folder_banner: Option<BannerRecovery>,
    /// Focused TLS certificate trust dialog.
    pub tls_prompt: Option<PendingTlsPrompt>,
    /// Facts behind the toast on screen, for its `Report` button.
    pub last_incident: Option<PlaybackIncident>,
    /// `Copy Diagnostics` is collecting.
    pub collecting_diagnostics: bool,
    /// Result line of the last diagnostics action.
    pub diagnostics_note: Option<String>,
    pub diagnostics_issue_url: Option<String>,
}

/// Collection of smooth-scroll states owned by `TimbreApp`.
#[derive(Default)]
pub(crate) struct SmoothScrollStates {
    pub(crate) albums: crate::smooth_scroll::SmoothScrollState,
    pub(crate) tracks: crate::smooth_scroll::SmoothScrollState,
    pub(crate) artists: crate::smooth_scroll::SmoothScrollState,
    pub(crate) artist_detail: crate::smooth_scroll::SmoothScrollState,
    pub(crate) folders: crate::smooth_scroll::SmoothScrollState,
    pub(crate) favorites: crate::smooth_scroll::SmoothScrollState,
    pub(crate) playlists_list: crate::smooth_scroll::SmoothScrollState,
    pub(crate) playlist_tracks: crate::smooth_scroll::SmoothScrollState,
    pub(crate) album_detail: crate::smooth_scroll::SmoothScrollState,
    pub(crate) search: crate::smooth_scroll::SmoothScrollState,
    pub(crate) sources: crate::smooth_scroll::SmoothScrollState,
    pub(crate) remote: crate::smooth_scroll::SmoothScrollState,
    pub(crate) remote_collection: crate::smooth_scroll::SmoothScrollState,
    pub(crate) queue: crate::smooth_scroll::SmoothScrollState,
    pub(crate) settings_devices: crate::smooth_scroll::SmoothScrollState,
}

impl SmoothScrollStates {
    pub(crate) fn cancel_all(&self) {
        for slot in [
            &self.albums,
            &self.tracks,
            &self.artists,
            &self.artist_detail,
            &self.folders,
            &self.favorites,
            &self.playlists_list,
            &self.playlist_tracks,
            &self.album_detail,
            &self.search,
            &self.sources,
            &self.remote,
            &self.remote_collection,
            &self.queue,
            &self.settings_devices,
        ] {
            slot.cancel();
        }
    }
}
