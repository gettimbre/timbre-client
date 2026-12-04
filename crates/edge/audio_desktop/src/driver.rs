//! Dedicated non-UI OS thread owning `cpal::Host`, `cpal::Device`, and
//! `cpal::Stream` lifetimes with click-free device switching and auto-pause on disconnect.

use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::StreamTrait;
use cpal::{ErrorKind, Stream};
use timbre_client_kernel::{Fallible, Level, LogValue, Logger, PlaybackState};
use timbre_edge_audio_dsp::{AudioSink, SharedControl};

use crate::adapter::{DisconnectDispatcher, DisconnectReason, error_kind_label};
use crate::devices::{AudioDeviceInfo, select_output_device};
use crate::events::{emit, failures, log_events};
use crate::stream::{CallbackSink, build_typed_stream};

const SWAP_FADE_TIMEOUT: Duration = Duration::from_millis(25);
const SWAP_FADE_POLL: Duration = Duration::from_millis(2);
const SINK_RETURN_TIMEOUT: Duration = Duration::from_millis(500);
const DRIVER_CMD_CAPACITY: usize = 64;

pub(crate) enum DriverCmd {
    SwitchDevice {
        device_id: Option<String>,
        reply: Sender<Fallible<AudioDeviceInfo>>,
    },
    StreamDisconnected {
        stream_id: u64,
        reason: DisconnectReason,
    },
    StreamWarning {
        stream_id: u64,
        kind: ErrorKind,
    },
    Shutdown,
}

struct ActiveStream {
    stream_id: u64,
    stream: Stream,
    sink_return_rx: Receiver<AudioSink>,
    dispatcher: DisconnectDispatcher,
    info: AudioDeviceInfo,
    sample_rate: u32,
}

/// Handle to the desktop `cpal` audio output driver running on its own non-UI OS thread.
pub struct DesktopAudioOutput {
    cmd_tx: SyncSender<DriverCmd>,
    active_info: Arc<Mutex<AudioDeviceInfo>>,
    worker: Option<JoinHandle<()>>,
}

impl DesktopAudioOutput {
    /// Start the desktop audio driver on a dedicated non-UI OS thread.
    ///
    /// Opens `preferred_device_id` when available; if missing, logs
    /// `audio_desktop.device_fallback` and falls back to the OS default device.
    ///
    /// # Errors
    /// Returns a failure when no compatible desktop output device can be opened
    /// or the audio control thread cannot be spawned.
    pub fn start(
        preferred_device_id: Option<&str>,
        sink: AudioSink,
        on_disconnect: Arc<dyn Fn(DisconnectReason) + Send + Sync>,
        logger: Arc<dyn Logger>,
    ) -> Fallible<Self> {
        let preferred = preferred_device_id.map(str::to_owned);
        let initial_rate = sink.output_sample_rate();
        let active_info = Arc::new(Mutex::new(AudioDeviceInfo {
            id: String::new(),
            name: String::new(),
            is_default: true,
            default_sample_rate: initial_rate,
        }));
        let active_info_bg = Arc::clone(&active_info);
        let (cmd_tx, cmd_rx) = mpsc::sync_channel(DRIVER_CMD_CAPACITY);
        let (init_tx, init_rx) = mpsc::channel::<Fallible<AudioDeviceInfo>>();
        let internal_tx = cmd_tx.clone();

        let worker = thread::Builder::new()
            .name("timbre-audio-desktop".to_owned())
            .spawn(move || {
                run_driver_thread(
                    preferred.as_deref(),
                    sink,
                    on_disconnect,
                    logger,
                    active_info_bg,
                    &cmd_rx,
                    internal_tx,
                    &init_tx,
                );
            })
            .map_err(|e| {
                failures::stream_build_failed(format!("spawn audio control thread: {e}"))
            })?;

        let _ = init_rx.recv().map_err(|_| failures::driver_closed())??;

        Ok(Self {
            cmd_tx,
            active_info,
            worker: Some(worker),
        })
    }

