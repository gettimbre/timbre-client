//! External provider linking, scoped search, remote collections, and local
//! federated entity snapshot port implemented by the desktop host.

use crate::failures::PROVIDERS_UNSUPPORTED;
use timbre_client_kernel::{
    AutoRadioBatch, AutoRadioRequest, ClientFailure, ConfigUpdate, EntityKind, Fallible,
    FederatedEntity, LinkCompletion, LinkPoll, LinkStart, MixSection, Page, PageQuery, PlaylistId,
    PlaylistSummary, ProviderAlbumPage, ProviderArtistPage, ProviderCollectionKind, ProviderConfig,
    ProviderItem, ProviderSearchPage, ProviderStatus, RecoveryKind, StationBatch, StationRequest,
    TrackId, UnifiedSearchResponse,
};

/// Cached mix feed loaded from local SQLite storage alongside its oldest timestamp.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CachedMixFeed {
    /// Cached provider sections in feed order.
    pub sections: Vec<MixSection>,
    /// Oldest fetch timestamp across cached sections in milliseconds since epoch.
    pub oldest_fetched_at_ms: Option<u64>,
}

fn providers_unsupported() -> Box<ClientFailure> {
    Box::new(ClientFailure::new(
        PROVIDERS_UNSUPPORTED,
        RecoveryKind::Internal,
        "External providers are not supported by this host.",
    ))
}

/// Optional federation and external provider operations layered onto [`super::AppHost`].
pub trait ProviderHost: Send + Sync {
    /// List external providers configured on the connected server.
    ///
    /// Returns an empty list when offline or when the server does not advertise
    /// the `providers` module.
    ///
    /// # Errors
    /// Returns a network or authentication failure when querying an online server.
    fn list_providers(&self) -> Fallible<Vec<ProviderStatus>> {
        Ok(Vec::new())
    }

    /// Begin linking a user account for `provider`.
    ///
    /// # Errors
    /// Returns a backend, offline, or provider failure.
    fn begin_provider_link(&self, _provider: &str, _method: Option<&str>) -> Fallible<LinkStart> {
        Err(providers_unsupported())
    }

    /// Complete account linking for `provider`.
    ///
    /// # Errors
    /// Returns a backend, offline, or credential failure.
    fn complete_provider_link(
        &self,
        _provider: &str,
        _completion: &LinkCompletion,
    ) -> Fallible<ProviderStatus> {
        Err(providers_unsupported())
    }

    /// Read the setup view of `provider` (`providers.manage`).
    ///
    /// # Errors
    /// Returns `providers.forbidden` for non-managers, or a backend failure.
    fn provider_config(&self, _provider: &str) -> Fallible<ProviderConfig> {
        Err(providers_unsupported())
    }

    /// Store config values and restart only this plugin.
    ///
    /// # Errors
    /// Returns a validation, vault, or backend failure.
    fn put_provider_config(
        &self,
        _provider: &str,
        _update: &ConfigUpdate,
    ) -> Fallible<ProviderConfig> {
        Err(providers_unsupported())
    }

    /// Remove one stored config value.
    ///
    /// # Errors
    /// Returns a backend failure.
    fn delete_provider_config_key(&self, _provider: &str, _key: &str) -> Fallible<ProviderConfig> {
        Err(providers_unsupported())
    }

    /// Switch the plugin on or off.
    ///
    /// # Errors
    /// Returns a backend failure.
    fn set_provider_enabled(&self, _provider: &str, _enabled: bool) -> Fallible<ProviderConfig> {
        Err(providers_unsupported())
    }

    /// Start a wizard link flow with an optional loopback redirect.
    ///
    /// # Errors
    /// Returns a backend, offline, or provider failure.
    fn start_provider_auth(
        &self,
        _provider: &str,
        _method: Option<&str>,
        _redirect_uri: Option<&str>,
    ) -> Fallible<LinkStart> {
        Err(providers_unsupported())
    }

    /// Complete or poll a wizard link flow.
    ///
    /// # Errors
    /// Returns a backend failure other than a device-flow wait.
    fn poll_provider_auth(
        &self,
        _provider: &str,
        _completion: &LinkCompletion,
    ) -> Fallible<LinkPoll> {
        Err(providers_unsupported())
    }

    /// Unlink the active user's account for `provider`.
    ///
    /// # Errors
    /// Returns a backend or offline failure.
    fn unlink_provider(&self, _provider: &str) -> Fallible {
        Err(providers_unsupported())
    }

    /// Run a unified deduplicated search across library, favorites, and all
    /// connected providers (`GET /api/v1/search/unified`).
    ///
    /// # Errors
    /// Returns a backend, offline, or provider failure.
    fn unified_search(
        &self,
        _query: &str,
        _source: Option<&str>,
        _limit: usize,
    ) -> Fallible<UnifiedSearchResponse> {
        Err(providers_unsupported())
    }

    /// Run an ephemeral catalog search against `provider`.
    ///
    /// # Errors
    /// Returns a backend, offline, or provider failure.
    fn provider_search(
        &self,
        _provider: &str,
        _query: &str,
        _limit: usize,
        _offset: usize,
    ) -> Fallible<ProviderSearchPage> {
        Err(providers_unsupported())
    }

