//! Tier-1 Linux MPRIS2 D-Bus media player service for Timbre desktop.

mod events;
#[cfg(target_os = "linux")]
mod linux_iface;
#[cfg(target_os = "linux")]
mod linux_metadata;
#[cfg(target_os = "linux")]
mod linux_service;
#[cfg(target_os = "linux")]
mod linux_worker;
mod model;
mod queue;
#[cfg(not(target_os = "linux"))]
mod stub;

pub use events::log_events;
#[cfg(target_os = "linux")]
pub use linux_service::{ArtPathResolver, MprisService};
pub use model::{
    BUS_NAME_PREFIX, DEFAULT_BUS_NAME, DESKTOP_ENTRY, IDENTITY, MprisCommand, MprisConfig,
    MprisLoopStatus, MprisPlaybackStatus, MprisState, MprisTrack, OBJECT_PATH, SeekAction,
    build_track_object_path, clamp_volume_f32, compute_seek_target, ms_to_us, path_to_file_url,
    volume_to_milli,
};
pub use queue::{MprisCommandQueue, NextCommand};
#[cfg(not(target_os = "linux"))]
pub use stub::{ArtPathResolver, MprisService};
