//! Pure matching of captured cookies and request headers against a
//! provider's [`BrowserSessionHint`].

use serde_json::{Map, Value};
use timbre_client_kernel::{BrowserSessionHint, CaptureKind};

/// One cookie as the `DevTools` `Storage.getCookies` call reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cookie {
    /// Cookie name.
    pub name: String,
    /// Cookie value.
    pub value: String,
    /// Cookie domain attribute (`.example.com` or a host).
    pub domain: String,
}

fn host(raw: &str) -> String {
    raw.trim().trim_start_matches('.').to_ascii_lowercase()
}

/// Whether a cookie set for `cookie_domain` is sent to `hint_domain` or one of
/// its subdomains.
pub fn domain_matches(cookie_domain: &str, hint_domain: &str) -> bool {
    let c = host(cookie_domain);
    let h = host(hint_domain);
    if c.is_empty() || h.is_empty() {
        return false;
    }
    c == h || c.ends_with(&format!(".{h}")) || h.ends_with(&format!(".{c}"))
}

/// Captured secret for cookie-based hints, once the login produced it.
///
/// `CookieHeader` without `cookie_names` never matches here: there is no
/// signal that login finished, so the caller keeps [`cookie_header`] and uses
/// it when the user closes the window.
pub fn evaluate_cookies(hint: &BrowserSessionHint, cookies: &[Cookie]) -> Option<String> {
    let scoped: Vec<&Cookie> = cookies
        .iter()
        .filter(|c| !c.value.is_empty() && domain_matches(&c.domain, &hint.cookie_domain))
        .collect();
    match hint.capture_kind {
        CaptureKind::CookieValue => hint.cookie_names.iter().find_map(|name| {
            scoped
                .iter()
                .find(|c| &c.name == name)
                .map(|c| c.value.clone())
        }),
        CaptureKind::CookieHeader => {
            if hint.cookie_names.is_empty()
                || !hint
                    .cookie_names
                    .iter()
                    .all(|name| scoped.iter().any(|c| &c.name == name))
            {
                return None;
            }
            cookie_header(&scoped)
        }
        CaptureKind::NetworkHeader => None,
    }
}

/// `name=value; ...` for every cookie in scope, deduplicated by name.
pub fn cookie_header(cookies: &[&Cookie]) -> Option<String> {
    let mut seen: Vec<&str> = Vec::new();
    let mut parts = Vec::new();
    for c in cookies {
        if seen.contains(&c.name.as_str()) {
            continue;
        }
        seen.push(&c.name);
        parts.push(format!("{}={}", c.name, c.value));
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// Cookies in scope of `hint` as a `Cookie` header, for the close-window fallback.
pub fn scoped_cookie_header(hint: &BrowserSessionHint, cookies: &[Cookie]) -> Option<String> {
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
) -> Option<String> {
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
        .map(str::to_owned)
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
