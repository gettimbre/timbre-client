//! Tier-1 OS credential vault (`OsKeychainStore`) and deterministic in-memory
//! vault (`MemoryCredentialStore`) implementing [`CredentialStore`].

use keyring::{Entry, Error as KeyringError};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use timbre_client_kernel::{
    ClientFailure, CredentialStore, FailureCode, Fallible, Level, LogEvent, LogValue, Logger,
    NoopLogger, RecoveryKind, Secret, ServerId,
};

/// Default OS keychain service namespace shared across Timbre Client profiles.
pub const SERVICE_NAME: &str = "timbre-client";

/// Failure codes owned by `timbre-edge-keychain`.
pub mod failures {
    use super::FailureCode;

    /// OS credential vault could not be initialized.
    pub const UNAVAILABLE: FailureCode = FailureCode::new("keychain.unavailable");
    /// Failed to persist a secret into the OS vault.
    pub const WRITE_FAILED: FailureCode = FailureCode::new("keychain.write_failed");
    /// Failed to read a secret from the OS vault.
    pub const READ_FAILED: FailureCode = FailureCode::new("keychain.read_failed");
    /// Failed to delete a secret from the OS vault.
    pub const DELETE_FAILED: FailureCode = FailureCode::new("keychain.delete_failed");
}

/// Structured log events emitted by `timbre-edge-keychain`.
pub mod log_events {
    use super::LogEvent;

    /// A server credential was written to the vault (value redacted).
    pub const CREDENTIAL_STORED: LogEvent = LogEvent::new("keychain.credential_stored");
    /// A server credential was removed from the vault.
    pub const CREDENTIAL_DELETED: LogEvent = LogEvent::new("keychain.credential_deleted");
}

/// Pure in-memory [`CredentialStore`] with zero OS side effects for headless tests and CI.
pub struct MemoryCredentialStore {
    entries: Mutex<BTreeMap<ServerId, Secret<String>>>,
    logger: Arc<dyn Logger>,
}

impl Default for MemoryCredentialStore {
    fn default() -> Self {
        Self::new(Arc::new(NoopLogger))
    }
}

impl fmt::Debug for MemoryCredentialStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len();
        f.debug_struct("MemoryCredentialStore")
            .field("stored_servers", &count)
            .finish_non_exhaustive()
    }
}

impl MemoryCredentialStore {
    /// Construct an empty in-memory credential store.
    pub fn new(logger: Arc<dyn Logger>) -> Self {
        Self {
            entries: Mutex::new(BTreeMap::new()),
            logger,
        }
    }
}

impl CredentialStore for MemoryCredentialStore {
    fn store(&self, server: &ServerId, secret: &Secret<String>) -> Fallible {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(server.clone(), secret.clone());
        if self
            .logger
            .enabled(Level::Info, log_events::CREDENTIAL_STORED)
        {
            self.logger.emit(
                Level::Info,
                log_events::CREDENTIAL_STORED,
                &[
                    ("server", server.as_str().log_value()),
                    ("secret", secret.log_value()),
                ],
            );
        }
        Ok(())
    }

    fn load(&self, server: &ServerId) -> Fallible<Option<Secret<String>>> {
        Ok(self
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(server)
            .cloned())
    }

    fn delete(&self, server: &ServerId) -> Fallible {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(server);
        if self
            .logger
            .enabled(Level::Info, log_events::CREDENTIAL_DELETED)
        {
            self.logger.emit(
                Level::Info,
                log_events::CREDENTIAL_DELETED,
                &[("server", server.as_str().log_value())],
            );
        }
        Ok(())
    }
}

/// Platform-native OS credential store (`Windows Credential Manager`, `macOS Keychain`,
/// `Linux Secret Service`).
pub struct OsKeychainStore {
    service: String,
    logger: Arc<dyn Logger>,
}

impl Default for OsKeychainStore {
    fn default() -> Self {
        Self::new(Arc::new(NoopLogger))
    }
}

impl fmt::Debug for OsKeychainStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OsKeychainStore")
            .field("service", &self.service)
            .finish_non_exhaustive()
    }
}

impl OsKeychainStore {
    /// Construct an OS keychain store scoped to [`SERVICE_NAME`].
    pub fn new(logger: Arc<dyn Logger>) -> Self {
        Self::with_service(SERVICE_NAME, logger)
    }

    /// Construct an OS keychain store scoped to a custom service name.
    pub fn with_service(service: impl Into<String>, logger: Arc<dyn Logger>) -> Self {
        Self {
            service: service.into(),
            logger,
        }
    }

