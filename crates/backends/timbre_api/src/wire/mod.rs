//! Wire DTO structs matching Timbre server's `/api/v1` JSON contracts.

pub(crate) mod activity;
pub(crate) mod browse;
pub(crate) mod catalog;
pub(crate) mod federation;
pub(crate) mod federation_meta;
pub(crate) mod mixes;
pub(crate) mod provider_setup;
pub(crate) mod sync;
pub(crate) mod unified_search;
pub(crate) mod updates;

use crate::events::invalid_response;
use serde::{Deserialize, Serialize};
use timbre_client_kernel::{
    AuthMe, AuthMode, Capabilities, ClientMediaCaps, DeviceInfo, Fallible, LogoutOutcome, Page,
    ScanStatus, StreamDecision, StreamProfile, StreamSource, TranscodeCodec, TranscodeTarget,
};

#[derive(Deserialize)]
pub(crate) struct PageWire<T> {
    pub(crate) items: Vec<T>,
    pub(crate) offset: usize,
    pub(crate) limit: usize,
    pub(crate) has_more: bool,
    #[serde(default)]
    pub(crate) next_cursor: Option<String>,
}

pub(crate) fn convert_page<T, U>(
    wire: PageWire<T>,
    mut map: impl FnMut(T) -> Fallible<U>,
) -> Fallible<Page<U>> {
    let mut items = Vec::with_capacity(wire.items.len());
    for item in wire.items {
        items.push(map(item)?);
    }
    Ok(Page {
        items,
        offset: wire.offset,
        limit: wire.limit,
        has_more: wire.has_more,
        next_cursor: wire.next_cursor,
    })
}

#[derive(Deserialize)]
pub(crate) struct CapabilitiesWire {
    pub(crate) protocol: String,
    pub(crate) server_version: String,
    pub(crate) auth_modes: Vec<String>,
    pub(crate) modules: Vec<String>,
    pub(crate) transcode_codecs: Vec<String>,
    pub(crate) max_page_limit: usize,
}

