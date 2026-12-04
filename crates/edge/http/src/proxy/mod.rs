//! Environment proxy resolution (`HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY`) and
//! HTTP `CONNECT` tunneling for HTTPS targets.

mod auth;
#[cfg(test)]
mod tests;

use crate::events::failures;
use auth::{encode_base64, percent_decode_bytes};
use std::net::IpAddr;
use std::time::Duration;
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use url::Url;

const MAX_CONNECT_HEADER_BYTES: usize = 16 * 1024;

/// Proxy rules loaded from standard environment variables.
#[derive(Clone, Debug, Default)]
pub(crate) struct ProxyConfig {
    plain_http: Option<Url>,
    secure_https: Option<Url>,
    bypass_hosts: Vec<String>,
}

impl ProxyConfig {
    /// Load proxy settings from `HTTPS_PROXY`, `HTTP_PROXY`, and `NO_PROXY`.
    pub(crate) fn from_env() -> Self {
        let http = read_env_pair("HTTP_PROXY", "http_proxy");
        let https = read_env_pair("HTTPS_PROXY", "https_proxy");
        let no_proxy = read_env_pair("NO_PROXY", "no_proxy");
        Self::from_values(http.as_deref(), https.as_deref(), no_proxy.as_deref())
    }

    pub(crate) fn from_values(
        plain_proxy: Option<&str>,
        secure_proxy: Option<&str>,
        no_proxy: Option<&str>,
    ) -> Self {
        let plain_http = plain_proxy.and_then(parse_proxy_url);
        let secure_https = secure_proxy
            .and_then(parse_proxy_url)
            .or_else(|| plain_http.clone());
        let bypass_hosts = no_proxy.map_or_default(|raw| {
            raw.split(',')
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .map(str::to_ascii_lowercase)
                .collect()
        });
        Self {
            plain_http,
            secure_https,
            bypass_hosts,
        }
    }

    /// Return the proxy URL to route `(scheme, host, port)` through, or `None` for direct dial.
    ///
    /// # Errors
    /// Rejects proxy URLs whose scheme is not `"http"` so `https://` or `socks5://`
    /// proxies are never silently downgraded to plaintext TCP.
    pub(crate) fn proxy_for(
        &self,
        is_https: bool,
        host: &str,
        port: u16,
    ) -> Fallible<Option<&Url>> {
        if self.is_bypassed(host, port) {
            return Ok(None);
        }
        let selected = if is_https {
            self.secure_https.as_ref()
        } else {
            self.plain_http.as_ref()
        };
        if let Some(proxy) = selected {
            validate_proxy_scheme(proxy)?;
            return Ok(Some(proxy));
        }
        Ok(None)
    }

    pub(crate) fn is_bypassed(&self, host: &str, port: u16) -> bool {
        let lower_host = host.trim_matches(['[', ']']).to_ascii_lowercase();
        let target_ip = lower_host.parse::<IpAddr>().ok();
        for rule in &self.bypass_hosts {
            if rule == "*" {
                return true;
            }
            if rule.contains('/') {
                if let Some(ip) = target_ip
                    && matches_cidr(ip, rule)
                {
                    return true;
                }
                continue;
            }
            let Some((rule_host, rule_port)) = split_rule_host_port(rule) else {
                continue;
            };
            if let Some(expected_port) = rule_port
                && expected_port != port
            {
                continue;
            }
            let clean_rule = rule_host.trim_start_matches('.');
            if clean_rule.is_empty() {
                continue;
            }
            if lower_host == clean_rule {
                return true;
            }
            if lower_host.len() > clean_rule.len()
                && lower_host.ends_with(clean_rule)
                && lower_host
                    .as_bytes()
                    .get(lower_host.len() - clean_rule.len() - 1)
                    == Some(&b'.')
            {
                return true;
            }
        }
        false
    }
}

fn validate_proxy_scheme(proxy: &Url) -> Fallible {
    if proxy.scheme() != "http" {
        return Err(Box::new(
            ClientFailure::new(
                failures::PROXY_FAILED,
                RecoveryKind::ServerUnreachable,
                "Unsupported proxy URL scheme; only http:// proxies are supported.",
            )
            .with_detail(format!("scheme={}", proxy.scheme())),
        ));
    }
    Ok(())
}

fn matches_cidr(target: IpAddr, rule: &str) -> bool {
    let Some((net_str, prefix_str)) = rule.split_once('/') else {
        return false;
    };
    let Ok(net_ip) = net_str.trim_matches(['[', ']']).parse::<IpAddr>() else {
        return false;
    };
    let Ok(prefix) = prefix_str.parse::<u8>() else {
        return false;
    };
    match (target, net_ip) {
        (IpAddr::V4(t), IpAddr::V4(n)) if prefix <= 32 => {
            let mask = if prefix == 0 {
                0u32
            } else {
                u32::MAX << (32 - prefix)
            };
            (u32::from(t) & mask) == (u32::from(n) & mask)
        }
        (IpAddr::V6(t), IpAddr::V6(n)) if prefix <= 128 => {
            let mask = if prefix == 0 {
                0u128
            } else {
                u128::MAX << (128 - prefix)
            };
            (u128::from(t) & mask) == (u128::from(n) & mask)
        }
        _ => false,
    }
}

