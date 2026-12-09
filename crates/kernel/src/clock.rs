//! Lock-free real-time playback clock shared between the audio sink and UI.
//!
//! Coordinates multi-field track switches, seeks, and sample advances with a
//! seqlock over `std::sync::atomic` so readers never observe torn tuples and
//! the real-time audio callback never spins or allocates.

use std::sync::atomic::{AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering, fence};

/// Default sample rate assumed before a track is loaded.
pub const DEFAULT_SAMPLE_RATE: u32 = 48_000;

/// Maximum volume in milliscale (`1000` == 100%).
pub const MAX_VOLUME_MILLI: u16 = 1_000;

/// Discrete transport state mirrored inside [`PlaybackClock`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PlaybackState {
    /// No active playback.
    Stopped = 0,
    /// Audio frames are actively advancing.
    Playing = 1,
    /// Output is paused at the current playhead.
    Paused = 2,
    /// Waiting on network or decoder frames before resuming.
    Buffering = 3,
}

impl PlaybackState {
    const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Playing,
            2 => Self::Paused,
            3 => Self::Buffering,
            _ => Self::Stopped,
        }
    }
}

/// Outcome of a wait-free generation-scoped playhead advance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClockAdvance {
    /// Sample delta was applied to the active track generation.
    Applied,
    /// Active track generation had already moved past `expected_generation`.
    Stale,
    /// Another writer currently holds the seqlock; caller should carry frames forward.
    Contended,
}

/// Consistent point-in-time view read from [`PlaybackClock`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockSnapshot {
    /// Consumed sample frames in the current track.
    pub position_samples: u64,
    /// Playback position in milliseconds derived from `position_samples`.
    pub position_ms: u64,
    /// Current stream sample rate in Hz.
    pub sample_rate: u32,
    /// Current track duration in milliseconds.
    pub duration_ms: u64,
    /// Monotonic generation bumped on seek, track switch, or queue mutation.
    pub generation_id: u64,
    /// Current transport state.
    pub state: PlaybackState,
    /// Volume in `0..=1000`.
    pub volume_milli: u16,
}

impl ClockSnapshot {
    /// Normalized playback fraction in `0.0..=1.0`.
    pub fn progress(self) -> f32 {
        if self.duration_ms == 0 {
            return 0.0;
        }
        let ratio = (u128::from(self.position_ms).min(u128::from(self.duration_ms)) * 1_000_000)
            / u128::from(self.duration_ms);
        let scaled = u32::try_from(ratio).unwrap_or(1_000_000);
        #[expect(
            clippy::cast_precision_loss,
            reason = "scaled is bounded to 0..=1_000_000 which fits exactly in f32 mantissa"
        )]
        let value = (scaled as f32) / 1_000_000.0;
        value.clamp(0.0, 1.0)
    }
}

/// Lock-free seqlock-guarded atomic playback clock.
///
/// The real-time audio callback updates sample counters without allocating or
/// blocking; UI paint loops read tear-free snapshots at display refresh rates.
#[derive(Debug)]
pub struct PlaybackClock {
    /// Even when stable; odd while a multi-field update is in progress.
    seq: AtomicU64,
    position_samples: AtomicU64,
    sample_rate: AtomicU32,
    duration_ms: AtomicU64,
    generation_id: AtomicU64,
    playback_state: AtomicU8,
    volume_milli: AtomicU16,
}

