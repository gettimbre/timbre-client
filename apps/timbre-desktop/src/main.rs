//! Desktop binary composition root for Timbre.

mod coalescing;
mod events;
mod host;
mod host_browse;
mod host_connect;
mod host_offline;
mod host_outbox;
mod host_seek;
mod host_stream;
mod host_trait;
mod playback_gate;
mod prefs;
mod range_source;

use events::DesktopLogger;
use host::DesktopHost;
use std::path::PathBuf;
use std::sync::Arc;
use timbre_client_kernel::{Level, LogValue, Logger};

fn default_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("Timbre");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Timbre");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join("timbre");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("timbre");
    }
    std::env::temp_dir().join("timbre-client")
}

fn main() {
    #[cfg(feature = "spike")]
    if std::env::var_os("TIMBRE_SPIKE").is_some() {
        timbre_ui_gpui::run_spike();
        return;
    }

    let logger: Arc<dyn Logger> = Arc::new(DesktopLogger);
    let data_dir = default_data_dir();
    match DesktopHost::new(&data_dir, Arc::clone(&logger)) {
        Ok(desktop_host) => {
            timbre_ui_gpui::run_app(Arc::new(desktop_host));
        }
        Err(err) => {
            logger.emit(
                Level::Error,
                events::log_events::HOST_STARTED,
                &[
                    ("code", err.code.as_str().log_value()),
                    ("message", err.public_message.as_str().log_value()),
                ],
            );
        }
    }
}
