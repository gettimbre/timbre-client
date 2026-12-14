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
  hybrid group yet, and its certificates verify against the compiled-in
  Mozilla roots (`webpki-roots`), never roots added to the OS store.
- Requests carry only `User-Agent: timbre-desktop/<version>`, `Accept` on
  the API call, and `If-None-Match` when an `ETag` is cached. No telemetry.
- The archive digest is compared (constant time) with its `SHA256SUMS.txt`
  line before the archive is opened. One traversal, absolute, drive, link,
  or non-regular entry rejects the whole archive; only the root executable
  is read, capped at 512 MiB.
- Scoop, Homebrew, and `WinGet` installs are never replaced; the caller
  gets the manager's command, or for `WinGet` (no client package is
  published, so no id is named) a hint and the releases page. Only
  strictly newer versions are installed.
- Install-kind detection (`install_kind.rs`) is structural (Scoop
  `apps/<app>/(current|<version>)/` with `manifest.json` and
  `install.json`, any `WinGet/Packages` or `WinGet/Links`, any `Cellar` or
  `Caskroom`, `HOMEBREW_PREFIX`) and shares its rules and vectors with the
  server's `InstallKind::classify`; change both together.
- The swap holds `<exe>.update.lock` throughout, stages under a unique
  `<exe>.<pid>-<nanos>.new` that carries the current file's owner and mode
  on Unix, and refuses when that copy fails. On Unix the target is
  hard-linked to `.old` and the staged file renamed over it, so the target
  never goes missing; on Windows it is renamed aside first, and a missing
  target is restored from the newest `.old` or `.<n>.old` before the next
  swap and at start-up. A locked earlier `.old` is parked under a unique
  name. `remove_stale` deletes leftovers at start-up unless an update holds
  the lock.
- Automatic checks run at most once per 24 h and never when
  `TIMBRE_NO_UPDATE_CHECK` is set or the user turned them off.

## Open items

- Windows: the staged file gets the access list inherited from its
  directory, so a custom DACL set on `timbre-desktop.exe` is not preserved
  across an update. Same open item as the server's release swap.

## Failures

- `update.url_refused`, `update.bad_response`, `update.bad_version`,
  `update.sums_invalid`, `update.hash_mismatch`, `update.archive_invalid`,
  `update.install_failed`, `update.managed_install`,
  `update.unsupported_platform`, `update.not_newer`.
- Log events: `update.checked`, `update.installed`, `update.stale_removed`.
