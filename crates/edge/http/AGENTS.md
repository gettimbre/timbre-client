# timbre-edge-http

## Purpose

Tier-1 HTTP/1.1 + HTTP/2 client transport with post-quantum TLS 1.3
(`rustls` + `aws-lc-rs`), OS certificate verification (`rustls-platform-verifier`),
LAN TOFU SHA-256 pinning, OS proxy (`HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY`) with
`CONNECT` tunneling, HTTP/2 `PING` keepalive and connection pool reset,
`Content-Range` parsing, and singleflight bounded artwork concurrency limiting.

## Dependencies

- `timbre-client-kernel`
- External crates listed in `deps.allow`: `tokio`, `hyper`, `hyper-util`,
  `http`, `http-body-util`, `bytes`, `rustls` (`aws-lc-rs`), `tokio-rustls`,
  `rustls-pki-types`, `rustls-platform-verifier`, `sha2`, `url` (plus `rcgen`
  in `dev-dependencies` for local self-signed TLS tests).

## Invariants

- TLS always constructs `rustls::ClientConfig` with an explicit
  `aws_lc_rs::default_provider()`, preserving `X25519MLKEM768` across CPUs.
- `TlsProfile::TimbreServer` (the default) offers TLS 1.3 with
  `X25519MLKEM768` as the only group. `TlsProfile::PublicWeb`, used only by
  the self-update client for the GitHub release hosts, stays TLS 1.3 and
  offers `X25519MLKEM768` first but also `X25519` and `secp256r1`, and
  verifies certificates against the compiled-in `webpki-roots` set instead
  of the OS store.
- `verify_tls12_signature` and `verify_tls13_signature` always enforce full
  cryptographic signature verification; TOFU pinning never bypasses handshake
  signatures and only accepts leaf certificates whose SHA-256 digest matches
  a stored pin in constant time.
- `authorization`, `x-timbre-key`, `proxy-authorization`, and `cookie` header
  values are never written to logs.
- Artwork requests share singleflight deduplication per `(ServerId, ArtId, size_px)`
  and cap concurrent in-flight fetches (default 12).
- Every `FailureCode` and `LogEvent` constant carries the `http.` prefix.

## Failures

- `http.invalid_url`: malformed target or proxy URL.
- `http.connect_failed`: TCP dial or transport connection failure.
- `http.request_timeout`: connect or request deadline elapsed.
- `http.tls_pin_mismatch`: untrusted self-signed certificate or rotated pin (`RecoveryKind::TlsPinMismatch` with `TlsMismatch`).
- `http.tls_failed`: TLS handshake or protocol error without a recoverable pin mismatch.
- `http.proxy_failed`: HTTP proxy `CONNECT` tunnel refused or failed.
- `http.body_too_large`: response payload exceeded the configured byte ceiling.
- `http.protocol_error`: malformed HTTP response or framing error.
- `http.range_invalid`: malformed `Content-Range` header.
- `http.cancelled`: the caller cancelled an in-flight request.
- `http.runtime_failed`: internal Tokio executor initialization or dispatch failed.
