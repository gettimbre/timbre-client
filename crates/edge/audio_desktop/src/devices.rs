//! Desktop audio output device enumeration and stream-format selection.
//!
//! Device enumeration executes on a short-lived non-UI OS thread so calling
//! [`list_output_devices`] from a Windows GPUI STA UI thread never collides
//! with WASAPI COM initialization (`RPC_E_CHANGED_MODE`).

use std::str::FromStr;
use std::thread;

use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{
    Device, DeviceId, Host, SAMPLE_RATE_48K, SAMPLE_RATE_CD, SampleFormat, SupportedStreamConfig,
};
use timbre_client_kernel::{Fallible, Level, LogValue, Logger};

use crate::events::{emit, failures, log_events};

/// Serializable descriptor for an available desktop audio output device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    /// Stable serialized `cpal::DeviceId` string (`"<host>:<id>"`).
    pub id: String,
    /// Human-readable device display name.
    pub name: String,
    /// Whether this device is currently the OS default output device.
    pub is_default: bool,
    /// Device default output sample rate in Hz.
    pub default_sample_rate: u32,
}

/// Enumerate all available desktop audio output devices on a dedicated non-UI OS thread.
///
/// # Errors
/// Returns `audio_desktop.enumerate_failed` when the host audio subsystem cannot
/// be queried or the helper thread cannot spawn.
pub fn list_output_devices() -> Fallible<Vec<AudioDeviceInfo>> {
    let handle = thread::Builder::new()
        .name("timbre-audio-enum".to_owned())
        .spawn(enumerate_on_current_thread)
        .map_err(|e| failures::enumerate_failed(format!("spawn audio enum thread: {e}")))?;

    handle
        .join()
        .map_err(|_| failures::enumerate_failed("audio enum thread panicked"))?
}

fn enumerate_on_current_thread() -> Fallible<Vec<AudioDeviceInfo>> {
    let host = cpal::default_host();
    let default_id = host
        .default_output_device()
        .and_then(|dev| dev.id().ok())
        .map(|id| id.to_string());

    let devices = host
        .output_devices()
        .map_err(|e| failures::enumerate_failed(format!("cpal output_devices: {e}")))?;

    let mut result = Vec::new();
    for dev in devices {
        if let Some(info) = describe_device(&dev, default_id.as_deref()) {
            result.push(info);
        }
    }
    Ok(result)
}

pub(crate) fn describe_device(dev: &Device, default_id: Option<&str>) -> Option<AudioDeviceInfo> {
    let id = dev.id().ok()?.to_string();
    let name = dev
        .description()
        .map_or_else(|_| dev.to_string(), |desc| desc.name().to_owned());
    let default_sample_rate = dev
        .default_output_config()
        .map_or(SAMPLE_RATE_48K, |cfg| cfg.sample_rate());
    let is_default = default_id.is_some_and(|def| def == id);
    Some(AudioDeviceInfo {
        id,
        name,
        is_default,
        default_sample_rate,
    })
}

pub(crate) struct SelectedDevice {
    pub(crate) device: Device,
    pub(crate) info: AudioDeviceInfo,
    pub(crate) config: SupportedStreamConfig,
    pub(crate) fell_back_to_default: bool,
}

/// Open `preferred_device_id` when available.
///
/// When `allow_default_fallback` is `true` (initial startup), a missing saved
/// device logs `audio_desktop.device_fallback` and falls back to the OS default
/// output device. When `false` (explicit live `switch_device`), a missing target
/// returns `audio_desktop.no_output_device` without silently switching speakers.
pub(crate) fn select_output_device(
    host: &Host,
    preferred_device_id: Option<&str>,
    allow_default_fallback: bool,
    logger: &dyn Logger,
) -> Fallible<SelectedDevice> {
    let default_device = host.default_output_device();
    let default_id = default_device
        .as_ref()
        .and_then(|dev| dev.id().ok())
        .map(|id| id.to_string());

    let mut fell_back = false;
    let chosen = if let Some(wanted) = preferred_device_id.filter(|s| !s.is_empty()) {
        if let Some(found) = find_device_by_id(host, wanted) {
            found
        } else if allow_default_fallback {
            fell_back = true;
            emit(
                logger,
                Level::Warn,
                log_events::DEVICE_FALLBACK,
                &[("requested_device", wanted.log_value())],
            );
            default_device.ok_or_else(|| {
                failures::no_output_device(format!(
                    "preferred device '{wanted}' unavailable and no OS default device exists"
                ))
            })?
        } else {
            return Err(failures::no_output_device(format!(
                "requested audio output device '{wanted}' is unavailable"
            )));
        }
    } else {
        default_device.ok_or_else(|| {
            failures::no_output_device("host reported no default audio output device")
        })?
    };

    let config = choose_stream_config(&chosen)?;
    let info = describe_device(&chosen, default_id.as_deref()).unwrap_or_else(|| AudioDeviceInfo {
        id: String::from("default"),
        name: chosen.to_string(),
        is_default: true,
        default_sample_rate: config.sample_rate(),
    });

    Ok(SelectedDevice {
        device: chosen,
        info,
        config,
        fell_back_to_default: fell_back,
    })
}

fn find_device_by_id(host: &Host, wanted: &str) -> Option<Device> {
    if let Ok(parsed) = DeviceId::from_str(wanted)
        && let Some(dev) = host.device_by_id(&parsed)
        && dev.supports_output()
    {
        return Some(dev);
    }
    let devices = host.output_devices().ok()?;
    devices
        .into_iter()
        .find(|dev| dev.id().is_ok_and(|id| id.to_string() == wanted))
}

fn choose_stream_config(device: &Device) -> Fallible<SupportedStreamConfig> {
    if let Ok(default_cfg) = device.default_output_config()
        && is_supported_format(default_cfg.sample_format())
    {
        return Ok(default_cfg);
    }

    let ranges = device
        .supported_output_configs()
        .map_err(|e| failures::unsupported_format(format!("query output configs: {e}")))?;

    let mut best: Option<(u8, u8, SupportedStreamConfig)> = None;
    for range in ranges {
        let fmt_rank = match range.sample_format() {
            SampleFormat::F32 => 3,
            SampleFormat::I16 => 2,
            SampleFormat::U16 => 1,
            _ => continue,
        };
        let ch_rank = match range.channels() {
            2 => 3,
            1 => 2,
            c if c > 2 => 1,
            _ => continue,
        };
        let cfg = range
            .try_with_sample_rate(SAMPLE_RATE_48K)
            .or_else(|| range.try_with_sample_rate(SAMPLE_RATE_CD))
            .unwrap_or_else(|| range.with_max_sample_rate());

        let replace = best
            .as_ref()
            .is_none_or(|(bf, bc, _)| (ch_rank, fmt_rank) > (*bc, *bf));
        if replace {
            best = Some((fmt_rank, ch_rank, cfg));
        }
    }

    best.map(|(_, _, cfg)| cfg).ok_or_else(|| {
        failures::unsupported_format("device supports none of f32, i16, or u16 output formats")
    })
}

const fn is_supported_format(format: SampleFormat) -> bool {
    matches!(
        format,
        SampleFormat::F32 | SampleFormat::I16 | SampleFormat::U16
    )
}
