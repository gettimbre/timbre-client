//! Typed `cpal::Stream` construction and ownership return guard for the
//! real-time audio callback.
//!
//! Both the data callback and error callback strictly avoid heap allocations,
//! mutexes, synchronous logger I/O, and user disconnect callbacks on the OS
//! real-time audio thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;

use cpal::traits::DeviceTrait;
use cpal::{SampleFormat, Stream, SupportedStreamConfig};
use timbre_client_kernel::Fallible;
use timbre_edge_audio_dsp::{AudioSink, SharedControl};

use crate::adapter::{
    DisconnectReason, classify_stream_error, render_interleaved_f32, render_interleaved_i16,
    render_interleaved_u16,
};
use crate::driver::DriverCmd;
use crate::events::failures;

/// Single-atomic lock-free fallback slot carrying a pending stream disconnect
/// when the bounded driver command channel is momentarily saturated by warnings.
pub(crate) struct PendingDisconnect {
    packed: AtomicU64,
}

impl PendingDisconnect {
    pub(crate) const fn new() -> Self {
        Self {
            packed: AtomicU64::new(0),
        }
    }

    pub(crate) fn record(&self, stream_id: u64, reason: DisconnectReason) {
        let code = match reason {
            DisconnectReason::OutputRemoved => 1_u64,
            DisconnectReason::DefaultRouteChanged => 2_u64,
            DisconnectReason::StreamInvalidated => 3_u64,
            DisconnectReason::BackendFailure => 4_u64,
        };
        let packed = (stream_id << 3) | code;
        self.packed.store(packed, Ordering::Release);
    }

    pub(crate) fn take(&self) -> Option<(u64, DisconnectReason)> {
        let packed = self.packed.swap(0, Ordering::AcqRel);
        if packed == 0 {
            return None;
        }
        let reason = match packed & 0b111 {
            1 => DisconnectReason::OutputRemoved,
            2 => DisconnectReason::DefaultRouteChanged,
            3 => DisconnectReason::StreamInvalidated,
            _ => DisconnectReason::BackendFailure,
        };
        Some((packed >> 3, reason))
    }
}

pub(crate) fn notify_stream_disconnect(
    stream_id: u64,
    reason: DisconnectReason,
    disconnect_notified: &AtomicBool,
    pending_disconnect: &PendingDisconnect,
    internal_tx: &SyncSender<DriverCmd>,
) {
    if disconnect_notified.load(Ordering::Acquire) {
        return;
    }
    if internal_tx
        .try_send(DriverCmd::StreamDisconnected { stream_id, reason })
        .is_ok()
    {
        disconnect_notified.store(true, Ordering::Release);
    } else {
        // Channel saturated (for example by burst warnings): stash in the atomic
        // fallback slot so the driver loop still drops the dead stream without loss.
        pending_disconnect.record(stream_id, reason);
    }
}

/// Returns the owned [`AudioSink`] back to the audio control thread when a
/// `cpal::Stream` (and its data callback closure) is dropped, eliminating any
/// need for a `Mutex` on the real-time audio thread.
pub(crate) struct CallbackSink {
    pub(crate) sink: Option<AudioSink>,
    pub(crate) return_tx: SyncSender<AudioSink>,
}

impl Drop for CallbackSink {
    fn drop(&mut self) {
        if let Some(sink) = self.sink.take() {
            let _ = self.return_tx.try_send(sink);
        }
    }
}

