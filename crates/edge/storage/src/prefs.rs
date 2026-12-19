//! Atomic JSON persistence for saved server profiles and desktop UI preferences.

use crate::events::{corrupt_err, io_err};
use crate::offline::TempFileGuard;
use crate::store::SqliteStorage;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use timbre_client_kernel::{AuthMode, Fallible, ReplayGainMode, ThemeMode};

static PREFS_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Persisted server profile entry (never stores secrets; credentials live in OS keychain).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedServerRecord {
    /// Filesystem-safe profile id (`^[a-z0-9_-]{1,64}$`).
    pub server_id: String,
    /// Human-readable server label.
    pub name: String,
    /// Server base URL (`https://...` or `http://...`).
    pub base_url: String,
    /// Wire auth mode string (`"api_key"`, `"bearer"`, `"forwarded"`).
    pub auth_mode: String,
    /// Authenticated username reported by `/api/v1/auth/me`.
    pub username: Option<String>,
}

impl SavedServerRecord {
    /// Convert wire auth mode label into [`AuthMode`].
    pub fn parsed_auth_mode(&self) -> AuthMode {
        match self.auth_mode.as_str() {
            "bearer" => AuthMode::Bearer,
            "forwarded" => AuthMode::Forwarded,
            _ => AuthMode::ApiKey,
        }
    }

    /// Encode [`AuthMode`] into a stable JSON string.
    pub const fn auth_mode_str(mode: AuthMode) -> &'static str {
        match mode {
            AuthMode::ApiKey => "api_key",
            AuthMode::Bearer => "bearer",
            AuthMode::Forwarded => "forwarded",
        }
    }
}

/// Persisted desktop client preferences and playback session snapshot.
#[expect(
    clippy::struct_excessive_bools,
    reason = "persisted client preferences JSON schema holds independent boolean toggles"
)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientPrefsRecord {
    /// Known saved servers.
    pub servers: Vec<SavedServerRecord>,
    /// Last active server id.
    pub last_server_id: Option<String>,
    /// Visual theme (`"mono"`, `"song"`, `"light"`).
    pub theme: String,
    /// Linear UI volume in `0.0..=1.0`.
    pub volume: f32,
    /// Preferred audio output device id (`None` = OS default).
    pub output_device_id: Option<String>,
    /// ReplayGain mode (`"off"`, `"track"`, `"album"`).
    pub replay_gain_mode: String,
    /// Whether the left sidebar is visible.
    pub sidebar_open: bool,
    /// Whether the right Queue/Lyrics drawer is visible.
    pub right_drawer_open: bool,
    /// Active right drawer tab (`"queue"` or `"lyrics"`).
    pub right_tab: String,
    /// Persisted queue track ids.
    pub queue: Vec<String>,
    /// Persisted active queue index.
    pub current_index: Option<usize>,
    /// Persisted playback position in milliseconds.
    pub position_ms: u64,
    /// Persisted shuffle state.
    pub shuffle: bool,
    /// `queue` indices in their unshuffled order; empty when not shuffled.
    pub queue_original_order: Vec<usize>,
    /// Persisted repeat mode (`"off"`, `"all"`, `"one"`).
    pub repeat: String,
    /// Suppress optional UI motion when enabled.
    pub reduce_motion: bool,
    /// Synced lyrics animation preset (`"wave"`, `"gentle"`, `"minimal"`).
    pub lyrics_motion: String,
    /// Automatically queue similar tracks when the queue runs low.
    pub autoplay_enabled: bool,
    /// Interface scale in percent.
    pub ui_scale_percent: u16,
    /// Consent to automatic problem reports; absent until the user answered.
    pub auto_report: Option<bool>,
}

impl Default for ClientPrefsRecord {
    fn default() -> Self {
        Self {
            servers: Vec::new(),
            last_server_id: None,
            theme: ThemeMode::Mono.as_str().to_owned(),
            volume: 0.85,
            output_device_id: None,
            replay_gain_mode: ReplayGainMode::Track.as_str().to_owned(),
            sidebar_open: true,
            right_drawer_open: false,
            right_tab: "queue".to_owned(),
            queue: Vec::new(),
            current_index: None,
            position_ms: 0,
            shuffle: false,
            queue_original_order: Vec::new(),
            repeat: "off".to_owned(),
            reduce_motion: false,
            lyrics_motion: "wave".to_owned(),
            autoplay_enabled: true,
            ui_scale_percent: 100,
            auto_report: None,
        }
    }
}

impl SqliteStorage {
    /// Load persisted global client preferences from `<root>/client_prefs.json`.
    ///
    /// Returns [`ClientPrefsRecord::default`] when no file exists yet.
    ///
    /// # Errors
    /// Returns an I/O or JSON decoding failure when an existing file cannot be read.
    pub fn load_client_prefs(&self) -> Fallible<ClientPrefsRecord> {
        let path = self.root.join("client_prefs.json");
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|err| {
                // Quarantine corrupt prefs under a unique timestamped filename so
                // repeated failures never clobber the previous backup.
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
                let seq = PREFS_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
                let backup = self
                    .root
                    .join(format!("client_prefs.json.corrupt-{stamp}-{seq}"));
                let _ = std::fs::rename(&path, &backup);
                corrupt_err(format!("decoding client_prefs.json: {err}"))
            }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Ok(ClientPrefsRecord::default())
            }
            Err(err) => Err(io_err("reading client_prefs.json", &err)),
        }
    }

    /// Atomically persist global client preferences into `<root>/client_prefs.json`.
    ///
    /// # Errors
    /// Returns an I/O or serialization failure if writing fails.
    pub fn save_client_prefs(&self, prefs: &ClientPrefsRecord) -> Fallible {
        let encoded = serde_json::to_vec_pretty(prefs)
            .map_err(|err| corrupt_err(format!("encoding client_prefs.json: {err}")))?;
        let final_path = self.root.join("client_prefs.json");
        let seq = PREFS_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_path = self
            .root
            .join(format!("client_prefs.{}.{seq}.tmp", std::process::id()));
        let mut guard = TempFileGuard::new(tmp_path.clone());
        let mut file = std::fs::File::create(&tmp_path)
            .map_err(|err| io_err("creating client_prefs temp file", &err))?;
        file.write_all(&encoded)
            .map_err(|err| io_err("writing client_prefs temp file", &err))?;
        file.sync_data()
            .map_err(|err| io_err("syncing client_prefs temp file", &err))?;
        drop(file);
        std::fs::rename(&tmp_path, &final_path)
            .map_err(|err| io_err("renaming client_prefs.json", &err))?;
        guard.disarm();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::SqliteStorage;
    use std::sync::Arc;
    use timbre_client_kernel::NoopLogger;

    #[test]
    fn corrupt_client_prefs_is_backed_up_before_error() {
        let dir = std::env::temp_dir().join(format!("timbre_prefs_corrupt_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let storage = SqliteStorage::new(&dir, Arc::new(NoopLogger)).expect("storage");
        std::fs::write(dir.join("client_prefs.json"), b"{not-json").expect("write");
        assert!(storage.load_client_prefs().is_err());
        assert!(!dir.join("client_prefs.json").exists());
        let backups: Vec<_> = std::fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("client_prefs.json.corrupt-")
            })
            .collect();
        assert_eq!(backups.len(), 1);
        let backup = std::fs::read_to_string(backups[0].path()).expect("bak");
        assert_eq!(backup, "{not-json");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
