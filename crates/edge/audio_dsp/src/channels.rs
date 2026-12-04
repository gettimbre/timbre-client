//! Deterministic channel mapping to interleaved stereo `f32` PCM.

use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};

use symphonia::core::audio::{ChannelLabel, Channels, Position};
use timbre_client_kernel::Fallible;

use crate::events::failures;

/// Minimum supported decoded sample rate in Hz.
pub const MIN_SAMPLE_RATE: u32 = 8_000;
/// Maximum supported decoded sample rate in Hz.
pub const MAX_SAMPLE_RATE: u32 = 384_000;
/// Maximum supported decoded channel count.
pub const MAX_CHANNELS: u8 = 8;

/// Validate decoded audio stream parameters before allocating DSP buffers.
pub(crate) fn validate_audio_params(sample_rate: u32, channels: u8) -> Fallible<()> {
    if !(1..=MAX_CHANNELS).contains(&channels) {
        return Err(failures::unsupported(format!(
            "unsupported channel count: {channels}"
        )));
    }
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
        return Err(failures::unsupported(format!(
            "unsupported sample rate: {sample_rate}"
        )));
    }
    Ok(())
}

/// Replace non-finite samples with silence and clamp extreme finite values.
#[inline]
pub fn sanitize_sample(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-4.0, 4.0)
    } else {
        0.0
    }
}

/// Map interleaved PCM with `in_channels` (`1..=8`) into interleaved stereo (`2ch f32`).
///
/// - `1ch` (mono): duplicates `L = R = sample` with no `-3 dB` attenuation.
/// - `2ch` (stereo): sanitizes and passes through.
/// - `3ch..=8ch` (surround in SMPTE order): applies normalized ITU-R BS.775 stereo
///   fold-down (`L = FL + 0.7071*FC + 0.7071*SL + 0.5*BL`,
///   `R = FR + 0.7071*FC + 0.7071*SR + 0.5*BR`) to prevent clipping.
pub fn map_to_stereo(input: &[f32], in_channels: u8, out: &mut Vec<f32>) {
    out.clear();
    let ch = usize::from(in_channels);
    if ch == 0 {
        return;
    }
    let frames = input.len() / ch;
    out.reserve(frames.saturating_mul(2));

    match ch {
        1 => {
            for &s in input.iter().take(frames) {
                let clean = sanitize_sample(s);
                out.push(clean);
                out.push(clean);
            }
        }
        2 => {
            for &s in input.iter().take(frames.saturating_mul(2)) {
                out.push(sanitize_sample(s));
            }
        }
        _ => {
            for frame in input.chunks_exact(ch) {
                let (l, r) = fold_surround_bs775(frame);
                out.push(l);
                out.push(r);
            }
        }
    }
}

/// Map interleaved PCM using Symphonia's explicit [`Channels`] speaker positions
/// when available (covering 7.1 ALAC `FLC`/`FRC` vs WAV/FLAC `RL`/`RR` + `SL`/`SR`).
pub(crate) fn map_symphonia_to_stereo(input: &[f32], channels: &Channels, out: &mut Vec<f32>) {
    let ch = channels.count();
    if ch <= 2 || ch > usize::from(MAX_CHANNELS) {
        map_to_stereo(input, u8::try_from(ch).unwrap_or(0), out);
        return;
    }
    let Some((weights, norm)) = build_position_weights(channels) else {
        map_to_stereo(input, u8::try_from(ch).unwrap_or(0), out);
        return;
    };
    out.clear();
    let frames = input.len() / ch;
    out.reserve(frames.saturating_mul(2));
    for frame in input.chunks_exact(ch) {
        let mut raw_l = 0.0f64;
        let mut raw_r = 0.0f64;
        for (idx, &sample) in frame.iter().enumerate() {
            if let Some(&(wl, wr)) = weights.get(idx) {
                let s = f64::from(sanitize_sample(sample));
                raw_l += s * wl;
                raw_r += s * wr;
            }
        }
        out.push(f64_to_f32(raw_l * norm));
        out.push(f64_to_f32(raw_r * norm));
    }
}

