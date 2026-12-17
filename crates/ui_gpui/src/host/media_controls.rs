//! OS media controls / MPRIS2 bridge port layered onto [`super::AppHost`].

use std::sync::Arc;
use timbre_edge_mpris::{MprisCommandQueue, MprisState};

/// Media controls host operations implemented by desktop composition roots;
/// defaults are no-ops for headless tests and platforms without MPRIS2.
pub trait MediaControlsHost: Send + Sync {
    /// Publish the latest playback state, active track metadata, and
    /// transport capabilities to the OS media session.
    fn publish_media_state(&self, _state: MprisState) {}

    /// Notify OS media listeners of a discontinuous seek to `position_ms`.
    fn notify_media_seeked(&self, _position_ms: u64) {}

    /// Borrow the inbound async command queue fed by OS media controls, if active.
    fn media_command_queue(&self) -> Option<Arc<MprisCommandQueue>> {
        None
    }
}
