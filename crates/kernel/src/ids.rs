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
