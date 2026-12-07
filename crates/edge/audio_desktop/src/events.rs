//! Typed failure codes and structured log events owned by `audio_desktop`.

use timbre_client_kernel::{
    ClientFailure, FailureCode, Level, LogEvent, Logger, RecoveryKind, Value,
};

/// Failure codes owned by `timbre-edge-audio-desktop`.
pub mod failures {
    use super::{ClientFailure, FailureCode, RecoveryKind};

    /// No audio output device is available on the system.
    pub const NO_OUTPUT_DEVICE: FailureCode = FailureCode::new("audio_desktop.no_output_device");
    /// Enumerating host output devices failed.
    pub const ENUMERATE_FAILED: FailureCode = FailureCode::new("audio_desktop.enumerate_failed");
    /// Selected output device exposes no supported `f32`, `i16`, or `u16` stream format.
    pub const UNSUPPORTED_FORMAT: FailureCode =
        FailureCode::new("audio_desktop.unsupported_format");
    /// Constructing the `cpal` output stream failed.
    pub const STREAM_BUILD_FAILED: FailureCode =
        FailureCode::new("audio_desktop.stream_build_failed");
    /// Starting playback on the `cpal` output stream failed.
    pub const STREAM_PLAY_FAILED: FailureCode =
        FailureCode::new("audio_desktop.stream_play_failed");
    /// Dedicated desktop audio control thread is shut down.
    pub const DRIVER_CLOSED: FailureCode = FailureCode::new("audio_desktop.driver_closed");

    pub(crate) fn no_output_device(detail: impl Into<String>) -> Box<ClientFailure> {
        Box::new(
            ClientFailure::new(
                NO_OUTPUT_DEVICE,
                RecoveryKind::Internal,
                "No audio output device is available.",
            )
            .with_detail(detail),
        )
    }

    pub(crate) fn enumerate_failed(detail: impl Into<String>) -> Box<ClientFailure> {
        Box::new(
            ClientFailure::new(
                ENUMERATE_FAILED,
                RecoveryKind::Internal,
                "Could not list system audio output devices.",
            )
            .with_detail(detail),
        )
    }

    pub(crate) fn unsupported_format(detail: impl Into<String>) -> Box<ClientFailure> {
        Box::new(
            ClientFailure::new(
                UNSUPPORTED_FORMAT,
                RecoveryKind::Internal,
                "Selected audio device does not support a compatible sample format.",
            )
            .with_detail(detail),
        )
    }

    pub(crate) fn stream_build_failed(detail: impl Into<String>) -> Box<ClientFailure> {
        Box::new(
            ClientFailure::new(
                STREAM_BUILD_FAILED,
                RecoveryKind::Internal,
                "Could not open the selected audio output stream.",
            )
            .with_detail(detail),
        )
    }

    pub(crate) fn stream_play_failed(detail: impl Into<String>) -> Box<ClientFailure> {
        Box::new(
            ClientFailure::new(
                STREAM_PLAY_FAILED,
                RecoveryKind::Internal,
                "Could not start audio output playback.",
            )
            .with_detail(detail),
        )
    }

    pub(crate) fn driver_closed() -> Box<ClientFailure> {
        Box::new(ClientFailure::new(
            DRIVER_CLOSED,
            RecoveryKind::Internal,
            "Desktop audio output driver is not running.",
        ))
    }
}

/// Structured log events owned by `timbre-edge-audio-desktop`.
pub mod log_events {
    use super::LogEvent;

    /// Dedicated desktop audio control thread started.
    pub const DRIVER_STARTED: LogEvent = LogEvent::new("audio_desktop.driver_started");
    /// Dedicated desktop audio control thread stopped.
    pub const DRIVER_STOPPED: LogEvent = LogEvent::new("audio_desktop.driver_stopped");
    /// Output stream opened on a desktop audio device.
    pub const DEVICE_OPENED: LogEvent = LogEvent::new("audio_desktop.device_opened");
    /// Preferred audio device was unavailable on startup; fell back to OS default.
    pub const DEVICE_FALLBACK: LogEvent = LogEvent::new("audio_desktop.device_fallback");
    /// Output stream switched cleanly to a new desktop audio device.
    pub const DEVICE_SWITCHED: LogEvent = LogEvent::new("audio_desktop.device_switched");
    /// Active output device disconnected or invalidated; auto-pause notified.
    pub const DEVICE_DISCONNECTED: LogEvent = LogEvent::new("audio_desktop.device_disconnected");
    /// Non-fatal stream callback warning reported by `cpal`.
    pub const STREAM_WARNING: LogEvent = LogEvent::new("audio_desktop.stream_warning");
    /// Reclaiming the audio sink from a closing stream timed out; receiver kept for retry.
    pub const SINK_RECLAIM_TIMEOUT: LogEvent = LogEvent::new("audio_desktop.sink_reclaim_timeout");
}

pub(crate) fn emit(
    logger: &dyn Logger,
    level: Level,
    event: LogEvent,
    fields: &[(&'static str, Value<'_>)],
) {
    if logger.enabled(level, event) {
        logger.emit(level, event, fields);
    }
}
