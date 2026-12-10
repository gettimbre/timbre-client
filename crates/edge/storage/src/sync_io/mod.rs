//! Transactional catalog sync writes (`ON CONFLICT DO UPDATE`) and domain resets.

mod activity;
pub(crate) mod entities;
mod queries;

use crate::codec::catalog::{encode_album, encode_artist};
use crate::codec::track::encode_track;
use crate::events::{db_err, log_events};
use crate::store::SqliteStorage;
use activity::prune_deleted_track_ids_in_tx;
use rusqlite::{Connection, Transaction, params};
use timbre_client_kernel::{
    ArtId, CatalogEntityKind, CatalogSyncPage, Fallible, Level, LogValue, ServerId, SyncCursor,
    SyncDomain,
};

/// Maximum number of tracks written per SQLite transaction during large imports.
pub const CATALOG_TXN_CHUNK_SIZE: usize = 2_000;

pub(crate) fn to_i64(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

pub(crate) fn from_i64(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

pub(super) fn upsert_sync_state(
    tx: &Transaction<'_>,
    domain: SyncDomain,
    cursor: SyncCursor,
    latest_seq: u64,
) -> Fallible {
    tx.execute(
        "INSERT INTO sync_state (domain, cursor, latest_seq)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(domain) DO UPDATE SET
           cursor = excluded.cursor,
           latest_seq = excluded.latest_seq",
        params![domain.as_str(), cursor.encode(), to_i64(latest_seq)],
    )
    .map_err(|err| db_err("updating sync_state", &err))?;
    Ok(())
}

impl SqliteStorage {
    pub(crate) fn reset_domain_inner(&self, server: &ServerId, domain: SyncDomain) -> Fallible {
        let profile = self.profile(server)?;
        let mut conn = profile.lock_conn();
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting reset transaction", &err))?;
        match domain {
            SyncDomain::Catalog => {
                // Keep offline_tracks and their blob files intact across catalog resets.
                tx.execute_batch("DELETE FROM tracks; DELETE FROM albums; DELETE FROM artists;")
                    .map_err(|err| db_err("resetting catalog tables", &err))?;
            }
            SyncDomain::Playlists => {
                tx.execute_batch("DELETE FROM playlist_tracks; DELETE FROM playlists;")
                    .map_err(|err| db_err("resetting playlist tables", &err))?;
            }
            SyncDomain::Activity => {
                tx.execute_batch(
                    "DELETE FROM favorites;
                     DELETE FROM ratings;
                     DELETE FROM track_plays;
                     DELETE FROM bookmarks;
                     DELETE FROM play_queue;",
                )
                .map_err(|err| db_err("resetting activity tables", &err))?;
            }
            SyncDomain::Entities => {
                // Keep existing federated_entities rows intact across resets so
                // Frame 0 never renders blank mid-bootstrap; stale rows are
                // swept by finish_entities_bootstrap once has_more == false.
            }
        }
        upsert_sync_state(&tx, domain, SyncCursor::START, 0)?;
        tx.commit()
            .map_err(|err| db_err("committing domain reset", &err))?;

        if self.logger().enabled(Level::Warn, log_events::DOMAIN_RESET) {
            self.logger().emit(
                Level::Warn,
                log_events::DOMAIN_RESET,
                &[
                    ("server", server.as_str().log_value()),
                    ("domain", domain.as_str().log_value()),
                ],
            );
        }
        Ok(())
    }

    pub(crate) fn apply_catalog_sync_inner(
        &self,
        server: &ServerId,
        page: &CatalogSyncPage,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let mut conn = profile.lock_conn();
        upsert_artists_and_albums(&mut conn, page)?;
        upsert_track_chunks(&mut conn, page)?;
        apply_catalog_tombstones(&mut conn, page)?;
        Ok(())
    }
}

fn upsert_artists_and_albums(conn: &mut Connection, page: &CatalogSyncPage) -> Fallible {
    if page.artists.is_empty() && page.albums.is_empty() {
        return Ok(());
    }
    let tx = conn
        .transaction()
        .map_err(|err| db_err("starting artist/album sync txn", &err))?;
    for artist in &page.artists {
        let payload = encode_artist(artist)?;
        tx.execute(
            "INSERT INTO artists (id, name, sort_name, album_count, cover_art_id, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               sort_name = excluded.sort_name,
               album_count = excluded.album_count,
               cover_art_id = excluded.cover_art_id,
               payload_json = excluded.payload_json",
            params![
                artist.id.as_str(),
                &artist.name,
                &artist.sort_name,
                to_i64(artist.album_count),
                artist.cover_art_id.as_ref().map(ArtId::as_str),
                payload
            ],
        )
        .map_err(|err| db_err("upserting artist", &err))?;
    }
    for album in &page.albums {
        let payload = encode_album(album)?;
        let primary_artist_id = album.credits.first().map(|c| c.artist_id.as_str());
        tx.execute(
            "INSERT INTO albums (id, title, artist_id, artist_name, year, track_count, duration_ms, cover_art_id, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
               title = excluded.title,
               artist_id = excluded.artist_id,
               artist_name = excluded.artist_name,
               year = excluded.year,
               track_count = excluded.track_count,
               duration_ms = excluded.duration_ms,
               cover_art_id = excluded.cover_art_id,
               payload_json = excluded.payload_json",
            params![
                album.id.as_str(),
                &album.name,
                primary_artist_id,
                &album.display_artist,
                album.year.map(i64::from),
                to_i64(album.song_count),
                to_i64(album.duration_ms),
                album.cover_art_id.as_ref().map(ArtId::as_str),
                payload
            ],
        )
        .map_err(|err| db_err("upserting album", &err))?;
    }
    tx.commit()
        .map_err(|err| db_err("committing artist/album sync", &err))
}

fn upsert_track_chunks(conn: &mut Connection, page: &CatalogSyncPage) -> Fallible {
    for chunk in page.tracks.chunks(CATALOG_TXN_CHUNK_SIZE) {
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting track chunk txn", &err))?;
        for track in chunk {
            let payload = encode_track(track)?;
            tx.execute(
                "INSERT INTO tracks (
                   id, album_id, title, artist_name, album_title, duration_ms,
                   track_number, disc_number, validator, container, codec, cover_art_id, payload_json
                 )
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT(id) DO UPDATE SET
                   album_id = excluded.album_id,
                   title = excluded.title,
                   artist_name = excluded.artist_name,
                   album_title = excluded.album_title,
                   duration_ms = excluded.duration_ms,
                   track_number = excluded.track_number,
                   disc_number = excluded.disc_number,
                   validator = excluded.validator,
                   container = excluded.container,
                   codec = excluded.codec,
                   cover_art_id = excluded.cover_art_id,
                   payload_json = excluded.payload_json",
                params![
                    track.id.as_str(),
                    track.album_id.as_str(),
                    &track.title,
                    &track.display_artist,
                    &track.album,
                    to_i64(track.duration_ms),
                    track.track_number.map(i64::from),
                    track.disc_number.map(i64::from),
                    &track.validator,
                    &track.container,
                    &track.codec,
                    track.cover_art_id.as_ref().map(ArtId::as_str),
                    payload
                ],
            )
            .map_err(|err| db_err("upserting track", &err))?;

            // Flag committed offline bundles stale automatically when validator changes.
            tx.execute(
                "UPDATE offline_tracks
                 SET stale = 1
                 WHERE track_id = ?1 AND (validator IS NOT ?2)",
                params![track.id.as_str(), &track.validator],
            )
            .map_err(|err| db_err("checking offline validator staleness", &err))?;
        }
        tx.commit()
            .map_err(|err| db_err("committing track chunk", &err))?;
    }
    Ok(())
}

fn apply_catalog_tombstones(conn: &mut Connection, page: &CatalogSyncPage) -> Fallible {
    let tx = conn
        .transaction()
        .map_err(|err| db_err("starting catalog tombstone txn", &err))?;
    let mut deleted_tracks = Vec::new();
    for tomb in &page.tombstones {
        match tomb.kind {
            CatalogEntityKind::Artist => {
                tx.execute("DELETE FROM artists WHERE id = ?1", params![&tomb.id])
                    .map_err(|err| db_err("deleting artist tombstone", &err))?;
            }
            CatalogEntityKind::Album => {
                tx.execute("DELETE FROM albums WHERE id = ?1", params![&tomb.id])
                    .map_err(|err| db_err("deleting album tombstone", &err))?;
            }
            CatalogEntityKind::Track => {
                tx.execute("DELETE FROM tracks WHERE id = ?1", params![&tomb.id])
                    .map_err(|err| db_err("deleting track tombstone", &err))?;
                deleted_tracks.push(tomb.id.as_str());
            }
        }
    }
    if !deleted_tracks.is_empty() {
        // Atomically prune playlists/play_queue and mark offline bundles stale
        // before advancing the catalog sync cursor.
        prune_deleted_track_ids_in_tx(&tx, &deleted_tracks)?;
    }
    upsert_sync_state(&tx, SyncDomain::Catalog, page.next_cursor, page.latest_seq)?;
    tx.commit()
        .map_err(|err| db_err("committing catalog sync cursor", &err))
}
