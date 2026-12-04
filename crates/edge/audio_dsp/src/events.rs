//! Typed failure codes and structured log events owned by `audio_dsp`.

use timbre_client_kernel::{
    ClientFailure, FailureCode, Level, LogEvent, Logger, RecoveryKind, Value,
};

/// Failure codes owned by `timbre-edge-audio-dsp`.
pub mod failures {
    use super::{ClientFailure, FailureCode, RecoveryKind};

    /// Audio container or codec packet could not be decoded.
    pub const DECODE_FAILED: FailureCode = FailureCode::new("audio_dsp.decode_failed");
    /// Container, codec, channel layout, or sample rate is unsupported.
    pub const UNSUPPORTED_FORMAT: FailureCode = FailureCode::new("audio_dsp.unsupported_format");
    /// Seeking within the active audio source failed or is unsupported.
    pub const SEEK_FAILED: FailureCode = FailureCode::new("audio_dsp.seek_failed");
    /// Reading or seeking the underlying audio source failed.
    pub const SOURCE_IO: FailureCode = FailureCode::new("audio_dsp.source_io");
    /// Blocked audio source read was interrupted by a generation bump.
    pub const SOURCE_ABORTED: FailureCode = FailureCode::new("audio_dsp.source_aborted");
    /// Sample-rate converter initialization or processing failed.
    pub const RESAMPLE_FAILED: FailureCode = FailureCode::new("audio_dsp.resample_failed");
    /// Decoder worker thread is shut down and cannot accept commands.
    pub const ENGINE_CLOSED: FailureCode = FailureCode::new("audio_dsp.engine_closed");

    pub(crate) fn decode_failed(detail: impl Into<String>) -> Box<ClientFailure> {
        Box::new(
            ClientFailure::new(
                DECODE_FAILED,
                RecoveryKind::Internal,
                "Audio stream could not be decoded.",
            )
            .with_detail(detail),
        )
    }

    pub(crate) fn unsupported(detail: impl Into<String>) -> Box<ClientFailure> {
        Box::new(
            ClientFailure::new(
                UNSUPPORTED_FORMAT,
                RecoveryKind::Internal,
                "Audio format is not supported for local playback.",
            )
            .with_detail(detail),
        )
    }

    pub(crate) fn seek_failed(detail: impl Into<String>) -> Box<ClientFailure> {
        Box::new(
            ClientFailure::new(
                SEEK_FAILED,
                RecoveryKind::Internal,
                "Could not seek to the requested track position.",
            )
            .with_detail(detail),
        )
    }

    pub(crate) fn source_io(detail: impl Into<String>) -> Box<ClientFailure> {
        Box::new(
            ClientFailure::new(
                SOURCE_IO,
                RecoveryKind::ServerUnreachable,
                "Audio source could not be read.",
            )
            .with_detail(detail),
        )
    }

    pub(crate) fn source_aborted() -> Box<ClientFailure> {
        Box::new(ClientFailure::new(
            SOURCE_ABORTED,
            RecoveryKind::Internal,
            "Audio source read was cancelled by a playback transition.",
        ))
    }

    pub(crate) fn resample_failed(detail: impl Into<String>) -> Box<ClientFailure> {
        Box::new(
            ClientFailure::new(
                RESAMPLE_FAILED,
                RecoveryKind::Internal,
                "Audio resampler encountered an internal error.",
            )
            .with_detail(detail),
        )
    }

    pub(crate) fn engine_closed() -> Box<ClientFailure> {
        Box::new(ClientFailure::new(
            ENGINE_CLOSED,
            RecoveryKind::Internal,
            "Audio engine is not running.",
        ))
    }
}

/// Structured log events owned by `timbre-edge-audio-dsp`.
pub mod log_events {
    use super::LogEvent;

    /// Dedicated audio decoder and DSP worker thread started.
    pub const ENGINE_STARTED: LogEvent = LogEvent::new("audio_dsp.engine_started");
    /// Dedicated audio decoder and DSP worker thread stopped.
    pub const ENGINE_STOPPED: LogEvent = LogEvent::new("audio_dsp.engine_stopped");
    /// Track decoder opened and queued for active playback.
    pub const TRACK_LOADED: LogEvent = LogEvent::new("audio_dsp.track_loaded");
    /// Next track preloaded for gapless playback.
    pub const TRACK_PRELOADED: LogEvent = LogEvent::new("audio_dsp.track_preloaded");
    /// Seamless gapless transition stitched from outgoing to preloaded track.
    pub const TRACK_GAPLESS_STITCH: LogEvent = LogEvent::new("audio_dsp.track_gapless_stitch");
    /// Decoder completed an in-track seek operation.
    pub const SEEK_COMPLETED: LogEvent = LogEvent::new("audio_dsp.seek_completed");
    /// Stall-recovery fallback stream spliced into active playback.
    pub const FALLBACK_SPLICED: LogEvent = LogEvent::new("audio_dsp.fallback_spliced");
    /// Continuous resampler reconfigured due to sample-rate change.
    pub const RESAMPLER_RECONFIGURED: LogEvent = LogEvent::new("audio_dsp.resampler_reconfigured");
    /// Decoder encountered an error while opening or reading audio.
    pub const DECODE_ERROR: LogEvent = LogEvent::new("audio_dsp.decode_error");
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
