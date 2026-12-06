//! Pure headless-testable UI state container (`AppViewState`) and recovery prompts.

mod helpers;

pub use helpers::{
    ALBUM_GRID_CARD_MIN_W, AlbumFilter, AlbumLayoutMode, NavSection, SearchFilter, ShortcutAction,
    TrackSort, album_sort_short_label, format_album_count, format_album_footer_audio,
    format_album_runtime, format_audio_tag, format_count, format_duration_ms,
    format_fingerprint_hex, format_track_count, grid_column_count, grid_row_count, grid_row_slice,
    join_meta_parts, next_album_sort, resolve_shortcut,
};

use crate::host::{SavedServer, SyncSummary, derive_server_id};
use std::collections::HashSet;
use std::time::Instant;
use timbre_client_core::{
    BannerRecovery, FullPageRecovery, RecoveryContext, RecoveryRouter, RecoverySurface, RightTab,
    SearchIndex, TlsDialogRecovery, ToastRecovery,
};
use timbre_client_kernel::{
    Album, AlbumDetail, AlbumId, AlbumSort, Artist, ArtistDetail, ArtistId, AuthMode, Capabilities,
    ClientFailure, FavoriteKind, Folder, FolderId, LibraryRoot, PlaybackState, Playlist,
    PlaylistId, PlaylistSummary, ScanStatus, ServerId, SphereMode, ThemeMode, TlsMismatch, Track,
    TrackId,
};
use timbre_edge_audio_desktop::AudioDeviceInfo;

/// Pending TLS certificate verification dialog state.
#[derive(Clone, Debug)]
pub struct PendingTlsPrompt {
    /// Target server profile id for persisting the pin.
    pub server_id: ServerId,
    /// Target URL to retry once trusted.
    pub base_url: String,
    /// Raw mismatch details (`host_port`, `observed_sha256`, `previous_sha256`).
    pub mismatch: TlsMismatch,
    /// Routed Round 5 dialog copy and actions.
    pub dialog: TlsDialogRecovery,
    /// `true` if approving should immediately retry connecting instead of probing.
    pub retry_connect: bool,
    /// When set, approving retries `connect_saved_server` for this server profile.
    pub retry_saved_server: Option<ServerId>,
}

