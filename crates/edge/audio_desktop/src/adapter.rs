//! Zero-allocation real-time audio callback format/channel adapters and
//! disconnect reason dispatchers.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cpal::{ErrorKind, Sample};
use timbre_client_kernel::AudioDsp;

const STEREO_CHANNELS: usize = 2;
/// Fixed stack scratch block (`512` stereo frames = `4 KiB`) processed in chunks
/// so arbitrary OS audio callback buffer sizes never allocate on the heap.
const SCRATCH_FRAMES: usize = 512;

/// Reason an active desktop audio output stream disconnected or changed route.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DisconnectReason {
    /// Active output device was unplugged, powered off, or removed (`DeviceNotAvailable`).
    OutputRemoved,
    /// OS default output route changed while following the default device (`DeviceChanged`).
    DefaultRouteChanged,
    /// Stream format or configuration was invalidated by the OS (`StreamInvalidated`).
    StreamInvalidated,
    /// Unrecoverable audio backend or host failure.
    BackendFailure,
}

impl DisconnectReason {
    /// Stable lowercase label suitable for structured log fields.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OutputRemoved => "output_removed",
            Self::DefaultRouteChanged => "default_route_changed",
            Self::StreamInvalidated => "stream_invalidated",
            Self::BackendFailure => "backend_failure",
        }
    }
}

/// Classify a `cpal::ErrorKind` into a disconnect reason, returning `None` for
/// non-fatal transient warnings (`Xrun`, `RealtimeDenied`).
pub fn classify_stream_error(kind: ErrorKind) -> Option<DisconnectReason> {
    match kind {
        ErrorKind::DeviceNotAvailable => Some(DisconnectReason::OutputRemoved),
        ErrorKind::DeviceChanged => Some(DisconnectReason::DefaultRouteChanged),
        ErrorKind::StreamInvalidated => Some(DisconnectReason::StreamInvalidated),
        ErrorKind::Xrun | ErrorKind::RealtimeDenied => None,
        _ => Some(DisconnectReason::BackendFailure),
    }
}

/// Stable lowercase label for a `cpal::ErrorKind` suitable for structured log fields.
pub(crate) fn error_kind_label(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::DeviceNotAvailable => "device_not_available",
        ErrorKind::DeviceChanged => "device_changed",
        ErrorKind::StreamInvalidated => "stream_invalidated",
        ErrorKind::DeviceBusy => "device_busy",
        ErrorKind::PermissionDenied => "permission_denied",
        ErrorKind::UnsupportedConfig => "unsupported_config",
        ErrorKind::UnsupportedOperation => "unsupported_operation",
        ErrorKind::InvalidInput => "invalid_input",
        ErrorKind::Xrun => "xrun",
        ErrorKind::RealtimeDenied => "realtime_denied",
        _ => "other",
    }
}

/// At-most-once disconnect callback dispatcher shared with a single `cpal` stream.
#[derive(Clone)]
pub struct DisconnectDispatcher {
    fired: Arc<AtomicBool>,
    callback: Arc<dyn Fn(DisconnectReason) + Send + Sync>,
}

impl DisconnectDispatcher {
    /// Construct a fresh dispatcher that invokes `callback` at most once.
    pub fn new(callback: Arc<dyn Fn(DisconnectReason) + Send + Sync>) -> Self {
        Self {
            fired: Arc::new(AtomicBool::new(false)),
            callback,
        }
    }

    /// Dispatch `reason` if not already dispatched for this stream.
    ///
    /// Returns `true` when `callback` was invoked on this call.
    pub fn dispatch(&self, reason: DisconnectReason) -> bool {
        if self.fired.swap(true, Ordering::AcqRel) {
            false
        } else {
            (self.callback)(reason);
            true
        }
    }

    /// Returns `true` after a disconnect notification has already fired.
    pub fn has_fired(&self) -> bool {
        self.fired.load(Ordering::Acquire)
    }
}

