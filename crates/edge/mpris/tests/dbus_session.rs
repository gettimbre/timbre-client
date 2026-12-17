//! Live Linux session-bus integration tests for `timbre-edge-mpris`.
//!
//! Automatically skips when no user session D-Bus daemon is reachable (such as
//! headless container CI runners).

#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use timbre_client_kernel::{ArtId, NoopLogger, PlaybackClock, PlaybackState};
use timbre_edge_mpris::{
    ArtPathResolver, DESKTOP_ENTRY, IDENTITY, MprisCommand, MprisConfig, MprisLoopStatus,
    MprisPlaybackStatus, MprisService, MprisState, MprisTrack, OBJECT_PATH,
};
use zbus::MatchRule;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
const PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";

static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

fn unique_test_bus_name(tag: &str) -> String {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    format!(
        "org.mpris.MediaPlayer2.timbre_test_{tag}_{}_{seq}",
        std::process::id()
    )
}

fn get_prop<T>(conn: &Connection, dest: &str, iface: &str, prop: &str) -> TestResult<T>
where
    T: TryFrom<OwnedValue>,
    T::Error: Error + 'static,
{
    let reply = conn.call_method(
        Some(dest),
        OBJECT_PATH,
        Some(PROPS_IFACE),
        "Get",
        &(iface, prop),
    )?;
    let raw: OwnedValue = reply.body().deserialize()?;
    Ok(T::try_from(raw)?)
}

fn set_prop(
    conn: &Connection,
    dest: &str,
    iface: &str,
    prop: &str,
    value: Value<'_>,
) -> TestResult {
    conn.call_method(
        Some(dest),
        OBJECT_PATH,
        Some(PROPS_IFACE),
        "Set",
        &(iface, prop, value),
    )?;
    Ok(())
}

fn meta_field<T>(meta: &HashMap<String, OwnedValue>, key: &str) -> TestResult<T>
where
    T: TryFrom<OwnedValue>,
    T::Error: Error + 'static,
{
    let raw = meta
        .get(key)
        .ok_or_else(|| format!("missing metadata key {key}"))?
        .try_clone()?;
    Ok(T::try_from(raw)?)
}

fn signal_stream(
    conn: &Connection,
    sender: &str,
    iface: &str,
    member: &str,
) -> TestResult<MessageIterator> {
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(sender)?
        .interface(iface)?
        .member(member)?
        .path(OBJECT_PATH)?
        .build();
    Ok(MessageIterator::for_match_rule(rule, conn, Some(32))?)
}

