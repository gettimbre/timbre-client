//! Per-server directory layout, strict `ServerId` validation, SQLite WAL
//! initialization, and persisted LAN TOFU pin store.

use crate::events::{corrupt_err, db_err, failures, io_err, log_events};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use timbre_client_kernel::{
    ClientFailure, Fallible, Level, LogValue, Logger, NoopLogger, RecoveryKind, ServerId,
    TofuPinStore,
};

const SCHEMA_SQL: &str = include_str!("schema.sql");
/// Current SQLite mirror schema version stored in `PRAGMA user_version`.
pub const CURRENT_SCHEMA_VERSION: i32 = 4;
/// Maximum allowed byte length for a filesystem-safe server profile id.
pub const MAX_SERVER_ID_LEN: usize = 64;

/// Validate that `server` matches `^[a-z0-9_-]{1,64}$`, rejects Windows reserved
/// device names, and contains zero path traversal.
///
/// # Errors
/// Returns `storage.invalid_server_id` when `server` contains uppercase letters,
/// dots, path separators, Windows device names, or exceeds 64 bytes.
pub fn validate_server_id(server: &ServerId) -> Fallible<&str> {
    let raw = server.as_str();
    let valid = !raw.is_empty()
        && raw.len() <= MAX_SERVER_ID_LEN
        && !is_windows_reserved_stem(raw)
        && raw
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'));
    if valid {
        Ok(raw)
    } else {
        Err(Box::new(ClientFailure::new(
            failures::INVALID_SERVER_ID,
            RecoveryKind::Internal,
            "Server identifier must be a non-reserved name of 1..=64 lowercase ASCII letters, digits, '_' or '-'.",
        )))
    }
}

