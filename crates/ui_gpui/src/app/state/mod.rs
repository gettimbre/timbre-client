//! Pure headless-testable UI state container (`AppViewState`) split into cohesive sub-structs.

pub mod autoplay;
pub mod catalog;
mod failure;
mod format;
pub mod format_meta;
mod helpers;
pub mod home;
pub mod remote;
pub mod selection;
pub mod sources;
mod sources_availability;
pub mod sources_library;
pub mod sources_setup;
pub mod station;
mod substates;
pub mod unified;
mod unified_order;

pub use catalog::{
    CachedQueueRows, CachedSearch, CatalogState, FoldedAlbums, QueueRowData, build_album_derived,
    build_track_index, build_track_sort_orders, compute_filtered_album_indices,
};
pub use format::{
    format_album_count, format_album_footer_audio, format_album_runtime, format_audio_tag,
    format_count, format_duration_ms, format_fingerprint_hex, format_track_count, join_meta_parts,
};
pub use helpers::{
    AlbumFilter, NavSection, Route, SearchFilter, ShortcutAction, TrackSort, resolve_shortcut,
};
pub use selection::{LoadPhase, Selection};
pub use sources::{ActiveLinkFlow, RELINK_TOAST_COOLDOWN, SearchScope, SourcesUiState};
pub(crate) use substates::SmoothScrollStates;
pub use substates::{ConnectionState, PendingTlsPrompt, PlaybackUiState, RecoveryUiState};

use crate::app::hero_flight::HeroFlightState;
use crate::app::motion::{MotionSlot, STAGE_ALBUM_BACK_OMEGA};
use timbre_client_core::{LyricsMotionPreset, RightTab, ToastRecovery, UiScale};
use timbre_client_kernel::{
    AlbumDetail, AlbumId, ArtistDetail, ArtistId, Folder, FolderId, PlaybackState, Playlist,
    PlaylistId, SphereMode, ThemeMode, Track,
};

/// Complete mutable UI state of the desktop shell (separated from GPUI handles).
#[expect(
    clippy::struct_excessive_bools,
    reason = "holds independent panel visibility and focus flags alongside grouped sub-structs"
)]
#[derive(Debug)]
pub struct AppViewState {
    /// Monotonic session epoch invalidating stale async callbacks on switch/logout.
    pub session_epoch: u64,
    /// Active visual theme (`Mono`, `Song`, `Light`).
    pub theme: ThemeMode,
    /// Whether reduced-motion mode is enabled (snaps rails, freezes ambient/sphere drift).
    pub reduce_motion: bool,
    /// Selected choreography preset for synced lyrics.
    pub lyrics_motion: LyricsMotionPreset,
    /// Transient hover preview preset inside Settings (never persisted).
    pub preview_lyrics_motion: Option<LyricsMotionPreset>,
    /// Interface scale.
    pub ui_scale: UiScale,
    /// Consent to automatic problem reports; `None` until the user answered.
    pub auto_report: Option<bool>,
    /// Single authoritative active route for the main content stage.
    pub route: Route,
    /// Bounded navigation back stack (capped at 32 routes).
    pub nav_back: Vec<Route>,
    /// Whether the left sidebar is open.
    pub sidebar_open: bool,
    /// Whether the right Queue/Lyrics drawer is open.
    pub right_drawer_open: bool,
    /// Active right drawer tab (`Queue` or `Lyrics`).
    pub right_tab: RightTab,
    /// Whether the full-viewport Expand lyrics/cover overlay is open.
    pub expand_open: bool,
    /// Whether the Expand sheet view stays mounted (true while open or animating out).
    pub expand_mounted: bool,
    /// Whether the Expand sheet currently covers the bottom transport bar (`p >= 0.10`).
    pub expand_bar_dark: bool,
    /// Whether the Expand sheet currently covers the top caption buttons (`p >= 0.90`).
    pub expand_controls_dark: bool,
    /// Whether the Audio & Settings popover is open.
    pub settings_open: bool,
    /// Monotonically incremented on route changes to tag destination geometry probes.
    pub route_gen: u64,
    /// Active stage transition slot (tabs, Album Detail push/pop).
    pub stage_motion: MotionSlot,
    /// Active Search body transition slot (filter change, idle/results flip, refresh).
    pub search_motion: MotionSlot,
    /// Active shared-element album cover flight from gallery/search into Album Detail.
    pub hero_flight: Option<HeroFlightState>,
    /// Mirrored catalog, derived indexes, favorites, and search cache.
    pub catalog: CatalogState,
    /// Stale-safe active Album Detail selection.
    pub selected_album: Selection<AlbumId, AlbumDetail>,
    /// Stale-safe active Artist Detail selection.
    pub selected_artist: Selection<ArtistId, (ArtistDetail, Vec<Track>)>,
    /// Stale-safe active Playlist Detail selection.
    pub selected_playlist: Selection<PlaylistId, (Playlist, Vec<Track>)>,
    /// Stale-safe active Folder selection.
    pub current_folder: Selection<FolderId, Folder>,
    /// Display name of the clicked folder while its detail is still loading.
    pub pending_folder_name: Option<(FolderId, String)>,
    /// Folder navigation breadcrumb stack.
    pub folder_history: Vec<FolderId>,
    /// Current search query string.
    pub search_query: String,
    /// Active search filter tab (`All`, `Albums`, `Tracks`, or genre).
    pub search_filter: SearchFilter,
    /// Server connection, onboarding, and sync state.
    pub connection: ConnectionState,
    /// Transport, clock, and audio device UI state.
    pub playback: PlaybackUiState,
    /// Recovery surfaces and dialogs.
    pub recovery: RecoveryUiState,
    /// External providers, remote search, and live track-availability state.
    pub sources: SourcesUiState,
    /// Home ("Radio & Mixes") feed state.
    pub home: home::HomeState,
    /// Signals `TimbreApp::render` to restore root `FocusHandle` for shortcuts.
    pub needs_root_focus: bool,
}

