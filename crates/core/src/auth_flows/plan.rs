//! Brand-agnostic setup wizard planning: status badge, primary sign-in method,
//! loopback redirect choice, config field grouping, and the `PUT /config`
//! diff built from user drafts.

use timbre_client_kernel::{
    AuthHint, ConfigField, ConfigRequirement, ConfigUpdate, ProviderSetupState, ProviderStatus,
    Secret,
};

/// Port tried first for OAuth loopback redirects; `timbre.exe` owns `:4533`.
pub const DEFAULT_LOOPBACK_PORT: u16 = 43821;

/// Path used when a hint names no redirect path.
pub const DEFAULT_REDIRECT_PATH: &str = "/callback";

/// Status badge shown on a provider card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupBadge {
    /// Switched off by the operator.
    Disabled,
    /// Enabled plugin is starting or completing its initial handshake.
    Starting,
    /// A required setting is missing.
    NeedsSetup,
    /// Catalog works; a playback setting is missing.
    PlaybackKeyMissing,
    /// Running; no account linked.
    Ready,
    /// Linked account, with its display label when known.
    Connected(Option<String>),
    /// Start failure or crash loop.
    Error,
}

impl SetupBadge {
    /// Classify a provider status.
    pub fn of(status: &ProviderStatus) -> Self {
        let setup = &status.setup;
        let state = setup.setup_state;
        if state == ProviderSetupState::Disabled || !setup.enabled {
            Self::Disabled
        } else if state == ProviderSetupState::Error {
            Self::Error
        } else if state == ProviderSetupState::Starting {
            Self::Starting
        } else if state == ProviderSetupState::NeedsConfig
            || !setup.missing_required_config.is_empty()
        {
            Self::NeedsSetup
        } else if state == ProviderSetupState::Linked || status.account_linked {
            Self::Connected(display(status))
        } else if !setup.missing_playback_config.is_empty() {
            Self::PlaybackKeyMissing
        } else {
            Self::Ready
        }
    }

    /// Short badge text.
    pub fn label(&self) -> String {
        match self {
            Self::Disabled => "Disabled".to_owned(),
            Self::Starting => "Starting".to_owned(),
            Self::NeedsSetup => "Needs setup".to_owned(),
            Self::PlaybackKeyMissing => "Playback key missing".to_owned(),
            Self::Ready => "Ready".to_owned(),
            Self::Connected(Some(who)) => format!("Connected: {who}"),
            Self::Connected(None) => "Connected".to_owned(),
            Self::Error => "Error".to_owned(),
        }
    }
}

fn display(status: &ProviderStatus) -> Option<String> {
    status
        .account_display
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Button text for a sign-in method.
pub fn sign_in_label(hint: &AuthHint) -> &'static str {
    match hint {
        AuthHint::OauthLoopback { .. } => "Sign in in Browser",
        AuthHint::DeviceCode { .. } => "Connect with Code",
        AuthHint::BrowserSession(b) if b.allow_embedded_webview => "Sign in (Window)",
        AuthHint::BrowserSession(_) => "Open in Browser",
        AuthHint::PasteSecret { .. } => "Link with Token",
    }
}

/// Preferred sign-in method; `None` when the server declared none.
pub fn primary_hint(hints: &[AuthHint]) -> Option<&AuthHint> {
    hints.first()
}

/// Whether the sign-in button should open Configure first.
pub fn configure_first(status: &ProviderStatus) -> bool {
    !status.setup.missing_required_config.is_empty()
        || status.setup.setup_state == ProviderSetupState::NeedsConfig
}

/// Loopback redirect target: port and path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedirectPlan {
    /// Port to bind first.
    pub port: u16,
    /// Redirect path.
    pub path: String,
    /// Another port may be used when `port` is taken.
    pub allow_fallback: bool,
}

