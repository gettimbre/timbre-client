//! `Backend` trait wiring for discovery, auth, sync, browsing, media, and activity.

use crate::client::{TimbreApiBackend, TransferOpts, encode_json_body, push_page_query};
use crate::events::{invalid_response, log_events};
use crate::wire::browse::{
    FolderWire, GenreWire, LibraryRootWire, LyricsListWire, SearchWire, convert_folder,
    convert_genre, convert_lyrics, convert_root, convert_search,
};
use crate::wire::catalog::{
    AlbumDetailWire, AlbumWire, ArtistDetailWire, ArtistWire, TrackWire, convert_album,
    convert_album_detail, convert_artist, convert_artist_detail, convert_track,
};
use crate::wire::sync::{SyncResponseWire, convert_sync_response};
use crate::wire::{
    CapabilitiesWire, LogoutWire, MeWire, PageWire, ScanRequestWire, ScanStatusWire, convert_page,
};
use http::Method;
use timbre_client_kernel::{
    Album, AlbumDetail, AlbumId, AlbumListQuery, ArtId, Artist, ArtistDetail, ArtistId,
    ArtworkFetch, AuthMe, Backend, Bookmark, Capabilities, ClientMediaCaps, EntityKind, Fallible,
    FavoriteKind, FederatedEntity, FolderFetch, FolderId, Genre, Level, LibraryRoot,
    LinkCompletion, LinkStart, LogValue, LogoutOutcome, LyricsTrack, NowPlayingReport, Page,
    PageQuery, PlayQueue, Playlist, PlaylistCreate, PlaylistId, PlaylistSummary, PlaylistUpdate,
    ProviderItem, ProviderSearchPage, ProviderStatus, SaveBookmark, SavePlayQueue, ScanStatus,
    ScrobbleReport, SearchQuery, SearchResults, StreamDecision, StreamHead, StreamRangeChunk,
    SyncRequest, SyncResponse, TimedStreamChunk, Track, TrackId, TranscodeRequest,
    TranscodeStreamChunk,
};

impl Backend for TimbreApiBackend {
    fn capabilities(&self) -> Fallible<Capabilities> {
        let url = self.url(&["capabilities"])?;
        let wire: CapabilitiesWire = self.send_json(Method::GET, url, Vec::new(), false)?;
        Ok(wire.into_domain())
    }

    fn auth_me(&self) -> Fallible<AuthMe> {
        let url = self.url(&["auth", "me"])?;
        let wire: MeWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        Ok(wire.into_domain())
    }

    fn logout(&self) -> Fallible<LogoutOutcome> {
        let url = self.url(&["auth", "logout"])?;
        let wire: LogoutWire = self.send_json(Method::POST, url, b"{}".to_vec(), true)?;
        let outcome: LogoutOutcome = wire.into();
        if self
            .logger()
            .enabled(Level::Info, log_events::LOGOUT_COMPLETED)
        {
            self.logger().emit(
                Level::Info,
                log_events::LOGOUT_COMPLETED,
                &[("revoked", outcome.revoked.log_value())],
            );
        }
        Ok(outcome)
    }

    fn sync(&self, req: &SyncRequest) -> Fallible<SyncResponse> {
        let mut url = self.url(&["sync"])?;
        {
            let mut pairs = url.query_pairs_mut();
            if let Some(cur) = req.catalog_since {
                pairs.append_pair("catalog_since", &cur.encode());
            }
            if let Some(cur) = req.playlists_since {
                pairs.append_pair("playlists_since", &cur.encode());
            }
            if let Some(cur) = req.activity_since {
                pairs.append_pair("activity_since", &cur.encode());
            }
            if let Some(cur) = req.entities_since {
                pairs.append_pair("entities_since", &cur.encode());
            }
            if req.limit > 0 {
                pairs.append_pair("limit", &req.limit.to_string());
            }
        }
        let wire: SyncResponseWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_sync_response(wire)
    }

    fn albums(&self, query: &AlbumListQuery) -> Fallible<Page<Album>> {
        let mut url = self.url(&["albums"])?;
        push_page_query(&mut url, &query.page);
        {
            let mut pairs = url.query_pairs_mut();
            if let Some(sort) = query.sort {
                pairs.append_pair("sort", sort.as_str());
            }
            if let Some(genre) = query.genre.as_deref() {
                pairs.append_pair("genre", genre);
            }
            if let Some(from) = query.from_year {
                pairs.append_pair("from_year", &from.to_string());
            }
            if let Some(to) = query.to_year {
                pairs.append_pair("to_year", &to.to_string());
            }
            if let Some(artist) = query.artist_id.as_ref() {
                pairs.append_pair("artist_id", artist.as_str());
            }
            if let Some(starred) = query.starred {
                pairs.append_pair("starred", if starred { "true" } else { "false" });
            }
        }
        let wire: PageWire<AlbumWire> = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_page(wire, convert_album)
    }

