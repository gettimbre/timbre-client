//! Local SQLite mirror catalog browsing queries (albums, artists, tracks, playlists).

mod activity;

use crate::codec::catalog::{decode_album, decode_artist};
use crate::codec::decode_playlist_summary;
use crate::codec::track::decode_track;
use crate::events::db_err;
use crate::store::SqliteStorage;
use rusqlite::params;
use timbre_client_kernel::{
    Album, AlbumId, AlbumSort, Artist, ArtistId, Fallible, PlaylistId, PlaylistSummary, ServerId,
    Track, catalog_sort_key,
};

impl SqliteStorage {
    /// List mirrored albums for `server` ordered according to `sort`.
    ///
    /// # Errors
    /// Returns a storage error on SQLite or record decoding failure.
    pub fn list_albums(&self, server: &ServerId, sort: AlbumSort) -> Fallible<Vec<Album>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let sql = match sort {
            AlbumSort::Artist => {
                "SELECT payload_json FROM albums ORDER BY artist_name COLLATE NOCASE ASC, title COLLATE NOCASE ASC"
            }
            AlbumSort::Year => {
                "SELECT payload_json FROM albums ORDER BY COALESCE(year, 0) DESC, title COLLATE NOCASE ASC"
            }
            AlbumSort::Starred => {
                "SELECT a.payload_json FROM albums a
                 INNER JOIN favorites f ON f.kind = 'album' AND f.entity_id = a.id
                 ORDER BY f.starred_at_ms DESC"
            }
            AlbumSort::Name
            | AlbumSort::Newest
            | AlbumSort::Random
            | AlbumSort::Genre
            | AlbumSort::Frequent
            | AlbumSort::Recent
            | AlbumSort::Highest => {
                "SELECT payload_json FROM albums ORDER BY title COLLATE NOCASE ASC"
            }
        };
        let mut stmt = conn
            .prepare(sql)
            .map_err(|err| db_err("preparing list_albums query", &err))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying albums", &err))?;
        let mut albums = Vec::new();
        for row in rows {
            let raw = row.map_err(|err| db_err("reading album row", &err))?;
            albums.push(decode_album(&raw)?);
        }
        match sort {
            AlbumSort::Name => albums.sort_by_key(album_name_sort_key),
            AlbumSort::Artist => {
                albums
                    .sort_by_key(|a| (catalog_sort_key(&a.display_artist), album_name_sort_key(a)));
            }
            AlbumSort::Newest => {
                albums.sort_by(|a, b| {
                    b.created_at_ms
                        .cmp(&a.created_at_ms)
                        .then_with(|| album_name_sort_key(a).cmp(&album_name_sort_key(b)))
                });
            }
            _ => {}
        }
        Ok(albums)
    }

    /// List all mirrored tracks belonging to `album_id` in disc and track order.
    ///
    /// # Errors
    /// Returns a storage error on SQLite or record decoding failure.
    pub fn album_tracks(&self, server: &ServerId, album_id: &AlbumId) -> Fallible<Vec<Track>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut stmt = conn
            .prepare(
                "SELECT payload_json FROM tracks
                 WHERE album_id = ?1
                 ORDER BY COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC, title COLLATE NOCASE ASC",
            )
            .map_err(|err| db_err("preparing album_tracks query", &err))?;
        let rows = stmt
            .query_map(params![album_id.as_str()], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying album_tracks", &err))?;
        let mut tracks = Vec::new();
        for row in rows {
            let raw = row.map_err(|err| db_err("reading album track row", &err))?;
            tracks.push(decode_track(&raw)?);
        }
        Ok(tracks)
    }

    /// List all mirrored artists sorted alphabetically.
    ///
    /// # Errors
    /// Returns a storage error on SQLite or record decoding failure.
    pub fn list_artists(&self, server: &ServerId) -> Fallible<Vec<Artist>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut stmt = conn
            .prepare("SELECT payload_json FROM artists ORDER BY name COLLATE NOCASE ASC")
            .map_err(|err| db_err("preparing list_artists query", &err))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying artists", &err))?;
        let mut artists = Vec::new();
        for row in rows {
            let raw = row.map_err(|err| db_err("reading artist row", &err))?;
            artists.push(decode_artist(&raw)?);
        }
        artists.sort_by_key(artist_name_sort_key);
        Ok(artists)
    }

    /// List mirrored albums credited to `artist_id`.
    ///
    /// # Errors
    /// Returns a storage error on SQLite or record decoding failure.
    pub fn artist_albums(&self, server: &ServerId, artist_id: &ArtistId) -> Fallible<Vec<Album>> {
        let all = self.list_albums(server, AlbumSort::Year)?;
        Ok(all
            .into_iter()
            .filter(|al| al.credits.iter().any(|c| c.artist_id == *artist_id))
            .collect())
    }

    /// List mirrored tracks credited to `artist_id`.
    ///
    /// # Errors
    /// Returns a storage error on SQLite or record decoding failure.
    pub fn artist_tracks(&self, server: &ServerId, artist_id: &ArtistId) -> Fallible<Vec<Track>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut stmt = conn
            .prepare(
                "SELECT payload_json FROM tracks
                 ORDER BY album_title COLLATE NOCASE ASC, COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC",
            )
            .map_err(|err| db_err("preparing artist_tracks query", &err))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying artist_tracks", &err))?;
        let mut out = Vec::new();
        for row in rows {
            let raw = row.map_err(|err| db_err("reading track row", &err))?;
            let track = decode_track(&raw)?;
            if track.credits.iter().any(|c| c.artist_id == *artist_id) {
                out.push(track);
            }
        }
        Ok(out)
    }

    /// List a bounded page of mirrored tracks ordered by artist, album, and track number.
    ///
    /// # Errors
    /// Returns a storage error on SQLite or record decoding failure.
    pub fn list_tracks(
        &self,
        server: &ServerId,
        limit: usize,
        offset: usize,
    ) -> Fallible<Vec<Track>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let lim = i64::try_from(limit).unwrap_or(i64::MAX);
        let off = i64::try_from(offset).unwrap_or(0);
        let mut stmt = conn
            .prepare(
                "SELECT payload_json FROM tracks
                 ORDER BY (artist_name = '') ASC, artist_name COLLATE NOCASE ASC,
                          album_title COLLATE NOCASE ASC,
                          COALESCE(disc_number, 1) ASC, COALESCE(track_number, 0) ASC
                 LIMIT ?1 OFFSET ?2",
            )
            .map_err(|err| db_err("preparing list_tracks query", &err))?;
        let rows = stmt
            .query_map(params![lim, off], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying tracks", &err))?;
        let mut tracks = Vec::new();
        for row in rows {
            let raw = row.map_err(|err| db_err("reading track row", &err))?;
            tracks.push(decode_track(&raw)?);
        }
        Ok(tracks)
    }

    /// List all mirrored playlist summaries ordered by name.
    ///
    /// # Errors
    /// Returns a storage error on SQLite or record decoding failure.
    pub fn list_playlists(&self, server: &ServerId) -> Fallible<Vec<PlaylistSummary>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut stmt = conn
            .prepare("SELECT payload_json FROM playlists ORDER BY name COLLATE NOCASE ASC")
            .map_err(|err| db_err("preparing list_playlists query", &err))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying playlists", &err))?;
        let mut playlists = Vec::new();
        for row in rows {
            let raw = row.map_err(|err| db_err("reading playlist row", &err))?;
            playlists.push(decode_playlist_summary(&raw)?);
        }
        Ok(playlists)
    }

    /// Remove a playlist from the local mirror immediately (for optimistic UI deletes).
    ///
    /// # Errors
    /// Returns a storage error if the delete fails.
    pub fn delete_local_playlist(&self, server: &ServerId, playlist_id: &PlaylistId) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        conn.execute(
            "DELETE FROM playlists WHERE id = ?1",
            params![playlist_id.as_str()],
        )
        .map_err(|err| db_err("deleting local playlist", &err))?;
        Ok(())
    }
}

fn album_name_sort_key(album: &Album) -> (u8, String) {
    let source = if album.order_name.is_empty() {
        album.name.as_str()
    } else {
        album.order_name.as_str()
    };
    catalog_sort_key(source)
}

fn artist_name_sort_key(artist: &Artist) -> (u8, String) {
    let source = artist
        .sort_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&artist.name);
    catalog_sort_key(source)
}
