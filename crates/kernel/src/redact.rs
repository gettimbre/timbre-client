//! Removal of credentials and personal paths from text that leaves the process:
//! log lines, crash files, copied diagnostics, and reports.
//!
//! Over-matching is fine here, a leak is not: an unclear value is dropped.

use crate::redact_places::{redact_emails, redact_homes, redact_urls};

/// Text left in place of a removed value.
pub const REDACTED_VALUE: &str = "[redacted]";
const REDACTED_HOME: &str = "[home]";

/// Headers whose unquoted value runs to the end of the line.
const HEADER_KEYS: [&str; 7] = [
    "authorization",
    "cookie",
    "mediausertoken",
    "musicusertoken",
    "proxyauthorization",
    "setcookie",
    "xtimbrekey",
];
const EXACT_KEYS: [&str; 8] = [
    "auth",
    "jwt",
    "key",
    "passphrase",
    "pwd",
    "sid",
    "sig",
    "pin",
];
const KEY_PARTS: [&str; 14] = [
    "accesskey",
    "apikey",
    "authorization",
    "cookie",
    "credential",
    "devicekey",
    "passwd",
    "password",
    "privatekey",
    "secret",
    "sessionid",
    "signature",
    "timbrekey",
    "token",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyKind {
    Header,
    Plain,
}

fn key_kind(name: &str) -> Option<KeyKind> {
    let folded: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if HEADER_KEYS.contains(&folded.as_str()) {
        Some(KeyKind::Header)
    } else if EXACT_KEYS.contains(&folded.as_str()) || KEY_PARTS.iter().any(|p| folded.contains(p))
    {
        Some(KeyKind::Plain)
    } else {
        None
    }
}

/// Whether a header, field, or query parameter called `name` holds a secret.
#[must_use]
pub fn is_sensitive_key(name: &str) -> bool {
    key_kind(name).is_some()
}

/// Remove credentials, URL queries, e-mail addresses, and home directory user
/// names from `text`.
#[must_use]
pub fn redact_text(text: &str) -> String {
    let values = redact_values(text);
    let urls = redact_urls(&values);
    let homes = redact_homes(&urls);
    redact_emails(&homes)
}

/// [`redact_text`] that also knows the home directory of this machine, for
/// homes outside the usual `/home` and `Users` parents.
#[derive(Clone, Debug, Default)]
pub struct Redactor {
    homes: Vec<String>,
}

impl Redactor {
    /// Build a redactor for the given home directories.
    pub fn new<I: IntoIterator<Item = String>>(homes: I) -> Self {
        let mut all = Vec::new();
        for home in homes {
            let trimmed = home.trim_end_matches(['/', '\\']);
            // "/" or "C:" as a home would blank out every path.
            if trimmed.len() < 4 {
                continue;
            }
            // Debug and JSON output double the separators.
            if trimmed.contains('\\') {
                all.push(trimmed.replace('\\', "\\\\"));
            }
            all.push(trimmed.to_owned());
        }
        Self { homes: all }
    }

    /// Redactor for the current process, from `HOME` and `USERPROFILE`.
    #[must_use]
    pub fn from_env() -> Self {
        Self::new(
            ["HOME", "USERPROFILE"]
                .into_iter()
                .filter_map(std::env::var_os)
                .map(|raw| raw.to_string_lossy().into_owned()),
        )
    }

    /// Redact `text`.
    #[must_use]
    pub fn apply(&self, text: &str) -> String {
        let mut current = text.to_owned();
        for home in &self.homes {
            if current.contains(home.as_str()) {
                current = current.replace(home.as_str(), REDACTED_HOME);
            }
        }
        redact_text(&current)
    }
}

pub(crate) const fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-')
}

/// `<prefix>_<secret>` device keys and `tbk_` tokens, recognized without a label.
fn is_key_shaped(word: &str) -> bool {
    let Some((prefix, secret)) = word.split_once('_') else {
        return false;
    };
    let alnum = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric());
    let digit = |s: &str| s.bytes().any(|b| b.is_ascii_digit());
    if !alnum(prefix) || !alnum(secret) {
        return false;
    }
    (prefix.eq_ignore_ascii_case("tbk") && secret.len() >= 8)
        || (prefix.len() >= 8 && secret.len() >= 16 && digit(secret))
}

