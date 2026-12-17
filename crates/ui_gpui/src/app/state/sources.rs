//! Federated provider, remote search, collection browse, and live
//! track-availability UI state (`SourcesUiState`).

#[path = "unified_search.rs"]
pub mod unified_search;

use super::remote::RemoteBrowseState;
use super::sources_library::{LibraryPaging, LibraryTab};
use crate::app::motion::MotionSlot;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use timbre_client_kernel::{
    FederatedEntity, LinkStart, ProviderHealth, ProviderItem, ProviderSetup, ProviderSetupState,
    ProviderStatus, TrackId, Unavailability, effective_entity_delivery,
};
pub use unified_search::UnifiedSearchState;

/// Minimum cooldown between duplicate `ProviderAuthRequired` relink toasts.
pub const RELINK_TOAST_COOLDOWN: Duration = Duration::from_secs(5);

/// Active Search scope selector (`All` unified deduplicated search, `Library`
/// local instant search, or one specific external provider).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchScope {
    /// Unified deduplicated search across library, favorites, and all connected providers.
    #[default]
    All,
    /// Local SQLite instant catalog search only.
    Library,
    /// Ephemeral debounced search against one external provider id.
    Provider(String),
}

/// Active inline account-linking flow shown inside `Route::Sources`.
#[derive(Clone, Debug)]
pub struct ActiveLinkFlow {
    /// Provider id being linked.
    pub provider_id: String,
    /// Human-readable provider display name.
    pub display_name: String,
    /// First-step payload returned by `POST /api/v1/providers/{p}/link`.
    pub start: LinkStart,
    /// `true` while `complete_provider_link` is in flight.
    pub submitting: bool,
    /// Non-blocking inline error message if completion failed.
    pub error: Option<String>,
    /// Deadline until which the inline Copy button displays a `"Copied"` confirmation.
    pub copied_until: Option<Instant>,
}

/// Pure headless-testable UI state for federated providers, remote browsing,
/// scoped remote search, and live track availability badges.
#[derive(Debug, Default)]
pub struct SourcesUiState {
    /// Live provider snapshots from `GET /api/v1/providers`.
    pub providers: Vec<ProviderStatus>,
    /// Latest-wins monotonic sequence for `GET /api/v1/providers` refreshes.
    pub providers_refresh_seq: u64,
    /// Mirrored remote track entities indexed by wire id (`<provider>~<native>`).
    pub entities_by_id: HashMap<String, FederatedEntity>,
    /// Active inline account-linking flow, if any.
    pub active_link: Option<ActiveLinkFlow>,
    /// Provider id currently selected for collection browsing inside `Route::Sources`.
    pub selected_provider: Option<String>,
    /// Loaded top-level collections for [`Self::selected_provider`].
    pub collections: Vec<ProviderItem>,
    /// Currently open collection `(collection_id, title)` inside [`Self::selected_provider`].
    pub selected_collection: Option<(String, String)>,
    /// Loaded track items for [`Self::selected_collection`].
    pub collection_items: Vec<ProviderItem>,
    /// `true` while loading collections or collection items.
    pub loading_collections: bool,
    /// Timestamp when the active collections/items load began (gates quiet loading text).
    pub loading_collections_since: Option<Instant>,
    /// Latest-wins monotonic sequence for collection/item fetches.
    pub collections_seq: u64,
    /// Visible tab of a typed provider library.
    pub library_tab: LibraryTab,
    /// "Load more" paging of the loaded collections list.
    pub library_paging: LibraryPaging,
    /// Spring entrance for the inline provider link form card.
    pub link_flow_motion: MotionSlot,
    /// Spring drill-in/back transition for the Sources collections panel.
    pub collections_motion: MotionSlot,
    /// Spring entrance for the inline remote playlist picker strip.
    pub picker_motion: MotionSlot,
    /// Signals `TimbreApp::render` to focus `provider_link_input` when a link form opens.
    pub needs_link_focus: bool,
    /// Active search scope in `Route::Search`.
    pub search_scope: SearchScope,
    /// Ephemeral items returned by the active remote provider search.
    pub remote_search_items: Vec<ProviderItem>,
    /// `true` while a remote provider search request is in flight.
    pub remote_search_loading: bool,
    /// Timestamp when the active remote search request began (gates quiet loading hint).
    pub remote_search_started_at: Option<Instant>,
    /// Optional non-fatal degradation notice from the provider search response.
    pub remote_search_degraded: Option<String>,
    /// Optional non-blocking error banner for remote search.
    pub remote_search_error: Option<String>,
    /// Latest-wins monotonic sequence for debounced remote searches.
    pub remote_search_seq: u64,
    /// Last query dispatched for the active remote provider search.
    pub remote_search_query: String,
    /// Remote item currently awaiting target playlist selection in the inline picker.
    pub playlist_picker_item: Option<ProviderItem>,
    /// Timestamp of the last surfaced `ProviderAuthRequired` toast for deduping.
    pub last_relink_toast_at: Option<Instant>,
    /// Consecutive automatic `ClientDrm` skips since the last manual action or started track.
    pub consecutive_drm_skips: usize,
    /// Provider album, artist, related, station, and write state.
    pub remote: RemoteBrowseState,
    /// Setup wizard: Configure section and interactive sign-in.
    pub setup: super::sources_setup::SetupWizardState,
    /// Unified federated search state (`SearchScope::All`).
    pub unified: UnifiedSearchState,
}

