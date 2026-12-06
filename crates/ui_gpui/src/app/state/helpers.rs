//! Pure navigation enums, keyboard shortcut dispatch, grid virtualization row
//! math, and minimal Round 5 audio tag / duration / editorial formatters.

use timbre_client_kernel::{AlbumSort, Track};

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
    /// Fixed 320px album list paired with Album Detail stage.
    #[default]
    Split,
    /// Virtualized row-based album cover grid.
    Grid,
}

/// Filter applied to the Lumina Stage Albums gallery.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlbumFilter {
    /// Show every mirrored album.
    #[default]
    All,
    /// Show albums with fetched cover artwork.
    Artwork,
    /// Show coverless albums rendered with satin sleeves.
    Coverless,
}

impl AlbumFilter {
    /// All filter pills in display order.
    pub const ALL: [Self; 3] = [Self::All, Self::Artwork, Self::Coverless];

    /// Short display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Artwork => "Artwork",
            Self::Coverless => "Coverless",
        }
    }
}

/// Sort order applied to the virtualized `Tracks` view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrackSort {
    /// Order by newest album creation date (keeping disc and track order per album).
    #[default]
    RecentlyAdded,
    /// Alphabetize by track title using [`timbre_client_kernel::catalog_sort_key`].
    Title,
    /// Group by artist, then album, then disc and track order.
    Artist,
}

impl TrackSort {
    /// All track sort tabs in header order.
    pub const ALL: [Self; 3] = [Self::RecentlyAdded, Self::Title, Self::Artist];

    /// Display label rendered in the Tracks header tab bar.
    pub const fn label(self) -> &'static str {
        match self {
            Self::RecentlyAdded => "Recently added",
            Self::Title => "Title",
            Self::Artist => "Artist",
        }
    }
}

/// Search scope or genre filter pill selection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchFilter {
    /// Show all matching categories.
    #[default]
    All,
    /// Show matching albums first.
    Albums,
    /// Show matching tracks.
    Tracks,
    /// Filter results to a specific genre tag.
    Genre(String),
}

/// Short human label for an [`AlbumSort`] cycle pill.
pub const fn album_sort_short_label(sort: AlbumSort) -> &'static str {
    match sort {
        AlbumSort::Name => "A-Z",
        AlbumSort::Newest => "New",
        AlbumSort::Artist => "Artist",
        AlbumSort::Year => "Year",
        _ => "Sort",
    }
}

/// Advance to the next desktop album sort option (`Name -> Newest -> Artist -> Year`).
pub const fn next_album_sort(sort: AlbumSort) -> AlbumSort {
    match sort {
        AlbumSort::Name => AlbumSort::Newest,
        AlbumSort::Newest => AlbumSort::Artist,
        AlbumSort::Artist => AlbumSort::Year,
        _ => AlbumSort::Name,
    }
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

/// Format combined album runtime for editorial hero badges (`"< 1 min"`, `"28 min"`, `"2h 02m"`).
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
