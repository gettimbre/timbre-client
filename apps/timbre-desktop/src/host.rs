//! Desktop `AppHost` core struct initialization, coalescing background writers,
//! and shared state helpers.

use crate::coalescing::CoalescingSlot;
use crate::events::{failures, log_events};
use crate::playback_gate::{AudioEngineState, PlaybackGate};
use crate::prefs;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use timbre_backend_api::{TimbreApiBackend, TimbreApiConfig};
use timbre_client_core::OutboxQueue;
use timbre_client_kernel::{
    AuthCredential, Backend, CacheStore, Fallible, Level, LogValue, Logger, PlaybackClock,
    SavePlayQueue, ServerId,
};
use timbre_edge_audio_desktop::DesktopAudioOutput;
use timbre_edge_audio_dsp::AudioEngine;
use timbre_edge_http::{ArtFetchLimiter, DEFAULT_MAX_CONCURRENT_ART, HttpClient, HttpClientConfig};
use timbre_edge_keychain::OsKeychainStore;
use timbre_edge_storage::{ClientPrefsRecord, SqliteStorage};
use timbre_ui_gpui::host::{AppHost, SavedServer, UiPrefs};

pub(crate) struct ActiveServer {
    pub(crate) server: SavedServer,
    pub(crate) backend: Option<Arc<TimbreApiBackend>>,
    pub(crate) outbox: Mutex<OutboxQueue>,
}

pub(crate) type RemotePlayQueueJob = (Arc<TimbreApiBackend>, SavePlayQueue);

/// Composition-root desktop host wiring SQLite mirror, OS keychain, PQ-TLS HTTP,
/// native `/api/v1` backend, and split RT-safe audio engine.
pub(crate) struct DesktopHost {
    pub(crate) storage: Arc<SqliteStorage>,
    pub(crate) keychain: Arc<OsKeychainStore>,
    pub(crate) clock: Arc<PlaybackClock>,
    pub(crate) audio_engine: Mutex<AudioEngineState>,
    pub(crate) audio_output: Mutex<Option<DesktopAudioOutput>>,
    pub(crate) art_limiter: Arc<ArtFetchLimiter<Option<Vec<u8>>>>,
    pub(crate) session: RwLock<Option<ActiveServer>>,
    pub(crate) playback_gate: PlaybackGate,
    pub(crate) prefs_writer: Arc<CoalescingSlot<ClientPrefsRecord>>,
    pub(crate) play_queue_writer: Arc<CoalescingSlot<RemotePlayQueueJob>>,
    pub(crate) logger: Arc<dyn Logger>,
}

impl Drop for DesktopHost {
    fn drop(&mut self) {
        self.prefs_writer.shutdown();
        self.play_queue_writer.shutdown();
    }
}

impl DesktopHost {
    /// Initialize storage, OS keychain, coalescing background writers, and the
    /// dedicated-thread desktop audio pipeline (parking cleanly if no DAC exists).
    pub(crate) fn new(data_dir: &Path, logger: Arc<dyn Logger>) -> Fallible<Self> {
        let storage = Arc::new(SqliteStorage::new(data_dir, Arc::clone(&logger))?);
        let keychain = Arc::new(OsKeychainStore::new(Arc::clone(&logger)));
        let clock = Arc::new(PlaybackClock::new());
        let saved_prefs = storage
            .load_client_prefs()
            .map_or_default(prefs::from_storage);

        let (mut audio_engine, sink) =
            AudioEngine::new(48_000, Arc::clone(&clock), Arc::clone(&logger))?;
        audio_engine.set_volume(saved_prefs.session.volume);
        let _ = audio_engine.set_replay_gain_mode(saved_prefs.session.replay_gain_mode);

        let disconnect_logger = Arc::clone(&logger);
        let on_disconnect = Arc::new(move |reason: timbre_edge_audio_desktop::DisconnectReason| {
            disconnect_logger.emit(
                Level::Warn,
                log_events::OUTPUT_DISCONNECTED,
                &[("reason", reason.as_str().log_value())],
            );
        });

        let audio_output = match DesktopAudioOutput::start_or_park(
            saved_prefs.session.output_device_id.as_deref(),
            sink,
            on_disconnect,
            Arc::clone(&logger),
        ) {
            Ok(out) => {
                audio_engine.set_output_sample_rate(out.sample_rate());
                Some(out)
            }
            Err(err) => {
                logger.emit(
                    Level::Warn,
                    log_events::AUDIO_INIT_FAILED,
                    &[("error", err.public_message.as_str().log_value())],
                );
                None
            }
        };

        let art_limiter = Arc::new(ArtFetchLimiter::new(
            DEFAULT_MAX_CONCURRENT_ART,
            Arc::clone(&logger),
        ));
        let prefs_storage = Arc::clone(&storage);
        let prefs_writer = CoalescingSlot::spawn("timbre-prefs-writer", move |rec| {
            let _ = prefs_storage.save_client_prefs(&rec);
        });
        let play_queue_writer = CoalescingSlot::spawn(
            "timbre-queue-sync",
            move |(backend, queue): RemotePlayQueueJob| {
                let _ = backend.save_play_queue(&queue);
            },
        );

        logger.emit(
            Level::Info,
            log_events::HOST_STARTED,
            &[("data_dir", data_dir.to_string_lossy().as_ref().log_value())],
        );

        Ok(Self {
            storage,
            keychain,
            clock,
            audio_engine: Mutex::new(AudioEngineState {
                engine: audio_engine,
                active_stream: None,
            }),
            audio_output: Mutex::new(audio_output),
            art_limiter,
            session: RwLock::new(None),
            playback_gate: PlaybackGate::new(),
            prefs_writer,
            play_queue_writer,
            logger,
        })
    }

