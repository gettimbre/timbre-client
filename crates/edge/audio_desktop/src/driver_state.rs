//! Internal driver thread state, stream lifecycle, rollback on failed live
//! device swap, and disconnect recovery.

use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use cpal::Stream;
use cpal::traits::StreamTrait;
use timbre_client_kernel::{Fallible, Level, LogValue, Logger, PlaybackState};
use timbre_edge_audio_dsp::{AudioSink, SharedControl};

use crate::adapter::{DisconnectDispatcher, DisconnectReason};
use crate::devices::{AudioDeviceInfo, select_output_device};
use crate::driver::DriverCmd;
use crate::events::{emit, failures, log_events};
use crate::stream::{CallbackSink, build_typed_stream};

const SWAP_FADE_TIMEOUT: Duration = Duration::from_millis(25);
const SWAP_FADE_POLL: Duration = Duration::from_millis(2);
const SINK_RETURN_TIMEOUT: Duration = Duration::from_millis(500);

pub(crate) struct ActiveStream {
    pub(crate) stream_id: u64,
    pub(crate) stream: Stream,
    pub(crate) sink_return_rx: Receiver<AudioSink>,
    pub(crate) dispatcher: DisconnectDispatcher,
    pub(crate) info: AudioDeviceInfo,
    pub(crate) sample_rate: u32,
}

pub(crate) struct DriverState {
    pub(crate) control: Arc<SharedControl>,
    pub(crate) on_disconnect: Arc<dyn Fn(DisconnectReason) + Send + Sync>,
    pub(crate) logger: Arc<dyn Logger>,
    pub(crate) active_info: Arc<Mutex<Option<AudioDeviceInfo>>>,
    pub(crate) internal_tx: SyncSender<DriverCmd>,
    pub(crate) next_stream_id: u64,
    pub(crate) active: Option<ActiveStream>,
    pub(crate) parked_sink: Option<AudioSink>,
}

impl DriverState {
    pub(crate) fn open_stream(
        &mut self,
        device_id: Option<&str>,
        allow_default_fallback: bool,
    ) -> Fallible<AudioDeviceInfo> {
        let prev_device_id = self.active.as_ref().map(|a| a.info.id.clone());
        let prev_rate = self.control.output_sample_rate();
        match self.open_stream_once(device_id, allow_default_fallback, prev_rate) {
            Ok(info) => Ok(info),
            Err(err) => {
                // Always unmute swap state so the sink can never remain permanently
                // silenced after a failed live switch, and try restoring prior output.
                self.control.end_device_swap(prev_rate);
                if let Some(prev_id) = prev_device_id
                    && self.active.is_none()
                    && self.parked_sink.is_some()
                {
                    let _ = self.open_stream_once(Some(prev_id.as_str()), false, prev_rate);
                }
                Err(err)
            }
        }
    }

    fn open_stream_once(
        &mut self,
        device_id: Option<&str>,
        allow_default_fallback: bool,
        prev_rate: u32,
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
                self.control.end_device_swap(prev_rate);
                return Err(err);
            }
        };

        // Apply new sample rate and unmute swap ONLY after stream construction succeeded.
        self.control.end_device_swap(sample_rate);
        if let Err(err) = stream.play() {
            self.control.end_device_swap(prev_rate);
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
            .unwrap_or_else(PoisonError::into_inner) = Some(info.clone());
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

    pub(crate) fn reclaim_sink(&mut self) -> Fallible<AudioSink> {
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

    pub(crate) fn drop_dead_stream(&mut self, stream_id: u64, reason: DisconnectReason) {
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
            *self
                .active_info
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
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
