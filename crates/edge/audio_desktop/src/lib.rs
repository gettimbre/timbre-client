//! Desktop audio device enumeration and `cpal` output stream driver.
//!
//! All `cpal::Host`, `cpal::Device`, and `cpal::Stream` operations execute on
//! dedicated non-UI OS threads so Windows WASAPI COM initialization never
//! collides with GPUI's STA UI thread.

pub mod adapter;
pub mod devices;
pub mod driver;
mod driver_state;
pub mod events;
mod stream;

pub use adapter::{
    DisconnectDispatcher, DisconnectReason, classify_stream_error, render_interleaved_f32,
    render_interleaved_i16, render_interleaved_u16,
};
pub use devices::{AudioDeviceInfo, list_output_devices};
pub use driver::DesktopAudioOutput;
pub use events::{failures, log_events};
