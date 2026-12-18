//! Pure formatters for provider metadata: exact release dates, release type
//! badges, preview notes, stream quality, loudness, and the detail facts line.

use super::format::{format_duration_ms, join_meta_parts};
use timbre_client_kernel::{EntityMetadata, Loudness};

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// `2021-06-04` -> `4 June 2021`, `2021-06` -> `June 2021`, `2021` -> `2021`;
/// anything else is shown as sent.
pub fn format_release_date(raw: &str) -> String {
    let mut parts = raw.trim().split('-');
    let year = parts
        .next()
        .filter(|y| y.len() == 4 && y.parse::<u32>().is_ok());
    let month = parts
        .next()
        .and_then(|m| m.parse::<usize>().ok())
        .and_then(|m| m.checked_sub(1))
        .and_then(|m| MONTHS.get(m));
    let day = parts.next().and_then(|d| d.parse::<u32>().ok());
    match (year, month, day, parts.next()) {
        (Some(y), Some(m), Some(d), None) if (1..=31).contains(&d) => format!("{d} {m} {y}"),
        (Some(y), Some(m), None, None) => format!("{m} {y}"),
        (Some(y), None, None, None) => y.to_owned(),
        _ => raw.trim().to_owned(),
    }
}

/// Short release type badge from a provider `album_type`.
pub fn release_type_badge(album_type: Option<&str>) -> Option<&'static str> {
    let kind = album_type?.trim().to_ascii_lowercase();
    match kind.as_str() {
        "album" | "lp" => Some("LP"),
        "ep" => Some("EP"),
        "single" => Some("Single"),
        "compilation" => Some("Compilation"),
        _ => None,
    }
}

/// Longest clip a provider serves as a preview when the full length is unknown.
const MAX_PREVIEW_MS: u64 = 90_000;

/// Whether audio of `playable_ms` is a preview of the item described by `meta`.
pub fn plays_preview(meta: &EntityMetadata, playable_ms: u64, other_source: bool) -> bool {
    let Some(preview) = meta.preview.filter(|p| p.is_preview) else {
        return false;
    };
    !other_source
        && preview
            .full_duration_ms
            .map_or(playable_ms <= MAX_PREVIEW_MS, |full| {
                playable_ms.saturating_add(2_000) < full
            })
}

/// `30s preview of 3:34` for preview-only tracks; `playable_ms` is the preview length.
pub fn format_preview_note(meta: &EntityMetadata, playable_ms: u64) -> Option<String> {
    let preview = meta.preview.filter(|p| p.is_preview)?;
    let head = if playable_ms == 0 {
        "Preview".to_owned()
    } else if playable_ms < 60_000 {
        format!("{}s preview", playable_ms.div_ceil(1_000))
    } else {
        format!("{} preview", format_duration_ms(playable_ms))
    };
    Some(match preview.full_duration_ms {
        Some(full) if full > playable_ms => format!("{head} of {}", format_duration_ms(full)),
        _ => head,
    })
}

fn format_khz(rate_hz: u32) -> String {
    if rate_hz.is_multiple_of(1_000) {
        format!("{}", rate_hz / 1_000)
    } else {
        let tenths = rate_hz / 100;
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

/// Best format the provider serves, such as `Lossless`, `FLAC 24/96` (joined
/// with a middle dot) or `AAC 256 kbps`.
pub fn format_stream_quality(meta: &EntityMetadata) -> Option<String> {
    let best = meta.best_format()?;
    let codec = best.codec.trim().to_ascii_uppercase();
    if codec.is_empty() {
        return None;
    }
    if best.lossless == Some(true) {
        let detail = match (best.bit_depth, best.sample_rate_hz) {
            (Some(bits), Some(rate)) if rate >= 1_000 => {
                format!("{codec} {bits}/{}", format_khz(rate))
            }
            (None, Some(rate)) if rate >= 1_000 => format!("{codec} {} kHz", format_khz(rate)),
            _ => codec,
        };
        return Some(join_meta_parts(&["Lossless", &detail]));
    }
    Some(match best.bitrate_kbps {
        Some(kbps) if kbps > 0 => format!("{codec} {kbps} kbps"),
        _ => codec,
    })
}

/// Integrated loudness, falling back to the ReplayGain adjustment.
pub fn format_loudness(loudness: &Loudness) -> Option<String> {
    if let Some(lufs) = loudness.lufs.filter(|v| v.is_finite()) {
        return Some(format!("{lufs:.1} LUFS"));
    }
    loudness
        .replay_gain_db
        .filter(|v| v.is_finite())
        .map(|db| format!("ReplayGain {db:+.1} dB"))
}

/// Facts line for a remote track: exact date, label, key, tempo, loudness.
pub fn format_detail_facts(meta: &EntityMetadata) -> String {
    let date = meta
        .release_date
        .as_deref()
        .map_or_default(format_release_date);
    let label = meta.label.clone().unwrap_or_default();
    let key = meta.musical_key.clone().unwrap_or_default();
    let bpm = meta.bpm.map_or_default(|b| format!("{b} BPM"));
    let loud = meta
        .loudness
        .as_ref()
        .and_then(format_loudness)
        .unwrap_or_default();
    join_meta_parts(&[&date, &label, &key, &bpm, &loud])
}

/// Quality and preview line, then the facts line, for remote track metadata.
pub fn remote_track_detail_lines(meta: &EntityMetadata, playable_ms: u64) -> Vec<String> {
    let quality = format_stream_quality(meta).unwrap_or_default();
    let preview = format_preview_note(meta, playable_ms).unwrap_or_default();
    [
        join_meta_parts(&[&preview, &quality]),
        format_detail_facts(meta),
    ]
    .into_iter()
    .filter(|l| !l.is_empty())
    .collect()
}

/// Keeps both ends of opaque account ids, which differ at either end.
pub fn shorten_middle(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    let head = max_chars / 2;
    let tail = max_chars - head - 1;
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(count - tail).collect();
    format!("{start}\u{2026}{end}")
}
