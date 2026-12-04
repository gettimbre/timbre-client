//! Regression tests for `HttpClient` runtime drop safety, worker deadlock
//! avoidance, and non-blocking concurrent HTTP/1.1 connection pooling.

use bytes::Bytes;
use http::{Method, Response, StatusCode};
use http_body_util::Full;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_edge_http::{
    ChunkPrefetcher, HttpClient, HttpClientConfig, HttpRequest, PrefetchConfig, RangeOutcome,
    failures,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

fn spawn_simple_http_server(rt: &tokio::runtime::Handle) -> SocketAddr {
    rt.block_on(async {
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
                tokio::spawn(async move {
                    let svc = service_fn(|_req| async {
                        Ok::<_, std::convert::Infallible>(Response::new(Full::new(
                            Bytes::from_static(b"ok"),
                        )))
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
fn send_blocking_and_drop_inside_tokio_runtimes_never_panic_or_deadlock() {
    let server_rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let addr = spawn_simple_http_server(server_rt.handle());
    let url = Url::parse(&format!("http://127.0.0.1:{}/ping", addr.port())).unwrap();

    // 1. Call send_blocking AND drop HttpClient inside a current_thread Tokio runtime.
    let single_thread_rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    single_thread_rt.block_on(async {
        let client = HttpClient::new(HttpClientConfig {
            respect_env_proxy: false,
            ..HttpClientConfig::default()
        })
        .unwrap();
        let resp = client
            .send_blocking(HttpRequest {
                method: Method::GET,
                url: url.clone(),
                headers: Vec::new(),
                body: Bytes::new(),
                timeout: Some(Duration::from_secs(3)),
                max_body_bytes: None,
            })
            .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body.as_ref(), b"ok");
        drop(client);
    });

    // 2. Call send_blocking concurrently from EVERY worker thread of HttpClient's own runtime,
    // plus drop HttpClient inside an external multi_thread runtime.
    let multi_thread_rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    multi_thread_rt.block_on(async {
        let client = Arc::new(
            HttpClient::new(HttpClientConfig {
                respect_env_proxy: false,
                ..HttpClientConfig::default()
            })
            .unwrap(),
        );
        let own_rt = client.runtime_handle();
        let mut joins = Vec::new();
        for _ in 0..4 {
            let c = Arc::clone(&client);
            let u = url.clone();
            joins.push(own_rt.spawn(async move {
                c.send_blocking(HttpRequest {
                    method: Method::GET,
                    url: u,
                    headers: Vec::new(),
                    body: Bytes::new(),
                    timeout: Some(Duration::from_secs(3)),
                    max_body_bytes: None,
                })
            }));
        }
        for j in joins {
            let resp = j.await.unwrap().unwrap();
            assert_eq!(resp.status, 200);
        }
        drop(client);
    });
}

#[test]
fn http1_pool_does_not_return_connection_until_response_body_is_drained() {
    let client = Arc::new(
        HttpClient::new(HttpClientConfig {
            respect_env_proxy: false,
            ..HttpClientConfig::default()
        })
        .unwrap(),
    );
    let rt = client.runtime_handle();

    // Raw HTTP/1.1 server: `/slow` sends headers immediately, then pauses 300ms before body;
    // `/fast` responds immediately. If `/slow` returned its H1 socket early, `/fast` would
    // reuse that busy socket and stall >= 300ms instead of opening a second connection.
    let addr = rt.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    while let Ok(n) = sock.read(&mut buf).await {
                        if n == 0 {
                            break;
                        }
                        let req = String::from_utf8_lossy(buf.get(..n).unwrap_or(&[]));
                        if req.starts_with("GET /slow ") {
                            let _ = sock
                                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n")
                                .await;
                            tokio::time::sleep(Duration::from_millis(300)).await;
                            let _ = sock.write_all(b"slow").await;
                        } else {
                            let _ = sock
                                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nfast")
                                .await;
                        }
                    }
                });
            }
        });
        addr
    });

    let slow_url = Url::parse(&format!("http://127.0.0.1:{}/slow", addr.port())).unwrap();
    let fast_url = Url::parse(&format!("http://127.0.0.1:{}/fast", addr.port())).unwrap();

    rt.block_on(async {
        // Warm one HTTP/1.1 connection into the pool first.
        let warm = client
            .send_async(HttpRequest {
                method: Method::GET,
                url: fast_url.clone(),
                headers: Vec::new(),
                body: Bytes::new(),
                timeout: None,
                max_body_bytes: None,
            })
            .await
            .unwrap();
        assert_eq!(warm.body.as_ref(), b"fast");

        let c_slow = Arc::clone(&client);
        let slow_task = tokio::spawn(async move {
            c_slow
                .send_async(HttpRequest {
                    method: Method::GET,
                    url: slow_url,
                    headers: Vec::new(),
                    body: Bytes::new(),
                    timeout: None,
                    max_body_bytes: None,
                })
                .await
        });

        // Give `/slow` time to receive headers and block waiting for the delayed body.
        tokio::time::sleep(Duration::from_millis(40)).await;
        let started = Instant::now();
        let fast = client
            .send_async(HttpRequest {
                method: Method::GET,
                url: fast_url,
                headers: Vec::new(),
                body: Bytes::new(),
                timeout: None,
                max_body_bytes: None,
            })
            .await
            .unwrap();
        let fast_elapsed = started.elapsed();
        assert_eq!(fast.body.as_ref(), b"fast");
        assert!(
            fast_elapsed < Duration::from_millis(180),
            "concurrent HTTP/1.1 request stalled behind active body download ({fast_elapsed:?})"
        );

        let slow = slow_task.await.unwrap().unwrap();
        assert_eq!(slow.body.as_ref(), b"slow");
    });
}

