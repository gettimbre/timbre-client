//! Pure headless-testable UI state container (`AppViewState`) split into
//! cohesive navigation, catalog, connection, playback, and recovery sub-structs.

pub mod catalog;
mod format;
mod helpers;
pub mod motion;
pub mod selection;
mod substates;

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
pub use motion::{MotionState, NavTransitionKind};
pub use selection::Selection;
pub use substates::{ConnectionState, PendingTlsPrompt, PlaybackUiState, RecoveryUiState};

use crate::host::derive_server_id;
use std::time::Instant;
use timbre_client_core::{
    RecoveryContext, RecoveryRouter, RecoverySurface, RightTab, ToastRecovery,
};
use timbre_client_kernel::{
    AlbumDetail, AlbumId, ArtistDetail, ArtistId, ClientFailure, Folder, FolderId, PlaybackState,
    Playlist, PlaylistId, SphereMode, ThemeMode, TlsMismatch, Track,
};

/// Complete mutable UI state of the desktop shell (separated from GPUI handles).
#[expect(
    clippy::struct_excessive_bools,
    reason = "holds independent panel visibility and focus flags alongside grouped sub-structs"
)]
#[derive(Debug)]
pub struct AppViewState {
    /// Monotonically incremented on logout, server switch, and connect so stale
    /// background callbacks never write into a newer session.
    pub session_epoch: u64,
    /// Pure clock-driven transition state for stage, sidebar, drawer, and overlays.
    pub motion: MotionState,
    /// Active visual theme (`Mono`, `Song`, `Light`).
    pub theme: ThemeMode,
    /// Single authoritative active route for the main content stage.
    pub route: Route,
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
    /// Signals `TimbreApp::render` to restore root `FocusHandle` for shortcuts.
    pub needs_root_focus: bool,
}

impl Default for AppViewState {
    fn default() -> Self {
        Self {
            session_epoch: 0,
            motion: MotionState::default(),
            theme: ThemeMode::Mono,
            route: Route::default(),
            sidebar_open: true,
            right_drawer_open: false,
            right_tab: RightTab::Queue,
            expand_open: false,
            settings_open: false,
            catalog: CatalogState::default(),
            selected_album: Selection::default(),
            selected_artist: Selection::default(),
            selected_playlist: Selection::default(),
            current_folder: Selection::default(),
            folder_history: Vec::new(),
            search_query: String::new(),
            search_filter: SearchFilter::All,
            connection: ConnectionState::default(),
            playback: PlaybackUiState::default(),
            recovery: RecoveryUiState::default(),
            needs_root_focus: false,
        }
    }
}

impl AppViewState {
    /// Active sidebar [`NavSection`] derived from [`Self::route`].
    pub const fn nav_section(&self) -> NavSection {
        self.route.section()
    }

    /// Apply a navigation route change: clears full-page recovery, closes
    /// transient overlays (`Expand` and `Settings`), updates [`Self::route`],
    /// and records route and sidebar-indicator motion clocks at `now`.
    pub fn apply_route(&mut self, next: Route, now: Instant) -> bool {
        let before_idx = self
            .recovery
            .full_page
            .is_none()
            .then(|| self.route.section().sidebar_index())
            .flatten();
        let prev = std::mem::replace(&mut self.route, next);
        let changed = prev != self.route;
        self.recovery.full_page = None;
        self.expand_open = false;
        self.settings_open = false;
        self.motion.on_expand(false, now);
        self.motion.on_settings(false, now);
        let after_idx = self.route.section().sidebar_index();
        self.motion
            .on_route(&prev, &self.route, before_idx, after_idx, now);
        changed
    }

    /// Show a recovery toast, starting its entrance clock only on a `None -> Some` transition.
    pub fn show_toast(&mut self, toast: ToastRecovery, now: Instant) {
        let was_visible = self.recovery.toast.is_some();
        self.recovery.toast = Some(toast);
        self.motion.on_toast_shown(was_visible, now);
    }

