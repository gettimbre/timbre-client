# timbre-client-core

## Purpose

Implements pure, headless, UI-agnostic client state machines and deterministic
render math: `PlaybackSession` + `ScrobbleTracker`, `QueueEngine`,
`LyricsEngine` + `SpringScroll`, `RecoveryRouter`, `SearchIndex` + `fold_text`,
`OutboxQueue`, `SyncCoordinator`, `PlaybackResilience`, `ReportGate`, `UiScale`, `AmbientField`, and `SphereProjector`.

## Dependencies

- `timbre-client-kernel` and Rust `std` only.
- Zero external crates.

## Invariants

- Every state machine runs deterministically in headless tests with zero GPU,
  audio hardware, filesystem, or network I/O.
- `QueueEngine` preserves original track ordering across shuffle toggles and
  bumps `generation_id` on every mutation.
- `RecoveryRouter` never maps `5xx`/`503` responses to `NotFound` and preserves
  playback queue and playhead on `AuthRevoked`.
- `SyncCoordinator` drives multi-page bootstrap and incremental delta sync,
  isolates `reset_required` wipes per server domain with a reset loop guard,
  hydrates stale playlists, prunes catalog-deleted tracks from local playlists
  and play queues, and flags offline bundles stale when `validator` changes.
- `PlaybackResilience` allows two reconnects per stretch of healthy playback,
  one retry of a failed start, and three automatic skips in a row.
- `ReportGate` admits one report per problem every 6 hours and five per hour.
- `AmbientField` writes into a reusable `160x100` pixel buffer with zero
  per-frame heap reallocations.
- Every `FailureCode` and `LogEvent` constant declared here carries the `core.`
  prefix.

## Failures

- `core.sync_reset_loop`: server repeatedly demanded `reset_required` beyond the configured cap.
- `core.sync_page_limit`: sync exceeded its page budget without finishing.
- `core.sync_stalled_cursor`: server returned `has_more = true` without advancing `next_cursor`.
