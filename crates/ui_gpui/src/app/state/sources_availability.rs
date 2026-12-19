//! Live remote track availability, Smart Source Fallback eligibility, row
//! unavailability badge rules, and speculative N+1 prefetch gating.

use super::AppViewState;
use super::sources::SourcesUiState;
use timbre_client_kernel::{
    Delivery, ProviderHealth, TrackId, Unavailability, effective_entity_delivery,
};

impl SourcesUiState {
    /// Returns `true` when at least one enabled, ready, healthy external
    /// provider other than `exclude_pid` can search and stream audio (`Bytes`
    /// or `Timed`) for Smart Source Fallback.
    pub fn has_healthy_fallback_provider(&self, exclude_pid: Option<&str>) -> bool {
        self.providers.iter().any(|p| {
            exclude_pid != Some(p.id.as_str())
                && p.setup.enabled
                && p.health == ProviderHealth::Ready
                && !p.is_circuit_degraded()
                && p.supports_search
                && p.deliveries
                    .iter()
                    .any(|d| matches!(d, Delivery::Bytes | Delivery::Timed))
                && !p.needs_link()
        })
    }

    /// Compute live track unavailability without trusting stale persisted status.
    ///
    /// Returns `None` for all local tracks and for currently playable remote
    /// tracks -- including tracks whose originating provider is missing,
    /// unlinked, or degraded while another healthy fallback-capable provider is
    /// ready online for Smart Source Fallback.
    pub fn track_availability(&self, track_id: &TrackId) -> Option<Unavailability> {
        if !track_id.is_remote() {
            return None;
        }
        let raw = if let Some(entity) = self.entities_by_id.get(track_id.as_str()) {
            effective_entity_delivery(entity, &self.providers, false).err()
        } else if let Some(pid) = track_id.provider_id()
            && let Some(status) = self.provider(pid)
            && status.needs_link()
        {
            Some(Unavailability::NoAccount)
        } else if self.entities_evicted > 0
            && let Some(status) = track_id.provider_id().and_then(|pid| self.provider(pid))
        {
            (status.health != ProviderHealth::Ready).then_some(Unavailability::ProviderDegraded)
        } else {
            Some(Unavailability::NotFound)
        };
        if matches!(
            raw,
            Some(Unavailability::ProviderDegraded | Unavailability::NoAccount)
        ) && self.has_healthy_fallback_provider(track_id.provider_id())
        {
            return None;
        }
        raw
    }

    /// Whether only a truncated preview of this remote track is playable.
    pub fn is_preview_only(&self, track_id: &TrackId) -> bool {
        self.entities_by_id
            .get(track_id.as_str())
            .is_some_and(|entity| entity.meta.is_preview())
    }

    /// Quietly skip speculative N+1 gapless prefetch when the owning external
    /// provider is degraded, auth-expired, IP-blocked, unlinked, or disabled
    /// (unless the track is local, cached offline, or linked to a local file).
    pub fn should_skip_prefetch(&self, track_id: &TrackId, is_offline_cached: bool) -> bool {
        if !track_id.is_remote() || is_offline_cached {
            return false;
        }
        if self.entities_by_id.get(track_id.as_str()).is_some_and(|e| {
            e.sources
                .iter()
                .any(|s| s.is_strong() && s.source == "local")
        }) {
            return false;
        }
        track_id
            .provider_id()
            .and_then(|pid| self.provider(pid))
            .is_some_and(|status| {
                !status.setup.enabled
                    || status.health != ProviderHealth::Ready
                    || status.is_circuit_degraded()
                    || status.needs_link()
            })
    }

    /// Resolve a quiet human-readable provider label for remote tracks only.
    pub fn provider_badge_label(&self, track_id: &TrackId) -> Option<String> {
        let pid = track_id.provider_id()?;
        Some(self.provider(pid).map_or_else(
            || known_provider_name(pid).to_owned(),
            |p| p.display_name.clone(),
        ))
    }

    /// Human-readable origin label for any track, including `Local`.
    pub fn track_origin_label(&self, track_id: &TrackId) -> String {
        self.provider_badge_label(track_id)
            .unwrap_or_else(|| "Local".to_owned())
    }

    /// Pill text for the source a track actually plays from, or `None` when it
    /// plays from the source it was requested from.
    pub fn playback_source_label(&self, track_id: &TrackId, reported: &str) -> Option<String> {
        let reported = reported.trim();
        let requested = track_id.provider_id();
        if reported.eq_ignore_ascii_case("library") {
            return requested.map(|_| "from Library".to_owned());
        }
        if reported.is_empty() || requested == Some(reported) {
            return None;
        }
        let name = self.provider(reported).map_or_else(
            || known_provider_name(reported).to_owned(),
            |p| p.display_name.clone(),
        );
        Some(format!("via {name}"))
    }
}

/// Human-readable fallback name for built-in provider ids before status loads.
pub(crate) fn known_provider_name(provider_id: &str) -> &str {
    match provider_id {
        "ytm" => "YouTube Music",
        "spotify" => "Spotify",
        "soundcloud" => "SoundCloud",
        "yandex" => "Yandex",
        "tidal" => "Tidal",
        "qobuz" => "Qobuz",
        "apple" => "Apple Music",
        "bandcamp" => "Bandcamp",
        other => other,
    }
}

impl AppViewState {
    /// Unavailability chip rendered on a track row in Favorites, Playlists,
    /// Albums, Tracks, and the Queue drawer.
    ///
    /// Shows red `Offline` only when the client is genuinely offline and the
    /// track is not downloaded locally, or when online and every eligible
    /// provider for the track is unavailable (and the track is not actively
    /// loaded/playing from fallback or server `stream_cache`).
    pub fn track_row_unavailability(
        &self,
        track_id: &TrackId,
        is_active_playback: bool,
    ) -> Option<Unavailability> {
        if self.catalog.offline_track_ids.contains(track_id) {
            return None;
        }
        if self.connection.offline_mode {
            return Some(Unavailability::ProviderDegraded);
        }
        if is_active_playback {
            return None;
        }
        self.sources.track_availability(track_id)
    }
}
