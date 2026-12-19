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
    CURRENT_VERSION, InstallKind, Platform, UpdateCache, Version, apply_update, bundled_notes_for,
    check_latest, env_disabled, extract_bullets, failures, is_newer, log_events, relaunch,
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
    instance_lock: Arc<Mutex<Option<std::fs::File>>>,
    logger: Arc<dyn Logger>,
}

impl DesktopUpdater {
    pub(crate) fn new(
        data_dir: &Path,
        logger: Arc<dyn Logger>,
        instance_lock: Arc<Mutex<Option<std::fs::File>>>,
    ) -> Self {
        let cache_path = data_dir.join("updates.json");
        let mut loaded = UpdateCache::load(&cache_path);
        // On a brand-new install with no previous cache, record the current
        // version as seen; on an upgrade from an older version, leave
        // `last_seen_version` as the older version so "What's New" opens once.
        if loaded.last_seen_version.is_none() && loaded.checked_at == 0 {
            loaded.last_seen_version = Some(CURRENT_VERSION.to_owned());
            let _ = loaded.save(&cache_path);
        }
        Self {
            cache: Mutex::new(loaded),
            cache_path,
            http: OnceLock::new(),
            exe: timbre_edge_update::running_exe().ok(),
            instance_lock,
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
        let release_notes = cache
            .release_notes
            .as_deref()
            .map(|md| extract_bullets(md, 5))
            .filter(|bullets| !bullets.is_empty())
            .or_else(|| {
                cache
                    .latest_version
                    .as_deref()
                    .map(|ver| bundled_notes_for(ver, 5))
            })
            .unwrap_or_default();
        let whats_new_notes = bundled_notes_for(CURRENT_VERSION, 6);
        let upgraded = match cache.last_seen_version.as_deref() {
            Some(prev) => is_newer(CURRENT_VERSION, prev),
            None => true,
        };
        let whats_new_version =
            (upgraded && !whats_new_notes.is_empty()).then(|| CURRENT_VERSION.to_owned());
        UpdateStatus {
            current: CURRENT_VERSION.to_owned(),
            latest: cache.latest_version.clone(),
            release_url: cache.release_url.clone(),
            release_notes,
            published_at: cache.published_at.clone(),
            dismissed_version: cache.dismissed_version.clone(),
            whats_new_version,
            whats_new_notes,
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
                let keep = (
                    cache.auto_check,
                    cache.dismissed_version.clone(),
                    cache.last_seen_version.clone(),
                );
                *cache = snapshot;
                (
                    cache.auto_check,
                    cache.dismissed_version,
                    cache.last_seen_version,
                ) = keep;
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
        // Release the advisory single-instance lock before spawning the new
        // binary so it never exits early with AlreadyRunning during handoff.
        if let Ok(mut guard) = self.instance_lock.lock() {
            let _ = guard.take();
        }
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

    fn dismiss_whats_new(&self, version: &str) -> UpdateStatus {
        self.updater
            .with_cache(|cache| cache.last_seen_version = Some(version.to_owned()));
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
