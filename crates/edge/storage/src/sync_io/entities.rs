//! Transactional federated entities mirror, mark-and-sweep bootstrap, and alias lookup.

use super::{to_i64, upsert_sync_state};
use crate::codec::federation::{decode_federated_entity, encode_federated_entity};
use crate::events::db_err;
use crate::store::SqliteStorage;
use rusqlite::{Connection, OptionalExtension, params};
use timbre_client_kernel::{
    EntityKind, EntitySyncPage, Fallible, FederatedEntity, ServerId, SyncDomain,
};

const MAX_ALIAS_HOPS: usize = 8;

impl SqliteStorage {
    pub(crate) fn apply_entities_sync_inner(
        &self,
        server: &ServerId,
        page: &EntitySyncPage,
        bootstrap_gen: Option<u64>,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let mut conn = profile.lock_conn();
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting entities sync txn", &err))?;

        for entity in &page.upserts {
            let payload = encode_federated_entity(entity)?;
            if let Some(gen_val) = bootstrap_gen {
                tx.execute(
                    "INSERT INTO federated_entities (id, kind, generation, payload_json)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(id) DO UPDATE SET
                       kind = excluded.kind,
                       generation = excluded.generation,
                       payload_json = excluded.payload_json",
                    params![&entity.id, entity.kind.as_str(), to_i64(gen_val), payload],
                )
                .map_err(|err| db_err("upserting federated entity", &err))?;
            } else {
                tx.execute(
                    "INSERT INTO federated_entities (id, kind, generation, payload_json)
                     VALUES (?1, ?2, 0, ?3)
                     ON CONFLICT(id) DO UPDATE SET
                       kind = excluded.kind,
                       payload_json = excluded.payload_json",
                    params![&entity.id, entity.kind.as_str(), payload],
                )
                .map_err(|err| db_err("upserting federated entity", &err))?;
            }
        }

        // Entity tombstones drop cached snapshots ONLY; never cascade-delete
        // playlist_tracks, favorites, ratings, or play_queue so unlinking a
        // provider renders muted stub rows instead of destroying user playlists.
        for tomb in &page.tombstones {
            tx.execute(
                "DELETE FROM federated_entities WHERE id = ?1",
                params![&tomb.id],
            )
            .map_err(|err| db_err("deleting federated entity tombstone", &err))?;
        }

        for alias in &page.aliases {
            tx.execute(
                "INSERT INTO entity_aliases (from_id, to_id)
                 VALUES (?1, ?2)
                 ON CONFLICT(from_id) DO UPDATE SET to_id = excluded.to_id",
                params![&alias.from_id, &alias.to_id],
            )
            .map_err(|err| db_err("upserting entity alias", &err))?;
        }

        upsert_sync_state(&tx, SyncDomain::Entities, page.next_cursor, page.latest_seq)?;
        tx.commit()
            .map_err(|err| db_err("committing entities sync", &err))
    }

    pub(crate) fn finish_entities_bootstrap_inner(
        &self,
        server: &ServerId,
        bootstrap_gen: u64,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        conn.execute(
            "DELETE FROM federated_entities WHERE generation != ?1",
            params![to_i64(bootstrap_gen)],
        )
        .map_err(|err| db_err("sweeping stale federated entities", &err))?;
        Ok(())
    }

    pub(crate) fn federated_entity_inner(
        &self,
        server: &ServerId,
        id: &str,
    ) -> Fallible<Option<FederatedEntity>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        federated_entity_in_conn(&conn, id)
    }

    pub(crate) fn list_federated_entities_inner(
        &self,
        server: &ServerId,
        kind: EntityKind,
    ) -> Fallible<Vec<FederatedEntity>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut stmt = conn
            .prepare("SELECT payload_json FROM federated_entities WHERE kind = ?1 ORDER BY id ASC")
            .map_err(|err| db_err("preparing list_federated_entities query", &err))?;
        let rows = stmt
            .query_map(params![kind.as_str()], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying federated_entities", &err))?;
        let mut out = Vec::new();
        for row in rows {
            let raw = row.map_err(|err| db_err("reading federated entity row", &err))?;
            out.push(decode_federated_entity(&raw)?);
        }
        Ok(out)
    }

    pub(crate) fn upsert_federated_entity_inner(
        &self,
        server: &ServerId,
        entity: &FederatedEntity,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let payload = encode_federated_entity(entity)?;
        conn.execute(
            "INSERT INTO federated_entities (id, kind, generation, payload_json)
             VALUES (?1, ?2, 0, ?3)
             ON CONFLICT(id) DO UPDATE SET
               kind = excluded.kind,
               payload_json = excluded.payload_json",
            params![&entity.id, entity.kind.as_str(), payload],
        )
        .map_err(|err| db_err("upserting federated entity snapshot", &err))?;
        Ok(())
    }
}

pub(crate) fn federated_entity_in_conn(
    conn: &Connection,
    id: &str,
) -> Fallible<Option<FederatedEntity>> {
    let canonical = resolve_entity_alias(conn, id)?;
    if let Some(raw) = query_entity_payload(conn, &canonical)? {
        return decode_federated_entity(&raw).map(Some);
    }
    if canonical != id
        && let Some(raw) = query_entity_payload(conn, id)?
    {
        return decode_federated_entity(&raw).map(Some);
    }
    Ok(None)
}

fn query_entity_payload(conn: &Connection, id: &str) -> Fallible<Option<String>> {
    conn.query_row(
        "SELECT payload_json FROM federated_entities WHERE id = ?1",
        params![id],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(|err| db_err("reading federated entity", &err))
}

fn resolve_entity_alias(conn: &Connection, id: &str) -> Fallible<String> {
    let mut current = id.to_owned();
    for _ in 0..MAX_ALIAS_HOPS {
        let next: Option<String> = conn
            .query_row(
                "SELECT to_id FROM entity_aliases WHERE from_id = ?1",
                params![&current],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|err| db_err("resolving entity alias", &err))?;
        match next {
            Some(target) if target != current => current = target,
            _ => break,
        }
    }
    Ok(current)
}
