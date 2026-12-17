//! Server-side Auto-Radio (`POST /api/v1/radio/auto`) request and response models.

use super::{
    Delivery, EntityKind, EntityMetadata, FederatedEntity, ProviderArtist, ProviderItem,
    StationAction, StationEvent,
};
use crate::model::Track;

/// One recommended track returned by `POST /api/v1/radio/auto`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoRadioTrack {
    /// Wire track id (local id or `<provider>~<native>`).
    pub id: String,
    /// Track title.
    pub title: String,
    /// Credited artists.
    pub artists: Vec<ProviderArtist>,
    /// Parent album wire id when known.
    pub album_ref: Option<String>,
    /// Parent album title when known.
    pub album_name: Option<String>,
    /// Track length in milliseconds when known.
    pub duration_ms: Option<u64>,
    /// ISRC when known.
    pub isrc: Option<String>,
    /// Artwork wire id when known.
    pub art_id: Option<String>,
    /// Explicit content flag when known.
    pub explicit: Option<bool>,
    /// Release year when known.
    pub year: Option<u32>,
    /// Source that discovered this candidate (`yandex`, `ytm`, `library`, ...).
    pub discovery_source: String,
    /// Higher-priority playback source when already resolved (`library`, `tidal`, ...).
    pub resolved_source: Option<String>,
}

impl AutoRadioTrack {
    /// Convert this recommendation into a [`ProviderItem`] snapshot suitable
    /// for optimistic persistence and uniform track projection.
    pub fn to_provider_item(&self) -> ProviderItem {
        let delivery = if self.id.contains('~') {
            Delivery::Timed
        } else {
            Delivery::Bytes
        };
        ProviderItem {
            id: self.id.clone(),
            kind: EntityKind::Track,
            title: self.title.clone(),
            artists: self.artists.clone(),
            album_ref: self.album_ref.clone(),
            album_name: self.album_name.clone(),
            duration_ms: self.duration_ms,
            isrc: self.isrc.clone(),
            art_id: self.art_id.clone(),
            explicit: self.explicit,
            track_number: None,
            disc_number: None,
            year: self.year,
            delivery,
            playable_formats: Vec::new(),
            provider_liked: None,
            region: None,
            meta: EntityMetadata::default(),
        }
    }

    /// Convert this recommendation into a [`FederatedEntity`] snapshot.
    pub fn to_federated_entity(&self) -> FederatedEntity {
        self.to_provider_item().to_federated_entity()
    }

    /// Project this recommendation into a playable/renderable [`Track`].
    pub fn to_track(&self) -> Option<Track> {
        self.to_provider_item().to_track()
    }
}

/// Request body for `POST /api/v1/radio/auto`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoRadioRequest {
    /// Request verb (`start`, `next`, `feedback`).
    pub action: StationAction,
    /// Optional seed track id for [`StationAction::Start`].
    pub seed_track_id: Option<String>,
    /// Opaque session identifier returned by [`StationAction::Start`].
    pub session_id: Option<String>,
    /// Track ids currently in the caller's queue (excluded from recommendations).
    pub queue_track_ids: Vec<String>,
    /// Recently played track ids (up to 50) for deduplication.
    pub recent_track_ids: Vec<String>,
    /// Desired batch size (`1..=25`).
    pub limit: Option<usize>,
    /// Feedback event for [`StationAction::Feedback`].
    pub event: Option<StationEvent>,
    /// Track id the feedback event refers to.
    pub track_id: Option<String>,
    /// Playback position in milliseconds when the feedback occurred.
    pub position_ms: Option<u64>,
    /// Track duration in milliseconds when the feedback occurred.
    pub duration_ms: Option<u64>,
}

impl AutoRadioRequest {
    /// Start a new Auto-Radio session from `seed_track_id` (or personal wave when `None`).
    pub fn start(
        seed_track_id: Option<String>,
        queue_track_ids: Vec<String>,
        recent_track_ids: Vec<String>,
        limit: Option<usize>,
    ) -> Self {
        Self {
            action: StationAction::Start,
            seed_track_id,
            session_id: None,
            queue_track_ids,
            recent_track_ids,
            limit,
            event: None,
            track_id: None,
            position_ms: None,
            duration_ms: None,
        }
    }

    /// Fetch the next batch for an active Auto-Radio `session_id`.
    pub fn next(
        session_id: String,
        queue_track_ids: Vec<String>,
        recent_track_ids: Vec<String>,
        limit: Option<usize>,
    ) -> Self {
        Self {
            action: StationAction::Next,
            seed_track_id: None,
            session_id: Some(session_id),
            queue_track_ids,
            recent_track_ids,
            limit,
            event: None,
            track_id: None,
            position_ms: None,
            duration_ms: None,
        }
    }

    /// Report listening feedback (`started`, `finished`, `skip`, `like`, `dislike`).
    pub fn feedback(
        session_id: String,
        event: StationEvent,
        track_id: String,
        position_ms: Option<u64>,
        duration_ms: Option<u64>,
    ) -> Self {
        Self {
            action: StationAction::Feedback,
            seed_track_id: None,
            session_id: Some(session_id),
            queue_track_ids: Vec::new(),
            recent_track_ids: Vec::new(),
            limit: None,
            event: Some(event),
            track_id: Some(track_id),
            position_ms,
            duration_ms,
        }
    }
}

/// Response batch returned by `POST /api/v1/radio/auto`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoRadioBatch {
    /// Opaque session identifier for subsequent `next` and `feedback` calls.
    pub session_id: String,
    /// Primary recommendation source (`yandex`, `ytm`, `library`, `mixed`).
    pub source: String,
    /// Recommended tracks (empty for `feedback`).
    pub items: Vec<AutoRadioTrack>,
}
