//! Managed local-server configuration rendering, plugin SHA-256 pinning, and
//! stdout parsers for `timbre serve` / `timbre device` commands.

use crate::events::failures;
use std::fmt::Write as _;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};
use timbre_edge_http::sha256_hex;

/// Stable profile identifier for the managed local sidecar server.
pub const LOCAL_SERVER_ID: &str = "local";
/// Human-friendly display label for the managed local sidecar server.
pub const LOCAL_SERVER_NAME: &str = "Local (This Device)";
/// Local admin account provisioned inside the isolated sidecar database.
pub const LOCAL_USER: &str = "local";
/// Device label issued for desktop access to the local sidecar.
pub const LOCAL_DEVICE_LABEL: &str = "desktop";

/// One discovered provider binary and its verified SHA-256 digest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginEntry {
    /// Provider identifier extracted from `provider-<id>[.exe]`.
    pub id: String,
    /// Absolute path to the executable binary.
    pub binary: PathBuf,
    /// Lowercase hex SHA-256 digest of the executable.
    pub sha256: String,
}

/// Extract a valid provider id from a plugin filename such as `provider-spotify`
/// or `provider-yandex.exe`.
pub fn plugin_id_from_file_name(file_name: &str) -> Option<String> {
    let stripped = file_name.strip_prefix("provider-")?;
    let id = stripped.strip_suffix(".exe").unwrap_or(stripped);
    if id.is_empty()
        || id.len() > 32
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return None;
    }
    Some(id.to_owned())
}

/// Scan `plugins_dir` for `provider-<id>[.exe]` regular files and compute each
/// binary's SHA-256 pin, sorted by provider id.
///
/// # Errors
/// Returns `local_server.io` if reading a discovered plugin fails.
pub fn discover_plugins(plugins_dir: &Path) -> Fallible<Vec<PluginEntry>> {
    if !plugins_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    let dir = fs::read_dir(plugins_dir).map_err(|err| io_err("read plugins dir", &err))?;
    for entry in dir {
        let entry = entry.map_err(|err| io_err("read plugin entry", &err))?;
        let path = entry.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => meta,
            _ => continue,
        };
        let _ = meta;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(id) = plugin_id_from_file_name(&name) else {
            continue;
        };
        let bytes = fs::read(&path).map_err(|err| io_err("hash plugin binary", &err))?;
        entries.push(PluginEntry {
            id,
            binary: path,
            sha256: sha256_hex(&bytes),
        });
    }
    entries.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(entries)
}

/// Render a minimal, deterministic `timbre.toml` for loopback sidecar operation.
pub fn render_toml(data_dir: &Path, plugins: &[PluginEntry]) -> String {
    let mut out = String::from("# Managed by Timbre Desktop local mode.\n\n[server]\n");
    let _ = writeln!(
        out,
        "data_dir = {}",
        toml_string(&data_dir.to_string_lossy())
    );
    out.push_str(
        "\n[http]\nlisten = [\"127.0.0.1:0\"]\n\n[tls]\nenabled = false\n\n\
         [library]\nenrich_lyrics = true\nenrich_lyrics_netease = true\n",
    );
    for plugin in plugins {
        let _ = writeln!(out, "\n[providers.plugins.{}]", plugin.id);
        let _ = writeln!(
            out,
            "binary = {}",
            toml_string(&plugin.binary.to_string_lossy())
        );
        let _ = writeln!(out, "sha256 = {}", toml_string(&plugin.sha256));
    }
    out
}

/// Escape `value` as a TOML basic string.
pub fn toml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Write `bytes` atomically to `path` with private permissions on Unix.
///
/// # Errors
/// Returns `local_server.io` on directory creation, write, chmod, or rename failure.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8], executable: bool) -> Fallible {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| io_err("create parent dir", &err))?;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    fs::write(&tmp, bytes).map_err(|err| io_err("write temp file", &err))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if executable { 0o700 } else { 0o600 };
        fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))
            .map_err(|err| io_err("set file permissions", &err))?;
    }
    #[cfg(not(unix))]
    let _ = executable;
    #[cfg(windows)]
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(io_err("install file", &err));
    }
    Ok(())
}

/// Ensure a private directory exists (`0o700` on Unix).
///
/// # Errors
/// Returns `local_server.io` if creating or tightening the directory fails.
pub(crate) fn ensure_private_dir(dir: &Path) -> Fallible {
    let existed = dir.exists();
    fs::create_dir_all(dir).map_err(|err| io_err("create directory", &err))?;
    #[cfg(unix)]
    if !existed {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .map_err(|err| io_err("set directory permissions", &err))?;
    }
    #[cfg(not(unix))]
    let _ = existed;
    Ok(())
}

