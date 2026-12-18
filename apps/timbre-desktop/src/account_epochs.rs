//! Keeps a mix feed requested before a link or unlink from writing the old
//! account's sections back after they were deleted.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use timbre_client_kernel::{MixSection, MixSectionState, ServerId};

type Epochs = HashMap<(ServerId, String), u64>;

#[derive(Default)]
pub(crate) struct AccountEpochs {
    current: Mutex<Epochs>,
}

/// Account epochs at the time a feed was requested.
pub(crate) struct EpochSnapshot(Epochs);

impl AccountEpochs {
    pub(crate) fn snapshot(&self) -> EpochSnapshot {
        EpochSnapshot(
            self.current
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        )
    }

    /// Call before deleting the rows of `provider`: a store in progress ends
    /// first, later ones skip the section.
    pub(crate) fn account_changed(&self, server: &ServerId, provider: &str) {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let epoch = current
            .entry((server.clone(), provider.to_owned()))
            .or_default();
        *epoch = epoch.saturating_add(1);
    }

    /// Pass `sections` to `store` with those of accounts changed since
    /// `requested` blanked. They stay in place because the index is the
    /// stored position.
    pub(crate) fn store_unchanged(
        &self,
        server: &ServerId,
        requested: &EpochSnapshot,
        sections: &[MixSection],
        store: impl FnOnce(&[MixSection]),
    ) {
        let current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let sections: Vec<MixSection> = sections
            .iter()
            .map(|section| {
                let key = (server.clone(), section.provider.clone());
                if current.get(&key) == requested.0.get(&key) {
                    return section.clone();
                }
                MixSection {
                    state: MixSectionState::Skipped,
                    error: None,
                    mixes: Vec::new(),
                    ..section.clone()
                }
            })
            .collect();
        store(&sections);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    use timbre_edge_storage::SqliteStorage;

    fn section(provider: &str) -> MixSection {
        MixSection {
            provider: provider.to_owned(),
            provider_name: provider.to_owned(),
            state: MixSectionState::Ok,
            error: None,
            mixes: Vec::new(),
        }
    }

    #[test]
    fn a_feed_requested_before_an_unlink_does_not_restore_its_section() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("timbre_epochs_{}_{nanos}", std::process::id()));
        let storage = SqliteStorage::open(&dir).unwrap();
        let server = ServerId::new("srv_epochs").unwrap();
        let epochs = AccountEpochs::default();
        let feed = [section("yandex"), section("tidal")];
        let stored = || -> Vec<String> {
            let feed = storage.load_mix_sections(&server).unwrap();
            feed.sections.into_iter().map(|s| s.provider).collect()
        };
        let store = |requested: &EpochSnapshot| {
            epochs.store_unchanged(&server, requested, &feed, |sections| {
                storage
                    .store_mix_sections(&server, sections, 1_000)
                    .unwrap();
            });
        };

        let requested = epochs.snapshot();
        store(&requested);
        assert_eq!(stored(), ["yandex", "tidal"]);

        epochs.account_changed(&server, "yandex");
        storage.delete_provider_data(&server, "yandex").unwrap();
        store(&requested);
        assert_eq!(stored(), ["tidal"]);

        // Linked again: a feed requested now is stored.
        store(&epochs.snapshot());
        assert_eq!(stored(), ["yandex", "tidal"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