    fn entry(&self, server: &ServerId) -> Fallible<Entry> {
        Entry::new(&self.service, server.as_str()).map_err(|err| {
            Box::new(
                ClientFailure::new(
                    failures::UNAVAILABLE,
                    RecoveryKind::Internal,
                    "OS credential store is unavailable.",
                )
                .with_detail(err.to_string()),
            )
        })
    }
}

impl CredentialStore for OsKeychainStore {
    fn store(&self, server: &ServerId, secret: &Secret<String>) -> Fallible {
        let entry = self.entry(server)?;
        entry.set_password(secret.expose()).map_err(|err| {
            Box::new(
                ClientFailure::new(
                    failures::WRITE_FAILED,
                    RecoveryKind::Internal,
                    "Failed to save credential to OS keychain.",
                )
                .with_detail(err.to_string()),
            )
        })?;
        if self
            .logger
            .enabled(Level::Info, log_events::CREDENTIAL_STORED)
        {
            self.logger.emit(
                Level::Info,
                log_events::CREDENTIAL_STORED,
                &[
                    ("server", server.as_str().log_value()),
                    ("secret", secret.log_value()),
                ],
            );
        }
        Ok(())
    }

    fn load(&self, server: &ServerId) -> Fallible<Option<Secret<String>>> {
        let entry = self.entry(server)?;
        match entry.get_password() {
            Ok(raw) => Ok(Some(Secret::new(raw))),
            Err(KeyringError::NoEntry) => Ok(None),
            Err(err) => Err(Box::new(
                ClientFailure::new(
                    failures::READ_FAILED,
                    RecoveryKind::Internal,
                    "Failed to read credential from OS keychain.",
                )
                .with_detail(err.to_string()),
            )),
        }
    }

    fn delete(&self, server: &ServerId) -> Fallible {
        let entry = self.entry(server)?;
        match entry.delete_credential() {
            Ok(()) | Err(KeyringError::NoEntry) => {
                if self
                    .logger
                    .enabled(Level::Info, log_events::CREDENTIAL_DELETED)
                {
                    self.logger.emit(
                        Level::Info,
                        log_events::CREDENTIAL_DELETED,
                        &[("server", server.as_str().log_value())],
                    );
                }
                Ok(())
            }
            Err(err) => Err(Box::new(
                ClientFailure::new(
                    failures::DELETE_FAILED,
                    RecoveryKind::Internal,
                    "Failed to delete credential from OS keychain.",
                )
                .with_detail(err.to_string()),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use timbre_client_kernel::Value;

    struct CaptureLogger {
        lines: Mutex<Vec<String>>,
    }

    impl Logger for CaptureLogger {
        fn enabled(&self, _level: Level, _event: LogEvent) -> bool {
            true
        }

        fn emit(&self, _level: Level, event: LogEvent, fields: &[(&'static str, Value<'_>)]) {
            let formatted = format!("{} {:?}", event.as_str(), fields);
            self.lines
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(formatted);
        }
    }

    #[test]
    fn memory_store_roundtrips_isolates_servers_and_never_logs_secrets() {
        let logger = Arc::new(CaptureLogger {
            lines: Mutex::new(Vec::new()),
        });
        let store = MemoryCredentialStore::new(Arc::clone(&logger) as Arc<dyn Logger>);
        let srv_a = ServerId::new("home-srv").unwrap();
        let srv_b = ServerId::new("work-srv").unwrap();
        let token = Secret::new("tbk_super_secret_token_999".to_owned());

        assert!(store.load(&srv_a).unwrap().is_none());
        store.store(&srv_a, &token).unwrap();
        assert_eq!(
            store.load(&srv_a).unwrap().map(|s| s.expose().to_owned()),
            Some("tbk_super_secret_token_999".to_owned())
        );
        assert!(store.load(&srv_b).unwrap().is_none());

        let dbg = format!("{store:?}");
        assert!(!dbg.contains("tbk_super_secret_token_999"));
        let events = logger.lines.lock().unwrap().join("\n");
        assert!(events.contains("keychain.credential_stored"));
        assert!(events.contains("Redacted"));
        assert!(!events.contains("tbk_super_secret_token_999"));

        store.delete(&srv_a).unwrap();
        assert!(store.load(&srv_a).unwrap().is_none());
        // Deleting an absent credential is idempotent.
        store.delete(&srv_a).unwrap();
    }
}
