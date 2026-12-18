//! Federated canonical entity, delivery, availability, and sync domain models.

mod auto_radio;
mod metadata;
mod mixes;
mod ops;
mod pages;
mod providers;
mod setup;
mod unified_search;

pub use auto_radio::{AutoRadioBatch, AutoRadioRequest, AutoRadioTrack};
pub use metadata::{AudioFormat, EntityMetadata, Loudness, PreviewInfo};
pub use mixes::{Mix, MixKind, MixSection, MixSectionState};
pub use ops::{effective_entity_delivery, unavailable_track_stub};
pub use pages::{
    ProviderAlbumPage, ProviderArtistPage, ProviderCollectionKind, StationAction, StationBatch,
    StationEvent, StationRequest,
};
pub use providers::{
    LinkCompletion, LinkStart, ProviderArtist, ProviderAuthKind, ProviderHealth,
    ProviderHealthState, ProviderItem, ProviderSearchPage, ProviderStatus, capability,
};
pub use setup::{
    AuthHint, BrowserSessionHint, CaptureKind, ConfigField, ConfigRequirement, ConfigUpdate,
    LinkPoll, ProviderConfig, ProviderSetup, ProviderSetupState,
};
pub use unified_search::{
    QualityTier, SourceQuality, UnifiedSearchItem, UnifiedSearchResponse, UnifiedSource,
    UnifiedSourceState, UnifiedSourceStatus,
};

use crate::sync::SyncCursor;

/// Kind of federated catalog entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntityKind {
    /// Audio track.
    Track,
    /// Album or release.
    Album,
    /// Credited artist.
    Artist,
    /// Remote playlist or collection.
    Playlist,
}

impl EntityKind {
    /// Lowercase wire identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
            Self::Artist => "artist",
            Self::Playlist => "playlist",
        }
    }

    /// Parse a wire entity kind string.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "track" => Some(Self::Track),
            "album" => Some(Self::Album),
            "artist" => Some(Self::Artist),
            "playlist" => Some(Self::Playlist),
            _ => None,
        }
    }
}

/// Audio delivery class for a remote source link.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Delivery {
    /// Random-access byte stream (`/api/v1/stream/{id}` Range).
    Bytes,
    /// Time-seekable stream (`offset_ms` -> `X-Timbre-Start-Ms`, `Accept-Ranges: none`).
    Timed,
    /// Client-side CDM decryption (`409 stream.client_drm` on server byte endpoints).
    ClientDrm,
}

impl Delivery {
    /// Lowercase wire identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bytes => "bytes",
            Self::Timed => "timed",
            Self::ClientDrm => "client_drm",
        }
    }

    /// Parse a wire delivery class.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "bytes" => Some(Self::Bytes),
            "timed" => Some(Self::Timed),
            "client_drm" => Some(Self::ClientDrm),
            _ => None,
        }
    }

    /// Selection rank matching server `effective_delivery` priority (higher wins):
    /// `local Bytes (4) > remote Bytes (3) > Timed (2) > ClientDrm (1)`.
    pub const fn rank(self, is_local: bool) -> u8 {
        match (self, is_local) {
            (Self::Bytes, true) => 4,
            (Self::Bytes, false) => 3,
            (Self::Timed, _) => 2,
            (Self::ClientDrm, _) => 1,
        }
    }
}

/// Why a federated entity currently has no playable source for this user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unavailability {
    /// Confirmed absent from upstream.
    NotFound,
    /// Blocked in the user's region or storefront.
    GeoRestricted,
    /// User has no linked account for the owning provider.
    NoAccount,
    /// Stream requires client-side DRM unsupported by this player.
    DrmUnsupported,
    /// Upstream container cannot be decoded by this player.
    UnsupportedContainer,
    /// Provider plugin is degraded or offline.
    ProviderDegraded,
}

impl Unavailability {
    /// Lowercase wire identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::GeoRestricted => "geo_restricted",
            Self::NoAccount => "no_account",
            Self::DrmUnsupported => "drm_unsupported",
            Self::UnsupportedContainer => "unsupported_container",
            Self::ProviderDegraded => "provider_degraded",
        }
    }

    /// Parse a wire unavailability reason.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "not_found" => Some(Self::NotFound),
            "geo_restricted" => Some(Self::GeoRestricted),
            "no_account" => Some(Self::NoAccount),
            "drm_unsupported" => Some(Self::DrmUnsupported),
            "unsupported_container" => Some(Self::UnsupportedContainer),
            "provider_degraded" => Some(Self::ProviderDegraded),
            _ => None,
        }
    }

    /// Short compact badge label suitable for muted UI chips.
    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::NotFound => "Removed",
            Self::GeoRestricted => "Region",
            Self::NoAccount => "Unlinked",
            Self::DrmUnsupported => "DRM",
            Self::UnsupportedContainer => "Format",
            Self::ProviderDegraded => "Offline",
        }
    }
}

