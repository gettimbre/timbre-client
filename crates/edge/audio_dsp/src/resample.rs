//! Continuous stereo sample-rate converter wrapping `rubato`.
//!
//! Bypasses resampling with zero overhead when `in_rate == out_rate`, stays
//! continuously alive across gapless same-rate track transitions, and flushes
//! outgoing tail frames cleanly when the sample rate actually changes.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, Fft, FixedAsync, FixedSync, Indexing, Resampler, SincInterpolationParameters,
    SincInterpolationType, WindowFunction,
};
use timbre_client_kernel::Fallible;

use crate::events::failures;

const STEREO_CHANNELS: usize = 2;
const TARGET_CHUNK_FRAMES: usize = 1024;
const MAX_SYNC_RATIO_DENOM: u32 = 1024;

enum InnerResampler {
    Bypass,
    Active(Box<dyn Resampler<f32>>),
}

/// Stereo (`2ch f32`) continuous resampler targeting the active output DAC rate.
pub struct ContinuousResampler {
    in_rate: u32,
    out_rate: u32,
    inner: InnerResampler,
    pending_in: Vec<f32>,
    scratch_out: Vec<f32>,
    delay_to_trim: usize,
    stream_out_base: u64,
    segment_in_frames: u64,
    segment_out_frames: u64,
}

impl ContinuousResampler {
    /// Construct a zero-overhead bypass resampler at `sample_rate`.
    pub const fn bypass(sample_rate: u32) -> Self {
        let rate = if sample_rate == 0 {
            48_000
        } else {
            sample_rate
        };
        Self {
            in_rate: rate,
            out_rate: rate,
            inner: InnerResampler::Bypass,
            pending_in: Vec::new(),
            scratch_out: Vec::new(),
            delay_to_trim: 0,
            stream_out_base: 0,
            segment_in_frames: 0,
            segment_out_frames: 0,
        }
    }

    /// Construct a resampler converting `in_rate` stereo audio to `out_rate`.
    ///
    /// # Errors
    /// Returns `audio_dsp.resample_failed` if either sample rate is zero or `rubato`
    /// fails to initialize.
    pub fn new(in_rate: u32, out_rate: u32) -> Fallible<Self> {
        let mut resampler = Self {
            in_rate: 0,
            out_rate: 0,
            inner: InnerResampler::Bypass,
            pending_in: Vec::new(),
            scratch_out: Vec::new(),
            delay_to_trim: 0,
            stream_out_base: 0,
            segment_in_frames: 0,
            segment_out_frames: 0,
        };
        resampler.reconfigure(in_rate, out_rate, 0)?;
        Ok(resampler)
    }

    /// Configured input sample rate in Hz.
    pub const fn in_rate(&self) -> u32 {
        self.in_rate
    }

    /// Configured output sample rate in Hz.
    pub const fn out_rate(&self) -> u32 {
        self.out_rate
    }

    /// Returns `true` when `in_rate == out_rate` and resampling is bypassed.
    pub const fn is_bypass(&self) -> bool {
        matches!(self.inner, InnerResampler::Bypass)
    }

    /// Reconfigure for `(in_rate, out_rate)`.
    ///
    /// When both rates match the current configuration, returns `Ok(false)` and
    /// preserves all internal filter state for click-free gapless transitions.
    /// Returns `Ok(true)` when a new resampler instance was constructed.
    ///
    /// # Errors
    /// Returns `audio_dsp.resample_failed` when `in_rate == 0`, `out_rate == 0`,
    /// or `rubato` rejects the ratio.
    pub fn reconfigure(
        &mut self,
        in_rate: u32,
        out_rate: u32,
        current_ring_frame: u64,
    ) -> Fallible<bool> {
        if in_rate == 0 || out_rate == 0 {
            return Err(failures::resample_failed("sample rate must be non-zero"));
        }
        if self.in_rate == in_rate && self.out_rate == out_rate {
            return Ok(false);
        }

        self.in_rate = in_rate;
        self.out_rate = out_rate;
        self.pending_in.clear();
        self.stream_out_base = current_ring_frame;
        self.segment_in_frames = 0;
        self.segment_out_frames = 0;

        if in_rate == out_rate {
            self.inner = InnerResampler::Bypass;
            self.delay_to_trim = 0;
            self.scratch_out.clear();
            return Ok(true);
        }

        let resampler = build_rubato(in_rate, out_rate)?;
        self.delay_to_trim = resampler.output_delay();
        let out_max = resampler.output_frames_max();
        self.scratch_out
            .resize(out_max.saturating_mul(STEREO_CHANNELS), 0.0);
        self.inner = InnerResampler::Active(resampler);
        Ok(true)
    }

