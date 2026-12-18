//! Problem reports and the copied diagnostics text. Everything is redacted on
//! construction, so no caller can store or send a raw value.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use timbre_client_kernel::{PlaybackIncident, REDACTED_VALUE, Redactor, is_sensitive_key};

const MAX_TEXT: usize = 2_000;
const MAX_BACKTRACE: usize = 32_000;
/// Log lines carried by one report.
const MAX_LOG_LINES: usize = 120;

/// What went wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportKind {
    /// The client panicked.
    Crash,
    /// A stream failed for good.
    Playback,
}

/// Playback facts of a report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct PlaybackFacts {
    track_id: String,
    provider: String,
    codec: String,
    position_ms: u64,
    duration_ms: u64,
    http_status: Option<u16>,
    server_code: Option<String>,
    retries: u8,
}

/// Redacted JSON body of `POST /api/v1/diagnostics/reports`, also the content
/// of a `pending-crash-*.json` file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemReport {
    kind: ReportKind,
    occurred_at: u64,
    client_version: String,
    os: String,
    arch: String,
    screen: String,
    code: String,
    message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backtrace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    playback: Option<PlaybackFacts>,
    log_tail: Vec<String>,
}

/// Build facts common to every report.
#[derive(Clone, Debug, Default)]
pub struct Summary {
    /// Client version.
    pub client_version: String,
    /// Operating system with its version.
    pub os: String,
    /// Screen that was open.
    pub screen: String,
    /// Unix seconds.
    pub at: u64,
    /// Recent log lines.
    pub log_tail: Vec<String>,
}

fn clip(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let end = text.floor_char_boundary(max);
    format!("{} [cut]", text.get(..end).unwrap_or(""))
}

impl ProblemReport {
    fn base(
        kind: ReportKind,
        summary: Summary,
        code: &str,
        message: &str,
        redactor: &Redactor,
    ) -> Self {
        let skip = summary.log_tail.len().saturating_sub(MAX_LOG_LINES);
        Self {
            kind,
            occurred_at: summary.at,
            client_version: summary.client_version,
            os: redactor.apply(&summary.os),
            arch: std::env::consts::ARCH.to_owned(),
            screen: summary.screen,
            code: redactor.apply(code),
            message: clip(&redactor.apply(message), MAX_TEXT),
            location: None,
            backtrace: None,
            playback: None,
            log_tail: summary
                .log_tail
                .iter()
                .skip(skip)
                .map(|line| clip(&redactor.apply(line), MAX_TEXT))
                .collect(),
        }
    }

    /// Report for a panic.
    #[must_use]
    pub fn crash(
        summary: Summary,
        message: &str,
        location: &str,
        backtrace: &str,
        redactor: &Redactor,
    ) -> Self {
        Self {
            location: Some(redactor.apply(location)),
            backtrace: Some(clip(&redactor.apply(backtrace), MAX_BACKTRACE)),
            ..Self::base(ReportKind::Crash, summary, "panic", message, redactor)
        }
    }

    /// Report for a stream that could not be recovered.
    #[must_use]
    pub fn playback(summary: Summary, incident: &PlaybackIncident, redactor: &Redactor) -> Self {
        Self {
            playback: Some(PlaybackFacts {
                track_id: redactor.apply(&incident.track_id),
                provider: redactor.apply(&incident.provider),
                codec: redactor.apply(&incident.codec),
                position_ms: incident.position_ms,
                duration_ms: incident.duration_ms,
                http_status: incident.http_status,
                server_code: incident.server_code.as_deref().map(|c| redactor.apply(c)),
                retries: incident.retries,
            }),
            ..Self::base(
                ReportKind::Playback,
                summary,
                &incident.code,
                &incident.message,
                redactor,
            )
        }
    }

    /// Parts that make two reports the same problem.
    #[must_use]
    pub fn identity(&self) -> [&str; 4] {
        [
            match self.kind {
                ReportKind::Crash => "crash",
                ReportKind::Playback => "playback",
            },
            &self.code,
            self.location.as_deref().unwrap_or(""),
            self.playback.as_ref().map_or("", |p| p.provider.as_str()),
        ]
    }

