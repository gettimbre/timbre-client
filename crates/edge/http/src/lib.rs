//! Tier-1 HTTP/1.1 + HTTP/2 client with post-quantum TLS (`aws-lc-rs`),
//! OS certificate verification, LAN TOFU pinning, OS proxy support,
//! `Content-Range` parsing, and bounded singleflight artwork fetching.

pub mod art_limiter;
pub mod client;
pub mod content_range;
mod events;
mod proxy;
pub mod tls;
mod tls_policy;

pub use art_limiter::{ArtFetchLimiter, ArtKey, DEFAULT_MAX_CONCURRENT_ART};
pub use client::{
    DEFAULT_CONNECT_TIMEOUT, DEFAULT_H2_KEEPALIVE_INTERVAL, DEFAULT_H2_KEEPALIVE_TIMEOUT,
    DEFAULT_MAX_BODY_BYTES, DEFAULT_REQUEST_TIMEOUT, DEFAULT_STREAM_IDLE_TIMEOUT, HttpClient,
    HttpClientConfig, HttpRequest, HttpResponse, StreamConsumer, StreamResponse,
    is_sensitive_header, redact_headers_for_log,
};
pub use content_range::parse_content_range;
pub use events::{failures, log_events};
pub use tls::{canonical_host_port, normalize_hex_pin, sha256_hex};
pub use tls_policy::TlsProfile;
