//! Mirror catalog reads and multi-domain sync execution for `DesktopHost`.

use crate::events::failures;
use crate::host::DesktopHost;
use std::collections::HashSet;
use std::sync::PoisonError;
use timbre_client_core::{SyncConfig, SyncCoordinator};
use timbre_client_kernel::{
    Album, AlbumDetail, AlbumId, AlbumListQuery, AlbumSort, Artist, ArtistDetail, ArtistId,
    Backend, CacheStore, ClientFailure, Fallible, Folder, FolderFetch, FolderId, LibraryRoot, Page,
    PageQuery, Playlist, PlaylistId, PlaylistSummary, RecoveryKind, Track, TrackId,
};
use timbre_ui_gpui::host::{FavoritesSnapshot, SyncSummary};

const MAX_FOLDER_PAGES: usize = 512;

impl DesktopHost {
    pub(crate) fn sync_now_impl(&self) -> Fallible<SyncSummary> {
        let (server_id, backend) = self.require_online_backend()?;
        let has_entities = self
            .session
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|a| a.has_entities);
        self.flush_outbox_best_effort();
        let cfg = SyncConfig {
            sync_entities: Some(has_entities),
            ..SyncConfig::default()
        };
        let report = SyncCoordinator::new(cfg).sync_all(
            &server_id,
            backend.as_ref(),
            self.storage.as_ref(),
            self.logger.as_ref(),
        )?;
        let _ = self.storage.clear_negative_artwork(&server_id);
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

    pub(crate) fn list_folders_impl(&self) -> Fallible<Vec<LibraryRoot>> {
        let (_, backend) = self.require_online_backend()?;
        collect_folder_roots(|query| backend.folder_roots(query))
    }

    pub(crate) fn folder_detail_impl(&self, folder_id: &FolderId) -> Fallible<Folder> {
        let (_, backend) = self.require_online_backend()?;
        collect_folder_detail(|query| match backend.folder(folder_id, None, query)? {
            FolderFetch::Changed(folder) => Ok(folder),
            FolderFetch::NotModified => Err(failures::server_not_found()),
        })
    }
}

fn next_page_query(
    has_more: bool,
    page_empty: bool,
    next_cursor: Option<String>,
    total_len: usize,
    seen_cursors: &mut HashSet<String>,
) -> Option<PageQuery> {
    if !has_more || page_empty {
        return None;
    }
    if let Some(cursor) = next_cursor {
        if !seen_cursors.insert(cursor.clone()) {
            return None;
        }
        return Some(PageQuery {
            offset: None,
            limit: None,
            cursor: Some(cursor),
        });
    }
    Some(PageQuery {
        offset: Some(total_len),
        limit: None,
        cursor: None,
    })
}

pub(crate) fn collect_folder_roots(
    mut fetch_page: impl FnMut(&PageQuery) -> Fallible<Page<LibraryRoot>>,
) -> Fallible<Vec<LibraryRoot>> {
    let mut all = Vec::new();
    let mut query = PageQuery::default();
    let mut seen_cursors = HashSet::new();
    for _ in 0..MAX_FOLDER_PAGES {
        let page = fetch_page(&query)?;
        let empty = page.items.is_empty();
        all.extend(page.items);
        let Some(next) = next_page_query(
            page.has_more,
            empty,
            page.next_cursor,
            all.len(),
            &mut seen_cursors,
        ) else {
            break;
        };
        query = next;
    }
    Ok(all)
}

