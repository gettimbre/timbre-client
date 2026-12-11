//! Provider album, artist, station, and typed collection browse models.

use super::ProviderItem;

/// Which personal collection `GET /api/v1/providers/{p}/collections` lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProviderCollectionKind {
    /// User playlists (server default).
    #[default]
    Playlists,
    /// Liked tracks.
    LikedTracks,
    /// Saved albums.
    SavedAlbums,
    /// Followed artists.
    FollowedArtists,
}

impl ProviderCollectionKind {
    /// Wire `kind` query value.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Playlists => "playlists",
            Self::LikedTracks => "liked_tracks",
            Self::SavedAlbums => "saved_albums",
            Self::FollowedArtists => "followed_artists",
        }
    }
}

/// `GET /api/v1/providers/{p}/albums/{id}`.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderAlbumPage {
    /// Album item.
    pub album: ProviderItem,
    /// Album tracks with disc and track numbers.
    pub tracks: Vec<ProviderItem>,
}

/// `GET /api/v1/providers/{p}/artists/{id}`.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderArtistPage {
    /// Artist item (biography in `meta.description`).
    pub artist: ProviderItem,
    /// Most popular tracks.
    pub top_tracks: Vec<ProviderItem>,
    /// Albums and releases.
    pub albums: Vec<ProviderItem>,
    /// Similar artists.
    pub similar: Vec<ProviderItem>,
}

/// Station request verb.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StationAction {
    /// Start a new session from a seed.
    Start,
    /// Fetch the next batch for a session.
    Next,
    /// Report a listening event for a session.
    Feedback,
}

impl StationAction {
    /// Wire identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Next => "next",
            Self::Feedback => "feedback",
        }
    }
}

/// Listening event reported with [`StationAction::Feedback`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StationEvent {
    /// Track started.
    Started,
    /// Track played to the end.
    Finished,
    /// Track skipped.
    Skip,
    /// Track liked.
    Like,
    /// Track disliked.
    Dislike,
}

impl StationEvent {
    /// Wire identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Started => "started",
            Self::Finished => "finished",
            Self::Skip => "skip",
            Self::Like => "like",
            Self::Dislike => "dislike",
        }
    }
}

/// Body of `POST /api/v1/providers/{p}/station`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StationRequest {
    /// Request verb.
    pub action: StationAction,
    /// Seed item id for [`StationAction::Start`].
    pub seed: Option<String>,
    /// Session token returned by an earlier call.
    pub session: Option<String>,
    /// Feedback event.
    pub event: Option<StationEvent>,
    /// Track the feedback refers to.
    pub track: Option<String>,
    /// Playback position of the feedback event.
    pub position_ms: Option<u64>,
}

/// Station response batch.
#[derive(Clone, Debug, PartialEq)]
pub struct StationBatch {
    /// Session token to pass on later calls.
    pub session: String,
    /// Next items to play.
    pub items: Vec<ProviderItem>,
}
