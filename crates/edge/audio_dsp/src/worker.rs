//! Dedicated decoder and DSP worker thread state and non-reentrant main loop.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError};
use std::time::Duration;

use rtrb::Producer;
use timbre_client_kernel::{Level, LogValue, Logger, ReplayGain};

use crate::channels::{map_symphonia_to_stereo, map_to_stereo};
use crate::decode::TrackDecoder;
use crate::engine_types::SeekResult;
use crate::events::{emit, failures, log_events};
use crate::gain::{
    GainConfig, apply_ramped_linear_gain, apply_soft_clip, compute_linear_gain, gain_ramp_step,
};
use crate::resample::ContinuousResampler;
use crate::ring::{AudioEvent, STEREO_CHANNELS, SharedControl, TimelineMarker};
use crate::source::AudioSource;
use crate::worker_io::RING_BACKPRESSURE_POLL;
use crate::worker_preload::PreloadedTrack;
use crate::worker_splice::apply_cosine_fade_in_progress;

const IDLE_WAIT_POLL: Duration = Duration::from_millis(10);

pub(crate) enum WorkerCmd {
    Load {
        track_key: u64,
        source: AudioSource,
        replay_gain: ReplayGain,
        duration_ms: u64,
        start_offset_ms: u64,
        origin_ms: u64,
        generation_id: u64,
    },
    PreloadNext {
        track_key: u64,
        source: AudioSource,
        replay_gain: ReplayGain,
        duration_ms: u64,
        queue_generation: u64,
    },
    PreloadOpened(Box<PreloadedTrack>),
    Seek {
        target_ms: u64,
        expected_track_key: Option<u64>,
        generation_id: Option<u64>,
        load_gen: u64,
        cancel_seq: u64,
        reply: Option<SyncSender<SeekResult>>,
    },
    SetQueueGeneration(u64),
    SyncOutputSampleRate,
    SpliceFallback {
        track_key: u64,
        source: AudioSource,
        actual_start_ms: u64,
        replay_gain: ReplayGain,
        duration_ms: u64,
    },
    Stop {
        generation_id: u64,
    },
    SetGainConfig(GainConfig),
    Shutdown,
}

pub(crate) struct ActiveTrack {
    pub(crate) track_key: u64,
    pub(crate) decoder: TrackDecoder,
    pub(crate) replay_gain: ReplayGain,
    pub(crate) linear_gain: f32,
    pub(crate) target_linear_gain: f32,
    pub(crate) gain_ramp_step: f32,
    pub(crate) duration_ms: u64,
    pub(crate) emitted_out_frames: u64,
    pub(crate) track_start_ring_frame: u64,
    pub(crate) decoder_origin_ms: u64,
    pub(crate) generation_id: u64,
    pub(crate) discard_out_frames: u64,
    pub(crate) fade_in_pos: usize,
    pub(crate) fade_in_len: usize,
    pub(crate) stitched_queue_gen: Option<u64>,
    pub(crate) cancel_flag: Arc<AtomicBool>,
}

pub(crate) struct DecoderWorker {
    cmd_rx: Receiver<WorkerCmd>,
    pub(crate) cmd_tx: Sender<WorkerCmd>,
    pub(crate) pcm_tx: Producer<f32>,
    pub(crate) marker_tx: Producer<TimelineMarker>,
    pub(crate) event_tx: Producer<AudioEvent>,
    pub(crate) control: Arc<SharedControl>,
    pub(crate) logger: Arc<dyn Logger>,
    pub(crate) output_sample_rate: u32,
    pub(crate) gain_config: GainConfig,
    pub(crate) resampler: ContinuousResampler,
    pub(crate) produced_ring_frames: u64,
    pub(crate) last_emitted_stereo: [f32; STEREO_CHANNELS],
    pub(crate) active: Option<ActiveTrack>,
    pub(crate) preloaded: Option<PreloadedTrack>,
    pub(crate) preload_opening: Option<Arc<AtomicBool>>,
    pub(crate) last_eof_track: Option<(u64, u64, u64)>,
    pub(crate) raw_pcm: Vec<f32>,
    pub(crate) stereo_pcm: Vec<f32>,
    pub(crate) pending_out: Vec<f32>,
    pub(crate) pending_out_offset: usize,
    pub(crate) pending_out_gen: u64,
    pub(crate) shutdown: bool,
}

