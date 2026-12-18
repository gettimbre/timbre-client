-- Per-server SQLite WAL mirror, offline bundles, artwork cache, outbox, and TOFU pins.

CREATE TABLE IF NOT EXISTS sync_state (
    domain TEXT PRIMARY KEY,
    cursor TEXT NOT NULL,
    latest_seq INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS artists (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    sort_name TEXT,
    album_count INTEGER NOT NULL,
    cover_art_id TEXT,
    payload_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS albums (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    artist_id TEXT,
    artist_name TEXT NOT NULL,
    year INTEGER,
    track_count INTEGER NOT NULL,
    duration_ms INTEGER NOT NULL,
    cover_art_id TEXT,
    payload_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS tracks (
    id TEXT PRIMARY KEY,
    album_id TEXT NOT NULL,
    title TEXT NOT NULL,
    artist_name TEXT NOT NULL,
    album_title TEXT NOT NULL,
    duration_ms INTEGER NOT NULL,
    track_number INTEGER,
    disc_number INTEGER,
    validator TEXT,
    container TEXT,
    codec TEXT,
    cover_art_id TEXT,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_tracks_album ON tracks(album_id);
CREATE INDEX IF NOT EXISTS idx_tracks_browse ON tracks((artist_name = ''), artist_name COLLATE NOCASE, album_title COLLATE NOCASE, disc_number, track_number);

CREATE TABLE IF NOT EXISTS playlists (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    track_count INTEGER NOT NULL,
    hydrated_updated_at_ms INTEGER,
    payload_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS playlist_tracks (
    playlist_id TEXT NOT NULL,
    position INTEGER NOT NULL,
    track_id TEXT NOT NULL,
    PRIMARY KEY (playlist_id, position),
    FOREIGN KEY (playlist_id) REFERENCES playlists(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS favorites (
    kind TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    starred_at_ms INTEGER NOT NULL,
    PRIMARY KEY (kind, entity_id)
);

CREATE TABLE IF NOT EXISTS ratings (
    kind TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    rating INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    PRIMARY KEY (kind, entity_id)
);

CREATE TABLE IF NOT EXISTS track_plays (
    track_id TEXT PRIMARY KEY,
    play_count INTEGER NOT NULL,
    last_played_ms INTEGER
);

CREATE TABLE IF NOT EXISTS bookmarks (
    track_id TEXT PRIMARY KEY,
    position_ms INTEGER NOT NULL,
    comment TEXT,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS play_queue (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    payload_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS download_jobs (
    id TEXT PRIMARY KEY,
    track_id TEXT NOT NULL UNIQUE,
    status TEXT NOT NULL,
    bytes_done INTEGER NOT NULL,
    total_bytes INTEGER,
    etag TEXT,
    validator TEXT,
    temp_file TEXT NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS offline_tracks (
    track_id TEXT PRIMARY KEY,
    blob_sha256 TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    validator TEXT,
    artwork_id TEXT,
    lyrics_json TEXT NOT NULL,
    stale INTEGER NOT NULL DEFAULT 0,
    committed_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS art_cache (
    art_id TEXT NOT NULL,
    size_px INTEGER NOT NULL,
    etag TEXT,
    content_type TEXT,
    file_name TEXT,
    bytes INTEGER NOT NULL,
    fetched_at_ms INTEGER NOT NULL,
    not_found INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (art_id, size_px)
);

CREATE TABLE IF NOT EXISTS outbox_meta (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    next_seq INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS outbox_pending (
    seq INTEGER PRIMARY KEY,
    payload_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS outbox_dead_letter (
    seq INTEGER PRIMARY KEY,
    payload_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS tofu_pins (
    host_port TEXT PRIMARY KEY,
    sha256_hex TEXT NOT NULL,
    pinned_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS federated_entities (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    generation INTEGER NOT NULL DEFAULT 0,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_federated_entities_kind ON federated_entities(kind);

CREATE TABLE IF NOT EXISTS entity_aliases (
    from_id TEXT PRIMARY KEY,
    to_id TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS lyrics_offsets (
    track_id TEXT PRIMARY KEY,
    offset_ms INTEGER NOT NULL,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS provider_library (
    provider TEXT NOT NULL,
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    position INTEGER NOT NULL,
    generation INTEGER NOT NULL,
    payload_json TEXT NOT NULL,
    PRIMARY KEY (provider, kind, id)
);

CREATE INDEX IF NOT EXISTS idx_provider_library_kind ON provider_library(kind, provider, position);

CREATE TABLE IF NOT EXISTS provider_library_staging (
    provider TEXT NOT NULL,
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    position INTEGER NOT NULL,
    generation INTEGER NOT NULL,
    payload_json TEXT NOT NULL,
    PRIMARY KEY (provider, kind, id)
);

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
);
