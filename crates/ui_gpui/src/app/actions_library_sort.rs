//! Background catalog snapshot loading, `TrackSort` ordering helpers, and
//! smart initial-artist selection for `actions_library`.

use crate::app::state::TrackSort;
use crate::host::{AppHost, FavoritesSnapshot};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use timbre_client_core::SearchIndex;
use timbre_client_kernel::{
    Album, AlbumDetail, AlbumId, AlbumSort, Artist, ArtistDetail, ArtistId, LibraryRoot, Playlist,
    PlaylistId, PlaylistSummary, Track, TrackId, catalog_sort_key,
};

pub(crate) struct RefreshRequest {
    pub(crate) album_sort: AlbumSort,
    pub(crate) track_sort: TrackSort,
    pub(crate) selected_album: Option<AlbumId>,
    pub(crate) selected_artist: Option<ArtistId>,
    pub(crate) selected_playlist: Option<PlaylistId>,
    pub(crate) active_artist_id: Option<ArtistId>,
    pub(crate) cur_queue_id: Option<TrackId>,
    pub(crate) queue_ids: Vec<TrackId>,
}

pub(crate) struct RefreshSnapshot {
    pub(crate) albums: Vec<Album>,
    pub(crate) artists: Vec<Artist>,
    pub(crate) tracks: Vec<Track>,
    pub(crate) favorites: FavoritesSnapshot,
    pub(crate) recent_albums: Vec<Album>,
    pub(crate) playlists: Vec<PlaylistSummary>,
    pub(crate) search_index: SearchIndex,
    pub(crate) offline_ids: Vec<TrackId>,
    pub(crate) folders: Vec<LibraryRoot>,
    pub(crate) first_album: Option<AlbumDetail>,
    pub(crate) first_artist: Option<(ArtistDetail, Vec<Track>)>,
    pub(crate) first_playlist: Option<(Playlist, Vec<Track>)>,
    pub(crate) hydrated_queue: Vec<Track>,
}

pub(crate) fn load_refresh_snapshot(host: &dyn AppHost, req: RefreshRequest) -> RefreshSnapshot {
    let albums = host.list_albums(req.album_sort).unwrap_or_default();
    let artists = host.list_artists().unwrap_or_default();
    let mut tracks = host.list_tracks(100_000, 0).unwrap_or_default();
    sort_catalog_tracks(&mut tracks, req.track_sort, &albums);
    let favorites = host.list_favorites().unwrap_or_default();
    let recent_albums = host.recent_albums(4).unwrap_or_default();
    let playlists = host.list_playlists().unwrap_or_default();
    let search_index = SearchIndex::new(host.load_search_entries().unwrap_or_default());
    let offline_ids = host.offline_track_ids().unwrap_or_default();
    let folders = host.list_folders().unwrap_or_default();

    let first_album = req
        .selected_album
        .or_else(|| albums.first().map(|a| a.id.clone()))
        .and_then(|id| host.album_detail(&id).ok());
    let queue_artist_id = req.active_artist_id.or_else(|| {
        req.cur_queue_id.and_then(|tid| {
            host.track_by_id(&tid)
                .ok()
                .flatten()
                .and_then(|t| t.credits.first().map(|c| c.artist_id.clone()))
        })
    });
    let initial_artist_id =
        pick_initial_artist_id(req.selected_artist, queue_artist_id, &artists, &albums);
    let first_artist = initial_artist_id.and_then(|id| host.artist_detail(&id).ok());
    let first_playlist = req
        .selected_playlist
        .or_else(|| playlists.first().map(|p| p.id.clone()))
        .and_then(|id| host.playlist_detail(&id).ok());
    let mut hydrated_queue = Vec::with_capacity(req.queue_ids.len());
    for tid in &req.queue_ids {
        if let Ok(Some(tr)) = host.track_by_id(tid) {
            hydrated_queue.push(tr);
        }
    }

    RefreshSnapshot {
        albums,
        artists,
        tracks,
        favorites,
        recent_albums,
        playlists,
        search_index,
        offline_ids,
        folders,
        first_album,
        first_artist,
        first_playlist,
        hydrated_queue,
    }
}

pub(crate) fn sort_catalog_tracks(tracks: &mut [Track], sort: TrackSort, albums: &[Album]) {
    match sort {
        TrackSort::RecentlyAdded => {
            let mut newest: Vec<(&AlbumId, u64, (u8, String))> = albums
                .iter()
                .map(|a| (&a.id, a.created_at_ms, catalog_sort_key(&a.name)))
                .collect();
            newest.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
            let rank: HashMap<AlbumId, usize> = newest
                .into_iter()
                .enumerate()
                .map(|(idx, (id, _, _))| (id.clone(), idx))
                .collect();
            tracks.sort_by_key(|t| {
                (
                    rank.get(&t.album_id).copied().unwrap_or(usize::MAX),
                    Reverse(t.created_at_ms),
                    t.disc_number.unwrap_or(1),
                    t.track_number.unwrap_or(0),
                    catalog_sort_key(&t.title),
                )
            });
        }
        TrackSort::Title => {
            tracks.sort_by_key(|t| {
                (
                    catalog_sort_key(&t.title),
                    catalog_sort_key(&t.display_artist),
                )
            });
        }
        TrackSort::Artist => {
            tracks.sort_by_key(|t| {
                (
                    t.display_artist.trim().is_empty(),
                    catalog_sort_key(&t.display_artist),
                    catalog_sort_key(&t.album),
                    t.disc_number.unwrap_or(1),
                    t.track_number.unwrap_or(0),
                    catalog_sort_key(&t.title),
                )
            });
        }
    }
}

pub(crate) fn pick_initial_artist_id(
    selected_artist: Option<ArtistId>,
    active_track_artist: Option<ArtistId>,
    artists: &[Artist],
    albums: &[Album],
) -> Option<ArtistId> {
    if let Some(id) = selected_artist
        && artists.iter().any(|a| a.id == id)
    {
        return Some(id);
    }
    if let Some(id) = active_track_artist
        && artists.iter().any(|a| a.id == id)
    {
        return Some(id);
    }
    let with_art: HashSet<&ArtistId> = albums
        .iter()
        .filter(|a| a.cover_art_id.is_some())
        .flat_map(|a| a.credits.iter().map(|c| &c.artist_id))
        .collect();
    artists
        .iter()
        .find(|a| with_art.contains(&a.id) || a.cover_art_id.is_some())
        .or_else(|| artists.first())
        .map(|a| a.id.clone())
}
