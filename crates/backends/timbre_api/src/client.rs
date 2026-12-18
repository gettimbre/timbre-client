//! Core HTTP request building, auth header injection, CSRF-safe JSON content-type
//! enforcement, and response decoding for [`TimbreApiBackend`].

use crate::events::{classify_http_error, failures, invalid_response, log_events};
use http::Method;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;
use timbre_client_kernel::{
    AuthCredential, ClientFailure, Fallible, Level, LogValue, Logger, NoopLogger, PageQuery,
    RecoveryKind, is_valid_id,
};
use timbre_edge_http::{HttpClient, HttpRequest, HttpResponse};
use url::Url;

/// Response header naming the source a remote id actually plays from.
pub(crate) const PLAYBACK_SOURCE: &str = "x-timbre-playback-source";

/// Response header with the whole track's length on a `Timed` stream.
pub(crate) const STREAM_DURATION: &str = "x-timbre-duration-ms";

pub(crate) fn stream_duration_ms(raw: Option<&str>) -> Option<u64> {
    raw?.trim().parse().ok().filter(|ms| *ms > 0)
}

pub(crate) fn non_empty_header(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Default `X-Timbre-Client` label sent on outbound requests.
pub const DEFAULT_CLIENT_LABEL: &str = "timbre-client";
/// Generous body byte ceiling for direct audio range / transcode transfers (`256 MiB`).
pub const MAX_MEDIA_TRANSFER_BYTES: usize = 256 * 1024 * 1024;
/// Extended timeout for full audio / transcode transfers.
pub const MEDIA_TRANSFER_TIMEOUT: Duration = Duration::from_secs(120);
/// Bounded per-chunk timeout for single HTTP `Range` fetches during playback/seeking.
pub const RANGE_CHUNK_TIMEOUT: Duration = Duration::from_secs(15);

/// Configuration for [`TimbreApiBackend`].
#[derive(Clone)]
pub struct TimbreApiConfig {
    /// Base URL of the Timbre server (for example `"https://music.lan:4533"`).
    pub base_url: String,
    /// Active authentication credential.
    pub credential: AuthCredential,
    /// Client identifier sent in `X-Timbre-Client`.
    pub client_label: String,
    /// Structured telemetry sink.
    pub logger: Arc<dyn Logger>,
}

impl TimbreApiConfig {
    /// Build a config targeting `base_url` with `credential` and default label/logger.
    pub fn new(base_url: impl Into<String>, credential: AuthCredential) -> Self {
        Self {
            base_url: base_url.into(),
            credential,
            client_label: DEFAULT_CLIENT_LABEL.to_owned(),
            logger: Arc::new(NoopLogger),
        }
    }
}

/// Native Timbre `/api/v1` implementation of [`timbre_client_kernel::Backend`].
pub struct TimbreApiBackend {
    base_url: Url,
    http: Arc<HttpClient>,
    credential: RwLock<AuthCredential>,
    client_label: String,
    logger: Arc<dyn Logger>,
}

/// Per-request transfer overrides for [`TimbreApiBackend::send_raw`].
#[derive(Default)]
pub(crate) struct TransferOpts {
    pub(crate) timeout: Option<Duration>,
    pub(crate) max_body_bytes: Option<usize>,
    pub(crate) cancel: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
}

impl TimbreApiBackend {
    /// Construct a new native `/api/v1` backend over `http`.
    ///
    /// # Errors
    /// Returns `timbre_api.invalid_base_url` if `config.base_url` is not a valid `http`/`https` URL.
    pub fn new(http: Arc<HttpClient>, config: TimbreApiConfig) -> Fallible<Self> {
        let parsed = Url::parse(config.base_url.trim()).map_err(|err| {
            Box::new(
                ClientFailure::new(
                    failures::INVALID_BASE_URL,
                    RecoveryKind::Internal,
                    "Invalid Timbre server URL.",
                )
                .with_detail(err.to_string()),
            )
        })?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(Box::new(ClientFailure::new(
                failures::INVALID_BASE_URL,
                RecoveryKind::Internal,
                "Timbre server URL must use http or https and include a host.",
            )));
        }
        Ok(Self {
            base_url: parsed,
            http,
            credential: RwLock::new(config.credential),
            client_label: config.client_label,
            logger: config.logger,
        })
    }

    /// Replace the active credential (for example after device re-authentication).
    pub fn set_credential(&self, credential: AuthCredential) {
        *self
            .credential
            .write()
            .unwrap_or_else(PoisonError::into_inner) = credential;
    }

    /// Borrow the underlying [`HttpClient`].
    pub fn http(&self) -> &Arc<HttpClient> {
        &self.http
    }

    pub(crate) fn logger(&self) -> &dyn Logger {
        self.logger.as_ref()
    }

    /// Build a `/api/v1/...` URL appending `segments` with RFC 3986 path escaping.
    pub(crate) fn url(&self, segments: &[&str]) -> Fallible<Url> {
        for segment in segments {
            if !is_valid_id(segment) {
                return Err(Box::new(ClientFailure::new(
                    failures::REQUEST_REJECTED,
                    RecoveryKind::Internal,
                    "Invalid URL path segment.",
                )));
            }
        }
        let mut url = self.base_url.clone();
        url.set_query(None);
        url.set_fragment(None);
        {
            let mut path = url.path_segments_mut().map_err(|()| {
                Box::new(ClientFailure::new(
                    failures::INVALID_BASE_URL,
                    RecoveryKind::Internal,
                    "Base server URL cannot accept path segments.",
                ))
            })?;
            path.pop_if_empty();
            path.push("api");
            path.push("v1");
            for segment in segments {
                path.push(segment);
            }
        }
        Ok(url)
    }

    pub(crate) fn build_request(
        &self,
        method: Method,
        url: Url,
        extra_headers: Vec<(String, String)>,
        body: Vec<u8>,
        authenticated: bool,
        transfer: &TransferOpts,
    ) -> HttpRequest {
        let mut headers = Vec::with_capacity(extra_headers.len() + 4);
        headers.push(("X-Timbre-Client".to_owned(), self.client_label.clone()));

        if authenticated {
            headers.push(("X-Timbre-Capabilities".to_owned(), "entities=1".to_owned()));
            let cred = self
                .credential
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            match cred {
                AuthCredential::None => {}
                AuthCredential::ApiKey(secret) => {
                    headers.push(("X-Timbre-Key".to_owned(), secret.expose().to_owned()));
                }
                AuthCredential::Bearer(secret) => {
                    headers.push((
                        "Authorization".to_owned(),
                        format!("Bearer {}", secret.expose()),
                    ));
                }
            }
        }

        // Always attach Content-Type: application/json on POST/PUT/PATCH so
        // forward-auth CSRF enforcement accepts empty-body mutations too.
        let is_mutation = matches!(method, Method::POST | Method::PUT | Method::PATCH);
        let has_content_type = extra_headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
        if is_mutation && !has_content_type {
            headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
        headers.extend(extra_headers);

        HttpRequest {
            method,
            url,
            headers,
            body: body.into(),
            timeout: transfer.timeout,
            max_body_bytes: transfer.max_body_bytes,
        }
    }

    pub(crate) fn send_raw(
        &self,
        method: Method,
        url: Url,
        extra_headers: Vec<(String, String)>,
        body: Vec<u8>,
        authenticated: bool,
        transfer: TransferOpts,
    ) -> Fallible<HttpResponse> {
        let request =
            self.build_request(method, url, extra_headers, body, authenticated, &transfer);
        if let Some(cancel) = transfer.cancel {
            self.http.send_blocking_cancelable(request, cancel)
        } else {
            self.http.send_blocking(request)
        }
    }

    pub(crate) fn send_json<T: DeserializeOwned>(
        &self,
        method: Method,
        url: Url,
        body: Vec<u8>,
        authenticated: bool,
    ) -> Fallible<T> {
        let path = url.path().to_owned();
        let resp = self.send_raw(
            method,
            url,
            Vec::new(),
            body,
            authenticated,
            TransferOpts::default(),
        )?;
        if !(200..300).contains(&resp.status) {
            return Err(self.log_and_classify(&path, resp.status, &resp.body));
        }
        serde_json::from_slice(&resp.body).map_err(|err| invalid_response(err.to_string()))
    }

    pub(crate) fn send_empty(
        &self,
        method: Method,
        url: Url,
        body: Vec<u8>,
        authenticated: bool,
    ) -> Fallible {
        let path = url.path().to_owned();
        let resp = self.send_raw(
            method,
            url,
            Vec::new(),
            body,
            authenticated,
            TransferOpts::default(),
        )?;
        if !(200..300).contains(&resp.status) {
            return Err(self.log_and_classify(&path, resp.status, &resp.body));
        }
        Ok(())
    }

    pub(crate) fn log_and_classify(
        &self,
        path: &str,
        status: u16,
        body: &[u8],
    ) -> Box<ClientFailure> {
        self.log_failure(path, status, classify_http_error(status, body))
    }

    pub(crate) fn log_failure(
        &self,
        path: &str,
        status: u16,
        failure: Box<ClientFailure>,
    ) -> Box<ClientFailure> {
        if self.logger.enabled(Level::Warn, log_events::REQUEST_ERROR) {
            let server_code = failure.server_code.as_deref().unwrap_or("");
            self.logger.emit(
                Level::Warn,
                log_events::REQUEST_ERROR,
                &[
                    ("path", path.log_value()),
                    ("status", status.log_value()),
                    ("server_code", server_code.log_value()),
                    ("message", failure.public_message.as_str().log_value()),
                ],
            );
        }
        failure
    }
}

pub(crate) fn encode_json_body<T: Serialize>(value: &T) -> Fallible<Vec<u8>> {
    serde_json::to_vec(value).map_err(|err| invalid_response(err.to_string()))
}

pub(crate) fn push_page_query(url: &mut Url, page: &PageQuery) {
    let mut pairs = url.query_pairs_mut();
    if let Some(cursor) = page.cursor.as_deref() {
        pairs.append_pair("cursor", cursor);
    } else if let Some(offset) = page.offset {
        pairs.append_pair("offset", &offset.to_string());
    }
    if let Some(limit) = page.limit {
        pairs.append_pair("limit", &limit.to_string());
    }
}
