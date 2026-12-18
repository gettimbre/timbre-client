//! Pure matching of captured cookies and request headers against a
//! provider's [`BrowserSessionHint`].

use serde_json::{Map, Value};
use std::fmt;
use timbre_client_kernel::{BrowserSessionHint, CaptureKind, REDACTED, Secret};

/// One cookie as the `DevTools` `Storage.getCookies` call reports it.
#[derive(Clone, PartialEq, Eq)]
pub struct Cookie {
    /// Cookie name.
    pub name: String,
    /// Cookie value.
    pub value: String,
    /// Cookie domain attribute (`.example.com` or a host).
    pub domain: String,
}

impl fmt::Debug for Cookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cookie")
            .field("name", &self.name)
            .field("value", &REDACTED)
            .field("domain", &self.domain)
            .finish()
    }
}

/// Whether `raw` may be handed to the browser command line: an `https` URL
/// with a host, no userinfo, and no whitespace or control characters (the
/// URL parser would strip some of those before they could be checked).
pub fn is_safe_login_url(raw: &str) -> bool {
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    url::Url::parse(raw).is_ok_and(|u| {
        u.scheme() == "https"
            && u.host_str().is_some_and(|h| !h.is_empty())
            && u.username().is_empty()
            && u.password().is_none()
    })
}

fn host(raw: &str) -> String {
    raw.trim().trim_start_matches('.').to_ascii_lowercase()
}

// Second-level labels that registries hand out under country codes, as in
// `co.uk` or `com.au`. Without a public suffix list this covers the common
// ones; anything shorter than two labels is refused outright.
const REGISTRY_LABELS: &[&str] = &[
    "ac", "co", "com", "edu", "gob", "go", "gov", "ltd", "mil", "ne", "net", "nhs", "nic", "or",
    "org", "plc", "sch",
];

/// Whether a provider's hint domain names one site: two or more non-empty
/// labels and not a registry suffix such as `co.uk`. A hint for `com` would
/// otherwise collect every `.com` cookie the login window gathered.
pub fn is_scoped_cookie_domain(raw: &str) -> bool {
    let h = host(raw);
    let labels: Vec<&str> = h.split('.').collect();
    if labels.len() < 2 || labels.iter().any(|l| l.is_empty()) {
        return false;
    }
    match labels.as_slice() {
        [second, tld] => {
            !(tld.len() == 2
                && tld.chars().all(|c| c.is_ascii_alphabetic())
                && REGISTRY_LABELS.contains(second))
        }
        _ => true,
    }
}

/// Whether a cookie set for `cookie_domain` is sent to `hint_domain` or one of
/// its subdomains. A hint domain that [`is_scoped_cookie_domain`] refuses
/// matches nothing.
pub fn domain_matches(cookie_domain: &str, hint_domain: &str) -> bool {
    let c = host(cookie_domain);
    let h = host(hint_domain);
    if c.is_empty() || !is_scoped_cookie_domain(&h) {
        return false;
    }
    c == h || c.ends_with(&format!(".{h}")) || h.ends_with(&format!(".{c}"))
}

/// Other names a site uses for the cookie `name`.
fn cookie_aliases(name: &str) -> &'static [&'static str] {
    match name {
        "media-user-token" => &["music-user-token"],
        _ => &[],
    }
}

fn find_named<'a>(cookies: &[&'a Cookie], name: &str) -> Option<&'a Cookie> {
    let by_name = |wanted: &str| cookies.iter().copied().find(|c| c.name == wanted);
    by_name(name).or_else(|| cookie_aliases(name).iter().find_map(|alias| by_name(alias)))
}

/// Captured secret for cookie-based hints, once the login produced it.
///
/// `CookieValue` yields the bare value of the first named cookie that is set,
/// never `name=value`; providers read the same text from a manual paste.
///
/// `CookieHeader` without `cookie_names` never matches here: there is no
/// signal that login finished, so the caller keeps [`cookie_header`] and uses
/// it when the user closes the window.
pub fn evaluate_cookies(hint: &BrowserSessionHint, cookies: &[Cookie]) -> Option<Secret<String>> {
    let scoped: Vec<&Cookie> = cookies
        .iter()
        .filter(|c| !c.value.is_empty() && domain_matches(&c.domain, &hint.cookie_domain))
        .collect();
    match hint.capture_kind {
        CaptureKind::CookieValue => hint
            .cookie_names
            .iter()
            .find_map(|name| find_named(&scoped, name))
            .map(|c| Secret::new(c.value.clone())),
        CaptureKind::CookieHeader => {
            if hint.cookie_names.is_empty()
                || !hint
                    .cookie_names
                    .iter()
                    .all(|name| find_named(&scoped, name).is_some())
            {
                return None;
            }
            cookie_header(&scoped)
        }
        CaptureKind::NetworkHeader => None,
    }
}

/// `name=value; ...` for every cookie in scope, deduplicated by name.
pub fn cookie_header(cookies: &[&Cookie]) -> Option<Secret<String>> {
    let mut seen: Vec<&str> = Vec::new();
    let mut parts = Vec::new();
    for c in cookies {
        if seen.contains(&c.name.as_str()) {
            continue;
        }
        seen.push(&c.name);
        parts.push(format!("{}={}", c.name, c.value));
    }
    (!parts.is_empty()).then(|| Secret::new(parts.join("; ")))
}

/// Cookies in scope of `hint` as a `Cookie` header, for the close-window fallback.
pub fn scoped_cookie_header(
    hint: &BrowserSessionHint,
    cookies: &[Cookie],
) -> Option<Secret<String>> {
    let scoped: Vec<&Cookie> = cookies
        .iter()
        .filter(|c| !c.value.is_empty() && domain_matches(&c.domain, &hint.cookie_domain))
        .collect();
    cookie_header(&scoped)
}

/// Header value for a `NetworkHeader` hint when `url` is under `url_prefix`.
pub fn match_header(
    hint: &BrowserSessionHint,
    url: &str,
    headers: &Map<String, Value>,
) -> Option<Secret<String>> {
    if hint.capture_kind != CaptureKind::NetworkHeader {
        return None;
    }
    let prefix = hint.url_prefix.as_deref()?;
    let wanted = hint.header_name.as_deref()?;
    if !url.starts_with(prefix) {
        return None;
    }
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
        .and_then(|(_, v)| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| Secret::new(v.to_owned()))
}

/// Parse the `cookies` array of a `Storage.getCookies` result.
pub fn parse_cookies(result: &Value) -> Vec<Cookie> {
    result
        .get("cookies")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |items| {
            items
                .iter()
                .filter_map(|c| {
                    Some(Cookie {
                        name: c.get("name")?.as_str()?.to_owned(),
                        value: c.get("value")?.as_str()?.to_owned(),
                        domain: c.get("domain")?.as_str()?.to_owned(),
                    })
                })
                .collect()
        })
}