    /// Reset internal filter history and pending input without changing sample rates
    /// (used after a seek or non-gapless track load).
    pub fn reset(&mut self, current_ring_frame: u64) {
        self.pending_in.clear();
        self.stream_out_base = current_ring_frame;
        self.segment_in_frames = 0;
        self.segment_out_frames = 0;
        match &mut self.inner {
            InnerResampler::Bypass => self.delay_to_trim = 0,
            InnerResampler::Active(resampler) => {
                resampler.reset();
                self.delay_to_trim = resampler.output_delay();
            }
        }
    }

    /// Exact output ring frame index where the next input sample fed into [`Self::process`]
    /// will emerge after passing through the filter pipeline.
    pub fn projected_output_frame(&self) -> u64 {
        self.stream_out_base.saturating_add(scale_frames_round(
            self.segment_in_frames,
            self.out_rate,
            self.in_rate,
        ))
    }

    /// Push interleaved stereo `f32` frames at `in_rate` and append resampled stereo
    /// frames at `out_rate` to `out`.
    ///
    /// # Errors
    /// Returns `audio_dsp.resample_failed` if `rubato` reports a processing error.
    pub fn process(&mut self, stereo_in: &[f32], out: &mut Vec<f32>) -> Fallible<()> {
        let frames = stereo_in.len() / STEREO_CHANNELS;
        if frames == 0 {
            return Ok(());
        }
        let usable = frames.saturating_mul(STEREO_CHANNELS);
        let Some(slice) = stereo_in.get(..usable) else {
            return Ok(());
        };
        self.segment_in_frames = self
            .segment_in_frames
            .saturating_add(u64::try_from(frames).unwrap_or(0));

        if matches!(self.inner, InnerResampler::Bypass) {
            out.extend_from_slice(slice);
            self.segment_out_frames = self
                .segment_out_frames
                .saturating_add(u64::try_from(frames).unwrap_or(0));
            return Ok(());
        }

        self.pending_in.extend_from_slice(slice);
        self.drain_full_chunks(out)
    }

    /// Flush all buffered input and filter-delay tail frames for the outgoing stream
    /// into `out`, then reset the resampler state.
    ///
    /// # Errors
    /// Returns `audio_dsp.resample_failed` if `rubato` reports a processing error.
    pub fn flush(&mut self, out: &mut Vec<f32>) -> Fallible<()> {
        if matches!(self.inner, InnerResampler::Bypass) {
            self.pending_in.clear();
            return Ok(());
        }

        let target_total_out =
            scale_frames_round(self.segment_in_frames, self.out_rate, self.in_rate);
        self.drain_full_chunks(out)?;

        // Process any remaining partial input chunk padded with zeros.
        let rem_frames = self.pending_in.len() / STEREO_CHANNELS;
        if rem_frames > 0 {
            let produced = self.process_partial_chunk(rem_frames, out)?;
            let _ = produced;
            self.pending_in.clear();
        }

        // Pump zero-padded chunks until all filter-delayed tail frames emerge.
        let mut safety_iters = 0u32;
        while self.segment_out_frames < target_total_out && safety_iters < 64 {
            safety_iters += 1;
            let before = self.segment_out_frames;
            self.process_partial_chunk(0, out)?;
            if self.segment_out_frames == before && self.delay_to_trim == 0 {
                break;
            }
        }

        // Trim any overshoot frames introduced by the final zero-padded chunk.
        if self.segment_out_frames > target_total_out {
            let excess_frames =
                usize::try_from(self.segment_out_frames - target_total_out).unwrap_or(0);
            let excess_samples = excess_frames.saturating_mul(STEREO_CHANNELS);
            let keep_len = out.len().saturating_sub(excess_samples);
            out.truncate(keep_len);
            self.segment_out_frames = target_total_out;
        }

        let next_base = self.stream_out_base.saturating_add(self.segment_out_frames);
        self.reset(next_base);
        Ok(())
    }

    fn drain_full_chunks(&mut self, out: &mut Vec<f32>) -> Fallible<()> {
        loop {
            let needed = match &self.inner {
                InnerResampler::Bypass => return Ok(()),
                InnerResampler::Active(r) => r.input_frames_next(),
            };
            let needed_samples = needed.saturating_mul(STEREO_CHANNELS);
            if self.pending_in.len() < needed_samples {
                return Ok(());
            }
            let Some(chunk_in) = self.pending_in.get(..needed_samples) else {
                return Ok(());
            };
            let produced_frames = run_rubato_chunk(
                &mut self.inner,
                chunk_in,
                needed,
                &mut self.scratch_out,
                None,
            )?;
            self.pending_in.drain(..needed_samples);
            self.append_trimmed(produced_frames, out);
        }
    }