/// Parse a `timbre serve` JSON log line and return `http://<loopback-addr>`
/// when it reports `"event":"http.listening"` on a non-zero loopback port.
pub fn parse_listening_url(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    if value.get("event").and_then(serde_json::Value::as_str) != Some("http.listening") {
        return None;
    }
    let raw_addr = value.get("addr").and_then(serde_json::Value::as_str)?;
    let addr: SocketAddr = raw_addr.parse().ok()?;
    if !addr.ip().is_loopback() || addr.port() == 0 {
        return None;
    }
    Some(format!("http://{addr}"))
}

/// Extract a freshly issued device API key (`<prefix>_<secret>`) from `timbre`
/// CLI stdout, skipping structured JSON log lines.
pub fn parse_device_key_stdout(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('{') {
            continue;
        }
        let Some((prefix, secret)) = trimmed.split_once('_') else {
            continue;
        };
        if prefix.len() >= 8
            && secret.len() >= 16
            && trimmed
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Some(trimmed.to_owned());
        }
    }
    None
}

/// Extract the first quoted device id from `timbre device list` stdout.
pub fn parse_first_device_id(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('{') {
            continue;
        }
        let rest = trimmed.strip_prefix('"')?;
        let end = rest.find('"')?;
        let id = rest.get(..end)?;
        if !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Some(id.to_owned());
        }
    }
    None
}

pub(crate) fn io_err(op: &str, err: &std::io::Error) -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            failures::IO,
            RecoveryKind::Internal,
            "Could not prepare the local Timbre server directory.",
        )
        .with_detail(format!("{op}: {err}")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_loopback_listening_events_and_rejects_non_loopback() {
        let ok = r#"{"ts":"2026-01-01T00:00:00Z","level":"info","event":"http.listening","addr":"127.0.0.1:41234"}"#;
        assert_eq!(
            parse_listening_url(ok).as_deref(),
            Some("http://127.0.0.1:41234")
        );
        let ipv6 = r#"{"event":"http.listening","addr":"[::1]:4533"}"#;
        assert_eq!(
            parse_listening_url(ipv6).as_deref(),
            Some("http://[::1]:4533")
        );
        let wildcard = r#"{"event":"http.listening","addr":"0.0.0.0:4533"}"#;
        assert_eq!(parse_listening_url(wildcard), None);
        let zero = r#"{"event":"http.listening","addr":"127.0.0.1:0"}"#;
        assert_eq!(parse_listening_url(zero), None);
        let other = r#"{"event":"timbre.started","listen":"127.0.0.1:0"}"#;
        assert_eq!(parse_listening_url(other), None);
    }

    #[test]
    fn parses_device_key_and_id_skipping_json_logs() {
        let out = "{\"level\":\"info\",\"event\":\"auth.device_issued\"}\n\
                   abcd1234efgh_0123456789abcdef0123456789abcdef\n";
        assert_eq!(
            parse_device_key_stdout(out).as_deref(),
            Some("abcd1234efgh_0123456789abcdef0123456789abcdef")
        );
        assert_eq!(
            parse_device_key_stdout("{\"event\":\"err\"}\nnot a key\n"),
            None
        );

        let list =
            "{\"event\":\"config.loaded\"}\n\"dev_12345\"  user=\"local\"  label=\"desktop\"\n";
        assert_eq!(parse_first_device_id(list).as_deref(), Some("dev_12345"));
    }

    #[test]
    fn renders_valid_toml_with_escaped_paths_and_pinned_plugins() {
        let plugins = vec![PluginEntry {
            id: "spotify".to_owned(),
            binary: PathBuf::from(r"C:\Users\Alice\Local\provider-spotify.exe"),
            sha256: "a".repeat(64),
        }];
        let rendered = render_toml(Path::new(r"C:\Users\Alice\data"), &plugins);
        assert!(rendered.contains(r#"data_dir = "C:\\Users\\Alice\\data""#));
        assert!(rendered.contains(r#"listen = ["127.0.0.1:0"]"#));
        assert!(rendered.contains("enabled = false"));
        assert!(rendered.contains("[library]\nenrich_lyrics = true\nenrich_lyrics_netease = true"));
        assert!(rendered.contains("[providers.plugins.spotify]"));
        assert!(rendered.contains(r#"binary = "C:\\Users\\Alice\\Local\\provider-spotify.exe""#));
    }

    #[test]
    fn plugin_id_parser_validates_file_names() {
        assert_eq!(
            plugin_id_from_file_name("provider-yandex"),
            Some("yandex".to_owned())
        );
        assert_eq!(
            plugin_id_from_file_name("provider-ytm.exe"),
            Some("ytm".to_owned())
        );
        assert_eq!(plugin_id_from_file_name("README.md"), None);
        assert_eq!(plugin_id_from_file_name("provider-../evil"), None);
        assert_eq!(plugin_id_from_file_name("provider-"), None);
    }
}
