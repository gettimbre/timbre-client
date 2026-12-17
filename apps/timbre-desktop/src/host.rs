//! Desktop `AppHost` core struct initialization, coalescing background writers,
//! and shared state helpers.

use crate::coalescing::CoalescingSlot;
use crate::events::{failures, log_events};
use crate::host_outbox::flush_outbox_for_session;
use crate::host_stream_remote::PlaybackSources;
use crate::host_trait::reopen_default_output_blocking;
use crate::playback_gate::{AudioEngineState, PlaybackGate};
use crate::prefs;
pub(crate) use crate::prefs::now_ms;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use timbre_backend_api::{TimbreApiBackend, TimbreApiConfig};
use timbre_client_core::OutboxQueue;
use timbre_client_kernel::{
    AuthCredential, Backend, CacheStore, Fallible, Level, LogValue, Logger, PlaybackClock,
    SavePlayQueue, ServerId,
};
use timbre_edge_audio_desktop::{AudioDeviceInfo, DesktopAudioOutput};
use timbre_edge_audio_dsp::AudioEngine;
use timbre_edge_http::{ArtFetchLimiter, DEFAULT_MAX_CONCURRENT_ART, HttpClient, HttpClientConfig};
use timbre_edge_keychain::OsKeychainStore;
use timbre_edge_local_server::LocalServerManager;
use timbre_edge_storage::{ClientPrefsRecord, SqliteStorage};
use timbre_ui_gpui::host::{SavedServer, UiPrefs};

pub(crate) struct ActiveServer {
    pub(crate) server: SavedServer,
    pub(crate) backend: Option<Arc<TimbreApiBackend>>,
    pub(crate) outbox: Mutex<OutboxQueue>,
    pub(crate) has_entities: bool,
    pub(crate) has_providers: bool,
}

pub(crate) type RemotePlayQueueJob = (Arc<TimbreApiBackend>, SavePlayQueue);

/// Composition-root desktop host wiring SQLite mirror, OS keychain, PQ-TLS HTTP,
/// native `/api/v1` backend, and split RT-safe audio engine.
pub(crate) struct DesktopHost {
    pub(crate) storage: Arc<SqliteStorage>,
    pub(crate) keychain: Arc<OsKeychainStore>,
    pub(crate) clock: Arc<PlaybackClock>,
    pub(crate) audio_engine: Arc<Mutex<AudioEngineState>>,
    pub(crate) audio_output: Arc<Mutex<Option<DesktopAudioOutput>>>,
    pub(crate) active_device: Arc<RwLock<Option<AudioDeviceInfo>>>,
    pub(crate) reopening_output: Arc<AtomicBool>,
    pub(crate) art_limiter: Arc<ArtFetchLimiter<Option<Vec<u8>>>>,
    pub(crate) session: Arc<RwLock<Option<ActiveServer>>>,
    pub(crate) playback_gate: PlaybackGate,
    pub(crate) playback_sources: PlaybackSources,
    pub(crate) prefs_writer: Arc<CoalescingSlot<ClientPrefsRecord>>,
    pub(crate) play_queue_writer: Arc<CoalescingSlot<RemotePlayQueueJob>>,
    pub(crate) outbox_flusher: Arc<CoalescingSlot<ServerId>>,
    pub(crate) prefs_unreadable: AtomicBool,
    pub(crate) shutdown_done: AtomicBool,
    pub(crate) mpris: timbre_edge_mpris::MprisService,
    pub(crate) updater: crate::host_updates::DesktopUpdater,
    pub(crate) local_server: Arc<LocalServerManager>,
    pub(crate) logger: Arc<dyn Logger>,
}

