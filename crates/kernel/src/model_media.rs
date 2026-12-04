//! Server capability discovery, auth mode, and stream negotiation models.

/// Authentication credential modes advertised by `/api/v1/capabilities`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AuthMode {
    /// Per-device key via `X-Timbre-Key` or `Authorization: ApiKey`.
    ApiKey,
    /// Bearer token (Mandate / OIDC) via `Authorization: Bearer`.
    Bearer,
    /// Trusted reverse-proxy forwarded identity.
    Forwarded,
}

/// Output codecs supported by server-side transcoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TranscodeCodec {
    /// Ogg Opus.
    Opus,
    /// ADTS/MP4 AAC.
    Aac,
    /// MPEG-1 Layer III.
    Mp3,
}

impl TranscodeCodec {
    /// Canonical lowercase wire label accepted by Timbre `/api/v1`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Opus => "opus",
            Self::Aac => "aac",
            Self::Mp3 => "mp3",
        }
    }

    /// Parse a wire label case-insensitively.
    pub fn parse(raw: &str) -> Option<Self> {
        if raw.eq_ignore_ascii_case("opus") {
            Some(Self::Opus)
        } else if raw.eq_ignore_ascii_case("aac") {
            Some(Self::Aac)
        } else if raw.eq_ignore_ascii_case("mp3") {
            Some(Self::Mp3)
        } else {
            None
        }
    }
}

/// Server capabilities returned by `GET /api/v1/capabilities`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capabilities {
    /// Protocol identifier (e.g. `"v1"`).
    pub protocol: String,
    /// Server package version string.
    pub server_version: String,
    /// Registered auth modes.
    pub auth_modes: Vec<AuthMode>,
    /// Registered capability module names.
    pub modules: Vec<String>,
    /// Available server-side transcode codecs.
    pub transcode_codecs: Vec<TranscodeCodec>,
    /// Maximum items served per page request.
    pub max_page_limit: usize,
}

/// Source stream properties inspected during playback negotiation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamSource {
    /// Canonical container identifier.
    pub container: String,
    /// Canonical codec identifier.
    pub codec: String,
    /// Source bitrate in kbps.
    pub bitrate_kbps: Option<u32>,
    /// Source sample rate in Hz.
    pub sample_rate: Option<u32>,
    /// Channel count.
    pub channels: Option<u8>,
    /// Bits per sample.
    pub bit_depth: Option<u8>,
    /// Duration in milliseconds.
    pub duration_ms: u64,
    /// File size in bytes.
    pub size: u64,
}

/// Selected server transcode parameters when direct play is not chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranscodeTarget {
    /// Output codec.
    pub codec: TranscodeCodec,
    /// Output container (`"ogg"`, `"aac"`, `"mp3"`).
    pub container: String,
    /// Effective output bitrate in kbps.
    pub bitrate_kbps: u32,
    /// Output sample rate in Hz.
    pub sample_rate: u32,
    /// Output channel count.
    pub channels: u8,
}

/// Outcome of `POST /api/v1/stream/{id}/decision`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamDecision {
    /// Client decodes original file bytes directly.
    Direct {
        /// Inspected source stream metadata.
        source: StreamSource,
    },
    /// Server transcodes to the selected target format.
    Transcode {
        /// Selected transcode output parameters.
        target: TranscodeTarget,
        /// Primary reason direct play was not chosen.
        reason: Option<String>,
        /// Inspected source stream metadata.
        source: StreamSource,
    },
}
