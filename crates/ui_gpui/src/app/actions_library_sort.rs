//! Background catalog snapshot loading and smart initial-artist selection
//! for `actions_library`. Each section preserves existing data on read errors.

use crate::app::state::unified::{SourceFilter, UnifiedInputs, UnifiedLibrary};
use crate::app::state::{
    AlbumFilter, FoldedAlbums, TrackSort, build_album_derived, build_track_index,
    build_track_sort_orders, compute_filtered_album_indices,
};
use crate::host::AppHost;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use timbre_client_core::SearchIndex;
use timbre_client_kernel::{
    Album, AlbumDetail, AlbumId, AlbumSort, Artist, ArtistDetail, ArtistId, FavoriteKind,
    FederatedEntity, LibraryRoot, Playlist, PlaylistId, PlaylistSummary, ProviderCollectionKind,
    Track, TrackId,
};

pub(crate) struct RefreshRequest {
    pub(crate) album_sort: AlbumSort,
    pub(crate) album_filter: AlbumFilter,
    pub(crate) track_sort: TrackSort,
    pub(crate) source_filter: SourceFilter,
    pub(crate) selected_album: Option<AlbumId>,
    pub(crate) selected_artist: Option<ArtistId>,
    pub(crate) selected_playlist: Option<PlaylistId>,
    pub(crate) active_artist_id: Option<ArtistId>,
    pub(crate) cur_queue_id: Option<TrackId>,
    pub(crate) queue_ids: Vec<TrackId>,
    pub(crate) fallback_albums: Arc<[Album]>,
}

pub(crate) struct AlbumsSection {
    pub(crate) albums: Arc<[Album]>,
    pub(crate) folded_albums: FoldedAlbums,
    pub(crate) genres: Arc<[String]>,
    pub(crate) filtered_album_indices: Arc<[u32]>,
}

pub(crate) struct TracksSection {
    pub(crate) tracks: Arc<[Track]>,
    pub(crate) track_orders: [Arc<[u32]>; 3],
    pub(crate) track_index: HashMap<TrackId, u32>,
}

pub(crate) struct FavoritesSection {
    pub(crate) albums: Arc<[Album]>,
    pub(crate) tracks: Arc<[Track]>,
    pub(crate) ids: Vec<(FavoriteKind, String)>,
}

pub(crate) struct RefreshSnapshot {
    pub(crate) albums: Option<AlbumsSection>,
    pub(crate) artists: Option<Arc<[Artist]>>,
    pub(crate) tracks: Option<TracksSection>,
    pub(crate) favorites: Option<FavoritesSection>,
    pub(crate) recent_albums: Option<Arc<[Album]>>,
    pub(crate) playlists: Option<Vec<PlaylistSummary>>,
    pub(crate) search_index: Option<Arc<SearchIndex>>,
    pub(crate) offline_ids: Option<HashSet<TrackId>>,
    pub(crate) folders: Option<Vec<LibraryRoot>>,
    pub(crate) first_album: Option<AlbumDetail>,
    pub(crate) first_artist: Option<(ArtistDetail, Vec<Track>)>,
    pub(crate) first_playlist: Option<(Playlist, Vec<Track>)>,
    pub(crate) hydrated_queue: Vec<Track>,
    pub(crate) federated_entities: Option<Vec<FederatedEntity>>,
    pub(crate) unified: UnifiedLibrary,
}