    fn process_partial_chunk(
        &mut self,
        partial_frames: usize,
        out: &mut Vec<f32>,
    ) -> Fallible<usize> {
        let needed = match &self.inner {
            InnerResampler::Bypass => return Ok(0),
            InnerResampler::Active(r) => r.input_frames_next(),
        };
        let needed_samples = needed.saturating_mul(STEREO_CHANNELS);
        let valid_samples = partial_frames.saturating_mul(STEREO_CHANNELS);
        self.pending_in.truncate(valid_samples);
        if self.pending_in.len() < needed_samples {
            self.pending_in.resize(needed_samples, 0.0);
        }
        let indexing = Indexing::new().partial_len(partial_frames);
        let produced_frames = run_rubato_chunk(
            &mut self.inner,
            &self.pending_in,
            needed,
            &mut self.scratch_out,
            Some(&indexing),
        )?;
        self.append_trimmed(produced_frames, out);
        Ok(produced_frames)
    }

    fn append_trimmed(&mut self, produced_frames: usize, out: &mut Vec<f32>) {
        if produced_frames == 0 {
            return;
        }
        let skip = self.delay_to_trim.min(produced_frames);
        self.delay_to_trim -= skip;
        let kept_frames = produced_frames - skip;
        if kept_frames == 0 {
            return;
        }
        let start = skip.saturating_mul(STEREO_CHANNELS);
        let end = produced_frames.saturating_mul(STEREO_CHANNELS);
        if let Some(slice) = self.scratch_out.get(start..end) {
            out.extend_from_slice(slice);
            self.segment_out_frames = self
                .segment_out_frames
                .saturating_add(u64::try_from(kept_frames).unwrap_or(0));
        }
    }
}

fn run_rubato_chunk(
    inner: &mut InnerResampler,
    input_slice: &[f32],
    input_frames: usize,
    scratch_out: &mut Vec<f32>,
    indexing: Option<&Indexing>,
) -> Fallible<usize> {
    let InnerResampler::Active(resampler) = inner else {
        return Ok(0);
    };
    let out_needed = resampler.output_frames_next();
    let out_samples = out_needed.saturating_mul(STEREO_CHANNELS);
    if scratch_out.len() < out_samples {
        scratch_out.resize(out_samples, 0.0);
    }
    let in_adapter = InterleavedSlice::new(input_slice, STEREO_CHANNELS, input_frames)
        .map_err(|e| failures::resample_failed(format!("input buffer adapter: {e}")))?;
    let mut out_adapter = InterleavedSlice::new_mut(scratch_out, STEREO_CHANNELS, out_needed)
        .map_err(|e| failures::resample_failed(format!("output buffer adapter: {e}")))?;
    let (_, produced) = resampler
        .process_into_buffer(&in_adapter, &mut out_adapter, indexing)
        .map_err(|e| failures::resample_failed(format!("rubato process: {e}")))?;
    Ok(produced)
}

fn build_rubato(in_rate: u32, out_rate: u32) -> Fallible<Box<dyn Resampler<f32>>> {
    let g = gcd(in_rate, out_rate);
    let reduced_in = in_rate / g.max(1);
    let reduced_out = out_rate / g.max(1);
    if reduced_in <= MAX_SYNC_RATIO_DENOM
        && reduced_out <= MAX_SYNC_RATIO_DENOM
        && let Ok(fft) = Fft::<f32>::new(
            usize::try_from(in_rate).unwrap_or(48_000),
            usize::try_from(out_rate).unwrap_or(48_000),
            TARGET_CHUNK_FRAMES,
            STEREO_CHANNELS,
            FixedSync::Input,
        )
    {
        return Ok(Box::new(fft));
    }

    let ratio = f64::from(out_rate) / f64::from(in_rate);
    let params = SincInterpolationParameters {
        sinc_len: 128,
        f_cutoff: Some(0.95),
        interpolation: SincInterpolationType::Cubic,
        oversampling_factor: 128,
        window: WindowFunction::BlackmanHarris2,
    };
    let sinc = Async::<f32>::new_sinc(
        ratio,
        1.1,
        &params,
        TARGET_CHUNK_FRAMES,
        STEREO_CHANNELS,
        FixedAsync::Input,
    )
    .map_err(|e| failures::resample_failed(format!("rubato sinc init: {e}")))?;
    Ok(Box::new(sinc))
}

const fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

pub(crate) fn scale_frames_round(frames: u64, num: u32, den: u32) -> u64 {
    if num == den {
        return frames;
    }
    let den_u128 = u128::from(den.max(1));
    let scaled = (u128::from(frames) * u128::from(num) + den_u128 / 2) / den_u128;
    u64::try_from(scaled).unwrap_or(u64::MAX)
}