impl DecoderWorker {
    pub(crate) fn new(
        (cmd_tx, cmd_rx): (Sender<WorkerCmd>, Receiver<WorkerCmd>),
        pcm_tx: Producer<f32>,
        marker_tx: Producer<TimelineMarker>,
        event_tx: Producer<AudioEvent>,
        control: Arc<SharedControl>,
        logger: Arc<dyn Logger>,
        output_sample_rate: u32,
    ) -> Self {
        let rate = output_sample_rate.max(8_000);
        Self {
            cmd_rx,
            cmd_tx,
            pcm_tx,
            marker_tx,
            event_tx,
            control,
            logger,
            output_sample_rate: rate,
            gain_config: GainConfig::default(),
            resampler: ContinuousResampler::bypass(rate),
            produced_ring_frames: 0,
            last_emitted_stereo: [0.0, 0.0],
            active: None,
            preloaded: None,
            preload_opening: None,
            last_eof_track: None,
            raw_pcm: Vec::with_capacity(8_192),
            stereo_pcm: Vec::with_capacity(8_192),
            pending_out: Vec::with_capacity(16_384),
            pending_out_offset: 0,
            pending_out_gen: 0,
            shutdown: false,
        }
    }

    pub(crate) fn run(mut self) {
        emit(
            self.logger.as_ref(),
            Level::Info,
            log_events::ENGINE_STARTED,
            &[("output_rate", self.output_sample_rate.log_value())],
        );

        while !self.shutdown {
            self.drain_pending_commands();
            if self.shutdown {
                break;
            }
            self.sync_output_sample_rate();

            if self.has_pending_out() {
                if !self.try_flush_pending_out() {
                    self.wait_for_cmd(RING_BACKPRESSURE_POLL);
                }
                continue;
            }

            if self.active.is_none() {
                self.wait_for_cmd(IDLE_WAIT_POLL);
                continue;
            }

            self.step_active_decode();
        }

        emit(
            self.logger.as_ref(),
            Level::Info,
            log_events::ENGINE_STOPPED,
            &[],
        );
    }

    pub(crate) fn wait_for_cmd(&mut self, timeout: Duration) {
        match self.cmd_rx.recv_timeout(timeout) {
            Ok(cmd) => self.handle_command(cmd),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => self.shutdown = true,
        }
    }

