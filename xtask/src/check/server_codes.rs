//! `server_codes`: a Timbre server failure code written as a string literal
//! must come from `crates/kernel/src/server_code.rs`, so one server change is
//! wired in one place. Tests may spell codes out to fake server answers.

use super::names::{is_test_path, test_items, unquote};
use super::{Source, Violation};
use crate::lexer::Kind;

const HOME: &str = "crates/kernel/src/server_code.rs";

/// Server modules whose codes the client acts on; no client crate uses these
/// as its own prefix.
const SERVER_MODULES: [&str; 7] = [
    "api",
    "fetch",
    "library",
    "playlists",
    "plugin",
    "providers",
    "stream",
];

fn is_server_code(text: &str) -> bool {
    let Some((module, name)) = text.split_once('.') else {
        return false;
    };
    SERVER_MODULES.contains(&module)
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub(crate) fn check(sources: &[Source<'_>]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for file in sources {
        if file.path == HOME || file.path.starts_with("xtask/") || is_test_path(file.path) {
            continue;
        }
        let skip = test_items(&file.tokens);
        for (token, skipped) in file.tokens.iter().zip(skip) {
            if skipped || token.kind != Kind::Str {
                continue;
            }
            let text = unquote(token.text);
            if is_server_code(text) {
                violations.push(Violation::new(
                    "server_codes",
                    file.path,
                    Some(token.line),
                    format!("server code `{text}` belongs in {HOME}"),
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
    fn flags_server_codes_outside_their_home_and_tests() {
        let bad = source(
            "crates/core/src/recovery.rs",
            "fn f(c: &str) -> bool { c == \"plugin.relink_required\" || c.starts_with(\"fetch.\") }\n",
        );
        assert_eq!(check(&[bad]).len(), 2);

        let home = source(HOME, "pub const X: &str = \"plugin.timeout\";\n");
        let own = source(
            "crates/core/src/a.rs",
            "const E: FailureCode = FailureCode::new(\"core.thing\");\nconst P: &str = \"auth.pending\";\n",
        );
        let test_mod = source(
            "crates/core/src/a.rs",
            "#[cfg(test)]\nmod tests {\n    const C: &str = \"api.unavailable\";\n}\n",
        );
        let test_file = source(
            "crates/core/tests/a.rs",
            "const C: &str = \"api.unavailable\";\n",
        );
        let prose = source(
            "crates/core/src/a.rs",
            "const M: &str = \"Use the api. Retry.\";\n",
        );
        assert!(check(&[home, own, test_mod, test_file, prose]).is_empty());
    }
}
