use super::*;
use tokio::net::TcpListener;

#[test]
fn rejects_non_http_proxy_schemes_instead_of_downgrading() {
    let secure_cfg = ProxyConfig::from_values(None, Some("https://proxy.lan:8443"), None);
    let err = secure_cfg
        .proxy_for(true, "music.example", 443)
        .expect_err("must reject https:// proxy");
    assert_eq!(err.code, failures::PROXY_FAILED);

    let socks_cfg = ProxyConfig::from_values(Some("socks5://user:pass@127.0.0.1:1080"), None, None);
    let err = socks_cfg
        .proxy_for(false, "music.example", 80)
        .expect_err("must reject socks5:// proxy");
    assert_eq!(err.code, failures::PROXY_FAILED);

    let plain_cfg = ProxyConfig::from_values(Some("http://proxy.lan:8080"), None, None);
    let chosen = plain_cfg
        .proxy_for(true, "music.example", 443)
        .unwrap()
        .expect("http proxy allowed");
    assert_eq!(chosen.scheme(), "http");
}

#[test]
fn percent_decodes_proxy_credentials_for_connect_basic_auth() {
    let proxy = Url::parse("http://alice%40corp:p%3Ass%201@proxy.lan:8080").unwrap();
    let req = build_connect_request(&proxy, "music.lan", 4533);
    // Base64("alice@corp:p:ss 1") == "YWxpY2VAY29ycDpwOnNzIDE="
    let expected = format!(
        "Proxy-Authorization: Basic {}\r\n",
        encode_base64(b"alice@corp:p:ss 1")
    );
    assert!(
        req.contains(&expected),
        "expected decoded Basic auth header in {req:?}"
    );
}

#[test]
fn bypasses_cidr_ranges_and_rejects_malformed_ipv6_port_rules() {
    let cfg = ProxyConfig::from_values(
        Some("http://proxy.lan:8080"),
        None,
        Some("192.168.0.0/16, 10.0.0.0/8, 127.0.0.0/8, fc00::/7, [::1]:bad, [::1]:4533, .local"),
    );

    assert!(cfg.is_bypassed("192.168.42.9", 443));
    assert!(cfg.is_bypassed("10.255.0.1", 80));
    assert!(cfg.is_bypassed("127.0.0.1", 4533));
    assert!(cfg.is_bypassed("[fd12:3456::1]", 443));
    assert!(!cfg.is_bypassed("172.16.0.1", 443));
    assert!(!cfg.is_bypassed("2001:db8::1", 443));
    assert!(!cfg.is_bypassed("music.example", 443));
    assert!(cfg.is_bypassed("box.local", 443));

    // Malformed `[::1]:bad` MUST NOT become a wildcard port rule matching port 9999.
    assert!(!cfg.is_bypassed("[::1]", 9999));
    assert!(cfg.is_bypassed("[::1]", 4533));
}

#[test]
fn connect_tunnel_rejects_oversized_headers_and_non_http1_status() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        // 1. Non-HTTP/1.x status line
        let bad_proto_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let bad_proto_port = bad_proto_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = bad_proto_listener.accept().await.unwrap();
            let mut req_buf = [0u8; 512];
            let _ = sock.read(&mut req_buf).await;
            let _ = sock
                .write_all(b"HTTP/2 200 Connection Established\r\n\r\n")
                .await;
        });
        let proxy = Url::parse(&format!("http://127.0.0.1:{bad_proto_port}")).unwrap();
        let err = connect_via_http_tunnel(&proxy, "music.lan", 4533, Duration::from_secs(2))
            .await
            .expect_err("must reject non-HTTP/1.x CONNECT status");
        assert_eq!(err.code, failures::PROXY_FAILED);

        // 2. Oversized >16 KiB header without CRLFCRLF terminator
        let big_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let big_port = big_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = big_listener.accept().await.unwrap();
            let mut req_buf = [0u8; 512];
            let _ = sock.read(&mut req_buf).await;
            let mut resp = b"HTTP/1.1 200 OK\r\nX-Pad: ".to_vec();
            resp.extend(std::iter::repeat_n(b'a', MAX_CONNECT_HEADER_BYTES + 64));
            resp.extend_from_slice(b"\r\n\r\n");
            let _ = sock.write_all(&resp).await;
        });
        let big_proxy = Url::parse(&format!("http://127.0.0.1:{big_port}")).unwrap();
        let err = connect_via_http_tunnel(&big_proxy, "music.lan", 4533, Duration::from_secs(2))
            .await
            .expect_err("must reject oversized CONNECT headers");
        assert_eq!(err.code, failures::PROXY_FAILED);
    });
}
