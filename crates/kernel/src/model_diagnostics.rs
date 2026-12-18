//! Facts about a failed stream, shared by the log, the copied diagnostics, and
//! problem reports.

/// One playback failure as the player saw it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaybackIncident {
    /// Track that failed.
    pub track_id: String,
    /// Provider the bytes came from, or `local` for library files.
    pub provider: String,
    /// Codec and bitrate as shown to the user.
    pub codec: String,
    /// Playhead at the failure.
    pub position_ms: u64,
    /// Known track length.
    pub duration_ms: u64,
    /// HTTP status of the failed request, when one was made.
    pub http_status: Option<u16>,
    /// Client failure code.
    pub code: String,
    /// Failure code sent by the server.
    pub server_code: Option<String>,
    /// Failure text, with any low-level detail.
    pub message: String,
    /// Automatic retries made before this failure was reported.
    pub retries: u8,
}

/// What became of a problem report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportOutcome {
    /// A server or telemetry endpoint accepted it.
    Sent,
    /// The same problem was reported recently, or too many were.
    Limited,
    /// Nobody to send it to: no endpoint is configured or the server has none.
    NoReceiver,
}
