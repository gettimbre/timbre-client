//! D-Bus `Metadata` map construction and batched `PropertiesChanged` diffing.

use crate::model::{MprisState, MprisTrack, ms_to_us};
use std::collections::HashMap;
use zbus::zvariant::{ObjectPath, OwnedValue, Str, Value};

pub(crate) fn metadata_map(track: Option<&MprisTrack>) -> HashMap<String, OwnedValue> {
    let mut map = HashMap::new();
    let Some(track) = track else {
        return map;
    };
    if let Ok(path) = ObjectPath::try_from(track.object_path()) {
        map.insert("mpris:trackid".to_owned(), OwnedValue::from(path));
    }
    if track.duration_ms > 0 {
        map.insert(
            "mpris:length".to_owned(),
            OwnedValue::from(ms_to_us(track.duration_ms)),
        );
    }
    if !track.title.is_empty() {
        map.insert(
            "xesam:title".to_owned(),
            OwnedValue::from(Str::from(track.title.clone())),
        );
    }
    if !track.artists.is_empty()
        && let Ok(val) = OwnedValue::try_from(Value::from(track.artists.clone()))
    {
        map.insert("xesam:artist".to_owned(), val);
    }
    if !track.album.is_empty() {
        map.insert(
            "xesam:album".to_owned(),
            OwnedValue::from(Str::from(track.album.clone())),
        );
    }
    if !track.album_artists.is_empty()
        && let Ok(val) = OwnedValue::try_from(Value::from(track.album_artists.clone()))
    {
        map.insert("xesam:albumArtist".to_owned(), val);
    }
    if !track.genres.is_empty()
        && let Ok(val) = OwnedValue::try_from(Value::from(track.genres.clone()))
    {
        map.insert("xesam:genre".to_owned(), val);
    }
    if let Some(num) = track.track_number.and_then(|n| i32::try_from(n).ok()) {
        map.insert("xesam:trackNumber".to_owned(), OwnedValue::from(num));
    }
    if let Some(num) = track.disc_number.and_then(|n| i32::try_from(n).ok()) {
        map.insert("xesam:discNumber".to_owned(), OwnedValue::from(num));
    }
    if let Some(art_url) = &track.art_url
        && !art_url.is_empty()
    {
        map.insert(
            "mpris:artUrl".to_owned(),
            OwnedValue::from(Str::from(art_url.clone())),
        );
    }
    map
}

pub(crate) fn diff_changed_properties(
    prev: &MprisState,
    next: &MprisState,
) -> HashMap<&'static str, OwnedValue> {
    let mut changed = HashMap::new();
    if prev.status != next.status {
        changed.insert(
            "PlaybackStatus",
            OwnedValue::from(Str::from(next.status.as_str())),
        );
    }
    if prev.loop_status != next.loop_status {
        changed.insert(
            "LoopStatus",
            OwnedValue::from(Str::from(next.loop_status.as_str())),
        );
    }
    if prev.shuffle != next.shuffle {
        changed.insert("Shuffle", OwnedValue::from(next.shuffle));
    }
    if prev.volume_milli() != next.volume_milli() {
        changed.insert("Volume", OwnedValue::from(next.volume_f64()));
    }
    if !metadata_eq(prev.track.as_ref(), next.track.as_ref()) {
        changed.insert(
            "Metadata",
            OwnedValue::from(metadata_map(next.track.as_ref())),
        );
    }
    if prev.can_go_next != next.can_go_next {
        changed.insert("CanGoNext", OwnedValue::from(next.can_go_next));
    }
    if prev.can_go_previous != next.can_go_previous {
        changed.insert("CanGoPrevious", OwnedValue::from(next.can_go_previous));
    }
    if prev.can_play != next.can_play {
        changed.insert("CanPlay", OwnedValue::from(next.can_play));
    }
    if prev.can_pause != next.can_pause {
        changed.insert("CanPause", OwnedValue::from(next.can_pause));
    }
    if prev.can_seek != next.can_seek {
        changed.insert("CanSeek", OwnedValue::from(next.can_seek));
    }
    changed
}

fn metadata_eq(a: Option<&MprisTrack>, b: Option<&MprisTrack>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(left), Some(right)) => {
            left.object_path() == right.object_path()
                && left.title == right.title
                && left.artists == right.artists
                && left.album == right.album
                && left.album_artists == right.album_artists
                && left.genres == right.genres
                && left.track_number == right.track_number
                && left.disc_number == right.disc_number
                && left.duration_ms == right.duration_ms
                && left.art_url == right.art_url
        }
        _ => false,
    }
}
