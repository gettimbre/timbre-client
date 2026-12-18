//! Optional telemetry endpoint next to the connected server.

use crate::events::failures;
use http::Method;
use std::time::Duration;
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};
use timbre_edge_http::{HttpClient, HttpRequest};
use url::Url;

/// Environment variable naming a report endpoint besides the server.
pub const TELEMETRY_URL_ENV: &str = "TIMBRE_TELEMETRY_URL";
const TIMEOUT: Duration = Duration::from_secs(15);

/// The configured endpoint, if any.
#[must_use]
pub fn telemetry_url() -> Option<String> {
    std::env::var(TELEMETRY_URL_ENV)
        .ok()
        .map(|raw| raw.trim().to_owned())
        .filter(|raw| !raw.is_empty())
}

fn parse_endpoint(raw: &str) -> Fallible<Url> {
    Url::parse(raw)
        .ok()
        .filter(|url| url.scheme() == "https" && url.host_str().is_some())
        .ok_or_else(|| {
            Box::new(ClientFailure::new(
                failures::BAD_TELEMETRY_URL,
                RecoveryKind::Internal,
                "The telemetry address must be an https URL.",
            ))
        })
}

/// `POST` a redacted report body to `endpoint`, without any credential.
///
/// # Errors
/// Returns a network failure, or `diagnostics.*` for a bad address or a refusal.
pub fn post_report(http: &HttpClient, endpoint: &str, body: String) -> Fallible {
    let response = http.send_blocking(HttpRequest {
        method: Method::POST,
        url: parse_endpoint(endpoint)?,
        headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
        body: body.into_bytes().into(),
        timeout: Some(TIMEOUT),
        max_body_bytes: None,
    })?;
    if (200..300).contains(&response.status) {
        return Ok(());
    }
    Err(Box::new(
        ClientFailure::new(
            failures::REPORT_REFUSED,
            RecoveryKind::Internal,
            "The telemetry endpoint refused the report.",
        )
        .with_http_status(response.status),
    ))
}

#[cfg(test)]
mod tests {
    use super::parse_endpoint;

    #[test]
    fn only_https_endpoints_are_accepted() {
        assert!(parse_endpoint("https://t.example/reports").is_ok());
        for bad in ["http://t.example/x", "file:///etc/passwd", "nonsense", ""] {
            assert!(parse_endpoint(bad).is_err(), "{bad}");
        }
    }
}