fn redact_values(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find(is_word) {
        let (before, tail) = rest.split_at(start);
        out.push_str(before);
        let end = tail.find(|c| !is_word(c)).unwrap_or(tail.len());
        let (word, after) = tail.split_at(end);
        rest = after;
        if is_key_shaped(word) || (word.len() > 20 && word.starts_with("eyJ")) {
            out.push_str(REDACTED_VALUE);
            // The payload and signature of a JWT follow after dots.
            let dotted = rest.find(|c| !is_word(c) && c != '.').unwrap_or(rest.len());
            if word.starts_with("eyJ") {
                rest = rest.get(dotted..).unwrap_or("");
            }
            continue;
        }
        out.push_str(word);
        let span = if word.eq_ignore_ascii_case("bearer") || word.eq_ignore_ascii_case("basic") {
            scheme_span(after)
        } else {
            key_kind(word).and_then(|kind| value_span(after, word, kind))
        };
        if let Some((kept, until)) = span {
            out.push_str(after.get(..kept).unwrap_or(""));
            out.push_str(REDACTED_VALUE);
            rest = after.get(until..).unwrap_or("");
        }
    }
    out.push_str(rest);
    out
}

/// Token after `Bearer ` or `Basic `.
fn scheme_span(after: &str) -> Option<(usize, usize)> {
    let token = after.strip_prefix(' ')?;
    let len = token
        .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | ',' | ')'))
        .unwrap_or(token.len());
    (len >= 8).then_some((1, len + 1))
}

pub(crate) fn count_while(text: &str, at: usize, pred: impl Fn(char) -> bool) -> usize {
    text.get(at..)
        .map_or(0, |t| t.find(|c| !pred(c)).unwrap_or(t.len()))
}

pub(crate) fn char_at(text: &str, at: usize) -> Option<char> {
    text.get(at..).and_then(|t| t.chars().next())
}

/// Opening quote at `at`, with the backslashes escaping it: `(escapes, quote)`.
fn quote_at(text: &str, at: usize) -> Option<(usize, char)> {
    let escapes = count_while(text, at, |c| c == '\\');
    char_at(text, at + escapes)
        .filter(|c| matches!(c, '"' | '\''))
        .map(|quote| (escapes, quote))
}

/// Byte range `(value_start, value_end)` of the value that follows a key.
fn value_span(after: &str, key: &str, kind: KeyKind) -> Option<(usize, usize)> {
    let space = |c: char| matches!(c, ' ' | '\t');
    let mut at = 0;
    let key_quoted = quote_at(after, at).is_some();
    if let Some((escapes, _)) = quote_at(after, at) {
        at += escapes + 1;
    }
    let spaces = count_while(after, at, space);
    at += spaces;
    let sep = char_at(after, at);
    let is_user_token = kind == KeyKind::Header && key.contains('-') && !key_quoted;
    match sep {
        Some(':' | '=') => at += 1,
        Some(',') if key_quoted && kind == KeyKind::Header => at += 1,
        Some(_) if spaces > 0 && is_user_token => {}
        _ => return None,
    }
    if char_at(after, at) == Some('>') {
        at += 1;
    }
    at += count_while(after, at, space);
    // Debug wrappers such as `Str("...")` or `Some("...")`.
    loop {
        let name = count_while(after, at, |c| c.is_ascii_alphabetic());
        let next = char_at(after, at + name);
        let opens = (name > 0 && next == Some('('))
            || (next == Some('[') && quote_at(after, at + name + 1).is_some());
        if !opens {
            break;
        }
        at += name + 1;
    }
    if let Some((escapes, quote)) = quote_at(after, at) {
        let start = at + escapes + 1;
        let end = closing_quote(after, start, escapes, quote);
        return (end > start).then_some((start, end));
    }
    let to_line_end = kind == KeyKind::Header
        || (sep == Some(':') && !key_quoted && {
            let lower = key.to_ascii_lowercase();
            lower.contains("pass") || lower.contains("secret")
        });
    let len = count_while(after, at, |c| {
        if to_line_end {
            c != '\n'
        } else {
            !(c.is_whitespace()
                || matches!(c, '&' | '"' | '\'' | ')' | '>')
                || (key_quoted && matches!(c, ',' | '}' | ']')))
        }
    });
    (len > 0).then_some((at, at + len))
}

/// Offset where the quoted value ends: its closing quote, or the end of text.
fn closing_quote(text: &str, start: usize, escapes: usize, quote: char) -> usize {
    let mut slashes = 0;
    for (offset, c) in text.get(start..).unwrap_or("").char_indices() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        if c == quote && slashes <= escapes {
            return start + offset - slashes;
        }
        slashes = 0;
    }
    text.len()
}
