//! Managed local `timbre` sidecar server lifecycle for standalone desktop mode.

#![warn(missing_docs)]

mod acquire;
mod config;
mod events;
mod process;
mod sidecar_log;

pub use acquire::{PLUGINS_DIR_ENV, SERVER_BIN_ENV};
pub use config::{
    LOCAL_DEVICE_LABEL, LOCAL_SERVER_ID, LOCAL_SERVER_NAME, LOCAL_USER, PluginEntry,
    discover_plugins, parse_device_key_stdout, parse_first_device_id, parse_listening_url,
    plugin_id_from_file_name, render_toml, toml_string,
};
pub use events::{failures, log_events};

use acquire::{ensure_plugins_dir, resolve_or_download_server};
use config::{ensure_private_dir, write_atomic};
use process::{RunningSidecar, provision_local_key, spawn_sidecar};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use timbre_client_kernel::{
    ClientFailure, Fallible, Level, LogValue, Logger, RecoveryKind, Secret,
};
use timbre_edge_http::{HttpClient, HttpClientConfig, TlsProfile};

/// Running sidecar endpoint and API key returned by [`LocalServerManager::ensure_running`].
pub struct LocalServerSession {
    /// Loopback HTTP base URL (e.g. `http://127.0.0.1:41234`).
    pub base_url: String,
    /// API key valid for authenticating against the local sidecar.
    pub api_key: Secret<String>,
    /// `true` when this call just provisioned or rotated the API key.
    pub freshly_issued: bool,
}

/// Owns the isolated `<data_dir>/local-server/` directory and at most one
/// running `timbre serve --exit-on-stdin-eof` child process.
pub struct LocalServerManager {
    root: PathBuf,
    log_path: PathBuf,
    logger: Arc<dyn Logger>,
    http: OnceLock<Arc<HttpClient>>,
    running: Mutex<Option<RunningSidecar>>,
}

impl Drop for LocalServerManager {
    fn drop(&mut self) {
        self.stop();
    }
}

impl LocalServerManager {
    /// Create a manager scoped strictly to `root` (typically `<data_dir>/local-server`),
    /// writing the redacted output of the sidecar to `log_path`.
    pub fn new(root: PathBuf, log_path: PathBuf, logger: Arc<dyn Logger>) -> Self {
        Self {
            root,
            log_path,
            logger,
            http: OnceLock::new(),
            running: Mutex::new(None),
        }
    }

    /// Return the isolated workspace directory managed by this instance.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Ensure the local sidecar is installed, configured, bootstrapped, and
    /// listening on `127.0.0.1:<ephemeral-port>`.
    ///
    /// # Errors
    /// Returns a classified `local_server.*` or `update.*` failure if the server
    /// cannot be acquired, configured, bootstrapped, or started.
    pub fn ensure_running(
        &self,
        existing_key: Option<Secret<String>>,
    ) -> Fallible<LocalServerSession> {
        let mut guard = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(sidecar) = guard.as_mut() {
            if sidecar.is_alive() {
                let (api_key, freshly_issued) = match existing_key {
                    Some(key) => (key, false),
                    None => (
                        provision_local_key(
                            &sidecar.binary,
                            &sidecar.config_path,
                            self.logger.as_ref(),
                        )?,
                        true,
                    ),
                };
                return Ok(LocalServerSession {
                    base_url: sidecar.base_url.clone(),
                    api_key,
                    freshly_issued,
                });
            }
            if let Some(dead) = guard.take() {
                dead.shutdown();
            }
        }

        ensure_private_dir(&self.root)?;
        let data_dir = self.root.join("data");
        ensure_private_dir(&data_dir)?;

        let http = self.http()?;
        let binary = resolve_or_download_server(&self.root, http.as_ref(), self.logger.as_ref())?;
        let plugins_dir = ensure_plugins_dir(&self.root, http.as_ref(), self.logger.as_ref());
        let plugins = discover_plugins(&plugins_dir)?;
        let config_path = self.root.join("timbre.toml");
        let rendered = render_toml(&data_dir, &plugins);
        write_atomic(&config_path, rendered.as_bytes(), false).map_err(|err| {
            Box::new(
                ClientFailure::new(
                    failures::CONFIG_FAILED,
                    RecoveryKind::Internal,
                    "Could not write the local Timbre server configuration.",
                )
                .with_detail(err.detail.unwrap_or(err.public_message)),
            )
        })?;

        let db_exists = data_dir.join("timbre.db").is_file();
        let (api_key, freshly_issued) = match (db_exists, existing_key) {
            (true, Some(key)) => (key, false),
            _ => (
                provision_local_key(&binary, &config_path, self.logger.as_ref())?,
                true,
            ),
        };

        let sidecar = spawn_sidecar(&binary, &config_path, &self.log_path)?;
        let base_url = sidecar.base_url.clone();
        *guard = Some(sidecar);
        self.logger.emit(
            Level::Info,
            log_events::STARTED,
            &[
                ("url", base_url.as_str().log_value()),
                (
                    "plugins",
                    u64::try_from(plugins.len()).unwrap_or(u64::MAX).log_value(),
                ),
            ],
        );
        Ok(LocalServerSession {
            base_url,
            api_key,
            freshly_issued,
        })
    }

    /// Issue or rotate a local desktop device key when a saved keychain entry
    /// is stale or missing.
    ///
    /// # Errors
    /// Returns `local_server.bootstrap_failed` if the CLI key rotation fails.
    pub fn reissue_credential(&self) -> Fallible<Secret<String>> {
        let guard = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        let (binary, config_path) = if let Some(sidecar) = guard.as_ref() {
            (sidecar.binary.clone(), sidecar.config_path.clone())
        } else {
            let http = self.http()?;
            let bin = resolve_or_download_server(&self.root, http.as_ref(), self.logger.as_ref())?;
            (bin, self.root.join("timbre.toml"))
        };
        drop(guard);
        provision_local_key(&binary, &config_path, self.logger.as_ref())
    }

    /// Gracefully stop the managed sidecar if running.
    pub fn stop(&self) {
        let sidecar = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(sidecar) = sidecar {
            let url = sidecar.base_url.clone();
            sidecar.shutdown();
            self.logger.emit(
                Level::Info,
                log_events::STOPPED,
                &[("url", url.as_str().log_value())],
            );
        }
    }

    fn http(&self) -> Fallible<Arc<HttpClient>> {
        if let Some(client) = self.http.get() {
            return Ok(Arc::clone(client));
        }
        let client = Arc::new(HttpClient::new(HttpClientConfig {
            logger: Arc::clone(&self.logger),
            tls_profile: TlsProfile::PublicWeb,
            ..HttpClientConfig::default()
        })?);
        Ok(Arc::clone(self.http.get_or_init(|| client)))
    }
}
