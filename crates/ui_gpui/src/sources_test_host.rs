//! Configurable mock `AppHost` for headless GPUI `Route::Sources` flow tests.

use crate::host::{
    AppHost, ArtworkAsset, ConnectParams, ConnectedSession, FavoritesSnapshot, PlayTrackOutcome,
    ProviderHost, SavedServer, SyncSummary, UiPrefs, UpdateHost,
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use timbre_client_core::SessionState;
use timbre_client_kernel::{
    Album, AlbumDetail, AlbumId, AlbumSort, ArtId, Artist, ArtistDetail, ArtistId, AudioDeviceInfo,
    AudioEvent, AuthHint, Capabilities, ClientFailure, ConfigField, ConfigRequirement,
    ConfigUpdate, Delivery, FailureCode, Fallible, FavoriteKind, Folder, FolderId, LibraryRoot,
    LinkCompletion, LinkPoll, Logger, LyricsTrack, NoopLogger, PlaybackClock, Playlist, PlaylistId,
    PlaylistSummary, ProviderAuthKind, ProviderConfig, ProviderHealth, ProviderSetup,
    ProviderSetupState, ProviderStatus, RecoveryKind, ReplayGainMode, SavePlayQueue, ScanStatus,
    SearchEntry, ServerId, Track, TrackId,
};

pub(crate) struct SourcesTestHost {
    clock: Arc<PlaybackClock>,
    logger: Arc<dyn Logger>,
    pub(crate) providers: Mutex<Vec<ProviderStatus>>,
    pub(crate) list_calls: AtomicUsize,
    pub(crate) sync_calls: AtomicUsize,
    pub(crate) return_empty_list: AtomicBool,
    /// `(track id, start_ms)` of every stream the app opened.
    pub(crate) opened: Mutex<Vec<(String, u64)>>,
}

impl SourcesTestHost {
    pub(crate) fn new(providers: Vec<ProviderStatus>) -> Self {
        Self {
            clock: Arc::new(PlaybackClock::new()),
            logger: Arc::new(NoopLogger),
            providers: Mutex::new(providers),
            list_calls: AtomicUsize::new(0),
            sync_calls: AtomicUsize::new(0),
            return_empty_list: AtomicBool::new(false),
            opened: Mutex::new(Vec::new()),
        }
    }

    fn unsupported() -> Box<ClientFailure> {
        Box::new(ClientFailure::new(
            FailureCode::new("ui.test_sources_unsupported"),
            RecoveryKind::Internal,
            "stub",
        ))
    }
}

pub(crate) fn sample_providers(count: usize) -> Vec<ProviderStatus> {
    (0..count)
        .map(|i| ProviderStatus {
            id: format!("prov-{i:02}"),
            display_name: format!("Provider {i:02}"),
            version: "1.0.0".to_owned(),
            auth_kind: ProviderAuthKind::TokenPaste,
            deliveries: vec![Delivery::Bytes],
            supports_search: true,
            supports_collections: true,
            health: ProviderHealth::Ready,
            health_state: timbre_client_kernel::ProviderHealthState::Healthy,
            degraded_reason: None,
            retry_after_secs: None,
            account_linked: false,
            account_display: None,
            capabilities: Vec::new(),
            account_optional: false,
            setup: ProviderSetup {
                enabled: true,
                setup_state: ProviderSetupState::Ready,
                config_fields: (0..4)
                    .map(|k| ConfigField {
                        key: format!("TIMBRE_KEY_{k}"),
                        label: format!("Setting {k}"),
                        secret: k == 0,
                        requirement: ConfigRequirement::Optional,
                        placeholder: Some("placeholder".to_owned()),
                        default_value: None,
                        help_text: Some("Helpful explanation for this setting.".to_owned()),
                        help_url: None,
                        setup_steps: vec![
                            "Open provider dashboard".to_owned(),
                            "Copy the value".to_owned(),
                        ],
                        is_set: false,
                        value: None,
                    })
                    .collect(),
                missing_required_config: Vec::new(),
                missing_playback_config: Vec::new(),
                auth_hints: vec![AuthHint::PasteSecret {
                    instructions: Some("Paste your token below.".to_owned()),
                }],
                last_error: None,
            },
        })
        .collect()
}

impl UpdateHost for SourcesTestHost {}
impl crate::host::DiagnosticsHost for SourcesTestHost {}

impl ProviderHost for SourcesTestHost {
    fn list_providers(&self) -> Fallible<Vec<ProviderStatus>> {
        self.list_calls.fetch_add(1, Ordering::SeqCst);
        if self.return_empty_list.load(Ordering::SeqCst) {
            return Ok(Vec::new());
        }
        Ok(self.providers.lock().expect("lock").clone())
    }

    fn poll_provider_auth(
        &self,
        provider: &str,
        _completion: &LinkCompletion,
    ) -> Fallible<LinkPoll> {
        let mut guard = self.providers.lock().expect("lock");
        let slot = guard
            .iter_mut()
            .find(|p| p.id == provider)
            .expect("provider exists");
        slot.account_linked = true;
        slot.account_display = Some("listener@example".to_owned());
        slot.setup.setup_state = ProviderSetupState::Linked;
        // Mirror server `POST /providers/{p}/auth/complete`, which omits setup
        // fields so the client receives `ProviderSetup::default()`.
        let mut wire_reply = slot.clone();
        wire_reply.setup = ProviderSetup::default();
        Ok(LinkPoll::Linked(Box::new(wire_reply)))
    }

    fn complete_provider_link(
        &self,
        provider: &str,
        completion: &LinkCompletion,
    ) -> Fallible<ProviderStatus> {
        match self.poll_provider_auth(provider, completion)? {
            LinkPoll::Linked(status) => Ok(*status),
            LinkPoll::Pending { .. } => Err(Self::unsupported()),
        }
    }

    fn unlink_provider(&self, provider: &str) -> Fallible {
        let mut guard = self.providers.lock().expect("lock");
        let slot = guard
            .iter_mut()
            .find(|p| p.id == provider)
            .expect("provider exists");
        slot.account_linked = false;
        slot.account_display = None;
        slot.setup.setup_state = ProviderSetupState::Ready;
        Ok(())
    }

    fn provider_config(&self, provider: &str) -> Fallible<ProviderConfig> {
        let guard = self.providers.lock().expect("lock");
        let slot = guard
            .iter()
            .find(|p| p.id == provider)
            .expect("provider exists");
        Ok(ProviderConfig {
            id: slot.id.clone(),
            setup: slot.setup.clone(),
        })
    }

    fn put_provider_config(
        &self,
        provider: &str,
        update: &ConfigUpdate,
    ) -> Fallible<ProviderConfig> {
        let mut guard = self.providers.lock().expect("lock");
        let slot = guard
            .iter_mut()
            .find(|p| p.id == provider)
            .expect("provider exists");
        for (key, val) in &update.values {
            if let Some(field) = slot.setup.config_fields.iter_mut().find(|f| &f.key == key) {
                field.is_set = val.is_some();
                if !field.secret {
                    field.value = val.as_ref().map(|s| s.expose().clone());
                }
            }
        }
        Ok(ProviderConfig {
            id: slot.id.clone(),
            setup: slot.setup.clone(),
        })
    }

    fn set_provider_enabled(&self, provider: &str, enabled: bool) -> Fallible<ProviderConfig> {
        let mut guard = self.providers.lock().expect("lock");
        let slot = guard
            .iter_mut()
            .find(|p| p.id == provider)
            .expect("provider exists");
        slot.setup.enabled = enabled;
        slot.setup.setup_state = if enabled {
            ProviderSetupState::Ready
        } else {
            ProviderSetupState::Disabled
        };
        slot.health = if enabled {
            ProviderHealth::Ready
        } else {
            ProviderHealth::Disabled
        };
        Ok(ProviderConfig {
            id: slot.id.clone(),
            setup: slot.setup.clone(),
        })
    }
}

impl crate::host::MediaControlsHost for SourcesTestHost {}
impl crate::host::LyricsHost for SourcesTestHost {}

impl AppHost for SourcesTestHost {
    fn saved_servers(&self) -> Vec<SavedServer> {
        Vec::new()
    }
    fn probe_server(&self, _: &str) -> Fallible<Capabilities> {
        Err(Self::unsupported())
    }
    fn trust_tls_pin(&self, _: &ServerId, _: &str, _: &str) -> Fallible {
        Ok(())
    }
    fn connect_server(&self, _: ConnectParams) -> Fallible<ConnectedSession> {
        Err(Self::unsupported())
    }
    fn connect_saved_server(&self, _: &ServerId) -> Fallible<ConnectedSession> {
        Err(Self::unsupported())
    }
    fn connect_offline(&self, _: &ServerId) -> Fallible<ConnectedSession> {
        Err(Self::unsupported())
    }
    fn logout(&self, _: &ServerId) -> Fallible {
        Ok(())
    }
    fn sync_now(&self) -> Fallible<SyncSummary> {
        self.sync_calls.fetch_add(1, Ordering::SeqCst);
        Ok(SyncSummary {
            catalog_pages: 0,
            playlist_pages: 0,
            activity_pages: 0,
            tracks_pruned: 0,
        })
    }
    fn trigger_scan(&self, _: bool) -> Fallible<ScanStatus> {
        Err(Self::unsupported())
    }
    fn scan_status(&self) -> Fallible<ScanStatus> {
        Err(Self::unsupported())
    }
    fn list_albums(&self, _: AlbumSort) -> Fallible<Vec<Album>> {
        Ok(Vec::new())
    }
    fn album_detail(&self, _: &AlbumId) -> Fallible<AlbumDetail> {
        Err(Self::unsupported())
    }
    fn list_artists(&self) -> Fallible<Vec<Artist>> {
        Ok(Vec::new())
    }
    fn artist_detail(&self, _: &ArtistId) -> Fallible<(ArtistDetail, Vec<Track>)> {
        Err(Self::unsupported())
    }
    fn list_tracks(&self, _: usize, _: usize) -> Fallible<Vec<Track>> {
        Ok(Vec::new())
    }
    fn list_folders(&self) -> Fallible<Vec<LibraryRoot>> {
        Ok(Vec::new())
    }
    fn folder_detail(&self, _: &FolderId) -> Fallible<Folder> {
        Err(Self::unsupported())
    }
    fn list_favorites(&self) -> Fallible<FavoritesSnapshot> {
        Ok(FavoritesSnapshot::default())
    }
    fn list_playlists(&self) -> Fallible<Vec<PlaylistSummary>> {
        Ok(Vec::new())
    }
    fn playlist_detail(&self, _: &PlaylistId) -> Fallible<(Playlist, Vec<Track>)> {
        Err(Self::unsupported())
    }
    fn load_search_entries(&self) -> Fallible<Vec<SearchEntry>> {
        Ok(Vec::new())
    }
    fn track_by_id(&self, _: &TrackId) -> Fallible<Option<Track>> {
        Ok(None)
    }
    fn track_lyrics(&self, _: &TrackId) -> Fallible<Vec<LyricsTrack>> {
        Ok(Vec::new())
    }
    fn offline_track_ids(&self) -> Fallible<Vec<TrackId>> {
        Ok(Vec::new())
    }
    fn offline_track_count(&self, _: &ServerId) -> usize {
        0
    }
    fn toggle_favorite(&self, _: FavoriteKind, _: &str, _: bool) -> Fallible {
        Ok(())
    }
    fn set_rating(&self, _: FavoriteKind, _: &str, _: Option<u8>) -> Fallible {
        Ok(())
    }
    fn create_playlist(&self, _: &str, _: Vec<TrackId>) -> Fallible<PlaylistSummary> {
        Err(Self::unsupported())
    }
    fn delete_playlist(&self, _: &PlaylistId) -> Fallible {
        Ok(())
    }
    fn rename_playlist(&self, _: &PlaylistId, _: &str, _: u64) -> Fallible<PlaylistSummary> {
        Err(Self::unsupported())
    }
    fn save_play_queue(&self, _: &SavePlayQueue) -> Fallible {
        Ok(())
    }
    fn report_now_playing(&self, _: &TrackId, _: u64) -> Fallible {
        Ok(())
    }
    fn submit_scrobble(&self, _: &TrackId, _: u64) -> Fallible {
        Ok(())
    }
    fn download_track_offline(&self, _: &Track) -> Fallible {
        Ok(())
    }
    fn download_album_offline(&self, _: &AlbumId) -> Fallible<usize> {
        Ok(0)
    }
    fn claim_track_key(&self, _: u64) {}
    fn notify_gapless_promoted(&self, _: u64) {}
    fn play_track(&self, track: &Track, _: u64, start_ms: u64) -> Fallible<PlayTrackOutcome> {
        let mut opened = self.opened.lock().expect("lock");
        opened.push((track.id.as_str().to_owned(), start_ms));
        Ok(PlayTrackOutcome::Superseded)
    }
    fn preload_next(&self, _: &Track, _: u64, _: u64) -> Fallible {
        Ok(())
    }
    fn splice_opus_fallback(&self, _: &Track, _: u64, _: u64) -> Fallible {
        Ok(())
    }
    fn set_queue_generation(&self, _: u64) {}
    fn play(&self) {}
    fn pause(&self) {}
    fn stop(&self) -> Fallible {
        Ok(())
    }
    fn claim_seek(&self) -> u64 {
        1
    }
    fn seek_ms_claimed(&self, _: u64, _: u64) -> Fallible {
        Ok(())
    }
    fn set_stopped_clock(&self, _: u64, _: u64) {}
    fn set_volume(&self, _: f32) {}
    fn set_replay_gain(&self, _: ReplayGainMode) -> Fallible {
        Ok(())
    }
    fn list_output_devices(&self) -> Fallible<Vec<AudioDeviceInfo>> {
        Ok(Vec::new())
    }
    fn active_output_device(&self) -> Option<AudioDeviceInfo> {
        None
    }
    fn switch_output_device(&self, _: Option<&str>) -> Fallible<AudioDeviceInfo> {
        Err(Self::unsupported())
    }
    fn drain_audio_events(&self) -> Vec<AudioEvent> {
        Vec::new()
    }
    fn clock(&self) -> Arc<PlaybackClock> {
        Arc::clone(&self.clock)
    }
    fn fetch_artwork(&self, _: &ArtId, _: u32) -> Fallible<Option<ArtworkAsset>> {
        Ok(None)
    }
    fn load_ui_prefs(&self) -> UiPrefs {
        UiPrefs {
            servers: Vec::new(),
            last_server_id: None,
            session: SessionState::default(),
        }
    }
    fn save_ui_prefs(&self, _: &UiPrefs) {}
    fn logger(&self) -> Arc<dyn Logger> {
        Arc::clone(&self.logger)
    }
}
