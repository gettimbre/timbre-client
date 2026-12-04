//! `graph`: enforce layered dependency boundaries across client tiers.
//!
//! Tier 0 (`kernel`, `core`): `kernel` has zero workspace deps; `core` depends
//! only on `kernel`.
//! Tier 1 (`edge/*`, `backends/*`): depend only on `kernel` and `edge/*`.
//! Tier 2 (`ui_gpui`, `ffi_mobile`): UI depends on `kernel`, `core`, `edge/*`;
//! FFI may also wire `backends/*`.
//! Apps (`apps/*`): composition roots wiring any workspace crate.
//! Tooling (`xtask`): zero workspace deps.

use super::Violation;
use super::metadata::{Package, PackageKind};

pub(crate) fn check(packages: &[Package]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for package in packages {
        if package.kind == PackageKind::Unknown {
            violations.push(Violation::new(
                "graph",
                &package.dir,
                None,
                format!("`{}` is outside the client tier directories", package.name),
            ));
            continue;
        }
        for dep in &package.deps {
            let Some(dir) = &dep.internal_dir else {
                continue;
            };
            let Some(target) = packages.iter().find(|candidate| candidate.dir == *dir) else {
                violations.push(Violation::new(
                    "graph",
                    &package.dir,
                    None,
                    format!(
                        "`{}` depends on `{dir}`, which is not a workspace package",
                        package.name
                    ),
                ));
                continue;
            };
            if !edge_allowed(&package.kind, &target.kind) {
                violations.push(Violation::new(
                    "graph",
                    &package.dir,
                    None,
                    format!(
                        "{} must not depend on {}",
                        describe(&package.kind),
                        describe(&target.kind)
                    ),
                ));
            }
        }
    }
    violations
}

fn edge_allowed(from: &PackageKind, to: &PackageKind) -> bool {
    match from {
        PackageKind::Kernel | PackageKind::Xtask | PackageKind::Unknown => false,
        PackageKind::Core => matches!(to, PackageKind::Kernel),
        PackageKind::Edge(_) | PackageKind::Backend(_) => {
            matches!(to, PackageKind::Kernel | PackageKind::Edge(_))
        }
        PackageKind::Ui(_) => {
            matches!(
                to,
                PackageKind::Kernel | PackageKind::Core | PackageKind::Edge(_)
            )
        }
        PackageKind::Ffi(_) => matches!(
            to,
            PackageKind::Kernel
                | PackageKind::Core
                | PackageKind::Edge(_)
                | PackageKind::Backend(_)
        ),
        PackageKind::App(_) => matches!(
            to,
            PackageKind::Kernel
                | PackageKind::Core
                | PackageKind::Edge(_)
                | PackageKind::Backend(_)
                | PackageKind::Ui(_)
        ),
    }
}

fn describe(kind: &PackageKind) -> String {
    match kind {
        PackageKind::Kernel => "the kernel".to_owned(),
        PackageKind::Core => "core".to_owned(),
        PackageKind::Edge(name) => format!("edge crate `{name}`"),
        PackageKind::Backend(name) => format!("backend `{name}`"),
        PackageKind::Ui(name) => format!("UI crate `{name}`"),
        PackageKind::Ffi(name) => format!("FFI crate `{name}`"),
        PackageKind::App(name) => format!("app `{name}`"),
        PackageKind::Xtask => "xtask".to_owned(),
        PackageKind::Unknown => "an unknown package".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::metadata::Dep;

    fn pkg(dir: &str, kind: PackageKind, deps: &[&str]) -> Package {
        Package {
            name: dir.to_owned(),
            dir: dir.to_owned(),
            kind,
            deps: deps
                .iter()
                .map(|dep| Dep {
                    name: (*dep).to_owned(),
                    internal_dir: Some((*dep).to_owned()),
                })
                .collect(),
        }
    }

    #[test]
    fn layered_workspace_passes_and_upward_edges_fail() {
        let valid = vec![
            pkg("crates/kernel", PackageKind::Kernel, &[]),
            pkg("crates/core", PackageKind::Core, &["crates/kernel"]),
            pkg(
                "crates/ui_gpui",
                PackageKind::Ui("ui".to_owned()),
                &["crates/kernel", "crates/core"],
            ),
            pkg(
                "apps/timbre-desktop",
                PackageKind::App("timbre-desktop".to_owned()),
                &["crates/ui_gpui"],
            ),
            pkg("xtask", PackageKind::Xtask, &[]),
        ];
        assert!(check(&valid).is_empty());

        let broken = vec![
            pkg("crates/kernel", PackageKind::Kernel, &[]),
            pkg("crates/core", PackageKind::Core, &["crates/ui_gpui"]),
            pkg("crates/ui_gpui", PackageKind::Ui("ui".to_owned()), &[]),
        ];
        let violations = check(&broken);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].path, "crates/core");
    }
}
