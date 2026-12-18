# timbre-client-kernel

## Purpose

Defines Tier-0 client domain contracts shared across desktop and future mobile
targets: validated strong IDs, `Secret<T>`, typed logging (`LogEvent`, `Level`,
`LogValue`, `Logger`), classified errors (`FailureCode`, `RecoveryKind`,
`ClientFailure`, `TlsMismatch`), the Timbre server failure codes the client
acts on with their single classifier (`server_code`, `ServerFailure`), lock-free `PlaybackClock`, wire-compatible
`SyncCursor`, Timbre `/api/v1` catalog/browsing/sync/offline/outbox/media
models, compact search projection (`SearchEntry`, `fold_text`), Round 5 visual
enums/palettes, and Tier-1 port traits (`Backend` with its `ProviderCatalog` supertrait, `AudioDsp`, `CacheStore`,
`CredentialStore`, `TofuPinStore`).

## Dependencies

- Rust `std` only.
- Zero external crates and zero workspace crate dependencies.

## Invariants

- `PlaybackClock` updates and reads use atomics only: zero locks and zero heap
  allocations so real-time audio callbacks and 120fps paint loops never contend.
- `SyncCursor::encode` and `SyncCursor::parse` match Timbre server's `/api/v1`
  keyset cursor wire contract verbatim.
- `Secret<T>` always redacts `Debug`, `Display`, and `LogValue` to `"***"`.
- `redact` masks keys, cookies, tokens, passwords, query values, e-mail
  addresses, and home directories; logs and reports pass through it.
- Every `FailureCode` and `LogEvent` constant declared here carries the
  `kernel.` prefix.
- `ServerFailure::classify` is the only place a server failure code decides a
  recovery; `timbre_api` and `RecoveryRouter` both call it.

## Failures

- `kernel.invalid_id`: malformed or oversized opaque identifier.
- `kernel.invalid_cursor`: malformed sync cursor wire string.
- `kernel.port_unavailable`: requested port capability is absent.