impl Drop for DesktopHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl DesktopHost {
    /// Idempotently flush local preference writes, signal remote writers to exit,
    /// and stop desktop audio output and decoder workers cleanly.
    pub(crate) fn shutdown(&self) {
        if self.shutdown_done.swap(true, Ordering::AcqRel) {
            return;
        }
        self.prefs_writer.shutdown();
        self.play_queue_writer.signal_shutdown();
        self.outbox_flusher.signal_shutdown();
        self.local_server.stop();
        self.mpris.shutdown();
        if let Some(mut output) = self
            .audio_output
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            output.stop();
        }
        self.audio_engine
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .engine
            .shutdown();
    }
    /// Initialize storage, OS keychain, coalescing background writers, and the
    /// dedicated-thread desktop audio pipeline (parking cleanly if no DAC exists).
    pub(crate) fn new(data_dir: &Path, logger: Arc<dyn Logger>) -> Fallible<Self> {
        let storage = Arc::new(SqliteStorage::new(data_dir, Arc::clone(&logger))?);
        let keychain = Arc::new(OsKeychainStore::new(Arc::clone(&logger)));
        let clock = Arc::new(PlaybackClock::new());
        let (saved_prefs, prefs_unreadable) = match storage.load_client_prefs() {
            Ok(rec) => (prefs::from_storage(rec), false),
            Err(err) => {
                logger.emit(
                    Level::Warn,
                    log_events::PREFS_LOAD_FAILED,
                    &[("code", err.code.as_str().log_value())],
                );
                (UiPrefs::default(), true)
            }
        };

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

        let (audio_output, active_device) = match DesktopAudioOutput::start_or_park(
            saved_prefs.session.output_device_id.as_deref(),
            sink,
            on_disconnect,
            Arc::clone(&logger),
        ) {
            Ok(out) => {
                let handle = out.active_device_handle();
                audio_engine.set_output_sample_rate(out.sample_rate());
                (Some(out), handle)
            }
            Err(err) => {
                logger.emit(
                    Level::Warn,
                    log_events::AUDIO_INIT_FAILED,
                    &[("error", err.public_message.as_str().log_value())],
                );
                (None, Arc::new(RwLock::new(None)))
            }
        };

        let session: Arc<RwLock<Option<ActiveServer>>> = Arc::new(RwLock::new(None));
        let art_limiter = Arc::new(ArtFetchLimiter::new(
            DEFAULT_MAX_CONCURRENT_ART,
            Arc::clone(&logger),
        ));
        let (prefs_writer, play_queue_writer, outbox_flusher) =
            spawn_background_writers(&storage, &session, &logger)?;
        let mpris = crate::host_mpris::start_desktop_mpris(&storage, &session, &clock, &logger);

        logger.emit(
            Level::Info,
            log_events::HOST_STARTED,
            &[("data_dir", data_dir.to_string_lossy().as_ref().log_value())],
        );

        Ok(Self {
            storage,
            keychain,
            clock,
            audio_engine: Arc::new(Mutex::new(AudioEngineState {
                engine: audio_engine,
                active_stream: None,
                preloaded_stream: None,
            })),
            audio_output: Arc::new(Mutex::new(audio_output)),
            active_device,
            reopening_output: Arc::new(AtomicBool::new(false)),
            art_limiter,
            session,
            playback_gate: PlaybackGate::new(),
            playback_sources: PlaybackSources::default(),
            prefs_writer,
            play_queue_writer,
            outbox_flusher,
            prefs_unreadable: AtomicBool::new(prefs_unreadable),
            shutdown_done: AtomicBool::new(false),
            mpris,
            updater: crate::host_updates::DesktopUpdater::new(data_dir, Arc::clone(&logger)),
            local_server: Arc::new(LocalServerManager::new(
                data_dir.join("local-server"),
                Arc::clone(&logger),
            )),
            logger,
        })
    }

    pub(crate) fn try_reopen_default_output(&self) {
        if self
            .active_device
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
        {
            return;
        }
        reopen_default_output_blocking(
            &self.audio_output,
            &self.audio_engine,
            self.logger.as_ref(),
        );
    }

    pub(crate) fn spawn_reopen_default_output(&self) {
        if self
            .reopening_output
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let audio_output = Arc::clone(&self.audio_output);
        let audio_engine = Arc::clone(&self.audio_engine);
        let logger = Arc::clone(&self.logger);
        let flag = Arc::clone(&self.reopening_output);
        if std::thread::Builder::new()
            .name("timbre-audio-reopen".to_owned())
            .spawn(move || {
                struct ResetFlag(Arc<AtomicBool>);
                impl Drop for ResetFlag {
                    fn drop(&mut self) {
                        self.0.store(false, Ordering::Release);
                    }
                }
                let _reset = ResetFlag(flag);
                reopen_default_output_blocking(&audio_output, &audio_engine, logger.as_ref());
            })
            .is_err()
        {
            self.reopening_output.store(false, Ordering::Release);
        }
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
            respect_env_proxy: !crate::host_local::is_loopback_url(base_url),
            ..HttpClientConfig::default()
        })?);
        let mut config = TimbreApiConfig::new(base_url, credential);
        config.logger = Arc::clone(&self.logger);
        Ok(Arc::new(TimbreApiBackend::new(http, config)?))
    }

    pub(crate) fn try_load_ui_prefs(&self) -> Fallible<UiPrefs> {
        match self.storage.load_client_prefs() {
            Ok(rec) => {
                self.prefs_unreadable.store(false, Ordering::Release);
                Ok(prefs::from_storage(rec))
            }
            Err(err) => {
                self.prefs_unreadable.store(true, Ordering::Release);
                self.logger.emit(
                    Level::Warn,
                    log_events::PREFS_LOAD_FAILED,
                    &[("code", err.code.as_str().log_value())],
                );
                Err(err)
            }
        }
    }

    pub(crate) fn upsert_saved_server(&self, server: &SavedServer) {
        let Ok(mut ui_prefs) = self.try_load_ui_prefs() else {
            return;
        };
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

    pub(crate) fn save_ui_prefs_async(&self, ui_prefs: &UiPrefs) {
        if self.prefs_unreadable.load(Ordering::Acquire) {
            self.logger.emit(
                Level::Warn,
                log_events::PREFS_WRITE_FAILED,
                &[("code", "skipped_unreadable".log_value())],
            );
            return;
        }
        self.prefs_writer.enqueue(prefs::to_storage(ui_prefs));
    }

    pub(crate) fn save_ui_prefs_sync(&self, ui_prefs: &UiPrefs) {
        if self.prefs_unreadable.load(Ordering::Acquire) {
            self.logger.emit(
                Level::Warn,
                log_events::PREFS_WRITE_FAILED,
                &[("code", "skipped_unreadable".log_value())],
            );
            return;
        }
        self.prefs_writer
            .write_sync_override(prefs::to_storage(ui_prefs));
    }

    pub(crate) fn restore_outbox(&self, server_id: &ServerId) -> Fallible<OutboxQueue> {
        let nonce = crate::prefs::now_nanos_nonce();
        let snap = self.storage.load_outbox(server_id)?;
        Ok(OutboxQueue::from_snapshot("desktop", nonce, snap))
    }
}

