//! Bounded tri-pool GPU artwork cache (`mini_lru`: 384, `thumb_lru`: 128,
//! `hero_lru`: 16) with pure epoch-gated fetch tracking and zero-clone missing
//! checks.

pub use crate::app::art_decode::{decode_square_cover_image, decode_to_render_image};
pub use crate::app::art_lru::BoundedLru;

use gpui::{App, Context, EventEmitter, RenderImage, Window};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use timbre_client_kernel::{ArtId, SmokedPalette};

/// Maximum cached mini `RenderImage` textures (40px list rows & queue).
pub const MINI_LRU_CAPACITY: usize = 384;
/// Maximum cached thumbnail `RenderImage` textures (album grid & artist cards).
pub const THUMB_LRU_CAPACITY: usize = 128;
/// Maximum cached hero `RenderImage` textures (Album Detail & Expand overlay).
pub const HERO_LRU_CAPACITY: usize = 16;
/// Pixel size requested for mini cover art.
pub const MINI_ART_SIZE_PX: u32 = 96;
/// Pixel size requested for thumbnail cover art.
pub const THUMB_ART_SIZE_PX: u32 = 256;
/// Pixel size requested for hero / Expand cover art.
pub const HERO_ART_SIZE_PX: u32 = 512;

/// GPU artwork decode size tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArtSize {
    /// Compact `96px` decode for `36px..48px` rows (avoids downscale shimmer).
    Mini,
    /// Medium `256px` decode for gallery cards and avatars.
    Thumb,
    /// Large `512px` decode for Album Detail and Expand focal covers.
    Hero,
}

impl ArtSize {
    const fn bit(self) -> u8 {
        match self {
            Self::Mini => 1 << 0,
            Self::Thumb => 1 << 1,
            Self::Hero => 1 << 2,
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
    /// Transient transport/IO failure; do not cache as permanently missing.
    TransientError,
}

/// Event emitted by [`ArtGpuCache`] when an artwork fetch updates a texture or palette.
#[derive(Clone, Debug)]
pub struct ArtLoaded {
    /// Artwork id that finished fetching.
    pub art_id: ArtId,
}

/// Pure GPUI-independent epoch and bitmask tracker for in-flight and confirmed
/// missing artwork fetches (avoids cloning `ArtId` on cache-miss checks).
#[derive(Debug, Default)]
pub struct ArtFetchTracker {
    epoch: u64,
    in_flight: HashMap<ArtId, u8>,
    missing: HashMap<ArtId, u8>,
}

impl ArtFetchTracker {
    /// Current cache epoch (incremented on every full teardown).
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Claim `(art_id, size)` if not already cached, in-flight, or confirmed missing.
    pub fn begin(&mut self, art_id: &ArtId, size: ArtSize, already_cached: bool) -> Option<u64> {
        let bit = size.bit();
        if already_cached
            || (self.missing.get(art_id).copied().unwrap_or(0) & bit) != 0
            || (self.in_flight.get(art_id).copied().unwrap_or(0) & bit) != 0
        {
            return None;
        }
        *self.in_flight.entry(art_id.clone()).or_insert(0) |= bit;
        Some(self.epoch)
    }

    /// Complete a fetch for `fetch_epoch`, returning `false` when stale.
    pub fn finish(
        &mut self,
        fetch_epoch: u64,
        art_id: &ArtId,
        size: ArtSize,
        not_found: bool,
    ) -> bool {
        if fetch_epoch != self.epoch {
            return false;
        }
        let bit = size.bit();
        if let Some(mask) = self.in_flight.get_mut(art_id) {
            *mask &= !bit;
            if *mask == 0 {
                self.in_flight.remove(art_id);
            }
        }
        if not_found {
            *self.missing.entry(art_id.clone()).or_insert(0) |= bit;
        }
        true
    }

    /// Advance epoch and clear all in-flight and missing markers.
    pub fn reset(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.in_flight.clear();
        self.missing.clear();
    }

    /// Clear confirmed-missing markers (for example after a library rescan).
    pub fn clear_missing(&mut self) {
        self.missing.clear();
    }
}

const ART_DELAYED_DROP_KEEP: usize = 4;

/// Tri-pool GPU artwork texture cache keeping mini, thumbnail, and hero
/// textures in dedicated LRU pools so scrolling a large catalog never evicts
/// focal artwork or causes downscale shimmer.
pub struct ArtGpuCache {
    tracker: ArtFetchTracker,
    minis: BoundedLru<ArtId, Arc<RenderImage>>,
    thumbs: BoundedLru<ArtId, Arc<RenderImage>>,
    heroes: BoundedLru<ArtId, Arc<RenderImage>>,
    pending_drop: VecDeque<Arc<RenderImage>>,
    palettes: HashMap<ArtId, SmokedPalette>,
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
            palettes: HashMap::new(),
        }
    }

