//! Platform-agnostic real-time-safe audio decode and DSP pipeline.
//!
//! Decodes local and streaming audio via `symphonia` (`opt-simd`) and
//! `opus-pure`, performs exact gapless delay/padding trim, BS.775 stereo channel
//! mapping, continuous `rubato` resampling, peak-clamped ReplayGain + C1 safety
//! soft clipping, and lock-free `rtrb` PCM + timeline marker streaming into
//! [`AudioSink`] (`impl timbre_client_kernel::AudioDsp`).

pub mod channels;
mod decode;
mod decode_mkv_opus;
mod decode_opus;
mod decode_symphonia;
pub mod engine;
mod engine_types;
pub mod events;
mod fade;
pub mod gain;
mod ogg_opus;
mod ogg_seek;
mod opus_core;
mod random_access;
pub mod resample;
pub mod ring;
pub mod sink;
mod sink_fades;
mod sink_markers;
pub mod source;
mod stream_source;
mod symphonia_seek;
mod worker;
mod worker_cmds;
mod worker_io;
mod worker_preload;
mod worker_seek;
mod worker_splice;

pub use channels::{
    MAX_CHANNELS, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE, map_to_stereo, sanitize_sample,
};
pub use engine::{
    AudioEngine, AudioSeekHandle, FallbackSplice, LoadTrack, PreloadTrack, SeekResult,
};
pub use events::{failures, log_events};
pub use fade::volume_curve;
pub use gain::{
    GainConfig, ReplayGainMode, apply_gain_and_soft_clip, apply_linear_gain, apply_soft_clip,
    compute_linear_gain, soft_clip,
};
pub use resample::ContinuousResampler;
pub use ring::{
    AudioEvent, EVENT_RING_CAPACITY, MARKER_RING_CAPACITY, MarkerKind, PCM_RING_SECONDS,
    SharedControl, TimelineMarker,
};
pub use sink::AudioSink;
pub use source::{
    AbortToken, AudioSource, DEFAULT_STREAM_BUFFER_BYTES, FileSource, MemorySource,
    RandomAccessMedia, StreamSource, StreamWriter,
};
