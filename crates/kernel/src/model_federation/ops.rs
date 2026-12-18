//! Projections and dynamic availability evaluation for federated entities.

use super::{
    Delivery, EntitySourceLink, FederatedEntity, ProviderHealth, ProviderItem, ProviderStatus,
    Unavailability,
};
use crate::ids::{AlbumId, ArtId, ArtistId, TrackId};
use crate::model::{Credit, ExplicitStatus, ReplayGain, Track};

impl ProviderItem {
    /// Convert an ephemeral provider item into a [`FederatedEntity`] snapshot
    /// suitable for optimistic local persistence on favorite/playlist mutations.
    pub fn to_federated_entity(&self) -> FederatedEntity {
        let (source, native) = self
            .id
            .split_once('~')
            .map_or(("local", self.id.as_str()), |(p, n)| (p, n));
        FederatedEntity {
            id: self.id.clone(),
            kind: self.kind,
            title: self.title.clone(),
            artists: self.artists.clone(),
            album_ref: self.album_ref.clone(),
            album_name: self.album_name.clone(),
            duration_ms: self.duration_ms,
            isrc: self.isrc.clone(),
            art_id: self.art_id.clone(),
            explicit: self.explicit,
            track_number: self.track_number,
            disc_number: self.disc_number,
            year: self.year,
            region: self.region.clone(),
            playable_formats: self.playable_formats.clone(),
            provider_liked: self.provider_liked,
            rev: 0,
            seq: 0,
            sources: vec![EntitySourceLink {
                source: source.to_owned(),
                native: native.to_owned(),
                delivery: self.delivery,
                origin: "origin".to_owned(),
                confidence: 100,
                quality_hint: None,
            }],
            unavailable: None,
            meta: self.meta.clone(),
        }
    }

    /// Project this provider item into a playable/renderable [`Track`].
    pub fn to_track(&self) -> Option<Track> {
        self.to_federated_entity().to_track()
    }
}