    /// Look up a cached `RenderImage` for `size`, returning `(image_to_display, exact_pool_hit)`.
    pub fn get_or_fallback(
        &mut self,
        art_id: &ArtId,
        size: ArtSize,
    ) -> (Option<Arc<RenderImage>>, bool) {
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
        self.palettes.get(art_id).copied()
    }

    /// Returns `Some(epoch)` if `(art_id, size)` should be fetched now.
    pub fn begin_fetch(&mut self, art_id: &ArtId, size: ArtSize) -> Option<u64> {
        let already = match size {
            ArtSize::Mini => self.minis.peek(art_id).is_some(),
            ArtSize::Thumb => self.thumbs.peek(art_id).is_some(),
            ArtSize::Hero => self.heroes.peek(art_id).is_some(),
        };
        self.tracker.begin(art_id, size, already)
    }

    /// Store a decoded image and optional palette when `fetch_epoch` matches
    /// the current session epoch, dropping stale or evicted GPU textures.
    pub fn finish_fetch(
        &mut self,
        fetch_epoch: u64,
        art_id: ArtId,
        size: ArtSize,
        outcome: ArtFetchOutcome,
        cx: &mut Context<Self>,
    ) {
        let not_found = matches!(outcome, ArtFetchOutcome::NotFound);
        if !self.tracker.finish(fetch_epoch, &art_id, size, not_found) {
            if let ArtFetchOutcome::Loaded {
                image: Some(stale), ..
            } = outcome
            {
                cx.drop_image(stale, None);
            }
            return;
        }
        let ArtFetchOutcome::Loaded { image, palette } = outcome else {
            return;
        };
        let changed = palette.is_some() || image.is_some();
        if let Some(pal) = palette {
            self.palettes.insert(art_id.clone(), pal);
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
    }

    /// Clear transient fetch tracking on retry or server switch and drop all GPU
    /// textures, passing `window` whenever called inside a window event callback.
    pub fn clear_and_drop_in(&mut self, mut window: Option<&mut Window>, cx: &mut App) {
        self.tracker.reset();
        for img in self.minis.drain_all() {
            cx.drop_image(img, window.as_deref_mut());
        }
        for img in self.thumbs.drain_all() {
            cx.drop_image(img, window.as_deref_mut());
        }
        for img in self.heroes.drain_all() {
            cx.drop_image(img, window.as_deref_mut());
        }
        for stale in self.pending_drop.drain(..) {
            cx.drop_image(stale, window.as_deref_mut());
        }
        self.palettes.clear();
    }

    /// Clear transient fetch tracking and drop all GPU textures across all live
    /// windows (for `observe_release` and outside-window callbacks).
    pub fn clear_and_drop(&mut self, cx: &mut App) {
        self.clear_and_drop_in(None, cx);
    }

    /// Clear confirmed-missing markers (e.g. after a library rescan).
    pub fn clear_missing(&mut self) {
        self.tracker.clear_missing();
    }
}

impl Default for ArtGpuCache {
    fn default() -> Self {
        Self::new()
    }
}
