//! Zero-cost no-op MPRIS2 stub for non-Linux targets (Windows and macOS).

use crate::model::{MprisConfig, MprisState};
use crate::queue::MprisCommandQueue;
use std::path::PathBuf;
use std::sync::Arc;
use timbre_client_kernel::{ArtId, Logger, PlaybackClock};

/// Resolver turning a cached [`ArtId`] into a local file path on disk.
pub type ArtPathResolver = Arc<dyn Fn(&ArtId) -> Option<PathBuf> + Send + Sync>;

/// Inert MPRIS2 handle compiled on platforms without Linux session D-Bus.
#[derive(Debug)]
pub struct MprisService {
    commands: Arc<MprisCommandQueue>,
}

impl MprisService {
    /// Construct an inert service handle.
    pub fn disabled(_clock: Arc<PlaybackClock>) -> Self {
        let commands = Arc::new(MprisCommandQueue::new());
        commands.close();
        Self { commands }
    }

    /// Return an inert handle on non-Linux targets.
    pub fn start(
        _config: MprisConfig,
        clock: Arc<PlaybackClock>,
        _art_resolver: ArtPathResolver,
        _logger: Arc<dyn Logger>,
    ) -> Self {
        Self::disabled(clock)
    }

    /// No-op on non-Linux targets.
    pub fn publish_state(&self, _state: MprisState) {}

    /// No-op on non-Linux targets.
    pub fn notify_seeked(&self, _position_ms: u64) {}

    /// Closed command queue (immediately resolves to `None`).
    pub fn command_queue(&self) -> Arc<MprisCommandQueue> {
        Arc::clone(&self.commands)
    }

    /// Always `None` on non-Linux targets.
    pub fn bus_name(&self) -> Option<String> {
        None
    }

    /// Immediately returns `None` on non-Linux targets.
    pub fn wait_until_ready(&self) -> Option<String> {
        None
    }

    /// No-op on non-Linux targets.
    pub fn shutdown(&self) {}
}
