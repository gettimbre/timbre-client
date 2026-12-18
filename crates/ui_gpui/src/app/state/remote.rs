//! Remote discovery state: provider album, artist, and related pages, the
//! active station session, optimistic provider likes, and the capability
//! gates that decide which remote controls exist at all.

pub use super::autoplay::{
    AUTOPLAY_BATCH_LIMIT, AUTOPLAY_LOW_WATER, AUTOPLAY_RECENT_CAP, AutoplayState,
    preferred_wave_provider, provider_personal_wave_ready,
};
use super::selection::Selection;
use super::sources::SourcesUiState;
pub use super::station::{FeedbackPulse, STATION_LOW_WATER, StationSession};
use crate::app::motion::MotionSlot;
use std::collections::{HashMap, HashSet};
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{
    AlbumId, ArtistId, EntityKind, ProviderAlbumPage, ProviderArtistPage, ProviderItem, Track,
};

/// A provider entity addressed by its wire id (`<provider>~<native>`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RemoteRef {
    /// Provider id prefix.
    pub provider: String,
    /// Full wire id.
    pub id: String,
}

impl RemoteRef {
    /// Split a wire id; local ids and the [`AlbumId::unknown`] placeholder yield `None`.
    pub fn parse(id: &str) -> Option<Self> {
        let (provider, native) = id.split_once('~')?;
        if provider.is_empty() || native.is_empty() {
            return None;
        }
        Some(Self {
            provider: provider.to_owned(),
            id: id.to_owned(),
        })
    }
}

/// Remote discovery page shown on the stage.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RemotePage {
    /// Provider album with its tracklist.
    Album(RemoteRef),
    /// Provider artist with top tracks, discography, and similar artists.
    Artist(RemoteRef),
    /// Tracks related to one remote track.
    Related {
        /// Seed track.
        seed: RemoteRef,
        /// Seed track title for the page heading.
        title: String,
    },
    /// Provider playlist or generated mix with paged tracks.
    Collection {
        /// Provider playlist or mix reference.
        reference: RemoteRef,
        /// Display title for the page heading.
        title: String,
        /// Optional cover artwork id (`pa~...`).
        art_id: Option<String>,
    },
}

/// Where an album or artist credit leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntityLink {
    /// Local catalog album.
    LocalAlbum(AlbumId),
    /// Local catalog artist.
    LocalArtist(ArtistId),
    /// Provider page.
    Remote(RemotePage),
}

/// Which half of a remote artist's discography is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiscographyTab {
    /// Albums and compilations.
    #[default]
    Albums,
    /// Singles and EPs.
    Singles,
}

/// Split releases into `(albums, singles_and_eps)` by `album_type`; unknown types count as albums.
pub fn split_discography(releases: &[ProviderItem]) -> (Vec<&ProviderItem>, Vec<&ProviderItem>) {
    releases.iter().partition(|r| {
        !r.meta
            .album_type
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("single") || t.eq_ignore_ascii_case("ep"))
    })
}

/// Group tracklist indexes by disc in display order; the label is `None`
/// when the album has a single disc.
pub fn disc_groups(tracks: &[ProviderItem]) -> Vec<(Option<u32>, Vec<usize>)> {
    let mut groups: Vec<(u32, Vec<usize>)> = Vec::new();
    for (idx, track) in tracks.iter().enumerate() {
        let disc = track.disc_number.unwrap_or(1);
        match groups.iter_mut().find(|(d, _)| *d == disc) {
            Some((_, idxs)) => idxs.push(idx),
            None => groups.push((disc, vec![idx])),
        }
    }
    let multi = groups.len() > 1;
    groups
        .into_iter()
        .map(|(disc, idxs)| (multi.then_some(disc), idxs))
        .collect()
}

/// Optimistic provider like state layered over the server-reported flags.
#[derive(Debug, Default)]
pub struct LikeLedger {
    overrides: HashMap<String, bool>,
    pending: HashSet<String>,
}

impl LikeLedger {
    /// Effective liked state of `id` given the flag the server last reported.
    pub fn is_liked(&self, id: &str, server: Option<bool>) -> bool {
        self.overrides.get(id).copied().or(server).unwrap_or(false)
    }

    /// Whether a like write for `id` is in flight.
    pub fn is_pending(&self, id: &str) -> bool {
        self.pending.contains(id)
    }

    /// Flip `id` optimistically and return the state to write, or `None`
    /// while an earlier write for it is still in flight.
    pub fn begin(&mut self, id: &str, server: Option<bool>) -> Option<bool> {
        if self.pending.contains(id) {
            return None;
        }
        let next = !self.is_liked(id, server);
        self.overrides.insert(id.to_owned(), next);
        self.pending.insert(id.to_owned());
        Some(next)
    }

    /// The write for `id` succeeded.
    pub fn commit(&mut self, id: &str) {
        self.pending.remove(id);
    }

    /// The write of `attempted` for `id` failed; restore the previous state.
    pub fn rollback(&mut self, id: &str, attempted: bool) {
        self.pending.remove(id);
        self.overrides.insert(id.to_owned(), !attempted);
    }
}

