//! `AppHost` trait forwarding for `DesktopHost`.

use crate::events::failures;
use crate::host::DesktopHost;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};
use timbre_client_kernel::{
    Album, AlbumDetail, AlbumId, AlbumSort, ArtId, Artist, ArtistDetail, ArtistId, Backend,
    CacheStore, Capabilities, Fallible, FavoriteKind, Folder, FolderId, LibraryRoot, Logger,
    LyricsTrack, PlaybackClock, Playlist, PlaylistId, PlaylistSummary, ReplayGainMode,
    SavePlayQueue, ScanStatus, SearchEntry, ServerId, Track, TrackId,
};
use timbre_edge_audio_desktop::{AudioDeviceInfo, list_output_devices};
use timbre_edge_audio_dsp::AudioEvent;
use timbre_ui_gpui::host::{
    AppHost, ArtworkAsset, ConnectParams, ConnectedSession, FavoritesSnapshot, LyricsHost,
    PlayTrackOutcome, SavedServer, SyncSummary, UiPrefs,
};

impl LyricsHost for DesktopHost {
    fn lyrics_offset_ms(&self, track_id: &TrackId) -> Fallible<i32> {
        self.lyrics_offset_ms_impl(track_id)
    }

    fn set_lyrics_offset_ms(&self, track_id: &TrackId, offset_ms: i32) -> Fallible {
        self.set_lyrics_offset_ms_impl(track_id, offset_ms)
    }
}

impl AppHost for DesktopHost {
    fn saved_servers(&self) -> Vec<SavedServer> {
        self.load_ui_prefs().servers
    }

    fn probe_server(&self, base_url: &str) -> Fallible<Capabilities> {
        self.probe_server_impl(base_url)
    }

    fn trust_tls_pin(&self, server_id: &ServerId, host_port: &str, sha256_hex: &str) -> Fallible {
        self.trust_tls_pin_impl(server_id, host_port, sha256_hex)
    }

    fn connect_server(&self, params: ConnectParams) -> Fallible<ConnectedSession> {
        let session = self.connect_server_impl(params)?;
        self.spawn_provider_library_sync_all();
        Ok(session)
    }

    fn connect_saved_server(&self, server_id: &ServerId) -> Fallible<ConnectedSession> {
        let session = self.connect_saved_server_impl(server_id)?;
        self.spawn_provider_library_sync_all();
        Ok(session)
    }

    fn connect_local(&self) -> Fallible<ConnectedSession> {
        let session = self.connect_local_impl()?;
        self.spawn_provider_library_sync_all();
        Ok(session)
    }

    fn connect_offline(&self, server_id: &ServerId) -> Fallible<ConnectedSession> {
        self.connect_offline_impl(server_id)
    }

    fn logout(&self, server_id: &ServerId) -> Fallible {
        self.logout_impl(server_id)
    }

    fn sync_now(&self) -> Fallible<SyncSummary> {
        self.sync_now_impl()
    }

    fn trigger_scan(&self, full: bool) -> Fallible<ScanStatus> {
        let (server_id, backend) = self.require_online_backend()?;
        let status = backend.start_scan(full)?;
        let _ = self.storage.clear_negative_artwork(&server_id);
        Ok(status)
    }

    fn scan_status(&self) -> Fallible<ScanStatus> {
        let (server_id, backend) = self.require_online_backend()?;
        let status = backend.scan_status()?;
        if !status.scanning {
            let _ = self.storage.clear_negative_artwork(&server_id);
        }
        Ok(status)
    }

    fn list_albums(&self, sort: AlbumSort) -> Fallible<Vec<Album>> {
        self.list_albums_impl(sort)
    }

    fn album_detail(&self, album_id: &AlbumId) -> Fallible<AlbumDetail> {
        self.album_detail_impl(album_id)
    }

    fn list_artists(&self) -> Fallible<Vec<Artist>> {
        self.list_artists_impl()
    }

    fn artist_detail(&self, artist_id: &ArtistId) -> Fallible<(ArtistDetail, Vec<Track>)> {
        self.artist_detail_impl(artist_id)
    }

    fn list_tracks(&self, limit: usize, offset: usize) -> Fallible<Vec<Track>> {
        let server_id = self.active_server_id()?;
        self.storage.list_tracks(&server_id, limit, offset)
    }

