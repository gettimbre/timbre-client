# timbre-edge-keychain

## Purpose

Tier-1 implementation of `timbre_client_kernel::CredentialStore` backed by
platform-native OS credential vaults (`OsKeychainStore` using Windows
Credential Manager, macOS Keychain Services, and Linux Secret Service via
`keyring`) plus a deterministic in-memory `MemoryCredentialStore` for headless
tests and CI.

## Dependencies

- `timbre-client-kernel`
- External crate listed in `deps.allow`: `keyring`.

## Invariants

- Credentials are scoped under service name `"timbre-client"` keyed by
  `server.as_str()`.
- Secrets pass strictly through `Secret<String>` and are never written to logs,
  `Debug` output, or error messages.
- Missing entries return `Ok(None)` on `load` and `Ok(())` on idempotent
  `delete`.
- Every `FailureCode` and `LogEvent` constant carries the `keychain.` prefix.

## Failures

- `keychain.unavailable`: OS credential vault could not be opened.
- `keychain.write_failed`: OS vault refused to store a credential.
- `keychain.read_failed`: OS vault returned an error other than `NoEntry` when reading.
- `keychain.delete_failed`: OS vault failed to remove an existing credential.