impl Default for AppViewState {
    fn default() -> Self {
        Self {
            session_epoch: 0,
            theme: ThemeMode::Mono,
            reduce_motion: false,
            lyrics_motion: LyricsMotionPreset::default(),
            preview_lyrics_motion: None,
            ui_scale: UiScale::default(),
            auto_report: None,
            route: Route::default(),
            nav_back: Vec::new(),
            sidebar_open: true,
            right_drawer_open: false,
            right_tab: RightTab::Queue,
            expand_open: false,
            expand_mounted: false,
            expand_bar_dark: false,
            expand_controls_dark: false,
            settings_open: false,
            route_gen: 0,
            stage_motion: MotionSlot::idle(),
            search_motion: MotionSlot::idle(),
            hero_flight: None,
            catalog: CatalogState::default(),
            selected_album: Selection::default(),
            selected_artist: Selection::default(),
            selected_playlist: Selection::default(),
            current_folder: Selection::default(),
            pending_folder_name: None,
            folder_history: Vec::new(),
            search_query: String::new(),
            search_filter: SearchFilter::All,
            connection: ConnectionState::default(),
            playback: PlaybackUiState::default(),
            recovery: RecoveryUiState::default(),
            sources: SourcesUiState::default(),
            home: home::HomeState::default(),
            needs_root_focus: false,
        }
    }
}

impl AppViewState {
    /// Active sidebar [`NavSection`] derived from [`Self::route`].
    pub const fn nav_section(&self) -> NavSection {
        self.route.section()
    }

    /// Push `prev` onto the bounded navigation back stack (cap 32, deduplicating adjacent).
    pub fn push_nav_history(&mut self, prev: Route) {
        const NAV_BACK_CAP: usize = 32;
        if self.nav_back.last() == Some(&prev) || prev == self.route {
            return;
        }
        if self.nav_back.len() >= NAV_BACK_CAP {
            self.nav_back.remove(0);
        }
        self.nav_back.push(prev);
    }

    /// Pop the most recent route from the navigation back stack.
    pub fn pop_nav_history(&mut self) -> Option<Route> {
        self.nav_back.pop()
    }

    /// True when the topbar Back button should be shown.
    pub fn can_go_back(&self) -> bool {
        !self.nav_back.is_empty() || self.route.is_album_detail()
    }

    /// Apply a navigation route change: clears full-page recovery, closes
    /// transient overlays (`Expand` and `Settings`), and updates [`Self::route`].
    pub fn apply_route(&mut self, next: Route) -> bool {
        let prev = std::mem::replace(&mut self.route, next);
        let changed = prev != self.route;
        self.route_gen = self.route_gen.wrapping_add(1);
        self.hero_flight = None;
        self.recovery.full_page = None;
        self.expand_open = false;
        self.settings_open = false;
        changed
    }

    /// Show a recovery toast and arm its spring entrance.
    pub fn show_toast(&mut self, toast: ToastRecovery) {
        self.recovery.toast = Some(toast);
        self.recovery
            .toast_motion
            .trigger(12.0, 0.28, STAGE_ALBUM_BACK_OMEGA, self.reduce_motion);
    }

