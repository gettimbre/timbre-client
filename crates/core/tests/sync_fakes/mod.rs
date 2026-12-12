//! In-memory fake `Backend` and fixtures for deterministic `SyncCoordinator` tests.
#![allow(
    dead_code,
    reason = "shared fixture helpers across sync and sync_federation integration test targets"
)]

mod cache;

pub(crate) use cache::FakeCache;

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};
use timbre_client_kernel::{
    Album, AlbumDetail, AlbumId, AlbumListQuery, ArtId, Artist, ArtistDetail, ArtistId,
    ArtworkFetch, AuthMe, Backend, Bookmark, Capabilities, ClientFailure, ClientMediaCaps,
    EntityKind, FailureCode, Fallible, FavoriteKind, FederatedEntity, FolderFetch, FolderId, Genre,
    LibraryRoot, LogoutOutcome, LyricsTrack, NowPlayingReport, Page, PageQuery, PlayQueue,
    Playlist, PlaylistCreate, PlaylistId, PlaylistSummary, PlaylistUpdate, RecoveryKind,
    ReplayGain, SaveBookmark, SavePlayQueue, ScanStatus, ScrobbleReport, SearchQuery,
    SearchResults, StreamDecision, StreamHead, StreamRangeChunk, SyncRequest, SyncResponse, Track,
    TrackId, TranscodeRequest, TranscodeStreamChunk,
};

const TEST_ERR: FailureCode = FailureCode::new("core.test_stub_err");

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn track(id: &str, title: &str, validator: Option<&str>) -> Track {
    let Ok(track_id) = TrackId::new(id) else {
        unreachable!();
    };
    let Ok(album_id) = AlbumId::new("al-1") else {
        unreachable!();
    };
    Track {
        id: track_id,
        title: title.to_owned(),
        sort_name: None,
        album_id,
        album: "Album One".to_owned(),
        display_artist: "Artist One".to_owned(),
        display_album_artist: "Artist One".to_owned(),
        display_composer: String::new(),
        credits: Vec::new(),
        track_number: Some(1),
        disc_number: Some(1),
        year: Some(2025),
        genres: Vec::new(),
        musicbrainz_id: None,
        isrc: Vec::new(),
        moods: Vec::new(),
        bpm: None,
        comment: None,
        media_type: None,
        explicit_status: None,
        movements: Vec::new(),
        groupings: Vec::new(),
        works: Vec::new(),
        show_movement: None,
        replay_gain: ReplayGain::default(),
        cover_art_id: None,
        duration_ms: 180_000,
        size: 1024,
        bitrate_kbps: Some(1000),
        sample_rate: Some(48_000),
        channels: Some(2),
        bit_depth: Some(16),
        suffix: "flac".to_owned(),
        container: Some("flac".to_owned()),
        codec: Some("flac".to_owned()),
        validator: validator.map(str::to_owned),
        created_at_ms: 1_000,
    }
}

pub(crate) fn playlist_summary(id: &str, name: &str, updated_at_ms: u64) -> PlaylistSummary {
    let Ok(playlist_id) = PlaylistId::new(id) else {
        unreachable!();
    };
    PlaylistSummary {
        id: playlist_id,
        name: name.to_owned(),
        comment: None,
        owner: "alice".to_owned(),
        public: false,
        song_count: 1,
        duration_ms: 180_000,
        created_at_ms: 1_000,
        updated_at_ms,
    }
}

#[derive(Default)]
pub(crate) struct FakeBackend {
    pub(crate) capabilities: Mutex<Option<Capabilities>>,
    pub(crate) sync_pages: Mutex<VecDeque<SyncResponse>>,
    pub(crate) seen_requests: Mutex<Vec<SyncRequest>>,
    pub(crate) playlists: Mutex<BTreeMap<PlaylistId, Playlist>>,
    pub(crate) playlist_fetches: Mutex<Vec<PlaylistId>>,
    pub(crate) fail_next_playlist_503: Mutex<bool>,
    pub(crate) batch_entities: Mutex<BTreeMap<String, FederatedEntity>>,
    pub(crate) batch_fetches: Mutex<Vec<Vec<String>>>,
}

impl FakeBackend {
    pub(crate) fn set_capabilities(&self, caps: Capabilities) {
        *lock(&self.capabilities) = Some(caps);
    }

    pub(crate) fn push_sync(&self, page: SyncResponse) {
        lock(&self.sync_pages).push_back(page);
    }

    pub(crate) fn set_playlist(&self, playlist: Playlist) {
        lock(&self.playlists).insert(playlist.summary.id.clone(), playlist);
    }

    pub(crate) fn set_batch_entity(&self, entity: FederatedEntity) {
        lock(&self.batch_entities).insert(entity.id.clone(), entity);
    }

    pub(crate) fn fail_next_playlist_with_503(&self) {
        *lock(&self.fail_next_playlist_503) = true;
    }
}

fn stub_err() -> Box<ClientFailure> {
    Box::new(ClientFailure::new(
        TEST_ERR,
        RecoveryKind::Internal,
        "unused test stub",
    ))
}

impl timbre_client_kernel::ProviderCatalog for FakeBackend {}
impl timbre_client_kernel::ProviderSetupPort for FakeBackend {}

