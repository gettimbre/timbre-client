//! Singleflight deduplication and bounded concurrency limiter for cover artwork fetches.

use crate::client::HttpClient;
use crate::events::{failures, log_events};
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use timbre_client_kernel::{
    ArtId, ClientFailure, Fallible, Level, LogValue, Logger, NoopLogger, RecoveryKind, ServerId,
};
use tokio::runtime::{Handle, RuntimeFlavor};
use tokio::sync::{Semaphore, watch};

/// Default maximum concurrent artwork HTTP requests: the desktop UI keeps up to
/// ten bulk and two focal cover fetches in flight.
pub const DEFAULT_MAX_CONCURRENT_ART: usize = 12;

/// Singleflight deduplication key for cover artwork fetches.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ArtKey {
    /// Target server profile id.
    pub server: ServerId,
    /// Artwork asset id.
    pub art_id: ArtId,
    /// Requested pixel dimension (`0` for original/unspecified).
    pub size_px: u32,
}

type SharedOutcome<T> = Option<Result<T, Box<ClientFailure>>>;

struct InFlightGuard<T: Clone> {
    key: ArtKey,
    map: Arc<Mutex<HashMap<ArtKey, watch::Receiver<SharedOutcome<T>>>>>,
}

impl<T: Clone> Drop for InFlightGuard<T> {
    fn drop(&mut self) {
        self.map
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.key);
    }
}

/// Deduplicates concurrent requests for identical `(ServerId, ArtId, size_px)` keys
/// and bounds total concurrent network fetches via a Tokio semaphore.
pub struct ArtFetchLimiter<T: Clone + Send + Sync + 'static> {
    semaphore: Arc<Semaphore>,
    in_flight: Arc<Mutex<HashMap<ArtKey, watch::Receiver<SharedOutcome<T>>>>>,
    logger: Arc<dyn Logger>,
}

impl<T: Clone + Send + Sync + 'static> ArtFetchLimiter<T> {
    /// Construct a limiter capping concurrent in-flight fetches to `max_concurrent` (at least 1).
    pub fn new(max_concurrent: usize, logger: Arc<dyn Logger>) -> Self {
        Self {
            semaphore: Arc::new(Semaphore::new(max_concurrent.max(1))),
            in_flight: Arc::new(Mutex::new(HashMap::new())),
            logger,
        }
    }

    /// Construct with the default cap of 4 concurrent artwork fetches.
    pub fn with_defaults() -> Self {
        Self::new(DEFAULT_MAX_CONCURRENT_ART, Arc::new(NoopLogger))
    }

    /// Fetch artwork for `key`, coalescing concurrent callers onto one leader task
    /// and acquiring a concurrency permit before invoking `fetch`.
    ///
    /// # Errors
    /// Propagates the leader's failure to all coalesced callers.
    pub async fn fetch<F, Fut>(&self, key: ArtKey, fetch: F) -> Fallible<T>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Fallible<T>>,
    {
        let (leader_tx, mut follower_rx) = {
            let mut guard = self
                .in_flight
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(existing_rx) = guard.get(&key) {
                (None, Some(existing_rx.clone()))
            } else {
                let (tx, rx) = watch::channel(None);
                guard.insert(key.clone(), rx);
                (Some(tx), None)
            }
        };

        if let Some(tx) = leader_tx {
            let _cleanup = InFlightGuard {
                key,
                map: Arc::clone(&self.in_flight),
            };
            let _permit = self.semaphore.acquire().await.map_err(|_| {
                Box::new(ClientFailure::new(
                    failures::RUNTIME_FAILED,
                    RecoveryKind::Internal,
                    "Artwork concurrency limiter closed.",
                ))
            })?;
            let outcome = fetch().await;
            let _ = tx.send(Some(outcome.clone()));
            return outcome;
        }

        if self.logger.enabled(Level::Debug, log_events::ART_DEDUP_HIT) {
            self.logger.emit(
                Level::Debug,
                log_events::ART_DEDUP_HIT,
                &[
                    ("server", key.server.as_str().log_value()),
                    ("art_id", key.art_id.as_str().log_value()),
                    ("size_px", key.size_px.log_value()),
                ],
            );
        }

        let Some(mut rx) = follower_rx.take() else {
            return Err(Box::new(ClientFailure::new(
                failures::RUNTIME_FAILED,
                RecoveryKind::Internal,
                "Artwork singleflight follower missing channel.",
            )));
        };
        loop {
            if let Some(outcome) = rx.borrow_and_update().clone() {
                return outcome;
            }
            if rx.changed().await.is_err() {
                return Err(Box::new(ClientFailure::new(
                    failures::CANCELLED,
                    RecoveryKind::ServerUnreachable,
                    "In-flight artwork fetch ended before producing a result.",
                )));
            }
        }
    }

    /// Synchronously coalesce and execute a blocking artwork fetch on `http`'s
    /// Tokio runtime while honoring the singleflight dedup and concurrency cap.
    ///
    /// # Errors
    /// Propagates the leader fetch failure or runtime failure.
    pub fn fetch_blocking<F>(&self, http: &HttpClient, key: ArtKey, fetch: F) -> Fallible<T>
    where
        F: FnOnce() -> Fallible<T> + Send + 'static,
    {
        let rt_handle = http.runtime_handle();
        let fut = self.fetch(key, || async move {
            match tokio::task::spawn_blocking(fetch).await {
                Ok(outcome) => outcome,
                Err(_) => Err(Box::new(ClientFailure::new(
                    failures::RUNTIME_FAILED,
                    RecoveryKind::Internal,
                    "Artwork worker task terminated unexpectedly.",
                ))),
            }
        });
        if let Ok(current) = Handle::try_current() {
            match current.runtime_flavor() {
                RuntimeFlavor::MultiThread => {
                    tokio::task::block_in_place(|| rt_handle.block_on(fut))
                }
                _ => std::thread::scope(|scope| {
                    scope
                        .spawn(|| rt_handle.block_on(fut))
                        .join()
                        .unwrap_or_else(|_| {
                            Err(Box::new(ClientFailure::new(
                                failures::RUNTIME_FAILED,
                                RecoveryKind::Internal,
                                "Artwork fetch bridge thread panicked.",
                            )))
                        })
                }),
            }
        } else {
            rt_handle.block_on(fut)
        }
    }
}