fn spawn_prefetch_edge_server(rt: &tokio::runtime::Handle) -> SocketAddr {
    rt.block_on(async {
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
                tokio::spawn(async move {
                    let svc = service_fn(|req: hyper::Request<hyper::body::Incoming>| async move {
                        let resp = match req.uri().path() {
                            "/bad-len" => Response::builder()
                                .status(StatusCode::PARTIAL_CONTENT)
                                .header("etag", "\"e1\"")
                                .header("content-range", "bytes 0-9/100")
                                .body(Full::new(Bytes::from_static(b"short")))
                                .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()))),
                            "/v1" => Response::builder()
                                .status(StatusCode::PARTIAL_CONTENT)
                                .header("etag", "\"v1\"")
                                .header("content-range", "bytes 0-3/16")
                                .body(Full::new(Bytes::from_static(b"AAAA")))
                                .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()))),
                            "/v2" => Response::builder()
                                .status(StatusCode::PARTIAL_CONTENT)
                                .header("etag", "\"v2\"")
                                .header("content-range", "bytes 4-7/16")
                                .body(Full::new(Bytes::from_static(b"BBBB")))
                                .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()))),
                            "/big200" => Response::builder()
                                .status(StatusCode::OK)
                                .header("etag", "\"big\"")
                                .body(Full::new(Bytes::from(vec![7u8; 4096])))
                                .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()))),
                            _ => Response::new(Full::new(Bytes::new())),
                        };
                        Ok::<_, std::convert::Infallible>(resp)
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
fn prefetcher_rejects_mismatched_206_length_clears_ring_on_etag_change_and_allows_large_200() {
    let client = HttpClient::new(HttpClientConfig {
        respect_env_proxy: false,
        ..HttpClientConfig::default()
    })
    .unwrap();
    let rt = client.runtime_handle();
    let addr = spawn_prefetch_edge_server(&rt);

    let prefetcher = ChunkPrefetcher::new(
        PrefetchConfig {
            max_ram_bytes: 512,
            chunk_size: 4,
        },
        1,
        Arc::new(timbre_client_kernel::NoopLogger),
    );
    let base = format!("http://127.0.0.1:{}", addr.port());

    rt.block_on(async {
        let bad = prefetcher
            .fetch_at(
                &client,
                Url::parse(&format!("{base}/bad-len")).unwrap(),
                &[],
                1,
                0,
            )
            .await
            .expect_err("mismatched 206 body length must fail");
        assert_eq!(bad.code, failures::RANGE_INVALID);

        let _ = prefetcher
            .fetch_at(
                &client,
                Url::parse(&format!("{base}/v1")).unwrap(),
                &[],
                1,
                0,
            )
            .await
            .unwrap();
        assert_eq!(prefetcher.buffered_bytes(), 4);

        let _ = prefetcher
            .fetch_at(
                &client,
                Url::parse(&format!("{base}/v2")).unwrap(),
                &[],
                1,
                4,
            )
            .await
            .unwrap();
        assert_eq!(prefetcher.buffered_bytes(), 4);
        assert_eq!(prefetcher.etag().as_deref(), Some("\"v2\""));

        let big = prefetcher
            .fetch_at(
                &client,
                Url::parse(&format!("{base}/big200")).unwrap(),
                &[],
                1,
                8,
            )
            .await
            .unwrap();
        assert!(matches!(
            big,
            RangeOutcome::FullRestart {
                total_size: 4096,
                ..
            }
        ));
        assert!(prefetcher.buffered_bytes() <= 512);
    });
}
