//! `GET /api/v1/updates` answer; unknown fields are ignored.

use serde::Deserialize;
use timbre_client_kernel::{ComponentVersions, ServerInstall, ServerUpdateStatus};

const MAX_VERSION: usize = 32;

#[derive(Deserialize, Default)]
pub(crate) struct ComponentWire {
    #[serde(default)]
    current: Option<String>,
    #[serde(default)]
    latest: Option<String>,
    #[serde(default)]
    install: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct UpdatesWire {
    #[serde(default)]
    check_enabled: bool,
    #[serde(default)]
    server: Option<ComponentWire>,
    #[serde(default)]
    providers: Option<ComponentWire>,
}

fn version_text(raw: Option<String>) -> Option<String> {
    raw.filter(|v| {
        !v.is_empty()
            && v.len() <= MAX_VERSION
            && v.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    })
}

fn versions(wire: ComponentWire) -> ComponentVersions {
    ComponentVersions {
        current: version_text(wire.current),
        latest: version_text(wire.latest),
    }
}

pub(crate) fn convert_updates(wire: UpdatesWire) -> ServerUpdateStatus {
    let server = wire.server.unwrap_or_default();
    let install = server
        .install
        .as_deref()
        .map_or(ServerInstall::Standalone, ServerInstall::parse);
    ServerUpdateStatus {
        check_enabled: wire.check_enabled,
        server: versions(server),
        install,
        providers: versions(wire.providers.unwrap_or_default()),
    }
}
