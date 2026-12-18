//! Keeps the engine attached to an output device: reopens the default one
//! when it was parked or its route moved, and pauses when it is gone.

use crate::events::log_events;
use crate::playback_gate::{AudioEngineState, PlaybackGate};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};
use timbre_client_kernel::{Level, LogValue, Logger};
use timbre_edge_audio_desktop::{AudioDeviceInfo, DesktopAudioOutput, DisconnectReason};
use timbre_edge_audio_dsp::AudioSink;

/// One route switch is announced several times in a row (per role, per
/// Bluetooth profile). Opening after the last of them avoids a second gap.
const ROUTE_SETTLE: Duration = Duration::from_millis(150);

/// A driver that loses every stream it opens must not be reopened forever.
const MAX_MOVES: u32 = 5;
const MOVES_WINDOW: Duration = Duration::from_secs(10);

/// Route changes that follow one another closely.
#[derive(Default)]
struct RouteMoves {
    count: u32,
    last: Option<Instant>,
}

impl RouteMoves {
    /// Count a change at `now`. Returns whether following it is worthwhile.
    fn follow(&mut self, now: Instant) -> bool {
        if self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) > MOVES_WINDOW)
        {
            self.count = 0;
        }
        self.last = Some(now);
        self.count = self.count.saturating_add(1);
        self.count <= MAX_MOVES
    }
}

/// Whether sound can go on at once on the current default device. WASAPI
/// reports a moved default route as an invalidated stream.
const fn moves_to_default(reason: DisconnectReason) -> bool {
    matches!(
        reason,
        DisconnectReason::DefaultRouteChanged | DisconnectReason::StreamInvalidated
    )
}

/// The output device slot and everything that has to follow it.
#[derive(Clone)]
pub(crate) struct OutputLink {
    output: Arc<Mutex<Option<DesktopAudioOutput>>>,
    engine: Arc<Mutex<AudioEngineState>>,
    gate: Arc<PlaybackGate>,
    reopening: Arc<AtomicBool>,
    /// The route moved and playback has not followed it yet.
    moved: Arc<AtomicBool>,
    moves: Arc<Mutex<RouteMoves>>,
    logger: Arc<dyn Logger>,
}

impl OutputLink {
    /// Open the preferred device, parking `sink` when there is none.
    pub(crate) fn start(
        preferred_device_id: Option<&str>,
        sink: AudioSink,
        engine: &Arc<Mutex<AudioEngineState>>,
        gate: &Arc<PlaybackGate>,
        logger: &Arc<dyn Logger>,
    ) -> (Self, Arc<RwLock<Option<AudioDeviceInfo>>>) {
        let link = Self {
            output: Arc::default(),
            engine: Arc::clone(engine),
            gate: Arc::clone(gate),
            reopening: Arc::default(),
            moved: Arc::default(),
            moves: Arc::default(),
            logger: Arc::clone(logger),
        };
        let on_disconnect = {
            let link = link.clone();
            Arc::new(move |reason| link.on_disconnect(reason))
        };
        // Held until the slot is filled: a disconnect during the start waits
        // for the output instead of finding none.
        let mut slot = lock(&link.output);
        let device = match DesktopAudioOutput::start_or_park(
            preferred_device_id,
            sink,
            on_disconnect,
            Arc::clone(logger),
        ) {
            Ok(output) => {
                let device = output.active_device_handle();
                lock(engine)
                    .engine
                    .set_output_sample_rate(output.sample_rate());
                *slot = Some(output);
                device
            }
            Err(err) => {
                link.log_failure(&err.public_message);
                Arc::default()
            }
        };
        drop(slot);
        (link, device)
    }

    pub(crate) fn output(&self) -> Arc<Mutex<Option<DesktopAudioOutput>>> {
        Arc::clone(&self.output)
    }

    /// Runs on the audio driver thread, which a reopen needs to be free.
    fn on_disconnect(&self, reason: DisconnectReason) {
        self.logger.emit(
            Level::Warn,
            log_events::OUTPUT_DISCONNECTED,
            &[("reason", reason.as_str().log_value())],
        );
        if moves_to_default(reason) && lock(&self.moves).follow(Instant::now()) {
            self.moved.store(true, Ordering::Release);
            if self.spawn_reopen_after(ROUTE_SETTLE) {
                return;
            }
            self.moved.store(false, Ordering::Release);
        }
        follow_output(&self.engine, &self.gate, false);
    }

    /// Attach the default device in the background if none is attached.
    pub(crate) fn spawn_reopen(&self) {
        let _ = self.spawn_reopen_after(Duration::ZERO);
    }

    /// Returns `false` when no thread is there to do it.
    fn spawn_reopen_after(&self, mut delay: Duration) -> bool {
        if self.reopening.swap(true, Ordering::AcqRel) {
            // The running thread looks at `moved` once more before it ends.
            return true;
        }
        let link = self.clone();
        let mut reset = ResetFlag(Arc::clone(&self.reopening));
        std::thread::Builder::new()
            .name("timbre-audio-reopen".to_owned())
            .spawn(move || {
                loop {
                    std::thread::sleep(delay);
                    let moved = link.moved.swap(false, Ordering::AcqRel);
                    let attached = link.reopen_if_parked();
                    if moved {
                        follow_output(&link.engine, &link.gate, attached);
                    }
                    drop(reset);
                    if !link.moved.load(Ordering::Acquire)
                        || link.reopening.swap(true, Ordering::AcqRel)
                    {
                        return;
                    }
                    reset = ResetFlag(Arc::clone(&link.reopening));
                    delay = ROUTE_SETTLE;
                }
            })
            .is_ok()
    }