/// Provider album, artist, related, station, and write state.
#[derive(Debug, Default)]
pub struct RemoteBrowseState {
    /// Album page selection.
    pub album: Selection<RemoteRef, ProviderAlbumPage>,
    /// Artist page selection.
    pub artist: Selection<RemoteRef, ProviderArtistPage>,
    /// Related tracks for one seed track.
    pub related: Selection<RemoteRef, Vec<ProviderItem>>,
    /// Cursor for the next related page.
    pub related_cursor: Option<String>,
    /// Another related page is loading.
    pub related_loading_more: bool,
    /// Tracks of an open provider playlist or generated mix.
    pub collection: Selection<RemoteRef, Vec<ProviderItem>>,
    /// Cursor for the next collection page.
    pub collection_cursor: Option<String>,
    /// Another collection page is loading.
    pub collection_loading_more: bool,
    /// Visible discography half on the artist page.
    pub discography: DiscographyTab,
    /// Slide between discography halves.
    pub discography_motion: MotionSlot,
    /// Whether the artist biography is shown in full.
    pub bio_expanded: bool,
    /// Optimistic provider likes.
    pub likes: LikeLedger,
    /// Running station, if any.
    pub station: Option<StationSession>,
    /// Server-side Auto-Radio (Autoplay) toggle and session state.
    pub autoplay: AutoplayState,
    /// Entrance of the station card.
    pub station_motion: MotionSlot,
    /// Spring response of the last feedback press.
    pub feedback_pulse: FeedbackPulse,
    /// Provider playlists offered by the add-to-playlist picker, per provider.
    pub playlist_targets: Option<(String, Vec<ProviderItem>)>,
}

impl SourcesUiState {
    /// Whether `provider` advertises capability `cap`.
    pub fn supports(&self, provider: &str, cap: &str) -> bool {
        self.provider(provider)
            .is_some_and(|p| p.has_capability(cap))
    }

    /// Provider of a remote wire id when it advertises `cap`.
    pub fn provider_with(&self, wire_id: &str, cap: &str) -> Option<String> {
        RemoteRef::parse(wire_id)
            .map(|r| r.provider)
            .filter(|p| self.supports(p, cap))
    }

    /// Where an album credit leads; `None` for the unknown placeholder or a
    /// provider without album pages.
    pub fn album_link(&self, album_id: &AlbumId) -> Option<EntityLink> {
        if album_id.is_unknown() {
            return None;
        }
        if !album_id.as_str().contains('~') {
            return Some(EntityLink::LocalAlbum(album_id.clone()));
        }
        let r = RemoteRef::parse(album_id.as_str())?;
        self.supports(&r.provider, capability::ALBUM)
            .then_some(EntityLink::Remote(RemotePage::Album(r)))
    }

    /// Where an artist credit leads; `None` for a provider without artist pages.
    pub fn artist_link(&self, artist_id: &ArtistId) -> Option<EntityLink> {
        if !artist_id.as_str().contains('~') {
            return Some(EntityLink::LocalArtist(artist_id.clone()));
        }
        let r = RemoteRef::parse(artist_id.as_str())?;
        self.supports(&r.provider, capability::ARTIST)
            .then_some(EntityLink::Remote(RemotePage::Artist(r)))
    }

    /// Primary artist and album credits of `track` that lead somewhere.
    pub fn track_links(&self, track: &Track) -> (Option<ArtistId>, Option<AlbumId>) {
        let artist = track
            .credits
            .iter()
            .find(|c| c.role.eq_ignore_ascii_case("artist"))
            .or_else(|| track.credits.first())
            .map(|c| c.artist_id.clone())
            .filter(|id| self.artist_link(id).is_some());
        let album = track
            .known_album_id()
            .filter(|id| self.album_link(id).is_some())
            .cloned();
        (artist, album)
    }

    /// Page an album or artist provider item opens, if its provider serves one.
    pub fn item_page(&self, item: &ProviderItem) -> Option<RemotePage> {
        let r = RemoteRef::parse(&item.id)?;
        match item.kind {
            EntityKind::Album if self.supports(&r.provider, capability::ALBUM) => {
                Some(RemotePage::Album(r))
            }
            EntityKind::Artist if self.supports(&r.provider, capability::ARTIST) => {
                Some(RemotePage::Artist(r))
            }
            _ => None,
        }
    }

    /// Whether the mirrored entity says the provider has no lyrics for `track_id`.
    pub fn lyrics_known_absent(&self, track_id: &str) -> bool {
        self.entities_by_id
            .get(track_id)
            .is_some_and(|e| e.meta.has_lyrics == Some(false))
    }

    /// Wire id of the open provider collection (collection rows carry the native id).
    pub fn open_collection_wire_id(&self) -> Option<String> {
        let provider = self.selected_provider.as_deref()?;
        let (cid, _) = self.selected_collection.as_ref()?;
        Some(if cid.contains('~') {
            cid.clone()
        } else {
            format!("{provider}~{cid}")
        })
    }

    /// Remove `item_id` from the open collection, returning its position for rollback.
    pub fn take_collection_item(&mut self, item_id: &str) -> Option<(usize, ProviderItem)> {
        let pos = self.collection_items.iter().position(|i| i.id == item_id)?;
        Some((pos, self.collection_items.remove(pos)))
    }

    /// Put a removed item back at its old position.
    pub fn restore_collection_item(&mut self, pos: usize, item: ProviderItem) {
        let at = pos.min(self.collection_items.len());
        self.collection_items.insert(at, item);
    }
}
