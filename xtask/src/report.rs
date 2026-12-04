//! The single stderr sink used by xtask commands.

use std::io::Write;

/// Print one line to stderr. Write failures are ignored so a closed pipe never
/// changes the exit status of a check that already completed.
pub(crate) fn line(text: &str) {
    let stderr = std::io::stderr();
    let mut sink = stderr.lock();
    let _ = writeln!(sink, "{text}");
}
