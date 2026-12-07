//! Pure editorial audio tag, count, duration, runtime, and fingerprint formatters.

use timbre_client_kernel::Track;

/// Format milliseconds as `m:ss` (or `h:mm:ss` for tracks >= 1 hour).
pub fn format_duration_ms(ms: u64) -> String {
    let total_secs = ms / 1_000;
    let hours = total_secs / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

/// Format an integer with comma thousands separators (`36221` -> `"36,221"`).
pub fn format_count(n: usize) -> String {
    let raw = n.to_string();
    let len = raw.len();
    if len <= 3 {
        return raw;
    }
    let mut out = String::with_capacity(len + (len - 1) / 3);
    for (idx, ch) in raw.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Format song count with singular/plural grammar (`"1 song"`, `"36,221 songs"`).
pub fn format_track_count(count: usize) -> String {
    if count == 1 {
        "1 song".to_owned()
    } else {
        format!("{} songs", format_count(count))
    }
}

/// Format album count with singular/plural grammar (`"1 album"`, `"4,381 albums"`).
pub fn format_album_count(count: usize) -> String {
    if count == 1 {
        "1 album".to_owned()
    } else {
        format!("{} albums", format_count(count))
    }
}

/// Format combined album runtime (`"< 1 min"`, `"28 min"`, `"2h 02m"`).
pub fn format_album_runtime(ms: u64) -> String {
    let total_mins = ms / 60_000;
    if total_mins == 0 {
        "< 1 min".to_owned()
    } else if total_mins < 60 {
        format!("{total_mins} min")
    } else {
        let hours = total_mins / 60;
        let mins = total_mins % 60;
        format!("{hours}h {mins:02}m")
    }
}

/// Join non-empty metadata segments with middle-dot separators, omitting blanks.
pub fn join_meta_parts(parts: &[&str]) -> String {
    let mut out = String::new();
    for part in parts {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str("  \u{00b7}  ");
        }
        out.push_str(trimmed);
    }
    out
}

/// Format a minimal audiophile signal tag (e.g. `FLAC 24/48`, `OPUS 160`).
pub fn format_audio_tag(track: &Track, fallback_opus: bool) -> Option<String> {
    if fallback_opus {
        return Some("OPUS 160".to_owned());
    }
    let codec = track
        .codec
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&track.suffix)
        .to_ascii_uppercase();
    if codec.is_empty() {
        return None;
    }
    match (track.bit_depth, track.sample_rate) {
        (Some(bits), Some(rate)) if rate >= 1_000 => {
            if rate % 1_000 == 0 {
                Some(format!("{codec} {bits}/{}", rate / 1_000))
            } else {
                let khz_tenths = rate / 100;
                Some(format!(
                    "{codec} {bits}/{}.{}",
                    khz_tenths / 10,
                    khz_tenths % 10
                ))
            }
        }
        (_, Some(rate)) if rate >= 1_000 && matches!(codec.as_str(), "FLAC" | "ALAC" | "PCM") => {
            Some(format!("{codec} 16/{}", rate / 1_000))
        }
        _ => match track.bitrate_kbps {
            Some(kbps) if kbps > 0 => Some(format!("{codec} {kbps}")),
            _ => Some(codec),
        },
    }
}

/// Format an audiophile signal tag with explicit `kbps` units for lossy codecs
/// (e.g. `MP3 233 kbps`, `FLAC 24/48`).
pub fn format_album_footer_audio(track: &Track, fallback_opus: bool) -> Option<String> {
    if fallback_opus {
        return Some("OPUS 160 kbps".to_owned());
    }
    let base = format_audio_tag(track, false)?;
    if track.bit_depth.is_none()
        && !matches!(
            track
                .codec
                .as_deref()
                .unwrap_or(&track.suffix)
                .to_ascii_uppercase()
                .as_str(),
            "FLAC" | "ALAC" | "PCM"
        )
        && track.bitrate_kbps.is_some_and(|k| k > 0)
    {
        Some(format!("{base} kbps"))
    } else {
        Some(base)
    }
}

/// Format a 64-char SHA-256 hex digest with colon pairs for the TLS trust prompt.
pub fn format_fingerprint_hex(hex: &str) -> String {
    let clean: String = hex
        .chars()
        .filter(char::is_ascii_hexdigit)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let mut out = String::with_capacity(clean.len() + clean.len() / 2);
    for (idx, ch) in clean.chars().enumerate() {
        if idx > 0 && idx % 2 == 0 {
            out.push(':');
        }
        out.push(ch);
    }
    out
}
