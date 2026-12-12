//! `names`: every `FailureCode` and `LogEvent` declaration (`new` or `try_new`,
//! including raw string literals) outside tests is declared once across the
//! workspace and carries its crate prefix.

use super::metadata::Package;
use super::{Source, Violation};
use crate::lexer::{Kind, Token};

fn ident(token: &Token<'_>, name: &str) -> bool {
    token.kind == Kind::Ident && token.text == name
}

fn punct(token: &Token<'_>, text: &str) -> bool {
    token.kind == Kind::Punct && token.text == text
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Namespace {
    Event,
    Code,
}

impl Namespace {
    fn label(self) -> &'static str {
        match self {
            Self::Event => "log event",
            Self::Code => "failure code",
        }
    }

    fn of_type(type_name: &str) -> Option<Self> {
        match type_name {
            "LogEvent" => Some(Self::Event),
            "FailureCode" => Some(Self::Code),
            _ => None,
        }
    }
}

struct Declaration<'a> {
    namespace: Namespace,
    name: &'a str,
    line: usize,
}

pub(crate) fn is_test_path(path: &str) -> bool {
    path.split('/').any(|segment| segment == "tests")
        || path == "tests.rs"
        || path.ends_with("/tests.rs")
}

pub(crate) fn check(packages: &[Package], sources: &[Source<'_>]) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut declared: Vec<(String, Namespace, String, usize)> = Vec::new();
    for file in sources {
        if is_test_path(file.path) {
            continue;
        }
        let skip = test_items(&file.tokens);
        for declaration in declarations(&file.tokens, &skip) {
            let owner = owner_of(packages, file.path);
            let prefix = match owner.and_then(Package::crate_prefix) {
                None => {
                    let who = owner.map_or_else(
                        || "no package".to_owned(),
                        |package| format!("`{}`", package.dir),
                    );
                    violations.push(Violation::new(
                        "names",
                        file.path,
                        Some(declaration.line),
                        format!(
                            "a {} is declared here, but {who} has no crate prefix",
                            declaration.namespace.label()
                        ),
                    ));
                    continue;
                }
                Some(id) => format!("{id}."),
            };
            if !declaration.name.starts_with(prefix.as_str()) {
                violations.push(Violation::new(
                    "names",
                    file.path,
                    Some(declaration.line),
                    format!("`{}` must start with `{prefix}`", declaration.name),
                ));
            }
            if let Some((_, _, first_path, first_line)) =
                declared.iter().find(|(name, namespace, _, _)| {
                    *name == declaration.name && *namespace == declaration.namespace
                })
            {
                violations.push(Violation::new(
                    "names",
                    file.path,
                    Some(declaration.line),
                    format!(
                        "{} `{}` is already declared in {first_path}:{first_line}",
                        declaration.namespace.label(),
                        declaration.name
                    ),
                ));
            } else {
                declared.push((
                    declaration.name.to_owned(),
                    declaration.namespace,
                    file.path.to_owned(),
                    declaration.line,
                ));
            }
        }
    }
    violations
}

fn owner_of<'a>(packages: &'a [Package], path: &str) -> Option<&'a Package> {
    packages
        .iter()
        .filter(|package| path.starts_with(&format!("{}/", package.dir)))
        .max_by_key(|package| package.dir.len())
}

