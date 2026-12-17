//! Cross-platform unit tests for MPRIS2 pure conversions and async command queue.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll, Wake, Waker};
use timbre_edge_mpris::{
    MprisCommand, MprisCommandQueue, MprisLoopStatus, MprisPlaybackStatus, MprisState, MprisTrack,
    SeekAction, build_track_object_path, clamp_volume_f32, compute_seek_target, ms_to_us,
    path_to_file_url, volume_to_milli,
};

struct CountingWake(AtomicUsize);

impl Wake for CountingWake {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn track_object_path_is_always_valid_dbus_path() {
    assert_eq!(
        build_track_object_path(42, "remote:yandex:123-abc"),
        "/app/timbre/desktop/track/k42"
    );
    let fallback = build_track_object_path(0, "a:b/c-d");
    assert!(fallback.starts_with("/app/timbre/desktop/track/id_"));
    assert!(
        fallback
            .split('/')
            .skip(1)
            .all(|seg| !seg.is_empty()
                && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
    );
    assert_eq!(
        build_track_object_path(0, ""),
        "/app/timbre/desktop/track/empty"
    );
}

#[test]
fn seek_math_clamps_to_zero_and_advances_past_end() {
    assert_eq!(
        compute_seek_target(10_000, 0, 5_000_000),
        SeekAction::Ignore
    );
    assert_eq!(
        compute_seek_target(10_000, 180_000, 5_000_000),
        SeekAction::SeekTo(15_000)
    );
    assert_eq!(
        compute_seek_target(10_000, 180_000, -15_000_000),
        SeekAction::SeekTo(0)
    );
    assert_eq!(
        compute_seek_target(10_000, 180_000, i64::MIN),
        SeekAction::SeekTo(0)
    );
    assert_eq!(
        compute_seek_target(175_000, 180_000, 5_000_000),
        SeekAction::AdvanceNext
    );
    assert_eq!(
        compute_seek_target(10_000, 180_000, i64::MAX),
        SeekAction::AdvanceNext
    );
}

#[test]
fn conversions_and_enums_round_trip() {
    assert_eq!(ms_to_us(0), 0);
    assert_eq!(ms_to_us(12_345), 12_345_000);
    assert_eq!(ms_to_us(u64::MAX), i64::MAX);

    assert_eq!(MprisPlaybackStatus::Playing.as_str(), "Playing");
    assert_eq!(MprisPlaybackStatus::Paused.as_str(), "Paused");
    assert_eq!(MprisPlaybackStatus::Stopped.as_str(), "Stopped");

    for variant in [
        MprisLoopStatus::None,
        MprisLoopStatus::Track,
        MprisLoopStatus::Playlist,
    ] {
        assert_eq!(MprisLoopStatus::parse(variant.as_str()), Some(variant));
    }
    assert_eq!(MprisLoopStatus::parse("Invalid"), None);

    assert_eq!(clamp_volume_f32(f64::NAN), None);
    assert_eq!(clamp_volume_f32(-0.5), Some(0.0));
    assert_eq!(clamp_volume_f32(1.5), Some(1.0));
    assert_eq!(clamp_volume_f32(0.5), Some(0.5));

    assert_eq!(volume_to_milli(0.85), 850);
    assert_eq!(volume_to_milli(-1.0), 0);
    assert_eq!(volume_to_milli(2.0), 1_000);
    assert_eq!(volume_to_milli(f32::NAN), 0);

    let state = MprisState {
        volume: 0.75,
        track: Some(MprisTrack {
            track_key: 7,
            ..MprisTrack::default()
        }),
        ..MprisState::default()
    };
    assert!((state.volume_f64() - 0.75).abs() < 1e-9);
    assert_eq!(
        state.track.as_ref().map(MprisTrack::object_path),
        Some("/app/timbre/desktop/track/k7".to_owned())
    );
}

#[test]
fn path_to_file_url_encodes_spaces_and_absolute_paths() {
    let path = std::env::temp_dir()
        .join("timbre cover art")
        .join("abc.bin");
    let url = path_to_file_url(&path).expect("file url");
    assert!(url.starts_with("file:///"), "unexpected url: {url}");
    assert!(
        url.ends_with("/timbre%20cover%20art/abc.bin"),
        "unexpected url: {url}"
    );
}

#[test]
fn command_queue_wakes_pollers_caps_backlog_and_closes_cleanly() {
    let queue = MprisCommandQueue::new();
    let wake_count = Arc::new(CountingWake(AtomicUsize::new(0)));
    let waker = Waker::from(Arc::clone(&wake_count));
    let mut cx = Context::from_waker(&waker);

    let mut fut = queue.next();
    assert_eq!(Pin::new(&mut fut).poll(&mut cx), Poll::Pending);

    queue.push(MprisCommand::PlayPause);
    assert_eq!(wake_count.0.load(Ordering::Relaxed), 1);
    assert_eq!(
        Pin::new(&mut fut).poll(&mut cx),
        Poll::Ready(Some(MprisCommand::PlayPause))
    );

    for idx in 0..80_i64 {
        queue.push(MprisCommand::Seek { offset_us: idx });
    }
    let drained = queue.drain();
    assert_eq!(drained.len(), 64);
    assert_eq!(drained.first(), Some(&MprisCommand::Seek { offset_us: 16 }));
    assert_eq!(drained.last(), Some(&MprisCommand::Seek { offset_us: 79 }));

    let mut close_fut = queue.next();
    assert_eq!(Pin::new(&mut close_fut).poll(&mut cx), Poll::Pending);
    queue.close();
    assert_eq!(Pin::new(&mut close_fut).poll(&mut cx), Poll::Ready(None));
    queue.push(MprisCommand::Stop);
    assert_eq!(queue.drain(), Vec::new());
}
