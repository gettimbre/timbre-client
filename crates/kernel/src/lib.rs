//! Tier-0 client domain contracts, identifiers, atomic playback clock, and
//! port traits.
//!
//! `timbre-client-kernel` depends strictly on the Rust standard library.

pub mod clock;
pub mod failure;
pub mod ids;
pub mod log;
pub mod model;
pub mod model_media;
mod names;
pub mod ports;
pub mod secret;
pub mod sync;
pub mod visual;

pub use clock::{ClockSnapshot, PlaybackClock, PlaybackState};
pub use failure::{ClientFailure, FailureCode, Fallible, RecoveryKind};
pub use ids::{AlbumId, ArtId, ArtistId, FolderId, InvalidId, PlaylistId, ServerId, TrackId};
pub use log::{Level, LogEvent, LogValue, Logger, NoopLogger, Value};
pub use model::{
    Album, Artist, Bookmark, CompilationKind, Credit, DiscTitle, ExplicitStatus, FolderEntry,
    ItemDate, LyricsLine, LyricsTrack, Movement, PlayQueue, Playlist, PlaylistSummary, ReplayGain,
    Track, WordCue,
};
pub use model_media::{
    AuthMode, Capabilities, StreamDecision, StreamSource, TranscodeCodec, TranscodeTarget,
};
pub use ports::{
    AudioDsp, Backend, CacheStore, ClientMediaCaps, CredentialStore, OsMedia, OsMediaMetadata,
};
pub use secret::{REDACTED, Secret};
pub use sync::SyncCursor;
pub use visual::{Rgb, SmokedPalette, SphereMode, ThemeMode};