    fn list_folders(&self) -> Fallible<Vec<LibraryRoot>> {
        self.list_folders_impl()
    }

    fn folder_detail(&self, folder_id: &FolderId) -> Fallible<Folder> {
        self.folder_detail_impl(folder_id)
    }

    fn list_favorites(&self) -> Fallible<FavoritesSnapshot> {
        self.list_favorites_impl()
    }

    fn recent_albums(&self, limit: usize) -> Fallible<Vec<Album>> {
        let server_id = self.active_server_id()?;
        self.storage.recent_albums(&server_id, limit)
    }

    fn list_playlists(&self) -> Fallible<Vec<PlaylistSummary>> {
        self.list_playlists_impl()
    }

    fn playlist_detail(&self, playlist_id: &PlaylistId) -> Fallible<(Playlist, Vec<Track>)> {
        self.playlist_detail_impl(playlist_id)
    }

    fn load_search_entries(&self) -> Fallible<Vec<SearchEntry>> {
        let server_id = self.active_server_id()?;
        self.storage.load_search_entries(&server_id)
    }

    fn track_by_id(&self, track_id: &TrackId) -> Fallible<Option<Track>> {
        self.track_by_id_impl(track_id)
    }

    fn track_lyrics(&self, track_id: &TrackId) -> Fallible<Vec<LyricsTrack>> {
        self.track_lyrics_impl(track_id)
    }

    fn offline_track_ids(&self) -> Fallible<Vec<TrackId>> {
        let server_id = self.active_server_id()?;
        self.storage.offline_track_ids(&server_id)
    }

    fn offline_track_count(&self, server_id: &ServerId) -> usize {
        self.storage.offline_track_count(server_id).unwrap_or(0)
    }

    fn toggle_favorite(&self, kind: FavoriteKind, entity_id: &str, starred: bool) -> Fallible {
        self.toggle_favorite_impl(kind, entity_id, starred)
    }

    fn set_rating(&self, kind: FavoriteKind, entity_id: &str, rating: Option<u8>) -> Fallible {
        self.set_rating_impl(kind, entity_id, rating)
    }

    fn create_playlist(&self, name: &str, track_ids: Vec<TrackId>) -> Fallible<PlaylistSummary> {
        self.create_playlist_impl(name, track_ids)
    }

    fn delete_playlist(&self, playlist_id: &PlaylistId) -> Fallible {
        let (server_id, backend) = self.require_online_backend()?;
        backend.delete_playlist(playlist_id)?;
        self.storage.delete_local_playlist(&server_id, playlist_id)
    }

    fn rename_playlist(
        &self,
        playlist_id: &PlaylistId,
        name: &str,
        expected_updated_at_ms: u64,
    ) -> Fallible<PlaylistSummary> {
        self.rename_playlist_impl(playlist_id, name, expected_updated_at_ms)
    }

    fn save_play_queue(&self, queue: &SavePlayQueue) -> Fallible {
        self.save_play_queue_impl(queue)
    }

    fn report_now_playing(&self, track_id: &TrackId, position_ms: u64) -> Fallible {
        self.report_now_playing_impl(track_id, position_ms)
    }

    fn submit_scrobble(&self, track_id: &TrackId, played_at_ms: u64) -> Fallible {
        self.submit_scrobble_impl(track_id, played_at_ms)
    }

    fn download_track_offline(&self, track: &Track) -> Fallible {
        self.download_track_offline_impl(track)
    }

    fn download_album_offline(&self, album_id: &AlbumId) -> Fallible<usize> {
        self.download_album_offline_impl(album_id)
    }

    fn claim_track_key(&self, track_key: u64) {
        self.playback_gate.claim_track(track_key);
    }

    fn notify_gapless_promoted(&self, track_key: u64) {
        self.notify_gapless_promoted_impl(track_key);
    }

    fn play_track(
        &self,
        track: &Track,
        track_key: u64,
        start_offset_ms: u64,
    ) -> Fallible<PlayTrackOutcome> {
        self.play_track_impl(track, track_key, start_offset_ms)
    }

    fn preload_next(&self, track: &Track, track_key: u64, queue_generation: u64) -> Fallible {
        self.preload_next_impl(track, track_key, queue_generation)
    }