    /// Dismiss any visible recovery toast and clear its entrance clock.
    pub fn clear_toast(&mut self) {
        self.recovery.toast = None;
        self.motion.on_toast_cleared();
    }

    /// Advance [`Self::session_epoch`] to invalidate all in-flight session tasks
    /// and clear transient sync/scan/download flags that belonged to dropped tasks.
    pub fn bump_session_epoch(&mut self) -> u64 {
        self.session_epoch = self.session_epoch.wrapping_add(1);
        self.connection.reset_transient_jobs();
        self.playback.scan_poll_ticks = 0;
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

    /// Compute the active Round 5 [`SphereMode`] from operational and recovery state.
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

    /// Clear all server-scoped state on sign-out or server switch while
    /// preserving global theme, saved server profiles, output device selection,
    /// and advancing [`Self::session_epoch`].
    pub fn reset_server_data(&mut self) {
        let next_epoch = self.session_epoch.wrapping_add(1);
        let theme = self.theme;
        let saved_servers = std::mem::take(&mut self.connection.saved_servers);
        let output_devices = std::mem::take(&mut self.playback.output_devices);
        let selected_output_device_id = self.playback.selected_output_device_id.take();
        *self = Self {
            session_epoch: next_epoch,
            theme,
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
    }

    /// Route a [`ClientFailure`] into the appropriate recovery surface
    /// (`full_page`, `toast`, `folder_banner`, or `tls_prompt`).
    pub fn apply_failure(&mut self, failure: &ClientFailure, fallback_url: &str, now: Instant) {
        let downloaded_tracks = if self.catalog.offline_track_ids.is_empty() {
            self.connection.recovery_offline_count
        } else {
            self.catalog.offline_track_ids.len()
        };
        let ctx = RecoveryContext {
            downloaded_tracks,
            in_search: self.route == Route::Search,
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
                let before_idx = self
                    .recovery
                    .full_page
                    .is_none()
                    .then(|| self.route.section().sidebar_index())
                    .flatten();
                self.expand_open = false;
                self.settings_open = false;
                self.motion.on_expand(false, now);
                self.motion.on_settings(false, now);
                self.needs_root_focus = true;
                self.recovery.full_page = Some(full);
                self.motion.retarget_indicator(before_idx, None, now);
            }
            RecoverySurface::Toast(toast) => {
                self.show_toast(toast, now);
            }
            RecoverySurface::Banner(banner) => {
                if self.route != Route::Folders {
                    self.show_toast(
                        ToastRecovery {
                            sphere_mode: banner.sphere_mode,
                            title: "Library scan issue".to_owned(),
                            detail: banner.message.clone(),
                            actions: banner.actions.clone(),
                        },
                        now,
                    );
                }
                self.recovery.folder_banner = Some(banner);
            }
            RecoverySurface::TlsDialog(dialog) => {
                let server_id = self
                    .connection
                    .connected_server
                    .as_ref()
                    .map(|s| s.server_id.clone())
                    .or_else(|| self.connection.recovery_server_id.clone())
                    .unwrap_or_else(|| derive_server_id(fallback_url));
                let base_url = self
                    .connection
                    .connected_server
                    .as_ref()
                    .map_or_else(|| fallback_url.to_owned(), |s| s.base_url.clone());
                let mismatch = failure.tls_mismatch.clone().unwrap_or(TlsMismatch {
                    host_port: base_url.clone(),
                    observed_sha256: dialog.fingerprint_sha256.clone(),
                    previous_sha256: None,
                });
                let retry_saved_server = self
                    .connection
                    .connected_server
                    .as_ref()
                    .map(|s| s.server_id.clone())
                    .or_else(|| self.connection.recovery_server_id.clone());
                self.needs_root_focus = true;
                self.recovery.tls_prompt = Some(PendingTlsPrompt {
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