/// Complete mutable UI state of the desktop shell (separated from GPUI handles).
#[expect(
    clippy::struct_excessive_bools,
    reason = "holds independent panel visibility toggles and concurrent background operation flags"
)]
#[derive(Clone, Debug)]
pub struct AppViewState {
    /// Active visual theme (`Mono`, `Song`, `Light`).
    pub theme: ThemeMode,
    /// Active navigation tab.
    pub nav: NavSection,
    /// Album browser layout (`Split` or `Grid`).
    pub album_layout: AlbumLayoutMode,
    /// Active album sort order.
    pub album_sort: AlbumSort,
    /// Whether the left sidebar is open.
    pub sidebar_open: bool,
    /// Whether the right Queue/Lyrics drawer is open.
    pub right_drawer_open: bool,
    /// Active right drawer tab (`Queue` or `Lyrics`).
    pub right_tab: RightTab,
    /// Whether the full-viewport Expand lyrics/cover overlay is open.
    pub expand_open: bool,
    /// Whether the Audio & Settings popover is open.
    pub settings_open: bool,
    /// Saved server profiles.
    pub saved_servers: Vec<SavedServer>,
    /// Currently connected server (`None` shows onboarding).
    pub connected_server: Option<SavedServer>,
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
    /// `true` while server library scan is running.
    pub busy_scanning: bool,
    /// `true` while an offline download is running.
    pub busy_downloading: bool,
    /// Latest sync summary.
    pub last_sync: Option<SyncSummary>,
    /// Latest scan status.
    pub scan_status: Option<ScanStatus>,
    /// Loaded library albums.
    pub albums: Vec<Album>,
    /// Currently selected album detail.
    pub selected_album: Option<AlbumDetail>,
    /// Whether the single-stage Albums workspace is drilled into Album Detail.
    pub album_detail_open: bool,
    /// Active filter pill in the Albums gallery (`All`, `Artwork`, `Coverless`).
    pub album_filter: AlbumFilter,
    /// Whether Grid view is currently drilled into an album detail.
    pub grid_showing_detail: bool,
    /// Loaded artists.
    pub artists: Vec<Artist>,
    /// Currently selected artist detail + credited tracks.
    pub selected_artist: Option<(ArtistDetail, Vec<Track>)>,
    /// Loaded all-tracks page.
    pub tracks: Vec<Track>,
    /// Active sort tab for the `Tracks` view.
    pub track_sort: TrackSort,
    /// Loaded server folder roots.
    pub folder_roots: Vec<LibraryRoot>,
    /// Active folder being viewed.
    pub current_folder: Option<Folder>,
    /// Folder navigation breadcrumb stack.
    pub folder_history: Vec<FolderId>,
    /// Starred albums.
    pub favorite_albums: Vec<Album>,
    /// Recently played albums ordered by most recent track play.
    pub recent_albums: Vec<Album>,
    /// Starred tracks.
    pub favorite_tracks: Vec<Track>,
    /// Fast membership set of `(FavoriteKind, entity_id)`.
    pub favorite_set: HashSet<(FavoriteKind, String)>,
    /// Committed offline track ids.
    pub offline_track_ids: HashSet<TrackId>,
    /// Loaded playlists.
    pub playlists: Vec<PlaylistSummary>,
    /// Currently selected playlist and hydrated tracks.
    pub selected_playlist: Option<(Playlist, Vec<Track>)>,
    /// Compact local search index (`<16ms` query latency).
    pub search_index: SearchIndex,
    /// Current search query string.
    pub search_query: String,
    /// Active search filter pill (`All`, `Albums`, `Tracks`, or genre).
    pub search_filter: SearchFilter,
    /// Cached queue track metadata hydrated for Queue drawer rendering.
    pub queue_tracks: Vec<Track>,
    /// Whether the active track currently has synced/unsynced lyrics loaded.
    pub has_lyrics: bool,
    /// Displayed integer elapsed seconds (notifies transport only when changing).
    pub elapsed_secs: u64,
    /// Last observed transport playback state.
    pub playback_state: PlaybackState,
    /// Output devices enumerated from `audio_desktop`.
    pub output_devices: Vec<AudioDeviceInfo>,
    /// Currently active output device id (`None` = OS default).
    pub selected_output_device_id: Option<String>,
    /// Active full-page recovery surface (`ServerUnreachable`, `AuthRevoked`, `NothingHere`).
    pub full_page_recovery: Option<FullPageRecovery>,
    /// Active non-blocking floating recovery toast (`StreamFallbackToast`, etc.).
    pub toast_recovery: Option<ToastRecovery>,
    /// Inline folder permission banner (`ScanStatus.unreadable > 0`).
    pub folder_banner: Option<BannerRecovery>,
    /// Focused TLS certificate trust dialog.
    pub tls_prompt: Option<PendingTlsPrompt>,
    /// Last selected album id used to preserve selection across refreshes.
    pub selected_album_id: Option<AlbumId>,
    /// Last selected artist id.
    pub selected_artist_id: Option<ArtistId>,
    /// Last selected playlist id.
    pub selected_playlist_id: Option<PlaylistId>,
    /// Server profile id remembered across a failed saved-server connect so
    /// `Retry connection` and `Play offline` act on the intended server.
    pub recovery_server_id: Option<ServerId>,
    /// Offline bundle count for `recovery_server_id` when not yet connected.
    pub recovery_offline_count: usize,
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
    /// Signals `TimbreApp::render` to restore root `FocusHandle` for shortcuts.
    pub needs_root_focus: bool,
}

impl Default for AppViewState {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Mono,
            nav: NavSection::Albums,
            album_layout: AlbumLayoutMode::Split,
            album_sort: AlbumSort::Newest,
            sidebar_open: true,
            right_drawer_open: false,
            right_tab: RightTab::Queue,
            expand_open: false,
            settings_open: false,
            saved_servers: Vec::new(),
            connected_server: None,
            offline_mode: false,
            probed_caps: None,
            onboarding_auth_mode: AuthMode::ApiKey,
            onboarding_status: None,
            busy_connecting: false,
            busy_syncing: false,
            busy_scanning: false,
            busy_downloading: false,
            last_sync: None,
            scan_status: None,
            albums: Vec::new(),
            selected_album: None,
            album_detail_open: false,
            album_filter: AlbumFilter::All,
            grid_showing_detail: false,
            artists: Vec::new(),
            selected_artist: None,
            tracks: Vec::new(),
            track_sort: TrackSort::RecentlyAdded,
            folder_roots: Vec::new(),
            current_folder: None,
            folder_history: Vec::new(),
            favorite_albums: Vec::new(),
            recent_albums: Vec::new(),
            favorite_tracks: Vec::new(),
            favorite_set: HashSet::new(),
            offline_track_ids: HashSet::new(),
            playlists: Vec::new(),
            selected_playlist: None,
            search_index: SearchIndex::default(),
            search_query: String::new(),
            search_filter: SearchFilter::All,
            queue_tracks: Vec::new(),
            has_lyrics: false,
            elapsed_secs: 0,
            playback_state: PlaybackState::Stopped,
            output_devices: Vec::new(),
            selected_output_device_id: None,
            full_page_recovery: None,
            toast_recovery: None,
            folder_banner: None,
            tls_prompt: None,
            selected_album_id: None,
            selected_artist_id: None,
            selected_playlist_id: None,
            recovery_server_id: None,
            recovery_offline_count: 0,
            pending_resume_ms: None,
            awaiting_gapless_key: None,
            fallback_in_flight_key: None,
            scan_poll_ticks: 0,
            loading_track_key: None,
            engine_has_track: false,
            pending_toggle: None,
            pre_mute_volume: None,
            needs_root_focus: false,
        }
    }
}

