//! Conversion between persisted `edge/storage` preference records and `ui_gpui` prefs.

use std::time::{SystemTime, UNIX_EPOCH};
use timbre_client_core::{LyricsMotionPreset, RepeatMode, RightTab, SessionState, UiScale};
use timbre_client_kernel::{ReplayGainMode, ServerId, ThemeMode, TrackId};
use timbre_edge_storage::{ClientPrefsRecord, SavedServerRecord};
use timbre_ui_gpui::host::{SavedServer, UiPrefs};

pub(crate) fn from_storage(record: ClientPrefsRecord) -> UiPrefs {
    let servers = record
        .servers
        .into_iter()
        .filter_map(|srv| {
            let auth_mode = srv.parsed_auth_mode();
            let server_id = ServerId::new(srv.server_id).ok()?;
            Some(SavedServer {
                server_id,
                name: srv.name,
                base_url: srv.base_url,
                auth_mode,
                username: srv.username,
            })
        })
        .collect();
    let last_server_id = record
        .last_server_id
        .and_then(|raw| ServerId::new(raw).ok());
    let queue = record
        .queue
        .into_iter()
        .filter_map(|raw| TrackId::new(raw).ok())
        .collect();
    let session = SessionState {
        server_id: last_server_id.clone(),
        queue,
        current_index: record.current_index,
        position_ms: record.position_ms,
        shuffle: record.shuffle,
        original_order: record.queue_original_order,
        repeat: RepeatMode::parse(&record.repeat).unwrap_or(RepeatMode::Off),
        volume: if record.volume.is_finite() {
            record.volume.clamp(0.0, 1.0)
        } else {
            0.85
        },
        theme: ThemeMode::parse(&record.theme).unwrap_or(ThemeMode::Mono),
        sidebar_open: record.sidebar_open,
        right_drawer_open: record.right_drawer_open,
        right_tab: RightTab::parse(&record.right_tab).unwrap_or(RightTab::Queue),
        output_device_id: record.output_device_id,
        replay_gain_mode: ReplayGainMode::parse(&record.replay_gain_mode)
            .unwrap_or(ReplayGainMode::Track),
        reduce_motion: record.reduce_motion,
        lyrics_motion: LyricsMotionPreset::parse(&record.lyrics_motion).unwrap_or_default(),
        autoplay_enabled: record.autoplay_enabled,
        ui_scale: UiScale::from_percent(record.ui_scale_percent),
        auto_report: record.auto_report,
    };
    UiPrefs {
        servers,
        last_server_id,
        session,
    }
}

pub(crate) fn to_storage(prefs: &UiPrefs) -> ClientPrefsRecord {
    ClientPrefsRecord {
        servers: prefs
            .servers
            .iter()
            .map(|srv| SavedServerRecord {
                server_id: srv.server_id.as_str().to_owned(),
                name: srv.name.clone(),
                base_url: srv.base_url.clone(),
                auth_mode: SavedServerRecord::auth_mode_str(srv.auth_mode).to_owned(),
                username: srv.username.clone(),
            })
            .collect(),
        last_server_id: prefs
            .last_server_id
            .as_ref()
            .or(prefs.session.server_id.as_ref())
            .map(|id| id.as_str().to_owned()),
        theme: prefs.session.theme.as_str().to_owned(),
        volume: prefs.session.volume.clamp(0.0, 1.0),
        output_device_id: prefs.session.output_device_id.clone(),
        replay_gain_mode: prefs.session.replay_gain_mode.as_str().to_owned(),
        sidebar_open: prefs.session.sidebar_open,
        right_drawer_open: prefs.session.right_drawer_open,
        right_tab: prefs.session.right_tab.as_str().to_owned(),
        queue: prefs
            .session
            .queue
            .iter()
            .map(|id| id.as_str().to_owned())
            .collect(),
        current_index: prefs.session.current_index,
        position_ms: prefs.session.position_ms,
        shuffle: prefs.session.shuffle,
        queue_original_order: prefs.session.original_order.clone(),
        repeat: prefs.session.repeat.as_str().to_owned(),
        reduce_motion: prefs.session.reduce_motion,
        lyrics_motion: prefs.session.lyrics_motion.as_str().to_owned(),
        autoplay_enabled: prefs.session.autoplay_enabled,
        ui_scale_percent: prefs.session.ui_scale.percent(),
        auto_report: prefs.session.auto_report,
    }
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

pub(crate) fn now_nanos_nonce() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| {
        u64::try_from(d.as_nanos() & u128::from(u64::MAX)).unwrap_or(1)
    })
}

#[cfg(test)]
mod tests {
    use super::{from_storage, to_storage};
    use timbre_client_core::{SessionState, UiScale};
    use timbre_client_kernel::TrackId;
    use timbre_ui_gpui::host::UiPrefs;

    #[test]
    fn shuffled_queue_round_trips_its_original_order() {
        let queue = ["t3", "t1", "t2"]
            .iter()
            .filter_map(|id| TrackId::new(*id).ok())
            .collect();
        let prefs = UiPrefs {
            servers: Vec::new(),
            last_server_id: None,
            session: SessionState {
                queue,
                shuffle: true,
                original_order: vec![1, 2, 0],
                autoplay_enabled: false,
                ..SessionState::default()
            },
        };
        let restored = from_storage(to_storage(&prefs));
        assert_eq!(restored.session.original_order, vec![1, 2, 0]);
        assert!(!restored.session.autoplay_enabled);
    }

    #[test]
    fn scale_and_report_consent_persist_and_reports_start_undecided() {
        let fresh = from_storage(timbre_edge_storage::ClientPrefsRecord::default());
        assert_eq!(fresh.session.auto_report, None);
        assert_eq!(fresh.session.ui_scale.percent(), 100);
        let mut prefs = fresh;
        prefs.session.ui_scale = UiScale::from_percent(125);
        prefs.session.auto_report = Some(true);
        let restored = from_storage(to_storage(&prefs));
        assert_eq!(restored.session.ui_scale.percent(), 125);
        assert_eq!(restored.session.auto_report, Some(true));
    }

    #[test]
    fn lyrics_motion_preset_defaults_to_flow_supports_legacy_and_round_trips() {
        use timbre_client_core::LyricsMotionPreset;
        let fresh = from_storage(timbre_edge_storage::ClientPrefsRecord::default());
        assert_eq!(fresh.session.lyrics_motion, LyricsMotionPreset::Flow);
        let legacy_wave = timbre_edge_storage::ClientPrefsRecord {
            lyrics_motion: "apple_wave".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            from_storage(legacy_wave).session.lyrics_motion,
            LyricsMotionPreset::Flow
        );
        let legacy_gentle = timbre_edge_storage::ClientPrefsRecord {
            lyrics_motion: "gentle".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            from_storage(legacy_gentle).session.lyrics_motion,
            LyricsMotionPreset::Spotlight
        );
        let unknown = timbre_edge_storage::ClientPrefsRecord {
            lyrics_motion: "unknown".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            from_storage(unknown).session.lyrics_motion,
            LyricsMotionPreset::Flow
        );
        for preset in LyricsMotionPreset::ALL {
            let mut prefs = from_storage(timbre_edge_storage::ClientPrefsRecord::default());
            prefs.session.lyrics_motion = preset;
            let restored = from_storage(to_storage(&prefs));
            assert_eq!(restored.session.lyrics_motion, preset);
        }
    }
}
