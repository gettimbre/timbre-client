//! Strong opaque identifiers for servers and catalog entities.

use std::fmt;

/// Maximum UTF-8 byte length accepted for any opaque identifier.
pub const MAX_ID_BYTES: usize = 256;

/// Returned when an identifier is empty, too long, or contains forbidden bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidId;

impl fmt::Display for InvalidId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid identifier")
    }
}

impl std::error::Error for InvalidId {}

const fn is_format_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{ad}'
            | '\u{600}'..='\u{605}'
            | '\u{61c}'
            | '\u{6dd}'
            | '\u{70f}'
            | '\u{890}'..='\u{891}'
            | '\u{8e2}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{110bd}'
            | '\u{110cd}'
            | '\u{13430}'..='\u{1343f}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0001}'
            | '\u{e0020}'..='\u{e007f}'
    )
}

/// Validate that `value` is a safe non-empty opaque identifier.
pub fn is_valid_id(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value.len() <= MAX_ID_BYTES
        && !value.chars().any(|ch| {
            ch.is_whitespace()
                || ch.is_control()
                || is_format_char(ch)
                || matches!(ch, '\u{2028}' | '\u{2029}')
        })
}

macro_rules! define_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            /// Construct a validated identifier.
            ///
            /// # Errors
            /// Returns [`InvalidId`] when `raw` is empty, longer than
            /// [`MAX_ID_BYTES`], or contains whitespace, control, or format
            /// characters.
            pub fn new(raw: impl Into<String>) -> Result<Self, InvalidId> {
                let value = raw.into();
                if is_valid_id(&value) {
                    Ok(Self(value))
                } else {
                    Err(InvalidId)
                }
            }

            /// Borrow the underlying identifier string.
            pub fn as_str(&self) -> &str {
                self.0.as_str()
            }

            /// Consume this wrapper and return the inner string.
            pub fn into_inner(self) -> String {
                self.0
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                self.as_str()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

define_id!(
    /// Identifier of a configured server profile.
    ServerId
);
define_id!(
    /// Identifier of a catalog track.
    TrackId
);
define_id!(
    /// Identifier of a catalog album.
    AlbumId
);
define_id!(
    /// Identifier of a catalog artist.
    ArtistId
);
define_id!(
    /// Identifier of a playlist.
    PlaylistId
);
define_id!(
    /// Identifier of a scanned library folder.
    FolderId
);
define_id!(
    /// Identifier of a cover artwork asset.
    ArtId
);

impl TrackId {
    /// Returns `true` when this track belongs to an external provider (`<provider>~<native>`).
    pub fn is_remote(&self) -> bool {
        self.as_str().contains('~')
    }

    /// Extract the `<provider>` prefix from a federated track id, or `None` for local tracks.
    pub fn provider_id(&self) -> Option<&str> {
        self.as_str()
            .split_once('~')
            .map(|(provider, _)| provider)
            .filter(|provider| !provider.is_empty())
    }
}

// An empty provider prefix never names a real remote id, so this cannot collide.
const UNKNOWN_ALBUM: &str = "~none";

impl AlbumId {
    /// Placeholder for tracks with no known album; never sent to a server.
    pub fn unknown() -> Self {
        Self(UNKNOWN_ALBUM.to_owned())
    }

    /// Whether this is the [`AlbumId::unknown`] placeholder.
    pub fn is_unknown(&self) -> bool {
        self.0 == UNKNOWN_ALBUM
    }
}

impl ArtId {
    /// Returns `true` when this artwork id targets a server-hashed remote asset (`pa~<32-hex>`).
    pub fn is_remote(&self) -> bool {
        self.as_str().starts_with("pa~")
    }
}

/// Derive a deterministic storage-safe [`ServerId`] (`^[a-z0-9_-]{1,64}$`)
/// from a server base URL, appending a 12-char hex digest of the canonical
/// normalized URL (`scheme://authority/path`) so scheme, path, and long-hostname
/// variants never collide.
pub fn derive_server_id(base_url: &str) -> ServerId {
    let trimmed = base_url.trim().trim_end_matches('/');
    let (scheme, rest) = match trimmed.find("://") {
        Some(idx) => (
            trimmed.get(..idx).unwrap_or("https"),
            trimmed.get(idx + 3..).unwrap_or(""),
        ),
        None => ("https", trimmed),
    };
    let (authority, path) = match rest.find('/') {
        Some(idx) => (
            rest.get(..idx).unwrap_or("server"),
            rest.get(idx..).unwrap_or("").trim_end_matches('/'),
        ),
        None => (rest, ""),
    };
    let canonical = format!(
        "{}://{}{}",
        scheme.to_ascii_lowercase(),
        authority.to_ascii_lowercase(),
        path
    );
    let digest = fnv1a_avalanche_64(canonical.as_bytes());
    let suffix = format!("{:012x}", digest & 0xFFFF_FFFF_FFFF);

    let mut slug = String::from("srv-");
    for ch in authority.chars() {
        if slug.len() >= 44 {
            break;
        }
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            slug.push(lower);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    while slug.ends_with('-') && slug.len() > 4 {
        slug.pop();
    }
    if slug.len() <= 4 {
        slug.push_str("local");
    }
    slug.push('-');
    slug.push_str(&suffix);
    ServerId::new(slug).unwrap_or_else(|_| ServerId("srv-local".to_owned()))
}

fn fnv1a_avalanche_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ids_and_rejects_whitespace_controls_and_bidi() {
        let id = TrackId::new("tr-42").expect("valid track id");
        assert_eq!(id.as_str(), "tr-42");
        assert_eq!(format!("{id}"), "tr-42");

        for bad in [
            "",
            ".",
            "..",
            " ",
            "tr 1",
            "tr\n1",
            "tr\u{202e}1",
            "tr\u{200b}1",
        ] {
            assert_eq!(TrackId::new(bad), Err(InvalidId), "must reject {bad:?}");
        }
        let too_long = "a".repeat(MAX_ID_BYTES + 1);
        assert_eq!(AlbumId::new(too_long), Err(InvalidId));
    }
}
