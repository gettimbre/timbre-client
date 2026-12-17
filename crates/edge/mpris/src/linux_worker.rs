//! Session-bus connection loop, name registration, and signal emission worker.

use crate::events::log_events;
use crate::linux_iface::{
    MprisPlayerIface, MprisRootIface, MprisShared, PLAYER_IFACE, PROPERTIES_IFACE,
};
use crate::linux_metadata::diff_changed_properties;
use crate::linux_service::{ArtPathResolver, WorkerSync};
use crate::model::{
    DEFAULT_BUS_NAME, MprisConfig, MprisState, OBJECT_PATH, ms_to_us, path_to_file_url,
};
use std::sync::{Arc, PoisonError};
use timbre_client_kernel::{Level, LogValue, Logger};
use zbus::blocking::Connection;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::names::BusName;

pub(crate) fn run_worker(
    config: &MprisConfig,
    shared: &Arc<MprisShared>,
    sync: &WorkerSync,
    art_resolver: &ArtPathResolver,
    logger: &dyn Logger,
) {
    let (conn, claimed_name) = match connect_and_register(config, shared) {
        Ok(registered) => registered,
        Err(detail) => {
            logger.emit(
                Level::Warn,
                log_events::UNAVAILABLE,
                &[("detail", detail.as_str().log_value())],
            );
            sync.mark_ready(None);
            return;
        }
    };

    logger.emit(
        Level::Info,
        log_events::REGISTERED,
        &[("bus_name", claimed_name.as_str().log_value())],
    );
    sync.mark_ready(Some(claimed_name.clone()));

    loop {
        let (next_state, next_seeked, shutting_down) = sync.wait_for_work();
        if shutting_down {
            break;
        }
        if let Some(mut state) = next_state {
            resolve_art_url(&mut state, art_resolver);
            let changed = {
                let mut guard = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
                let diff = diff_changed_properties(&guard.emitted, &state);
                guard.current = state.clone();
                if !diff.is_empty() {
                    guard.emitted = state;
                }
                diff
            };
            if !changed.is_empty() {
                let empty_invalidated: &[&str] = &[];
                if let Err(err) = conn.emit_signal(
                    None::<BusName<'_>>,
                    OBJECT_PATH,
                    PROPERTIES_IFACE,
                    "PropertiesChanged",
                    &(PLAYER_IFACE, changed, empty_invalidated),
                ) {
                    let detail = err.to_string();
                    logger.emit(
                        Level::Warn,
                        log_events::SIGNAL_FAILED,
                        &[
                            ("signal", "PropertiesChanged".log_value()),
                            ("detail", detail.as_str().log_value()),
                        ],
                    );
                }
            }
        }
        if let Some(position_ms) = next_seeked {
            let position_us = ms_to_us(position_ms);
            if let Err(err) = conn.emit_signal(
                None::<BusName<'_>>,
                OBJECT_PATH,
                PLAYER_IFACE,
                "Seeked",
                &(position_us,),
            ) {
                let detail = err.to_string();
                logger.emit(
                    Level::Warn,
                    log_events::SIGNAL_FAILED,
                    &[
                        ("signal", "Seeked".log_value()),
                        ("detail", detail.as_str().log_value()),
                    ],
                );
            }
        }
    }

    drop(conn);
    logger.emit(
        Level::Info,
        log_events::STOPPED,
        &[("bus_name", claimed_name.as_str().log_value())],
    );
}

fn connect_and_register(
    config: &MprisConfig,
    shared: &Arc<MprisShared>,
) -> Result<(Connection, String), String> {
    let conn = zbus::blocking::connection::Builder::session()
        .map_err(|err| format!("session bus builder failed: {err}"))?
        .serve_at(
            OBJECT_PATH,
            MprisRootIface {
                shared: Arc::clone(shared),
            },
        )
        .map_err(|err| format!("serve org.mpris.MediaPlayer2 failed: {err}"))?
        .serve_at(
            OBJECT_PATH,
            MprisPlayerIface {
                shared: Arc::clone(shared),
            },
        )
        .map_err(|err| format!("serve org.mpris.MediaPlayer2.Player failed: {err}"))?
        .build()
        .map_err(|err| format!("connect session bus failed: {err}"))?;

    let primary = config
        .bus_name
        .clone()
        .unwrap_or_else(|| DEFAULT_BUS_NAME.to_owned());
    let claimed = request_bus_name(&conn, &primary, config.bus_name.is_none())?;
    Ok((conn, claimed))
}

fn request_bus_name(
    conn: &Connection,
    primary: &str,
    allow_instance_fallback: bool,
) -> Result<String, String> {
    let flags = RequestNameFlags::DoNotQueue.into();
    match conn.request_name_with_flags(primary, flags) {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            Ok(primary.to_owned())
        }
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken)
            if allow_instance_fallback =>
        {
            let fallback = format!("{primary}.instance{}", std::process::id());
            match conn.request_name_with_flags(fallback.as_str(), flags) {
                Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => Ok(fallback),
                Ok(other) => Err(format!(
                    "fallback bus name '{fallback}' rejected: {other:?}"
                )),
                Err(err) => Err(format!("request fallback bus name '{fallback}': {err}")),
            }
        }
        Ok(other) => Err(format!("bus name '{primary}' unavailable: {other:?}")),
        Err(err) => Err(format!("request bus name '{primary}': {err}")),
    }
}

fn resolve_art_url(state: &mut MprisState, art_resolver: &ArtPathResolver) {
    let Some(track) = state.track.as_mut() else {
        return;
    };
    if track.art_url.is_some() {
        return;
    }
    let Some(art_id) = track.cover_art_id.as_ref() else {
        return;
    };
    if let Some(path) = art_resolver(art_id) {
        track.art_url = path_to_file_url(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::request_bus_name;
    use zbus::blocking::Connection;

    #[test]
    fn bus_name_falls_back_to_instance_pid_when_primary_taken() {
        let Ok(primary_conn) = Connection::session() else {
            return;
        };
        let Ok(second_conn) = Connection::session() else {
            return;
        };
        let base = format!(
            "org.mpris.MediaPlayer2.timbre_fallback_{}",
            std::process::id()
        );
        let first = request_bus_name(&primary_conn, &base, true).expect("claim primary");
        assert_eq!(first, base);

        let second = request_bus_name(&second_conn, &base, true).expect("claim fallback");
        assert_eq!(second, format!("{base}.instance{}", std::process::id()));
    }
}
