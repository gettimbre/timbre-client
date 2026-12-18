//! External provider status, linking, and ephemeral search/browse models.

use super::{Delivery, EntityKind, EntityMetadata, ProviderSetup};
use crate::secret::Secret;

/// Authentication mechanism supported by a configured external provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProviderAuthKind {
    /// No user account required.
    None,
    /// Browser OAuth 2.0 Authorization Code + PKCE.
    OAuthPkce,
    /// OAuth 2.0 Device Authorization flow.
    DeviceCode,
    /// Manual token paste.
    TokenPaste,
    /// Imported browser cookies.
    Cookies,
}

impl ProviderAuthKind {
    /// Parse a wire auth-kind identifier.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "none" => Some(Self::None),
            "oauth_pkce" => Some(Self::OAuthPkce),
            "device_code" => Some(Self::DeviceCode),
            "token_paste" => Some(Self::TokenPaste),
            "cookies" => Some(Self::Cookies),
            _ => None,
        }
    }

    /// Whether this provider requires a linked user account.
    pub const fn requires_account(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Live runtime health of one configured external provider plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProviderHealth {
    /// Handshake succeeded and plugin is serving requests.
    Ready,
    /// Plugin is spawning or initializing.
    Starting,
    /// Plugin experienced transient failures and is backing off.
    Degraded,
    /// Plugin crash-looped past supervisor thresholds.
    Failed,
    /// Operator switched the plugin off.
    Disabled,
}

impl ProviderHealth {
    /// Parse a wire provider health string.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "ready" => Some(Self::Ready),
            "starting" => Some(Self::Starting),
            "degraded" => Some(Self::Degraded),
            "failed" => Some(Self::Failed),
            "disabled" => Some(Self::Disabled),
            _ => None,
        }
    }

    /// Lowercase label for logs and UI status.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Starting => "starting",
            Self::Degraded => "degraded",
            Self::Failed => "failed",
            Self::Disabled => "disabled",
        }
    }
}

/// Runtime circuit-breaker and health classification for one external provider.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProviderHealthState {
    /// Provider is operating normally.
    #[default]
    Healthy,
    /// Provider tripped its circuit breaker on transient errors or supervisor failure.
    Degraded,
    /// Provider credentials/cookies expired and need re-login.
    AuthExpired,
    /// Provider rate-limited or blocked this server IP/bot check.
    IpBlocked,
}

impl ProviderHealthState {
    /// Parse a wire `health_state` string, falling back to [`Self::Healthy`]
    /// for unrecognized future labels.
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw {
            "degraded" => Self::Degraded,
            "auth_expired" => Self::AuthExpired,
            "ip_blocked" => Self::IpBlocked,
            _ => Self::Healthy,
        }
    }

    /// Lowercase wire label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::AuthExpired => "auth_expired",
            Self::IpBlocked => "ip_blocked",
        }
    }
}

/// Status of one configured external provider returned by `GET /api/v1/providers`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent wire flags of the provider status; no two of them form a state"
)]
pub struct ProviderStatus {
    /// Validated lowercase provider id.
    pub id: String,
    /// Human-readable display name.
    pub display_name: String,
    /// Plugin binary version string.
    pub version: String,
    /// Account linking mechanism.
    pub auth_kind: ProviderAuthKind,
    /// Supported audio delivery classes.
    pub deliveries: Vec<Delivery>,
    /// Whether ephemeral catalog search is supported.
    pub supports_search: bool,
    /// Whether remote playlist/collection browsing is supported.
    pub supports_collections: bool,
    /// Current runtime supervisor health.
    pub health: ProviderHealth,
    /// Runtime health state combining supervisor health and circuit breaker.
    pub health_state: ProviderHealthState,
    /// Human-safe degradation explanation when `health_state != Healthy`.
    pub degraded_reason: Option<String>,
    /// Seconds until the server allows its next half-open recovery probe.
    pub retry_after_secs: Option<u64>,
    /// Whether the active user has linked an account for this provider.
    pub account_linked: bool,
    /// Non-secret linked account display label, when present.
    pub account_display: Option<String>,
    /// Advertised capability names (`search`, `lyrics`, `album`, `station`, ...).
    pub capabilities: Vec<String>,
    /// Browsing and playback work without a linked account.
    pub account_optional: bool,
    /// Setup wizard view (fields, hints, state).
    pub setup: ProviderSetup,
}

