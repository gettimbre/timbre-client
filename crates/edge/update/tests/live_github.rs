//! Opt-in check against the real GitHub releases: the latest lookup and a
//! verified download of the published v0.1.3 archive for this platform,
//! through whatever redirect chain GitHub answers with today.
//! Run with `cargo test -p timbre-edge-update --test live_github -- --ignored`.

#![expect(
    clippy::unwrap_used,
    reason = "fixture helper outside #[test] functions"
)]

use std::sync::Arc;
use timbre_edge_http::{HttpClient, HttpClientConfig, TlsProfile};
use timbre_edge_update::{Platform, UpdateCache, Version, check_latest, download_verified_binary};

fn client() -> Arc<HttpClient> {
    Arc::new(
        HttpClient::new(HttpClientConfig {
            tls_profile: TlsProfile::PublicWeb,
            ..HttpClientConfig::default()
        })
        .unwrap(),
    )
}

#[test]
#[ignore = "needs network access to github.com"]
fn latest_release_resolves() {
    let mut cache = UpdateCache::default();
    let latest = check_latest(client().as_ref(), &mut cache, 1).unwrap();
    assert!(latest.version >= Version::parse("0.1.3").unwrap());
    assert!(
        latest
            .release_url
            .starts_with("https://github.com/gettimbre/timbre-client/releases/tag/v")
    );
}

#[test]
#[ignore = "needs network access to github.com"]
fn published_archive_verifies_and_unpacks() {
    let Some(platform) = Platform::current() else {
        return;
    };
    let version = Version::parse("0.1.3").unwrap();
    let binary = download_verified_binary(client().as_ref(), &version, &platform).unwrap();
    assert!(binary.len() > 1024 * 1024, "{} bytes", binary.len());
    if cfg!(windows) {
        assert_eq!(&binary[..2], b"MZ");
    }
}
