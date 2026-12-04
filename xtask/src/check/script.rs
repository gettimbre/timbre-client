//! `script`: comments and identifiers must be ASCII outside `fixtures/`.

use super::{Source, Violation};
use crate::lexer::Kind;

pub(crate) fn check(sources: &[Source<'_>]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for file in sources {
        if file.path.split('/').any(|segment| segment == "fixtures") {
            continue;
        }
        for token in &file.tokens {
            if !matches!(
                token.kind,
                Kind::LineComment | Kind::BlockComment | Kind::Ident
            ) {
                continue;
            }
            if !token.text.is_ascii() {
                violations.push(Violation::new(
                    "script",
                    file.path,
                    Some(token.line),
                    "comments and identifiers must be ASCII".to_owned(),
                ));
            }
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::source;

    #[test]
    fn rejects_non_ascii_comments_and_allows_string_fixtures() {
        let bad = source("a.rs", "// \u{0451}\n");
        let good = source("a.rs", "const FOLD: &str = \"\u{0451}\";\n");
        assert_eq!(check(&[bad]).len(), 1);
        assert!(check(&[good]).is_empty());
    }
}
