//! `banned`: comments and commit messages carry no leftover markers or narration.

use super::{Source, Violation};
use crate::lexer::Kind;

pub(crate) const PATH: &str = "xtask/banned.txt";

pub(crate) fn parse(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

pub(crate) fn check(phrases: &[String], sources: &[Source<'_>]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for file in sources {
        for token in &file.tokens {
            if !matches!(token.kind, Kind::LineComment | Kind::BlockComment) {
                continue;
            }
            let cleaned = normalize_comment(token.text);
            if let Some(found) = find_banned(&cleaned, phrases) {
                violations.push(Violation::new(
                    "banned",
                    file.path,
                    Some(token.line),
                    format!("the comment contains the banned phrase `{found}`"),
                ));
            }
        }
    }
    violations
}

/// Strip block/line comment decoration (`/*`, `*/`, leading `*` on wrapped lines)
/// so wrapped block comments cannot hide multi-word banned phrases.
fn normalize_comment(raw: &str) -> String {
    let body = raw
        .strip_prefix("/*")
        .and_then(|s| s.strip_suffix("*/"))
        .unwrap_or(raw);
    let mut cleaned = String::with_capacity(body.len());
    for line in body.lines() {
        let trimmed = line
            .trim()
            .trim_start_matches('/')
            .trim_start_matches('*')
            .trim();
        if !trimmed.is_empty() {
            if !cleaned.is_empty() {
                cleaned.push(' ');
            }
            cleaned.push_str(trimmed);
        }
    }
    cleaned
}

fn collapse_whitespace_lower(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_space = true;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Find the first whole-word banned phrase inside `text`, collapsing newlines
/// and repeated whitespace on both sides.
pub(crate) fn find_banned<'a>(text: &str, phrases: &'a [String]) -> Option<&'a str> {
    let haystack = collapse_whitespace_lower(text);
    let bytes = haystack.as_bytes();
    let is_word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    for phrase in phrases {
        let needle = collapse_whitespace_lower(phrase);
        if needle.is_empty() {
            continue;
        }
        let mut from = 0;
        while let Some(offset) = haystack
            .get(from..)
            .and_then(|rest| rest.find(needle.as_str()))
        {
            let start = from + offset;
            let end = start + needle.len();
            let before_ok = start == 0 || !is_word(bytes.get(start - 1).copied().unwrap_or(b' '));
            let after_ok = !bytes.get(end).is_some_and(|byte| is_word(*byte));
            if before_ok && after_ok {
                return Some(phrase.as_str());
            }
            from = start + 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::source;

    #[test]
    fn matches_whole_words_and_catches_wrapped_block_comments() {
        let phrases = vec!["TODO".to_owned(), "as requested".to_owned()];
        let comment = source("a.rs", "// TODO: later\n");
        let wrapped = source("a.rs", "/* updated as\n *   requested */\n");
        let ident_like = source("a.rs", "// todo_list is fine\n");
        let literal = source("a.rs", "const X: &str = \"as requested\";\n");

        assert_eq!(check(&phrases, &[comment]).len(), 1);
        assert_eq!(check(&phrases, &[wrapped]).len(), 1);
        assert!(check(&phrases, &[ident_like, literal]).is_empty());
        assert_eq!(
            find_banned("line one as\n  requested line two", &phrases),
            Some("as requested")
        );
    }
}
