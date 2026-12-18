//! Provider setup wizard models: operator config fields, auth hints, setup
//! state, and device-flow poll outcomes (`/api/v1/providers/{id}/config`).

use super::ProviderStatus;
use crate::secret::Secret;

/// Coarse setup state reported per provider by the server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProviderSetupState {
    /// The operator switched the plugin off.
    Disabled,
    /// Enabled plugin is spawning, handshaking, or restarting.
    Starting,
    /// A required config field has no value and no default.
    NeedsConfig,
    /// The plugin runs; the caller has not linked an account.
    #[default]
    Ready,
    /// The caller linked an account.
    Linked,
    /// Start failure or crash loop.
    Error,
}

impl ProviderSetupState {
    /// Parse a wire setup state; unknown values read as `Ready` so a newer
    /// server never hides a provider.
    pub fn parse(raw: &str) -> Self {
        match raw {
            "disabled" => Self::Disabled,
            "starting" => Self::Starting,
            "needs_config" => Self::NeedsConfig,
            "linked" => Self::Linked,
            "error" => Self::Error,
            _ => Self::Ready,
        }
    }
}

/// How much of the provider depends on one config field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ConfigRequirement {
    /// Nothing works without it.
    Required,
    /// Catalog works; playback needs it.
    Playback,
    /// Tuning only.
    #[default]
    Optional,
}

impl ConfigRequirement {
    /// Parse a wire requirement; unknown values read as `Optional`.
    pub fn parse(raw: &str) -> Self {
        match raw {
            "required" => Self::Required,
            "playback" => Self::Playback,
            _ => Self::Optional,
        }
    }
}

/// One operator setting declared by a provider plugin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfigField {
    /// Environment key (`TIMBRE_*`).
    pub key: String,
    /// Human label.
    pub label: String,
    /// Stored value is never returned once set.
    pub secret: bool,
    /// Requirement class.
    pub requirement: ConfigRequirement,
    /// Input placeholder.
    pub placeholder: Option<String>,
    /// Default value applied by the plugin when unset.
    pub default_value: Option<String>,
    /// Short help text.
    pub help_text: Option<String>,
    /// `https://` page where the value is obtained.
    pub help_url: Option<String>,
    /// Short ordered setup steps.
    pub setup_steps: Vec<String>,
    /// A value is stored in `timbre.toml` or the vault.
    pub is_set: bool,
    /// Current value of a non-secret field (managers only).
    pub value: Option<String>,
}

/// What a browser session flow captures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaptureKind {
    /// Bare value (no `name=`) of the first cookie in `cookie_names` that is
    /// set, the same text a user pastes by hand for that provider.
    CookieValue,
    /// Full `Cookie` header for `cookie_domain`.
    CookieHeader,
    /// One request header seen on URLs under `url_prefix`.
    NetworkHeader,
}

impl CaptureKind {
    /// Parse a wire capture kind.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "cookie_value" => Some(Self::CookieValue),
            "cookie_header" => Some(Self::CookieHeader),
            "network_header" => Some(Self::NetworkHeader),
            _ => None,
        }
    }
}

/// Interactive browser login described by a provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserSessionHint {
    /// `https://` login page.
    pub login_url: String,
    /// Cookie domain to read (`.example.com`).
    pub cookie_domain: String,
    /// What to capture.
    pub capture_kind: CaptureKind,
    /// Cookie names, required for `CookieValue`.
    pub cookie_names: Vec<String>,
    /// Header name, required for `NetworkHeader`.
    pub header_name: Option<String>,
    /// `https://` URL prefix, required for `NetworkHeader`.
    pub url_prefix: Option<String>,
    /// A client-owned login window may be used.
    pub allow_embedded_webview: bool,
    /// Short guidance shown next to the login.
    pub instructions: String,
}

/// One supported account-link method, preferred first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthHint {
    /// OAuth with a loopback redirect captured by the client.
    OauthLoopback {
        /// Redirect path (`/callback`).
        default_redirect_path: Option<String>,
        /// The plugin accepts any loopback port in `redirect_uri`.
        accepts_redirect_uri: bool,
    },
    /// OAuth device authorization with automatic polling.
    DeviceCode {
        /// Poll interval in seconds.
        poll_interval_secs: u64,
    },
    /// Browser login whose cookie or header becomes the secret.
    BrowserSession(BrowserSessionHint),
    /// Paste a token by hand.
    PasteSecret {
        /// Short guidance.
        instructions: Option<String>,
    },
}

impl AuthHint {
    /// Wire method name sent to `auth/start` and `auth/complete`.
    pub const fn method(&self) -> &'static str {
        match self {
            Self::OauthLoopback { .. } => "oauth_pkce",
            Self::DeviceCode { .. } => "device_code",
            Self::BrowserSession(_) => "browser_session",
            Self::PasteSecret { .. } => "paste_secret",
        }
    }
}

/// Setup view of one provider shared by `GET /providers` and `GET .../config`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderSetup {
    /// Operator switch.
    pub enabled: bool,
    /// Coarse setup state.
    pub setup_state: ProviderSetupState,
    /// Declared operator settings.
    pub config_fields: Vec<ConfigField>,
    /// Required keys without a value.
    pub missing_required_config: Vec<String>,
    /// Playback keys without a value.
    pub missing_playback_config: Vec<String>,
    /// Supported link methods, preferred first.
    pub auth_hints: Vec<AuthHint>,
    /// Last start or crash error.
    pub last_error: Option<String>,
}

impl Default for ProviderSetup {
    fn default() -> Self {
        Self {
            enabled: true,
            setup_state: ProviderSetupState::Ready,
            config_fields: Vec::new(),
            missing_required_config: Vec::new(),
            missing_playback_config: Vec::new(),
            auth_hints: Vec::new(),
            last_error: None,
        }
    }
}

/// Body of `GET|PUT /api/v1/providers/{id}/config`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderConfig {
    /// Provider id.
    pub id: String,
    /// Setup view.
    pub setup: ProviderSetup,
}

/// Values for `PUT /api/v1/providers/{id}/config`; `None` removes a stored value.
#[derive(Clone, Debug, Default)]
pub struct ConfigUpdate {
    /// Key and new value pairs.
    pub values: Vec<(String, Option<Secret<String>>)>,
}

/// Result of one `auth/complete` call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkPoll {
    /// The account is linked.
    Linked(Box<ProviderStatus>),
    /// Device flow not confirmed yet; poll again after `retry_after_secs`.
    Pending {
        /// Server-advised wait.
        retry_after_secs: u64,
        /// The server asked to poll slower.
        slow_down: bool,
    },
}