#[expect(
    clippy::too_many_lines,
    reason = "loads all catalog and provider library sections in one background snapshot"
)]
pub(crate) fn load_refresh_snapshot(host: &dyn AppHost, req: RefreshRequest) -> RefreshSnapshot {
    let albums_vec = host.list_albums(req.album_sort).ok();
    let albums_slice: &[Album] = albums_vec
        .as_deref()
        .unwrap_or(req.fallback_albums.as_ref());
    let albums = albums_vec.as_ref().map(|list| {
        let (folded_albums, genres) = build_album_derived(list);
        let filtered_album_indices = compute_filtered_album_indices(list, req.album_filter);
        AlbumsSection {
            albums: Arc::from(list.clone()),
            folded_albums,
            genres,
            filtered_album_indices,
        }
    });

    let artists_vec = host.list_artists().ok();
    let artists_slice: &[Artist] = artists_vec.as_deref().unwrap_or(&[]);
    let artists = artists_vec.as_ref().map(|v| Arc::from(v.as_slice()));

    let tracks = host.list_tracks(usize::MAX, 0).ok().map(|list| {
        let track_orders = build_track_sort_orders(&list, albums_slice);
        let track_index = build_track_index(&list);
        TracksSection {
            tracks: Arc::from(list),
            track_orders,
            track_index,
        }
    });

    let favorites = host.list_favorites().ok().map(|favs| FavoritesSection {
        albums: Arc::from(favs.albums),
        tracks: Arc::from(favs.tracks),
        ids: favs.favorite_ids,
    });
    let recent_albums = host.recent_albums(4).ok().map(Arc::from);
    let playlists = host.list_playlists().ok();
    let search_index = host
        .load_search_entries()
        .ok()
        .map(|entries| Arc::new(SearchIndex::new(entries)));
    let offline_ids = host
        .offline_track_ids()
        .ok()
        .map(|ids| ids.into_iter().collect());
    // Folders are loaded via a separate network task so local SQLite catalog
    // hydration never blocks on network latency.
    let folders: Option<Vec<LibraryRoot>> = None;

    let first_album = req
        .selected_album
        .or_else(|| albums_slice.first().map(|a| a.id.clone()))
        .and_then(|id| host.album_detail(&id).ok());
    let queue_artist_id = req.active_artist_id.or_else(|| {
        req.cur_queue_id.and_then(|tid| {
            host.track_by_id(&tid)
                .ok()
                .flatten()
                .and_then(|t| t.credits.first().map(|c| c.artist_id.clone()))
        })
    });
    let initial_artist_id = pick_initial_artist_id(
        req.selected_artist,
        queue_artist_id,
        artists_slice,
        albums_slice,
    );
    let first_artist = initial_artist_id.and_then(|id| host.artist_detail(&id).ok());
    let first_playlist = req
        .selected_playlist
        .or_else(|| {
            playlists
                .as_deref()
                .and_then(|ps| ps.first())
                .map(|p| p.id.clone())
        })
        .and_then(|id| host.playlist_detail(&id).ok());
    let mut hydrated_queue = Vec::with_capacity(req.queue_ids.len());
    for tid in &req.queue_ids {
        if let Ok(Some(tr)) = host.track_by_id(tid) {
            hydrated_queue.push(tr);
        }
    }

    let federated_entities = host.list_federated_entities().ok();
    let remote_tracks = host
        .library_items(ProviderCollectionKind::LikedTracks)
        .unwrap_or_default();
    let remote_albums = host
        .library_items(ProviderCollectionKind::SavedAlbums)
        .unwrap_or_default();
    let remote_artists = host
        .library_items(ProviderCollectionKind::FollowedArtists)
        .unwrap_or_default();
    let remote_playlists = host
        .library_items(ProviderCollectionKind::Playlists)
        .unwrap_or_default();
    let empty_tracks: &[Track] = &[];
    let empty_playlists: &[PlaylistSummary] = &[];
    let unified = UnifiedLibrary::build(UnifiedInputs {
        local_tracks: tracks.as_ref().map_or(empty_tracks, |t| t.tracks.as_ref()),
        remote_tracks: &remote_tracks,
        local_albums: albums_slice,
        remote_albums: &remote_albums,
        local_artists: artists_slice,
        remote_artists: &remote_artists,
        local_playlists: playlists.as_deref().unwrap_or(empty_playlists),
        remote_playlists: &remote_playlists,
        album_filter: req.album_filter,
        track_sort: req.track_sort,
        source_filter: req.source_filter,
    });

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
        federated_entities,
        unified,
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
