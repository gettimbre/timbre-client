//! `root`: only agreed top-level entries live at the repository root.

use super::Violation;

const ALLOWED: &[&str] = &[
    ".cargo",
    ".github",
    ".githooks",
    ".gitignore",
    "AGENTS.md",
    "CHANGELOG.md",
    "Cargo.lock",
    "Cargo.toml",
    "LICENSE",
    "README.md",
    "apps",
    "clippy.toml",
    "committed.toml",
    "crates",
    "deny.toml",
    "deps.allow",
    "docs",
    "install.ps1",
    "install.sh",
    "justfile",
    "rust-toolchain.toml",
    "rustfmt.toml",
    "typos.toml",
    "xtask",
];

pub(crate) fn check(files: &[String]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for path in files {
        let first = path.split('/').next().unwrap_or(path);
        if !ALLOWED.contains(&first) {
            violations.push(Violation::new(
                "root",
                path.clone(),
                None,
                format!(
                    "the root entry `{first}` is not in the allowlist of xtask/src/check/root.rs"
                ),
            ));
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stray_root_file_is_reported() {
        let files = vec![
            "notes.md".to_owned(),
            "apps/timbre-desktop/Cargo.toml".to_owned(),
        ];
        let violations = check(&files);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].path, "notes.md");
    }
}