    /// JSON body.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Parse a stored report.
    #[must_use]
    pub fn from_json(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }
}

/// Redact a JSON document by field name and by content, pretty-printed. Text
/// that is not JSON is redacted as plain text.
#[must_use]
pub fn redact_json(text: &str, redactor: &Redactor) -> String {
    let Ok(mut value) = serde_json::from_str::<Value>(text) else {
        return redactor.apply(text);
    };
    redact_value(&mut value, redactor);
    serde_json::to_string_pretty(&value).unwrap_or_default()
}

fn redact_value(value: &mut Value, redactor: &Redactor) {
    match value {
        Value::String(text) => *text = redactor.apply(text),
        Value::Array(items) => items.iter_mut().for_each(|v| redact_value(v, redactor)),
        Value::Object(fields) => {
            for (key, field) in fields.iter_mut() {
                // Flags and counters such as `token_present` carry no secret.
                let plain = matches!(field, Value::Null | Value::Bool(_));
                if is_sensitive_key(key) && !plain {
                    *field = Value::String(REDACTED_VALUE.to_owned());
                } else {
                    redact_value(field, redactor);
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "S3cr3tValue9xQ";

    fn summary() -> Summary {
        Summary {
            client_version: "0.1.7".to_owned(),
            os: "Windows 11".to_owned(),
            screen: "search".to_owned(),
            at: 1_766_000_000,
            log_tail: vec![
                format!("http X-Timbre-Key: {SECRET}"),
                format!("GET https://cdn/x?sig={SECRET}"),
            ],
        }
    }

    #[test]
    fn a_crash_report_carries_context_and_no_secret() {
        let report = ProblemReport::crash(
            summary(),
            &format!("bad Authorization: Bearer {SECRET}"),
            r"C:\Users\Aryn\src\app.rs:10:5",
            &format!("0: main\n at /home/aryn/x.rs\n Cookie: media-user-token={SECRET}"),
            &Redactor::default(),
        );
        let json = report.to_json();
        for leaked in [SECRET, "Aryn", "aryn"] {
            assert!(!json.contains(leaked), "{leaked} in {json}");
        }
        for kept in ["0.1.7", "Windows 11", "search", "app.rs:10:5", "\"crash\""] {
            assert!(json.contains(kept), "{kept} missing in {json}");
        }
        assert_eq!(ProblemReport::from_json(&json), Some(report));
    }

    #[test]
    fn a_playback_report_names_track_provider_codec_position_and_status() {
        let incident = PlaybackIncident {
            track_id: "pr~soundcloud~1".to_owned(),
            provider: "soundcloud".to_owned(),
            codec: "AAC 160".to_owned(),
            position_ms: 162_000,
            duration_ms: 401_000,
            http_status: Some(502),
            code: "audio_dsp.source_io".to_owned(),
            server_code: None,
            message: format!("token={SECRET}"),
            retries: 2,
        };
        let report = ProblemReport::playback(summary(), &incident, &Redactor::default());
        let json = report.to_json();
        assert!(!json.contains(SECRET), "{json}");
        for kept in ["pr~soundcloud~1", "AAC 160", "162000", "502"] {
            assert!(json.contains(kept), "{kept} missing in {json}");
        }
        assert_eq!(
            report.identity(),
            ["playback", "audio_dsp.source_io", "", "soundcloud"]
        );
    }

    #[test]
    fn server_json_is_redacted_by_key_and_by_content() {
        let raw = format!(
            r#"{{"version":"0.1.6","linked":true,"token_present":true,
               "plugins":[{{"id":"apple","cookies":{{"a":"{SECRET}"}},"log":"GET /x?t={SECRET}"}}]}}"#
        );
        let out = redact_json(&raw, &Redactor::default());
        assert!(!out.contains(SECRET), "{out}");
        assert!(out.contains("0.1.6") && out.contains("\"token_present\": true"));
        assert!(!redact_json(&format!("password={SECRET}"), &Redactor::default()).contains(SECRET));
    }

    #[test]
    fn long_text_is_cut_on_a_character_boundary() {
        assert_eq!(clip("\u{436}\u{436}", 3), "\u{436} [cut]");
    }
}
