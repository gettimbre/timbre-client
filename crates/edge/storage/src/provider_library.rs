//! Persistent SQLite cache for typed provider libraries and Home mix sections.

use crate::codec::provider_item::{
    decode_mix_section, decode_provider_item, encode_mixes, encode_provider_item,
};
use crate::events::db_err;
use crate::store::SqliteStorage;
use rusqlite::{Connection, OptionalExtension, params};
use timbre_client_kernel::{
    Fallible, MixSection, MixSectionState, ProviderCollectionKind, ProviderItem, ServerId,
};

pub(crate) fn migrate_to_v4(conn: &mut Connection) -> Fallible {
    let tx = conn
        .transaction()
        .map_err(|err| db_err("starting schema v4 migration", &err))?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS provider_library (
             provider TEXT NOT NULL,
             kind TEXT NOT NULL,
             id TEXT NOT NULL,
             position INTEGER NOT NULL,
             generation INTEGER NOT NULL,
             payload_json TEXT NOT NULL,
             PRIMARY KEY (provider, kind, id)
         );
         CREATE INDEX IF NOT EXISTS idx_provider_library_kind
             ON provider_library(kind, provider, position);
         CREATE TABLE IF NOT EXISTS provider_library_state (
             provider TEXT NOT NULL,
             kind TEXT NOT NULL,
             generation INTEGER NOT NULL,
             fetched_at_ms INTEGER NOT NULL,
             PRIMARY KEY (provider, kind)
         );
         CREATE TABLE IF NOT EXISTS mix_sections (
             provider TEXT PRIMARY KEY,
             provider_name TEXT NOT NULL,
             position INTEGER NOT NULL,
             fetched_at_ms INTEGER NOT NULL,
             payload_json TEXT NOT NULL
         );",
    )
    .map_err(|err| db_err("applying SQLite schema v4 migration", &err))?;
    tx.pragma_update(None, "user_version", 4_i32)
        .map_err(|err| db_err("updating SQLite user_version to 4", &err))?;
    tx.commit()
        .map_err(|err| db_err("committing schema v4 migration", &err))?;
    Ok(())
}

/// Pages of a running pass wait in a table of their own, so an interrupted
/// pass never shows up as half a library.
pub(crate) fn migrate_to_v5(conn: &mut Connection) -> Fallible {
    let tx = conn
        .transaction()
        .map_err(|err| db_err("starting schema v5 migration", &err))?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS provider_library_staging (
             provider TEXT NOT NULL,
             kind TEXT NOT NULL,
             id TEXT NOT NULL,
             position INTEGER NOT NULL,
             generation INTEGER NOT NULL,
             payload_json TEXT NOT NULL,
             PRIMARY KEY (provider, kind, id)
         );",
    )
    .map_err(|err| db_err("applying SQLite schema v5 migration", &err))?;
    tx.pragma_update(None, "user_version", 5_i32)
        .map_err(|err| db_err("updating SQLite user_version to 5", &err))?;
    tx.commit()
        .map_err(|err| db_err("committing schema v5 migration", &err))?;
    Ok(())
}

/// Last good mix sections loaded from SQLite alongside the oldest timestamp.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StoredMixFeed {
    /// Cached provider sections in feed order.
    pub sections: Vec<MixSection>,
    /// Oldest `fetched_at_ms` across cached sections, or `None` when empty.
    pub oldest_fetched_at_ms: Option<u64>,
}

