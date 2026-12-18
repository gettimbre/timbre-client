//! Provider browse and library-write port, split from [`super::Backend`] to keep
//! each port file readable; every method defaults to "unsupported".

use crate::failure::{ClientFailure, Fallible, RecoveryKind, codes};
use crate::model_browse::{Page, PageQuery};
use crate::model_federation::{
    AutoRadioBatch, AutoRadioRequest, EntityKind, MixSection, ProviderAlbumPage,
    ProviderArtistPage, ProviderCollectionKind, ProviderItem, ProviderSearchPage, StationBatch,
    StationRequest, UnifiedSearchResponse,
};

/// Extended provider routes (`/api/v1/providers/{p}/...`) gated by provider capabilities.
pub trait ProviderCatalog {
    /// Unified deduplicated search across library, favorites, and all connected
    /// providers (`GET /api/v1/search/unified`).
    ///
    /// # Errors
    /// Returns a classified failure when unified search fails or is unsupported.
    fn unified_search(
        &self,
        _query: &str,
        _source: Option<&str>,
        _limit: usize,
    ) -> Fallible<UnifiedSearchResponse> {
        Err(unsupported())
    }

    /// Search one provider restricted to `kinds` (`?kind=track,album`); empty means all.
    ///
    /// # Errors
    /// Returns a classified failure when provider search fails.
    fn provider_search_kinds(
        &self,
        _provider: &str,
        _query: &str,
        _kinds: &[EntityKind],
        _limit: usize,
        _offset: usize,
    ) -> Fallible<ProviderSearchPage> {
        Err(unsupported())
    }

    /// List one kind of personal collection (`GET .../collections?kind=`).
    ///
    /// # Errors
    /// Returns a classified failure when browsing fails.
    fn provider_collections_of(
        &self,
        _provider: &str,
        _kind: ProviderCollectionKind,
        _page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        Err(unsupported())
    }

    /// List items of a playlist or album collection (`GET .../collections/{id}/items?kind=`).
    ///
    /// # Errors
    /// Returns a classified failure when browsing fails.
    fn provider_collection_items_of(
        &self,
        _provider: &str,
        _collection_id: &str,
        _kind: EntityKind,
        _page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        Err(unsupported())
    }

    /// Fetch a provider album with its tracks (`GET .../albums/{id}`).
    ///
    /// # Errors
    /// Returns a classified failure when the provider lacks the capability or the call fails.
    fn provider_album(&self, _provider: &str, _album_id: &str) -> Fallible<ProviderAlbumPage> {
        Err(unsupported())
    }

    /// Fetch a provider artist page (`GET .../artists/{id}`).
    ///
    /// # Errors
    /// Returns a classified failure when the provider lacks the capability or the call fails.
    fn provider_artist(&self, _provider: &str, _artist_id: &str) -> Fallible<ProviderArtistPage> {
        Err(unsupported())
    }

    /// Fetch items related to `item_id` (`GET .../related/{id}?limit&cursor`).
    ///
    /// # Errors
    /// Returns a classified failure when the provider lacks the capability or the call fails.
    fn provider_related(
        &self,
        _provider: &str,
        _item_id: &str,
        _page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        Err(unsupported())
    }

    /// Start, continue, or send feedback to a provider station (`POST .../station`).
    ///
    /// # Errors
    /// Returns a classified failure when the provider lacks the capability or the call fails.
    fn provider_station(
        &self,
        _provider: &str,
        _request: &StationRequest,
    ) -> Fallible<StationBatch> {
        Err(unsupported())
    }

    /// Fetch native stations and generated playlists across providers (`GET /api/v1/mixes`).
    ///
    /// # Errors
    /// Returns a classified failure when the route is absent (`404`) or fails.
    fn mix_feed(&self) -> Fallible<Vec<MixSection>> {
        Err(unsupported())
    }

    /// Start, continue, or report feedback to server-side Auto-Radio
    /// (`POST /api/v1/radio/auto`).
    ///
    /// # Errors
    /// Returns a classified failure when Auto-Radio is unavailable or fails.
    fn auto_radio(&self, _request: &AutoRadioRequest) -> Fallible<AutoRadioBatch> {
        Err(unsupported())
    }

    /// Like or unlike an item of `kind` on the provider account
    /// (`PUT`/`DELETE .../likes/{id}?kind=`).
    ///
    /// # Errors
    /// Returns a classified failure when the write is rejected.
    fn provider_set_like(
        &self,
        _provider: &str,
        _item_id: &str,
        _kind: EntityKind,
        _liked: bool,
    ) -> Fallible {
        Err(unsupported())
    }

    /// Add or remove tracks of a provider playlist (`POST`/`DELETE .../playlists/{id}/tracks`).
    ///
    /// # Errors
    /// Returns a classified failure when the write is rejected.
    fn provider_playlist_tracks(
        &self,
        _provider: &str,
        _playlist_id: &str,
        _track_ids: &[String],
        _add: bool,
    ) -> Fallible {
        Err(unsupported())
    }
}

fn unsupported() -> Box<ClientFailure> {
    Box::new(ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::Internal,
        "This provider feature is not supported by this backend.",
    ))
}
