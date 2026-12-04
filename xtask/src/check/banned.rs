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
            if let Some(found) = find_banned(token.text, phrases) {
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

pub(crate) fn find_banned<'a>(text: &str, phrases: &'a [String]) -> Option<&'a str> {
    let lower = text.to_lowercase();
    let bytes = lower.as_bytes();
    let is_word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    for phrase in phrases {
        let wanted = phrase.to_lowercase();
        let needle = wanted.replace(char::is_whitespace, " ");
        if needle.is_empty() {
            continue;
        }
        let mut from = 0;
        while let Some(offset) = lower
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
    fn matches_whole_words_in_comments_only() {
        let phrases = vec!["TODO".to_owned()];
        let comment = source("a.rs", "// TODO: later\n");
        let ident_like = source("a.rs", "// todo_list is fine\n");
        let literal = source("a.rs", "const X: &str = \"TODO\";\n");
        assert_eq!(check(&phrases, &[comment]).len(), 1);
        assert!(check(&phrases, &[ident_like, literal]).is_empty());
    }
}