    /// Browse top-level collections (remote playlists/libraries) for `provider`.
    ///
    /// # Errors
    /// Returns a backend, offline, or provider failure.
    fn provider_collections(
        &self,
        _provider: &str,
        _page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        Err(providers_unsupported())
    }

    /// Browse one kind of personal collection on a `typed_collections` provider.
    ///
    /// # Errors
    /// Returns a backend, offline, or provider failure.
    fn provider_collections_of(
        &self,
        _provider: &str,
        _kind: ProviderCollectionKind,
        _page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        Err(providers_unsupported())
    }

    /// Browse tracks inside one remote collection on `provider`.
    ///
    /// # Errors
    /// Returns a backend, offline, or provider failure.
    fn provider_collection_items(
        &self,
        _provider: &str,
        _collection_id: &str,
        _page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        Err(providers_unsupported())
    }

    /// Load mirrored remote track entities from local storage for live
    /// availability evaluation.
    ///
    /// # Errors
    /// Returns a storage failure.
    fn list_federated_entities(&self) -> Fallible<Vec<FederatedEntity>> {
        Ok(Vec::new())
    }

    /// Load cached provider library rows of `kind` from local SQLite storage.
    ///
    /// # Errors
    /// Returns a storage failure.
    fn library_items(&self, _kind: ProviderCollectionKind) -> Fallible<Vec<ProviderItem>> {
        Ok(Vec::new())
    }

    /// Counter that grows whenever cached provider library rows changed.
    fn library_revision(&self) -> u64 {
        0
    }

    /// Load cached Home mix sections from local SQLite storage.
    ///
    /// # Errors
    /// Returns a storage failure.
    fn stored_mixes(&self) -> Fallible<CachedMixFeed> {
        Ok(CachedMixFeed::default())
    }

    /// Fetch fresh Home mix sections from `GET /api/v1/mixes` and persist `ok` ones.
    ///
    /// # Errors
    /// Returns a backend, offline, or `404` failure when the route is absent.
    fn refresh_mixes(&self) -> Fallible<Vec<MixSection>> {
        Err(providers_unsupported())
    }

    /// Trigger a background library sync pass for all linked healthy providers.
    fn sync_provider_libraries(&self) {}

    /// Trigger a background library sync pass only if the 30-minute interval elapsed.
    fn sync_provider_libraries_if_due(&self) {}

    /// Persist an optimistic local entity snapshot for an ephemeral remote item
    /// before starring or adding it to a playlist so Frame 0 displays metadata.
    ///
    /// # Errors
    /// Returns a storage failure.
    fn remember_provider_item(&self, _item: &ProviderItem) -> Fallible {
        Ok(())
    }

    /// Append `track_id` to an existing server playlist and update the local mirror.
    ///
    /// # Errors
    /// Returns an offline, conflict, or backend failure.
    fn add_track_to_playlist(
        &self,
        _playlist_id: &PlaylistId,
        _track_id: &TrackId,
    ) -> Fallible<PlaylistSummary> {
        Err(providers_unsupported())
    }

    /// Fetch a provider album with its tracklist.
    ///
    /// # Errors
    /// Returns a backend, offline, or provider failure.
    fn provider_album(&self, _provider: &str, _album_id: &str) -> Fallible<ProviderAlbumPage> {
        Err(providers_unsupported())
    }

    /// Fetch a provider artist page (top tracks, releases, similar artists).
    ///
    /// # Errors
    /// Returns a backend, offline, or provider failure.
    fn provider_artist(&self, _provider: &str, _artist_id: &str) -> Fallible<ProviderArtistPage> {
        Err(providers_unsupported())
    }

    /// Fetch one page of items related to `item_id`.
    ///
    /// # Errors
    /// Returns a backend, offline, or provider failure.
    fn provider_related(
        &self,
        _provider: &str,
        _item_id: &str,
        _page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        Err(providers_unsupported())
    }

    /// Start, continue, or send feedback to a provider station.
    ///
    /// # Errors
    /// Returns a backend, offline, or provider failure.
    fn provider_station(
        &self,
        _provider: &str,
        _request: &StationRequest,
    ) -> Fallible<StationBatch> {
        Err(providers_unsupported())
    }

    /// Start, continue, or send feedback to server-side Auto-Radio.
    ///
    /// # Errors
    /// Returns a backend, offline, or radio failure.
    fn auto_radio(&self, _request: &AutoRadioRequest) -> Fallible<AutoRadioBatch> {
        Err(providers_unsupported())
    }

    /// Like or unlike an item on the linked provider account.
    ///
    /// # Errors
    /// Returns a backend, offline, relink, or provider failure.
    fn provider_set_like(
        &self,
        _provider: &str,
        _item_id: &str,
        _kind: EntityKind,
        _liked: bool,
    ) -> Fallible {
        Err(providers_unsupported())
    }

    /// Add or remove tracks of a playlist owned by the provider account.
    ///
    /// # Errors
    /// Returns a backend, offline, relink, or provider failure.
    fn provider_playlist_tracks(
        &self,
        _provider: &str,
        _playlist_id: &str,
        _track_ids: &[String],
        _add: bool,
    ) -> Fallible {
        Err(providers_unsupported())
    }
}