pub(crate) fn test_items(tokens: &[Token<'_>]) -> Vec<bool> {
    let mut skip = vec![false; tokens.len()];
    let mut index = 0;
    while let Some(window) = tokens.get(index..index + 7) {
        let [hash, open, cfg, lparen, test, rparen, close] = window else {
            break;
        };
        let is_cfg_test = punct(hash, "#")
            && punct(open, "[")
            && ident(cfg, "cfg")
            && punct(lparen, "(")
            && ident(test, "test")
            && punct(rparen, ")")
            && punct(close, "]");
        if !is_cfg_test {
            index += 1;
            continue;
        }
        let end = item_end(tokens, index + 7);
        for entry in skip.iter_mut().take(end + 1).skip(index) {
            *entry = true;
        }
        index = end + 1;
    }
    skip
}

fn item_end(tokens: &[Token<'_>], from: usize) -> usize {
    let mut depth = 0;
    let mut index = from;
    while let Some(token) = tokens.get(index) {
        if punct(token, "{") {
            depth += 1;
        } else if punct(token, "}") {
            depth -= 1;
            if depth == 0 {
                return index;
            }
        } else if depth == 0 && punct(token, ";") {
            return index;
        }
        index += 1;
    }
    tokens.len().saturating_sub(1)
}

fn declarations<'a>(tokens: &[Token<'a>], skip: &[bool]) -> Vec<Declaration<'a>> {
    let mut found = Vec::new();
    for (start, window) in tokens.windows(6).enumerate() {
        if skip.get(start).is_some_and(|skipped| *skipped) {
            continue;
        }
        let [first, second, third, fourth, fifth, sixth] = window else {
            continue;
        };
        let namespace = match Namespace::of_type(first.text) {
            Some(namespace) if first.kind == Kind::Ident => namespace,
            _ => continue,
        };
        let is_ctor = ident(fourth, "new") || ident(fourth, "try_new");
        if !punct(second, ":")
            || !punct(third, ":")
            || !is_ctor
            || !punct(fifth, "(")
            || sixth.kind != Kind::Str
        {
            continue;
        }
        found.push(Declaration {
            namespace,
            name: unquote(sixth.text),
            line: sixth.line,
        });
    }
    found
}

/// Extract inner string content from normal (`"..."`) or raw (`r#"..."#`) literals.
pub(crate) fn unquote(text: &str) -> &str {
    if let Some(rest) = text.strip_prefix('r') {
        let hashes = rest.bytes().take_while(|b| *b == b'#').count();
        if let Some(after_open) = rest.get(hashes..).and_then(|s| s.strip_prefix('"'))
            && after_open.len() > hashes
        {
            let tail_start = after_open.len() - hashes - 1;
            if after_open.as_bytes().get(tail_start) == Some(&b'"')
                && after_open
                    .as_bytes()
                    .get(tail_start + 1..)
                    .is_some_and(|suffix| suffix.iter().all(|b| *b == b'#'))
                && let Some(inner) = after_open.get(..tail_start)
            {
                return inner;
            }
        }
    }
    let inner = text.strip_prefix('"').unwrap_or(text);
    inner.strip_suffix('"').unwrap_or(inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::metadata::PackageKind;
    use crate::check::source;

    fn packages() -> Vec<Package> {
        vec![
            Package {
                name: "timbre-client-kernel".to_owned(),
                dir: "crates/kernel".to_owned(),
                kind: PackageKind::Kernel,
                deps: Vec::new(),
            },
            Package {
                name: "timbre-client-core".to_owned(),
                dir: "crates/core".to_owned(),
                kind: PackageKind::Core,
                deps: Vec::new(),
            },
        ]
    }

    #[test]
    fn enforces_prefix_uniqueness_try_new_raw_strings_and_skips_tests_rs() {
        let wrong = source(
            "crates/core/src/failures.rs",
            "pub const F: FailureCode = FailureCode::new(\"kernel.oops\");\n",
        );
        let violations = check(&packages(), &[wrong]);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].message.contains("must start with `core.`"));

        let raw_try = source(
            "crates/core/src/a.rs",
            "const E: Option<LogEvent> = LogEvent::try_new(r#\"kernel.sneaky\"#);\n",
        );
        let raw_violations = check(&packages(), &[raw_try]);
        assert_eq!(raw_violations.len(), 1);
        assert!(
            raw_violations[0]
                .message
                .contains("must start with `core.`")
        );

        let dup_a = source(
            "crates/core/src/a.rs",
            "pub const E: LogEvent = LogEvent::new(\"core.started\");\n",
        );
        let dup_b = source(
            "crates/core/src/b.rs",
            "pub const F: Option<LogEvent> = LogEvent::try_new(r\"core.started\");\n",
        );
        let dup_violations = check(&packages(), &[dup_a, dup_b]);
        assert_eq!(dup_violations.len(), 1);
        assert!(dup_violations[0].message.contains("already declared"));

        let test_mod = source(
            "crates/core/src/queue/tests.rs",
            "const X: LogEvent = LogEvent::new(\"kernel.fixture\");\n",
        );
        assert!(check(&packages(), &[test_mod]).is_empty());
    }
}
