//! Protocol-agnostic music server backend port.

use crate::failure::{ClientFailure, Fallible, RecoveryKind, codes};
use crate::ids::{AlbumId, ArtId, ArtistId, FolderId, PlaylistId, TrackId};
use crate::model::{
    Album, Artist, Bookmark, LyricsTrack, PlayQueue, Playlist, PlaylistSummary, Track,
};
use crate::model_browse::{
    AlbumDetail, AlbumListQuery, ArtistDetail, FavoriteKind, FolderFetch, Genre, LibraryRoot,
    NowPlayingReport, Page, PageQuery, PlaylistCreate, PlaylistUpdate, SaveBookmark, SavePlayQueue,
    ScrobbleReport, SearchQuery, SearchResults,
};
use crate::model_federation::{
    EntityKind, FederatedEntity, LinkCompletion, LinkStart, ProviderItem, ProviderSearchPage,
    ProviderStatus,
};
use crate::model_media::{
    ArtworkFetch, AuthMe, Capabilities, LogoutOutcome, ScanStatus, StreamDecision, StreamHead,
    StreamRangeChunk, TimedStreamChunk, TranscodeCodec, TranscodeRequest, TranscodeStreamChunk,
};
use crate::model_sync::{SyncRequest, SyncResponse};

/// Negotiated client capabilities sent to a music server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientMediaCaps {
    /// Codecs the local audio engine can decode directly.
    pub direct_play_codecs: Vec<String>,
    /// Preferred server transcode codecs in priority order.
    pub transcode_targets: Vec<TranscodeCodec>,
    /// Optional bitrate ceiling in kbps.
    pub max_bitrate_kbps: Option<u32>,
    /// Optional channel ceiling.
    pub max_channels: Option<u8>,
    /// Optional sample rate ceiling in Hz.
    pub max_sample_rate: Option<u32>,
}

/// Protocol-agnostic music server backend port aligned with Timbre `/api/v1`.
pub trait Backend: super::ProviderCatalog + super::ProviderSetupPort + Send + Sync {
    /// Discover public server capabilities (`GET /api/v1/capabilities`).
    ///
    /// # Errors
    /// Returns a classified failure on network, TLS, or protocol errors.
    fn capabilities(&self) -> Fallible<Capabilities>;

    /// Inspect the authenticated principal and device (`GET /api/v1/auth/me`).
    ///
    /// # Errors
    /// Returns `AuthRevoked` on `401` or a classified transport/protocol failure.
    fn auth_me(&self) -> Fallible<AuthMe>;

    /// Revoke the calling device credential when supported (`POST /api/v1/auth/logout`).
    ///
    /// # Errors
    /// Returns a classified failure on auth or network errors.
    fn logout(&self) -> Fallible<LogoutOutcome>;

    /// Pull one keyset-paginated delta sync step (`GET /api/v1/sync`).
    ///
    /// # Errors
    /// Returns a classified failure on auth, network, or protocol errors.
    fn sync(&self, req: &SyncRequest) -> Fallible<SyncResponse>;

    /// Browse albums with sort, genre, year, artist, or starred filters (`GET /api/v1/albums`).
    ///
    /// # Errors
    /// Returns a classified failure on parameter, auth, or network errors.
    fn albums(&self, query: &AlbumListQuery) -> Fallible<Page<Album>>;

    /// Fetch one album and a page of its tracks (`GET /api/v1/albums/{id}`).
    ///
    /// # Errors
    /// Returns `NotFound` when absent, or a classified failure.
    fn album(&self, album_id: &AlbumId, page: &PageQuery) -> Fallible<AlbumDetail>;

    /// Browse artists (`GET /api/v1/artists`).
    ///
    /// # Errors
    /// Returns a classified failure on auth or network errors.
    fn artists(&self, page: &PageQuery) -> Fallible<Page<Artist>>;

    /// Fetch one artist and a page of credited albums (`GET /api/v1/artists/{id}`).
    ///
    /// # Errors
    /// Returns `NotFound` when absent, or a classified failure.
    fn artist(&self, artist_id: &ArtistId, page: &PageQuery) -> Fallible<ArtistDetail>;

    /// Fetch a page of tracks credited to an artist (`GET /api/v1/artists/{id}/tracks`).
    ///
    /// # Errors
    /// Returns `NotFound` when absent, or a classified failure.
    fn artist_tracks(&self, artist_id: &ArtistId, page: &PageQuery) -> Fallible<Page<Track>>;

    /// Fetch one hydrated track (`GET /api/v1/tracks/{id}`).
    ///
    /// # Errors
    /// Returns `NotFound` when absent, or a classified failure.
    fn track(&self, track_id: &TrackId) -> Fallible<Track>;

    /// Fetch available lyrics tracks (`GET /api/v1/tracks/{id}/lyrics`).
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn lyrics(&self, track_id: &TrackId) -> Fallible<Vec<LyricsTrack>>;