impl SqliteStorage {
    /// Allocate the next generation id for `(provider, kind)` above both the
    /// last committed generation and any previously interrupted pass.
    ///
    /// # Errors
    /// Returns a storage error when SQLite cannot be queried.
    pub fn begin_provider_library_generation(
        &self,
        server: &ServerId,
        provider: &str,
        kind: ProviderCollectionKind,
    ) -> Fallible<u64> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let kind_str = kind.as_str();
        let committed: Option<i64> = conn
            .query_row(
                "SELECT generation FROM provider_library_state
                 WHERE provider = ?1 AND kind = ?2",
                params![provider, kind_str],
                |row| row.get(0),
            )
            .optional()
            .map_err(|err| db_err("reading provider_library_state", &err))?;
        let staged: Option<i64> = conn
            .query_row(
                "SELECT MAX(generation) FROM provider_library_staging
                 WHERE provider = ?1 AND kind = ?2",
                params![provider, kind_str],
                |row| row.get(0),
            )
            .optional()
            .map_err(|err| db_err("reading staged provider_library generation", &err))?
            .flatten();
        let prev = committed.unwrap_or(0).max(staged.unwrap_or(0));
        Ok(u64::try_from(prev).unwrap_or(0).saturating_add(1))
    }

    /// Stage one page of `provider_library` rows stamped with `generation`.
    ///
    /// Rows remain invisible to [`Self::list_provider_library_items`] until
    /// [`Self::commit_provider_library_generation`] finishes the pass.
    ///
    /// # Errors
    /// Returns a storage error when encoding or writing fails.
    pub fn put_provider_library_page(
        &self,
        server: &ServerId,
        provider: &str,
        kind: ProviderCollectionKind,
        generation: u64,
        start_position: usize,
        items: &[ProviderItem],
    ) -> Fallible {
        if items.is_empty() {
            return Ok(());
        }
        let profile = self.profile(server)?;
        let mut conn = profile.lock_conn();
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting provider_library page tx", &err))?;
        let kind_str = kind.as_str();
        let gen_i64 = i64::try_from(generation).unwrap_or(i64::MAX);
        for (offset, item) in items.iter().enumerate() {
            let pos = i64::try_from(start_position.saturating_add(offset)).unwrap_or(i64::MAX);
            let payload = encode_provider_item(item)?;
            tx.execute(
                "INSERT INTO provider_library_staging
                   (provider, kind, id, position, generation, payload_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(provider, kind, id) DO UPDATE SET
                   position = excluded.position,
                   generation = excluded.generation,
                   payload_json = excluded.payload_json",
                params![provider, kind_str, item.id, pos, gen_i64, payload],
            )
            .map_err(|err| db_err("staging provider_library row", &err))?;
        }
        tx.commit()
            .map_err(|err| db_err("committing provider_library page tx", &err))?;
        Ok(())
    }

    /// Publish a completed pass for `(provider, kind)`: replace its rows with
    /// the staged ones and update `provider_library_state` atomically.
    ///
    /// # Errors
    /// Returns a storage error when the transaction fails.
    pub fn commit_provider_library_generation(
        &self,
        server: &ServerId,
        provider: &str,
        kind: ProviderCollectionKind,
        generation: u64,
        fetched_at_ms: u64,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let mut conn = profile.lock_conn();
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting provider_library commit tx", &err))?;
        let kind_str = kind.as_str();
        let gen_i64 = i64::try_from(generation).unwrap_or(i64::MAX);
        let ts = i64::try_from(fetched_at_ms).unwrap_or(i64::MAX);
        tx.execute(
            "DELETE FROM provider_library WHERE provider = ?1 AND kind = ?2",
            params![provider, kind_str],
        )
        .map_err(|err| db_err("clearing replaced provider_library rows", &err))?;
        tx.execute(
            "INSERT INTO provider_library
               (provider, kind, id, position, generation, payload_json)
             SELECT provider, kind, id, position, generation, payload_json
             FROM provider_library_staging
             WHERE provider = ?1 AND kind = ?2 AND generation = ?3",
            params![provider, kind_str, gen_i64],
        )
        .map_err(|err| db_err("publishing staged provider_library rows", &err))?;
        tx.execute(
            "DELETE FROM provider_library_staging WHERE provider = ?1 AND kind = ?2",
            params![provider, kind_str],
        )
        .map_err(|err| db_err("clearing provider_library_staging", &err))?;
        tx.execute(
            "INSERT INTO provider_library_state (provider, kind, generation, fetched_at_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(provider, kind) DO UPDATE SET
               generation = excluded.generation,
               fetched_at_ms = excluded.fetched_at_ms",
            params![provider, kind_str, gen_i64, ts],
        )
        .map_err(|err| db_err("upserting provider_library_state", &err))?;
        tx.commit()
            .map_err(|err| db_err("committing provider_library generation", &err))?;
        Ok(())
    }

    /// Read all published rows for `kind` across every provider in upstream order.
    ///
    /// # Errors
    /// Returns a storage error when querying or decoding fails.
    pub fn list_provider_library_items(
        &self,
        server: &ServerId,
        kind: ProviderCollectionKind,
    ) -> Fallible<Vec<ProviderItem>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut stmt = conn
            .prepare(
                "SELECT payload_json
                 FROM provider_library
                 WHERE kind = ?1
                 ORDER BY provider ASC, position ASC",
            )
            .map_err(|err| db_err("preparing provider_library query", &err))?;
        let rows = stmt
            .query_map(params![kind.as_str()], |row| row.get::<_, String>(0))
            .map_err(|err| db_err("querying provider_library", &err))?;
        let mut out = Vec::new();
        for row in rows {
            let raw = row.map_err(|err| db_err("reading provider_library row", &err))?;
            out.push(decode_provider_item(&raw)?);
        }
        Ok(out)
    }

    /// Persist `ok` mix sections. A failed section leaves its stored row
    /// untouched, unless it failed because the account is gone.
    ///
    /// # Errors
    /// Returns a storage error when encoding or writing fails.
    pub fn store_mix_sections(
        &self,
        server: &ServerId,
        sections: &[MixSection],
        fetched_at_ms: u64,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let mut conn = profile.lock_conn();
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting mix_sections tx", &err))?;
        let ts = i64::try_from(fetched_at_ms).unwrap_or(i64::MAX);
        for (idx, section) in sections.iter().enumerate() {
            if section.is_unlinked() {
                tx.execute(
                    "DELETE FROM mix_sections WHERE provider = ?1",
                    params![section.provider],
                )
                .map_err(|err| db_err("deleting unlinked mix_sections row", &err))?;
            }
            if section.state != MixSectionState::Ok {
                continue;
            }
            let pos = i64::try_from(idx).unwrap_or(i64::MAX);
            let payload = encode_mixes(&section.mixes)?;
            tx.execute(
                "INSERT INTO mix_sections (provider, provider_name, position, fetched_at_ms, payload_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(provider) DO UPDATE SET
                   provider_name = excluded.provider_name,
                   position = excluded.position,
                   fetched_at_ms = excluded.fetched_at_ms,
                   payload_json = excluded.payload_json",
                params![section.provider, section.provider_name, pos, ts, payload],
            )
            .map_err(|err| db_err("upserting mix_sections row", &err))?;
        }
        tx.commit()
            .map_err(|err| db_err("committing mix_sections tx", &err))?;
        Ok(())
    }

    /// Load cached mix sections in feed order with their oldest fetch timestamp.
    ///
    /// # Errors
    /// Returns a storage error when querying or decoding fails.
    pub fn load_mix_sections(&self, server: &ServerId) -> Fallible<StoredMixFeed> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let mut stmt = conn
            .prepare(
                "SELECT provider, provider_name, fetched_at_ms, payload_json
                 FROM mix_sections
                 ORDER BY position ASC, provider ASC",
            )
            .map_err(|err| db_err("preparing mix_sections query", &err))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|err| db_err("querying mix_sections", &err))?;
        let mut sections = Vec::new();
        let mut oldest: Option<u64> = None;
        for row in rows {
            let (provider, provider_name, ts_raw, payload) =
                row.map_err(|err| db_err("reading mix_sections row", &err))?;
            let ts = u64::try_from(ts_raw).unwrap_or(0);
            oldest = Some(oldest.map_or(ts, |cur| cur.min(ts)));
            sections.push(decode_mix_section(provider, provider_name, &payload)?);
        }
        Ok(StoredMixFeed {
            sections,
            oldest_fetched_at_ms: oldest,
        })
    }

    /// Delete every cached library and mix row belonging to `provider` and
    /// tell whether there were any.
    ///
    /// # Errors
    /// Returns a storage error when the transaction fails.
    pub fn delete_provider_data(&self, server: &ServerId, provider: &str) -> Fallible<bool> {
        let profile = self.profile(server)?;
        let mut conn = profile.lock_conn();
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting provider unlink cleanup tx", &err))?;
        let items = tx
            .execute(
                "DELETE FROM provider_library WHERE provider = ?1",
                params![provider],
            )
            .map_err(|err| db_err("deleting provider_library rows", &err))?;
        tx.execute(
            "DELETE FROM provider_library_staging WHERE provider = ?1",
            params![provider],
        )
        .map_err(|err| db_err("deleting provider_library_staging rows", &err))?;
        tx.execute(
            "DELETE FROM provider_library_state WHERE provider = ?1",
            params![provider],
        )
        .map_err(|err| db_err("deleting provider_library_state rows", &err))?;
        let mixes = tx
            .execute(
                "DELETE FROM mix_sections WHERE provider = ?1",
                params![provider],
            )
            .map_err(|err| db_err("deleting mix_sections rows", &err))?;
        tx.commit()
            .map_err(|err| db_err("committing provider unlink cleanup tx", &err))?;
        Ok(items > 0 || mixes > 0)
    }
}