impl SourcesUiState {
    /// Returns `true` when the connected server exposes at least one provider.
    pub fn has_providers(&self) -> bool {
        !self.providers.is_empty()
    }

    /// Iterate providers supporting ephemeral catalog search.
    pub fn searchable_providers(&self) -> impl Iterator<Item = &ProviderStatus> {
        self.providers.iter().filter(|p| p.supports_search)
    }

    /// Returns `true` when at least one external provider supports search.
    pub fn has_searchable_providers(&self) -> bool {
        self.searchable_providers().next().is_some()
    }

    /// Look up one provider status by id.
    pub fn provider(&self, id: &str) -> Option<&ProviderStatus> {
        self.providers.iter().find(|p| p.id == id)
    }

    /// Advance the latest-wins sequence for provider-list refreshes.
    pub fn next_providers_refresh_seq(&mut self) -> u64 {
        self.providers_refresh_seq = self.providers_refresh_seq.wrapping_add(1);
        self.providers_refresh_seq
    }

    /// Merge a link-completion response into the matching provider slot without
    /// discarding cached setup metadata when the endpoint omits setup fields.
    pub fn apply_linked_status(&mut self, mut updated: ProviderStatus) {
        let Some(slot) = self.providers.iter_mut().find(|p| p.id == updated.id) else {
            return;
        };
        if updated.setup == ProviderSetup::default() {
            let mut preserved = slot.setup.clone();
            if updated.account_linked
                && preserved.enabled
                && preserved.missing_required_config.is_empty()
                && preserved.last_error.is_none()
                && updated.health != ProviderHealth::Failed
            {
                preserved.setup_state = ProviderSetupState::Linked;
            }
            updated.setup = preserved;
        }
        *slot = updated;
    }

    /// Clear linked-account state on one provider immediately after unlink.
    pub fn apply_unlinked(&mut self, provider_id: &str) {
        if let Some(slot) = self.providers.iter_mut().find(|p| p.id == provider_id) {
            slot.account_linked = false;
            slot.account_display = None;
            if slot.setup.setup_state == ProviderSetupState::Linked {
                slot.setup.setup_state = ProviderSetupState::Ready;
            }
        }
    }

    /// Apply a `GET /api/v1/providers` snapshot only when `seq` is still latest
    /// and the list actually changed.
    pub fn apply_providers_refresh(&mut self, seq: u64, providers: Vec<ProviderStatus>) -> bool {
        if self.providers_refresh_seq != seq || self.providers == providers {
            return false;
        }
        self.providers = providers;
        self.reconcile_with_providers();
        true
    }

    /// Returns `true` when the active link flow mounts `provider_link_input`.
    pub fn active_link_needs_input(&self) -> bool {
        self.setup.needs_input()
            || matches!(
                &self.active_link,
                Some(flow)
                    if matches!(
                        flow.start,
                        LinkStart::OAuthUrl { .. } | LinkStart::TokenPrompt { .. }
                    )
            )
    }

    /// Replace mirrored remote entities from local storage.
    pub fn set_entities(&mut self, entities: Vec<FederatedEntity>) {
        self.entities_by_id = entities
            .into_iter()
            .map(|entity| (entity.id.clone(), entity))
            .collect();
    }

    /// Insert or update one federated entity snapshot optimistically.
    pub fn upsert_entity(&mut self, entity: FederatedEntity) {
        self.entities_by_id.insert(entity.id.clone(), entity);
    }

    /// Compute live track unavailability without trusting stale persisted status.
    ///
    /// Returns `None` for all local tracks and for currently playable remote tracks.
    pub fn track_availability(&self, track_id: &TrackId) -> Option<Unavailability> {
        if !track_id.is_remote() {
            return None;
        }
        if let Some(entity) = self.entities_by_id.get(track_id.as_str()) {
            return effective_entity_delivery(entity, &self.providers, false).err();
        }
        if let Some(pid) = track_id.provider_id()
            && let Some(status) = self.provider(pid)
            && status.needs_link()
        {
            return Some(Unavailability::NoAccount);
        }
        Some(Unavailability::NotFound)
    }