/// Choose the loopback redirect: an operator `*_REDIRECT_URI` field pointing
/// at `http://127.0.0.1:<port><path>` wins, so the URI registered in the
/// provider console keeps matching; otherwise the default port.
pub fn redirect_plan(fields: &[ConfigField], hint: &AuthHint) -> RedirectPlan {
    let AuthHint::OauthLoopback {
        default_redirect_path,
        accepts_redirect_uri,
    } = hint
    else {
        return RedirectPlan {
            port: DEFAULT_LOOPBACK_PORT,
            path: DEFAULT_REDIRECT_PATH.to_owned(),
            allow_fallback: false,
        };
    };
    let configured = fields
        .iter()
        .filter(|f| !f.secret && f.key.ends_with("_REDIRECT_URI"))
        .find_map(|f| f.value.as_deref().or(f.default_value.as_deref()))
        .and_then(parse_loopback);
    if let Some((port, path)) = configured {
        return RedirectPlan {
            port,
            path,
            allow_fallback: false,
        };
    }
    RedirectPlan {
        port: DEFAULT_LOOPBACK_PORT,
        path: default_redirect_path
            .clone()
            .filter(|p| p.starts_with('/'))
            .unwrap_or_else(|| DEFAULT_REDIRECT_PATH.to_owned()),
        allow_fallback: *accepts_redirect_uri,
    }
}

/// `(port, path)` of an `http://127.0.0.1:<port>/...` URI.
pub fn parse_loopback(uri: &str) -> Option<(u16, String)> {
    let rest = uri.trim().strip_prefix("http://127.0.0.1:")?;
    let (port, path) = rest.split_once('/').unwrap_or((rest, ""));
    let port: u16 = port.parse().ok().filter(|p| *p != 0)?;
    let path = path.split(['?', '#']).next().unwrap_or_default();
    Some((port, format!("/{path}")))
}

/// Fields grouped Required, Playback, Optional; empty groups are skipped.
pub fn group_fields(fields: &[ConfigField]) -> Vec<(ConfigRequirement, Vec<&ConfigField>)> {
    [
        ConfigRequirement::Required,
        ConfigRequirement::Playback,
        ConfigRequirement::Optional,
    ]
    .into_iter()
    .map(|req| {
        (
            req,
            fields
                .iter()
                .filter(|f| f.requirement == req)
                .collect::<Vec<_>>(),
        )
    })
    .filter(|(_, items)| !items.is_empty())
    .collect()
}

/// Initial text for a field input: the current value, else the default;
/// secret fields always start empty.
pub fn initial_draft(field: &ConfigField) -> String {
    if field.secret {
        return String::new();
    }
    field
        .value
        .clone()
        .or_else(|| field.default_value.clone())
        .unwrap_or_default()
}

/// Build `PUT /config` values from drafts keyed by field key.
///
/// Non-secret fields send a changed value, or `null` when cleared after being
/// set. Secret fields send only a typed value; an empty draft keeps the stored
/// secret. A draft equal to an unset default is not sent.
///
/// # Errors
/// Returns the labels of required fields that would stay empty.
pub fn build_update(
    fields: &[ConfigField],
    drafts: &[(String, String)],
) -> Result<ConfigUpdate, Vec<String>> {
    let mut values = Vec::new();
    let mut missing = Vec::new();
    for field in fields {
        let draft = drafts
            .iter()
            .find(|(k, _)| *k == field.key)
            .map_or("", |(_, v)| v.trim());
        let has_default = field
            .default_value
            .as_deref()
            .is_some_and(|d| !d.is_empty());
        if field.secret {
            if !draft.is_empty() {
                values.push((field.key.clone(), Some(Secret::new(draft.to_owned()))));
            } else if field.requirement == ConfigRequirement::Required && !field.is_set {
                missing.push(field.label.clone());
            }
            continue;
        }
        let current = field.value.as_deref().unwrap_or_default();
        if draft.is_empty() {
            if field.is_set && !current.is_empty() {
                values.push((field.key.clone(), None));
            }
            if field.requirement == ConfigRequirement::Required && !has_default {
                missing.push(field.label.clone());
            }
            continue;
        }
        let unchanged =
            draft == current || (!field.is_set && field.default_value.as_deref() == Some(draft));
        if !unchanged {
            values.push((field.key.clone(), Some(Secret::new(draft.to_owned()))));
        }
    }
    if missing.is_empty() {
        Ok(ConfigUpdate { values })
    } else {
        Err(missing)
    }
}

/// Clean a pasted token or cookie: drop a leading `Cookie:` and collapse
/// line breaks and runs of spaces.
pub fn clean_pasted_secret(raw: &str) -> String {
    let trimmed = raw.trim();
    let body = trimmed
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("cookie:"))
        .and_then(|_| trimmed.get(7..))
        .unwrap_or(trimmed);
    body.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where a pasted token comes from: the first config field `help_url`, shown
/// when the provider sent no paste instructions of its own.
#[must_use]
pub fn first_help_url(fields: &[ConfigField]) -> Option<String> {
    fields.iter().find_map(|f| f.help_url.clone())
}
