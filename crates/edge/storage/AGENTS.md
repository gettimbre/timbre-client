# timbre-edge-storage

## Purpose

Tier-1 per-server SQLite WAL mirror, local mirror browse/activity queries,
atomic client preferences store, resumable atomic offline audio bundles,
persisted offline mutation outbox, persisted LAN TOFU certificate pins, and
content-addressed disk artwork store with bounded `404` negative caching.

## Dependencies

- `timbre-client-kernel`
- External crates listed in `deps.allow`: `rusqlite` (`bundled`), `sha2`,
  `serde`, `serde_json`.

## Invariants

- Strict per-server directory isolation: `<root>/profiles/<server_id>/catalog.db`,
  `blobs/`, and `art/`; `server_id` must match `^[a-z0-9_-]{1,64}$` with zero
  path traversal.
- SQLite opens with `journal_mode = WAL`, `synchronous = NORMAL`,
  `foreign_keys = ON`, and `busy_timeout = 5000`.
- Every catalog, playlist, activity, and cache upsert uses
  `INSERT ... ON CONFLICT(...) DO UPDATE SET ...` and never `INSERT OR REPLACE`.
- Large catalog sync imports commit in bounded 2,000-track transactions;
  changed track `validator` values automatically flag committed
  `offline_tracks.stale = 1`.
- `load_search_entries` queries only `(id, title, artist_name, album_title)`
  without decoding `payload_json`.
- Offline downloads write to `blobs/<job_id>.part`, verify SHA-256 on
  completion, rename atomically to `blobs/<sha256>.blob`, and commit
  `offline_tracks` + remove `download_jobs` in one transaction.
- Disk artwork cache negative-caches only HTTP `404` for a bounded TTL (300s)
  and never negative-caches `5xx`/`503`/timeout responses.
- Every `FailureCode` and `LogEvent` constant carries the `storage.` prefix.

## Failures

- `storage.invalid_server_id`: server identifier violated `^[a-z0-9_-]{1,64}$`.
- `storage.io_failed`: filesystem directory, temp-file, or blob I/O failed.
- `storage.db_failed`: SQLite open, migration, query, or transaction failed.
- `storage.corrupt_record`: stored JSON payload or identifier failed decoding.
- `storage.download_not_found`: referenced resumable download job does not exist.
- `storage.download_offset_mismatch`: appended chunk offset diverged from partial file state.
