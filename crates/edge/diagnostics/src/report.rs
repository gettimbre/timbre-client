//! Problem reports and the copied diagnostics text. Everything is redacted on
//! construction, so no caller can store or send a raw value.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use timbre_client_kernel::{PlaybackIncident, REDACTED_VALUE, Redactor, is_sensitive_key};

const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_SHORT_LABEL_BYTES: usize = 64;
const MAX_OS_BYTES: usize = 32;
const MAX_MESSAGE_BYTES: usize = 2_048;
const MAX_STACK_BYTES: usize = 16_384;
const MAX_CONTEXT_VAL_BYTES: usize = 512;
const MAX_LOG_LINE_BYTES: usize = 1_024;
/// Log lines carried by one report (matches the server `recent_logs` cap).
const MAX_LOG_LINES: usize = 100;
const CUT_SUFFIX: &str = " [cut]";

/// What went wrong. Serializes directly to server `DiagnosticReportRequest::kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportKind {
    /// The client panicked.
    #[serde(rename = "crash")]
    Crash,
    /// A stream failed for good.
    #[serde(rename = "playback_error")]
    Playback,
}

/// Redacted JSON body of `POST /api/v1/diagnostics/reports`, also the content
/// of a `pending-crash-*.json` file. Field names and size caps match the server
/// `DiagnosticReportRequest` contract (`#[serde(deny_unknown_fields)]`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemReport {
    kind: ReportKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    app: Option<String>,
    app_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    server_version: Option<String>,
    os: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    os_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    arch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stack: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recent_logs: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_timestamp_ms: Option<u64>,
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
    if max <= CUT_SUFFIX.len() {
        let end = text.floor_char_boundary(max);
        return text.get(..end).unwrap_or("").to_owned();
    }
    let end = text.floor_char_boundary(max - CUT_SUFFIX.len());
    format!("{}{CUT_SUFFIX}", text.get(..end).unwrap_or(""))
}

fn short_label(raw: &str, max: usize) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let end = trimmed.floor_char_boundary(max.min(trimmed.len()));
    let slice = trimmed.get(..end).unwrap_or("").trim_end();
    (!slice.is_empty()).then(|| slice.to_owned())
}

fn insert_ctx(ctx: &mut BTreeMap<String, String>, key: &str, value: &str, redactor: &Redactor) {
    let clean = clip(&redactor.apply(value), MAX_CONTEXT_VAL_BYTES);
    if !clean.is_empty() {
        ctx.insert(key.to_owned(), clean);
    }
}

impl ProblemReport {
    fn base(
        kind: ReportKind,
        summary: &Summary,
        code: &str,
        message: &str,
        redactor: &Redactor,
    ) -> Self {
        let skip = summary.log_tail.len().saturating_sub(MAX_LOG_LINES);
        let logs: Vec<String> = summary
            .log_tail
            .iter()
            .skip(skip)
            .map(|line| clip(&redactor.apply(line), MAX_LOG_LINE_BYTES))
            .collect();
        let mut context = BTreeMap::new();
        insert_ctx(&mut context, "screen", &summary.screen, redactor);
        let msg = clip(&redactor.apply(message), MAX_MESSAGE_BYTES);
        Self {
            kind,
            app: Some("timbre-desktop".to_owned()),
            app_version: short_label(&summary.client_version, MAX_SHORT_LABEL_BYTES)
                .unwrap_or_else(|| "unknown".to_owned()),
            server_version: None,
            os: short_label(std::env::consts::OS, MAX_OS_BYTES)
                .unwrap_or_else(|| "unknown".to_owned()),
            os_version: short_label(&redactor.apply(&summary.os), MAX_SHORT_LABEL_BYTES),
            arch: short_label(std::env::consts::ARCH, MAX_SHORT_LABEL_BYTES),
            mode: None,
            error_code: short_label(&redactor.apply(code), MAX_SHORT_LABEL_BYTES),
            error_reason: None,
            provider: None,
            message: (!msg.is_empty()).then_some(msg),
            stack: None,
            context: (!context.is_empty()).then_some(context),
            recent_logs: (!logs.is_empty()).then_some(logs),
            client_timestamp_ms: (summary.at > 0).then(|| summary.at.saturating_mul(1_000)),
        }
    }

    /// Keep the encoded JSON within the server's 64 KiB body cap by dropping
    /// the oldest log lines first and shrinking the stack only if needed.
    fn trim_to_body_budget(&mut self) {
        while self.to_json().len() > MAX_BODY_BYTES {
            if let Some(logs) = self.recent_logs.as_mut()
                && !logs.is_empty()
            {
                logs.remove(0);
                if logs.is_empty() {
                    self.recent_logs = None;
                }
                continue;
            }
            if let Some(stack) = self.stack.as_mut()
                && stack.len() > 256
            {
                let next_len = stack.len() / 2;
                *stack = clip(stack, next_len);
                continue;
            }
            break;
        }
    }

    /// Report for a panic.
    #[must_use]
    pub fn crash(
        summary: &Summary,
        message: &str,
        location: &str,
        backtrace: &str,
        redactor: &Redactor,
    ) -> Self {
        let mut report = Self::base(ReportKind::Crash, summary, "panic", message, redactor);
        let stack = clip(&redactor.apply(backtrace), MAX_STACK_BYTES);
        report.stack = (!stack.is_empty()).then_some(stack);
        let mut ctx = report.context.take().unwrap_or_default();
        insert_ctx(&mut ctx, "location", location, redactor);
        report.context = (!ctx.is_empty()).then_some(ctx);
        report.trim_to_body_budget();
        report
    }

    /// Report for a stream that could not be recovered.
    #[must_use]
    pub fn playback(summary: &Summary, incident: &PlaybackIncident, redactor: &Redactor) -> Self {
        let mut report = Self::base(
            ReportKind::Playback,
            summary,
            &incident.code,
            &incident.message,
            redactor,
        );
        report.provider = short_label(&redactor.apply(&incident.provider), MAX_SHORT_LABEL_BYTES);
        let mut ctx = report.context.take().unwrap_or_default();
        insert_ctx(&mut ctx, "track_id", &incident.track_id, redactor);
        insert_ctx(&mut ctx, "codec", &incident.codec, redactor);
        ctx.insert("position_ms".to_owned(), incident.position_ms.to_string());
        ctx.insert("duration_ms".to_owned(), incident.duration_ms.to_string());
        if let Some(status) = incident.http_status {
            ctx.insert("http_status".to_owned(), status.to_string());
        }
        if let Some(code) = incident.server_code.as_deref() {
            insert_ctx(&mut ctx, "server_code", code, redactor);
        }
        ctx.insert("retries".to_owned(), incident.retries.to_string());
        report.context = (!ctx.is_empty()).then_some(ctx);
        report.trim_to_body_budget();
        report
    }

    /// Parts that make two reports the same problem.
    #[must_use]
    pub fn identity(&self) -> [&str; 4] {
        [
            match self.kind {
                ReportKind::Crash => "crash",
                ReportKind::Playback => "playback_error",
            },
            self.error_code.as_deref().unwrap_or(""),
            self.context
                .as_ref()
                .and_then(|c| c.get("location"))
                .map_or("", String::as_str),
            self.provider.as_deref().unwrap_or(""),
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
#[path = "report_tests.rs"]
mod tests;