    /// Currently active output device descriptor.
    pub fn active_device(&self) -> AudioDeviceInfo {
        self.active_info
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Currently active output stream sample rate in Hz.
    pub fn sample_rate(&self) -> u32 {
        self.active_device().default_sample_rate
    }

    /// Switch output cleanly to `device_id` (`None` selects the OS default output).
    ///
    /// Validates and selects the target device BEFORE tearing down the outgoing
    /// stream, applies an 8 ms cosine fade-out, swaps the `cpal` stream, updates
    /// the sample rate, and fades back in. Explicitly requested missing devices
    /// return an error without silently falling back to speakers.
    ///
    /// # Errors
    /// Returns a failure when the driver is closed or the target device cannot be opened.
    pub fn switch_device(&mut self, device_id: Option<&str>) -> Fallible<AudioDeviceInfo> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.cmd_tx
            .send(DriverCmd::SwitchDevice {
                device_id: device_id.map(str::to_owned),
                reply: reply_tx,
            })
            .map_err(|_| failures::driver_closed())?;
        reply_rx.recv().map_err(|_| failures::driver_closed())?
    }

    /// Shut down the active `cpal` stream and join the dedicated control thread.
    pub fn stop(&mut self) {
        let _ = self.cmd_tx.send(DriverCmd::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for DesktopAudioOutput {
    fn drop(&mut self) {
        self.stop();
    }
}

struct DriverState {
    control: Arc<SharedControl>,
    on_disconnect: Arc<dyn Fn(DisconnectReason) + Send + Sync>,
    logger: Arc<dyn Logger>,
    active_info: Arc<Mutex<AudioDeviceInfo>>,
    internal_tx: SyncSender<DriverCmd>,
    next_stream_id: u64,
    active: Option<ActiveStream>,
    parked_sink: Option<AudioSink>,
}

impl DriverState {
    fn open_stream(
        &mut self,
        device_id: Option<&str>,
        allow_default_fallback: bool,
    ) -> Fallible<AudioDeviceInfo> {
        // Validate and select the new device BEFORE tearing down any working stream.
        let host = cpal::default_host();
        let selected = select_output_device(
            &host,
            device_id,
            allow_default_fallback,
            self.logger.as_ref(),
        )?;

        let sample_rate = selected.config.sample_rate();
        let sink = self.reclaim_sink()?;
        let prev_rate = self.control.output_sample_rate();

        let stream_id = self.next_stream_id;
        self.next_stream_id = self.next_stream_id.saturating_add(1);

        let (return_tx, return_rx) = mpsc::sync_channel(1);
        let callback_sink = CallbackSink {
            sink: Some(sink),
            return_tx,
        };
        let dispatcher = DisconnectDispatcher::new(Arc::clone(&self.on_disconnect));

        let stream = match build_typed_stream(
            &selected.device,
            selected.config,
            callback_sink,
            Arc::clone(&self.control),
            stream_id,
            self.internal_tx.clone(),
        ) {
            Ok(s) => s,
            Err(err) => {
                if let Ok(recovered) = return_rx.recv_timeout(SINK_RETURN_TIMEOUT) {
                    self.parked_sink = Some(recovered);
                }
                return Err(err);
            }
        };

        // Apply new sample rate and unmute swap ONLY after stream construction succeeded.
        self.control.end_device_swap(sample_rate);
        if let Err(err) = stream.play() {
            self.control.set_output_sample_rate(prev_rate);
            drop(stream);
            if let Ok(recovered) = return_rx.recv_timeout(SINK_RETURN_TIMEOUT) {
                self.parked_sink = Some(recovered);
            }
            return Err(failures::stream_play_failed(format!("cpal play: {err}")));
        }

        let mut info = selected.info;
        info.default_sample_rate = sample_rate;
        *self
            .active_info
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = info.clone();
        self.active = Some(ActiveStream {
            stream_id,
            stream,
            sink_return_rx: return_rx,
            dispatcher,
            info: info.clone(),
            sample_rate,
        });

        emit(
            self.logger.as_ref(),
            Level::Info,
            log_events::DEVICE_OPENED,
            &[
                ("device_id", info.id.log_value()),
                ("sample_rate", sample_rate.log_value()),
                ("fallback", selected.fell_back_to_default.log_value()),
            ],
        );
        Ok(info)
    }

    fn reclaim_sink(&mut self) -> Fallible<AudioSink> {
        if let Some(sink) = self.parked_sink.take() {
            return Ok(sink);
        }
        if let Some(active) = self.active.take() {
            self.control.begin_device_swap();
            let deadline = Instant::now() + SWAP_FADE_TIMEOUT;
            while !self.control.is_faded_out() && Instant::now() < deadline {
                thread::sleep(SWAP_FADE_POLL);
            }
            let _ = active.stream.pause();
            drop(active.stream);
            return active
                .sink_return_rx
                .recv_timeout(SINK_RETURN_TIMEOUT)
                .map_err(|_| failures::driver_closed());
        }
        Err(failures::driver_closed())
    }

    fn drop_dead_stream(&mut self, stream_id: u64, reason: DisconnectReason) {
        let matches = self
            .active
            .as_ref()
            .is_some_and(|a| a.stream_id == stream_id);
        if !matches {
            return;
        }
        if let Some(dead) = self.active.take() {
            emit(
                self.logger.as_ref(),
                Level::Warn,
                log_events::DEVICE_DISCONNECTED,
                &[
                    ("device_id", dead.info.id.log_value()),
                    ("sample_rate", dead.sample_rate.log_value()),
                    ("reason", reason.as_str().log_value()),
                ],
            );
            drop(dead.stream);
            if let Ok(recovered) = dead.sink_return_rx.recv_timeout(SINK_RETURN_TIMEOUT) {
                self.parked_sink = Some(recovered);
            }
            if !self.control.is_stopped() {
                self.control.clock().set_state(PlaybackState::Paused);
            }
            let _ = dead.dispatcher.dispatch(reason);
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "driver thread startup wires channels, logger, and disconnect hook once"
)]
fn run_driver_thread(
    preferred_device_id: Option<&str>,
    sink: AudioSink,
    on_disconnect: Arc<dyn Fn(DisconnectReason) + Send + Sync>,
    logger: Arc<dyn Logger>,
    active_info: Arc<Mutex<AudioDeviceInfo>>,
    cmd_rx: &Receiver<DriverCmd>,
    internal_tx: SyncSender<DriverCmd>,
    init_tx: &Sender<Fallible<AudioDeviceInfo>>,
) {
    let control = sink.control();
    let mut state = DriverState {
        control,
        on_disconnect,
        logger,
        active_info,
        internal_tx,
        next_stream_id: 1,
        active: None,
        parked_sink: Some(sink),
    };

    emit(
        state.logger.as_ref(),
        Level::Info,
        log_events::DRIVER_STARTED,
        &[],
    );

    match state.open_stream(preferred_device_id, true) {
        Ok(info) => {
            let _ = init_tx.send(Ok(info));
        }
        Err(err) => {
            let _ = init_tx.send(Err(err));
            return;
        }
    }

    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            DriverCmd::SwitchDevice { device_id, reply } => {
                let outcome = state.open_stream(device_id.as_deref(), false);
                if let Ok(info) = &outcome {
                    emit(
                        state.logger.as_ref(),
                        Level::Info,
                        log_events::DEVICE_SWITCHED,
                        &[
                            ("device_id", info.id.log_value()),
                            ("sample_rate", info.default_sample_rate.log_value()),
                        ],
                    );
                }
                let _ = reply.send(outcome);
            }
            DriverCmd::StreamDisconnected { stream_id, reason } => {
                state.drop_dead_stream(stream_id, reason);
            }
            DriverCmd::StreamWarning { stream_id, kind } => {
                emit(
                    state.logger.as_ref(),
                    Level::Warn,
                    log_events::STREAM_WARNING,
                    &[
                        ("stream_id", stream_id.log_value()),
                        ("kind", error_kind_label(kind).log_value()),
                    ],
                );
            }
            DriverCmd::Shutdown => break,
        }
    }

    let _ = state.reclaim_sink();
    emit(
        state.logger.as_ref(),
        Level::Info,
        log_events::DRIVER_STOPPED,
        &[],
    );
}
