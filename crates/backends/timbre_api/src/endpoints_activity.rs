//! Activity, favorites, ratings, play queue, bookmarks, and playlist HTTP endpoints.

use crate::client::{TimbreApiBackend, encode_json_body, push_page_query};
use crate::events::{failures, invalid_response};
use crate::wire::activity::{
    BookmarkWire, CreatePlaylistRequestWire, NowPlayingRequestWire, PlayQueueResponseWire,
    PlaylistDetailWire, PlaylistSummaryWire, SaveBookmarkRequestWire, SavePlayQueueRequestWire,
    ScrobbleRequestWire, SetRatingRequestWire, UpdatePlaylistRequestWire, convert_bookmark,
    convert_play_queue, convert_playlist_summary,
};
use crate::wire::{PageWire, convert_page};
use http::Method;
use timbre_client_kernel::{
    Bookmark, ClientFailure, Fallible, FavoriteKind, NowPlayingReport, Page, PageQuery, PlayQueue,
    Playlist, PlaylistCreate, PlaylistId, PlaylistSummary, PlaylistUpdate, RecoveryKind,
    SaveBookmark, SavePlayQueue, ScrobbleReport, TrackId, is_valid_id,
};

const MAX_PLAYLIST_PAGES: usize = 512;
const MAX_PLAYLIST_TRACKS: usize = 100_000;

impl TimbreApiBackend {
    pub(crate) fn post_now_playing(&self, report: &NowPlayingReport) -> Fallible {
        let url = self.url(&["activity", "now-playing"])?;
        let body = encode_json_body(&NowPlayingRequestWire::from(report))?;
        self.send_empty(Method::POST, url, body, true)
    }

    pub(crate) fn post_scrobble(&self, report: &ScrobbleReport) -> Fallible {
        let url = self.url(&["activity", "scrobble"])?;
        let body = encode_json_body(&ScrobbleRequestWire::from(report))?;
        self.send_empty(Method::POST, url, body, true)
    }

    pub(crate) fn mutate_favorite(
        &self,
        kind: FavoriteKind,
        entity_id: &str,
        starred: bool,
    ) -> Fallible {
        if !is_valid_id(entity_id) {
            return Err(Box::new(ClientFailure::new(
                failures::REQUEST_REJECTED,
                RecoveryKind::Internal,
                "Invalid favorite entity identifier.",
            )));
        }
        let url = self.url(&["favorites", kind.as_str(), entity_id])?;
        let method = if starred { Method::PUT } else { Method::DELETE };
        self.send_empty(method, url, Vec::new(), true)
    }

    pub(crate) fn mutate_rating(
        &self,
        kind: FavoriteKind,
        entity_id: &str,
        rating: Option<u8>,
    ) -> Fallible {
        if !is_valid_id(entity_id) {
            return Err(Box::new(ClientFailure::new(
                failures::REQUEST_REJECTED,
                RecoveryKind::Internal,
                "Invalid rating entity identifier.",
            )));
        }
        let url = self.url(&["ratings", kind.as_str(), entity_id])?;
        match rating {
            Some(value) => {
                let body = encode_json_body(&SetRatingRequestWire { rating: value })?;
                self.send_empty(Method::PUT, url, body, true)
            }
            None => self.send_empty(Method::DELETE, url, Vec::new(), true),
        }
    }

    pub(crate) fn fetch_play_queue(&self) -> Fallible<Option<PlayQueue>> {
        let url = self.url(&["play-queue"])?;
        let wire: PlayQueueResponseWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        wire.queue.map(convert_play_queue).transpose()
    }

    pub(crate) fn put_play_queue(&self, queue: &SavePlayQueue) -> Fallible {
        let url = self.url(&["play-queue"])?;
        let body = encode_json_body(&SavePlayQueueRequestWire::from(queue))?;
        self.send_empty(Method::PUT, url, body, true)
    }

    pub(crate) fn clear_play_queue(&self) -> Fallible {
        let url = self.url(&["play-queue"])?;
        self.send_empty(Method::DELETE, url, Vec::new(), true)
    }

    pub(crate) fn list_bookmarks(&self, page: &PageQuery) -> Fallible<Page<Bookmark>> {
        let mut url = self.url(&["bookmarks"])?;
        push_page_query(&mut url, page);
        let wire: PageWire<BookmarkWire> = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_page(wire, convert_bookmark)
    }

