//! External provider status, linking, and ephemeral search/browse models.

use super::{Delivery, EntityKind};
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
}

impl ProviderHealth {
    /// Parse a wire provider health string.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "ready" => Some(Self::Ready),
            "starting" => Some(Self::Starting),
            "degraded" => Some(Self::Degraded),
            "failed" => Some(Self::Failed),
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
        }
    }
}

/// Status of one configured external provider returned by `GET /api/v1/providers`.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// Whether the active user has linked an account for this provider.
    pub account_linked: bool,
    /// Non-secret linked account display label, when present.
    pub account_display: Option<String>,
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
}

/// One ephemeral item returned by provider search or collection browsing.
#[derive(Clone, Debug, PartialEq, Eq)]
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
}

/// Paginated results from `GET /api/v1/providers/{p}/search`.
#[derive(Clone, Debug, PartialEq, Eq)]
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
