//! Workspace package classification from `cargo metadata`.

use crate::Outcome;
use crate::workspace;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PackageKind {
    Kernel,
    Core,
    Edge(String),
    Backend(String),
    Ui(String),
    Ffi(String),
    App(String),
    Xtask,
    Unknown,
}

#[derive(Debug)]
pub(crate) struct Dep {
    pub(crate) name: String,
    pub(crate) internal_dir: Option<String>,
}

#[derive(Debug)]
pub(crate) struct Package {
    pub(crate) name: String,
    pub(crate) dir: String,
    pub(crate) kind: PackageKind,
    pub(crate) deps: Vec<Dep>,
}

impl Package {
    /// Prefix required for every `FailureCode` and `LogEvent` declared inside
    /// this package.
    pub(crate) fn crate_prefix(&self) -> Option<&str> {
        match &self.kind {
            PackageKind::Kernel => Some("kernel"),
            PackageKind::Core => Some("core"),
            PackageKind::Edge(name)
            | PackageKind::Backend(name)
            | PackageKind::Ui(name)
            | PackageKind::Ffi(name) => Some(name),
            PackageKind::App(name) => Some(name.strip_prefix("timbre-").unwrap_or(name)),
            PackageKind::Xtask | PackageKind::Unknown => None,
        }
    }
}

pub(crate) fn parse(value: &serde_json::Value, root: &Path) -> Outcome<Vec<Package>> {
    let packages = value
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "cargo metadata has no `packages` array".to_owned())?;
    let mut parsed = Vec::new();
    for entry in packages {
        let name = string_field(entry, "name")?;
        let manifest = string_field(entry, "manifest_path")?;
        let dir = workspace::relative(root, &PathBuf::from(&manifest))
            .and_then(|path| path.strip_suffix("/Cargo.toml").map(str::to_owned))
            .ok_or_else(|| {
                format!("`{name}` has a manifest outside the workspace: `{manifest}`")
            })?;
        let kind = kind_of(&dir);
        let mut deps = Vec::new();
        let empty: Vec<serde_json::Value> = Vec::new();
        for dep in entry
            .get("dependencies")
            .and_then(serde_json::Value::as_array)
            .unwrap_or(&empty)
        {
            let dep_name = string_field(dep, "name")?;
            let internal_dir = dep
                .get("path")
                .and_then(serde_json::Value::as_str)
                .and_then(|path| workspace::relative(root, &PathBuf::from(path)));
            deps.push(Dep {
                name: dep_name,
                internal_dir,
            });
        }
        parsed.push(Package {
            name,
            dir,
            kind,
            deps,
        });
    }
    Ok(parsed)
}

fn string_field(value: &serde_json::Value, key: &str) -> Outcome<String> {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("cargo metadata entry has no string field `{key}`"))
}

fn kind_of(dir: &str) -> PackageKind {
    if dir == "crates/kernel" {
        return PackageKind::Kernel;
    }
    if dir == "crates/core" {
        return PackageKind::Core;
    }
    if dir == "crates/ui_gpui" {
        return PackageKind::Ui("ui".to_owned());
    }
    if dir == "crates/ffi_mobile" {
        return PackageKind::Ffi("ffi".to_owned());
    }
    if dir == "xtask" {
        return PackageKind::Xtask;
    }
    if let Some(name) = one_segment(dir.strip_prefix("crates/edge/")) {
        return PackageKind::Edge(name.to_owned());
    }
    if let Some(name) = one_segment(dir.strip_prefix("crates/backends/")) {
        return PackageKind::Backend(name.to_owned());
    }
    if let Some(name) = one_segment(dir.strip_prefix("apps/")) {
        return PackageKind::App(name.to_owned());
    }
    PackageKind::Unknown
}

fn one_segment(rest: Option<&str>) -> Option<&str> {
    rest.filter(|segment| !segment.is_empty() && !segment.contains('/'))
}
