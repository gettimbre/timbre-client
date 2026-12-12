//! Wire DTOs for the provider setup wizard (`config_fields`, `auth_hints`,
//! `/config`, `/enabled`, `/auth/*`). Parsing is lenient the same way the
//! server is: an unknown hint kind or a hint missing what it needs is dropped.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use timbre_client_kernel::{
    AuthHint, BrowserSessionHint, CaptureKind, ConfigField, ConfigRequirement, ProviderConfig,
    ProviderSetup, ProviderSetupState, server_code,
};

const fn yes() -> bool {
    true
}

#[derive(Deserialize, Default)]
pub(crate) struct ProviderSetupWire {
    #[serde(default = "yes")]
    pub(crate) enabled: bool,
    #[serde(default)]
    pub(crate) setup_state: Option<String>,
    #[serde(default)]
    pub(crate) config_fields: Vec<ConfigFieldWire>,
    #[serde(default)]
    pub(crate) missing_required_config: Vec<String>,
    #[serde(default)]
    pub(crate) missing_playback_config: Vec<String>,
    #[serde(default)]
    pub(crate) auth_hints: Vec<Value>,
    #[serde(default)]
    pub(crate) last_error: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ConfigFieldWire {
    key: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    secret: bool,
    #[serde(default)]
    requirement: Option<String>,
    #[serde(default)]
    placeholder: Option<String>,
    #[serde(default)]
    default_value: Option<String>,
    #[serde(default)]
    help_text: Option<String>,
    #[serde(default)]
    help_url: Option<String>,
    #[serde(default)]
    setup_steps: Vec<String>,
    #[serde(default)]
    is_set: bool,
    #[serde(default)]
    value: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ProviderConfigWire {
    id: String,
    #[serde(flatten)]
    setup: ProviderSetupWire,
}

#[derive(Serialize)]
pub(crate) struct StartAuthRequestWire<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) method: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) redirect_uri: Option<&'a str>,
}

#[derive(Serialize)]
pub(crate) struct EnabledRequestWire {
    pub(crate) enabled: bool,
}

#[derive(Serialize)]
pub(crate) struct PutConfigRequestWire {
    pub(crate) values: Map<String, Value>,
}

#[derive(Deserialize)]
struct PendingEnvelope {
    error: PendingBody,
}

#[derive(Deserialize)]
struct PendingBody {
    #[serde(default)]
    code: String,
    #[serde(default)]
    retry_after_secs: Option<u64>,
}

/// Device-flow wait carried by a `409`: `(slow_down, retry_after_secs)`.
pub(crate) fn parse_pending(
    header_code: Option<&str>,
    retry_after: Option<&str>,
    body: &[u8],
) -> Option<(bool, u64)> {
    let parsed = serde_json::from_slice::<PendingEnvelope>(body).ok();
    let code = header_code
        .filter(|c| !c.is_empty())
        .or_else(|| parsed.as_ref().map(|p| p.error.code.as_str()))?;
    let slow_down = match code {
        server_code::PLUGIN_AUTH_PENDING
        | "auth_pending"
        | "auth.pending"
        | "authorization_pending" => false,
        server_code::PLUGIN_AUTH_SLOW_DOWN | "auth_slow_down" | "auth.slow_down" | "slow_down" => {
            true
        }
        _ => return None,
    };
    let secs = parsed
        .and_then(|p| p.error.retry_after_secs)
        .or_else(|| retry_after.and_then(|h| h.trim().parse().ok()))
        .unwrap_or(5)
        .clamp(1, 120);
    Some((slow_down, secs))
}

pub(crate) fn convert_setup(wire: ProviderSetupWire) -> ProviderSetup {
    ProviderSetup {
        enabled: wire.enabled,
        setup_state: wire
            .setup_state
            .as_deref()
            .map_or(ProviderSetupState::Ready, ProviderSetupState::parse),
        config_fields: wire.config_fields.into_iter().map(convert_field).collect(),
        missing_required_config: wire.missing_required_config,
        missing_playback_config: wire.missing_playback_config,
        auth_hints: wire.auth_hints.iter().filter_map(parse_hint).collect(),
        last_error: wire.last_error.filter(|e| !e.trim().is_empty()),
    }
}

pub(crate) fn convert_config(wire: ProviderConfigWire) -> ProviderConfig {
    ProviderConfig {
        id: wire.id,
        setup: convert_setup(wire.setup),
    }
}

fn convert_field(wire: ConfigFieldWire) -> ConfigField {
    let label = if wire.label.trim().is_empty() {
        wire.key.clone()
    } else {
        wire.label
    };
    ConfigField {
        key: wire.key,
        label,
        secret: wire.secret,
        requirement: wire
            .requirement
            .as_deref()
            .map_or(ConfigRequirement::Optional, ConfigRequirement::parse),
        placeholder: wire.placeholder,
        default_value: wire.default_value,
        help_text: wire.help_text,
        help_url: wire.help_url.filter(|u| u.starts_with("https://")),
        setup_steps: wire.setup_steps,
        is_set: wire.is_set,
        value: if wire.secret { None } else { wire.value },
    }
}

fn str_of<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn string_list(obj: &Map<String, Value>, key: &str) -> Vec<String> {
    obj.get(key)
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
}

pub(crate) fn parse_hint(raw: &Value) -> Option<AuthHint> {
    let obj = raw.as_object()?;
    match str_of(obj, "kind")? {
        "oauth_loopback" => Some(AuthHint::OauthLoopback {
            default_redirect_path: str_of(obj, "default_redirect_path").map(str::to_owned),
            accepts_redirect_uri: obj
                .get("accepts_redirect_uri")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }),
        "device_code" => Some(AuthHint::DeviceCode {
            poll_interval_secs: obj
                .get("poll_interval_secs")
                .and_then(Value::as_u64)
                .unwrap_or(5)
                .clamp(1, 60),
        }),
        "browser_session" => parse_browser_hint(obj).map(AuthHint::BrowserSession),
        "paste_secret" => Some(AuthHint::PasteSecret {
            instructions: str_of(obj, "instructions").map(str::to_owned),
        }),
        _ => None,
    }
}

fn parse_browser_hint(obj: &Map<String, Value>) -> Option<BrowserSessionHint> {
    let login_url = str_of(obj, "login_url").filter(|u| u.starts_with("https://"))?;
    let cookie_domain = str_of(obj, "cookie_domain")?;
    let capture_kind = CaptureKind::parse(str_of(obj, "capture_kind")?)?;
    let cookie_names = string_list(obj, "cookie_names");
    let header_name = str_of(obj, "header_name").map(str::to_owned);
    let url_prefix = str_of(obj, "url_prefix")
        .filter(|u| u.starts_with("https://"))
        .map(str::to_owned);
    let complete = match capture_kind {
        CaptureKind::CookieValue => !cookie_names.is_empty(),
        CaptureKind::CookieHeader => true,
        CaptureKind::NetworkHeader => header_name.is_some() && url_prefix.is_some(),
    };
    complete.then(|| BrowserSessionHint {
        login_url: login_url.to_owned(),
        cookie_domain: cookie_domain.to_owned(),
        capture_kind,
        cookie_names,
        header_name,
        url_prefix,
        allow_embedded_webview: obj
            .get("allow_embedded_webview")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        instructions: str_of(obj, "instructions").unwrap_or_default().to_owned(),
    })
}
