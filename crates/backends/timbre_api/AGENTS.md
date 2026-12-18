# timbre-backend-api

## Purpose

Tier-1 native Timbre `/api/v1` `Backend` implementation over `timbre-edge-http`,
covering capability discovery, auth session & device logout, multi-domain delta
sync, catalog/folder/lyrics/search browsing, library scan, conditional artwork
fetching, direct byte-range & transcoded audio streaming (`X-Timbre-Start-Ms`),
idempotent scrobbling, favorites/ratings, cross-device play queue, bookmarks,
and optimistic-concurrency playlist edits.

## Dependencies

- `timbre-client-kernel`, `timbre-edge-http`
- External crates listed in `deps.allow`: `http`, `serde`, `serde_json`, `url`
  (plus `bytes`, `http-body-util`, `hyper`, `hyper-util`, `timbre-edge-storage`,
  and `tokio` in `dev-dependencies` for local mock and live `timbre.exe` tests).

## Invariants

- Sends `X-Timbre-Key` for `AuthCredential::ApiKey`, `Authorization: Bearer`
  for `AuthCredential::Bearer`, and no auth header for `AuthCredential::None`.
- Always attaches `Content-Type: application/json` to all `POST`, `PUT`, and
  `PATCH` requests (including empty-body mutations) for forward-auth CSRF safety.
- Maps Timbre's `{ "error": { "code", "message" } }` envelope accurately into
  `ClientFailure` / `RecoveryKind` and never masks `5xx`, `408`, or `429` as `404`.
- Classifies bodiless stream `HEAD` errors by `X-Timbre-Error-Code`; without
  the header it probes the JSON body with a `GET` for `409` (and `401` on remote
  tracks) and never assumes DRM.
- Paginates `GET /api/v1/playlists/{id}` completely so playlists larger than one
  page hydrate all ordered track ids.
- `diagnostics_bundle` and `submit_diagnostics_report` treat a missing or
  forbidden route as "not offered", since older servers do not have it.
- Every `FailureCode` and `LogEvent` constant carries the `timbre_api.` prefix.

## Failures

- `timbre_api.invalid_base_url`: configured server base URL is not `http`/`https`.
- `timbre_api.unauthorized`: credential rejected or revoked (`401` -> `RecoveryKind::AuthRevoked`).
- `timbre_api.not_found`: target resource absent on server (`404` -> `RecoveryKind::NotFound`).
- `timbre_api.conflict`: optimistic concurrency conflict (`409 playlists.conflict` -> `RecoveryKind::Conflict`).
- `timbre_api.track_unavailable`: provider refuses to stream the item for this account, e.g. preview only (`providers.track_unavailable` -> `RecoveryKind::TrackUnavailable`).
- `timbre_api.library_permission`: server reported unreadable library root (`RecoveryKind::LibraryPermission`).
- `timbre_api.server_unavailable`: transient `408`, `429`, or `5xx` (`RecoveryKind::ServerUnreachable`).
- `timbre_api.request_rejected`: non-retryable `4xx` client request rejection.
- `timbre_api.invalid_response`: malformed JSON response, invalid ID, or missing required header.