fn wait_for_metadata(
    conn: &Connection,
    dest: &str,
    expected_title: &str,
) -> TestResult<HashMap<String, OwnedValue>> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let meta: HashMap<String, OwnedValue> = get_prop(conn, dest, PLAYER_IFACE, "Metadata")?;
        let title = meta
            .get("xesam:title")
            .and_then(|v| String::try_from(v.try_clone().ok()?).ok());
        if title.as_deref() == Some(expected_title) {
            return Ok(meta);
        }
        if Instant::now() >= deadline {
            return Err(format!("timed out waiting for '{expected_title}'").into());
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn sample_playing_state(art_id: ArtId) -> MprisState {
    MprisState {
        status: MprisPlaybackStatus::Playing,
        track: Some(MprisTrack {
            track_key: 9,
            track_id: "trk-9".to_owned(),
            title: "Midnight City".to_owned(),
            artists: vec!["M83".to_owned()],
            album: "Hurry Up, We're Dreaming".to_owned(),
            album_artists: vec!["M83".to_owned()],
            genres: vec!["Electronic".to_owned()],
            track_number: Some(2),
            disc_number: Some(1),
            duration_ms: 240_000,
            cover_art_id: Some(art_id),
            art_url: None,
        }),
        volume: 0.72,
        loop_status: MprisLoopStatus::Playlist,
        shuffle: true,
        can_go_next: true,
        can_go_previous: true,
        can_play: true,
        can_pause: true,
        can_seek: true,
    }
}

fn invoke_all_controls(client: &Connection, bus_name: &str) -> TestResult {
    for method in ["Play", "Pause", "PlayPause", "Stop", "Next", "Previous"] {
        client.call_method(Some(bus_name), OBJECT_PATH, Some(PLAYER_IFACE), method, &())?;
    }
    client.call_method(
        Some(bus_name),
        OBJECT_PATH,
        Some(PLAYER_IFACE),
        "Seek",
        &(5_000_000_i64,),
    )?;
    let obj_path = ObjectPath::try_from("/app/timbre/desktop/track/k9")?;
    client.call_method(
        Some(bus_name),
        OBJECT_PATH,
        Some(PLAYER_IFACE),
        "SetPosition",
        &(obj_path, 45_000_000_i64),
    )?;
    set_prop(
        client,
        bus_name,
        PLAYER_IFACE,
        "Volume",
        Value::from(0.5_f64),
    )?;
    set_prop(
        client,
        bus_name,
        PLAYER_IFACE,
        "Shuffle",
        Value::from(false),
    )?;
    set_prop(
        client,
        bus_name,
        PLAYER_IFACE,
        "LoopStatus",
        Value::from("Track"),
    )?;
    for method in ["Raise", "Quit"] {
        client.call_method(Some(bus_name), OBJECT_PATH, Some(ROOT_IFACE), method, &())?;
    }
    Ok(())
}

#[test]
fn registers_mpris2_properties_and_signals_on_session_bus() -> TestResult {
    let Ok(client) = Connection::session() else {
        return Ok(());
    };

    let art_path =
        std::env::temp_dir().join(format!("timbre-mpris-art-{}.bin", std::process::id()));
    std::fs::write(&art_path, b"fake-jpeg-bytes")?;
    let art_path_clone = art_path.clone();
    let resolver: ArtPathResolver =
        Arc::new(move |id: &ArtId| (id.as_str() == "art-live-1").then(|| art_path_clone.clone()));

    let clock = Arc::new(PlaybackClock::new());
    clock.set_track_at(240_000, 48_000, 48_000 * 30);
    clock.set_state(PlaybackState::Playing);

    let bus_name = unique_test_bus_name("props");
    let service = MprisService::start(
        MprisConfig {
            bus_name: Some(bus_name.clone()),
        },
        clock,
        resolver,
        Arc::new(NoopLogger),
    );
    assert_eq!(
        service.wait_until_ready().as_deref(),
        Some(bus_name.as_str())
    );

    let mut prop_stream = signal_stream(&client, &bus_name, PROPS_IFACE, "PropertiesChanged")?;
    let mut seek_stream = signal_stream(&client, &bus_name, PLAYER_IFACE, "Seeked")?;

    assert_eq!(
        get_prop::<String>(&client, &bus_name, ROOT_IFACE, "Identity")?,
        IDENTITY
    );
    assert_eq!(
        get_prop::<String>(&client, &bus_name, ROOT_IFACE, "DesktopEntry")?,
        DESKTOP_ENTRY
    );
    assert!(get_prop::<bool>(&client, &bus_name, ROOT_IFACE, "CanQuit")?);
    assert!(get_prop::<bool>(
        &client, &bus_name, ROOT_IFACE, "CanRaise"
    )?);
    assert!(!get_prop::<bool>(
        &client,
        &bus_name,
        ROOT_IFACE,
        "HasTrackList"
    )?);

    service.publish_state(sample_playing_state(ArtId::new("art-live-1")?));

    let meta = wait_for_metadata(&client, &bus_name, "Midnight City")?;
    let trackid: ObjectPath<'_> = meta_field(&meta, "mpris:trackid")?;
    assert_eq!(trackid.as_str(), "/app/timbre/desktop/track/k9");
    assert_eq!(meta_field::<i64>(&meta, "mpris:length")?, 240_000_000);
    assert_eq!(
        meta_field::<Vec<String>>(&meta, "xesam:artist")?,
        vec!["M83".to_owned()]
    );
    assert_eq!(
        meta_field::<String>(&meta, "xesam:album")?,
        "Hurry Up, We're Dreaming"
    );
    let art_url: String = meta_field(&meta, "mpris:artUrl")?;
    assert!(art_url.starts_with("file:///"));
    assert!(
        Path::new(&art_url)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("bin"))
    );

    assert_eq!(
        get_prop::<String>(&client, &bus_name, PLAYER_IFACE, "PlaybackStatus")?,
        "Playing"
    );
    assert_eq!(
        get_prop::<i64>(&client, &bus_name, PLAYER_IFACE, "Position")?,
        30_000_000
    );
    assert!((get_prop::<f64>(&client, &bus_name, PLAYER_IFACE, "Volume")? - 0.72).abs() < 1e-3);
    assert!((get_prop::<f64>(&client, &bus_name, PLAYER_IFACE, "Rate")? - 1.0).abs() < 1e-9);
    assert!(get_prop::<bool>(
        &client,
        &bus_name,
        PLAYER_IFACE,
        "CanControl"
    )?);

    let prop_msg = prop_stream.next().expect("prop item")?;
    let (sig_iface, sig_changed, _inv): (String, HashMap<String, OwnedValue>, Vec<String>) =
        prop_msg.body().deserialize()?;
    assert_eq!(sig_iface, PLAYER_IFACE);
    assert!(sig_changed.contains_key("PlaybackStatus") && sig_changed.contains_key("Metadata"));

    service.notify_seeked(95_000);
    let seek_msg = seek_stream.next().expect("seek item")?;
    assert_eq!(seek_msg.body().deserialize::<i64>()?, 95_000_000);
    assert_eq!(
        get_prop::<i64>(&client, &bus_name, PLAYER_IFACE, "Position")?,
        95_000_000
    );

    service.shutdown();
    let _ = std::fs::remove_file(&art_path);
    Ok(())
}

