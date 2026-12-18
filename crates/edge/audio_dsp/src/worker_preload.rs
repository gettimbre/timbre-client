//! Gapless preloads open their source on a thread of their own: probing a
//! range-backed source waits on the network, and the active track must keep
//! filling the PCM ring meanwhile.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use timbre_client_kernel::{Level, LogValue, ReplayGain};

use crate::decode::TrackDecoder;
use crate::events::{emit, failures, log_events};
use crate::ring::PCM_RING_SECONDS;
use crate::source::{AbortToken, AudioSource};
use crate::worker::{DecoderWorker, WorkerCmd};

pub(crate) struct PreloadedTrack {
    pub(crate) track_key: u64,
    pub(crate) decoder: TrackDecoder,
    pub(crate) replay_gain: ReplayGain,
    pub(crate) duration_ms: u64,
    pub(crate) queue_generation: u64,
    pub(crate) cancel_flag: Arc<AtomicBool>,
}

/// Cancels a preload whose thread ends without a decoder, by an error or a
/// panic, so the end of the active track does not wait for it.
struct CancelUnlessOpened(Option<Arc<AtomicBool>>);

impl Drop for CancelUnlessOpened {
    fn drop(&mut self) {
        if let Some(flag) = &self.0 {
            flag.store(true, Ordering::Release);
        }
    }
}

impl DecoderWorker {
    pub(crate) fn cmd_preload_next(
        &mut self,
        track_key: u64,
        source: AudioSource,
        replay_gain: ReplayGain,
        duration_ms: u64,
        queue_generation: u64,
    ) {
        if self.control.queue_generation.load(Ordering::Acquire) != queue_generation {
            return;
        }
        self.preloaded = None;
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.control
            .install_preload_cancel(Arc::clone(&cancel_flag));
        // Re-verify queue_generation after installing the cancel flag to close
        // any TOCTOU window with a concurrent `set_queue_generation`.
        if self.control.queue_generation.load(Ordering::Acquire) != queue_generation {
            return;
        }

        let hint = source.container_hint().map(str::to_owned);
        let token = AbortToken::with_cancel(
            self.control.load_generation_ref(),
            self.control.load_generation(),
            Arc::clone(&cancel_flag),
        );
        let reply = self.cmd_tx.clone();
        let logger = Arc::clone(&self.logger);
        let flag = Arc::clone(&cancel_flag);
        let spawned = thread::Builder::new()
            .name("timbre-preload-open".to_owned())
            .spawn(move || {
                let mut ended = CancelUnlessOpened(Some(Arc::clone(&flag)));
                match TrackDecoder::open(source.into_abortable(token), hint.as_deref()) {
                    Ok(decoder) => {
                        ended.0 = None;
                        let _ = reply.send(WorkerCmd::PreloadOpened(Box::new(PreloadedTrack {
                            track_key,
                            decoder,
                            replay_gain,
                            duration_ms,
                            queue_generation,
                            cancel_flag: flag,
                        })));
                    }
                    Err(err) if err.code != failures::SOURCE_ABORTED => emit(
                        logger.as_ref(),
                        Level::Warn,
                        log_events::DECODE_ERROR,
                        &[
                            ("track_key", track_key.log_value()),
                            ("code", err.code.as_str().log_value()),
                        ],
                    ),
                    Err(_) => {}
                }
            });
        self.preload_opening = spawned.is_ok().then_some(cancel_flag);
    }

    pub(crate) fn cmd_preload_opened(&mut self, mut next: PreloadedTrack) {
        if self
            .preload_opening
            .as_ref()
            .is_some_and(|flag| Arc::ptr_eq(flag, &next.cancel_flag))
        {
            self.preload_opening = None;
        }
        if next.cancel_flag.load(Ordering::Acquire)
            || self.control.queue_generation.load(Ordering::Acquire) != next.queue_generation
        {
            return;
        }
        if next.duration_ms == 0 {
            next.duration_ms = next.decoder.duration_ms().unwrap_or(0);
        }
        emit(
            self.logger.as_ref(),
            Level::Debug,
            log_events::TRACK_PRELOADED,
            &[
                ("track_key", next.track_key.log_value()),
                ("queue_gen", next.queue_generation.log_value()),
            ],
        );
        self.preloaded = Some(next);
    }

    /// At the end of the active track, give a preload that is still opening
    /// the time the ring buffers: past that the next track cannot follow
    /// gaplessly anyway.
    /// Commands are served while waiting; `false` when one of them replaced
    /// or repositioned the active track.
    pub(crate) fn await_preload_open(&mut self, gen_id: u64) -> bool {
        let deadline =
            Instant::now() + Duration::from_secs(u64::try_from(PCM_RING_SECONDS).unwrap_or(2));
        while self
            .preload_opening
            .as_ref()
            .is_some_and(|flag| !flag.load(Ordering::Acquire))
            && Instant::now() < deadline
            && !self.shutdown
        {
            self.wait_for_cmd(Duration::from_millis(5));
            if self.active.as_ref().map(|a| a.generation_id) != Some(gen_id) {
                return false;
            }
        }
        self.preload_opening = None;
        true
    }
}