impl FederatedEntity {
    /// Project a stored federated track entity into a [`Track`] so playlists,
    /// favorites, search, and playback queues render uniformly at Frame 0.
    pub fn to_track(&self) -> Option<Track> {
        let id = TrackId::new(self.id.clone()).ok()?;
        let mut track = unavailable_track_stub(&id);
        if let Some(album_id) = self
            .album_ref
            .as_deref()
            .and_then(|raw| AlbumId::new(raw).ok())
        {
            track.album_id = album_id;
        }
        let names = |keep: fn(&str) -> bool| {
            self.artists
                .iter()
                .filter(|a| keep(a.role.as_deref().unwrap_or("main")))
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut display_artist = names(|role| matches!(role, "main" | "featured"));
        if display_artist.is_empty() {
            display_artist = names(|_| true);
        }
        track.credits = self
            .artists
            .iter()
            .filter_map(|a| {
                Some(Credit {
                    artist_id: ArtistId::new(a.id.clone()).ok()?,
                    artist_name: a.name.clone(),
                    role: match a.role.as_deref() {
                        None | Some("main") => "artist".to_owned(),
                        Some(other) => other.to_owned(),
                    },
                    sub_role: None,
                    join_phrase: String::new(),
                })
            })
            .collect();
        track.display_composer = names(|role| role == "composer");
        track.display_album_artist.clone_from(&display_artist);
        track.display_artist = display_artist;
        track.title.clone_from(&self.title);
        track.album = self.album_name.clone().unwrap_or_default();
        track.track_number = self.track_number;
        track.disc_number = self.disc_number;
        track.year = self.year.or_else(|| self.meta.release_year());
        track.isrc = self.isrc.iter().cloned().collect();
        track.explicit_status = self.explicit.map(|e| {
            if e {
                ExplicitStatus::Explicit
            } else {
                ExplicitStatus::None
            }
        });
        track.cover_art_id = self.art_id.as_deref().and_then(|raw| ArtId::new(raw).ok());
        track.duration_ms = self.duration_ms.unwrap_or(0);
        self.apply_meta(&mut track);
        Some(track)
    }

    fn apply_meta(&self, track: &mut Track) {
        let meta = &self.meta;
        track.genres.clone_from(&meta.genres);
        track.moods.clone_from(&meta.tags);
        track.bpm = meta.bpm;
        track.musicbrainz_id.clone_from(&meta.mbid);
        track.comment.clone_from(&meta.description);
        if let Some(loudness) = meta.loudness {
            track.replay_gain = ReplayGain {
                track_gain: loudness.replay_gain_db,
                track_peak: loudness.peak,
                ..ReplayGain::default()
            };
        }
        if let Some(format) = meta.best_format() {
            track.codec = Some(format.codec.to_ascii_lowercase());
            track.bitrate_kbps = format.bitrate_kbps;
            track.sample_rate = format.sample_rate_hz;
            track.bit_depth = format.bit_depth;
        }
    }
}

/// Build a non-destructive muted stub [`Track`] for a remote track id whose
/// entity snapshot was tombstoned (for example after unlinking a provider).
pub fn unavailable_track_stub(track_id: &TrackId) -> Track {
    let provider = track_id.provider_id().unwrap_or("remote");
    Track {
        id: track_id.clone(),
        title: format!("Unavailable track ({provider})"),
        sort_name: None,
        album_id: AlbumId::unknown(),
        album: String::new(),
        display_artist: String::new(),
        display_album_artist: String::new(),
        display_composer: String::new(),
        credits: Vec::new(),
        track_number: None,
        disc_number: None,
        year: None,
        genres: Vec::new(),
        musicbrainz_id: None,
        isrc: Vec::new(),
        moods: Vec::new(),
        bpm: None,
        comment: None,
        media_type: None,
        explicit_status: None,
        movements: Vec::new(),
        groupings: Vec::new(),
        works: Vec::new(),
        show_movement: None,
        replay_gain: ReplayGain::default(),
        cover_art_id: None,
        duration_ms: 0,
        size: 0,
        bitrate_kbps: None,
        sample_rate: None,
        channels: None,
        bit_depth: None,
        suffix: String::new(),
        container: None,
        codec: None,
        validator: None,
        created_at_ms: 0,
    }
}

/// Derive the best currently playable [`Delivery`] for `entity` from its cached
/// source links plus live [`ProviderStatus`] snapshots, never trusting stale
/// persisted `NoAccount`/`ProviderDegraded`/`DrmUnsupported` values.
///
/// # Errors
/// Returns the most actionable [`Unavailability`] reason when no strong source
/// can currently play.
pub fn effective_entity_delivery(
    entity: &FederatedEntity,
    providers: &[ProviderStatus],
    drm_enabled: bool,
) -> Result<Delivery, Unavailability> {
    let persisted_content_block = entity
        .unavailable
        .filter(|u| matches!(u, Unavailability::NotFound | Unavailability::GeoRestricted));
    let mut best: Option<(u8, Delivery)> = None;
    let mut saw_no_account = false;
    let mut saw_drm_unsupported = false;
    let mut saw_degraded = false;

    for link in &entity.sources {
        if !link.is_strong() {
            continue;
        }
        if link.source == "local" {
            let rank = Delivery::Bytes.rank(true);
            if best.is_none_or(|(best_rank, _)| rank > best_rank) {
                best = Some((rank, Delivery::Bytes));
            }
            continue;
        }
        if persisted_content_block.is_some() {
            continue;
        }
        let Some(status) = providers.iter().find(|p| p.id == link.source) else {
            saw_degraded = true;
            continue;
        };
        if status.health != ProviderHealth::Ready {
            saw_degraded = true;
            continue;
        }
        if status.needs_link() {
            saw_no_account = true;
            continue;
        }
        if link.delivery == Delivery::ClientDrm && !drm_enabled {
            saw_drm_unsupported = true;
            continue;
        }
        let rank = link.delivery.rank(false);
        if best.is_none_or(|(best_rank, _)| rank > best_rank) {
            best = Some((rank, link.delivery));
        }
    }

    if let Some((_, delivery)) = best {
        return Ok(delivery);
    }
    if let Some(reason) = persisted_content_block {
        return Err(reason);
    }
    if saw_no_account {
        return Err(Unavailability::NoAccount);
    }
    if saw_drm_unsupported {
        return Err(Unavailability::DrmUnsupported);
    }
    if saw_degraded {
        return Err(Unavailability::ProviderDegraded);
    }
    Err(Unavailability::NotFound)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_federation::{EntityKind, ProviderAuthKind};

    fn provider(id: &str, health: ProviderHealth, linked: bool) -> ProviderStatus {
        ProviderStatus {
            id: id.to_owned(),
            display_name: id.to_owned(),
            version: "0.1.0".to_owned(),
            auth_kind: ProviderAuthKind::OAuthPkce,
            deliveries: vec![Delivery::Bytes, Delivery::Timed, Delivery::ClientDrm],
            supports_search: true,
            supports_collections: true,
            health,
            health_state: crate::model_federation::ProviderHealthState::Healthy,
            degraded_reason: None,
            retry_after_secs: None,
            account_linked: linked,
            account_display: None,
            capabilities: Vec::new(),
            account_optional: false,
            setup: crate::model_federation::ProviderSetup::default(),
        }
    }

    #[test]
    fn effective_delivery_recomputes_from_live_provider_status_not_stale_unavailable() {
        let mut entity = ProviderItem {
            id: "alpha~t1".to_owned(),
            kind: EntityKind::Track,
            title: "Track".to_owned(),
            artists: Vec::new(),
            album_ref: None,
            album_name: None,
            duration_ms: Some(120_000),
            isrc: None,
            art_id: Some("pa~0123456789abcdef0123456789abcdef".to_owned()),
            explicit: None,
            track_number: None,
            disc_number: None,
            year: None,
            delivery: Delivery::Timed,
            playable_formats: Vec::new(),
            provider_liked: None,
            region: None,
            meta: crate::model_federation::EntityMetadata::default(),
        }
        .to_federated_entity();
        // Stale persisted NoAccount must clear once provider is linked and Ready.
        entity.unavailable = Some(Unavailability::NoAccount);

        assert_eq!(
            effective_entity_delivery(
                &entity,
                &[provider("alpha", ProviderHealth::Ready, true)],
                false
            ),
            Ok(Delivery::Timed)
        );
        assert_eq!(
            effective_entity_delivery(
                &entity,
                &[provider("alpha", ProviderHealth::Ready, false)],
                false
            ),
            Err(Unavailability::NoAccount)
        );
        assert_eq!(
            effective_entity_delivery(
                &entity,
                &[provider("alpha", ProviderHealth::Degraded, true)],
                false
            ),
            Err(Unavailability::ProviderDegraded)
        );
        // Persisted GeoRestricted still blocks remote playback.
        entity.unavailable = Some(Unavailability::GeoRestricted);
        assert_eq!(
            effective_entity_delivery(
                &entity,
                &[provider("alpha", ProviderHealth::Ready, true)],
                false
            ),
            Err(Unavailability::GeoRestricted)
        );
    }
}
