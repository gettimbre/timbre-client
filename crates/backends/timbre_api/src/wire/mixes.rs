//! Wire DTOs and domain conversion for `GET /api/v1/mixes`.

use super::federation::{ProviderItemWire, convert_provider_item};
use serde::Deserialize;
use timbre_client_kernel::{Fallible, Mix, MixKind, MixSection, MixSectionState};

#[derive(Deserialize)]
pub(crate) struct MixWire {
    pub(crate) mix: String,
    pub(crate) item: ProviderItemWire,
}

#[derive(Deserialize)]
pub(crate) struct MixSectionWire {
    pub(crate) provider: String,
    pub(crate) provider_name: String,
    pub(crate) state: String,
    #[serde(default)]
    pub(crate) error: Option<String>,
    #[serde(default)]
    pub(crate) mixes: Vec<MixWire>,
}

#[derive(Deserialize)]
pub(crate) struct MixFeedWire {
    #[serde(default)]
    pub(crate) sections: Vec<MixSectionWire>,
}

/// Convert a mix feed response; unknown `mix` labels are dropped and unknown
/// `state` labels read as [`MixSectionState::Failed`] so the feed never fails.
pub(crate) fn convert_mix_feed(wire: MixFeedWire) -> Fallible<Vec<MixSection>> {
    let mut sections = Vec::with_capacity(wire.sections.len());
    for section in wire.sections {
        let mut mixes = Vec::with_capacity(section.mixes.len());
        for entry in section.mixes {
            let Some(kind) = MixKind::parse(&entry.mix) else {
                continue;
            };
            mixes.push(Mix {
                kind,
                item: convert_provider_item(entry.item)?,
            });
        }
        sections.push(MixSection {
            provider: section.provider,
            provider_name: section.provider_name,
            state: MixSectionState::parse(&section.state),
            error: section.error,
            mixes,
        });
    }
    Ok(sections)
}