    fn drain_pending_commands(&mut self) {
        loop {
            match self.cmd_rx.try_recv() {
                Ok(cmd) => {
                    self.handle_command(cmd);
                    if self.shutdown {
                        return;
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.shutdown = true;
                    return;
                }
            }
        }
    }

    fn handle_command(&mut self, cmd: WorkerCmd) {
        match cmd {
            WorkerCmd::Load {
                track_key,
                source,
                replay_gain,
                duration_ms,
                start_offset_ms,
                origin_ms,
                generation_id,
            } => self.cmd_load(
                track_key,
                source,
                replay_gain,
                duration_ms,
                start_offset_ms,
                origin_ms,
                generation_id,
            ),
            WorkerCmd::PreloadNext {
                track_key,
                source,
                replay_gain,
                duration_ms,
                queue_generation,
            } => self.cmd_preload_next(
                track_key,
                source,
                replay_gain,
                duration_ms,
                queue_generation,
            ),
            WorkerCmd::Seek {
                target_ms,
                expected_track_key,
                generation_id,
                load_gen,
                cancel_seq,
                reply,
            } => self.cmd_seek(
                target_ms,
                expected_track_key,
                generation_id,
                load_gen,
                cancel_seq,
                reply,
            ),
            WorkerCmd::PreloadOpened(next) => self.cmd_preload_opened(*next),
            WorkerCmd::SetQueueGeneration(new_gen) => self.cmd_set_queue_generation(new_gen),
            WorkerCmd::SyncOutputSampleRate => self.sync_output_sample_rate(),
            WorkerCmd::SpliceFallback {
                track_key,
                source,
                actual_start_ms,
                replay_gain,
                duration_ms,
            } => self.cmd_splice_fallback(
                track_key,
                source,
                actual_start_ms,
                replay_gain,
                duration_ms,
            ),
            WorkerCmd::Stop { generation_id } => {
                self.active = None;
                self.preloaded = None;
                self.last_eof_track = None;
                self.clear_pending_out();
                self.control.clear_active_cancel();
                self.resampler.reset(self.produced_ring_frames);
                self.last_emitted_stereo = [0.0, 0.0];
                self.push_abort_marker(0, generation_id);
            }
            WorkerCmd::SetGainConfig(cfg) => {
                self.gain_config = cfg;
                if let Some(active) = &mut self.active {
                    let target = compute_linear_gain(active.replay_gain, cfg);
                    active.target_linear_gain = target;
                    active.gain_ramp_step =
                        gain_ramp_step(active.linear_gain, target, active.decoder.sample_rate());
                }
            }
            WorkerCmd::Shutdown => {
                self.shutdown = true;
                self.active = None;
                self.preloaded = None;
                self.last_eof_track = None;
                self.clear_pending_out();
                self.control.clear_active_cancel();
            }
        }
    }

    fn step_active_decode(&mut self) {
        if let Some(active) = &self.active
            && active.stitched_queue_gen.is_some()
            && self
                .control
                .rejected_stitched_track_key
                .load(Ordering::Acquire)
                == active.track_key
        {
            self.active = None;
            self.clear_pending_out();
            self.control.clear_active_cancel();
            return;
        }
        let Some(active) = &mut self.active else {
            return;
        };
        let gen_id = active.generation_id;
        let track_key = active.track_key;
        let in_channels = active.decoder.channels();

        match active.decoder.read_next_pcm(&mut self.raw_pcm) {
            Ok(true) => {
                if let Some(layout) = active.decoder.channel_layout() {
                    map_symphonia_to_stereo(&self.raw_pcm, layout, &mut self.stereo_pcm);
                } else {
                    map_to_stereo(&self.raw_pcm, in_channels, &mut self.stereo_pcm);
                }
                apply_ramped_linear_gain(
                    &mut self.stereo_pcm,
                    &mut active.linear_gain,
                    active.target_linear_gain,
                    active.gain_ramp_step,
                );

                self.pending_out.clear();
                self.pending_out_offset = 0;
                self.pending_out_gen = gen_id;
                if let Err(err) = self
                    .resampler
                    .process(&self.stereo_pcm, &mut self.pending_out)
                {
                    self.report_decode_error(track_key, gen_id, err.code);
                    self.active = None;
                    self.clear_pending_out();
                    self.control.clear_active_cancel();
                    self.push_abort_marker(track_key, gen_id);
                    return;
                }
                apply_soft_clip(&mut self.pending_out);

                if let Some(active_mut) = &mut self.active {
                    if active_mut.discard_out_frames > 0 {
                        let produced =
                            u64::try_from(self.pending_out.len() / STEREO_CHANNELS).unwrap_or(0);
                        let drop_n = active_mut.discard_out_frames.min(produced);
                        active_mut.discard_out_frames -= drop_n;
                        self.pending_out_offset = usize::try_from(drop_n)
                            .unwrap_or(0)
                            .saturating_mul(STEREO_CHANNELS);
                    }
                    if active_mut.fade_in_pos < active_mut.fade_in_len
                        && let Some(tail) = self.pending_out.get_mut(self.pending_out_offset..)
                    {
                        apply_cosine_fade_in_progress(
                            tail,
                            &mut active_mut.fade_in_pos,
                            active_mut.fade_in_len,
                        );
                    }
                }
                let _ = self.try_flush_pending_out();
            }
            Ok(false) => {
                if self.await_preload_open(gen_id) {
                    self.finish_active_track();
                }
            }
            Err(err) => {
                if err.code == failures::SOURCE_ABORTED {
                    return;
                }
                self.report_decode_error(track_key, gen_id, err.code);
                self.active = None;
                self.clear_pending_out();
                self.control.clear_active_cancel();
                self.push_abort_marker(track_key, gen_id);
            }
        }
    }
}