fn build_position_weights(channels: &Channels) -> Option<([(f64, f64); 8], f64)> {
    let mut positions = [Position::empty(); 8];
    let mut present = Position::empty();
    let count = match channels {
        Channels::Positioned(mask) => {
            let mut n = 0usize;
            for bit in mask.iter() {
                if let Some(slot) = positions.get_mut(n) {
                    *slot = bit;
                    present |= bit;
                    n += 1;
                }
            }
            n
        }
        Channels::Custom(labels) => {
            let mut n = 0usize;
            for label in labels {
                let ChannelLabel::Positioned(bit) = *label else {
                    return None;
                };
                if let Some(slot) = positions.get_mut(n) {
                    *slot = bit;
                    present |= bit;
                    n += 1;
                }
            }
            n
        }
        _ => return None,
    };
    if count == 0 {
        return None;
    }
    let has_sides = present.intersects(Position::SIDE_LEFT | Position::SIDE_RIGHT);
    let rear_w = if has_sides { 0.5 } else { FRAC_1_SQRT_2 };
    let mut weights = [(0.0f64, 0.0f64); 8];
    let mut sum_l = 0.0f64;
    let mut sum_r = 0.0f64;
    for idx in 0..count {
        let pos = positions.get(idx).copied().unwrap_or(Position::empty());
        let (wl, wr) = position_stereo_weight(pos, rear_w);
        if let Some(slot) = weights.get_mut(idx) {
            *slot = (wl, wr);
        }
        sum_l += wl;
        sum_r += wr;
    }
    let norm = 1.0 / sum_l.max(sum_r).max(1.0);
    Some((weights, norm))
}

fn position_stereo_weight(pos: Position, rear_w: f64) -> (f64, f64) {
    if pos == Position::FRONT_LEFT {
        (1.0, 0.0)
    } else if pos == Position::FRONT_RIGHT {
        (0.0, 1.0)
    } else if pos == Position::FRONT_CENTER {
        (FRAC_1_SQRT_2, FRAC_1_SQRT_2)
    } else if pos == Position::LFE1 || pos == Position::LFE2 {
        (0.0, 0.0)
    } else if pos == Position::SIDE_LEFT
        || pos == Position::TOP_SIDE_LEFT
        || pos == Position::FRONT_LEFT_CENTER
        || pos == Position::FRONT_LEFT_WIDE
        || pos == Position::TOP_FRONT_LEFT
        || pos == Position::BOTTOM_FRONT_LEFT
    {
        (FRAC_1_SQRT_2, 0.0)
    } else if pos == Position::SIDE_RIGHT
        || pos == Position::TOP_SIDE_RIGHT
        || pos == Position::FRONT_RIGHT_CENTER
        || pos == Position::FRONT_RIGHT_WIDE
        || pos == Position::TOP_FRONT_RIGHT
        || pos == Position::BOTTOM_FRONT_RIGHT
    {
        (0.0, FRAC_1_SQRT_2)
    } else if pos == Position::REAR_LEFT || pos == Position::TOP_REAR_LEFT {
        (rear_w, 0.0)
    } else if pos == Position::REAR_RIGHT || pos == Position::TOP_REAR_RIGHT {
        (0.0, rear_w)
    } else {
        // Center-plane channels (RC, TC, TFC, TRC, BFC).
        (0.5, 0.5)
    }
}

