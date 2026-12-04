//! ReplayGain loudness normalization, peak clamping, and C1 safety soft clipping.

use timbre_client_kernel::ReplayGain;

const SOFT_CLIP_KNEE: f32 = 0.98;
const SOFT_CLIP_HEADROOM: f32 = 1.0 - SOFT_CLIP_KNEE;

/// ReplayGain mode applied to decoded audio streams.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReplayGainMode {
    /// Disable ReplayGain attenuation/boost (safety soft-clip still protects output).
    Off,
    /// Prefer per-track ReplayGain tags, falling back to album tags when absent.
    #[default]
    Track,
    /// Prefer album ReplayGain tags, falling back to track tags when absent.
    Album,
}

/// ReplayGain configuration combining target mode and optional preamp offset in dB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GainConfig {
    /// Active ReplayGain mode.
    pub mode: ReplayGainMode,
    /// User preamp adjustment in decibels (applied only when ReplayGain is enabled).
    pub preamp_db: f32,
}

impl Default for GainConfig {
    fn default() -> Self {
        Self {
            mode: ReplayGainMode::Track,
            preamp_db: 0.0,
        }
    }
}

/// Compute the peak-clamped linear ReplayGain multiplier for `rg` under `config`.
///
/// Uses Timbre's normalized ReplayGain tags directly without adding an extra
/// +5 dB R128 offset:
/// - `rg_linear = 10^((gain_db + preamp_db) / 20)`
/// - When `peak > 0.0`: `clamped = rg_linear.min(1.0 / peak)`
pub fn compute_linear_gain(rg: ReplayGain, config: GainConfig) -> f32 {
    if config.mode == ReplayGainMode::Off {
        return 1.0;
    }

    let (gain_opt, peak_opt) = match config.mode {
        ReplayGainMode::Off => (None, None),
        ReplayGainMode::Track => (
            rg.track_gain.or(rg.album_gain),
            rg.track_peak.or(rg.album_peak),
        ),
        ReplayGainMode::Album => (
            rg.album_gain.or(rg.track_gain),
            rg.album_peak.or(rg.track_peak),
        ),
    };

    let preamp = if config.preamp_db.is_finite() {
        f64::from(config.preamp_db)
    } else {
        0.0
    };

    let Some(gain_db) = gain_opt.filter(|g| g.is_finite()) else {
        // Without a loudness tag, keep unity unless the user configured a preamp,
        // and still honor any valid peak tag against clipping.
        let base = if preamp == 0.0 {
            1.0
        } else {
            10.0_f64.powf(preamp / 20.0)
        };
        return clamp_peak(base, peak_opt);
    };

    let linear = 10.0_f64.powf((gain_db + preamp) / 20.0);
    clamp_peak(linear, peak_opt)
}

fn clamp_peak(linear: f64, peak_opt: Option<f64>) -> f32 {
    let clamped = match peak_opt.filter(|p| p.is_finite() && *p > 0.0) {
        Some(peak) => linear.min(1.0 / peak),
        None => linear,
    };
    if !clamped.is_finite() || clamped < 0.0 {
        return 1.0;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "ReplayGain linear multiplier is stored as f32 for DSP sample scaling"
    )]
    {
        clamped as f32
    }
}

/// Smooth C1 safety soft-clipper protecting outputs above `0.98` full-scale.
///
/// Samples in `[-0.98, 0.98]` pass through bit-for-bit unmodified. Magnitudes
/// above `0.98` follow a `tanh` knee approaching `1.0`, eliminating hard clips
/// and suppressing non-finite values to `0.0`.
#[inline]
pub fn soft_clip(sample: f32) -> f32 {
    if !sample.is_finite() {
        return 0.0;
    }
    let abs = sample.abs();
    if abs <= SOFT_CLIP_KNEE {
        return sample;
    }
    let excess = (abs - SOFT_CLIP_KNEE) / SOFT_CLIP_HEADROOM;
    let shaped = SOFT_CLIP_KNEE + SOFT_CLIP_HEADROOM * excess.tanh();
    shaped.copysign(sample).clamp(-1.0, 1.0)
}

/// Scale `samples` in-place by `linear_gain` (without soft clipping yet).
pub fn apply_linear_gain(samples: &mut [f32], linear_gain: f32) {
    if (linear_gain - 1.0).abs() <= f32::EPSILON {
        return;
    }
    for sample in samples {
        let scaled = *sample * linear_gain;
        *sample = if scaled.is_finite() { scaled } else { 0.0 };
    }
}

/// Per-frame linear step to ramp ReplayGain smoothly over ~4 ms at `sample_rate`.
pub(crate) fn gain_ramp_step(current: f32, target: f32, sample_rate: u32) -> f32 {
    let ramp_frames = (u64::from(sample_rate) * 4) / 1_000;
    let frames = u32::try_from(ramp_frames).unwrap_or(192).max(1);
    #[expect(
        clippy::cast_precision_loss,
        reason = "4 ms ramp frame count is <= 1_536 and fits exactly in f32 mantissa"
    )]
    let denom = frames as f32;
    (target - current).abs() / denom
}

/// Apply smoothly ramped linear gain to interleaved stereo frames in-place.
pub(crate) fn apply_ramped_linear_gain(
    stereo: &mut [f32],
    current: &mut f32,
    target: f32,
    step: f32,
) {
    if (*current - target).abs() <= f32::EPSILON || step <= 0.0 {
        *current = target;
        apply_linear_gain(stereo, target);
        return;
    }
    for pair in stereo.as_chunks_mut::<2>().0 {
        let diff = target - *current;
        if diff.abs() <= step {
            *current = target;
        } else {
            *current += step.copysign(diff);
        }
        let g = *current;
        for sample in pair {
            let scaled = *sample * g;
            *sample = if scaled.is_finite() { scaled } else { 0.0 };
        }
    }
}

/// Apply safety soft-clipping in-place to every sample in `samples`.
pub fn apply_soft_clip(samples: &mut [f32]) {
    for sample in samples {
        *sample = soft_clip(*sample);
    }
}

/// Scale `samples` in-place by `linear_gain` and apply safety soft-clipping.
pub fn apply_gain_and_soft_clip(samples: &mut [f32], linear_gain: f32) {
    let unit = (linear_gain - 1.0).abs() <= f32::EPSILON;
    for sample in samples {
        let scaled = if unit { *sample } else { *sample * linear_gain };
        *sample = soft_clip(scaled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_gain_peak_clamp_and_soft_clip_match_spec() {
        let neg_six = ReplayGain {
            track_gain: Some(-6.0),
            track_peak: Some(1.0),
            ..ReplayGain::default()
        };
        let g = compute_linear_gain(neg_six, GainConfig::default());
        assert!((g - 0.501_187_2).abs() < 1e-4, "got {g}");

        let clamped_rg = ReplayGain {
            track_gain: Some(6.0),
            track_peak: Some(0.9),
            ..ReplayGain::default()
        };
        let clamped = compute_linear_gain(clamped_rg, GainConfig::default());
        assert!((clamped - (1.0 / 0.9)).abs() < 1e-5, "got {clamped}");
        assert!(clamped * 0.9 <= 1.0 + 1e-6);

        // Transparent below 0.98; smooth bounded knee above 0.98.
        assert_eq!(soft_clip(0.5), 0.5);
        assert_eq!(soft_clip(-0.98), -0.98);
        let hot = soft_clip(15.0);
        assert!(hot > 0.98 && hot <= 1.0);
        assert_eq!(soft_clip(f32::NAN), 0.0);
        assert_eq!(soft_clip(f32::INFINITY), 0.0);
    }
}