    /// Whether only a truncated preview of this remote track is playable.
    pub fn is_preview_only(&self, track_id: &TrackId) -> bool {
        self.entities_by_id
            .get(track_id.as_str())
            .is_some_and(|entity| entity.meta.is_preview())
    }

    /// Resolve a quiet human-readable provider label for remote tracks only.
    pub fn provider_badge_label(&self, track_id: &TrackId) -> Option<String> {
        let pid = track_id.provider_id()?;
        Some(
            self.provider(pid)
                .map_or_else(|| pid.to_owned(), |p| p.display_name.clone()),
        )
    }

    /// Pill text for the source a track actually plays from, or `None` when it
    /// plays from the source it was requested from.
    pub fn playback_source_label(&self, track_id: &TrackId, reported: &str) -> Option<String> {
        let reported = reported.trim();
        let requested = track_id.provider_id();
        if reported.eq_ignore_ascii_case("library") {
            return requested.map(|_| "from Library".to_owned());
        }
        if reported.is_empty() || requested == Some(reported) {
            return None;
        }
        let name = self
            .provider(reported)
            .map_or_else(|| reported.to_owned(), |p| p.display_name.clone());
        Some(format!("via {name}"))
    }

    /// Return `true` if a `ProviderAuthRequired` toast should be shown now,
    /// suppressing burst duplicates within [`RELINK_TOAST_COOLDOWN`].
    pub fn should_show_relink_toast(&mut self, now: Instant) -> bool {
        if let Some(last) = self.last_relink_toast_at
            && now.saturating_duration_since(last) < RELINK_TOAST_COOLDOWN
        {
            return false;
        }
        self.last_relink_toast_at = Some(now);
        true
    }

    /// Reset the automatic DRM skip guard on manual playback or successful start.
    pub fn reset_drm_skip_budget(&mut self) {
        self.consecutive_drm_skips = 0;
    }

    /// Consume one automatic DRM skip slot, returning `false` once every track
    /// in a queue of length `queue_len` has already been inspected.
    pub fn consume_drm_skip(&mut self, queue_len: usize) -> bool {
        let max_skips = queue_len.saturating_sub(1);
        if max_skips == 0 || self.consecutive_drm_skips >= max_skips {
            return false;
        }
        self.consecutive_drm_skips = self.consecutive_drm_skips.saturating_add(1);
        true
    }

    /// Reset remote search results and error banners when changing scope or clearing.
    pub fn clear_remote_search(&mut self) {
        self.remote_search_seq = self.remote_search_seq.wrapping_add(1);
        self.remote_search_items.clear();
        self.remote_search_loading = false;
        self.remote_search_started_at = None;
        self.remote_search_degraded = None;
        self.remote_search_error = None;
        self.remote_search_query.clear();
        self.playlist_picker_item = None;
        self.picker_motion.clear();
        self.unified.clear();
    }

    /// Prune active selections if the referenced provider disappeared.
    pub fn reconcile_with_providers(&mut self) {
        if let SearchScope::Provider(pid) = &self.search_scope
            && !self
                .providers
                .iter()
                .any(|p| p.id == *pid && p.supports_search)
        {
            self.search_scope = if self.has_searchable_providers() {
                SearchScope::All
            } else {
                SearchScope::Library
            };
            self.clear_remote_search();
        }
        if let Some(sel) = &self.selected_provider
            && !self.providers.iter().any(|p| p.id == *sel)
        {
            self.selected_provider = None;
            self.library_tab = LibraryTab::default();
            self.reset_library_list();
            self.selected_collection = None;
            self.collection_items.clear();
            self.loading_collections = false;
            self.loading_collections_since = None;
            self.collections_motion.clear();
        }
        if let Some(station) = &self.remote.station
            && !self.supports(
                &station.provider,
                timbre_client_kernel::model_federation::capability::STATION,
            )
        {
            self.remote.station = None;
            self.remote.station_motion.clear();
        }
        if let Some(flow) = &self.setup.flow
            && !self.providers.iter().any(|p| p.id == flow.provider_id)
        {
            self.setup.end_flow();
        }
        if let Some(id) = &self.setup.expanded
            && !self.providers.iter().any(|p| &p.id == id)
        {
            self.setup.collapse();
        }
        if let Some(link) = &self.active_link
            && !self.providers.iter().any(|p| p.id == link.provider_id)
        {
            self.active_link = None;
            self.link_flow_motion.clear();
            self.needs_link_focus = false;
        }
    }
}
