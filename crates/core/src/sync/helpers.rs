//! Bootstrap generation counter, offline validator staleness, and remote entity batch fill.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use timbre_client_kernel::{Backend, CacheStore, EntityKind, Fallible, ServerId, Track};

const ENTITY_BATCH_LIMIT: usize = 100;
static ENTITIES_BOOTSTRAP_GEN: AtomicU64 = AtomicU64::new(1);

pub(super) fn next_bootstrap_gen() -> u64 {
    let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| {
        u64::try_from(d.as_millis()).unwrap_or(u64::MAX).max(1)
    });
    let mut prev = ENTITIES_BOOTSTRAP_GEN.load(Ordering::Relaxed);
    loop {
        let next = prev.saturating_add(1).max(now_ms);
        match ENTITIES_BOOTSTRAP_GEN.compare_exchange_weak(
            prev,
            next,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return next,
            Err(actual) => prev = actual,
        }
    }
}

pub(super) fn flag_changed_validators(
    server: &ServerId,
    cache: &dyn CacheStore,
    tracks: &[Track],
) -> Fallible<usize> {
    let mut marked = 0usize;
    for track in tracks {
        if let Some(bundle) = cache.offline_bundle(server, &track.id)?
            && !bundle.stale
            && bundle.validator != track.validator
        {
            cache.mark_offline_stale(server, &track.id)?;
            marked = marked.saturating_add(1);
        }
    }
    Ok(marked)
}

pub(super) fn hydrate_missing_remote_entities(
    server: &ServerId,
    backend: &dyn Backend,
    cache: &dyn CacheStore,
    remote_refs: BTreeSet<String>,
) -> Fallible {
    let mut missing = Vec::new();
    for id in remote_refs {
        if cache.federated_entity(server, &id)?.is_none() {
            missing.push(id);
        }
    }
    for chunk in missing.chunks(ENTITY_BATCH_LIMIT) {
        if let Ok(resolved) = backend.entities_batch(EntityKind::Track, chunk) {
            for entity in &resolved {
                cache.upsert_federated_entity(server, entity)?;
            }
        }
    }
    Ok(())
}