pub(crate) fn collect_folder_detail(
    mut fetch_page: impl FnMut(&PageQuery) -> Fallible<Folder>,
) -> Fallible<Folder> {
    let mut query = PageQuery::default();
    let mut seen_cursors = HashSet::new();
    let mut merged: Option<Folder> = None;
    for _ in 0..MAX_FOLDER_PAGES {
        let page_folder = fetch_page(&query)?;
        let has_more = page_folder.children.has_more;
        let next_cursor = page_folder.children.next_cursor.clone();
        let empty = page_folder.children.items.is_empty();
        let total_len = match &mut merged {
            None => {
                let len = page_folder.children.items.len();
                merged = Some(page_folder);
                len
            }
            Some(existing) => {
                existing.children.items.extend(page_folder.children.items);
                existing.children.items.len()
            }
        };
        let Some(next) =
            next_page_query(has_more, empty, next_cursor, total_len, &mut seen_cursors)
        else {
            break;
        };
        query = next;
    }
    let mut folder = merged.ok_or_else(failures::server_not_found)?;
    folder.children.offset = 0;
    folder.children.limit = folder.children.items.len();
    folder.children.has_more = false;
    folder.children.next_cursor = None;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::{collect_folder_detail, collect_folder_roots};
    use timbre_client_kernel::{Folder, FolderEntry, FolderId, LibraryRoot, Page, PageQuery};

    fn root(i: usize) -> LibraryRoot {
        LibraryRoot {
            id: format!("root-{i}"),
            folder_id: FolderId::new(format!("fld-{i}")).expect("folder id"),
            name: format!("Root {i}"),
        }
    }

    fn folder_page(items: Vec<FolderEntry>, has_more: bool, next_cursor: Option<&str>) -> Folder {
        Folder {
            id: FolderId::new("fld-big").expect("folder id"),
            root_id: "root-0".to_owned(),
            parent_id: None,
            name: "Big Folder".to_owned(),
            relative_path: "big".to_owned(),
            version: 1,
            children: Page {
                limit: items.len(),
                items,
                offset: 0,
                has_more,
                next_cursor: next_cursor.map(str::to_owned),
            },
        }
    }

    fn root_page(
        items: Vec<LibraryRoot>,
        offset: usize,
        has_more: bool,
        cursor: Option<&str>,
    ) -> Page<LibraryRoot> {
        Page {
            limit: items.len(),
            items,
            offset,
            has_more,
            next_cursor: cursor.map(str::to_owned),
        }
    }

    #[test]
    fn folder_pagination_collects_all_pages_and_stops_on_cyclic_cursors() {
        let mut root_calls = 0usize;
        let roots = collect_folder_roots(|q: &PageQuery| {
            root_calls += 1;
            match q.cursor.as_deref() {
                None => Ok(root_page(vec![root(1), root(2)], 0, true, Some("c1"))),
                Some("c1") => Ok(root_page(vec![root(3)], 2, false, None)),
                _ => unreachable!("unexpected cursor"),
            }
        })
        .expect("collect roots");
        assert_eq!(root_calls, 2);
        assert_eq!(roots.len(), 3);

        // Folder with >500 children spans multiple cursor pages and concatenates all items.
        let mut detail_calls = 0usize;
        let folder = collect_folder_detail(|q: &PageQuery| {
            detail_calls += 1;
            let (start, end, more, cursor) = match q.cursor.as_deref() {
                None => (0, 500, true, Some("p2")),
                Some("p2") => (500, 620, false, None),
                _ => unreachable!("unexpected cursor"),
            };
            let items = (start..end)
                .map(|i| FolderEntry::Folder {
                    id: FolderId::new(format!("child-{i}")).expect("child id"),
                    name: format!("Child {i}"),
                })
                .collect();
            Ok(folder_page(items, more, cursor))
        })
        .expect("collect folder detail");
        assert_eq!(detail_calls, 2);
        assert_eq!(folder.children.items.len(), 620);
        assert!(!folder.children.has_more);
        assert!(folder.children.next_cursor.is_none());

        // Cyclic cursor guard stops promptly without looping forever.
        let mut cyclic_calls = 0usize;
        let cyclic = collect_folder_roots(|_| {
            cyclic_calls += 1;
            Ok(root_page(vec![root(99)], 0, true, Some("stuck")))
        })
        .expect("cyclic guard");
        assert_eq!(cyclic_calls, 2);
        assert_eq!(cyclic.len(), 2);
    }
}