fn split_rule_host_port(rule: &str) -> Option<(&str, Option<u16>)> {
    if let Some(rest) = rule.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        if after.is_empty() {
            return Some((host, None));
        }
        let port_str = after.strip_prefix(':')?;
        let port = port_str.parse::<u16>().ok()?;
        return Some((host, Some(port)));
    }
    if rule.parse::<std::net::Ipv6Addr>().is_ok() {
        return Some((rule, None));
    }
    if let Some((host, port_str)) = rule.rsplit_once(':') {
        if host.contains(':') {
            return None;
        }
        let port = port_str.parse::<u16>().ok()?;
        return Some((host, Some(port)));
    }
    Some((rule, None))
}

fn read_env_pair(upper: &str, lower: &str) -> Option<String> {
    std::env::var(lower)
        .ok()
        .filter(|val| !val.trim().is_empty())
        .or_else(|| {
            std::env::var(upper)
                .ok()
                .filter(|val| !val.trim().is_empty())
        })
}

fn parse_proxy_url(raw: &str) -> Option<Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") {
        Url::parse(trimmed).ok()
    } else {
        Url::parse(&format!("http://{trimmed}")).ok()
    }
}

/// Dial TCP to `proxy` and issue an HTTP `CONNECT target_host:target_port` tunnel.
pub(crate) async fn connect_via_http_tunnel(
    proxy: &Url,
    target_host: &str,
    target_port: u16,
    connect_timeout: Duration,
) -> Fallible<TcpStream> {
    validate_proxy_scheme(proxy)?;
    let proxy_host = proxy.host_str().ok_or_else(|| {
        Box::new(ClientFailure::new(
            failures::PROXY_FAILED,
            RecoveryKind::ServerUnreachable,
            "Configured HTTP proxy URL has no host.",
        ))
    })?;
    let proxy_port = proxy.port_or_known_default().unwrap_or(8080);
    let addr = format_socket_addr(proxy_host, proxy_port);
    let mut stream = tokio::time::timeout(connect_timeout, TcpStream::connect(&addr))
        .await
        .map_err(|_| {
            Box::new(ClientFailure::new(
                failures::REQUEST_TIMEOUT,
                RecoveryKind::ServerUnreachable,
                "Timed out connecting to HTTP proxy.",
            ))
        })?
        .map_err(|err| {
            Box::new(
                ClientFailure::new(
                    failures::PROXY_FAILED,
                    RecoveryKind::ServerUnreachable,
                    "Failed to connect to HTTP proxy.",
                )
                .with_detail(err.to_string()),
            )
        })?;
    let _ = stream.set_nodelay(true);

    let req = build_connect_request(proxy, target_host, target_port);

    tokio::time::timeout(connect_timeout, async {
        stream.write_all(req.as_bytes()).await?;
        let mut buf = Vec::with_capacity(256);
        let mut byte = [0u8; 1];
        while buf.len() < MAX_CONNECT_HEADER_BYTES {
            let n = stream.read(&mut byte).await?;
            if n == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "proxy closed before finishing CONNECT response",
                ));
            }
            if let Some(&b) = byte.first() {
                buf.push(b);
            }
            if buf.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        if !buf.ends_with(b"\r\n\r\n") {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "proxy CONNECT response exceeded 16 KiB header limit",
            ));
        }
        let header_text = String::from_utf8_lossy(&buf);
        let status_line = header_text.lines().next().unwrap_or("");
        if !status_line.starts_with("HTTP/1.") {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "proxy CONNECT returned a non-HTTP/1.x status line",
            ));
        }
        let status_code = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        if status_code != 200 {
            return Err(std::io::Error::other(format!(
                "proxy CONNECT rejected with status {status_code}"
            )));
        }
        Ok(())
    })
    .await
    .map_err(|_| {
        Box::new(ClientFailure::new(
            failures::REQUEST_TIMEOUT,
            RecoveryKind::ServerUnreachable,
            "Timed out establishing proxy CONNECT tunnel.",
        ))
    })?
    .map_err(|err| {
        Box::new(
            ClientFailure::new(
                failures::PROXY_FAILED,
                RecoveryKind::ServerUnreachable,
                "HTTP proxy refused CONNECT tunnel.",
            )
            .with_detail(err.to_string()),
        )
    })?;

    Ok(stream)
}

pub(crate) fn build_connect_request(proxy: &Url, target_host: &str, target_port: u16) -> String {
    let authority = format_socket_addr(target_host, target_port);
    let mut req = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if !proxy.username().is_empty() || proxy.password().is_some() {
        let mut raw_creds = percent_decode_bytes(proxy.username());
        raw_creds.push(b':');
        if let Some(pw) = proxy.password() {
            raw_creds.extend_from_slice(&percent_decode_bytes(pw));
        }
        let encoded = encode_base64(&raw_creds);
        req.push_str("Proxy-Authorization: Basic ");
        req.push_str(&encoded);
        req.push_str("\r\n");
    }
    req.push_str("\r\n");
    req
}

pub(crate) fn format_socket_addr(host: &str, port: u16) -> String {
    let clean = host.trim_matches(['[', ']']);
    if clean.contains(':') {
        format!("[{clean}]:{port}")
    } else {
        format!("{clean}:{port}")
    }
}