    fn album(&self, album_id: &AlbumId, page: &PageQuery) -> Fallible<AlbumDetail> {
        let mut url = self.url(&["albums", album_id.as_str()])?;
        push_page_query(&mut url, page);
        let wire: AlbumDetailWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_album_detail(wire)
    }

    fn artists(&self, page: &PageQuery) -> Fallible<Page<Artist>> {
        let mut url = self.url(&["artists"])?;
        push_page_query(&mut url, page);
        let wire: PageWire<ArtistWire> = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_page(wire, convert_artist)
    }

    fn artist(&self, artist_id: &ArtistId, page: &PageQuery) -> Fallible<ArtistDetail> {
        let mut url = self.url(&["artists", artist_id.as_str()])?;
        push_page_query(&mut url, page);
        let wire: ArtistDetailWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_artist_detail(wire)
    }

    fn artist_tracks(&self, artist_id: &ArtistId, page: &PageQuery) -> Fallible<Page<Track>> {
        let mut url = self.url(&["artists", artist_id.as_str(), "tracks"])?;
        push_page_query(&mut url, page);
        let wire: PageWire<TrackWire> = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_page(wire, convert_track)
    }

    fn track(&self, track_id: &TrackId) -> Fallible<Track> {
        let url = self.url(&["tracks", track_id.as_str()])?;
        let wire: TrackWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_track(wire)
    }

    fn lyrics(&self, track_id: &TrackId) -> Fallible<Vec<LyricsTrack>> {
        let url = self.url(&["tracks", track_id.as_str(), "lyrics"])?;
        let wire: LyricsListWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        Ok(convert_lyrics(wire))
    }

    fn genres(&self, page: &PageQuery) -> Fallible<Page<Genre>> {
        let mut url = self.url(&["genres"])?;
        push_page_query(&mut url, page);
        let wire: PageWire<GenreWire> = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_page(wire, |g| Ok(convert_genre(g)))
    }