    /// Browse genres (`GET /api/v1/genres`).
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn genres(&self, page: &PageQuery) -> Fallible<Page<Genre>>;

    /// Run remote multi-category search (`GET /api/v1/search`).
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn search(&self, query: &SearchQuery) -> Fallible<SearchResults>;

    /// List configured server music roots (`GET /api/v1/folders`).
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn folder_roots(&self, page: &PageQuery) -> Fallible<Page<LibraryRoot>>;

    /// Read one scanned folder (`GET /api/v1/folders/{id}`).
    ///
    /// # Errors
    /// Returns `NotFound` when absent, or a classified failure.
    fn folder(
        &self,
        folder_id: &FolderId,
        if_modified_since: Option<u64>,
        page: &PageQuery,
    ) -> Fallible<FolderFetch>;

    /// Read current or last library scan status (`GET /api/v1/library/scan`).
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn scan_status(&self) -> Fallible<ScanStatus>;

    /// Trigger a library scan (`POST /api/v1/library/scan`).
    ///
    /// # Errors
    /// Returns a classified failure on permission, auth, or network errors.
    fn start_scan(&self, full: bool) -> Fallible<ScanStatus>;

    /// Fetch cover artwork with optional size and `If-None-Match` validator (`GET /api/v1/artwork/{id}`).
    ///
    /// # Errors
    /// Returns `NotFound` on `404`, `ServerUnreachable` on `5xx`/`503`, or another classified failure.
    fn artwork(
        &self,
        art_id: &ArtId,
        size_px: Option<u32>,
        if_none_match: Option<&str>,
    ) -> Fallible<ArtworkFetch>;

    /// Negotiate direct-play vs transcode streaming (`POST /api/v1/stream/{id}/decision`).
    ///
    /// # Errors
    /// Returns a classified failure if the track is missing or server rejects the request.
    fn stream_decision(
        &self,
        track_id: &TrackId,
        caps: &ClientMediaCaps,
    ) -> Fallible<StreamDecision>;

    /// Probe source stream length and validator (`HEAD /api/v1/stream/{id}`).
    ///
    /// # Errors
    /// Returns a classified failure on `404`, auth, or network errors.
    fn stream_head(&self, track_id: &TrackId) -> Fallible<StreamHead>;

    /// Fetch a byte range of a direct audio stream (`GET /api/v1/stream/{id}`).
    ///
    /// # Errors
    /// Returns a classified failure on range, auth, or network errors.
    fn stream_range(
        &self,
        track_id: &TrackId,
        start: u64,
        end_inclusive: u64,
        if_range: Option<&str>,
    ) -> Fallible<StreamRangeChunk>;

    /// Fetch a transcoded stream and parse `X-Timbre-Start-Ms` (`GET /api/v1/stream/{id}/transcode`).
    ///
    /// # Errors
    /// Returns a classified failure on auth, network, or transcode errors.
    fn stream_transcode(
        &self,
        track_id: &TrackId,
        req: &TranscodeRequest,
    ) -> Fallible<TranscodeStreamChunk>;

    /// Report active playback (`POST /api/v1/activity/now-playing`).
    ///
    /// # Errors
    /// Returns a classified failure on auth or network errors.
    fn now_playing(&self, report: &NowPlayingReport) -> Fallible;

    /// Submit an idempotent scrobble (`POST /api/v1/activity/scrobble`).
    ///
    /// # Errors
    /// Returns a classified failure on auth or network errors.
    fn scrobble(&self, report: &ScrobbleReport) -> Fallible;

    /// Star (`starred == true`) or unstar a catalog entity (`PUT`/`DELETE /api/v1/favorites/{kind}/{id}`).
    ///
    /// # Errors
    /// Returns a classified failure on `404`, auth, or network errors.
    fn set_favorite(&self, kind: FavoriteKind, entity_id: &str, starred: bool) -> Fallible;

    /// Set (`Some(1..=5)`) or delete (`None`) a rating (`PUT`/`DELETE /api/v1/ratings/{kind}/{id}`).
    ///
    /// # Errors
    /// Returns a classified failure on `404`, auth, or network errors.
    fn set_rating(&self, kind: FavoriteKind, entity_id: &str, rating: Option<u8>) -> Fallible;

    /// Fetch the saved cross-device play queue (`GET /api/v1/play-queue`).
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn play_queue(&self) -> Fallible<Option<PlayQueue>>;

    /// Save the cross-device play queue (`PUT /api/v1/play-queue`).
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn save_play_queue(&self, queue: &SavePlayQueue) -> Fallible;

    /// Clear the cross-device play queue (`DELETE /api/v1/play-queue`).
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn delete_play_queue(&self) -> Fallible;

    /// List saved bookmarks (`GET /api/v1/bookmarks`).
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn bookmarks(&self, page: &PageQuery) -> Fallible<Page<Bookmark>>;

    /// Save or update a bookmark (`PUT /api/v1/bookmarks/{track_id}`).
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn save_bookmark(&self, track_id: &TrackId, bookmark: &SaveBookmark) -> Fallible;

