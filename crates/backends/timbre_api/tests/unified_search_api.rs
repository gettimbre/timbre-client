//! Mock HTTP integration test for `GET /api/v1/search/unified` decoding,
//! quality ranking metadata, deduplicated alternatives, and degraded status.

mod provider_mock;

use http::StatusCode;
use provider_mock::{empty, find, json, not_found, serve};
use timbre_client_kernel::{
    Delivery, EntityKind, ProviderCatalog, QualityTier, UnifiedSourceState,
};

const UNIFIED_RESPONSE: &str = r#"{
    "query": "moldanazar",
    "scope": "all",
    "elapsed_ms": 118,
    "degraded": "YouTube Music timed out",
    "sources": [
        {"source": "library", "source_name": "Library", "state": "ok", "item_count": 1, "elapsed_ms": 2},
        {"source": "tidal", "source_name": "TIDAL", "state": "ok", "item_count": 5, "elapsed_ms": 110},
        {"source": "ytm", "source_name": "YouTube Music", "state": "timed_out", "item_count": 0, "elapsed_ms": 4000, "error": "plugin.timeout"}
    ],
    "items": [
        {
            "id": "tidal~987",
            "source": "tidal",
            "source_name": "TIDAL",
            "kind": "track",
            "title": "Жауап бар ма?",
            "artists": [{"id": "tidal~a1", "name": "Moldanazar"}],
            "album_name": "Moldanazar",
            "duration_ms": 233500,
            "isrc": "KZABC1900001",
            "art_id": "pa~0123456789abcdef0123456789abcdef",
            "delivery": "bytes",
            "playable": true,
            "quality": {
                "tier": "remote_lossless",
                "score": 566044,
                "label": "FLAC",
                "codec": "flac",
                "sample_rate_hz": 44100,
                "bit_depth": 16,
                "lossless": true
            },
            "in_library": false,
            "is_favorite": true,
            "sources": [
                {
                    "id": "tidal~987",
                    "source": "tidal",
                    "source_name": "TIDAL",
                    "delivery": "bytes",
                    "playable": true,
                    "is_preview": false,
                    "in_library": false,
                    "is_favorite": false,
                    "quality": {"tier": "remote_lossless", "score": 566044, "label": "FLAC", "codec": "flac", "lossless": true}
                },
                {
                    "id": "yandex~123",
                    "source": "yandex",
                    "source_name": "Yandex Music",
                    "delivery": "bytes",
                    "playable": true,
                    "is_preview": false,
                    "in_library": false,
                    "is_favorite": true,
                    "match_method": "isrc",
                    "quality": {"tier": "lossy_mp3_high", "score": 300320, "label": "320k", "codec": "mp3", "bitrate_kbps": 320, "lossless": false}
                }
            ]
        }
    ]
}"#;

#[test]
fn unified_search_decodes_quality_sources_flags_and_degraded_status() {
    let (backend, log) = serve(|method, path| match (method, path) {
        ("GET", "/api/v1/search/unified") => json(StatusCode::OK, UNIFIED_RESPONSE.to_owned()),
        _ => not_found(),
    });

    let resp = backend
        .unified_search("moldanazar", Some("all"), 40)
        .expect("unified search");
    let rec = find(&log, "GET", "/api/v1/search/unified").expect("unified search request recorded");
    assert_eq!(
        rec.path_and_query,
        "/api/v1/search/unified?q=moldanazar&source=all&limit=40"
    );
    assert!(rec.content_type.is_none());
    assert_eq!(rec.body, "");

    assert_eq!(resp.scope, "all");
    assert_eq!(resp.degraded.as_deref(), Some("YouTube Music timed out"));
    assert_eq!(resp.sources.len(), 3);
    assert_eq!(resp.sources[2].state, UnifiedSourceState::TimedOut);
    assert_eq!(resp.items.len(), 1);

    let item = &resp.items[0];
    assert_eq!(item.id, "tidal~987");
    assert_eq!(item.kind, EntityKind::Track);
    assert_eq!(item.delivery, Delivery::Bytes);
    assert!(item.playable);
    assert!(item.is_favorite);
    assert_eq!(item.quality.tier, QualityTier::RemoteLossless);
    assert_eq!(item.quality.label, "FLAC");
    assert_eq!(item.sources.len(), 2);
    assert_eq!(item.sources[1].match_method.as_deref(), Some("isrc"));

    let alts = item.playable_alternatives(&item.id);
    assert_eq!(alts.len(), 1);
    assert_eq!(alts[0].id.as_str(), "yandex~123");
    assert_eq!(alts[0].bitrate_kbps, Some(320));
}

#[test]
fn unified_search_propagates_unavailable_error_status() {
    let (backend, _log) = serve(|method, path| match (method, path) {
        ("GET", "/api/v1/search/unified") => empty(StatusCode::SERVICE_UNAVAILABLE, &[]),
        _ => not_found(),
    });
    let err = backend.unified_search("moldanazar", None, 20);
    assert!(err.is_err());
}
