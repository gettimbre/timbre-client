//! Hyper request construction, capped response body collection, and header redaction.

use super::HttpRequest;
use crate::events::failures;
use crate::proxy::format_socket_addr;
use bytes::Bytes;
use http::{HeaderName, HeaderValue, Request, Uri};
use http_body_util::{BodyExt, Full};
use timbre_client_kernel::{ClientFailure, Fallible, REDACTED, RecoveryKind};

pub(super) fn build_hyper_request(
    req: &HttpRequest,
    host: &str,
    port: u16,
    is_https: bool,
    absolute_uri: bool,
) -> Fallible<Request<Full<Bytes>>> {
    let uri_str = if absolute_uri {
        req.url.as_str().to_owned()
    } else {
        match req.url.query() {
            Some(q) => format!("{}?{q}", req.url.path()),
            None => req.url.path().to_owned(),
        }
    };
    let uri: Uri = uri_str.parse().map_err(|err: http::uri::InvalidUri| {
        Box::new(
            ClientFailure::new(
                failures::INVALID_URL,
                RecoveryKind::Internal,
                "Invalid HTTP request URI.",
            )
            .with_detail(err.to_string()),
        )
    })?;

    let mut builder = Request::builder().method(req.method.clone()).uri(uri);
    let default_port = if is_https { 443 } else { 80 };
    let host_header = if port == default_port {
        host.to_owned()
    } else {
        format_socket_addr(host, port)
    };
    builder = builder.header(http::header::HOST, host_header);

    for (name, value) in &req.headers {
        let header_name = HeaderName::from_bytes(name.as_bytes()).map_err(|err| {
            Box::new(
                ClientFailure::new(
                    failures::PROTOCOL_ERROR,
                    RecoveryKind::Internal,
                    "Invalid outbound HTTP header name.",
                )
                .with_detail(err.to_string()),
            )
        })?;
        let mut header_val = HeaderValue::from_str(value).map_err(|err| {
            Box::new(
                ClientFailure::new(
                    failures::PROTOCOL_ERROR,
                    RecoveryKind::Internal,
                    "Invalid outbound HTTP header value.",
                )
                .with_detail(err.to_string()),
            )
        })?;
        if is_sensitive_header(name) {
            header_val.set_sensitive(true);
        }
        builder = builder.header(header_name, header_val);
    }

    builder.body(Full::new(req.body.clone())).map_err(|err| {
        Box::new(
            ClientFailure::new(
                failures::PROTOCOL_ERROR,
                RecoveryKind::Internal,
                "Failed to construct HTTP request.",
            )
            .with_detail(err.to_string()),
        )
    })
}

pub(super) async fn collect_capped_body(
    mut body: hyper::body::Incoming,
    max_bytes: usize,
) -> Fallible<Bytes> {
    let mut buf = Vec::new();
    while let Some(frame_res) = body.frame().await {
        let frame = frame_res.map_err(|err| map_hyper_err(&err))?;
        if let Some(chunk) = frame.data_ref() {
            let next_len = buf.len().saturating_add(chunk.len());
            if next_len > max_bytes {
                return Err(Box::new(ClientFailure::new(
                    failures::BODY_TOO_LARGE,
                    RecoveryKind::Internal,
                    "Server response exceeded the client size limit.",
                )));
            }
            buf.extend_from_slice(chunk);
        }
    }
    Ok(Bytes::from(buf))
}

pub(super) fn map_hyper_err(err: &hyper::Error) -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            failures::CONNECT_FAILED,
            RecoveryKind::ServerUnreachable,
            "HTTP connection failed while communicating with the server.",
        )
        .with_detail(err.to_string()),
    )
}

/// Returns `true` when `header_name` carries credentials and must be redacted in logs.
pub fn is_sensitive_header(header_name: &str) -> bool {
    header_name.eq_ignore_ascii_case("authorization")
        || header_name.eq_ignore_ascii_case("x-timbre-key")
        || header_name.eq_ignore_ascii_case("proxy-authorization")
        || header_name.eq_ignore_ascii_case("cookie")
        || header_name.eq_ignore_ascii_case("set-cookie")
}

/// Return a log-safe view of `headers` with all credential values replaced by `"***"`.
pub fn redact_headers_for_log(headers: &[(String, String)]) -> Vec<(&str, &str)> {
    headers
        .iter()
        .map(|(name, value)| {
            let safe = if is_sensitive_header(name) {
                REDACTED
            } else {
                value.as_str()
            };
            (name.as_str(), safe)
        })
        .collect()
}
