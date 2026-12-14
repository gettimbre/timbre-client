//! One request per hop. Redirects are followed here, never by the HTTP
//! client, so every hop is checked against the policy before it is sent.

use crate::events::failures;
use crate::policy::{self, MAX_REDIRECTS};
use bytes::Bytes;
use http::Method;
use std::time::Duration;
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};
use timbre_edge_http::{HttpClient, HttpRequest, HttpResponse};
use url::Url;

/// Sends exactly one HTTP request without following redirects.
pub trait UpdateTransport: Send + Sync {
    /// Send `request` and return the raw answer.
    ///
    /// # Errors
    /// Returns a network or TLS failure.
    fn send(&self, request: HttpRequest) -> Fallible<HttpResponse>;
}

impl UpdateTransport for HttpClient {
    fn send(&self, request: HttpRequest) -> Fallible<HttpResponse> {
        self.send_blocking(request)
    }
}

/// Limits for one logical fetch.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub(crate) max_bytes: usize,
    pub(crate) timeout: Duration,
}

pub(crate) const fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

pub(crate) fn bad_response(detail: impl Into<String>) -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            failures::BAD_RESPONSE,
            RecoveryKind::ServerUnreachable,
            "GitHub did not return a usable answer.",
        )
        .with_detail(detail.into()),
    )
}

fn request(method: Method, url: Url, extra: &[(String, String)], limits: Limits) -> HttpRequest {
    let mut headers = vec![("User-Agent".to_owned(), policy::user_agent())];
    headers.extend(extra.iter().cloned());
    HttpRequest {
        method,
        url,
        headers,
        body: Bytes::new(),
        timeout: Some(limits.timeout),
        max_body_bytes: Some(limits.max_bytes),
    }
}

/// The location a redirect answer points to, resolved against `base` and
/// checked against the policy.
pub(crate) fn redirect_target(base: &Url, response: &HttpResponse) -> Fallible<Url> {
    let location = response
        .header("location")
        .ok_or_else(|| bad_response("redirect without Location"))?;
    let next = base
        .join(location)
        .map_err(|err| bad_response(format!("redirect target: {err}")))?;
    policy::check_url(&next)?;
    Ok(next)
}

/// `GET` (or `HEAD`) `start`, following at most [`MAX_REDIRECTS`] redirects
/// with the policy applied to every hop.
///
/// # Errors
/// Returns `update.url_refused` for a refused hop or too many redirects, or
/// the transport failure.
pub(crate) fn fetch(
    transport: &dyn UpdateTransport,
    method: &Method,
    start: Url,
    extra: &[(String, String)],
    limits: Limits,
) -> Fallible<HttpResponse> {
    let mut url = start;
    policy::check_url(&url)?;
    for _hop in 0..=MAX_REDIRECTS {
        let response = transport.send(request(method.clone(), url.clone(), extra, limits))?;
        if !is_redirect(response.status) {
            return Ok(response);
        }
        url = redirect_target(&url, &response)?;
    }
    Err(Box::new(
        ClientFailure::new(
            failures::URL_REFUSED,
            RecoveryKind::Internal,
            "The update source redirected too many times.",
        )
        .with_detail(format!("more than {MAX_REDIRECTS} redirects")),
    ))
}

/// Send one `HEAD` to `url` and return its checked redirect target.
///
/// # Errors
/// Returns `update.bad_response` when the answer is not a redirect, or
/// `update.url_refused` when the target fails the policy.
pub(crate) fn head_redirect(
    transport: &dyn UpdateTransport,
    url: &Url,
    limits: Limits,
) -> Fallible<Url> {
    policy::check_url(url)?;
    let response = transport.send(request(Method::HEAD, url.clone(), &[], limits))?;
    if !is_redirect(response.status) {
        return Err(bad_response(format!("status {}", response.status)));
    }
    redirect_target(url, &response)
}
