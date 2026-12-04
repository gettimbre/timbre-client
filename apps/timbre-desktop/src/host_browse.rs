//! Mirror catalog reads and multi-domain sync execution for `DesktopHost`.

use crate::events::failures;
use crate::host::DesktopHost;
use timbre_client_core::SyncCoordinator;
use timbre_client_kernel::{
    Album, AlbumDetail, AlbumId, AlbumListQuery, AlbumSort, Artist, ArtistDetail, ArtistId,
    Backend, CacheStore, ClientFailure, Fallible, Page, PageQuery, Playlist, PlaylistId,
    PlaylistSummary, RecoveryKind, Track, TrackId,
};
use timbre_ui_gpui::host::{FavoritesSnapshot, SyncSummary};

impl DesktopHost {
    pub(crate) fn sync_now_impl(&self) -> Fallible<SyncSummary> {
        let (server_id, backend) = self.require_online_backend()?;
        self.flush_outbox_best_effort();
        let report = SyncCoordinator::default().sync_all(
            &server_id,
            backend.as_ref(),
            self.storage.as_ref(),
            self.logger.as_ref(),
        )?;
        Ok(SyncSummary {
            catalog_pages: report.catalog_pages,
            playlist_pages: report.playlist_pages,
            activity_pages: report.activity_pages,
            tracks_pruned: report.tracks_pruned,
        })
    }

    pub(crate) fn list_albums_impl(&self, sort: AlbumSort) -> Fallible<Vec<Album>> {
        let (server_id, backend_opt) = self.active_backend()?;
        let local = self.storage.list_albums(&server_id, sort)?;
        if !local.is_empty() {
            return Ok(local);
        }
        if let Some(backend) = backend_opt {
            let page = backend.albums(&AlbumListQuery {
                sort: Some(sort),
                ..AlbumListQuery::default()
            })?;
            return Ok(page.items);
        }
        Ok(local)
    }

    pub(crate) fn album_detail_impl(&self, album_id: &AlbumId) -> Fallible<AlbumDetail> {
        let (server_id, backend_opt) = self.active_backend()?;
        if let Some(album) = self.storage.album(&server_id, album_id)? {
            let tracks = self.storage.album_tracks(&server_id, album_id)?;
            if !tracks.is_empty() || backend_opt.is_none() {
                let count = tracks.len();
                return Ok(AlbumDetail {
                    album,
                    tracks: Page {
                        items: tracks,
                        offset: 0,
                        limit: count,
                        has_more: false,
                        next_cursor: None,
                    },
                });
            }
        }
        if let Some(backend) = backend_opt {
            return backend.album(album_id, &PageQuery::default());
        }
        Err(Box::new(ClientFailure::new(
            failures::SERVER_NOT_FOUND,
            RecoveryKind::NotFound,
            "Album was not found in the local mirror.",
        )))
    }

    pub(crate) fn list_artists_impl(&self) -> Fallible<Vec<Artist>> {
        let (server_id, backend_opt) = self.active_backend()?;
        let local = self.storage.list_artists(&server_id)?;
        if !local.is_empty() {
            return Ok(local);
        }
        if let Some(backend) = backend_opt {
            return Ok(backend.artists(&PageQuery::default())?.items);
        }
        Ok(local)
    }

    pub(crate) fn artist_detail_impl(
        &self,
        artist_id: &ArtistId,
    ) -> Fallible<(ArtistDetail, Vec<Track>)> {
        let (server_id, backend_opt) = self.active_backend()?;
        if let Some(artist) = self.storage.artist(&server_id, artist_id)? {
            let albums = self.storage.artist_albums(&server_id, artist_id)?;
            let tracks = self.storage.artist_tracks(&server_id, artist_id)?;
            if !albums.is_empty() || !tracks.is_empty() || backend_opt.is_none() {
                let limit = albums.len();
                return Ok((
                    ArtistDetail {
                        artist,
                        albums: Page {
                            items: albums,
                            offset: 0,
                            limit,
                            has_more: false,
                            next_cursor: None,
                        },
                    },
                    tracks,
                ));
            }
        }
        if let Some(backend) = backend_opt {
            let detail = backend.artist(artist_id, &PageQuery::default())?;
            let tracks = backend
                .artist_tracks(artist_id, &PageQuery::default())?
                .items;
            return Ok((detail, tracks));
        }
        Err(Box::new(ClientFailure::new(
            failures::SERVER_NOT_FOUND,
            RecoveryKind::NotFound,
            "Artist was not found in the local mirror.",
        )))
    }

    pub(crate) fn list_favorites_impl(&self) -> Fallible<FavoritesSnapshot> {
        let server_id = self.active_server_id()?;
        let (albums, tracks) = self.storage.list_favorites(&server_id)?;
        let favorite_ids = self.storage.list_favorite_ids(&server_id)?;
        Ok(FavoritesSnapshot {
            albums,
            tracks,
            favorite_ids,
        })
    }

    pub(crate) fn list_playlists_impl(&self) -> Fallible<Vec<PlaylistSummary>> {
        let (server_id, backend_opt) = self.active_backend()?;
        let local = self.storage.list_playlists(&server_id)?;
        if !local.is_empty() {
            return Ok(local);
        }
        if let Some(backend) = backend_opt {
            return Ok(backend.playlists(None, &PageQuery::default())?.items);
        }
        Ok(local)
    }

    pub(crate) fn playlist_detail_impl(
        &self,
        playlist_id: &PlaylistId,
    ) -> Fallible<(Playlist, Vec<Track>)> {
        let (server_id, backend_opt) = self.active_backend()?;
        let playlist = match self.storage.playlist(&server_id, playlist_id)? {
            Some(pl) if !pl.track_ids.is_empty() || pl.summary.song_count == 0 => pl,
            _ => {
                let backend = backend_opt.as_ref().ok_or_else(failures::offline_only)?;
                let hydrated = backend.playlist(playlist_id)?;
                let _ = self.storage.save_hydrated_playlist(&server_id, &hydrated);
                hydrated
            }
        };
        let mut tracks = Vec::with_capacity(playlist.track_ids.len());
        for track_id in &playlist.track_ids {
            if let Some(track) = self.track_by_id_impl(track_id)? {
                tracks.push(track);
            }
        }
        Ok((playlist, tracks))
    }

    pub(crate) fn track_by_id_impl(&self, track_id: &TrackId) -> Fallible<Option<Track>> {
        let (server_id, backend_opt) = self.active_backend()?;
        if let Some(track) = self.storage.track(&server_id, track_id)? {
            return Ok(Some(track));
        }
        if let Some(backend) = backend_opt {
            match backend.track(track_id) {
                Ok(track) => return Ok(Some(track)),
                Err(err) if err.recovery == RecoveryKind::NotFound => return Ok(None),
                Err(err) => return Err(err),
            }
        }
        Ok(None)
    }
}
