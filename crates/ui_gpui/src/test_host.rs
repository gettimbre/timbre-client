//! Inert `AppHost` for live GPUI tests that mount the real `TimbreApp`.

use crate::host::{
    AppHost, ArtworkAsset, ConnectParams, ConnectedSession, FavoritesSnapshot, PlayTrackOutcome,
    SavedServer, SyncSummary, UiPrefs,
};
use crate::spike_data::{SAMPLE_DURATION_MS, SAMPLE_RATE_HZ};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use timbre_client_core::{RightTab, SessionState, clamp_lyrics_offset_ms};
use timbre_client_kernel::{
    Album, AlbumDetail, AlbumId, AlbumSort, ArtId, Artist, ArtistDetail, ArtistId, AudioDeviceInfo,
    AudioEvent, Capabilities, ClientFailure, FailureCode, Fallible, FavoriteKind, Folder, FolderId,
    LibraryRoot, Logger, LyricsTrack, NoopLogger, PlaybackClock, PlaybackState, Playlist,
    PlaylistId, PlaylistSummary, RecoveryKind, ReplayGainMode, SavePlayQueue, ScanStatus,
    SearchEntry, ServerId, Track, TrackId,
};

pub(crate) struct StubHost {
    pub(crate) clock: Arc<PlaybackClock>,
    pub(crate) lyrics_by_track: Mutex<HashMap<TrackId, Vec<LyricsTrack>>>,
    pub(crate) lyrics_offsets: Mutex<HashMap<TrackId, i32>>,
    logger: Arc<dyn Logger>,
}

impl StubHost {
    pub(crate) fn new() -> Self {
        let clock = Arc::new(PlaybackClock::new());
        clock.set_track(SAMPLE_DURATION_MS, SAMPLE_RATE_HZ);
        clock.set_state(PlaybackState::Playing);
        Self {
            clock,
            lyrics_by_track: Mutex::new(HashMap::new()),
            lyrics_offsets: Mutex::new(HashMap::new()),
            logger: Arc::new(NoopLogger),
        }
    }

    fn unsupported() -> Box<ClientFailure> {
        Box::new(ClientFailure::new(
            FailureCode::new("ui.stub_unsupported"),
            RecoveryKind::Internal,
            "stub",
        ))
    }
}

impl crate::host::ProviderHost for StubHost {}
impl crate::host::UpdateHost for StubHost {}
impl crate::host::DiagnosticsHost for StubHost {}
impl crate::host::MediaControlsHost for StubHost {}
impl crate::host::LyricsHost for StubHost {
    fn lyrics_offset_ms(&self, track_id: &TrackId) -> Fallible<i32> {
        let guard = self
            .lyrics_offsets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(guard.get(track_id).copied().unwrap_or(0))
    }

    fn set_lyrics_offset_ms(&self, track_id: &TrackId, offset_ms: i32) -> Fallible {
        let mut guard = self
            .lyrics_offsets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let clamped = clamp_lyrics_offset_ms(offset_ms);
        if clamped == 0 {
            guard.remove(track_id);
        } else {
            guard.insert(track_id.clone(), clamped);
        }
        Ok(())
    }
}

impl AppHost for StubHost {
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
        Err(Self::unsupported())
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
    fn track_lyrics(&self, track_id: &TrackId) -> Fallible<Vec<LyricsTrack>> {
        let guard = self
            .lyrics_by_track
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(guard.get(track_id).cloned().unwrap_or_default())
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
    fn play_track(&self, _: &Track, _: u64, _: u64) -> Fallible<PlayTrackOutcome> {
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
            session: SessionState {
                right_drawer_open: true,
                right_tab: RightTab::Lyrics,
                ..SessionState::default()
            },
        }
    }
    fn save_ui_prefs(&self, _: &UiPrefs) {}
    fn logger(&self) -> Arc<dyn Logger> {
        Arc::clone(&self.logger)
    }
}