impl Default for PlaybackClock {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaybackClock {
    /// Create a stopped clock at 48 kHz and full volume.
    pub const fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            position_samples: AtomicU64::new(0),
            sample_rate: AtomicU32::new(DEFAULT_SAMPLE_RATE),
            duration_ms: AtomicU64::new(0),
            generation_id: AtomicU64::new(1),
            playback_state: AtomicU8::new(PlaybackState::Stopped as u8),
            volume_milli: AtomicU16::new(MAX_VOLUME_MILLI),
        }
    }

    /// Configure duration and sample rate for a newly active track and reset
    /// the playhead to sample 0 atomically with respect to [`Self::snapshot`].
    pub fn set_track(&self, duration_ms: u64, sample_rate: u32) -> u64 {
        self.set_track_at(duration_ms, sample_rate, 0)
    }

    /// Atomically configure duration, sample rate, and initial sample offset in
    /// one seqlock transaction so readers never observe an intermediate `0` playhead.
    pub fn set_track_at(&self, duration_ms: u64, sample_rate: u32, position_samples: u64) -> u64 {
        let odd = self.lock_write();
        self.write_track_fields(odd, duration_ms, sample_rate, position_samples)
    }

    /// Wait-free variant of [`Self::set_track_at`] for real-time audio callbacks.
    ///
    /// Returns `None` without spinning if another writer currently holds the seqlock.
    pub fn try_set_track_at(
        &self,
        duration_ms: u64,
        sample_rate: u32,
        position_samples: u64,
    ) -> Option<u64> {
        let odd = self.try_lock_write()?;
        Some(self.write_track_fields(odd, duration_ms, sample_rate, position_samples))
    }

    fn write_track_fields(
        &self,
        odd: u64,
        duration_ms: u64,
        sample_rate: u32,
        position_samples: u64,
    ) -> u64 {
        let rate = sample_rate.max(1);
        let clamped_pos = if duration_ms > 0 {
            position_samples.min(ms_to_samples(duration_ms, rate))
        } else {
            position_samples
        };
        self.sample_rate.store(rate, Ordering::Relaxed);
        self.duration_ms.store(duration_ms, Ordering::Relaxed);
        self.position_samples.store(clamped_pos, Ordering::Relaxed);
        let next_gen = self.generation_id.load(Ordering::Relaxed).saturating_add(1);
        self.generation_id.store(next_gen, Ordering::Relaxed);
        self.unlock_write(odd);
        next_gen
    }

    /// Advance the playhead by `samples` rendered at the active sample rate,
    /// clamping at `duration_ms` when a duration is known.
    ///
    /// Non-blocking for real-time audio callbacks: if a concurrent track swap
    /// or seek owns the seqlock, skips the stale advance immediately rather
    /// than spinning or clamping a newly loaded track with old metadata.
    pub fn advance_samples(&self, samples: u64) -> u64 {
        let Some(odd) = self.try_lock_write() else {
            return self.position_samples.load(Ordering::Acquire);
        };
        let rate = self.sample_rate.load(Ordering::Relaxed).max(1);
        let duration_ms = self.duration_ms.load(Ordering::Relaxed);
        let current = self.position_samples.load(Ordering::Relaxed);
        let next = if duration_ms > 0 {
            let max_samples = ms_to_samples(duration_ms, rate);
            current.saturating_add(samples).min(max_samples)
        } else {
            current.saturating_add(samples)
        };
        self.position_samples.store(next, Ordering::Relaxed);
        self.unlock_write(odd);
        next
    }

    /// Wait-free generation-scoped advance distinguishing lock contention from
    /// stale generations so real-time audio callbacks never drop frames on contention.
    pub fn try_advance_samples_for_generation(
        &self,
        expected_generation: u64,
        samples: u64,
    ) -> ClockAdvance {
        let Some(odd) = self.try_lock_write() else {
            return ClockAdvance::Contended;
        };
        let outcome = if self.generation_id.load(Ordering::Relaxed) == expected_generation {
            let rate = self.sample_rate.load(Ordering::Relaxed).max(1);
            let duration_ms = self.duration_ms.load(Ordering::Relaxed);
            let current = self.position_samples.load(Ordering::Relaxed);
            let next = if duration_ms > 0 {
                let max_samples = ms_to_samples(duration_ms, rate);
                current.saturating_add(samples).min(max_samples)
            } else {
                current.saturating_add(samples)
            };
            self.position_samples.store(next, Ordering::Relaxed);
            ClockAdvance::Applied
        } else {
            ClockAdvance::Stale
        };
        self.unlock_write(odd);
        outcome
    }

    /// Advance the playhead only when `expected_generation` still matches the
    /// active track generation.
    pub fn advance_samples_for_generation(&self, expected_generation: u64, samples: u64) -> bool {
        matches!(
            self.try_advance_samples_for_generation(expected_generation, samples),
            ClockAdvance::Applied
        )
    }

    /// Seek to `position_ms`, clamping within `duration_ms` when set, and bump
    /// the generation token so stale decoder frames are discarded.
    pub fn seek_ms(&self, position_ms: u64) -> u64 {
        let odd = self.lock_write();
        self.write_seek_fields(odd, position_ms)
    }

    /// Wait-free variant of [`Self::seek_ms`] for real-time audio callbacks.
    ///
    /// Returns `None` without spinning if another writer currently holds the seqlock.
    pub fn try_seek_ms(&self, position_ms: u64) -> Option<u64> {
        let odd = self.try_lock_write()?;
        Some(self.write_seek_fields(odd, position_ms))
    }

    fn write_seek_fields(&self, odd: u64, position_ms: u64) -> u64 {
        let rate = self.sample_rate.load(Ordering::Relaxed).max(1);
        let duration_ms = self.duration_ms.load(Ordering::Relaxed);
        let clamped_ms = if duration_ms > 0 {
            position_ms.min(duration_ms)
        } else {
            position_ms
        };
        self.position_samples
            .store(ms_to_samples(clamped_ms, rate), Ordering::Relaxed);
        let next_gen = self.generation_id.load(Ordering::Relaxed).saturating_add(1);
        self.generation_id.store(next_gen, Ordering::Relaxed);
        self.unlock_write(odd);
        next_gen
    }

    /// Increment `generation_id` and reset the sample counter to 0.
    pub fn reset_generation(&self) -> u64 {
        let odd = self.lock_write();
        self.position_samples.store(0, Ordering::Relaxed);
        let next_gen = self.generation_id.load(Ordering::Relaxed).saturating_add(1);
        self.generation_id.store(next_gen, Ordering::Relaxed);
        self.unlock_write(odd);
        next_gen
    }

    /// Update the transport state.
    pub fn set_state(&self, state: PlaybackState) {
        self.playback_state.store(state as u8, Ordering::Release);
    }

    /// Current transport state.
    pub fn state(&self) -> PlaybackState {
        PlaybackState::from_u8(self.playback_state.load(Ordering::Acquire))
    }

    /// Update volume on `0..=1000` milliscale.
    pub fn set_volume_milli(&self, volume_milli: u16) {
        self.volume_milli
            .store(volume_milli.min(MAX_VOLUME_MILLI), Ordering::Release);
    }

    /// Current volume on `0..=1000` milliscale.
    pub fn volume_milli(&self) -> u16 {
        self.volume_milli.load(Ordering::Acquire)
    }

    /// Current monotonic generation identifier.
    pub fn generation_id(&self) -> u64 {
        self.snapshot().generation_id
    }

    /// Current playback position in milliseconds.
    pub fn position_ms(&self) -> u64 {
        self.snapshot().position_ms
    }

    /// Normalized playback fraction in `0.0..=1.0`.
    pub fn progress(&self) -> f32 {
        self.snapshot().progress()
    }

    /// Read a tear-free snapshot of all playback clock fields.
    pub fn snapshot(&self) -> ClockSnapshot {
        loop {
            let seq1 = self.seq.load(Ordering::Acquire);
            if seq1 & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let generation_id = self.generation_id.load(Ordering::Relaxed);
            let sample_rate = self.sample_rate.load(Ordering::Relaxed).max(1);
            let duration_ms = self.duration_ms.load(Ordering::Relaxed);
            let position_samples = self.position_samples.load(Ordering::Relaxed);
            let state = PlaybackState::from_u8(self.playback_state.load(Ordering::Relaxed));
            let volume_milli = self.volume_milli.load(Ordering::Relaxed);
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == seq1 {
                return ClockSnapshot {
                    position_samples,
                    position_ms: samples_to_ms(position_samples, sample_rate),
                    sample_rate,
                    duration_ms,
                    generation_id,
                    state,
                    volume_milli,
                };
            }
            std::hint::spin_loop();
        }
    }

    fn lock_write(&self) -> u64 {
        loop {
            let current = self.seq.load(Ordering::Acquire);
            if current & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            let odd = current.wrapping_add(1);
            if self
                .seq
                .compare_exchange_weak(current, odd, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                // Pair with `snapshot()`'s `Acquire` fence so subsequent `Relaxed`
                // payload stores cannot become visible before `seq = odd` on ARM64.
                fence(Ordering::Release);
                return odd;
            }
            std::hint::spin_loop();
        }
    }

    fn try_lock_write(&self) -> Option<u64> {
        let current = self.seq.load(Ordering::Acquire);
        if current & 1 != 0 {
            return None;
        }
        let odd = current.wrapping_add(1);
        if self
            .seq
            .compare_exchange(current, odd, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            fence(Ordering::Release);
            Some(odd)
        } else {
            None
        }
    }

    fn unlock_write(&self, odd: u64) {
        self.seq.store(odd.wrapping_add(1), Ordering::Release);
    }
}

fn samples_to_ms(samples: u64, sample_rate: u32) -> u64 {
    let millis = (u128::from(samples) * 1_000) / u128::from(sample_rate.max(1));
    u64::try_from(millis).unwrap_or(u64::MAX)
}

fn ms_to_samples(ms: u64, sample_rate: u32) -> u64 {
    let samples = (u128::from(ms) * u128::from(sample_rate.max(1))) / 1_000;
    u64::try_from(samples).unwrap_or(u64::MAX)
}
