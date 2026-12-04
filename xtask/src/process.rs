//! Subprocess helpers for git, cargo, and external gate binaries.

use crate::Outcome;
use std::path::Path;
use std::process::{Command, Stdio};

pub(crate) fn run(program: &str, args: &[&str], dir: &Path) -> Outcome {
    let rendered = format!("`{program} {}`", args.join(" "));
    let status = Command::new(program)
        .args(args)
        .current_dir(dir)
        // Cargo sets CARGO_PKG_NAME=xtask when invoking us; remove it so nested
        // cargo subcommands do not misdetect their own package.
        .env_remove("CARGO_PKG_NAME")
        .status()
        .map_err(|error| format!("{rendered} failed to start: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{rendered} exited with {status}"))
    }
}

pub(crate) fn output(program: &str, args: &[&str], dir: &Path) -> Outcome<String> {
    let rendered = format!("`{program} {}`", args.join(" "));
    let child = Command::new(program)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("{rendered} failed to start: {error}"))?;
    if !child.status.success() {
        let detail = String::from_utf8_lossy(&child.stderr);
        return Err(format!(
            "{rendered} exited with {}: {}",
            child.status,
            detail.trim()
        ));
    }
    String::from_utf8(child.stdout)
        .map_err(|error| format!("{rendered} wrote invalid UTF-8: {error}"))
}