/// Capability names advertised in [`ProviderStatus::capabilities`].
pub mod capability {
    /// Album pages (`GET .../albums/{id}`).
    pub const ALBUM: &str = "album";
    /// Artist pages (`GET .../artists/{id}`).
    pub const ARTIST: &str = "artist";
    /// Related items (`GET .../related/{id}`).
    pub const RELATED: &str = "related";
    /// Stations and personal waves (`POST .../station`).
    pub const STATION: &str = "station";
    /// Provider likes and playlist edits.
    pub const LIBRARY_WRITE: &str = "library_write";
    /// Lyrics for provider tracks.
    pub const LYRICS: &str = "lyrics";
    /// Typed personal collections (`GET .../collections?kind=`).
    pub const TYPED_COLLECTIONS: &str = "typed_collections";
    /// Personal stations and generated playlists (`GET /api/v1/mixes`).
    pub const MIXES: &str = "mixes";
}

impl ProviderStatus {
    /// Whether the provider advertises capability `name`.
    pub fn has_capability(&self, name: &str) -> bool {
        self.capabilities.iter().any(|c| c == name)
    }

    /// Whether playback is blocked until the user links an account.
    pub const fn needs_link(&self) -> bool {
        self.auth_kind.requires_account() && !self.account_optional && !self.account_linked
    }

    /// Whether the server reported this provider degraded, auth-expired, or IP-blocked.
    pub const fn is_circuit_degraded(&self) -> bool {
        !matches!(self.health_state, ProviderHealthState::Healthy)
    }
}

/// First step returned by `POST /api/v1/providers/{p}/link`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkStart {
    /// Direct user's browser to `url` and complete with code + `state`.
    OAuthUrl {
        /// Provider authorization URL.
        url: String,
        /// CSRF state echoed back in `LinkCompletion`.
        state: String,
    },
    /// Show `user_code` and `verification_url` and complete with `poll_token`.
    DeviceCode {
        /// Verification page URL.
        verification_url: String,
        /// Short user code.
        user_code: String,
        /// Expiration lifetime in seconds.
        expires_in_secs: u64,
        /// Opaque poll token echoed back in `LinkCompletion`.
        poll_token: String,
    },
    /// Prompt user to paste an API/session token.
    TokenPrompt {
        /// Short guidance text.
        instructions: String,
    },
}

/// Completion request sent to `POST /api/v1/providers/{p}/link/complete`.
#[derive(Clone, Debug)]
pub struct LinkCompletion {
    /// Auth method identifier (`"oauth_pkce"`, `"device_code"`, `"token"`).
    pub method: String,
    /// Authorization code, poll token, or pasted secret (never logged).
    pub secret: Secret<String>,
    /// Optional CSRF state echoed from [`LinkStart::OAuthUrl`].
    pub state: Option<String>,
}

/// Inline artist credit on a federated item or entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderArtist {
    /// Wire entity identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Credit role (`"main"`, `"featured"`, `"remixer"`, ...) when known.
    pub role: Option<String>,
}

/// One ephemeral item returned by provider search or collection browsing.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderItem {
    /// Wire entity reference (`<provider>~<native>`).
    pub id: String,
    /// Entity kind.
    pub kind: EntityKind,
    /// Display title.
    pub title: String,
    /// Inline credited artists.
    pub artists: Vec<ProviderArtist>,
    /// Parent album wire id when known.
    pub album_ref: Option<String>,
    /// Parent album title when known.
    pub album_name: Option<String>,
    /// Duration in milliseconds when known.
    pub duration_ms: Option<u64>,
    /// ISRC when known.
    pub isrc: Option<String>,
    /// Opaque server-hashed artwork id (`pa~<32-hex>`), when present.
    pub art_id: Option<String>,
    /// Explicit content flag when known.
    pub explicit: Option<bool>,
    /// Track number when known.
    pub track_number: Option<u32>,
    /// Disc number when known.
    pub disc_number: Option<u32>,
    /// Release year when known.
    pub year: Option<u32>,
    /// Audio delivery class.
    pub delivery: Delivery,
    /// Playable format hints when reported.
    pub playable_formats: Vec<String>,
    /// Account-scoped upstream liked flag when known.
    pub provider_liked: Option<bool>,
    /// Account-scoped storefront/region when known.
    pub region: Option<String>,
    /// Optional descriptive metadata.
    pub meta: EntityMetadata,
}

/// Paginated results from `GET /api/v1/providers/{p}/search`.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderSearchPage {
    /// Matching ephemeral items.
    pub items: Vec<ProviderItem>,
    /// Zero-based offset applied.
    pub offset: usize,
    /// Requested page size.
    pub limit: usize,
    /// Whether further pages remain.
    pub has_more: bool,
    /// Next continuation cursor, when present.
    pub next_cursor: Option<String>,
    /// Non-fatal degradation notice, when present.
    pub degraded: Option<String>,
}
