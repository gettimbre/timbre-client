//! `size`: every `.rs` file is at most 400 lines.

use super::{Source, Violation};

pub(crate) const MAX_LINES: usize = 400;

pub(crate) fn check(sources: &[Source<'_>]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for file in sources {
        let counted = file.text.lines().count();
        if counted > MAX_LINES {
            violations.push(Violation::new(
                "size",
                file.path,
                Some(counted),
                format!("{counted} lines, at most {MAX_LINES}"),
            ));
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::source;

    #[test]
    fn enforces_400_line_ceiling() {
        let exact_text = "fn f() {}\n".repeat(400);
        let over_text = "fn f() {}\n".repeat(401);
        let exact = source("ok.rs", &exact_text);
        let over = source("big.rs", &over_text);
        assert!(check(&[exact]).is_empty());
        assert_eq!(check(&[over]).len(), 1);
    }
}
