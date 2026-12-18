//! Pure navigation enums (`Route`, `NavSection`), filter/sort enums, and
//! keyboard shortcut dispatch.

use super::remote::RemotePage;
use crate::app::physical_key::is_us_key;
use timbre_client_kernel::AlbumId;

/// Left sidebar navigation sections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NavSection {
    /// Native provider stations and generated mixes ("Radio & Mixes").
    Home,
    /// Dedicated instant local search (`Ctrl/Cmd+K`).
    Search,
    /// Albums cover gallery and album detail browser.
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
    /// External provider sources (shown conditionally when configured on server).
    Sources,
}

impl NavSection {
    /// Primary library sidebar items in display order (excludes Search trigger and conditional Home/Sources).
    pub const SIDEBAR: [Self; 6] = [
        Self::Albums,
        Self::Tracks,
        Self::Artists,
        Self::Folders,
        Self::Favorites,
        Self::Playlists,
    ];

    /// Display label rendered in the left sidebar.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Search => "Search",
            Self::Albums => "Albums",
            Self::Artists => "Artists",
            Self::Tracks => "Tracks",
            Self::Folders => "Folders",
            Self::Favorites => "Favorites",
            Self::Playlists => "Playlists",
            Self::Sources => "Sources",
        }
    }

    /// 0-based row index inside the primary sidebar list when Home is shown.
    pub const fn sidebar_index(self) -> Option<usize> {
        self.sidebar_index_with_home(true)
    }

    /// 0-based row index inside the primary sidebar list accounting for whether
    /// the conditional `Home` row is mounted at index 0.
    pub const fn sidebar_index_with_home(self, show_home: bool) -> Option<usize> {
        let offset = if show_home { 1 } else { 0 };
        match self {
            Self::Home if show_home => Some(0),
            Self::Home | Self::Search => None,
            Self::Albums => Some(offset),
            Self::Tracks => Some(offset + 1),
            Self::Artists => Some(offset + 2),
            Self::Folders => Some(offset + 3),
            Self::Favorites => Some(offset + 4),
            Self::Playlists => Some(offset + 5),
            Self::Sources => Some(offset + 6),
        }
    }
}

/// Single authoritative navigation route for the main content stage.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    /// Home ("Radio & Mixes") feed of provider stations and generated playlists.
    Home,
    /// Albums cover gallery (`detail: None`) or drilled-in Album Detail (`detail: Some(id)`).
    Albums {
        /// Selected album id when viewing Album Detail.
        detail: Option<AlbumId>,
    },
    /// Virtualized Tracks table.
    Tracks,
    /// Artists list + detail stage.
    Artists,
    /// Multi-library root folders browser.
    Folders,
    /// Starred albums and tracks.
    Favorites,
    /// User playlists list + detail stage.
    Playlists,
    /// External provider connections and remote collections browser.
    Sources,
    /// Dedicated local instant search (`Ctrl/Cmd+K`).
    Search,
    /// Provider album, artist, or related page.
    Remote(RemotePage),
}

impl Default for Route {
    fn default() -> Self {
        Self::Albums { detail: None }
    }
}

impl Route {
    /// Construct the top-level route for `section`.
    pub const fn from_section(section: NavSection) -> Self {
        match section {
            NavSection::Home => Self::Home,
            NavSection::Albums => Self::Albums { detail: None },
            NavSection::Tracks => Self::Tracks,
            NavSection::Artists => Self::Artists,
            NavSection::Folders => Self::Folders,
            NavSection::Favorites => Self::Favorites,
            NavSection::Playlists => Self::Playlists,
            NavSection::Sources => Self::Sources,
            NavSection::Search => Self::Search,
        }
    }

    /// Return the sidebar [`NavSection`] highlighted for this route.
    pub const fn section(&self) -> NavSection {
        match self {
            Self::Home => NavSection::Home,
            Self::Albums { .. } => NavSection::Albums,
            Self::Tracks => NavSection::Tracks,
            Self::Artists => NavSection::Artists,
            Self::Folders => NavSection::Folders,
            Self::Favorites => NavSection::Favorites,
            Self::Playlists => NavSection::Playlists,
            Self::Sources | Self::Remote(_) => NavSection::Sources,
            Self::Search => NavSection::Search,
        }
    }

