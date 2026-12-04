//! `commits`: conventional commit validation via `committed` plus project rules.

use crate::Outcome;
use crate::check::banned;
use crate::{process, workspace};
use std::path::Path;

const COMMIT_SEPARATOR: char = '\x1e';
const FIELD_SEPARATOR: char = '\x1f';

/// Validate every commit reachable through `range`.
pub(crate) fn in_range(range: &str) -> Outcome<Vec<String>> {
    let root = workspace::root()?;
    let phrases = load_phrases(&root)?;
    ensure_committed(&root)?;
    process::run("committed", &[range], &root)?;
    let format = format!("--format=%H{FIELD_SEPARATOR}%B{COMMIT_SEPARATOR}");
    let log = process::output("git", &["log", &format, range], &root)?;
    let mut problems = Vec::new();
    for entry in log.split(COMMIT_SEPARATOR) {
        let Some((hash, message)) = entry.split_once(FIELD_SEPARATOR) else {
            continue;
        };
        for problem in check_own(message.trim_end(), &phrases) {
            problems.push(format!("{hash}: {problem}"));
        }
    }
    Ok(problems)
}

/// Validate a commit message file on disk.
pub(crate) fn message_file(path: &str) -> Outcome<Vec<String>> {
    let root = workspace::root()?;
    let phrases = load_phrases(&root)?;
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("cannot read {path}: {error}"))?;
    ensure_committed(&root)?;
    process::run("committed", &["--commit-file", path], &root)?;
    Ok(check_own(&normalize_file(&text), &phrases)
        .into_iter()
        .map(|problem| format!("{path}: {problem}"))
        .collect())
}

fn check_own(message: &str, phrases: &[String]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut lines = message.lines();
    let subject = lines.next().unwrap_or_default();
    if requires_body(subject) && !(lines.next() == Some("") && lines.any(|line| !line.is_empty())) {
        problems
            .push("a feat, fix or perf commit needs a body after a blank second line".to_owned());
    }
    if let Some(phrase) = banned::find_banned(message, phrases) {
        problems.push(format!("the message contains the banned phrase `{phrase}`"));
    }
    if !message.is_ascii() {
        problems.push("the message must be ASCII".to_owned());
    }
    problems
}

fn requires_body(subject: &str) -> bool {
    let head = subject.split(':').next().unwrap_or(subject);
    let head = head.trim_end().trim_end_matches('!');
    let type_name = head.split('(').next().unwrap_or(head).trim_end();
    matches!(type_name, "feat" | "fix" | "perf")
}

fn normalize_file(text: &str) -> String {
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(str::trim_end)
        .collect();
    kept.join("\n").trim_end().to_owned()
}

fn load_phrases(root: &Path) -> Outcome<Vec<String>> {
    Ok(banned::parse(&workspace::read(root, banned::PATH)?))
}

fn ensure_committed(root: &Path) -> Outcome {
    process::output("committed", &["--version"], root)
        .map(|_| ())
        .map_err(|_| "the `committed` binary is missing; run `just setup`".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phrases() -> Vec<String> {
        vec!["TODO".to_owned(), "Co-Authored-By: Claude".to_owned()]
    }

    #[test]
    fn feat_with_body_passes_and_without_body_fails() {
        let ok = "feat: Add client foundation\n\nCreates Tier-0 kernel and core.";
        assert_eq!(check_own(ok, &phrases()), Vec::<String>::new());

        let missing = check_own("feat: Add client foundation", &phrases());
        assert_eq!(missing.len(), 1);
        assert!(missing[0].contains("body"));
    }

    #[test]
    fn non_ascii_and_banned_phrases_fail() {
        let non_ascii = check_own("chore: Update \u{2192} arrow", &phrases());
        assert!(non_ascii.iter().any(|p| p.contains("ASCII")));

        let banned = check_own("fix: Repair queue\n\nTODO: clean up", &phrases());
        assert!(banned.iter().any(|p| p.contains("banned phrase `TODO`")));
    }
}
