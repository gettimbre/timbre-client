//! `tiers`: Tier-0 crates and app composition roots stay external-free; every
//! direct external dependency of Tier-1, Tier-2, or xtask crates is listed in
//! `deps.allow` with a reason and must remain in use.

use super::Violation;
use super::metadata::{Package, PackageKind};

fn parse(allow_text: &str, violations: &mut Vec<Violation>) -> Vec<String> {
    let mut entries = Vec::new();
    for (number, line) in allow_text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(name) = parts.next() else { continue };
        let reason = parts.next();
        if name.contains('/') || reason.is_none() {
            violations.push(Violation::new(
                "tiers",
                "deps.allow",
                Some(number + 1),
                format!("`{trimmed}` is not `<crate> <reason>` with a non-empty reason"),
            ));
            continue;
        }
        entries.push(name.to_owned());
    }
    entries
}

fn may_have_external(kind: &PackageKind) -> bool {
    matches!(
        kind,
        PackageKind::Edge(_)
            | PackageKind::Backend(_)
            | PackageKind::Ui(_)
            | PackageKind::Ffi(_)
            | PackageKind::Xtask
    )
}

pub(crate) fn check(packages: &[Package], allow_text: &str) -> Vec<Violation> {
    let mut violations = Vec::new();
    let listed = parse(allow_text, &mut violations);

    for package in packages {
        let external_allowed = may_have_external(&package.kind);
        for dep in &package.deps {
            if dep.internal_dir.is_some() {
                continue;
            }
            if !external_allowed {
                violations.push(Violation::new(
                    "tiers",
                    &package.dir,
                    None,
                    format!(
                        "`{}` must not depend on external crate `{}`",
                        package.name, dep.name
                    ),
                ));
            } else if !listed.iter().any(|name| name == &dep.name) {
                violations.push(Violation::new(
                    "tiers",
                    &package.dir,
                    None,
                    format!("external crate `{}` is not listed in deps.allow", dep.name),
                ));
            }
        }
    }

    for name in &listed {
        let used = packages.iter().any(|package| {
            may_have_external(&package.kind)
                && package
                    .deps
                    .iter()
                    .any(|dep| dep.internal_dir.is_none() && dep.name == *name)
        });
        if !used {
            violations.push(Violation::new(
                "tiers",
                "deps.allow",
                None,
                format!("`{name}` is listed in deps.allow but no allowed package uses it"),
            ));
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::metadata::Dep;

    fn pkg(dir: &str, kind: PackageKind, external: &[&str]) -> Package {
        Package {
            name: dir.to_owned(),
            dir: dir.to_owned(),
            kind,
            deps: external
                .iter()
                .map(|dep| Dep {
                    name: (*dep).to_owned(),
                    internal_dir: None,
                })
                .collect(),
        }
    }

    #[test]
    fn forbids_external_in_tier0_and_checks_allowlist() {
        let allow = "gpui desktop rendering engine\nserde_json cargo metadata parsing\n";
        let ok = [
            pkg("crates/kernel", PackageKind::Kernel, &[]),
            pkg("crates/core", PackageKind::Core, &[]),
            pkg(
                "crates/ui_gpui",
                PackageKind::Ui("ui".to_owned()),
                &["gpui"],
            ),
            pkg("xtask", PackageKind::Xtask, &["serde_json"]),
        ];
        assert!(check(&ok, allow).is_empty());

        let bad_core = [pkg("crates/core", PackageKind::Core, &["serde_json"])];
        let violations = check(&bad_core, "serde_json reason\n");
        assert!(
            violations
                .iter()
                .any(|v| v.path == "crates/core" && v.message.contains("must not depend"))
        );
    }
}
