//! Wrapper preventing credentials from leaking into logs or `Debug` dumps.

use std::fmt;

/// The single mask emitted by redacted formatting and logging.
pub const REDACTED: &str = "***";

/// Wraps tokens, device keys, and passwords so `Debug` and `Display` always
/// render `***`. Intentionally does not implement `PartialEq`.
#[derive(Clone)]
pub struct Secret<T>(T);

impl<T> Secret<T> {
    /// Wrap a secret value.
    pub fn new(value: T) -> Self {
        Self(value)
    }

    /// Borrow the underlying secret explicitly.
    pub fn expose(&self) -> &T {
        &self.0
    }

    /// Unwrap the underlying secret explicitly.
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> fmt::Debug for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

impl<T> fmt::Display for Secret<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_and_display_redact_contents() {
        let secret = Secret::new("tbk_live_top_secret");
        assert_eq!(format!("{secret:?}"), REDACTED);
        assert_eq!(format!("{secret}"), REDACTED);
        assert_eq!(*secret.expose(), "tbk_live_top_secret");
    }
}
