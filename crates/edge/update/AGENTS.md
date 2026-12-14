# timbre-edge-update

## Purpose

Tier-1 verified self-update of `timbre-desktop`: latest-release lookup with
an on-disk `ETag` cache and a `releases/latest` redirect fallback, the
HTTPS-only GitHub host allowlist applied to every redirect hop,
`SHA256SUMS.txt` verification before any archive entry is read,
entry-checked zip and tar.gz reading, package-manager detection, and the
`.old` executable swap with stale cleanup and relaunch.

## Dependencies

- `timbre-client-kernel`, `timbre-edge-http`
- External crates listed in `deps.allow`: `bytes`, `flate2`, `http`, `serde`,
  `serde_json`, `tar`, `url`, `zip` (`deflate-flate2` only).

## Invariants

- The repository slug `gettimbre/timbre-client`, the host allowlist, and
  every request URL are constants in `policy.rs`; no config value, API
  field, or server answer can change a host, repository, or download URL.
  The API answer contributes only the tag, which must parse as a version.
- Every hop is `https` on port 443 to `api.github.com`, `github.com`,
  `objects.githubusercontent.com`, or `release-assets.githubusercontent.com`,
  without URL credentials; redirects are followed here (at most 5), never
  by the HTTP client. A refused hop does not fall back to another path.
- The desktop host builds the update `HttpClient` with
  `TlsProfile::PublicWeb` and no TOFU pin store: GitHub does not offer the
  hybrid group yet, and its certificates must verify against the OS store.
- Requests carry only `User-Agent: timbre-desktop/<version>`, `Accept` on
  the API call, and `If-None-Match` when an `ETag` is cached. No telemetry.
- The archive digest is compared (constant time) with its `SHA256SUMS.txt`
  line before the archive is opened. One traversal, absolute, drive, link,
  or non-regular entry rejects the whole archive; only the root executable
  is read, capped at 512 MiB.
- Scoop, Homebrew, and `WinGet` installs are never replaced; the caller
  gets the manager's command, or for `WinGet` (no client package is
  published, so no id is named) a hint and the releases page. Only strictly newer versions are installed.
- The swap stages `<exe>.new`, renames the running file to `<exe>.old`
  (parking a locked earlier `.old` under a unique name), renames the staged
  file into place, and rolls back on failure. `remove_stale` deletes
  leftovers at start-up.
- Automatic checks run at most once per 24 h and never when
  `TIMBRE_NO_UPDATE_CHECK` is set or the user turned them off.

## Failures

- `update.url_refused`, `update.bad_response`, `update.bad_version`,
  `update.sums_invalid`, `update.hash_mismatch`, `update.archive_invalid`,
  `update.install_failed`, `update.managed_install`,
  `update.unsupported_platform`, `update.not_newer`.
- Log events: `update.checked`, `update.installed`, `update.stale_removed`.
