//! Repository checks (`cargo xtask check`): pure checks over workspace files
//! and cargo metadata.

pub(crate) mod banned;
mod docs;
mod graph;
mod metadata;
mod names;
mod root;
mod script;
mod server_codes;
mod size;
mod tiers;

use crate::Outcome;
use crate::lexer::Token;
use crate::{process, workspace};

/// A single repository rule violation.
#[derive(Debug)]
pub(crate) struct Violation {
    pub(crate) check: &'static str,
    pub(crate) path: String,
    pub(crate) line: Option<usize>,
    pub(crate) message: String,
}

impl Violation {
    pub(crate) fn new(
        check: &'static str,
        path: impl Into<String>,
        line: Option<usize>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            check,
            path: path.into(),
            line,
            message: message.into(),
        }
    }

    pub(crate) fn render(&self) -> String {
        match self.line {
            Some(line) => format!("{}:{line}: {}: {}", self.path, self.check, self.message),
            None => format!("{}: {}: {}", self.path, self.check, self.message),
        }
    }
}

/// A `.rs` file paired with its source text and lexer tokens.
pub(crate) struct Source<'a> {
    pub(crate) path: &'a str,
    pub(crate) text: &'a str,
    pub(crate) tokens: Vec<Token<'a>>,
}

pub(crate) fn run() -> Outcome<Vec<Violation>> {
    let root = workspace::root()?;
    let files = workspace::workspace_files(&root)?;
    let metadata_text = process::output(
        "cargo",
        &["metadata", "--format-version", "1", "--no-deps"],
        &root,
    )?;
    let value: serde_json::Value = serde_json::from_str(&metadata_text)
        .map_err(|error| format!("cannot parse cargo metadata: {error}"))?;
    let packages = metadata::parse(&value, &root)?;
    let allow_text = workspace::read(&root, "deps.allow")?;
    let banned_list = banned::parse(&workspace::read(&root, banned::PATH)?);

    let mut rust: Vec<(String, String)> = Vec::new();
    let mut agents_owned: Vec<(String, String)> = Vec::new();
    #[expect(
        clippy::case_sensitive_file_extension_comparisons,
        reason = "git tracks paths with exact lowercase .rs suffix"
    )]
    for path in &files {
        if path.ends_with(".rs") {
            rust.push((path.clone(), workspace::read(&root, path)?));
        } else if path.ends_with("AGENTS.md") {
            agents_owned.push((path.clone(), workspace::read(&root, path)?));
        }
    }
    let agents: Vec<(&str, &str)> = agents_owned
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();

    let mut violations = Vec::new();
    let mut sources: Vec<Source<'_>> = Vec::new();
    for (path, text) in &rust {
        match crate::lexer::tokenize(text) {
            Ok(tokens) => sources.push(Source { path, text, tokens }),
            Err(message) => violations.push(Violation::new("lexer", path.clone(), None, message)),
        }
    }

    violations.extend(root::check(&files));
    violations.extend(size::check(&sources));
    violations.extend(graph::check(&packages));
    violations.extend(tiers::check(&packages, &allow_text));
    violations.extend(docs::check(&agents, &packages));
    violations.extend(names::check(&packages, &sources));
    violations.extend(banned::check(&banned_list, &sources));
    violations.extend(script::check(&sources));
    violations.extend(server_codes::check(&sources));

    violations.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then(a.line.unwrap_or(0).cmp(&b.line.unwrap_or(0)))
    });
    Ok(violations)
}

#[cfg(test)]
pub(crate) fn source<'a>(path: &'a str, text: &'a str) -> Source<'a> {
    Source {
        path,
        text,
        tokens: crate::lexer::tokenize(text).unwrap(),
    }
}
