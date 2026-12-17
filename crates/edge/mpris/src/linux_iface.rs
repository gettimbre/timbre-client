//! Linux `zbus` interface implementations for `org.mpris.MediaPlayer2` and
//! `org.mpris.MediaPlayer2.Player`.

use crate::linux_metadata::metadata_map;
use crate::model::{
    DESKTOP_ENTRY, IDENTITY, MprisCommand, MprisLoopStatus, MprisState, clamp_volume_f32, ms_to_us,
};
use crate::queue::MprisCommandQueue;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use timbre_client_kernel::PlaybackClock;
use zbus::interface;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedValue};

pub(crate) const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
pub(crate) const PROPERTIES_IFACE: &str = "org.freedesktop.DBus.Properties";

const PENDING_SEEK_TTL: Duration = Duration::from_millis(1_500);

#[derive(Default)]
pub(crate) struct SharedState {
    pub(crate) current: MprisState,
    pub(crate) emitted: MprisState,
    pub(crate) pending_seek: Option<(u64, u64, Instant)>,
}

pub(crate) struct MprisShared {
    pub(crate) state: Mutex<SharedState>,
    pub(crate) clock: Arc<PlaybackClock>,
    pub(crate) commands: Arc<MprisCommandQueue>,
}

impl MprisShared {
    pub(crate) fn new(clock: Arc<PlaybackClock>, commands: Arc<MprisCommandQueue>) -> Self {
        Self {
            state: Mutex::new(SharedState::default()),
            clock,
            commands,
        }
    }

    pub(crate) fn record_seeked(&self, position_ms: u64) {
        let base_gen = self.clock.generation_id();
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.pending_seek = Some((position_ms, base_gen, Instant::now()));
    }

    pub(crate) fn current_position_us(&self) -> i64 {
        let (has_track, pending_seek) = {
            let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            (guard.current.track.is_some(), guard.pending_seek)
        };
        if !has_track {
            return 0;
        }
        let snap = self.clock.snapshot();
        if let Some((target_ms, base_gen, since)) = pending_seek
            && snap.generation_id == base_gen
            && since.elapsed() < PENDING_SEEK_TTL
        {
            return ms_to_us(target_ms);
        }
        ms_to_us(snap.position_ms)
    }

    fn snapshot(&self) -> MprisState {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .current
            .clone()
    }
}

pub(crate) struct MprisRootIface {
    pub(crate) shared: Arc<MprisShared>,
}

#[interface(name = "org.mpris.MediaPlayer2")]
#[expect(
    clippy::unused_self,
    reason = "zbus::interface requires &self receivers on every D-Bus property and method"
)]
impl MprisRootIface {
    fn raise(&self) {
        self.shared.commands.push(MprisCommand::Raise);
    }

    fn quit(&self) {
        self.shared.commands.push(MprisCommand::Quit);
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_quit(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_set_fullscreen(&self) -> bool {
        false
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn fullscreen(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn set_fullscreen(&self, fullscreen: bool) {
        let _ = fullscreen;
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn identity(&self) -> &'static str {
        IDENTITY
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn desktop_entry(&self) -> &'static str {
        DESKTOP_ENTRY
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

pub(crate) struct MprisPlayerIface {
    pub(crate) shared: Arc<MprisShared>,
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
#[expect(
    clippy::unused_self,
    reason = "zbus::interface requires &self receivers on every D-Bus property and method"
)]
impl MprisPlayerIface {
    fn next(&self) {
        self.shared.commands.push(MprisCommand::Next);
    }

    fn previous(&self) {
        self.shared.commands.push(MprisCommand::Previous);
    }

    fn pause(&self) {
        self.shared.commands.push(MprisCommand::Pause);
    }

    fn play_pause(&self) {
        self.shared.commands.push(MprisCommand::PlayPause);
    }

    fn stop(&self) {
        self.shared.commands.push(MprisCommand::Stop);
    }

    fn play(&self) {
        self.shared.commands.push(MprisCommand::Play);
    }

    fn seek(&self, offset: i64) {
        self.shared
            .commands
            .push(MprisCommand::Seek { offset_us: offset });
    }

    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        if position < 0 {
            return;
        }
        let track_path = track_id.into_owned().to_string();
        self.shared.commands.push(MprisCommand::SetPosition {
            track_path,
            position_us: position,
        });
    }

    fn open_uri(&self, uri: &str) {
        let _ = uri;
    }

    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> String {
        self.shared.snapshot().status.as_str().to_owned()
    }

    #[zbus(property)]
    fn loop_status(&self) -> String {
        self.shared.snapshot().loop_status.as_str().to_owned()
    }

    #[zbus(property)]
    fn set_loop_status(&self, status: &str) -> zbus::fdo::Result<()> {
        let Some(parsed) = MprisLoopStatus::parse(status) else {
            return Err(zbus::fdo::Error::InvalidArgs(format!(
                "unsupported LoopStatus '{status}'"
            )));
        };
        {
            let mut guard = self
                .shared
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.current.loop_status = parsed;
            guard.emitted.loop_status = parsed;
        }
        self.shared
            .commands
            .push(MprisCommand::SetLoopStatus(parsed));
        Ok(())
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn set_rate(&self, rate: f64) -> zbus::fdo::Result<()> {
        if rate == 0.0 {
            self.shared.commands.push(MprisCommand::Pause);
            return Ok(());
        }
        if (rate - 1.0).abs() <= f64::EPSILON {
            return Ok(());
        }
        Err(zbus::fdo::Error::InvalidArgs(
            "only playback rate 1.0 is supported".to_owned(),
        ))
    }

    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.shared.snapshot().shuffle
    }

    #[zbus(property)]
    fn set_shuffle(&self, shuffle: bool) {
        {
            let mut guard = self
                .shared
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.current.shuffle = shuffle;
            guard.emitted.shuffle = shuffle;
        }
        self.shared.commands.push(MprisCommand::SetShuffle(shuffle));
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let snap = self.shared.snapshot();
        metadata_map(snap.track.as_ref())
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.shared.snapshot().volume_f64()
    }

    #[zbus(property)]
    fn set_volume(&self, volume: f64) {
        let Some(clamped) = clamp_volume_f32(volume) else {
            return;
        };
        {
            let mut guard = self
                .shared
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.current.volume = clamped;
            guard.emitted.volume = clamped;
        }
        self.shared.commands.push(MprisCommand::SetVolume(clamped));
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        self.shared.current_position_us()
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.shared.snapshot().can_go_next
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.shared.snapshot().can_go_previous
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        self.shared.snapshot().can_play
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        self.shared.snapshot().can_pause
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.shared.snapshot().can_seek
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn can_control(&self) -> bool {
        true
    }
}