fn fold_surround_bs775(frame: &[f32]) -> (f32, f32) {
    let at = |idx: usize| -> f64 {
        frame
            .get(idx)
            .copied()
            .map_or(0.0, |s| f64::from(sanitize_sample(s)))
    };
    let fl = at(0);
    let fr = at(1);
    let (raw_l, raw_r, norm) = match frame.len() {
        3 => {
            // FL, FR, FC
            let fc = at(2) * FRAC_1_SQRT_2;
            (fl + fc, fr + fc, 1.0 / (1.0 + FRAC_1_SQRT_2))
        }
        4 => {
            // FL, FR, SL, SR
            let sl = at(2) * FRAC_1_SQRT_2;
            let sr = at(3) * FRAC_1_SQRT_2;
            (fl + sl, fr + sr, 1.0 / (1.0 + FRAC_1_SQRT_2))
        }
        5 => {
            // FL, FR, FC, SL, SR
            let fc = at(2) * FRAC_1_SQRT_2;
            let sl = at(3) * FRAC_1_SQRT_2;
            let sr = at(4) * FRAC_1_SQRT_2;
            (fl + fc + sl, fr + fc + sr, 1.0 / (1.0 + SQRT_2))
        }
        6 => {
            // 5.1: FL, FR, FC, LFE (omitted per BS.775), SL, SR
            let fc = at(2) * FRAC_1_SQRT_2;
            let sl = at(4) * FRAC_1_SQRT_2;
            let sr = at(5) * FRAC_1_SQRT_2;
            (fl + fc + sl, fr + fc + sr, 1.0 / (1.0 + SQRT_2))
        }
        7 => {
            // 6.1: FL, FR, FC, LFE, BC, SL, SR
            let fc = at(2) * FRAC_1_SQRT_2;
            let bc = at(4) * 0.5;
            let sl = at(5) * FRAC_1_SQRT_2;
            let sr = at(6) * FRAC_1_SQRT_2;
            (fl + fc + sl + bc, fr + fc + sr + bc, 1.0 / (1.5 + SQRT_2))
        }
        _ => {
            // 7.1: FL, FR, FC, LFE, BL, BR, SL, SR (SMPTE order)
            let fc = at(2) * FRAC_1_SQRT_2;
            let bl = at(4) * 0.5;
            let br = at(5) * 0.5;
            let sl = at(6) * FRAC_1_SQRT_2;
            let sr = at(7) * FRAC_1_SQRT_2;
            (fl + fc + sl + bl, fr + fc + sr + br, 1.0 / (1.5 + SQRT_2))
        }
    };
    (f64_to_f32(raw_l * norm), f64_to_f32(raw_r * norm))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "stereo output buffer carries f32 samples after f64 downmix accumulation"
)]
#[inline]
fn f64_to_f32(v: f64) -> f32 {
    v as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_mono_stereo_and_surround_without_clipping() {
        let mut out = Vec::new();
        map_to_stereo(&[0.5, -0.25], 1, &mut out);
        assert_eq!(out, vec![0.5, 0.5, -0.25, -0.25]);

        map_to_stereo(&[0.25, -0.5, f32::NAN, f32::INFINITY], 2, &mut out);
        assert_eq!(out, vec![0.25, -0.5, 0.0, 0.0]);

        // Full-scale 5.1 and 7.1 inputs must stay within [-1.0, 1.0].
        map_to_stereo(&[1.0; 6], 6, &mut out);
        assert_eq!(out.len(), 2);
        assert!((out[0] - 1.0).abs() < 1e-6);
        assert!((out[1] - 1.0).abs() < 1e-6);

        map_to_stereo(&[1.0; 8], 8, &mut out);
        assert_eq!(out.len(), 2);
        assert!((out[0] - 1.0).abs() < 1e-6);
        assert!((out[1] - 1.0).abs() < 1e-6);

        // 7.1 ALAC layout: FL, FR, FC, LFE1, RL, RR, FLC, FRC (FLC -> L, FRC -> R).
        let alac_7_1 = Channels::Positioned(
            Position::FRONT_LEFT
                | Position::FRONT_RIGHT
                | Position::FRONT_CENTER
                | Position::LFE1
                | Position::REAR_LEFT
                | Position::REAR_RIGHT
                | Position::FRONT_LEFT_CENTER
                | Position::FRONT_RIGHT_CENTER,
        );
        // Isolate FLC (bit 6, index 6): must appear strictly on Left channel.
        map_symphonia_to_stereo(
            &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            &alac_7_1,
            &mut out,
        );
        assert!(out[0] > 0.2 && out[0] < 0.4, "FLC left={}", out[0]);
        assert!(out[1].abs() < 1e-6, "FLC leaked into right={}", out[1]);
        // Full-scale 7.1 ALAC stays strictly <= 1.0.
        map_symphonia_to_stereo(&[1.0; 8], &alac_7_1, &mut out);
        assert!((out[0] - 1.0).abs() < 1e-6 && (out[1] - 1.0).abs() < 1e-6);

        // 7.1 WAV/FLAC layout: FL, FR, FC, LFE1, RL, RR, SL, SR (RL weighted 0.5 < SL 0.7071).
        let wav_7_1 = Channels::Positioned(
            Position::FRONT_LEFT
                | Position::FRONT_RIGHT
                | Position::FRONT_CENTER
                | Position::LFE1
                | Position::REAR_LEFT
                | Position::REAR_RIGHT
                | Position::SIDE_LEFT
                | Position::SIDE_RIGHT,
        );
        map_symphonia_to_stereo(
            &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0],
            &wav_7_1,
            &mut out,
        );
        let rl_gain = out[0];
        map_symphonia_to_stereo(
            &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            &wav_7_1,
            &mut out,
        );
        let sl_gain = out[0];
        assert!(
            sl_gain > rl_gain,
            "SL ({sl_gain}) must outweigh RL ({rl_gain}) in 7.1"
        );
    }
}