    /// Attach the default device unless one is attached. Returns whether an
    /// output is attached now.
    pub(crate) fn reopen_if_parked(&self) -> bool {
        let mut slot = lock(&self.output);
        let Some(output) = slot.as_mut() else {
            return false;
        };
        if output.has_active_device() {
            return true;
        }
        match output.switch_device(None) {
            Ok(info) => {
                lock(&self.engine)
                    .engine
                    .set_output_sample_rate(info.default_sample_rate);
                true
            }
            Err(err) => {
                self.log_failure(&err.public_message);
                false
            }
        }
    }

    fn log_failure(&self, message: &str) {
        self.logger.emit(
            Level::Warn,
            log_events::AUDIO_INIT_FAILED,
            &[("error", message.log_value())],
        );
    }
}

struct ResetFlag(Arc<AtomicBool>);

impl Drop for ResetFlag {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// The audio driver paused the sink when the stream died. Go on if the sound
/// has somewhere to go and the user has not paused meanwhile; otherwise record
/// the pause, so that a track still loading does not start by itself once a
/// device appears.
fn follow_output(engine: &Mutex<AudioEngineState>, gate: &PlaybackGate, attached: bool) {
    let state = lock(engine);
    if !attached {
        gate.set_paused(true);
        state.engine.pause();
    } else if !gate.is_paused() && state.active_stream.is_some() {
        state.engine.play();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_seek::tests::{make_wav_pcm16, sample_track};
    use crate::playback_gate::{ActiveStreamMeta, StreamMode};
    use timbre_client_kernel::{
        AudioDsp, NoopLogger, PlaybackClock, PlaybackState, ReplayGain, ServerId,
    };
    use timbre_edge_audio_dsp::{AudioEngine, AudioSource, LoadTrack};

    fn render_until(sink: &mut AudioSink, clock: &PlaybackClock, want: PlaybackState) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut pcm = vec![0.0f32; 480 * 2];
        while Instant::now() < deadline {
            let _ = sink.render_pcm(&mut pcm);
            if clock.state() == want {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }

    #[test]
    fn a_driver_that_keeps_losing_its_stream_is_given_up_on() {
        let start = Instant::now();
        let mut moves = RouteMoves::default();
        for i in 0..MAX_MOVES {
            assert!(moves.follow(start + ROUTE_SETTLE * i));
        }
        let last = start + ROUTE_SETTLE * MAX_MOVES;
        assert!(!moves.follow(last));
        assert!(moves.follow(last + MOVES_WINDOW + ROUTE_SETTLE));
    }

    #[test]
    fn a_moved_route_plays_on_and_a_lost_device_stays_paused() {
        assert!(moves_to_default(DisconnectReason::DefaultRouteChanged));
        assert!(moves_to_default(DisconnectReason::StreamInvalidated));
        assert!(!moves_to_default(DisconnectReason::OutputRemoved));
        assert!(!moves_to_default(DisconnectReason::BackendFailure));

        let clock = Arc::new(PlaybackClock::new());
        let (engine, mut sink) =
            AudioEngine::new(48_000, Arc::clone(&clock), Arc::new(NoopLogger)).expect("engine");
        engine
            .load(LoadTrack {
                track_key: 1,
                source: AudioSource::from_bytes(
                    make_wav_pcm16(48_000, 60_000),
                    Some("wav".to_owned()),
                ),
                replay_gain: ReplayGain::default(),
                duration_ms: 60_000,
                start_offset_ms: 0,
            })
            .expect("load");
        engine.play();
        let control = engine.control();
        let engine = Mutex::new(AudioEngineState {
            engine,
            active_stream: Some(ActiveStreamMeta {
                server_id: ServerId::new("srv-out").expect("server id"),
                track: sample_track(),
                track_key: 1,
                duration_ms: 60_000,
                origin_ms: 0,
                mode: StreamMode::Range,
            }),
            preloaded_stream: None,
        });
        let gate = PlaybackGate::new();
        assert!(render_until(&mut sink, &clock, PlaybackState::Playing));

        control.pause_for_disconnect();
        assert!(render_until(&mut sink, &clock, PlaybackState::Paused));
        follow_output(&engine, &gate, true);
        assert!(render_until(&mut sink, &clock, PlaybackState::Playing));

        control.pause_for_disconnect();
        follow_output(&engine, &gate, false);
        assert!(gate.is_paused(), "a track still loading must not start");
        assert!(render_until(&mut sink, &clock, PlaybackState::Paused));

        // A route change later does not undo that pause.
        follow_output(&engine, &gate, true);
        assert!(gate.is_paused());
        for _ in 0..20 {
            let _ = sink.render_pcm(&mut [0.0f32; 960]);
        }
        assert_eq!(clock.state(), PlaybackState::Paused);
    }
}
