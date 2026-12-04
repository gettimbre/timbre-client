//! Lock-free 8 ms cosine fade-in/out state machine and perceptual cubic volume curve.

use std::f32::consts::PI;

const FADE_DURATION_MS: u32 = 8;
const VOLUME_RAMP_MS: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FadeState {
    Silent,
    FadeIn {
        pos: usize,
        len: usize,
    },
    Running,
    FadeOutToPause {
        pos: usize,
        len: usize,
        start_gain: f32,
    },
    FadeOutForGeneration {
        pos: usize,
        len: usize,
        start_gain: f32,
        target_gen: u64,
    },
    WaitingForGeneration {
        target_gen: u64,
    },
}

impl FadeState {
    pub(crate) fn current_gain(self) -> f32 {
        match self {
            Self::Silent | Self::WaitingForGeneration { .. } => 0.0,
            Self::Running => 1.0,
            Self::FadeIn { pos, len } => cosine_fade_in(pos, len),
            Self::FadeOutToPause {
                pos,
                len,
                start_gain,
            }
            | Self::FadeOutForGeneration {
                pos,
                len,
                start_gain,
                ..
            } => start_gain * cosine_fade_out(pos, len),
        }
    }

    /// Advance by one stereo frame, returning `(gain, completed_pause_fade)`.
    pub(crate) fn step(&mut self) -> (f32, bool) {
        match *self {
            Self::Running => (1.0, false),
            Self::Silent | Self::WaitingForGeneration { .. } => (0.0, false),
            Self::FadeIn { pos, len } => {
                let next_pos = pos + 1;
                let gain = cosine_fade_in(next_pos, len);
                *self = if next_pos >= len {
                    Self::Running
                } else {
                    Self::FadeIn { pos: next_pos, len }
                };
                (gain, false)
            }
            Self::FadeOutToPause {
                pos,
                len,
                start_gain,
            } => {
                let next_pos = pos + 1;
                let gain = start_gain * cosine_fade_out(next_pos, len);
                let finished = next_pos >= len;
                *self = if finished {
                    Self::Silent
                } else {
                    Self::FadeOutToPause {
                        pos: next_pos,
                        len,
                        start_gain,
                    }
                };
                (gain, finished)
            }
            Self::FadeOutForGeneration {
                pos,
                len,
                start_gain,
                target_gen,
            } => {
                let next_pos = pos + 1;
                let gain = start_gain * cosine_fade_out(next_pos, len);
                *self = if next_pos >= len {
                    Self::WaitingForGeneration { target_gen }
                } else {
                    Self::FadeOutForGeneration {
                        pos: next_pos,
                        len,
                        start_gain,
                        target_gen,
                    }
                };
                (gain, false)
            }
        }
    }

    pub(crate) fn on_generation_change(&mut self, target_gen: u64, fade_len: usize) {
        match *self {
            Self::Running | Self::FadeIn { .. } => {
                let start_gain = self.current_gain();
                *self = Self::FadeOutForGeneration {
                    pos: 0,
                    len: fade_len,
                    start_gain,
                    target_gen,
                };
            }
            Self::FadeOutToPause {
                pos,
                len,
                start_gain,
            }
            | Self::FadeOutForGeneration {
                pos,
                len,
                start_gain,
                ..
            } => {
                *self = Self::FadeOutForGeneration {
                    pos,
                    len,
                    start_gain,
                    target_gen,
                };
            }
            Self::Silent | Self::WaitingForGeneration { .. } => {
                *self = Self::WaitingForGeneration { target_gen };
            }
        }
    }
}

/// Perceptual cubic volume taper (`v^3`) matching natural loudness perception.
#[inline]
pub fn volume_curve(linear_volume: f32) -> f32 {
    if !linear_volume.is_finite() {
        return 0.0;
    }
    let clamped = linear_volume.clamp(0.0, 1.0);
    clamped * clamped * clamped
}

#[inline]
pub(crate) fn cosine_fade_in(pos: usize, len: usize) -> f32 {
    if len == 0 || pos >= len {
        return 1.0;
    }
    let t = ratio_f32(pos, len);
    0.5 * (1.0 - (PI * t).cos())
}

#[inline]
pub(crate) fn cosine_fade_out(pos: usize, len: usize) -> f32 {
    if len == 0 || pos >= len {
        return 0.0;
    }
    let t = ratio_f32(pos, len);
    f32::midpoint(1.0, (PI * t).cos())
}

#[expect(
    clippy::cast_precision_loss,
    reason = "fade frame counters are small (< 10_000) and fit exactly in f32 mantissa"
)]
#[inline]
fn ratio_f32(pos: usize, len: usize) -> f32 {
    (pos as f32) / (len as f32)
}

pub(crate) fn fade_frames_for_rate(sample_rate: u32) -> usize {
    let frames = (u64::from(sample_rate) * u64::from(FADE_DURATION_MS)) / 1_000;
    usize::try_from(frames).unwrap_or(384).max(1)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "sample rate scaled by 4 ms fits well within exact f32 mantissa"
)]
pub(crate) fn vol_step_for_rate(sample_rate: u32) -> f32 {
    let frames = ((u64::from(sample_rate) * u64::from(VOLUME_RAMP_MS)) / 1_000).max(1);
    1.0 / (frames as f32)
}

pub(crate) fn decay_frames_for_rate(sample_rate: u32) -> usize {
    let frames = (u64::from(sample_rate) * u64::from(VOLUME_RAMP_MS)) / 1_000;
    usize::try_from(frames).unwrap_or(192).max(1)
}
