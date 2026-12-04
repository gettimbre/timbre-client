//! Tier-1 per-server SQLite WAL mirror, resumable atomic offline bundles,
//! persisted outbox, persisted LAN TOFU pins, and disk artwork store.

pub mod art_store;
mod browse;
mod codec;
mod events;
pub mod offline;
pub mod prefs;
pub mod store;
mod sync_io;

pub use art_store::{ArtCacheLookup, DEFAULT_NEGATIVE_ART_TTL_MS};
pub use events::{failures, log_events};
pub use prefs::{ClientPrefsRecord, SavedServerRecord};
pub use store::{MAX_SERVER_ID_LEN, ServerTofuPinStore, SqliteStorage, validate_server_id};
pub use sync_io::CATALOG_TXN_CHUNK_SIZE;
