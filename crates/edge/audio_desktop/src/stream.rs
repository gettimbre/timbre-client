//! Typed `cpal::Stream` construction and ownership return guard for the
//! real-time audio callback.
//!
//! Both the data callback and error callback strictly avoid heap allocations,
//! mutexes, synchronous logger I/O, and user disconnect callbacks on the OS
//! real-time audio thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;

use cpal::traits::DeviceTrait;
use cpal::{SampleFormat, Stream, SupportedStreamConfig};
use timbre_client_kernel::Fallible;
use timbre_edge_audio_dsp::{AudioSink, SharedControl};

use crate::adapter::{
    classify_stream_error, render_interleaved_f32, render_interleaved_i16, render_interleaved_u16,
};
use crate::driver::DriverCmd;
use crate::events::failures;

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
            if !disconnect_notified.swap(true, Ordering::AcqRel) {
                let _ = internal_tx.try_send(DriverCmd::StreamDisconnected { stream_id, reason });
            }
        } else {
            let _ = internal_tx.try_send(DriverCmd::StreamWarning { stream_id, kind });
        }
    };

    let result = match format {
        SampleFormat::F32 => device.build_output_stream(
            config,
            move |data: &mut [f32], _| {
                if let Some(sink) = callback_sink.sink.as_mut() {
                    render_interleaved_f32(sink, channels, data);
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            config,
            move |data: &mut [i16], _| {
                if let Some(sink) = callback_sink.sink.as_mut() {
                    render_interleaved_i16(sink, channels, data);
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            config,
            move |data: &mut [u16], _| {
                if let Some(sink) = callback_sink.sink.as_mut() {
                    render_interleaved_u16(sink, channels, data);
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