type BackgroundWriters = (
    Arc<CoalescingSlot<ClientPrefsRecord>>,
    Arc<CoalescingSlot<RemotePlayQueueJob>>,
    Arc<CoalescingSlot<ServerId>>,
);

fn spawn_background_writers(
    storage: &Arc<SqliteStorage>,
    session: &Arc<RwLock<Option<ActiveServer>>>,
    logger: &Arc<dyn Logger>,
) -> Fallible<BackgroundWriters> {
    let prefs_storage = Arc::clone(storage);
    let prefs_logger = Arc::clone(logger);
    let prefs_writer = CoalescingSlot::spawn("timbre-prefs-writer", move |rec| {
        if let Err(err) = prefs_storage.save_client_prefs(&rec) {
            prefs_logger.emit(
                Level::Warn,
                log_events::PREFS_WRITE_FAILED,
                &[("code", err.code.as_str().log_value())],
            );
        }
    })?;
    let pq_logger = Arc::clone(logger);
    let play_queue_writer = CoalescingSlot::spawn(
        "timbre-queue-sync",
        move |(backend, queue): RemotePlayQueueJob| {
            if let Err(err) = backend.save_play_queue(&queue) {
                pq_logger.emit(
                    Level::Warn,
                    log_events::REMOTE_OP_FAILED,
                    &[
                        ("op", "save_play_queue".log_value()),
                        ("code", err.code.as_str().log_value()),
                    ],
                );
            }
        },
    )?;
    let outbox_session = Arc::clone(session);
    let outbox_storage = Arc::clone(storage);
    let outbox_logger = Arc::clone(logger);
    let outbox_flusher =
        CoalescingSlot::spawn("timbre-outbox-flush", move |server_id: ServerId| {
            flush_outbox_for_session(
                &outbox_session,
                &outbox_storage,
                outbox_logger.as_ref(),
                &server_id,
            );
        })?;
    Ok((prefs_writer, play_queue_writer, outbox_flusher))
}