    fn splice_opus_fallback(&self, track: &Track, track_key: u64, target_ms: u64) -> Fallible {
        self.splice_opus_fallback_impl(track, track_key, target_ms)
    }

    fn set_queue_generation(&self, queue_generation: u64) {
        self.audio_engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .engine
            .set_queue_generation(queue_generation);
    }

    fn play(&self) {
        {
            let guard = self
                .audio_engine
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            self.playback_gate.set_paused(false);
            guard.engine.play();
        }
        if self.active_output_device().is_none() {
            self.spawn_reopen_default_output();
        }
    }

    fn pause(&self) {
        let guard = self
            .audio_engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.playback_gate.set_paused(true);
        guard.engine.pause();
    }

    fn stop(&self) -> Fallible {
        self.stop_playback_and_invalidate()
    }

    fn claim_seek(&self) -> u64 {
        self.playback_gate.claim_seek()
    }

    fn seek_ms_claimed(&self, ms: u64, seek_seq: u64) -> Fallible {
        self.seek_ms_claimed_impl(ms, seek_seq)
    }

    fn set_stopped_clock(&self, duration_ms: u64, position_ms: u64) {
        self.set_stopped_clock_impl(duration_ms, position_ms);
    }

    fn set_volume(&self, volume: f32) {
        self.audio_engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .engine
            .set_volume(volume);
    }

    fn set_replay_gain(&self, mode: ReplayGainMode) -> Fallible {
        self.audio_engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .engine
            .set_replay_gain_mode(mode)
    }

    fn list_output_devices(&self) -> Fallible<Vec<AudioDeviceInfo>> {
        list_output_devices()
    }

    fn active_output_device(&self) -> Option<AudioDeviceInfo> {
        self.active_device
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn switch_output_device(&self, device_id: Option<&str>) -> Fallible<AudioDeviceInfo> {
        let mut out_guard = self
            .audio_output
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let output = out_guard.as_mut().ok_or_else(failures::not_connected)?;
        let info = output.switch_device(device_id)?;
        self.audio_engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .engine
            .set_output_sample_rate(info.default_sample_rate);
        Ok(info)
    }

    fn drain_audio_events(&self) -> Vec<AudioEvent> {
        self.audio_engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .engine
            .drain_events()
    }

    fn playback_source(&self, track_key: u64) -> Option<String> {
        self.playback_sources.get(track_key)
    }

    fn clock(&self) -> Arc<PlaybackClock> {
        Arc::clone(&self.clock)
    }

    fn fetch_artwork(&self, art_id: &ArtId, size_px: u32) -> Fallible<Option<ArtworkAsset>> {
        self.fetch_artwork_impl(art_id, size_px)
    }

    fn load_ui_prefs(&self) -> UiPrefs {
        if self.prefs_unreadable.load(Ordering::Acquire) {
            return UiPrefs::default();
        }
        self.try_load_ui_prefs().unwrap_or_default()
    }

    fn save_ui_prefs(&self, ui_prefs: &UiPrefs) {
        self.save_ui_prefs_async(ui_prefs);
    }

    fn save_ui_prefs_sync(&self, ui_prefs: &UiPrefs) {
        DesktopHost::save_ui_prefs_sync(self, ui_prefs);
    }

    fn shutdown(&self) {
        DesktopHost::shutdown(self);
    }

    fn logger(&self) -> Arc<dyn Logger> {
        Arc::clone(&self.logger)
    }
}

pub(crate) fn reopen_default_output_blocking(
    audio_output: &std::sync::Mutex<Option<timbre_edge_audio_desktop::DesktopAudioOutput>>,
    audio_engine: &std::sync::Mutex<crate::playback_gate::AudioEngineState>,
    logger: &dyn Logger,
) {
    let mut out_guard = audio_output.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(output) = out_guard.as_mut() else {
        return;
    };
    if output.has_active_device() {
        return;
    }
    match output.switch_device(None) {
        Ok(info) => {
            audio_engine
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .engine
                .set_output_sample_rate(info.default_sample_rate);
        }
        Err(err) => {
            logger.emit(
                timbre_client_kernel::Level::Warn,
                crate::events::log_events::AUDIO_INIT_FAILED,
                &[(
                    "error",
                    timbre_client_kernel::LogValue::log_value(err.public_message.as_str()),
                )],
            );
        }
    }
}
