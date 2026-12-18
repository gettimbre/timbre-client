//! Mock HTTP tests for the provider discovery routes as the server contract
//! states them: related pages with cursors, the station session vocabulary,
//! and a provider without a capability answering `501 providers.not_supported`.

mod provider_mock;

use http::{Response, StatusCode};
use http_body_util::Full;
use provider_mock::{empty, find, json, not_found, recorded, serve};
use timbre_client_kernel::{
    AutoRadioRequest, EntityKind, MixKind, MixSectionState, PageQuery, ProviderCatalog,
    RecoveryKind, StationEvent, StationRequest,
};

const TRACK: &str = r#"{"id":"ym~t.7","kind":"track","title":"Wave One","artists":[{"id":"ym~a.1","name":"Act"}],"delivery":"timed"}"#;

fn route(method: &str, path: &str) -> Response<Full<bytes::Bytes>> {
    match (method, path) {
        ("GET", "/api/v1/providers/ym/related/ym~t.1") => json(
            StatusCode::OK,
            format!(r#"{{"items":[{TRACK}],"offset":0,"limit":1,"has_more":true,"next_cursor":"c2"}}"#),
        ),
        ("POST", "/api/v1/providers/ym/station") => json(
            StatusCode::OK,
            format!(r#"{{"session":"wave-9","items":[{TRACK}]}}"#),
        ),
        ("POST", "/api/v1/radio/auto") => json(
            StatusCode::OK,
            r#"{"session_id":"auto-1","source":"yandex","items":[{"id":"yandex~t.9","title":"Night Drive","artists":[{"id":"yandex~a.1","name":"Act"}],"duration_ms":195000,"discovery_source":"yandex","resolved_source":"library"}]}"#.to_owned(),
        ),
        ("GET", "/api/v1/providers/ym/artists/ym~a.1") => json(
            StatusCode::NOT_IMPLEMENTED,
            r#"{"error":{"code":"providers.not_supported","message":"Artist pages are not supported."}}"#.to_owned(),
        ),
        ("PUT", "/api/v1/providers/ym/likes/ym~t.7") => json(
            StatusCode::UNAUTHORIZED,
            r#"{"error":{"code":"providers.relink_required","message":"Reconnect."}}"#.to_owned(),
        ),
        ("POST", "/api/v1/providers/ym/playlists/ym~p.1/tracks") => {
            empty(StatusCode::NO_CONTENT, &[])
        }
        _ => not_found(),
    }
}

#[test]
fn related_page_follows_cursor_and_station_speaks_the_server_vocabulary() {
    let (backend, log) = serve(route);

    let first = backend
        .provider_related(
            "ym",
            "ym~t.1",
            &PageQuery {
                limit: Some(1),
                ..PageQuery::default()
            },
        )
        .unwrap();
    assert_eq!(first.items[0].id, "ym~t.7");
    assert_eq!(first.next_cursor.as_deref(), Some("c2"));
    backend
        .provider_related(
            "ym",
            "ym~t.1",
            &PageQuery {
                cursor: first.next_cursor.clone(),
                limit: Some(1),
                ..PageQuery::default()
            },
        )
        .unwrap();

    let personal = backend
        .provider_station("ym", &StationRequest::start(None))
        .unwrap();
    assert_eq!(personal.session, "wave-9");
    backend
        .provider_station(
            "ym",
            &StationRequest::start(Some(("ym~al.3".to_owned(), EntityKind::Album))),
        )
        .unwrap();
    backend
        .provider_station("ym", &StationRequest::next("wave-9"))
        .unwrap();
    backend
        .provider_station(
            "ym",
            &StationRequest::feedback("wave-9", StationEvent::Dislike, "ym~t.7", 41_500),
        )
        .unwrap();
    backend
        .provider_playlist_tracks("ym", "ym~p.1", &["ym~t.7".to_owned()], true)
        .unwrap();

    let reqs = recorded(&log);
    let related: Vec<&str> = reqs
        .iter()
        .filter(|r| r.path_and_query.contains("/related/"))
        .map(|r| r.path_and_query.as_str())
        .collect();
    assert_eq!(
        related,
        vec![
            "/api/v1/providers/ym/related/ym~t.1?limit=1",
            "/api/v1/providers/ym/related/ym~t.1?cursor=c2&limit=1",
        ]
    );
    let bodies: Vec<&str> = reqs
        .iter()
        .filter(|r| r.path_and_query == "/api/v1/providers/ym/station")
        .map(|r| r.body.as_str())
        .collect();
    assert_eq!(
        bodies,
        vec![
            r#"{"action":"start"}"#,
            r#"{"action":"start","seed":"ym~al.3","seed_kind":"album"}"#,
            r#"{"action":"next","session":"wave-9"}"#,
            r#"{"action":"feedback","session":"wave-9","event":"dislike","track":"ym~t.7","position_ms":41500}"#,
        ]
    );
    let add = find(&log, "POST", "/api/v1/providers/ym/playlists/ym~p.1/tracks")
        .expect("playlist add request");
    assert_eq!(add.body, r#"{"track_ids":["ym~t.7"]}"#);
    assert_eq!(add.content_type.as_deref(), Some("application/json"));
}

#[test]
fn missing_capability_and_unlinked_writes_keep_their_recovery_kind() {
    let (backend, _log) = serve(route);

    let err = backend.provider_artist("ym", "ym~a.1").unwrap_err();
    assert_eq!(err.http_status, Some(501));
    assert_eq!(err.server_code.as_deref(), Some("providers.not_supported"));
    assert_eq!(err.recovery, RecoveryKind::Internal);
    assert_eq!(err.public_message, "Artist pages are not supported.");

    let err = backend
        .provider_set_like("ym", "ym~t.7", EntityKind::Track, true)
        .unwrap_err();
    assert_eq!(err.recovery, RecoveryKind::ProviderAuthRequired);
}

#[test]
fn auto_radio_speaks_the_server_contract() {
    let (backend, log) = serve(route);

    let batch = backend
        .auto_radio(&AutoRadioRequest::start(
            Some("tr-local".to_owned()),
            vec!["tr-local".to_owned()],
            vec!["tr-old".to_owned()],
            Some(8),
        ))
        .unwrap();
    assert_eq!(batch.session_id, "auto-1");
    assert_eq!(batch.source, "yandex");
    assert_eq!(batch.items.len(), 1);
    assert_eq!(batch.items[0].id, "yandex~t.9");
    assert_eq!(batch.items[0].discovery_source, "yandex");
    assert_eq!(batch.items[0].resolved_source.as_deref(), Some("library"));
    assert_eq!(
        batch.items[0].to_track().map(|t| t.title),
        Some("Night Drive".to_owned())
    );

    backend
        .auto_radio(&AutoRadioRequest::next(
            "auto-1".to_owned(),
            vec!["yandex~t.9".to_owned()],
            vec!["tr-local".to_owned()],
            Some(8),
        ))
        .unwrap();
    backend
        .auto_radio(&AutoRadioRequest::feedback(
            "auto-1".to_owned(),
            StationEvent::Skip,
            "yandex~t.9".to_owned(),
            Some(12_000),
            Some(195_000),
        ))
        .unwrap();

    let reqs = recorded(&log);
    let bodies: Vec<&str> = reqs
        .iter()
        .filter(|r| r.path_and_query == "/api/v1/radio/auto")
        .map(|r| r.body.as_str())
        .collect();
    assert_eq!(
        bodies,
        vec![
            r#"{"action":"start","seed_track_id":"tr-local","queue_track_ids":["tr-local"],"recent_track_ids":["tr-old"],"limit":8}"#,
            r#"{"action":"next","session_id":"auto-1","queue_track_ids":["yandex~t.9"],"recent_track_ids":["tr-local"],"limit":8}"#,
            r#"{"action":"feedback","session_id":"auto-1","event":"skip","track_id":"yandex~t.9","position_ms":12000,"duration_ms":195000}"#,
        ]
    );
}

fn mixes_route(method: &str, path: &str) -> Response<Full<bytes::Bytes>> {
    match (method, path) {
        ("GET", "/api/v1/mixes") => json(
            StatusCode::OK,
            r#"{"sections":[
                {"provider":"yandex","provider_name":"Yandex Music","state":"ok","mixes":[
                    {"mix":"station","item":{"id":"yandex~st.user.onyourwave","kind":"playlist","title":"My Wave","delivery":"bytes"}},
                    {"mix":"future_kind","item":{"id":"yandex~fx.1","kind":"playlist","title":"Ignored","delivery":"bytes"}},
                    {"mix":"playlist","item":{"id":"yandex~pl.42.1003","kind":"playlist","title":"Daily Mix 1","description":"Made for you","art_id":"pa~0123456789abcdef0123456789abcdef","delivery":"bytes"}}
                ]},
                {"provider":"tidal","provider_name":"TIDAL","state":"timed_out","error":"timeout","mixes":[]},
                {"provider":"spotify","provider_name":"Spotify","state":"brand_new_state","error":"account_not_linked","mixes":[]}
            ]}"#.to_owned(),
        ),
        ("POST", "/api/v1/providers/yandex/station") => json(
            StatusCode::OK,
            r#"{"session":"st-9","items":[{"id":"yandex~t.1","kind":"track","title":"Wave Track","artists":[{"id":"yandex~a.1","name":"Artist"}],"delivery":"bytes"}]}"#.to_owned(),
        ),
        _ => not_found(),
    }
}

#[test]
fn mix_feed_parses_sections_drops_unknown_mix_and_defaults_unknown_state() {
    let (backend, log) = serve(mixes_route);

    let sections = backend.mix_feed().unwrap();
    assert_eq!(sections.len(), 3);

    let ym = &sections[0];
    assert_eq!(ym.provider, "yandex");
    assert_eq!(ym.provider_name, "Yandex Music");
    assert_eq!(ym.state, MixSectionState::Ok);
    assert_eq!(ym.error, None);
    assert_eq!(ym.mixes.len(), 2);
    assert_eq!(ym.mixes[0].kind, MixKind::Station);
    assert_eq!(ym.mixes[0].item.id, "yandex~st.user.onyourwave");
    assert_eq!(ym.mixes[1].kind, MixKind::Playlist);
    assert_eq!(ym.mixes[1].item.id, "yandex~pl.42.1003");
    assert_eq!(
        ym.mixes[1].item.meta.description.as_deref(),
        Some("Made for you")
    );

    assert_eq!(sections[1].provider, "tidal");
    assert_eq!(sections[1].state, MixSectionState::TimedOut);
    assert_eq!(sections[1].error.as_deref(), Some("timeout"));
    assert_eq!(sections[1].mixes.len(), 0);

    assert_eq!(sections[2].provider, "spotify");
    assert_eq!(sections[2].state, MixSectionState::Failed);
    assert_eq!(sections[2].error.as_deref(), Some("account_not_linked"));

    let reqs = recorded(&log);
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].path_and_query, "/api/v1/mixes");
}

#[test]
fn mix_feed_404_reports_not_found() {
    let (backend, _log) = serve(|_, _| not_found());
    let err = backend.mix_feed().unwrap_err();
    assert_eq!(err.http_status, Some(404));
    assert_eq!(err.recovery, RecoveryKind::NotFound);
}

#[test]
fn station_start_by_id_sends_station_without_seed() {
    let (backend, log) = serve(mixes_route);

    let batch = backend
        .provider_station(
            "yandex",
            &StationRequest::start_station("yandex~st.user.onyourwave".to_owned()),
        )
        .unwrap();
    assert_eq!(batch.session, "st-9");
    assert_eq!(batch.items.len(), 1);

    let reqs = recorded(&log);
    assert_eq!(
        reqs[0].body,
        r#"{"action":"start","station":"yandex~st.user.onyourwave"}"#
    );
}
