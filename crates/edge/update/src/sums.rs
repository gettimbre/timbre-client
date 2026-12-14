//! `SHA256SUMS.txt` as written by `sha256sum`: `<64 hex>  <name>` or
//! `<64 hex> *<name>`, one file per line.

use crate::events::failures;
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};

/// Largest `SHA256SUMS.txt` accepted.
pub(crate) const MAX_SUMS_BYTES: usize = 64 * 1024;

fn invalid(detail: impl Into<String>) -> Box<ClientFailure> {
    Box::new(
        ClientFailure::new(
            failures::SUMS_INVALID,
            RecoveryKind::Internal,
            "The release checksum list is not usable.",
        )
        .with_detail(detail.into()),
    )
}

/// Parsed checksum list; names are unique.
#[derive(Clone, Debug, Default)]
pub struct Sums {
    entries: Vec<(String, String)>,
}

impl Sums {
    /// Parse the whole file; one bad line rejects it.
    ///
    /// # Errors
    /// Returns `update.sums_invalid` for a malformed line, a duplicate name,
    /// or a name that is not a plain file name.
    pub fn parse(text: &str) -> Fallible<Self> {
        let mut entries: Vec<(String, String)> = Vec::new();
        for (idx, raw) in text.lines().enumerate() {
            let line = raw.strip_suffix('\r').unwrap_or(raw);
            if line.trim().is_empty() {
                continue;
            }
            let (digest, rest) = line
                .split_once(' ')
                .ok_or_else(|| invalid(format!("line {}", idx + 1)))?;
            let name = rest
                .strip_prefix(' ')
                .or_else(|| rest.strip_prefix('*'))
                .ok_or_else(|| invalid(format!("line {}", idx + 1)))?;
            if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid(format!("digest on line {}", idx + 1)));
            }
            if !plain_name(name) {
                return Err(invalid(format!("name on line {}", idx + 1)));
            }
            if entries.iter().any(|(known, _)| known == name) {
                return Err(invalid(format!("duplicate {name}")));
            }
            entries.push((name.to_owned(), digest.to_ascii_lowercase()));
        }
        if entries.is_empty() {
            return Err(invalid("empty"));
        }
        Ok(Self { entries })
    }

    /// Lowercase hex digest listed for `name`.
    pub fn digest_of(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, digest)| digest.as_str())
    }

    /// Every listed file name, in file order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(name, _)| name.as_str())
    }
}

fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// Compare two hex digests without an early exit on the first differing byte.
pub fn digests_match(expected: &str, actual: &str) -> bool {
    let left = expected.as_bytes();
    let right = actual.as_bytes();
    if left.len() != right.len() {
        return false;
    }
    let diff = left.iter().zip(right).fold(0u8, |acc, (a, b)| {
        acc | (a.to_ascii_lowercase() ^ b.to_ascii_lowercase())
    });
    std::hint::black_box(diff) == 0
}

#[cfg(test)]
mod tests {
    use super::{Sums, digests_match};

    const A: &str = "f77dc6acc94091be3bbebe8ea01af5f03d36a570900f2b9344d44dfd5754e303";

    #[test]
    fn reads_both_sha256sum_spellings() {
        let text = format!(
            "{A}  timbre-desktop-v0.1.3-x86_64-pc-windows-msvc.zip\r\n{} *timbre-desktop-v0.1.3-aarch64-apple-darwin.tar.gz\n",
            A.to_ascii_uppercase()
        );
        let sums = Sums::parse(&text).unwrap();
        assert_eq!(
            sums.digest_of("timbre-desktop-v0.1.3-x86_64-pc-windows-msvc.zip"),
            Some(A)
        );
        assert_eq!(
            sums.digest_of("timbre-desktop-v0.1.3-aarch64-apple-darwin.tar.gz"),
            Some(A)
        );
        assert_eq!(sums.names().count(), 2);
    }

    #[test]
    fn rejects_paths_duplicates_and_short_digests() {
        for bad in [
            format!("{A}  ../timbre-desktop.zip"),
            format!("{A}  sub/timbre-desktop.zip"),
            format!("{A}  C:timbre.zip"),
            format!("{A}  a.zip\n{A}  a.zip"),
            "abc  a.zip".to_owned(),
            format!("{A} a.zip"),
            String::new(),
        ] {
            assert!(Sums::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn digest_compare_is_exact() {
        assert!(digests_match(A, &A.to_ascii_uppercase()));
        let mut other = A.to_owned();
        other.replace_range(63..64, "4");
        assert!(!digests_match(A, &other));
        assert!(!digests_match(A, &A[..63]));
    }
}
