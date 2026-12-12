//! Server capability discovery, auth session, scan, artwork, and stream models.

use crate::secret::Secret;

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

/// Active outbound authentication credential attached to backend requests.
#[derive(Clone, Debug)]
pub enum AuthCredential {
    /// Unauthenticated requests (for public endpoints or forwarded proxy sessions).
    None,
    /// Per-device API key sent via `X-Timbre-Key`.
    ApiKey(Secret<String>),
    /// OIDC / Mandate bearer token sent via `Authorization: Bearer`.
    Bearer(Secret<String>),
}

/// Device or server default streaming profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamProfile {
    /// Maximum bitrate ceiling in kbps, when set.
    pub max_bitrate_kbps: Option<u32>,
    /// Default stream format (`"raw"`, `"opus"`, `"mp3"`, `"aac"`), when set.
    pub format: Option<String>,
}

/// Non-secret authenticated device record returned by `GET /api/v1/auth/me`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Opaque device id.
    pub id: String,
    /// User-assigned device label.
    pub label: String,
    /// Non-secret lookup prefix of the active key.
    pub key_prefix: String,
    /// Creation timestamp in Unix milliseconds.
    pub created_at_ms: u64,
    /// Last use timestamp in Unix milliseconds, when recorded.
    pub last_used_at_ms: Option<u64>,
    /// Expiration timestamp in Unix milliseconds, when set.
    pub expires_at_ms: Option<u64>,
    /// Default streaming profile configured on this device.
    pub stream_profile: StreamProfile,
}

/// Authenticated principal and device metadata from `GET /api/v1/auth/me`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthMe {
    /// Canonical user name.
    pub user: String,
    /// Declared permissions held by this principal.
    pub permissions: Vec<String>,
    /// Authenticating device record, when using a device credential.
    pub device: Option<DeviceInfo>,
    /// Whether `POST /api/v1/auth/logout` can revoke the calling device.
    pub can_revoke_device: bool,
}

/// Outcome of `POST /api/v1/auth/logout`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogoutOutcome {
    /// `true` when the calling device key was revoked.
    pub revoked: bool,
    /// Opaque device id that was revoked, if any.
    pub device_id: Option<String>,
}

/// Current or most recent library scan status (`GET`/`POST /api/v1/library/scan`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanStatus {
    /// Whether a scan is currently running.
    pub scanning: bool,
    /// Indexed catalog tracks.
    pub tracks: u64,
    /// Folders inspected in the current or last scan.
    pub folders: u64,
    /// Files opened by the tag reader in the current or last scan.
    pub tag_reads: u64,
    /// Files that could not be read in the current or last scan.
    pub unreadable: u64,
    /// Completion timestamp of the last scan in Unix milliseconds, when known.
    pub finished_at_ms: Option<u64>,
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

/// Response metadata from `HEAD /api/v1/stream/{id}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamHead {
    /// Random-access byte stream (`Accept-Ranges: bytes` + `Content-Length`).
    Bytes {
        /// Total source audio asset length in bytes.
        total_size: u64,
        /// Strong `ETag` validator returned by the server, when present.
        etag: Option<String>,
        /// Response MIME `Content-Type`.
        content_type: String,
        /// Fallback source named by `X-Timbre-Playback-Source`, when the
        /// server answers a remote id from somewhere else.
        playback_source: Option<String>,
    },
    /// Time-seekable stream (`Accept-Ranges: none`, no `Content-Length`).
    Timed {
        /// Response MIME `Content-Type`.
        content_type: String,
        /// Fallback source named by `X-Timbre-Playback-Source`.
        playback_source: Option<String>,
    },
}

/// Buffered time-seekable direct stream response from `GET /api/v1/stream/{id}?offset_ms=...`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimedStreamChunk {
    /// Encoded audio bytes.
    pub data: Vec<u8>,
    /// Exact start timestamp reported by the server's `X-Timbre-Start-Ms` header.
    pub actual_start_ms: u64,
    /// Response MIME `Content-Type`.
    pub content_type: String,
}

/// One direct-play audio byte chunk from `GET /api/v1/stream/{id}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamRangeChunk {
    /// Received byte payload.
    pub data: Vec<u8>,
    /// Inclusive starting byte offset within the full asset.
    pub content_range_start: u64,
    /// Inclusive ending byte offset within the full asset.
    pub content_range_end: u64,
    /// Total asset byte length.
    pub total_size: u64,
    /// Strong `ETag` validator returned by the server, when present.
    pub etag: Option<String>,
    /// Response MIME `Content-Type`.
    pub content_type: String,
}

/// Parameters for `GET /api/v1/stream/{id}/transcode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TranscodeRequest {
    /// Output codec (`opus`, `aac`, `mp3`).
    pub codec: TranscodeCodec,
    /// Target bitrate in kbps, when overriding server defaults.
    pub bitrate_kbps: Option<u32>,
    /// Maximum output channel count requested from the server, when capped.
    pub max_channels: Option<u8>,
    /// Maximum output sample rate in Hz requested from the server, when capped.
    pub max_sample_rate: Option<u32>,
    /// Requested playback seek offset in milliseconds.
    pub offset_ms: u64,
    /// Whether to request an estimated `Content-Length` header.
    pub estimate_length: bool,
}

/// Transcoded audio stream payload and timing header from `/api/v1/stream/{id}/transcode`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranscodeStreamChunk {
    /// Encoded audio bytes.
    pub data: Vec<u8>,
    /// Exact start timestamp reported by the server's `X-Timbre-Start-Ms` header.
    pub actual_start_ms: u64,
    /// Response MIME `Content-Type`.
    pub content_type: String,
    /// Optional `Content-Length` reported by the server.
    pub content_length: Option<u64>,
}

/// Outcome of `GET /api/v1/artwork/{id}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtworkFetch {
    /// Server answered `304 Not Modified` matching `If-None-Match`.
    NotModified,
    /// Server answered `200 OK` with encoded image bytes and cache validators.
    Bytes {
        /// Encoded image payload.
        data: Vec<u8>,
        /// Response MIME `Content-Type`.
        content_type: String,
        /// Strong `ETag` returned by the server, when present.
        etag: Option<String>,
        /// `true` when `Cache-Control` marks the asset `immutable`.
        immutable: bool,
    },
}

/// ReplayGain loudness normalization mode applied to decoded audio streams.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReplayGainMode {
    /// Disable ReplayGain attenuation/boost (safety soft-clip still protects output).
    Off,
    /// Prefer per-track ReplayGain tags, falling back to album tags when absent.
    #[default]
    Track,
    /// Prefer album ReplayGain tags, falling back to track tags when absent.
    Album,
}

impl ReplayGainMode {
    /// All supported ReplayGain modes in settings order.
    pub const ALL: [Self; 3] = [Self::Off, Self::Track, Self::Album];

    /// Stable lowercase persistence key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Track => "track",
            Self::Album => "album",
        }
    }

    /// Human-readable label shown in settings controls.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Track => "Track",
            Self::Album => "Album",
        }
    }

    /// Parse a persisted mode label.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "off" => Some(Self::Off),
            "track" => Some(Self::Track),
            "album" => Some(Self::Album),
            _ => None,
        }
    }
}