    /// Dismiss any visible recovery toast.
    pub fn clear_toast(&mut self) {
        self.recovery.toast = None;
        self.recovery.toast_motion.clear();
    }

    /// Advance [`Self::session_epoch`] and clear transient sync/scan/download flags.
    pub fn bump_session_epoch(&mut self) -> u64 {
        self.session_epoch = self.session_epoch.wrapping_add(1);
        self.connection.reset_transient_jobs();
        self.playback.scan_poll_ticks = 0;
        // The replies of the old session are dropped, so nothing else ends it.
        self.home.load = home::HomeLoad::Idle;
        self.session_epoch
    }

    /// Detect when a text input still owns window focus even though the view
    /// hosting it is no longer mounted (which would drop global shortcuts).
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "pure predicate testing focus state across the four mounted text inputs"
    )]
    pub fn has_stranded_input_focus(
        &self,
        server_url_focused: bool,
        credential_focused: bool,
        search_focused: bool,
        playlist_focused: bool,
    ) -> bool {
        let connected = self.connection.connected_server.is_some();
        let modal_open = self.recovery.tls_prompt.is_some();
        let onboarding_mounted = !connected && self.recovery.full_page.is_none() && !modal_open;
        let workspace_mounted = connected
            && !self.expand_open
            && !self.settings_open
            && self.recovery.full_page.is_none()
            && !modal_open;
        let search_mounted = workspace_mounted && self.route == Route::Search;
        let playlist_mounted = workspace_mounted && self.route == Route::Playlists;

        (!onboarding_mounted && (server_url_focused || credential_focused))
            || (!search_mounted && search_focused)
            || (!playlist_mounted && playlist_focused)
    }

    /// Detect when the provider-link input retains focus after its form unmounted.
    pub fn has_stranded_link_input_focus(&self, link_focused: bool) -> bool {
        let mounted = self.connection.connected_server.is_some()
            && !self.expand_open
            && !self.settings_open
            && self.recovery.full_page.is_none()
            && self.recovery.tls_prompt.is_none()
            && self.route == Route::Sources
            && self.sources.active_link_needs_input();
        link_focused && !mounted
    }

    /// Compute the active [`SphereMode`] from operational and recovery state.
    pub fn active_sphere_mode(&self, fallback_active: bool) -> SphereMode {
        if self.recovery.tls_prompt.is_some() {
            return SphereMode::Locked;
        }
        if let Some(full) = &self.recovery.full_page {
            return full.sphere_mode;
        }
        if self.connection.busy_scanning {
            return SphereMode::Scanning;
        }
        if self.connection.busy_syncing || self.connection.busy_connecting {
            return SphereMode::Syncing;
        }
        if self.connection.busy_downloading {
            return SphereMode::Downloading;
        }
        if fallback_active {
            return SphereMode::Transcoding;
        }
        if self.connection.offline_mode {
            return SphereMode::Offline;
        }
        if self.route == Route::Search && !self.search_query.trim().is_empty() {
            return SphereMode::Searching;
        }
        if self.playback.playback_state == PlaybackState::Playing {
            return SphereMode::Playing;
        }
        SphereMode::Exploring
    }

    /// Clear server-scoped state on sign-out or switch while preserving global preferences.
    pub fn reset_server_data(&mut self) {
        let next_epoch = self.session_epoch.wrapping_add(1);
        let theme = self.theme;
        let reduce_motion = self.reduce_motion;
        let lyrics_motion = self.lyrics_motion;
        let autoplay_enabled = self.sources.remote.autoplay.enabled;
        let suggested_seed = self.catalog.suggested_seed.wrapping_add(1).max(1);
        let saved_servers = std::mem::take(&mut self.connection.saved_servers);
        let output_devices = std::mem::take(&mut self.playback.output_devices);
        let selected_output_device_id = self.playback.selected_output_device_id.take();
        *self = Self {
            session_epoch: next_epoch,
            theme,
            reduce_motion,
            lyrics_motion,
            ui_scale: self.ui_scale,
            auto_report: self.auto_report,
            catalog: CatalogState {
                suggested_seed,
                ..CatalogState::default()
            },
            connection: ConnectionState {
                saved_servers,
                ..ConnectionState::default()
            },
            playback: PlaybackUiState {
                output_devices,
                selected_output_device_id,
                ..PlaybackUiState::default()
            },
            needs_root_focus: true,
            ..Self::default()
        };
        self.sources.remote.autoplay.enabled = autoplay_enabled;
    }
}