    fn search(&self, query: &SearchQuery) -> Fallible<SearchResults> {
        let mut url = self.url(&["search"])?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("q", &query.query);
            if let Some(v) = query.artist_limit {
                pairs.append_pair("artist_limit", &v.to_string());
            }
            if let Some(v) = query.album_limit {
                pairs.append_pair("album_limit", &v.to_string());
            }
            if let Some(v) = query.track_limit {
                pairs.append_pair("track_limit", &v.to_string());
            }
            if let Some(v) = query.artist_offset {
                pairs.append_pair("artist_offset", &v.to_string());
            }
            if let Some(v) = query.album_offset {
                pairs.append_pair("album_offset", &v.to_string());
            }
            if let Some(v) = query.track_offset {
                pairs.append_pair("track_offset", &v.to_string());
            }
        }
        let wire: SearchWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_search(wire)
    }

    fn folder_roots(&self, page: &PageQuery) -> Fallible<Page<LibraryRoot>> {
        let mut url = self.url(&["folders"])?;
        push_page_query(&mut url, page);
        let wire: PageWire<LibraryRootWire> = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_page(wire, convert_root)
    }

    fn folder(
        &self,
        folder_id: &FolderId,
        if_modified_since: Option<u64>,
        page: &PageQuery,
    ) -> Fallible<FolderFetch> {
        let mut url = self.url(&["folders", folder_id.as_str()])?;
        push_page_query(&mut url, page);
        if let Some(ver) = if_modified_since {
            url.query_pairs_mut()
                .append_pair("if_modified_since", &ver.to_string());
        }
        let path = url.path().to_owned();
        let resp = self.send_raw(
            Method::GET,
            url,
            Vec::new(),
            Vec::new(),
            true,
            TransferOpts::default(),
        )?;
        if resp.status == 304 {
            return Ok(FolderFetch::NotModified);
        }
        if !(200..300).contains(&resp.status) {
            return Err(self.log_and_classify(&path, resp.status, &resp.body));
        }
        let wire: FolderWire =
            serde_json::from_slice(&resp.body).map_err(|err| invalid_response(err.to_string()))?;
        Ok(FolderFetch::Changed(convert_folder(wire)?))
    }

    fn scan_status(&self) -> Fallible<ScanStatus> {
        let url = self.url(&["library", "scan"])?;
        let wire: ScanStatusWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        Ok(wire.into())
    }

    fn start_scan(&self, full: bool) -> Fallible<ScanStatus> {
        let url = self.url(&["library", "scan"])?;
        let body = encode_json_body(&ScanRequestWire { full })?;
        let wire: ScanStatusWire = self.send_json(Method::POST, url, body, true)?;
        Ok(wire.into())
    }

    fn artwork(
        &self,
        art_id: &ArtId,
        size_px: Option<u32>,
        if_none_match: Option<&str>,
    ) -> Fallible<ArtworkFetch> {
        self.fetch_artwork(art_id, size_px, if_none_match)
    }

    fn stream_decision(
        &self,
        track_id: &TrackId,
        caps: &ClientMediaCaps,
    ) -> Fallible<StreamDecision> {
        self.fetch_stream_decision(track_id, caps)
    }

    fn stream_head(&self, track_id: &TrackId) -> Fallible<StreamHead> {
        self.fetch_stream_head(track_id)
    }

    fn stream_range(
        &self,
        track_id: &TrackId,
        start: u64,
        end_inclusive: u64,
        if_range: Option<&str>,
    ) -> Fallible<StreamRangeChunk> {
        self.fetch_stream_range(track_id, start, end_inclusive, if_range)
    }

    fn stream_transcode(
        &self,
        track_id: &TrackId,
        req: &TranscodeRequest,
    ) -> Fallible<TranscodeStreamChunk> {
        self.fetch_stream_transcode(track_id, req)
    }

    fn now_playing(&self, report: &NowPlayingReport) -> Fallible {
        self.post_now_playing(report)
    }

    fn scrobble(&self, report: &ScrobbleReport) -> Fallible {
        self.post_scrobble(report)
    }

    fn set_favorite(&self, kind: FavoriteKind, entity_id: &str, starred: bool) -> Fallible {
        self.mutate_favorite(kind, entity_id, starred)
    }

    fn set_rating(&self, kind: FavoriteKind, entity_id: &str, rating: Option<u8>) -> Fallible {
        self.mutate_rating(kind, entity_id, rating)
    }

    fn play_queue(&self) -> Fallible<Option<PlayQueue>> {
        self.fetch_play_queue()
    }

    fn save_play_queue(&self, queue: &SavePlayQueue) -> Fallible {
        self.put_play_queue(queue)
    }

    fn delete_play_queue(&self) -> Fallible {
        self.clear_play_queue()
    }

    fn bookmarks(&self, page: &PageQuery) -> Fallible<Page<Bookmark>> {
        self.list_bookmarks(page)
    }

    fn save_bookmark(&self, track_id: &TrackId, bookmark: &SaveBookmark) -> Fallible {
        self.put_bookmark(track_id, bookmark)
    }

    fn delete_bookmark(&self, track_id: &TrackId) -> Fallible {
        self.remove_bookmark(track_id)
    }

    fn playlists(&self, owner: Option<&str>, page: &PageQuery) -> Fallible<Page<PlaylistSummary>> {
        self.list_playlists(owner, page)
    }

    fn create_playlist(&self, create: &PlaylistCreate) -> Fallible<PlaylistSummary> {
        self.post_playlist(create)
    }

    fn playlist(&self, playlist_id: &PlaylistId) -> Fallible<Playlist> {
        self.fetch_hydrated_playlist(playlist_id)
    }

    fn update_playlist(
        &self,
        playlist_id: &PlaylistId,
        update: &PlaylistUpdate,
    ) -> Fallible<PlaylistSummary> {
        self.patch_playlist(playlist_id, update)
    }

    fn delete_playlist(&self, playlist_id: &PlaylistId) -> Fallible {
        self.remove_playlist(playlist_id)
    }

    fn stream_timed(&self, track_id: &TrackId, offset_ms: u64) -> Fallible<TimedStreamChunk> {
        self.fetch_stream_timed(track_id, offset_ms)
    }

    fn providers(&self) -> Fallible<Vec<ProviderStatus>> {
        self.list_providers()
    }

    fn begin_provider_link(&self, provider: &str, method: Option<&str>) -> Fallible<LinkStart> {
        self.post_begin_provider_link(provider, method)
    }

    fn complete_provider_link(
        &self,
        provider: &str,
        completion: &LinkCompletion,
    ) -> Fallible<ProviderStatus> {
        self.post_complete_provider_link(provider, completion)
    }

    fn unlink_provider(&self, provider: &str) -> Fallible {
        self.delete_provider_link(provider)
    }

    fn provider_search(
        &self,
        provider: &str,
        query: &str,
        limit: usize,
        offset: usize,
    ) -> Fallible<ProviderSearchPage> {
        self.fetch_provider_search(provider, query, limit, offset)
    }

    fn provider_collections(
        &self,
        provider: &str,
        page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        self.fetch_provider_collections(provider, page)
    }

    fn provider_collection_items(
        &self,
        provider: &str,
        collection_id: &str,
        page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        self.fetch_provider_collection_items(provider, collection_id, page)
    }

    fn entities_batch(&self, kind: EntityKind, ids: &[String]) -> Fallible<Vec<FederatedEntity>> {
        self.fetch_entities_batch(kind, ids)
    }
}
