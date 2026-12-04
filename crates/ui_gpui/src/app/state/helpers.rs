//! Pure navigation enums, keyboard shortcut dispatch, grid virtualization row
//! math, and minimal Round 5 audio tag / duration / fingerprint formatters.

use timbre_client_kernel::Track;

/// Left sidebar navigation sections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NavSection {
    /// Dedicated instant local search (`Ctrl/Cmd+K`).
    Search,
    /// Albums split/grid browser.
    #[default]
    Albums,
    /// Artists browser and detail.
    Artists,
    /// All mirrored tracks list.
    Tracks,
    /// Multi-library root folder browser.
    Folders,
    /// Starred albums and tracks.
    Favorites,
    /// User playlists.
    Playlists,
}

impl NavSection {
    /// All sidebar navigation items in Round 5 order.
    pub const ALL: [Self; 7] = [
        Self::Search,
        Self::Albums,
        Self::Artists,
        Self::Tracks,
        Self::Folders,
        Self::Favorites,
        Self::Playlists,
    ];

    /// Display label rendered in the left sidebar.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Search => "Search",
            Self::Albums => "Albums",
            Self::Artists => "Artists",
            Self::Tracks => "Tracks",
            Self::Folders => "Folders",
            Self::Favorites => "Favorites",
            Self::Playlists => "Playlists",
        }
    }
}

/// Album workspace presentation mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlbumLayoutMode {
    /// Fixed 332px album list paired with Album Detail stage.
    #[default]
    Split,
    /// Virtualized row-based album cover grid.
    Grid,
}

/// Global keyboard shortcut action resolved from a keydown event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutAction {
    /// Toggle play/pause (`Space`).
    TogglePlay,
    /// Focus Search view (`Ctrl+K` / `Cmd+K`).
    OpenSearch,
    /// Toggle full-viewport Expand lyrics/cover overlay (`F`).
    ToggleExpand,
    /// Seek backward 5 seconds (`Left`).
    SeekBackward,
    /// Seek forward 5 seconds (`Right`).
    SeekForward,
    /// Close active overlay, modal, or popover (`Escape`).
    Escape,
}

/// Resolve a global desktop shortcut, strictly ignoring single-key bindings
/// while any text input holds keyboard focus.
pub fn resolve_shortcut(
    key: &str,
    ctrl_or_cmd: bool,
    input_focused: bool,
) -> Option<ShortcutAction> {
    if key == "escape" {
        return Some(ShortcutAction::Escape);
    }
    if ctrl_or_cmd && key.eq_ignore_ascii_case("k") {
        return Some(ShortcutAction::OpenSearch);
    }
    if input_focused || ctrl_or_cmd {
        return None;
    }
    match key {
        "space" => Some(ShortcutAction::TogglePlay),
        "f" | "F" => Some(ShortcutAction::ToggleExpand),
        "left" => Some(ShortcutAction::SeekBackward),
        "right" => Some(ShortcutAction::SeekForward),
        _ => None,
    }
}

/// Minimum pixel width allocated per album card in Grid view.
pub const ALBUM_GRID_CARD_MIN_W: f32 = 188.0;

/// Compute the number of album grid columns fitting inside `available_width_px`.
pub fn grid_column_count(available_width_px: f32) -> usize {
    if !available_width_px.is_finite() || available_width_px <= ALBUM_GRID_CARD_MIN_W {
        return 1;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "positive finite ratio clamped to 1..=12 grid columns"
    )]
    let cols = ((available_width_px / ALBUM_GRID_CARD_MIN_W).floor() as usize).clamp(1, 12);
    cols
}

/// Compute the number of virtualized `uniform_list` rows needed for `item_count` cards.
pub const fn grid_row_count(item_count: usize, cols: usize) -> usize {
    let safe_cols = if cols == 0 { 1 } else { cols };
    item_count.div_ceil(safe_cols)
}

/// Compute the inclusive-start / exclusive-end item index range for virtualized `row_idx`.
pub fn grid_row_slice(row_idx: usize, cols: usize, item_count: usize) -> (usize, usize) {
    let safe_cols = cols.max(1);
    let start = row_idx.saturating_mul(safe_cols).min(item_count);
    let end = start.saturating_add(safe_cols).min(item_count);
    (start, end)
}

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

/// Format a minimal Round 5 audiophile signal tag (e.g. `FLAC 24/48`, `OPUS 160`).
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
