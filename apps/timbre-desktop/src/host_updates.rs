//! Desktop self-update: `updates.json` cache next to the other client data,
//! a dedicated HTTPS client without LAN TOFU pins, and the admin server
//! status from `GET /api/v1/updates`.

use crate::host::DesktopHost;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use timbre_client_kernel::{Fallible, Level, LogValue, Logger, ServerUpdateStatus};
use timbre_edge_http::{HttpClient, HttpClientConfig, TlsProfile};
use timbre_edge_update::{
    CURRENT_VERSION, InstallKind, Platform, UpdateCache, Version, apply_update, check_latest,
    env_disabled, failures, log_events, relaunch,
};
use timbre_ui_gpui::host::{UpdateHost, UpdateStatus};

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub(crate) struct DesktopUpdater {
    cache_path: PathBuf,
    cache: Mutex<UpdateCache>,
    http: OnceLock<Arc<HttpClient>>,
    exe: Option<PathBuf>,
    logger: Arc<dyn Logger>,
}

impl DesktopUpdater {
    pub(crate) fn new(data_dir: &Path, logger: Arc<dyn Logger>) -> Self {
        let cache_path = data_dir.join("updates.json");
        Self {
            cache: Mutex::new(UpdateCache::load(&cache_path)),
            cache_path,
            http: OnceLock::new(),
            exe: timbre_edge_update::running_exe().ok(),
            logger,
        }
    }

    pub(crate) fn http(&self) -> Fallible<Arc<HttpClient>> {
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

    fn with_cache<T>(&self, edit: impl FnOnce(&mut UpdateCache) -> T) -> T {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let out = edit(&mut cache);
        let _ = cache.save(&self.cache_path);
        out
    }

    fn install_kind(&self) -> InstallKind {
        self.exe
            .as_deref()
            .map_or(InstallKind::Standalone, InstallKind::detect)
    }

    fn status(&self) -> UpdateStatus {
        let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let kind = self.install_kind();
        UpdateStatus {
            current: CURRENT_VERSION.to_owned(),
            latest: cache.latest_version.clone(),
            dismissed_version: cache.dismissed_version.clone(),
            auto_check: cache.auto_check,
            env_disabled: env_disabled(),
            command: kind.command().map(str::to_owned),
            manager: kind.is_managed().then(|| kind.label().to_owned()),
            hint: kind.hint().map(str::to_owned),
            platform_supported: Platform::current().is_some() && self.exe.is_some(),
            checked_at: cache.checked_at,
        }
    }

    fn check(&self) -> Fallible<UpdateStatus> {
        let http = self.http()?;
        let mut snapshot = self
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let result = check_latest(http.as_ref(), &mut snapshot, now_secs());
        if let Ok(latest) = &result {
            self.with_cache(|cache| {
                let keep = (cache.auto_check, cache.dismissed_version.clone());
                *cache = snapshot;
                (cache.auto_check, cache.dismissed_version) = keep;
            });
            self.logger.emit(
                Level::Info,
                log_events::CHECKED,
                &[
                    ("latest", latest.version.to_string().as_str().log_value()),
                    (
                        "source",
                        format!("{:?}", latest.source).as_str().log_value(),
                    ),
                ],
            );
        }
        result.map(|_| self.status())
    }

    fn install(&self) -> Fallible {
        let latest = self
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .latest_version
            .clone()
            .unwrap_or_default();
        let latest = Version::parse(&latest)?;
        let current = Version::parse(CURRENT_VERSION)?;
        let (Some(platform), Some(exe)) = (Platform::current(), self.exe.as_deref()) else {
            return Err(Box::new(timbre_client_kernel::ClientFailure::new(
                failures::UNSUPPORTED_PLATFORM,
                timbre_client_kernel::RecoveryKind::Internal,
                "No prebuilt update exists for this platform.",
            )));
        };
        apply_update(self.http()?.as_ref(), &latest, &current, &platform, exe)?;
        self.logger.emit(
            Level::Info,
            log_events::INSTALLED,
            &[("version", latest.to_string().as_str().log_value())],
        );
        relaunch(exe)
    }
}

impl UpdateHost for DesktopHost {
    fn update_status(&self) -> UpdateStatus {
        self.updater.status()
    }

    fn auto_check_due(&self) -> bool {
        self.updater
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .auto_check_due(now_secs(), env_disabled())
    }

    fn check_for_update(&self) -> Fallible<UpdateStatus> {
        self.updater.check()
    }

    fn set_update_auto_check(&self, enabled: bool) -> UpdateStatus {
        self.updater.with_cache(|cache| cache.auto_check = enabled);
        self.updater.status()
    }

    fn dismiss_update(&self, version: &str) -> UpdateStatus {
        self.updater
            .with_cache(|cache| cache.dismissed_version = Some(version.to_owned()));
        self.updater.status()
    }

    fn install_update_and_relaunch(&self) -> Fallible {
        self.updater.install()
    }

    fn server_update_status(&self) -> Fallible<Option<ServerUpdateStatus>> {
        match self.active_backend()? {
            (_, Some(backend)) => backend.server_updates(),
            (_, None) => Ok(None),
        }
    }
}