fn is_windows_reserved_stem(raw: &str) -> bool {
    matches!(
        raw,
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

pub(crate) struct ServerProfile {
    pub(crate) conn: Mutex<Connection>,
    pub(crate) blobs_dir: PathBuf,
    pub(crate) art_dir: PathBuf,
}

impl ServerProfile {
    pub(crate) fn lock_conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Strict per-server SQLite WAL mirror, offline bundle store, disk artwork store,
/// outbox persistence, and TOFU pin store rooted at `<root>/profiles/<server_id>/`.
pub struct SqliteStorage {
    pub(crate) root: PathBuf,
    profiles: Mutex<HashMap<String, Arc<ServerProfile>>>,
    logger: Arc<dyn Logger>,
    negative_art_ttl_ms: u64,
}

impl SqliteStorage {
    /// Open or initialize storage rooted at `root`.
    ///
    /// # Errors
    /// Returns `storage.io_failed` if the root directory cannot be created.
    pub fn new(root: impl Into<PathBuf>, logger: Arc<dyn Logger>) -> Fallible<Self> {
        let root = root.into();
        std::fs::create_dir_all(root.join("profiles"))
            .map_err(|err| io_err("creating profiles root", &err))?;
        Ok(Self {
            root,
            profiles: Mutex::new(HashMap::new()),
            logger,
            negative_art_ttl_ms: crate::art_store::DEFAULT_NEGATIVE_ART_TTL_MS,
        })
    }

    /// Open storage with [`NoopLogger`].
    ///
    /// # Errors
    /// Returns `storage.io_failed` if the root directory cannot be created.
    pub fn open(root: impl Into<PathBuf>) -> Fallible<Self> {
        Self::new(root, Arc::new(NoopLogger))
    }

    /// Override the `404` negative artwork cache TTL (defaults to 300s).
    #[must_use]
    pub const fn with_negative_art_ttl_ms(mut self, ttl_ms: u64) -> Self {
        self.negative_art_ttl_ms = ttl_ms;
        self
    }

    pub(crate) const fn negative_art_ttl_ms(&self) -> u64 {
        self.negative_art_ttl_ms
    }

    pub(crate) fn logger(&self) -> &dyn Logger {
        self.logger.as_ref()
    }

    /// Return the isolated profile directory `<root>/profiles/<server_id>`.
    ///
    /// # Errors
    /// Returns `storage.invalid_server_id` when `server` fails strict validation.
    pub fn profile_dir(&self, server: &ServerId) -> Fallible<PathBuf> {
        let id = validate_server_id(server)?;
        Ok(self.root.join("profiles").join(id))
    }

    /// Return a [`TofuPinStore`] scoped to `server`'s `tofu_pins` table.
    ///
    /// # Errors
    /// Returns `storage.invalid_server_id` if `server` is invalid.
    pub fn tofu_pin_store(self: &Arc<Self>, server: ServerId) -> Fallible<ServerTofuPinStore> {
        validate_server_id(&server)?;
        Ok(ServerTofuPinStore {
            storage: Arc::clone(self),
            server,
        })
    }

    pub(crate) fn profile(&self, server: &ServerId) -> Fallible<Arc<ServerProfile>> {
        let id = validate_server_id(server)?;
        {
            let guard = self.profiles.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(existing) = guard.get(id) {
                return Ok(Arc::clone(existing));
            }
        }
        let dir = self.root.join("profiles").join(id);
        let blobs_dir = dir.join("blobs");
        let art_dir = dir.join("art");
        std::fs::create_dir_all(&blobs_dir).map_err(|err| io_err("creating blobs dir", &err))?;
        std::fs::create_dir_all(&art_dir).map_err(|err| io_err("creating art dir", &err))?;

        let db_path = dir.join("catalog.db");
        let conn = open_and_migrate(&db_path)?;
        if self.logger.enabled(Level::Info, log_events::DB_OPENED) {
            self.logger.emit(
                Level::Info,
                log_events::DB_OPENED,
                &[("server", id.log_value())],
            );
        }
        let created = Arc::new(ServerProfile {
            conn: Mutex::new(conn),
            blobs_dir,
            art_dir,
        });
        let mut guard = self.profiles.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = guard
            .entry(id.to_owned())
            .or_insert_with(|| Arc::clone(&created));
        Ok(Arc::clone(entry))
    }

    /// Read a stored SHA-256 TOFU pin for `(server, host_port)`.
    ///
    /// # Errors
    /// Returns a storage error if the database cannot be queried.
    pub fn get_tofu_pin(&self, server: &ServerId, host_port: &str) -> Fallible<Option<String>> {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        conn.query_row(
            "SELECT sha256_hex FROM tofu_pins WHERE host_port = ?1",
            params![host_port],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|err| db_err("reading tofu_pins", &err))
    }

    /// Save or update a SHA-256 TOFU pin using `ON CONFLICT DO UPDATE`.
    ///
    /// # Errors
    /// Returns a storage error if the write fails.
    pub fn save_tofu_pin(
        &self,
        server: &ServerId,
        host_port: &str,
        sha256_hex: &str,
        pinned_at_ms: u64,
    ) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        let ts = i64::try_from(pinned_at_ms).unwrap_or(i64::MAX);
        conn.execute(
            "INSERT INTO tofu_pins (host_port, sha256_hex, pinned_at_ms)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(host_port) DO UPDATE SET
               sha256_hex = excluded.sha256_hex,
               pinned_at_ms = excluded.pinned_at_ms",
            params![host_port, sha256_hex, ts],
        )
        .map_err(|err| db_err("writing tofu_pins", &err))?;
        Ok(())
    }

    /// Remove any stored TOFU pin for `(server, host_port)`.
    ///
    /// # Errors
    /// Returns a storage error if the delete fails.
    pub fn delete_tofu_pin(&self, server: &ServerId, host_port: &str) -> Fallible {
        let profile = self.profile(server)?;
        let conn = profile.lock_conn();
        conn.execute(
            "DELETE FROM tofu_pins WHERE host_port = ?1",
            params![host_port],
        )
        .map_err(|err| db_err("deleting tofu_pins", &err))?;
        Ok(())
    }
}

fn open_and_migrate(path: &Path) -> Fallible<Connection> {
    let mut conn = Connection::open(path).map_err(|err| db_err("opening catalog.db", &err))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;",
    )
    .map_err(|err| db_err("configuring SQLite pragmas", &err))?;
    let mut version: i32 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(|err| db_err("reading SQLite user_version", &err))?;
    if version > CURRENT_SCHEMA_VERSION {
        return Err(corrupt_err(format!(
            "unsupported catalog.db schema version {version} (max supported {CURRENT_SCHEMA_VERSION})"
        )));
    }
    if version < 1 {
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting schema bootstrap", &err))?;
        tx.execute_batch(SCHEMA_SQL)
            .map_err(|err| db_err("applying SQLite schema", &err))?;
        tx.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION)
            .map_err(|err| db_err("updating SQLite user_version", &err))?;
        tx.commit()
            .map_err(|err| db_err("committing schema bootstrap", &err))?;
        version = CURRENT_SCHEMA_VERSION;
    }
    if version < 2 {
        // Existing v1 mirrors synced playlists and activity without
        // X-Timbre-Capabilities: entities=1, so remote track references were
        // stripped. Reset only playlists/activity cursors and hydration flags
        // while keeping the local catalog mirror intact.
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting schema v2 migration", &err))?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS federated_entities (
                 id TEXT PRIMARY KEY,
                 kind TEXT NOT NULL,
                 generation INTEGER NOT NULL DEFAULT 0,
                 payload_json TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_federated_entities_kind
                 ON federated_entities(kind);
             CREATE TABLE IF NOT EXISTS entity_aliases (
                 from_id TEXT PRIMARY KEY,
                 to_id TEXT NOT NULL
             );
             DELETE FROM sync_state WHERE domain IN ('playlists', 'activity');
             UPDATE playlists SET hydrated_updated_at_ms = NULL;",
        )
        .map_err(|err| db_err("applying SQLite schema v2 migration", &err))?;
        tx.pragma_update(None, "user_version", 2_i32)
            .map_err(|err| db_err("updating SQLite user_version to 2", &err))?;
        tx.commit()
            .map_err(|err| db_err("committing schema v2 migration", &err))?;
        version = 2;
    }
    if version < 3 {
        let tx = conn
            .transaction()
            .map_err(|err| db_err("starting schema v3 migration", &err))?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS lyrics_offsets (
                 track_id TEXT PRIMARY KEY,
                 offset_ms INTEGER NOT NULL,
                 updated_at_ms INTEGER NOT NULL
             );",
        )
        .map_err(|err| db_err("applying SQLite schema v3 migration", &err))?;
        tx.pragma_update(None, "user_version", 3_i32)
            .map_err(|err| db_err("updating SQLite user_version to 3", &err))?;
        tx.commit()
            .map_err(|err| db_err("committing schema v3 migration", &err))?;
        version = 3;
    }
    if version < 4 {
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
        version = 4;
    }
    debug_assert_eq!(version, CURRENT_SCHEMA_VERSION);
    Ok(conn)
}

/// [`TofuPinStore`] adapter backed by one server profile's `tofu_pins` table.
pub struct ServerTofuPinStore {
    storage: Arc<SqliteStorage>,
    server: ServerId,
}

impl TofuPinStore for ServerTofuPinStore {
    fn pin_for(&self, host_port: &str) -> Option<String> {
        self.storage
            .get_tofu_pin(&self.server, host_port)
            .ok()
            .flatten()
    }

    fn save_pin(&self, host_port: &str, sha256_hex: &str, pinned_at_ms: u64) -> Fallible {
        self.storage
            .save_tofu_pin(&self.server, host_port, sha256_hex, pinned_at_ms)
    }

    fn remove_pin(&self, host_port: &str) -> Fallible {
        self.storage.delete_tofu_pin(&self.server, host_port)
    }
}