/// One linked audio source attached to a canonical [`FederatedEntity`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntitySourceLink {
    /// Owning source (`"local"` or provider id).
    pub source: String,
    /// Provider-local native id.
    pub native: String,
    /// Audio delivery class.
    pub delivery: Delivery,
    /// How this source link was established (`"origin"`, `"user"`, `"isrc"`, `"mbid"`, `"provider_xref"`, `"suggested"`).
    pub origin: String,
    /// Match confidence (`0..=100`).
    pub confidence: u8,
    /// Optional quality description.
    pub quality_hint: Option<String>,
}

impl EntitySourceLink {
    /// Whether this link is strong enough for automatic playback resolution.
    pub fn is_strong(&self) -> bool {
        self.origin != "suggested"
    }
}

/// Stored canonical remote entity mirrored via `entities` delta sync or `/api/v1/entities`.
#[derive(Clone, Debug, PartialEq)]
pub struct FederatedEntity {
    /// Permanent canonical wire id (`<provider>~<native>`).
    pub id: String,
    /// Entity kind.
    pub kind: EntityKind,
    /// Display title.
    pub title: String,
    /// Inline credited artists.
    pub artists: Vec<ProviderArtist>,
    /// Parent album wire id when known.
    pub album_ref: Option<String>,
    /// Parent album title when known.
    pub album_name: Option<String>,
    /// Duration in milliseconds when known.
    pub duration_ms: Option<u64>,
    /// ISRC when known.
    pub isrc: Option<String>,
    /// Opaque artwork id (`pa~<32-hex>` or `al-...`).
    pub art_id: Option<String>,
    /// Explicit content flag when known.
    pub explicit: Option<bool>,
    /// Track number when known.
    pub track_number: Option<u32>,
    /// Disc number when known.
    pub disc_number: Option<u32>,
    /// Release year when known.
    pub year: Option<u32>,
    /// Account-scoped storefront/region when known.
    pub region: Option<String>,
    /// Account-scoped playable format labels.
    pub playable_formats: Vec<String>,
    /// Account-scoped upstream liked flag when known.
    pub provider_liked: Option<bool>,
    /// Snapshot revision number.
    pub rev: u64,
    /// Per-user sync sequence number.
    pub seq: u64,
    /// Linked sources for this canonical entity.
    pub sources: Vec<EntitySourceLink>,
    /// Persisted upstream content unavailability (`NotFound`/`GeoRestricted`).
    pub unavailable: Option<Unavailability>,
    /// Optional descriptive metadata.
    pub meta: EntityMetadata,
}

/// Entity dropped from the user's sync set (never cascades into playlists/favorites/queue).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityTombstone {
    /// Per-user sequence number of the removal.
    pub seq: u64,
    /// Canonical entity id dropped from the user's sync set.
    pub id: String,
}

/// Canonical merge redirect stored in `entity_aliases`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityAlias {
    /// Per-user sequence number.
    pub seq: u64,
    /// Superseded canonical id.
    pub from_id: String,
    /// Surviving canonical id.
    pub to_id: String,
}

/// One keyset-paginated page from the per-user `entities` sync domain.
#[derive(Clone, Debug, PartialEq)]
pub struct EntitySyncPage {
    /// Highest committed per-user entity sequence number.
    pub latest_seq: u64,
    /// Cursor to pass as `entities_since` on the next call.
    pub next_cursor: SyncCursor,
    /// Whether further pages follow `next_cursor`.
    pub has_more: bool,
    /// `true` when the client must re-bootstrap from `0` using mark-and-sweep.
    pub reset_required: bool,
    /// Created or updated entities.
    pub upserts: Vec<FederatedEntity>,
    /// Entities dropped from the user's sync set.
    pub tombstones: Vec<EntityTombstone>,
    /// Canonical merge redirects.
    pub aliases: Vec<EntityAlias>,
}
