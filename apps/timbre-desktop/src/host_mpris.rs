//! Linux MPRIS2 D-Bus bridge wiring for `DesktopHost`.

use crate::host::{ActiveServer, DesktopHost};
use std::sync::{Arc, PoisonError, RwLock};
use timbre_client_kernel::{ArtId, Logger, PlaybackClock};
use timbre_edge_mpris::{
    ArtPathResolver, MprisCommandQueue, MprisConfig, MprisService, MprisState,
};
use timbre_edge_storage::SqliteStorage;
use timbre_ui_gpui::host::MediaControlsHost;

pub(crate) fn start_desktop_mpris(
    storage: &Arc<SqliteStorage>,
    session: &Arc<RwLock<Option<ActiveServer>>>,
    clock: &Arc<PlaybackClock>,
    logger: &Arc<dyn Logger>,
) -> MprisService {
    if cfg!(test) {
        return MprisService::disabled(Arc::clone(clock));
    }
    let art_storage = Arc::clone(storage);
    let art_session = Arc::clone(session);
    let resolver: ArtPathResolver = Arc::new(move |art_id: &ArtId| {
        let server_id = art_session
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|active| active.server.server_id.clone())?;
        art_storage
            .cached_artwork_path(&server_id, art_id)
            .ok()
            .flatten()
    });
    MprisService::start(
        MprisConfig::default(),
        Arc::clone(clock),
        resolver,
        Arc::clone(logger),
    )
}

impl MediaControlsHost for DesktopHost {
    fn publish_media_state(&self, state: MprisState) {
        self.mpris.publish_state(state);
    }

    fn notify_media_seeked(&self, position_ms: u64) {
        self.mpris.notify_seeked(position_ms);
    }

    fn media_command_queue(&self) -> Option<Arc<MprisCommandQueue>> {
        Some(self.mpris.command_queue())
    }
}