    /// Delete a bookmark (`DELETE /api/v1/bookmarks/{track_id}`).
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn delete_bookmark(&self, track_id: &TrackId) -> Fallible;

    /// List visible playlists (`GET /api/v1/playlists`).
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn playlists(&self, owner: Option<&str>, page: &PageQuery) -> Fallible<Page<PlaylistSummary>>;

    /// Create a playlist (`POST /api/v1/playlists`).
    ///
    /// # Errors
    /// Returns a classified failure on validation, auth, or network errors.
    fn create_playlist(&self, create: &PlaylistCreate) -> Fallible<PlaylistSummary>;

    /// Fetch one playlist with all of its ordered track ids (`GET /api/v1/playlists/{id}`).
    ///
    /// # Errors
    /// Returns a classified failure on network, auth, or `NotFound` errors.
    fn playlist(&self, playlist_id: &PlaylistId) -> Fallible<Playlist>;

    /// Patch a playlist with optimistic concurrency (`PATCH /api/v1/playlists/{id}`).
    ///
    /// # Errors
    /// Returns `Conflict` on `409 playlists.conflict`, `NotFound` on `404`, or a classified failure.
    fn update_playlist(
        &self,
        playlist_id: &PlaylistId,
        update: &PlaylistUpdate,
    ) -> Fallible<PlaylistSummary>;

    /// Delete a playlist (`DELETE /api/v1/playlists/{id}`).
    ///
    /// # Errors
    /// Returns a classified failure on `404`, auth, or network errors.
    fn delete_playlist(&self, playlist_id: &PlaylistId) -> Fallible;

    /// Fetch a time-seekable direct stream (`GET /api/v1/stream/{id}?offset_ms=...`).
    ///
    /// # Errors
    /// Returns a classified failure when timed streaming is unsupported or fails.
    fn stream_timed(&self, _track_id: &TrackId, _offset_ms: u64) -> Fallible<TimedStreamChunk> {
        Err(port_unavailable(
            "Timed streaming is not supported by this backend.",
        ))
    }

    /// Inspect live status of configured external providers (`GET /api/v1/providers`).
    ///
    /// # Errors
    /// Returns a classified failure when providers are unavailable or auth fails.
    fn providers(&self) -> Fallible<Vec<ProviderStatus>> {
        Err(providers_unsupported())
    }

    /// Start linking a user account for `provider` (`POST /api/v1/providers/{p}/link`).
    ///
    /// # Errors
    /// Returns a classified failure when linking cannot start.
    fn begin_provider_link(&self, _provider: &str, _method: Option<&str>) -> Fallible<LinkStart> {
        Err(providers_unsupported())
    }

    /// Complete account linking (`POST /api/v1/providers/{p}/link/complete`).
    ///
    /// # Errors
    /// Returns a classified failure when linking fails.
    fn complete_provider_link(
        &self,
        _provider: &str,
        _completion: &LinkCompletion,
    ) -> Fallible<ProviderStatus> {
        Err(providers_unsupported())
    }

    /// Unlink the user's account for `provider` (`DELETE /api/v1/providers/{p}`).
    ///
    /// # Errors
    /// Returns a classified failure when unlinking fails.
    fn unlink_provider(&self, _provider: &str) -> Fallible {
        Err(providers_unsupported())
    }

    /// Run an ephemeral search on one provider (`GET /api/v1/providers/{p}/search`).
    ///
    /// # Errors
    /// Returns a classified failure when provider search fails.
    fn provider_search(
        &self,
        _provider: &str,
        _query: &str,
        _limit: usize,
        _offset: usize,
    ) -> Fallible<ProviderSearchPage> {
        Err(providers_unsupported())
    }

    /// Browse a provider's remote collections (`GET /api/v1/providers/{p}/collections`).
    ///
    /// # Errors
    /// Returns a classified failure when browsing fails.
    fn provider_collections(
        &self,
        _provider: &str,
        _page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        Err(providers_unsupported())
    }

    /// Browse items inside a remote collection (`GET /api/v1/providers/{p}/collections/{id}/items`).
    ///
    /// # Errors
    /// Returns a classified failure when browsing fails.
    fn provider_collection_items(
        &self,
        _provider: &str,
        _collection_id: &str,
        _page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        Err(providers_unsupported())
    }

    /// Batch-fetch stored remote entities (`GET /api/v1/entities?ids=...&kind=...`).
    ///
    /// # Errors
    /// Returns a classified failure on network or auth errors.
    fn entities_batch(&self, _kind: EntityKind, _ids: &[String]) -> Fallible<Vec<FederatedEntity>> {
        Err(port_unavailable(
            "Federated entities are not supported by this backend.",
        ))
    }
}

fn providers_unsupported() -> Box<ClientFailure> {
    port_unavailable("External providers are not supported by this backend.")
}

fn port_unavailable(message: &str) -> Box<ClientFailure> {
    Box::new(ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::Internal,
        message,
    ))
}