impl Backend for FakeBackend {
    fn capabilities(&self) -> Fallible<Capabilities> {
        lock(&self.capabilities).clone().ok_or_else(stub_err)
    }
    fn auth_me(&self) -> Fallible<AuthMe> {
        Err(stub_err())
    }
    fn logout(&self) -> Fallible<LogoutOutcome> {
        Err(stub_err())
    }
    fn sync(&self, req: &SyncRequest) -> Fallible<SyncResponse> {
        lock(&self.seen_requests).push(*req);
        lock(&self.sync_pages).pop_front().ok_or_else(stub_err)
    }
    fn albums(&self, _: &AlbumListQuery) -> Fallible<Page<Album>> {
        Err(stub_err())
    }
    fn album(&self, _: &AlbumId, _: &PageQuery) -> Fallible<AlbumDetail> {
        Err(stub_err())
    }
    fn artists(&self, _: &PageQuery) -> Fallible<Page<Artist>> {
        Err(stub_err())
    }
    fn artist(&self, _: &ArtistId, _: &PageQuery) -> Fallible<ArtistDetail> {
        Err(stub_err())
    }
    fn artist_tracks(&self, _: &ArtistId, _: &PageQuery) -> Fallible<Page<Track>> {
        Err(stub_err())
    }
    fn track(&self, _: &TrackId) -> Fallible<Track> {
        Err(stub_err())
    }
    fn lyrics(&self, _: &TrackId) -> Fallible<Vec<LyricsTrack>> {
        Err(stub_err())
    }
    fn genres(&self, _: &PageQuery) -> Fallible<Page<Genre>> {
        Err(stub_err())
    }
    fn search(&self, _: &SearchQuery) -> Fallible<SearchResults> {
        Err(stub_err())
    }
    fn folder_roots(&self, _: &PageQuery) -> Fallible<Page<LibraryRoot>> {
        Err(stub_err())
    }
    fn folder(&self, _: &FolderId, _: Option<u64>, _: &PageQuery) -> Fallible<FolderFetch> {
        Err(stub_err())
    }
    fn scan_status(&self) -> Fallible<ScanStatus> {
        Err(stub_err())
    }
    fn start_scan(&self, _: bool) -> Fallible<ScanStatus> {
        Err(stub_err())
    }
    fn artwork(&self, _: &ArtId, _: Option<u32>, _: Option<&str>) -> Fallible<ArtworkFetch> {
        Err(stub_err())
    }
    fn stream_decision(&self, _: &TrackId, _: &ClientMediaCaps) -> Fallible<StreamDecision> {
        Err(stub_err())
    }
    fn stream_head(&self, _: &TrackId) -> Fallible<StreamHead> {
        Err(stub_err())
    }
    fn stream_range(
        &self,
        _: &TrackId,
        _: u64,
        _: u64,
        _: Option<&str>,
    ) -> Fallible<StreamRangeChunk> {
        Err(stub_err())
    }
    fn stream_transcode(
        &self,
        _: &TrackId,
        _: &TranscodeRequest,
    ) -> Fallible<TranscodeStreamChunk> {
        Err(stub_err())
    }
    fn now_playing(&self, _: &NowPlayingReport) -> Fallible {
        Err(stub_err())
    }
    fn scrobble(&self, _: &ScrobbleReport) -> Fallible {
        Err(stub_err())
    }
    fn set_favorite(&self, _: FavoriteKind, _: &str, _: bool) -> Fallible {
        Err(stub_err())
    }
    fn set_rating(&self, _: FavoriteKind, _: &str, _: Option<u8>) -> Fallible {
        Err(stub_err())
    }
    fn play_queue(&self) -> Fallible<Option<PlayQueue>> {
        Err(stub_err())
    }
    fn save_play_queue(&self, _: &SavePlayQueue) -> Fallible {
        Err(stub_err())
    }
    fn delete_play_queue(&self) -> Fallible {
        Err(stub_err())
    }
    fn bookmarks(&self, _: &PageQuery) -> Fallible<Page<Bookmark>> {
        Err(stub_err())
    }
    fn save_bookmark(&self, _: &TrackId, _: &SaveBookmark) -> Fallible {
        Err(stub_err())
    }
    fn delete_bookmark(&self, _: &TrackId) -> Fallible {
        Err(stub_err())
    }
    fn playlists(&self, _: Option<&str>, _: &PageQuery) -> Fallible<Page<PlaylistSummary>> {
        Err(stub_err())
    }
    fn create_playlist(&self, _: &PlaylistCreate) -> Fallible<PlaylistSummary> {
        Err(stub_err())
    }
    fn playlist(&self, playlist_id: &PlaylistId) -> Fallible<Playlist> {
        lock(&self.playlist_fetches).push(playlist_id.clone());
        let should_fail = {
            let mut flag = lock(&self.fail_next_playlist_503);
            let cur = *flag;
            *flag = false;
            cur
        };
        if should_fail {
            return Err(Box::new(
                ClientFailure::new(
                    TEST_ERR,
                    RecoveryKind::ServerUnreachable,
                    "transient 503 during playlist hydration",
                )
                .with_http_status(503),
            ));
        }
        lock(&self.playlists)
            .get(playlist_id)
            .cloned()
            .ok_or_else(|| {
                Box::new(ClientFailure::new(
                    TEST_ERR,
                    RecoveryKind::NotFound,
                    "playlist not found",
                ))
            })
    }
    fn update_playlist(&self, _: &PlaylistId, _: &PlaylistUpdate) -> Fallible<PlaylistSummary> {
        Err(stub_err())
    }
    fn delete_playlist(&self, _: &PlaylistId) -> Fallible {
        Err(stub_err())
    }
    fn entities_batch(&self, _: EntityKind, ids: &[String]) -> Fallible<Vec<FederatedEntity>> {
        lock(&self.batch_fetches).push(ids.to_vec());
        let map = lock(&self.batch_entities);
        Ok(ids.iter().filter_map(|id| map.get(id).cloned()).collect())
    }
}