pub(crate) fn build_typed_stream(
    device: &cpal::Device,
    supported: SupportedStreamConfig,
    mut callback_sink: CallbackSink,
    control: Arc<SharedControl>,
    stream_id: u64,
    internal_tx: SyncSender<DriverCmd>,
    pending_disconnect: Arc<PendingDisconnect>,
) -> Fallible<Stream> {
    let channels = usize::from(supported.channels());
    let format = supported.sample_format();
    let config = supported.config();
    let disconnect_notified = AtomicBool::new(false);

    // Wait-free, allocation-free error callback: pause audio atomically and
    // hand off logging + user disconnect dispatch to `"timbre-audio-desktop"`.
    let err_fn = move |err: cpal::Error| {
        let kind = err.kind();
        if let Some(reason) = classify_stream_error(kind) {
            control.pause_for_disconnect();
            notify_stream_disconnect(
                stream_id,
                reason,
                &disconnect_notified,
                &pending_disconnect,
                &internal_tx,
            );
        } else {
            let _ = internal_tx.try_send(DriverCmd::StreamWarning { stream_id, kind });
        }
    };

    let result = match format {
        SampleFormat::F32 => device.build_output_stream(
            config,
            move |data: &mut [f32], info: &cpal::OutputCallbackInfo| {
                if let Some(sink) = callback_sink.sink.as_mut() {
                    render_interleaved_f32(sink, channels, data);
                    record_output_latency(sink, info, data.len(), channels);
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            config,
            move |data: &mut [i16], info: &cpal::OutputCallbackInfo| {
                if let Some(sink) = callback_sink.sink.as_mut() {
                    render_interleaved_i16(sink, channels, data);
                    record_output_latency(sink, info, data.len(), channels);
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            config,
            move |data: &mut [u16], info: &cpal::OutputCallbackInfo| {
                if let Some(sink) = callback_sink.sink.as_mut() {
                    render_interleaved_u16(sink, channels, data);
                    record_output_latency(sink, info, data.len(), channels);
                }
            },
            err_fn,
            None,
        ),
        other => {
            return Err(failures::unsupported_format(format!(
                "unsupported cpal sample format: {other}"
            )));
        }
    };

    result.map_err(|e| failures::stream_build_failed(format!("cpal build_output_stream: {e}")))
}

/// Wait-free, allocation-free capture of OS audio-sink output lead so synced
/// lyrics match the audible DAC output instead of rushing ahead by buffer size.
fn record_output_latency(
    sink: &AudioSink,
    info: &cpal::OutputCallbackInfo,
    sample_count: usize,
    channels: usize,
) {
    let ts = info.timestamp();
    let delay_ms =
        u32::try_from(ts.playback.duration_since(ts.callback).as_millis()).unwrap_or(u32::MAX);
    let rate = u64::from(sink.output_sample_rate().max(1));
    let frames = u64::try_from(sample_count / channels.max(1)).unwrap_or(0);
    let buf_ms = u32::try_from((frames.saturating_mul(1_000)) / rate).unwrap_or(0);
    sink.clock()
        .set_output_latency_ms(delay_ms.saturating_add(buf_ms));
}

#[cfg(test)]
mod tests {
    use super::{PendingDisconnect, notify_stream_disconnect};
    use crate::adapter::DisconnectReason;
    use crate::driver::DriverCmd;
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;

    #[test]
    fn saturated_channel_preserves_disconnect_via_fallback_and_allows_retry() {
        let (tx, rx) = mpsc::sync_channel(1);
        tx.try_send(DriverCmd::StreamWarning {
            stream_id: 7,
            kind: cpal::ErrorKind::Xrun,
        })
        .expect("fill bounded channel");
        let notified = AtomicBool::new(false);
        let pending = PendingDisconnect::new();

        // First disconnect while channel is full must NOT mark notified and must stash fallback.
        notify_stream_disconnect(7, DisconnectReason::OutputRemoved, &notified, &pending, &tx);
        assert_eq!(pending.take(), Some((7, DisconnectReason::OutputRemoved)));

        // Once space opens up, a follow-up error callback delivers on the channel too.
        let _ = rx.try_recv().expect("drain warning");
        notify_stream_disconnect(
            7,
            DisconnectReason::StreamInvalidated,
            &notified,
            &pending,
            &tx,
        );
        assert!(matches!(
            rx.try_recv(),
            Ok(DriverCmd::StreamDisconnected {
                stream_id: 7,
                reason: DisconnectReason::StreamInvalidated,
            })
        ));
    }
}