impl AppViewState {
    /// Compute the active Round 5 [`SphereMode`] from operational and recovery state.
    pub fn active_sphere_mode(&self, fallback_active: bool) -> SphereMode {
        if self.tls_prompt.is_some() {
            return SphereMode::Locked;
        }
        if let Some(full) = &self.full_page_recovery {
            return full.sphere_mode;
        }
        if self.busy_scanning {
            return SphereMode::Scanning;
        }
        if self.busy_syncing || self.busy_connecting {
            return SphereMode::Syncing;
        }
        if self.busy_downloading {
            return SphereMode::Downloading;
        }
        if fallback_active {
            return SphereMode::Transcoding;
        }
        if self.offline_mode {
            return SphereMode::Offline;
        }
        if self.nav == NavSection::Search && !self.search_query.trim().is_empty() {
            return SphereMode::Searching;
        }
        if self.playback_state == PlaybackState::Playing {
            return SphereMode::Playing;
        }
        SphereMode::Exploring
    }

    /// Clear all server-scoped state on explicit sign-out while preserving
    /// global theme and saved server profiles.
    pub fn reset_server_data(&mut self) {
        let theme = self.theme;
        let saved_servers = std::mem::take(&mut self.saved_servers);
        let output_devices = std::mem::take(&mut self.output_devices);
        let selected_output_device_id = self.selected_output_device_id.take();
        *self = Self {
            theme,
            saved_servers,
            output_devices,
            selected_output_device_id,
            needs_root_focus: true,
            ..Self::default()
        };
    }

    /// Route a [`ClientFailure`] into the appropriate Round 5 recovery surface
    /// (`full_page_recovery`, `toast_recovery`, `folder_banner`, or `tls_prompt`).
    pub fn apply_failure(&mut self, failure: &ClientFailure, fallback_url: &str) {
        let downloaded_tracks = if self.offline_track_ids.is_empty() {
            self.recovery_offline_count
        } else {
            self.offline_track_ids.len()
        };
        let ctx = RecoveryContext {
            downloaded_tracks,
            in_search: self.nav == NavSection::Search,
            tls_fingerprint: failure
                .tls_mismatch
                .as_ref()
                .map(|m| m.observed_sha256.clone()),
            tls_cert_rotated: failure
                .tls_mismatch
                .as_ref()
                .is_some_and(|m| m.previous_sha256.is_some()),
        };
        match RecoveryRouter::route(failure, &ctx) {
            RecoverySurface::FullPage(full) => {
                self.full_page_recovery = Some(full);
            }
            RecoverySurface::Toast(toast) => {
                self.toast_recovery = Some(toast);
            }
            RecoverySurface::Banner(banner) => {
                self.folder_banner = Some(banner);
            }
            RecoverySurface::TlsDialog(dialog) => {
                let server_id = self
                    .connected_server
                    .as_ref()
                    .map(|s| s.server_id.clone())
                    .or_else(|| self.recovery_server_id.clone())
                    .unwrap_or_else(|| derive_server_id(fallback_url));
                let base_url = self
                    .connected_server
                    .as_ref()
                    .map_or_else(|| fallback_url.to_owned(), |s| s.base_url.clone());
                let mismatch = failure.tls_mismatch.clone().unwrap_or(TlsMismatch {
                    host_port: base_url.clone(),
                    observed_sha256: dialog.fingerprint_sha256.clone(),
                    previous_sha256: None,
                });
                let retry_saved_server = self
                    .connected_server
                    .as_ref()
                    .map(|s| s.server_id.clone())
                    .or_else(|| self.recovery_server_id.clone());
                self.tls_prompt = Some(PendingTlsPrompt {
                    server_id,
                    base_url,
                    mismatch,
                    dialog,
                    retry_connect: true,
                    retry_saved_server,
                });
            }
        }
    }
}