    pub(crate) fn active_server_id(&self) -> Fallible<ServerId> {
        let guard = self.session.read().unwrap_or_else(PoisonError::into_inner);
        guard
            .as_ref()
            .map(|s| s.server.server_id.clone())
            .ok_or_else(failures::not_connected)
    }

    pub(crate) fn active_backend(&self) -> Fallible<(ServerId, Option<Arc<TimbreApiBackend>>)> {
        let guard = self.session.read().unwrap_or_else(PoisonError::into_inner);
        let active = guard.as_ref().ok_or_else(failures::not_connected)?;
        Ok((active.server.server_id.clone(), active.backend.clone()))
    }

    pub(crate) fn require_online_backend(&self) -> Fallible<(ServerId, Arc<TimbreApiBackend>)> {
        let (server_id, backend_opt) = self.active_backend()?;
        let backend = backend_opt.ok_or_else(failures::offline_only)?;
        Ok((server_id, backend))
    }

    pub(crate) fn build_backend(
        &self,
        server_id: &ServerId,
        base_url: &str,
        credential: AuthCredential,
    ) -> Fallible<Arc<TimbreApiBackend>> {
        let pin_store = self.storage.tofu_pin_store(server_id.clone())?;
        let http = Arc::new(HttpClient::new(HttpClientConfig {
            pin_store: Some(Arc::new(pin_store)),
            logger: Arc::clone(&self.logger),
            ..HttpClientConfig::default()
        })?);
        let mut config = TimbreApiConfig::new(base_url, credential);
        config.logger = Arc::clone(&self.logger);
        Ok(Arc::new(TimbreApiBackend::new(http, config)?))
    }

    pub(crate) fn upsert_saved_server(&self, server: &SavedServer) {
        let mut ui_prefs = self.load_ui_prefs();
        if let Some(existing) = ui_prefs
            .servers
            .iter_mut()
            .find(|entry| entry.server_id == server.server_id)
        {
            *existing = server.clone();
        } else {
            ui_prefs.servers.push(server.clone());
        }
        ui_prefs.last_server_id = Some(server.server_id.clone());
        ui_prefs.session.server_id = Some(server.server_id.clone());
        self.save_ui_prefs_sync(&ui_prefs);
    }

    pub(crate) fn save_ui_prefs_sync(&self, ui_prefs: &UiPrefs) {
        self.prefs_writer
            .write_sync_override(prefs::to_storage(ui_prefs));
    }

    pub(crate) fn restore_outbox(&self, server_id: &ServerId) -> OutboxQueue {
        let nonce = now_nanos_nonce();
        match self.storage.load_outbox(server_id) {
            Ok(snap) => OutboxQueue::from_snapshot("desktop", nonce, snap),
            Err(_) => OutboxQueue::new("desktop", nonce),
        }
    }
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn now_nanos_nonce() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| {
        u64::try_from(d.as_nanos() & u128::from(u64::MAX)).unwrap_or(1)
    })
}