/// Pull stereo `f32` frames from `dsp` and write interleaved `f32` samples for
/// `channels` (`1`, `2`, or `>2`) with zero heap allocations.
pub fn render_interleaved_f32(dsp: &mut dyn AudioDsp, channels: usize, out: &mut [f32]) {
    render_interleaved::<f32>(dsp, channels, out, sanitize_unit);
}

/// Pull stereo `f32` frames from `dsp` and write interleaved `i16` samples for
/// `channels` (`1`, `2`, or `>2`) with zero heap allocations.
pub fn render_interleaved_i16(dsp: &mut dyn AudioDsp, channels: usize, out: &mut [i16]) {
    render_interleaved::<i16>(dsp, channels, out, f32_to_i16);
}

/// Pull stereo `f32` frames from `dsp` and write interleaved `u16` samples for
/// `channels` (`1`, `2`, or `>2`) with zero heap allocations.
pub fn render_interleaved_u16(dsp: &mut dyn AudioDsp, channels: usize, out: &mut [u16]) {
    render_interleaved::<u16>(dsp, channels, out, f32_to_u16);
}

fn render_interleaved<T: Sample>(
    dsp: &mut dyn AudioDsp,
    channels: usize,
    out: &mut [T],
    convert: fn(f32) -> T,
) {
    if channels == 0 || out.is_empty() {
        return;
    }
    let total_frames = out.len() / channels;
    if total_frames == 0 {
        out.fill(T::EQUILIBRIUM);
        return;
    }

    let mut scratch = [0.0f32; SCRATCH_FRAMES * STEREO_CHANNELS];
    let mut frame_cursor = 0usize;

    while frame_cursor < total_frames {
        let block_frames = (total_frames - frame_cursor).min(SCRATCH_FRAMES);
        let stereo_samples = block_frames.saturating_mul(STEREO_CHANNELS);
        let Some(stereo_buf) = scratch.get_mut(..stereo_samples) else {
            break;
        };
        let _ = dsp.render_pcm(stereo_buf);

        let out_start = frame_cursor.saturating_mul(channels);
        let out_end = out_start.saturating_add(block_frames.saturating_mul(channels));
        let Some(dst_slice) = out.get_mut(out_start..out_end) else {
            break;
        };
        route_stereo_block(stereo_buf, channels, dst_slice, convert);
        frame_cursor += block_frames;
    }

    let written_samples = total_frames.saturating_mul(channels);
    if let Some(tail) = out.get_mut(written_samples..) {
        tail.fill(T::EQUILIBRIUM);
    }
}

fn route_stereo_block<T: Sample>(
    stereo: &[f32],
    channels: usize,
    dst: &mut [T],
    convert: fn(f32) -> T,
) {
    let stereo_frames = stereo.as_chunks::<STEREO_CHANNELS>().0;
    match channels {
        1 => {
            for (&[l, r], slot) in stereo_frames.iter().zip(dst.iter_mut()) {
                let mono = f32::midpoint(sanitize_unit(l), sanitize_unit(r));
                *slot = convert(mono);
            }
        }
        2 => {
            for (&[l, r], out_pair) in stereo_frames
                .iter()
                .zip(dst.as_chunks_mut::<STEREO_CHANNELS>().0.iter_mut())
            {
                out_pair[0] = convert(l);
                out_pair[1] = convert(r);
            }
        }
        _ => {
            for (&[l, r], frame) in stereo_frames.iter().zip(dst.chunks_exact_mut(channels)) {
                if let Some(ch0) = frame.first_mut() {
                    *ch0 = convert(l);
                }
                if let Some(ch1) = frame.get_mut(1) {
                    *ch1 = convert(r);
                }
                if let Some(extra) = frame.get_mut(2..) {
                    extra.fill(T::EQUILIBRIUM);
                }
            }
        }
    }
}

#[inline]
fn sanitize_unit(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

#[inline]
fn f32_to_i16(sample: f32) -> i16 {
    i16::from_sample(sanitize_unit(sample))
}

#[inline]
fn f32_to_u16(sample: f32) -> u16 {
    u16::from_sample(sanitize_unit(sample))
}
