//! Bounded tri-pool GPU artwork cache (`mini_lru`: 384, `thumb_lru`: 128,
//! `hero_lru`: 16) with pure epoch-gated fetch tracking and zero-clone missing
//! checks.

pub use crate::app::art_decode::{decode_square_cover_image, decode_to_render_image};
pub use crate::app::art_lru::BoundedLru;
pub use crate::app::art_tracker::{ArtFetchTracker, FOCAL_ART_RESERVE, MAX_CONCURRENT_ART_FETCHES};

use gpui::{App, Context, EventEmitter, RenderImage, Window};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use timbre_client_kernel::{ArtId, SmokedPalette};

// Every cached image is held twice, as decoded BGRA and as a sprite-atlas tile
// that also keeps its atlas texture alive; the three tiers hold about 38 MiB of
// BGRA, a little above what a maximized 3440x1440 window shows at once.

/// Maximum cached mini `RenderImage` textures (track rows, queue, player bar).
pub const MINI_LRU_CAPACITY: usize = 192;
/// Maximum cached thumbnail `RenderImage` textures (album grid & artist cards).
pub const THUMB_LRU_CAPACITY: usize = 96;
/// Maximum cached hero `RenderImage` textures (Album Detail & Expand overlay).
pub const HERO_LRU_CAPACITY: usize = 6;
/// Pixel sizes requested for mini, thumbnail, and hero cover art.
pub const MINI_ART_SIZE_PX: u32 = 96;
/// Pixel size requested for thumbnail cover art.
pub const THUMB_ART_SIZE_PX: u32 = 256;
/// Pixel size requested for hero / Expand cover art.
pub const HERO_ART_SIZE_PX: u32 = 512;

/// GPU artwork decode size tier (`96px` mini, `256px` thumb, `512px` hero).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArtSize {
    /// Compact `96px` decode for list rows and queue.
    Mini,
    /// Medium `256px` decode for gallery cards and avatars.
    Thumb,
    /// Large `512px` decode for Album Detail and Expand focal covers.
    Hero,
}

impl ArtSize {
    pub(crate) const fn bit(self) -> u8 {
        1 << self.slot()
    }
    pub(crate) const fn slot(self) -> usize {
        match self {
            Self::Mini => 0,
            Self::Thumb => 1,
            Self::Hero => 2,
        }
    }
}

/// Outcome of a background artwork fetch passed into [`ArtGpuCache::finish_fetch`].
pub enum ArtFetchOutcome {
    /// Server returned valid image bytes and optional extracted palette.
    Loaded {
        /// Decoded GPU render image (`None` when bytes failed validation).
        image: Option<Arc<RenderImage>>,
        /// Optional extracted smoked palette.
        palette: Option<SmokedPalette>,
    },
    /// Server confirmed this artwork id does not exist (`Ok(None)`).
    NotFound,
    /// Transient transport/IO failure; retries with exponential backoff.
    TransientError,
}

/// Event emitted by [`ArtGpuCache`] when an artwork fetch updates a texture or palette.
#[derive(Clone, Debug)]
pub struct ArtLoaded {
    /// Artwork id that finished fetching.
    pub art_id: ArtId,
}

const ART_DELAYED_DROP_KEEP: usize = 4;

const PALETTE_LRU_CAPACITY: usize = MINI_LRU_CAPACITY + THUMB_LRU_CAPACITY + HERO_LRU_CAPACITY;

/// Tri-pool GPU artwork texture cache keeping mini, thumbnail, and hero
/// textures in dedicated LRU pools so scrolling a large catalog never evicts
/// focal artwork or causes downscale shimmer.
pub struct ArtGpuCache {
    tracker: ArtFetchTracker,
    minis: BoundedLru<ArtId, Arc<RenderImage>>,
    thumbs: BoundedLru<ArtId, Arc<RenderImage>>,
    heroes: BoundedLru<ArtId, Arc<RenderImage>>,
    pending_drop: VecDeque<Arc<RenderImage>>,
    palettes: BoundedLru<ArtId, SmokedPalette>,
}

impl EventEmitter<ArtLoaded> for ArtGpuCache {}

impl ArtGpuCache {
    /// Construct a fresh tri-pool GPU cache (`384` minis, `128` thumbs, `16` heroes).
    pub fn new() -> Self {
        Self {
            tracker: ArtFetchTracker::default(),
            minis: BoundedLru::new(MINI_LRU_CAPACITY),
            thumbs: BoundedLru::new(THUMB_LRU_CAPACITY),
            heroes: BoundedLru::new(HERO_LRU_CAPACITY),
            pending_drop: VecDeque::with_capacity(ART_DELAYED_DROP_KEEP + 1),
            palettes: BoundedLru::new(PALETTE_LRU_CAPACITY),
        }
    }

