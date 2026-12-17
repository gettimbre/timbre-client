use super::HttpRangeMediaSource;
use std::io::ErrorKind;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use timbre_backend_api::{TimbreApiBackend, TimbreApiConfig};
use timbre_client_kernel::{AuthCredential, NoopLogger, TrackId};
use timbre_edge_audio_dsp::{AbortToken, RandomAccessMedia};
use timbre_edge_http::{HttpClient, HttpClientConfig};

#[test]
fn stalled_range_read_aborts_promptly_on_cancel_token() {
    // Bind a local TCP listener that accepts and holds the socket open without replying.
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock listener");
    let addr = listener.local_addr().expect("local addr");
    let stop_server = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop_server);
    let server_thread = std::thread::spawn(move || {
        let _ = listener.set_nonblocking(true);
        let mut held = Vec::new();
        while !stop_flag.load(Ordering::Acquire) {
            if let Ok((stream, _)) = listener.accept() {
                held.push(stream);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });

    let http = Arc::new(HttpClient::new(HttpClientConfig::default()).expect("http client"));
    let backend = Arc::new(
        TimbreApiBackend::new(
            http,
            TimbreApiConfig::new(format!("http://{addr}"), AuthCredential::None),
        )
        .expect("backend"),
    );
    let src = HttpRangeMediaSource::new(
        backend,
        TrackId::new("tr-stalled").expect("track id"),
        1_048_576,
        Arc::new(NoopLogger),
    );

    let generation = Arc::new(AtomicU64::new(1));
    let cancel = Arc::new(AtomicBool::new(false));
    let token = AbortToken::with_cancel(Arc::clone(&generation), 1, Arc::clone(&cancel));
    let cancel_bg = Arc::clone(&cancel);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        cancel_bg.store(true, Ordering::Release);
    });

    let started = Instant::now();
    let mut buf = [0_u8; 64];
    let err = src
        .read_at(0, &mut buf, &token)
        .expect_err("stalled read must abort");
    let elapsed = started.elapsed();

    stop_server.store(true, Ordering::Release);
    let _ = server_thread.join();

    assert_eq!(err.kind(), ErrorKind::ConnectionAborted);
    assert!(
        elapsed < Duration::from_secs(1),
        "cancel must abort stalled range read in < 1s (took {elapsed:?})"
    );
}

#[test]
fn short_full_body_answer_fails_instead_of_ending_the_track() {
    use std::io::{Read, Write};
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock listener");
    let addr = listener.local_addr().expect("local addr");
    let server_thread = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut req = [0_u8; 4096];
            let _ = stream.read(&mut req);
            let body = vec![7_u8; 1000];
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });

    let http = Arc::new(HttpClient::new(HttpClientConfig::default()).expect("http client"));
    let backend = Arc::new(
        TimbreApiBackend::new(
            http,
            TimbreApiConfig::new(format!("http://{addr}"), AuthCredential::None),
        )
        .expect("backend"),
    );
    let src = HttpRangeMediaSource::new(
        backend,
        TrackId::new("tr-replaced").expect("track id"),
        1_048_576,
        Arc::new(NoopLogger),
    );
    let token = AbortToken::new(Arc::new(AtomicU64::new(1)), 1);
    let mut buf = [0_u8; 64];
    let res = src.read_at(300 * 1024, &mut buf, &token);
    let _ = server_thread.join();

    let err = res.expect_err("a body that does not cover the range must not read as EOF");
    assert_eq!(err.kind(), ErrorKind::InvalidData);
}

/// Serves `Range` requests for `body` over keep-alive connections, each
/// answer delayed by `delay` like a distant server.
fn slow_range_server(body: Arc<Vec<u8>>, delay: Duration) -> (String, Arc<AtomicU64>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock listener");
    let addr = listener.local_addr().expect("local addr");
    let requests = Arc::new(AtomicU64::new(0));
    let counted = Arc::clone(&requests);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let body = Arc::clone(&body);
            let counted = Arc::clone(&counted);
            std::thread::spawn(move || serve_ranges(stream, &body, delay, &counted));
        }
    });
    (format!("http://{addr}"), requests)
}

fn serve_ranges(stream: TcpStream, body: &[u8], delay: Duration, requests: &AtomicU64) {
    let mut writer = stream.try_clone().expect("clone stream");
    let mut reader = BufReader::new(stream);
    loop {
        let mut range = None;
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let lower = line.to_ascii_lowercase();
            if let Some(spec) = lower.strip_prefix("range: bytes=") {
                let (start, end) = spec.trim().split_once('-').expect("range spec");
                range = Some((
                    start.parse::<usize>().expect("start"),
                    end.parse::<usize>().expect("end"),
                ));
            }
            if line == "\r\n" {
                break;
            }
        }
        requests.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(delay);
        let (start, end) = range.expect("range request");
        let end = end.min(body.len() - 1);
        let head = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/flac\r\nContent-Range: bytes {start}-{end}/{}\r\nContent-Length: {}\r\n\r\n",
            body.len(),
            end - start + 1
        );
        if writer.write_all(head.as_bytes()).is_err()
            || writer.write_all(&body[start..=end]).is_err()
        {
            return;
        }
    }
}

#[test]
fn sequential_reads_find_the_next_chunks_already_fetched() {
    let chunk = 256 * 1024;
    let body: Arc<Vec<u8>> = Arc::new(
        (0..chunk * 8)
            .map(|i| u8::try_from(i % 251).expect("byte"))
            .collect(),
    );
    let delay = Duration::from_millis(150);
    let (base, requests) = slow_range_server(Arc::clone(&body), delay);
    let http = Arc::new(HttpClient::new(HttpClientConfig::default()).expect("http client"));
    let backend = Arc::new(
        TimbreApiBackend::new(http, TimbreApiConfig::new(base, AuthCredential::None))
            .expect("backend"),
    );
    let src = HttpRangeMediaSource::new(
        backend,
        TrackId::new("tr-flac").expect("track id"),
        u64::try_from(body.len()).expect("len"),
        Arc::new(NoopLogger),
    );
    let token = AbortToken::new(Arc::new(AtomicU64::new(1)), 1);
    let mut buf = vec![0_u8; 4096];
    let n = src.read_at(0, &mut buf, &token).expect("first read");
    assert_eq!(&buf[..n], &body[..n]);

    // While the decoder plays the first chunk, the next ones arrive.
    std::thread::sleep(delay * 6);
    assert_eq!(requests.load(Ordering::SeqCst), 5);
    for idx in 1..=4_usize {
        let offset = idx * chunk + 17;
        let started = Instant::now();
        let n = src
            .read_at(u64::try_from(offset).expect("offset"), &mut buf, &token)
            .expect("read ahead chunk");
        assert_eq!(&buf[..n], &body[offset..offset + n], "chunk {idx}");
        assert!(
            started.elapsed() < delay / 2,
            "chunk {idx} waited {:?} on the network",
            started.elapsed()
        );
    }
}
