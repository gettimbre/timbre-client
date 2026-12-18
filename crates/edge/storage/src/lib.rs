//! Tier-1 per-server SQLite WAL mirror, resumable atomic offline bundles,
//! persisted outbox, persisted LAN TOFU pins, and disk artwork store.

mod art_evict;
mod art_path;
pub mod art_store;
mod browse;
mod codec;
mod events;
mod lyrics_offsets;
pub mod offline;
pub mod prefs;
pub mod provider_library;
pub mod store;
mod sync_io;

pub use art_evict::DEFAULT_MAX_ART_CACHE_BYTES;
pub use art_store::{ArtCacheLookup, DEFAULT_NEGATIVE_ART_TTL_MS};
pub use events::{failures, log_events};
pub use prefs::{ClientPrefsRecord, SavedServerRecord};
pub use provider_library::StoredMixFeed;
pub use store::{
    CURRENT_SCHEMA_VERSION, MAX_SERVER_ID_LEN, ServerTofuPinStore, SqliteStorage,
    validate_server_id,
};
pub use sync_io::CATALOG_TXN_CHUNK_SIZE;