    /// Look up a cached `RenderImage` for `size`, returning `(image_to_display, exact_pool_hit)`.
    pub fn get_or_fallback(
        &mut self,
        art_id: &ArtId,
        size: ArtSize,
    ) -> (Option<Arc<RenderImage>>, bool) {
        // Keep actively rendered artwork palettes warm in the bounded LRU.
        let _ = self.palettes.get(art_id);
        match size {
            ArtSize::Mini => {
                if let Some(img) = self.minis.get(art_id) {
                    return (Some(Arc::clone(img)), true);
                }
                let fallback = self
                    .thumbs
                    .peek(art_id)
                    .or_else(|| self.heroes.peek(art_id))
                    .cloned();
                (fallback, false)
            }
            ArtSize::Thumb => {
                if let Some(img) = self.thumbs.get(art_id) {
                    return (Some(Arc::clone(img)), true);
                }
                (self.heroes.peek(art_id).cloned(), false)
            }
            ArtSize::Hero => {
                if let Some(img) = self.heroes.get(art_id) {
                    return (Some(Arc::clone(img)), true);
                }
                (self.thumbs.peek(art_id).cloned(), false)
            }
        }
    }

    /// Look up a cached extracted [`SmokedPalette`] for `art_id`.
    pub fn palette(&self, art_id: &ArtId) -> Option<SmokedPalette> {
        self.palettes.peek(art_id).copied()
    }

    /// Returns `Some(epoch)` if `(art_id, size)` should be fetched now;
    /// `focal` covers (now playing, hero) jump the bulk thumbnail queue.
    pub fn begin_fetch(&mut self, art_id: &ArtId, size: ArtSize, focal: bool) -> Option<u64> {
        let already = match size {
            ArtSize::Mini => self.minis.peek(art_id).is_some(),
            ArtSize::Thumb => self.thumbs.peek(art_id).is_some(),
            ArtSize::Hero => self.heroes.peek(art_id).is_some(),
        };
        if focal {
            self.tracker.begin_focal(art_id, size, already)
        } else {
            self.tracker.begin(art_id, size, already)
        }
    }

    /// Time left before a failed `(art_id, size)` may be fetched again.
    pub fn retry_in(&self, art_id: &ArtId, size: ArtSize) -> Option<Duration> {
        self.tracker.retry_in(art_id, size)
    }

    /// Time left before the first of all cooling covers may be fetched again.
    pub fn next_retry_in(&self) -> Option<Duration> {
        self.tracker.next_retry_in()
    }

    /// Store a decoded image and optional palette when `fetch_epoch` matches
    /// the current session epoch, dropping stale or evicted GPU textures and
    /// returning the next queued fetch if capacity freed up.
    pub fn finish_fetch(
        &mut self,
        fetch_epoch: u64,
        art_id: ArtId,
        size: ArtSize,
        outcome: ArtFetchOutcome,
        cx: &mut Context<Self>,
    ) -> Option<(u64, ArtId, ArtSize)> {
        let accepted = match &outcome {
            ArtFetchOutcome::TransientError => {
                self.tracker.finish_transient(fetch_epoch, &art_id, size)
            }
            ArtFetchOutcome::NotFound | ArtFetchOutcome::Loaded { image: None, .. } => {
                self.tracker.finish(fetch_epoch, &art_id, size, true)
            }
            ArtFetchOutcome::Loaded { image: Some(_), .. } => {
                self.tracker.finish(fetch_epoch, &art_id, size, false)
            }
        };
        if !accepted {
            if let ArtFetchOutcome::Loaded {
                image: Some(stale), ..
            } = outcome
            {
                cx.drop_image(stale, None);
            }
            return None;
        }
        let mut next = self.tracker.pop_next_queued();
        let ArtFetchOutcome::Loaded { image, palette } = outcome else {
            return next;
        };
        let changed = palette.is_some() || image.is_some();
        if let Some(pal) = palette {
            let _ = self.palettes.insert(art_id.clone(), pal);
        }
        if let Some(img) = image {
            let evicted = match size {
                ArtSize::Mini => self.minis.insert(art_id.clone(), img),
                ArtSize::Thumb => self.thumbs.insert(art_id.clone(), img),
                ArtSize::Hero => self.heroes.insert(art_id.clone(), img),
            };
            for old in evicted {
                self.pending_drop.push_back(old);
                if self.pending_drop.len() > ART_DELAYED_DROP_KEEP
                    && let Some(stale) = self.pending_drop.pop_front()
                {
                    cx.drop_image(stale, None);
                }
            }
        }
        if changed {
            cx.emit(ArtLoaded { art_id });
        }
        next.take()
    }

    /// Clear transient fetch tracking on retry or server switch and drop all GPU
    /// textures, passing `window` whenever called inside a window event callback.
    pub fn clear_and_drop_in(&mut self, mut window: Option<&mut Window>, cx: &mut App) {
        self.tracker.reset();
        let all = self
            .minis
            .drain_all()
            .into_iter()
            .chain(self.thumbs.drain_all())
            .chain(self.heroes.drain_all())
            .chain(self.pending_drop.drain(..));
        for img in all {
            cx.drop_image(img, window.as_deref_mut());
        }
        let _ = self.palettes.drain_all();
    }

    /// Clear transient fetch tracking and drop all GPU textures across live windows.
    pub fn clear_and_drop(&mut self, cx: &mut App) {
        self.clear_and_drop_in(None, cx);
    }

    /// Clear confirmed-missing and transient backoff markers.
    pub fn clear_missing(&mut self) {
        self.tracker.clear_missing();
    }
}

impl Default for ArtGpuCache {
    fn default() -> Self {
        Self::new()
    }
}
