# timbre-client-core

## Purpose

Implements pure, headless, UI-agnostic client state machines and deterministic
render math: `QueueEngine`, `LyricsEngine` + `SpringScroll`, `RecoveryRouter`,
`SearchIndex` + `fold_text`, `OutboxQueue`, `AmbientField`, and
`SphereProjector`.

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
- `AmbientField` writes into a reusable `160x100` pixel buffer with zero
  per-frame heap reallocations.
- Every `FailureCode` and `LogEvent` constant declared here carries the `core.`
  prefix.

## Failures

- Pure computations return structured domain outcomes (`StepPrevious`,
  `RecoverySurface`, `DeliveryOutcome`) rather than panicking on edge inputs.
