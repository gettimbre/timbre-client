# timbre-edge-local-server

## Purpose

Manages an optional local `timbre` sidecar process for standalone desktop use
without a remote self-hosted server. Handles verified on-demand acquisition of
the official `timbre` server and `timbre-providers` release archives, isolated
local workspace configuration under `<data_dir>/local-server/`, idempotent
local admin/device-key provisioning, ephemeral loopback (`127.0.0.1:0`) port
discovery, and clean stdin-EOF shutdown on disconnect or app exit.

## Dependencies

- `timbre-client-kernel` (Tier 0 failure, secret, and logging types)
- `timbre-edge-diagnostics` (`RotatingFile` for the sidecar log)
- `timbre-edge-http` (`HttpClient` with `TlsProfile::PublicWeb` and `sha256_hex`)
- `timbre-edge-update` (HTTPS GitHub allowlist, `SHA256SUMS.txt` verification,
  entry-checked archive extraction)
- `serde_json` (parsing structured JSON log lines emitted by `timbre serve`)

## Invariants

- The managed server stays strictly inside `<data_dir>/local-server/` and never
  modifies a user's manual `timbre.toml` or data directory.
- Downloaded server and provider archives come exclusively from official
  `gettimbre/timbre` and `gettimbre/timbre-providers` GitHub Releases and are
  verified against `SHA256SUMS.txt` before unpacking.
- After a client update the managed server and plugins are refreshed once; the
  old ones stay in use when the download fails.
- Sidecar output goes redacted to `<data_dir>/logs/local-server.log`.
- Every managed provider binary is SHA-256 pinned in the generated `timbre.toml`.
- Listening addresses reported by the sidecar are accepted only when they parse
  as loopback (`127.0.0.1:<port>` or `[::1]:<port>`) with a non-zero port.
- The sidecar is spawned with piped stdin and `--exit-on-stdin-eof` so closing
  the handle or exiting `timbre-desktop` cleanly terminates both `timbre` and
  its child provider plugins without requiring `unsafe` OS process-group FFI.

## Failures

All failures are declared in `src/events.rs` with the `local_server.` prefix
(`binary_missing`, `bootstrap_failed`, `config_failed`, `io`, `spawn_failed`,
`startup_timeout`). Structured lifecycle events use the same prefix.
