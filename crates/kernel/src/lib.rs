//! Tier-0 client domain contracts, identifiers, atomic playback clock, and
//! port traits.
//!
//! `timbre-client-kernel` depends strictly on the Rust standard library.

pub mod clock;
mod clock_types;
pub mod failure;
pub mod ids;
pub mod log;
pub mod model;
pub mod model_audio;
pub mod model_browse;
pub mod model_diagnostics;
pub mod model_federation;
pub mod model_media;
pub mod model_outbox;
pub mod model_sync;
pub mod model_updates;
mod names;
pub mod ports;
pub mod redact;
mod redact_places;
pub mod search;
pub mod secret;
pub mod server_code;
pub mod sort;
pub mod sync;
pub mod visual;

pub use clock::{ClockAdvance, ClockSnapshot, PlaybackClock, PlaybackState};
pub use failure::{ClientFailure, FailureCode, Fallible, RecoveryKind, TlsMismatch};
pub use ids::{
    AlbumId, ArtId, ArtistId, FolderId, InvalidId, PlaylistId, ServerId, TrackId, derive_server_id,
    is_valid_id,
};
pub use log::{Level, LogEvent, LogValue, Logger, NoopLogger, Value};
pub use model::{
    Album, Artist, Bookmark, CompilationKind, Credit, DiscTitle, ExplicitStatus, FolderEntry,
    ItemDate, LyricsLine, LyricsTrack, Movement, PlayQueue, Playlist, PlaylistSummary, ReplayGain,
    Track, WordCue,
};
pub use model_audio::{AudioDeviceInfo, AudioEvent};
pub use model_browse::{
    AlbumDetail, AlbumListQuery, AlbumSort, ArtistDetail, FavoriteKind, Folder, FolderFetch, Genre,
    LibraryRoot, NowPlayingReport, Page, PageQuery, PatchField, PlaylistCreate, PlaylistUpdate,
    SaveBookmark, SavePlayQueue, ScrobbleReport, SearchQuery, SearchResults,
};
pub use model_diagnostics::{PlaybackIncident, ReportOutcome};
pub use model_federation::{
    AudioFormat, AuthHint, AutoRadioBatch, AutoRadioRequest, AutoRadioTrack, BrowserSessionHint,
    CaptureKind, ConfigField, ConfigRequirement, ConfigUpdate, Delivery, EntityAlias, EntityKind,
    EntityMetadata, EntitySourceLink, EntitySyncPage, EntityTombstone, FederatedEntity,
    LinkCompletion, LinkPoll, LinkStart, Loudness, Mix, MixKind, MixSection, MixSectionState,
    PreviewInfo, ProviderAlbumPage, ProviderArtist, ProviderArtistPage, ProviderAuthKind,
    ProviderCollectionKind, ProviderConfig, ProviderHealth, ProviderHealthState, ProviderItem,
    ProviderSearchPage, ProviderSetup, ProviderSetupState, ProviderStatus, QualityTier,
    SourceQuality, StationAction, StationBatch, StationEvent, StationRequest, Unavailability,
    UnifiedSearchItem, UnifiedSearchResponse, UnifiedSource, UnifiedSourceState,
    UnifiedSourceStatus, effective_entity_delivery, unavailable_track_stub,
};
pub use model_media::{
    ArtworkFetch, AuthCredential, AuthMe, AuthMode, Capabilities, DeviceInfo, LogoutOutcome,
    ReplayGainMode, ScanStatus, StreamDecision, StreamHead, StreamProfile, StreamRangeChunk,
    StreamSource, TimedStreamChunk, TranscodeCodec, TranscodeRequest, TranscodeStreamChunk,
    TranscodeTarget,
};
pub use model_sync::{
    ActivitySyncPage, ActivityTombstone, ActivityTombstoneKind, CatalogEntityKind, CatalogSyncPage,
    CatalogTombstone, DeadLetterEntry, DownloadJob, DownloadStatus, OfflineBundleMeta, OutboxOp,
    OutboxOpKind, OutboxSnapshot, OutboxTargetKind, PlaylistSyncPage, PlaylistTombstone,
    SyncDomain, SyncRequest, SyncResponse, SyncedFavorite, SyncedRating, TrackPlayStats,
};
pub use model_updates::{
    ComponentVersions, PROVIDERS_UPDATE_COMMAND, ServerInstall, ServerUpdateStatus,
};
pub use ports::{
    AudioDsp, Backend, CacheStore, ClientMediaCaps, CredentialStore, ProviderCatalog,
    ProviderSetupPort, TofuPinStore,
};
pub use redact::{REDACTED_VALUE, Redactor, is_sensitive_key, redact_text};
pub use search::{SearchEntry, fold_text};
pub use secret::{REDACTED, Secret};
pub use server_code::ServerFailure;
pub use sort::{album_sort_key, catalog_sort_key};
pub use sync::SyncCursor;
pub use visual::{Rgb, SmokedPalette, SphereMode, ThemeMode, hsl_to_rgb, rgb_to_hsl, steer_hue};