impl CapabilitiesWire {
    pub(crate) fn into_domain(self) -> Capabilities {
        let auth_modes = self
            .auth_modes
            .into_iter()
            .filter_map(|raw| match raw.as_str() {
                "api_key" => Some(AuthMode::ApiKey),
                "bearer" => Some(AuthMode::Bearer),
                "forwarded" => Some(AuthMode::Forwarded),
                _ => None,
            })
            .collect();
        let transcode_codecs = self
            .transcode_codecs
            .iter()
            .filter_map(|raw| TranscodeCodec::parse(raw))
            .collect();
        Capabilities {
            protocol: self.protocol,
            server_version: self.server_version,
            auth_modes,
            modules: self.modules,
            transcode_codecs,
            max_page_limit: self.max_page_limit,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct StreamProfileWire {
    pub(crate) max_bitrate_kbps: Option<u32>,
    pub(crate) format: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct DeviceWire {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) key_prefix: String,
    pub(crate) created_at_ms: u64,
    pub(crate) last_used_at_ms: Option<u64>,
    pub(crate) expires_at_ms: Option<u64>,
    pub(crate) stream_profile: StreamProfileWire,
}

#[derive(Deserialize)]
pub(crate) struct MeWire {
    pub(crate) user: String,
    pub(crate) permissions: Vec<String>,
    pub(crate) device: Option<DeviceWire>,
    pub(crate) can_revoke_device: bool,
}

impl MeWire {
    pub(crate) fn into_domain(self) -> AuthMe {
        AuthMe {
            user: self.user,
            permissions: self.permissions,
            device: self.device.map(|d| DeviceInfo {
                id: d.id,
                label: d.label,
                key_prefix: d.key_prefix,
                created_at_ms: d.created_at_ms,
                last_used_at_ms: d.last_used_at_ms,
                expires_at_ms: d.expires_at_ms,
                stream_profile: StreamProfile {
                    max_bitrate_kbps: d.stream_profile.max_bitrate_kbps,
                    format: d.stream_profile.format,
                },
            }),
            can_revoke_device: self.can_revoke_device,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct LogoutWire {
    pub(crate) revoked: bool,
    pub(crate) device_id: Option<String>,
}

impl From<LogoutWire> for LogoutOutcome {
    fn from(wire: LogoutWire) -> Self {
        Self {
            revoked: wire.revoked,
            device_id: wire.device_id,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct ScanRequestWire {
    pub(crate) full: bool,
}

#[derive(Deserialize)]
pub(crate) struct ScanStatusWire {
    pub(crate) scanning: bool,
    pub(crate) tracks: u64,
    pub(crate) folders: u64,
    pub(crate) tag_reads: u64,
    pub(crate) unreadable: u64,
    pub(crate) finished_at_ms: Option<u64>,
}

impl From<ScanStatusWire> for ScanStatus {
    fn from(wire: ScanStatusWire) -> Self {
        Self {
            scanning: wire.scanning,
            tracks: wire.tracks,
            folders: wire.folders,
            tag_reads: wire.tag_reads,
            unreadable: wire.unreadable,
            finished_at_ms: wire.finished_at_ms,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct StreamDecisionRequestWire<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) direct_play_codecs: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) transcode_targets: Option<Vec<&'static str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) max_bitrate_kbps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) max_channels: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) max_sample_rate: Option<u32>,
}

impl<'a> StreamDecisionRequestWire<'a> {
    pub(crate) fn from_caps(caps: &'a ClientMediaCaps) -> Self {
        Self {
            direct_play_codecs: (!caps.direct_play_codecs.is_empty())
                .then_some(caps.direct_play_codecs.as_slice()),
            transcode_targets: (!caps.transcode_targets.is_empty())
                .then(|| caps.transcode_targets.iter().map(|c| c.as_str()).collect()),
            max_bitrate_kbps: caps.max_bitrate_kbps,
            max_channels: caps.max_channels,
            max_sample_rate: caps.max_sample_rate,
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct StreamSourceWire {
    pub(crate) container: String,
    pub(crate) codec: String,
    pub(crate) bitrate_kbps: Option<u32>,
    pub(crate) sample_rate: Option<u32>,
    pub(crate) channels: Option<u8>,
    pub(crate) bit_depth: Option<u8>,
    pub(crate) duration_ms: u64,
    pub(crate) size: u64,
}

#[derive(Deserialize)]
pub(crate) struct TranscodeTargetWire {
    pub(crate) codec: String,
    pub(crate) container: String,
    pub(crate) bitrate_kbps: u32,
    pub(crate) sample_rate: u32,
    pub(crate) channels: u8,
}

#[derive(Deserialize)]
pub(crate) struct StreamDecisionWire {
    pub(crate) mode: String,
    pub(crate) target: Option<TranscodeTargetWire>,
    pub(crate) reason: Option<String>,
    pub(crate) source: StreamSourceWire,
}

impl StreamDecisionWire {
    pub(crate) fn into_domain(self) -> Fallible<StreamDecision> {
        let source = StreamSource {
            container: self.source.container,
            codec: self.source.codec,
            bitrate_kbps: self.source.bitrate_kbps,
            sample_rate: self.source.sample_rate,
            channels: self.source.channels,
            bit_depth: self.source.bit_depth,
            duration_ms: self.source.duration_ms,
            size: self.source.size,
        };
        match self.mode.as_str() {
            "direct" => Ok(StreamDecision::Direct { source }),
            "transcode" => {
                let target = self
                    .target
                    .ok_or_else(|| invalid_response("transcode decision missing target"))?;
                let codec = TranscodeCodec::parse(&target.codec).ok_or_else(|| {
                    invalid_response(format!("unknown transcode codec {}", target.codec))
                })?;
                Ok(StreamDecision::Transcode {
                    target: TranscodeTarget {
                        codec,
                        container: target.container,
                        bitrate_kbps: target.bitrate_kbps,
                        sample_rate: target.sample_rate,
                        channels: target.channels,
                    },
                    reason: self.reason,
                    source,
                })
            }
            other => Err(invalid_response(format!(
                "unknown stream decision mode {other}"
            ))),
        }
    }
}
