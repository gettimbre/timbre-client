//! Desktop binary composition root for Timbre.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod account_epochs;
mod coalescing;
mod crash;
mod events;
mod host;
mod host_browse;
mod host_connect;
mod host_diagnostics;
mod host_local;
mod host_mpris;
mod host_offline;
mod host_outbox;
mod host_output;
mod host_providers;
mod host_seek;
mod host_stream;
mod host_stream_remote;
mod host_trait;
mod host_updates;
mod host_writers;
mod instance_lock;
mod logger;
mod playback_gate;
mod prefs;
mod provider_sync;
mod provider_sync_flight;
mod provider_sync_pass;
mod range_source;
mod stream_fault;

use host::DesktopHost;
use logger::{DesktopLogger, LogContext};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use timbre_client_kernel::{Level, LogValue, Logger};
use timbre_ui_gpui::host::AppHost;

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

/// A previous self-update left the replaced binary as `<exe>.old`; it is
/// unlocked once that process has exited.
fn remove_stale_executables(logger: &dyn Logger) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let removed = timbre_edge_update::remove_stale(&exe);
    if removed > 0 {
        logger.emit(
            Level::Info,
            timbre_edge_update::log_events::STALE_REMOVED,
            &[("files", removed.log_value())],
        );
    }
}

fn main() -> ExitCode {
    #[cfg(feature = "spike")]
    if std::env::var_os("TIMBRE_SPIKE").is_some() {
        timbre_ui_gpui::run_spike();
        return ExitCode::SUCCESS;
    }

    let data_dir = default_data_dir();
    let _instance_lock = match instance_lock::acquire(&data_dir) {
        instance_lock::InstanceLock::Acquired(file) => Some(file),
        instance_lock::InstanceLock::AlreadyRunning => return ExitCode::SUCCESS,
        instance_lock::InstanceLock::Failed(err) => {
            let _ = std::io::Write::write_all(
                &mut std::io::stderr(),
                format!("timbre: warning: instance lock failed (continuing): {err}\n").as_bytes(),
            );
            None
        }
    };
    let context = Arc::new(LogContext::new(&data_dir));
    let desktop_logger = Arc::new(DesktopLogger::new(Arc::clone(&context)));
    let logger: Arc<dyn Logger> = Arc::clone(&desktop_logger) as Arc<dyn Logger>;
    crash::install_panic_hook(
        Arc::clone(&context),
        host_diagnostics::crash_dir(&data_dir),
        Arc::clone(&logger),
    );
    let _ = std::thread::Builder::new()
        .name("timbre-os-version".to_owned())
        .spawn(crash::detect_os);
    remove_stale_executables(logger.as_ref());
    match DesktopHost::new(&data_dir, context, Arc::clone(&logger)) {
        Ok(desktop_host) => {
            let desktop_host = Arc::new(desktop_host);
            let app_host: Arc<dyn AppHost> = Arc::clone(&desktop_host) as Arc<dyn AppHost>;
            timbre_ui_gpui::run_app(app_host);
            desktop_host.shutdown();
        }
        Err(err) => {
            logger.emit(
                Level::Error,
                events::log_events::HOST_START_FAILED,
                &[
                    ("code", err.code.as_str().log_value()),
                    ("message", err.public_message.as_str().log_value()),
                ],
            );
        }
    }
    desktop_logger.flush();
    ExitCode::SUCCESS
}
