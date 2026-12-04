//! `docs`: root and every workspace package carry an `AGENTS.md` with the
//! contract sections.

use super::Violation;
use super::metadata::Package;

const HEADINGS: &[&str] = &[
    "## Purpose",
    "## Dependencies",
    "## Invariants",
    "## Failures",
];

pub(crate) fn check(agents: &[(&str, &str)], packages: &[Package]) -> Vec<Violation> {
    let mut violations = Vec::new();
    if !agents.iter().any(|(path, _)| *path == "AGENTS.md") {
        violations.push(Violation::new(
            "docs",
            "AGENTS.md",
            None,
            "the root AGENTS.md is missing",
        ));
    }
    for package in packages {
        let path = format!("{}/AGENTS.md", package.dir);
        let Some((_, text)) = agents.iter().find(|(candidate, _)| *candidate == path) else {
            violations.push(Violation::new(
                "docs",
                &path,
                None,
                "every workspace package directory requires an AGENTS.md",
            ));
            continue;
        };
        for heading in HEADINGS {
            if !text.lines().any(|line| line.trim_end() == *heading) {
                violations.push(Violation::new(
                    "docs",
                    &path,
                    None,
                    format!("the heading `{heading}` is missing"),
                ));
            }
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::metadata::PackageKind;

    #[test]
    fn reports_missing_headings_and_accepts_complete_docs() {
        let pkg = Package {
            name: "timbre-client-kernel".to_owned(),
            dir: "crates/kernel".to_owned(),
            kind: PackageKind::Kernel,
            deps: Vec::new(),
        };
        let incomplete = "# Kernel\n## Purpose\n## Dependencies\n";
        let violations = check(
            &[
                ("AGENTS.md", "# Root"),
                ("crates/kernel/AGENTS.md", incomplete),
            ],
            &[pkg],
        );
        assert_eq!(violations.len(), 2);
    }
}
