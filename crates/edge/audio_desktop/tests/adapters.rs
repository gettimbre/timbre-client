//! Headless unit and integration tests for `audio_desktop` format adapters,
//! multi-channel mapping, error classification, and auto-pause disconnect dispatch.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    reason = "headless audio_desktop test assertions"
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use cpal::ErrorKind;
use timbre_client_kernel::AudioDsp;
use timbre_edge_audio_desktop::{
    DisconnectDispatcher, DisconnectReason, classify_stream_error, render_interleaved_f32,
    render_interleaved_i16, render_interleaved_u16,
};

struct PatternDsp {
    frame_idx: usize,
    left: f32,
    right: f32,
}

impl PatternDsp {
    fn constant(left: f32, right: f32) -> Self {
        Self {
            frame_idx: 0,
            left,
            right,
        }
    }
}

impl AudioDsp for PatternDsp {
    fn render_pcm(&mut self, out: &mut [f32]) -> usize {
        let frames = out.len() / 2;
        for f in 0..frames {
            out[f * 2] = self.left;
            out[f * 2 + 1] = self.right;
            self.frame_idx += 1;
        }
        frames
    }

    fn set_generation(&mut self, _generation_id: u64) {}
}

struct RampDsp {
    next_frame: usize,
}

impl AudioDsp for RampDsp {
    fn render_pcm(&mut self, out: &mut [f32]) -> usize {
        let frames = out.len() / 2;
        for f in 0..frames {
            let v = ((self.next_frame % 1000) as f32) / 1000.0;
            out[f * 2] = v;
            out[f * 2 + 1] = -v;
            self.next_frame += 1;
        }
        frames
    }

    fn set_generation(&mut self, _generation_id: u64) {}
}

#[test]
fn f32_adapter_maps_1ch_2ch_and_6ch_without_allocating_across_chunk_boundaries() {
    // 1ch mono fold-down: (0.8 + (-0.2)) * 0.5 = 0.3
    let mut dsp = PatternDsp::constant(0.8, -0.2);
    let mut mono = vec![99.0f32; 16];
    render_interleaved_f32(&mut dsp, 1, &mut mono);
    for s in mono {
        assert!((s - 0.3).abs() < 1e-6);
    }

    // 2ch stereo spanning multiple internal 512-frame scratch chunks (1200 frames).
    let mut ramp = RampDsp { next_frame: 0 };
    let mut stereo = vec![0.0f32; 1_200 * 2];
    render_interleaved_f32(&mut ramp, 2, &mut stereo);
    for f in 0..1_200 {
        let expected = ((f % 1000) as f32) / 1000.0;
        assert!((stereo[f * 2] - expected).abs() < 1e-6);
        assert!((stereo[f * 2 + 1] + expected).abs() < 1e-6);
    }

    // 6ch surround host: L/R in ch 0/1, exact 0.0 silence in ch 2..6.
    let mut dsp6 = PatternDsp::constant(0.6, -0.4);
    let mut six = vec![1.0f32; 8 * 6];
    render_interleaved_f32(&mut dsp6, 6, &mut six);
    for frame in six.as_chunks::<6>().0 {
        assert!((frame[0] - 0.6).abs() < 1e-6);
        assert!((frame[1] + 0.4).abs() < 1e-6);
        assert_eq!(&frame[2..], &[0.0, 0.0, 0.0, 0.0]);
    }
}

#[test]
fn i16_and_u16_adapters_convert_clamp_and_zero_extra_channels() {
    let mut signed_dsp = PatternDsp::constant(1.5, -1.5); // out-of-range clamped to +/-1.0
    let mut signed_out = vec![123i16; 4 * 6];
    render_interleaved_i16(&mut signed_dsp, 6, &mut signed_out);
    for frame in signed_out.as_chunks::<6>().0 {
        assert!(
            frame[0] >= 32_766,
            "expected near i16::MAX, got {}",
            frame[0]
        );
        assert_eq!(frame[1], i16::MIN);
        assert_eq!(&frame[2..], &[0, 0, 0, 0]);
    }

    let mut unsigned_dsp = PatternDsp::constant(0.0, -1.0);
    let mut unsigned_out = vec![0u16; 4 * 4];
    render_interleaved_u16(&mut unsigned_dsp, 4, &mut unsigned_out);
    for frame in unsigned_out.as_chunks::<4>().0 {
        assert_eq!(frame[0], 32_768);
        assert_eq!(frame[1], 0);
        // Equilibrium silence for u16 is 32768 (0x8000).
        assert_eq!(frame[2], 32_768);
        assert_eq!(frame[3], 32_768);
    }

    // Non-finite samples sanitize safely to equilibrium silence.
    let mut nan_dsp = PatternDsp::constant(f32::NAN, f32::INFINITY);
    let mut nan_i16 = vec![999i16; 4];
    render_interleaved_i16(&mut nan_dsp, 2, &mut nan_i16);
    assert_eq!(nan_i16, vec![0, 0, 0, 0]);

    let mut mono_u16_dsp = PatternDsp::constant(0.5, 0.5);
    let mut mono_u16 = vec![0u16; 4];
    render_interleaved_u16(&mut mono_u16_dsp, 1, &mut mono_u16);
    for s in mono_u16 {
        assert!(s > 48_000 && s < 50_000, "unexpected +0.5 u16 sample: {s}");
    }
}

#[test]
fn stream_error_classification_and_single_fire_disconnect_auto_pause() {
    assert_eq!(
        classify_stream_error(ErrorKind::DeviceNotAvailable),
        Some(DisconnectReason::OutputRemoved)
    );
    assert_eq!(
        classify_stream_error(ErrorKind::DeviceChanged),
        Some(DisconnectReason::DefaultRouteChanged)
    );
    assert_eq!(
        classify_stream_error(ErrorKind::StreamInvalidated),
        Some(DisconnectReason::StreamInvalidated)
    );
    assert_eq!(classify_stream_error(ErrorKind::Xrun), None);
    assert_eq!(classify_stream_error(ErrorKind::RealtimeDenied), None);

    let call_count = Arc::new(AtomicUsize::new(0));
    let seen_removed = Arc::new(AtomicUsize::new(0));
    let count_ref = Arc::clone(&call_count);
    let removed_ref = Arc::clone(&seen_removed);

    let dispatcher = DisconnectDispatcher::new(Arc::new(move |reason| {
        count_ref.fetch_add(1, Ordering::SeqCst);
        if reason == DisconnectReason::OutputRemoved {
            removed_ref.fetch_add(1, Ordering::SeqCst);
        }
    }));

    assert!(!dispatcher.has_fired());
    assert!(dispatcher.dispatch(DisconnectReason::OutputRemoved));
    assert!(dispatcher.has_fired());
    // Burst of duplicate disconnect callbacks must NOT fire auto-pause twice.
    assert!(!dispatcher.dispatch(DisconnectReason::OutputRemoved));
    assert!(!dispatcher.dispatch(DisconnectReason::BackendFailure));
    assert_eq!(call_count.load(Ordering::SeqCst), 1);
    assert_eq!(seen_removed.load(Ordering::SeqCst), 1);
}
