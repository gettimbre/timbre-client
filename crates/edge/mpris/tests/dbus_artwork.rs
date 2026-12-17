//! Live Linux session-bus test verifying late cover artwork updates emit
//! `PropertiesChanged` with `mpris:artUrl`.

#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::error::Error;
use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_client_kernel::{ArtId, NoopLogger, PlaybackClock};
use timbre_edge_mpris::{
    ArtPathResolver, MprisConfig, MprisPlaybackStatus, MprisService, MprisState, MprisTrack,
    OBJECT_PATH,
};
use zbus::MatchRule;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::OwnedValue;

fn get_metadata(
    conn: &Connection,
    dest: &str,
) -> Result<HashMap<String, OwnedValue>, Box<dyn Error>> {
    let reply = conn.call_method(
        Some(dest),
        OBJECT_PATH,
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &("org.mpris.MediaPlayer2.Player", "Metadata"),
    )?;
    let raw: OwnedValue = reply.body().deserialize()?;
    Ok(HashMap::try_from(raw)?)
}

#[test]
fn late_cached_artwork_emits_properties_changed_with_art_url() {
    let Ok(client) = Connection::session() else {
        return;
    };

    let art_path =
        std::env::temp_dir().join(format!("timbre-mpris-late-art-{}.bin", std::process::id()));
    let _ = std::fs::remove_file(&art_path);
    let resolver_path = art_path.clone();
    let resolver: ArtPathResolver = Arc::new(move |id: &ArtId| {
        (id.as_str() == "art-late-1" && resolver_path.is_file()).then(|| resolver_path.clone())
    });

    let clock = Arc::new(PlaybackClock::new());
    let bus_name = format!(
        "org.mpris.MediaPlayer2.timbre_lateart_{}",
        std::process::id()
    );
    let service = MprisService::start(
        MprisConfig {
            bus_name: Some(bus_name.clone()),
        },
        clock,
        resolver,
        Arc::new(NoopLogger),
    );
    let _ = service.wait_until_ready().expect("service ready");

    let base_state = MprisState {
        status: MprisPlaybackStatus::Playing,
        track: Some(MprisTrack {
            track_key: 3,
            track_id: "trk-3".to_owned(),
            title: "Late Cover".to_owned(),
            artists: vec!["Artist".to_owned()],
            album: "Album".to_owned(),
            duration_ms: 120_000,
            cover_art_id: Some(ArtId::new("art-late-1").expect("art id")),
            ..MprisTrack::default()
        }),
        can_play: true,
        can_pause: true,
        can_seek: true,
        ..MprisState::default()
    };
    service.publish_state(base_state.clone());

    let deadline = Instant::now() + Duration::from_secs(3);
    let initial = loop {
        let meta = get_metadata(&client, &bus_name).expect("read metadata");
        let title = meta
            .get("xesam:title")
            .and_then(|v| String::try_from(v.try_clone().ok()?).ok());
        if title.as_deref() == Some("Late Cover") {
            break meta;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for Late Cover"
        );
        std::thread::sleep(Duration::from_millis(15));
    };
    assert!(!initial.contains_key("mpris:artUrl"));

    let prop_rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(bus_name.as_str())
        .expect("sender")
        .interface("org.freedesktop.DBus.Properties")
        .expect("iface")
        .member("PropertiesChanged")
        .expect("member")
        .path(OBJECT_PATH)
        .expect("path")
        .build();
    let mut prop_stream =
        MessageIterator::for_match_rule(prop_rule, &client, Some(16)).expect("prop match rule");

    // Artwork finishes downloading to disk and UI republishes the same track state.
    std::fs::write(&art_path, b"late-cover-bytes").expect("write late cover");
    service.publish_state(base_state);

    let msg = prop_stream
        .next()
        .expect("PropertiesChanged after late art")
        .expect("PropertiesChanged msg");
    let (_iface, changed, _inv): (String, HashMap<String, OwnedValue>, Vec<String>) =
        msg.body().deserialize().expect("deserialize changed");
    assert!(changed.contains_key("Metadata"));

    let updated = get_metadata(&client, &bus_name).expect("read updated metadata");
    let art_url = String::try_from(
        updated
            .get("mpris:artUrl")
            .expect("late artUrl")
            .try_clone()
            .expect("clone"),
    )
    .expect("artUrl string");
    assert!(art_url.starts_with("file:///"));

    service.shutdown();
    let _ = std::fs::remove_file(&art_path);
}
