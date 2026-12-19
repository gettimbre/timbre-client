//! On-disk state of the update check: last answer, its `ETag`, the
//! dismissed version, and the auto-check switch. Written atomically.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::Path;

/// Seconds between automatic checks.
pub const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
/// Environment switch that turns automatic checks off.
pub const NO_UPDATE_CHECK_ENV: &str = "TIMBRE_NO_UPDATE_CHECK";
const MAX_CACHE_BYTES: u64 = 32 * 1024;

const fn default_true() -> bool {
    true
}

/// Persisted update-check state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCache {
    /// Whether the client checks by itself.
    #[serde(default = "default_true")]
    pub auto_check: bool,
    /// Unix seconds of the last successful check, `0` for never.
    #[serde(default)]
    pub checked_at: u64,
    /// `ETag` of the last `200` API answer.
    #[serde(default)]
    pub etag: Option<String>,
    /// Latest published version seen.
    #[serde(default)]
    pub latest_version: Option<String>,
    /// Release page of `latest_version`.
    #[serde(default)]
    pub release_url: Option<String>,
    /// Truncated markdown release notes from the latest release.
    #[serde(default)]
    pub release_notes: Option<String>,
    /// RFC 3339 publish timestamp of `latest_version`.
    #[serde(default)]
    pub published_at: Option<String>,
    /// Version the user hid the banner for.
    #[serde(default)]
    pub dismissed_version: Option<String>,
    /// Last version whose "What's New" notes the user has already seen.
    #[serde(default)]
    pub last_seen_version: Option<String>,
}

impl Default for UpdateCache {
    fn default() -> Self {
        Self {
            auto_check: true,
            checked_at: 0,
            etag: None,
            latest_version: None,
            release_url: None,
            release_notes: None,
            published_at: None,
            dismissed_version: None,
            last_seen_version: None,
        }
    }
}

impl UpdateCache {
    /// Read `path`; a missing, oversized, or corrupt file yields defaults.
    pub fn load(path: &Path) -> Self {
        let Ok(meta) = fs::metadata(path) else {
            return Self::default();
        };
        if meta.len() > MAX_CACHE_BYTES {
            return Self::default();
        }
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Write through a sibling temp file and rename over `path`.
    ///
    /// # Errors
    /// Returns the I/O error of the write or rename.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        fs::rename(&tmp, path)
    }

    /// `true` when an automatic check should run at `now` (Unix seconds).
    /// A clock that moved backwards counts as due.
    pub fn auto_check_due(&self, now: u64, env_disabled: bool) -> bool {
        if env_disabled || !self.auto_check {
            return false;
        }
        self.checked_at == 0
            || now < self.checked_at
            || now - self.checked_at >= CHECK_INTERVAL_SECS
    }
}

/// `true` when `TIMBRE_NO_UPDATE_CHECK` is set to anything but empty, `0`, or `false`.
pub fn env_disabled() -> bool {
    env_value_disables(std::env::var(NO_UPDATE_CHECK_ENV).ok().as_deref())
}

fn env_value_disables(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        let v = v.trim();
        !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false")
    })
}

#[cfg(test)]
mod tests {
    use super::{CHECK_INTERVAL_SECS, UpdateCache, env_value_disables};

    #[test]
    fn checks_at_most_once_per_interval_and_honours_opt_outs() {
        let mut cache = UpdateCache::default();
        assert!(cache.auto_check_due(1_000, false));
        cache.checked_at = 1_000;
        assert!(!cache.auto_check_due(1_000 + CHECK_INTERVAL_SECS - 1, false));
        assert!(cache.auto_check_due(1_000 + CHECK_INTERVAL_SECS, false));
        assert!(cache.auto_check_due(10, false));
        assert!(!cache.auto_check_due(1_000 + CHECK_INTERVAL_SECS, true));
        cache.auto_check = false;
        assert!(!cache.auto_check_due(1_000 + CHECK_INTERVAL_SECS, false));
    }

    #[test]
    fn env_switch_reads_like_a_flag() {
        assert!(env_value_disables(Some("1")));
        assert!(env_value_disables(Some("yes")));
        assert!(!env_value_disables(Some("0")));
        assert!(!env_value_disables(Some("false")));
        assert!(!env_value_disables(Some("")));
        assert!(!env_value_disables(None));
    }

    #[test]
    fn round_trips_atomically_and_survives_garbage() {
        let dir = std::env::temp_dir().join(format!("timbre-update-cache-{}", std::process::id()));
        let path = dir.join("updates.json");
        let cache = UpdateCache {
            checked_at: 42,
            etag: Some("W/\"abc\"".to_owned()),
            latest_version: Some("0.1.4".to_owned()),
            dismissed_version: Some("0.1.4".to_owned()),
            ..UpdateCache::default()
        };
        cache.save(&path).unwrap();
        assert_eq!(UpdateCache::load(&path), cache);
        assert!(!dir.join("updates.json.tmp").exists());
        std::fs::write(&path, b"{not json").unwrap();
        assert_eq!(UpdateCache::load(&path), UpdateCache::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