    pub(crate) fn put_bookmark(&self, track_id: &TrackId, bookmark: &SaveBookmark) -> Fallible {
        let url = self.url(&["bookmarks", track_id.as_str()])?;
        let body = encode_json_body(&SaveBookmarkRequestWire::from(bookmark))?;
        self.send_empty(Method::PUT, url, body, true)
    }

    pub(crate) fn remove_bookmark(&self, track_id: &TrackId) -> Fallible {
        let url = self.url(&["bookmarks", track_id.as_str()])?;
        self.send_empty(Method::DELETE, url, Vec::new(), true)
    }

    pub(crate) fn list_playlists(
        &self,
        owner: Option<&str>,
        page: &PageQuery,
    ) -> Fallible<Page<PlaylistSummary>> {
        let mut url = self.url(&["playlists"])?;
        push_page_query(&mut url, page);
        if let Some(owner_name) = owner {
            url.query_pairs_mut().append_pair("owner", owner_name);
        }
        let wire: PageWire<PlaylistSummaryWire> =
            self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_page(wire, convert_playlist_summary)
    }

    pub(crate) fn post_playlist(&self, create: &PlaylistCreate) -> Fallible<PlaylistSummary> {
        let url = self.url(&["playlists"])?;
        let body = encode_json_body(&CreatePlaylistRequestWire::from(create))?;
        let wire: PlaylistSummaryWire = self.send_json(Method::POST, url, body, true)?;
        convert_playlist_summary(wire)
    }

    pub(crate) fn fetch_hydrated_playlist(&self, playlist_id: &PlaylistId) -> Fallible<Playlist> {
        let mut all_tracks = Vec::new();
        let mut summary = None;
        let mut cursor: Option<String> = None;
        let mut finished = false;
        for _ in 0..MAX_PLAYLIST_PAGES {
            let mut url = self.url(&["playlists", playlist_id.as_str()])?;
            if let Some(cur) = cursor.as_deref() {
                url.query_pairs_mut().append_pair("cursor", cur);
            }
            let wire: PlaylistDetailWire = self.send_json(Method::GET, url, Vec::new(), true)?;
            if summary.is_none() {
                summary = Some(convert_playlist_summary(wire.playlist)?);
            }
            let page_empty = wire.track_ids.items.is_empty();
            if all_tracks.len().saturating_add(wire.track_ids.items.len()) > MAX_PLAYLIST_TRACKS {
                return Err(invalid_response(
                    "playlist hydration exceeded maximum track count",
                ));
            }
            for raw_id in wire.track_ids.items {
                all_tracks.push(
                    TrackId::new(raw_id)
                        .map_err(|_| invalid_response("invalid playlist track_id"))?,
                );
            }
            if !wire.track_ids.has_more {
                finished = true;
                break;
            }
            let next_cursor = wire
                .track_ids
                .next_cursor
                .ok_or_else(|| invalid_response("playlist has_more=true without next_cursor"))?;
            if page_empty {
                return Err(invalid_response(
                    "playlist returned empty page while reporting has_more=true",
                ));
            }
            if cursor.as_deref() == Some(next_cursor.as_str()) {
                return Err(invalid_response(
                    "playlist pagination stalled on identical cursor",
                ));
            }
            cursor = Some(next_cursor);
        }
        if !finished {
            return Err(invalid_response(
                "playlist hydration exceeded maximum page limit with has_more=true",
            ));
        }
        let summary =
            summary.ok_or_else(|| invalid_response("playlist response returned no summary"))?;
        Ok(Playlist {
            summary,
            track_ids: all_tracks,
        })
    }

    pub(crate) fn patch_playlist(
        &self,
        playlist_id: &PlaylistId,
        update: &PlaylistUpdate,
    ) -> Fallible<PlaylistSummary> {
        let url = self.url(&["playlists", playlist_id.as_str()])?;
        let body = encode_json_body(&UpdatePlaylistRequestWire::from(update))?;
        let wire: PlaylistSummaryWire = self.send_json(Method::PATCH, url, body, true)?;
        convert_playlist_summary(wire)
    }

    pub(crate) fn remove_playlist(&self, playlist_id: &PlaylistId) -> Fallible {
        let url = self.url(&["playlists", playlist_id.as_str()])?;
        self.send_empty(Method::DELETE, url, Vec::new(), true)
    }
}