    /// Return the drilled-in album id when viewing Album Detail.
    pub fn detail_album(&self) -> Option<&AlbumId> {
        match self {
            Self::Albums { detail } => detail.as_ref(),
            _ => None,
        }
    }

    /// `true` when viewing an Album Detail page.
    pub const fn is_album_detail(&self) -> bool {
        matches!(self, Self::Albums { detail: Some(_) })
    }

    /// `true` for drill-in pages that slide in like Album Detail.
    pub const fn is_detail_page(&self) -> bool {
        matches!(self, Self::Albums { detail: Some(_) } | Self::Remote(_))
    }

    /// Remote page shown on the stage, if any.
    pub const fn remote_page(&self) -> Option<&RemotePage> {
        match self {
            Self::Remote(page) => Some(page),
            _ => None,
        }
    }
}

/// Filter applied to the Albums cover gallery.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlbumFilter {
    /// Show every mirrored album.
    #[default]
    All,
    /// Show albums with fetched cover artwork.
    Artwork,
    /// Show coverless albums rendered with understated placeholders.
    Coverless,
}

impl AlbumFilter {
    /// All filter tabs in display order.
    pub const ALL: [Self; 3] = [Self::All, Self::Artwork, Self::Coverless];

    /// Short display label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Artwork => "Artwork",
            Self::Coverless => "No artwork",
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

/// Search scope or genre filter tab selection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchFilter {
    /// Show all matching categories.
    #[default]
    All,
    /// Show matching albums only.
    Albums,
    /// Show matching tracks only.
    Tracks,
    /// Filter results to a specific genre tag.
    Genre(String),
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
    /// Toggle left navigation sidebar (`Ctrl+B`).
    ToggleSidebar,
    /// Toggle Settings popover (`Ctrl+,`).
    ToggleSettings,
    /// Skip to previous track (`Ctrl+Left`).
    PrevTrack,
    /// Skip to next track (`Ctrl+Right`).
    NextTrack,
    /// Raise volume by 5% (`Ctrl+Up`).
    VolumeUp,
    /// Lower volume by 5% (`Ctrl+Down`).
    VolumeDown,
    /// Toggle mute (`M`).
    ToggleMute,
    /// Toggle favorite on the active track (`L`).
    ToggleLike,
    /// Seek backward 5 seconds (`Left`).
    SeekBackward,
    /// Seek forward 5 seconds (`Right`).
    SeekForward,
    /// Enlarge the interface (`Ctrl++`).
    ScaleUp,
    /// Shrink the interface (`Ctrl+-`).
    ScaleDown,
    /// Return to 100% interface scale (`Ctrl+0`).
    ScaleReset,
    /// Close active overlay, modal, popover, or go back (`Escape`).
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
    if ctrl_or_cmd {
        if is_us_key(key, 'k') {
            return Some(ShortcutAction::OpenSearch);
        }
        if is_us_key(key, 'b') {
            return Some(ShortcutAction::ToggleSidebar);
        }
        if is_us_key(key, ',') {
            return Some(ShortcutAction::ToggleSettings);
        }
        match key {
            "+" | "=" | "add" => return Some(ShortcutAction::ScaleUp),
            "-" | "_" | "subtract" => return Some(ShortcutAction::ScaleDown),
            "0" | ")" => return Some(ShortcutAction::ScaleReset),
            _ => {}
        }
        if !input_focused {
            return match key {
                "left" => Some(ShortcutAction::PrevTrack),
                "right" => Some(ShortcutAction::NextTrack),
                "up" => Some(ShortcutAction::VolumeUp),
                "down" => Some(ShortcutAction::VolumeDown),
                _ => None,
            };
        }
        return None;
    }
    if input_focused {
        return None;
    }
    match key {
        "space" => Some(ShortcutAction::TogglePlay),
        "left" => Some(ShortcutAction::SeekBackward),
        "right" => Some(ShortcutAction::SeekForward),
        k if is_us_key(k, 'f') => Some(ShortcutAction::ToggleExpand),
        k if is_us_key(k, 'm') => Some(ShortcutAction::ToggleMute),
        k if is_us_key(k, 'l') => Some(ShortcutAction::ToggleLike),
        _ => None,
    }
}
