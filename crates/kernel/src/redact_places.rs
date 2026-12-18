//! URL, home directory, and e-mail passes of [`crate::redact`].

use crate::redact::{REDACTED_VALUE, char_at, count_while, is_word};

const REDACTED_USER: &str = "[user]";
const REDACTED_EMAIL: &str = "[email]";

const fn ends_url(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | '<' | '>')
}

pub(crate) fn redact_urls(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(at) = rest.find(['?', '#', ':']) {
        let (before, tail) = rest.split_at(at);
        out.push_str(before);
        if let Some(authority) = tail.strip_prefix("://") {
            out.push_str("://");
            let end = authority
                .find(|c| ends_url(c) || matches!(c, '/' | '?' | '#'))
                .unwrap_or(authority.len());
            let host = authority.get(..end).unwrap_or("");
            rest = match host.rfind('@') {
                Some(user_end) => {
                    out.push_str(REDACTED_VALUE);
                    authority.get(user_end..).unwrap_or("")
                }
                None => authority,
            };
            continue;
        }
        let mark = tail.get(..1).unwrap_or("");
        let query = tail.get(1..).unwrap_or("");
        out.push_str(mark);
        rest = query;
        let name = count_while(query, 0, |c| {
            is_word(c) || matches!(c, '.' | '%' | '[' | ']')
        });
        if mark != ":" && name > 0 && char_at(query, name) == Some('=') {
            out.push_str(REDACTED_VALUE);
            rest = query
                .find(ends_url)
                .and_then(|e| query.get(e..))
                .unwrap_or("");
        }
    }
    out.push_str(rest);
    out
}

const fn is_sep(c: char) -> bool {
    matches!(c, '/' | '\\')
}

pub(crate) fn redact_homes(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut done = 0;
    let mut at = 0;
    while let Some(found) = lower.get(at..).and_then(|t| t.find(is_sep)) {
        let sep_start = at + found;
        let parent = sep_start + count_while(input, sep_start, is_sep);
        at = parent;
        let Some(dir) = ["home", "users", "documents and settings"]
            .into_iter()
            .find(|d| lower.get(parent..).is_some_and(|t| t.starts_with(d)))
        else {
            continue;
        };
        let after_dir = parent + dir.len();
        let name_start = after_dir + count_while(input, after_dir, is_sep);
        if name_start == after_dir {
            continue;
        }
        let windows = char_at(input, sep_start) == Some('\\')
            || lower.get(..sep_start).is_some_and(|t| t.ends_with(':'));
        let len = user_name_len(input.get(name_start..).unwrap_or(""), windows);
        if len > 0 {
            out.push_str(input.get(done..name_start).unwrap_or(""));
            out.push_str(REDACTED_USER);
            done = name_start + len;
            at = done;
        }
    }
    out.push_str(input.get(done..).unwrap_or(""));
    out
}

fn user_name_len(text: &str, windows: bool) -> usize {
    let hard =
        |c: char| is_sep(c) || matches!(c, '"' | '\'' | '\n' | ':' | ';' | ',' | ')' | '<' | '>');
    if windows {
        // Account folders may contain spaces; only a following separator proves it.
        let end = text.find(hard).unwrap_or(text.len());
        if char_at(text, end).is_some_and(is_sep) {
            return end;
        }
    }
    text.find(|c: char| hard(c) || c.is_whitespace())
        .unwrap_or(text.len())
}

pub(crate) fn redact_emails(input: &str) -> String {
    let local = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-');
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(at) = rest.find('@') {
        let (before, tail) = rest.split_at(at);
        let domain = tail.get(1..).unwrap_or("");
        let len = count_while(domain, 0, |c| {
            c.is_ascii_alphanumeric() || matches!(c, '.' | '-')
        });
        let name_start = before.len() - before.chars().rev().take_while(|c| local(*c)).count();
        let has_dot = domain
            .get(..len)
            .is_some_and(|d| d.trim_end_matches('.').contains('.'));
        if name_start < before.len() && has_dot {
            out.push_str(before.get(..name_start).unwrap_or(""));
            out.push_str(REDACTED_EMAIL);
            rest = domain.get(len..).unwrap_or("");
        } else {
            out.push_str(before);
            out.push('@');
            rest = domain;
        }
    }
    out.push_str(rest);
    out
}
