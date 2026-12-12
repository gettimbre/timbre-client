//! Integration tests for `ArtFetchLimiter` single-flight and concurrency caps.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use timbre_client_kernel::{ArtId, ServerId};
use timbre_edge_http::{ArtFetchLimiter, ArtKey, DEFAULT_MAX_CONCURRENT_ART};

#[test]
fn art_limiter_deduplicates_singleflight_and_caps_concurrency_at_default() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        let limiter = Arc::new(ArtFetchLimiter::<Vec<u8>>::with_defaults());
        let srv = ServerId::new("srv").unwrap();

        // 1. 10 concurrent identical requests trigger exactly 1 upstream fetch.
        let calls = Arc::new(AtomicUsize::new(0));
        let key = ArtKey {
            server: srv.clone(),
            art_id: ArtId::new("al-1").unwrap(),
            size_px: 300,
        };
        let mut tasks = Vec::new();
        for _ in 0..10 {
            let lim = Arc::clone(&limiter);
            let k = key.clone();
            let c = Arc::clone(&calls);
            tasks.push(tokio::spawn(async move {
                lim.fetch(k, move || async move {
                    c.fetch_add(1, Ordering::AcqRel);
                    tokio::time::sleep(Duration::from_millis(40)).await;
                    Ok(vec![1u8, 2, 3])
                })
                .await
            }));
        }
        for t in tasks {
            assert_eq!(t.await.unwrap().unwrap(), vec![1u8, 2, 3]);
        }
        assert_eq!(calls.load(Ordering::Acquire), 1);

        // 2. Twice the default distinct ids never exceed the default in flight.
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let mut distinct = Vec::new();
        let burst = u32::try_from(DEFAULT_MAX_CONCURRENT_ART * 2).unwrap();
        for i in 0..burst {
            let lim = Arc::clone(&limiter);
            let k = ArtKey {
                server: srv.clone(),
                art_id: ArtId::new(format!("al-{i}")).unwrap(),
                size_px: 300,
            };
            let act = Arc::clone(&active);
            let pk = Arc::clone(&peak);
            distinct.push(tokio::spawn(async move {
                lim.fetch(k, move || async move {
                    let cur = act.fetch_add(1, Ordering::AcqRel) + 1;
                    pk.fetch_max(cur, Ordering::AcqRel);
                    tokio::time::sleep(Duration::from_millis(25)).await;
                    act.fetch_sub(1, Ordering::AcqRel);
                    Ok(vec![u8::try_from(i).unwrap()])
                })
                .await
            }));
        }
        for t in distinct {
            t.await.unwrap().unwrap();
        }
        assert!(peak.load(Ordering::Acquire) <= DEFAULT_MAX_CONCURRENT_ART);
        assert!(peak.load(Ordering::Acquire) > 4);
    });
}
