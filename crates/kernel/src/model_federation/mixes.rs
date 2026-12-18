//! Native provider mixes and personal station feed models (`GET /api/v1/mixes`).

use super::ProviderItem;

/// Whether a feed entry starts a station or opens a generated playlist.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MixKind {
    /// Personal or algorithmic station started via `POST .../station`.
    Station,
    /// Generated playlist read via `GET .../collections/{id}/items`.
    Playlist,
}

impl MixKind {
    /// Lowercase wire identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Station => "station",
            Self::Playlist => "playlist",
        }
    }

    /// Parse a wire `mix` label; unknown labels return `None` so callers drop them.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "station" => Some(Self::Station),
            "playlist" => Some(Self::Playlist),
            _ => None,
        }
    }
}

/// One station or generated playlist in a provider mix section.
#[derive(Clone, Debug, PartialEq)]
pub struct Mix {
    /// Entry kind determining whether clicking starts a station or opens a playlist.
    pub kind: MixKind,
    /// Provider item describing the station or playlist.
    pub item: ProviderItem,
}

/// Health outcome for one provider section in `GET /api/v1/mixes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MixSectionState {
    /// Provider returned its feed cleanly.
    Ok,
    /// Provider timed out before finishing.
    TimedOut,
    /// Provider failed or returned an unrecognized state label.
    Failed,
    /// Provider was skipped (for example unlinked or starting).
    Skipped,
}

impl MixSectionState {
    /// Lowercase wire identifier.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::TimedOut => "timed_out",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }

    /// Parse a wire `state` label; unknown values fall back to [`Self::Failed`].
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw {
            "ok" => Self::Ok,
            "timed_out" => Self::TimedOut,
            "skipped" => Self::Skipped,
            _ => Self::Failed,
        }
    }
}

/// One provider's row of stations and generated playlists on Home.
#[derive(Clone, Debug, PartialEq)]
pub struct MixSection {
    /// Owning provider id.
    pub provider: String,
    /// Display name of the provider.
    pub provider_name: String,
    /// Outcome of fetching this section.
    pub state: MixSectionState,
    /// Failure code or short reason when `state != Ok`.
    pub error: Option<String>,
    /// Mixes in provider order.
    pub mixes: Vec<Mix>,
}

impl MixSection {
    /// Whether the section is missing because no account is linked.
    #[must_use]
    pub fn is_unlinked(&self) -> bool {
        self.error.as_deref() == Some("account_not_linked")
    }
}
