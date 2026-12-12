//! Integration tests for `ChunkPrefetcher` generation cancellation and `ArtFetchLimiter`.

use bytes::Bytes;
use http::{Response, StatusCode};
use http_body_util::Full;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use timbre_client_kernel::{ArtId, ServerId};
use timbre_edge_http::{
    ArtFetchLimiter, ArtKey, ChunkPrefetcher, DEFAULT_MAX_CONCURRENT_ART, HttpClient,
    HttpClientConfig, PrefetchConfig, RangeOutcome, failures,
};
use tokio::net::TcpListener;
use url::Url;

fn spawn_range_server(
    rt: &tokio::runtime::Handle,
    payload: Arc<Vec<u8>>,
    etag: Arc<std::sync::Mutex<String>>,
    delay: Duration,
) -> SocketAddr {
    rt.block_on(async move {
        let Ok(listener) = TcpListener::bind("127.0.0.1:0").await else {
            unreachable!();
        };
        let Ok(addr) = listener.local_addr() else {
            unreachable!();
        };
        tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    break;
                };
                let payload = Arc::clone(&payload);
                let etag = Arc::clone(&etag);
                tokio::spawn(async move {
                    let svc = service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
                        let payload = Arc::clone(&payload);
                        let etag = Arc::clone(&etag);
                        async move {
                            if !delay.is_zero() {
                                tokio::time::sleep(delay).await;
                            }
                            let cur_etag = etag
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .clone();
                            let if_range = req
                                .headers()
                                .get("if-range")
                                .and_then(|v| v.to_str().ok())
                                .map(str::to_owned);
                            if let Some(tag) = if_range
                                && tag != cur_etag
                            {
                                let resp = Response::builder()
                                    .status(StatusCode::OK)
                                    .header("etag", cur_etag)
                                    .body(Full::new(Bytes::copy_from_slice(&payload)))
                                    .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())));
                                return Ok::<_, std::convert::Infallible>(resp);
                            }
                            let total = payload.len();
                            let range_hdr = req
                                .headers()
                                .get("range")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("bytes=0-0");
                            let span = range_hdr.strip_prefix("bytes=").unwrap_or("0-0");
                            let (s_str, e_str) = span.split_once('-').unwrap_or(("0", "0"));
                            let start: usize = s_str.parse().unwrap_or(0);
                            if start >= total {
                                let resp = Response::builder()
                                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                                    .header("content-range", format!("bytes */{total}"))
                                    .body(Full::new(Bytes::new()))
                                    .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())));
                                return Ok(resp);
                            }
                            let end = e_str.parse::<usize>().unwrap_or(total - 1).min(total - 1);
                            let slice = payload.get(start..=end).unwrap_or(&[]);
                            let resp = Response::builder()
                                .status(StatusCode::PARTIAL_CONTENT)
                                .header("etag", cur_etag)
                                .header("content-range", format!("bytes {start}-{end}/{total}"))
                                .body(Full::new(Bytes::copy_from_slice(slice)))
                                .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())));
                            Ok(resp)
                        }
                    });
                    let _ = http1::Builder::new()
                        .serve_connection(TokioIo::new(tcp), svc)
                        .await;
                });
            }
        });
        addr
    })
}

#[test]
fn chunk_prefetcher_handles_206_200_restart_416_and_generation_cancellation() {
    let client = HttpClient::new(HttpClientConfig {
        respect_env_proxy: false,
        ..HttpClientConfig::default()
    })
    .unwrap();
    let rt = client.runtime_handle();
    let payload: Vec<u8> = (0..1024u32)
        .map(|i| u8::try_from(i % 251).unwrap())
        .collect();
    let etag = Arc::new(std::sync::Mutex::new("\"v1\"".to_owned()));
    let addr = spawn_range_server(
        &rt,
        Arc::new(payload.clone()),
        Arc::clone(&etag),
        Duration::ZERO,
    );
    let url = Url::parse(&format!("http://127.0.0.1:{}/stream/tr1", addr.port())).unwrap();

    let prefetcher = Arc::new(ChunkPrefetcher::new(
        PrefetchConfig {
            max_ram_bytes: 512,
            chunk_size: 256,
        },
        1,
        Arc::new(timbre_client_kernel::NoopLogger),
    ));

    rt.block_on(async {
        let r1 = prefetcher
            .fetch_at(&client, url.clone(), &[], 1, 0)
            .await
            .unwrap();
        assert!(matches!(
            r1,
            RangeOutcome::Partial {
                start: 0,
                end_inclusive: 255,
                total_size: 1024,
                ..
            }
        ));
        assert_eq!(prefetcher.buffered_bytes(), 256);

        // Serving from RAM ring for offset 128 without another HTTP range.
        let r_cached = prefetcher
            .fetch_at(&client, url.clone(), &[], 1, 128)
            .await
            .unwrap();
        assert!(matches!(r_cached, RangeOutcome::Partial { start: 128, .. }));

        // Validator change causes server to answer 200 full restart.
        *etag.lock().unwrap() = "\"v2\"".to_owned();
        let r_restart = prefetcher
            .fetch_at(&client, url.clone(), &[], 1, 512)
            .await
            .unwrap();
        assert!(matches!(
            r_restart,
            RangeOutcome::FullRestart {
                total_size: 1024,
                ..
            }
        ));
        assert_eq!(prefetcher.etag().as_deref(), Some("\"v2\""));

        // Past EOF answers 416.
        let r_eof = prefetcher
            .fetch_at(&client, url.clone(), &[], 1, 2048)
            .await
            .unwrap();
        assert_eq!(
            r_eof,
            RangeOutcome::Unsatisfiable {
                total_size: Some(1024)
            }
        );
    });

    // Slow server: bumping generation aborts in-flight fetch immediately without waiting 5s.
    let slow_addr = spawn_range_server(
        &rt,
        Arc::new(payload),
        Arc::new(std::sync::Mutex::new("\"slow\"".to_owned())),
        Duration::from_secs(5),
    );
    let slow_url =
        Url::parse(&format!("http://127.0.0.1:{}/stream/tr1", slow_addr.port())).unwrap();
    let cur_gen = prefetcher.bump_generation();

    rt.block_on(async {
        let p_clone = Arc::clone(&prefetcher);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(40)).await;
            p_clone.bump_generation();
        });
        let started = std::time::Instant::now();
        let err = prefetcher
            .fetch_at(&client, slow_url, &[], cur_gen, 0)
            .await
            .expect_err("must cancel on generation bump");
        assert_eq!(err.code, failures::CANCELLED);
        assert!(started.elapsed() < Duration::from_secs(2));
    });
}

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
