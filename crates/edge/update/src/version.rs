//! `MAJOR.MINOR.PATCH[-pre]` versions as published in release tags.

use crate::events::failures;
use std::cmp::Ordering;
use std::fmt;
use timbre_client_kernel::{ClientFailure, Fallible, RecoveryKind};

const MAX_TEXT: usize = 64;

/// A semantic version; build metadata is not accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<String>,
}

impl Version {
    /// Parse `1.2.3`, `v1.2.3`, or `1.2.3-rc.1`.
    ///
    /// # Errors
    /// Returns `update.bad_version` for anything else.
    pub fn parse(text: &str) -> Fallible<Self> {
        Self::try_parse(text).ok_or_else(|| {
            Box::new(ClientFailure::new(
                failures::BAD_VERSION,
                RecoveryKind::Internal,
                "The release version is not readable.",
            ))
        })
    }

    fn try_parse(text: &str) -> Option<Self> {
        if text.is_empty() || text.len() > MAX_TEXT {
            return None;
        }
        let body = text.strip_prefix('v').unwrap_or(text);
        let (core, pre) = match body.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (body, None),
        };
        let mut parts = core.split('.');
        let major = number(parts.next()?)?;
        let minor = number(parts.next()?)?;
        let patch = number(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre {
            None => None,
            Some(pre) if valid_pre(pre) => Some(pre.to_owned()),
            Some(_) => return None,
        };
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    /// Release tag spelling, `v1.2.3`.
    pub fn tag(&self) -> String {
        format!("v{self}")
    }
}

fn number(part: &str) -> Option<u64> {
    if part.is_empty() || part.len() > 9 || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if part.len() > 1 && part.starts_with('0') {
        return None;
    }
    part.parse().ok()
}

fn valid_pre(pre: &str) -> bool {
    !pre.is_empty()
        && pre.split('.').all(|ident| {
            !ident.is_empty()
                && ident
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn cmp_pre(a: &str, b: &str) -> Ordering {
    let mut left = a.split('.');
    let mut right = b.split('.');
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => cmp_pre(a, b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.pre {
            write!(f, "-{pre}")?;
        }
        Ok(())
    }
}

/// `true` when `latest` parses and is strictly newer than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (Version::try_parse(latest), Version::try_parse(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{Version, is_newer};

    #[test]
    fn orders_numerically_and_puts_prereleases_first() {
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(is_newer("v0.2.0", "0.1.99"));
        assert!(is_newer("0.1.4", "0.1.4-rc.2"));
        assert!(is_newer("0.1.4-rc.10", "0.1.4-rc.9"));
        assert!(!is_newer("0.1.3", "0.1.3"));
        assert!(!is_newer("0.1.2", "0.1.3"));
        assert!(!is_newer("garbage", "0.1.3"));
    }

    #[test]
    fn refuses_odd_spellings() {
        for bad in [
            "",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.2.3+build",
            "1.2.3-",
            "1.2.3-a..b",
            "v",
            "1.2.x",
            "1.2.3-\u{2013}",
            "../1.2.3",
        ] {
            assert!(Version::parse(bad).is_err(), "{bad}");
        }
        assert_eq!(
            Version::parse("v1.2.3-rc.1").map(|v| v.tag()).ok(),
            Some("v1.2.3-rc.1".to_owned())
        );
    }
}