#[test]
fn routes_mpris2_methods_and_releases_bus_name_on_shutdown() -> TestResult {
    let Ok(client) = Connection::session() else {
        return Ok(());
    };
    let clock = Arc::new(PlaybackClock::new());
    let resolver: ArtPathResolver = Arc::new(|_| None);
    let bus_name = unique_test_bus_name("cmds");
    let service = MprisService::start(
        MprisConfig {
            bus_name: Some(bus_name.clone()),
        },
        clock,
        resolver,
        Arc::new(NoopLogger),
    );
    assert_eq!(
        service.wait_until_ready().as_deref(),
        Some(bus_name.as_str())
    );

    invoke_all_controls(&client, &bus_name)?;
    assert_eq!(
        service.command_queue().drain(),
        vec![
            MprisCommand::Play,
            MprisCommand::Pause,
            MprisCommand::PlayPause,
            MprisCommand::Stop,
            MprisCommand::Next,
            MprisCommand::Previous,
            MprisCommand::Seek {
                offset_us: 5_000_000
            },
            MprisCommand::SetPosition {
                track_path: "/app/timbre/desktop/track/k9".to_owned(),
                position_us: 45_000_000,
            },
            MprisCommand::SetVolume(0.5),
            MprisCommand::SetShuffle(false),
            MprisCommand::SetLoopStatus(MprisLoopStatus::Track),
            MprisCommand::Raise,
            MprisCommand::Quit,
        ]
    );

    service.shutdown();
    let has_owner: bool = client
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &(bus_name.as_str(),),
        )?
        .body()
        .deserialize()?;
    assert!(!has_owner);
    Ok(())
}

#[test]
fn disabled_service_never_claims_bus_name() {
    let clock = Arc::new(PlaybackClock::new());
    let service = MprisService::disabled(clock);
    assert_eq!(service.bus_name(), None);
    assert_eq!(service.wait_until_ready(), None);
}
