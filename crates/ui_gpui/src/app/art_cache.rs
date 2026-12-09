//! Bounded tri-pool GPU artwork cache (`mini_lru`: 384, `thumb_lru`: 128,
//! `hero_lru`: 16) with pure epoch-gated fetch tracking and zero-clone missing
//! checks.

pub use crate::app::art_decode::{decode_square_cover_image, decode_to_render_image};
pub use crate::app::art_lru::BoundedLru;

use crate::app::art_lru::{TransientBackoff, clear_bit, prune_expired_slots};

use gpui::{App, Context, EventEmitter, RenderImage, Window};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_client_kernel::{ArtId, SmokedPalette};

/// Maximum concurrent background artwork fetches spawned from the UI so
/// scrolling large galleries never saturates GPUI's shared background pool.
pub const MAX_CONCURRENT_ART_FETCHES: usize = 4;
const MAX_QUEUED_ART_FETCHES: usize = 64;
const MISSING_ART_TTL: Duration = Duration::from_secs(300);

/// Maximum cached mini, thumb, and hero `RenderImage` textures.
pub const MINI_LRU_CAPACITY: usize = 384;
/// Maximum cached thumbnail `RenderImage` textures (album grid & artist cards).
pub const THUMB_LRU_CAPACITY: usize = 128;
/// Maximum cached hero `RenderImage` textures (Album Detail & Expand overlay).
pub const HERO_LRU_CAPACITY: usize = 16;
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
    const fn bit(self) -> u8 {
        1 << self.slot()
    }
    const fn slot(self) -> usize {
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

/// Pure GPUI-independent epoch and bitmask tracker for in-flight, bounded
/// queued, and TTL-expiring confirmed-missing artwork fetches.
#[derive(Debug, Default)]
pub struct ArtFetchTracker {
    epoch: u64,
    active_count: usize,
    in_flight: HashMap<ArtId, u8>,
    queued: HashMap<ArtId, u8>,
    pending_queue: VecDeque<(ArtId, ArtSize)>,
    missing: HashMap<ArtId, [Option<Instant>; 3]>,
    backoff: TransientBackoff<ArtId>,
}

impl ArtFetchTracker {
    /// Current cache epoch (incremented on every full teardown).
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    fn is_missing_fresh(&self, art_id: &ArtId, size: ArtSize, now: Instant) -> bool {
        self.missing
            .get(art_id)
            .and_then(|slots| slots.get(size.slot()).copied().flatten())
            .is_some_and(|at| now.saturating_duration_since(at) < MISSING_ART_TTL)
    }

    fn is_suppressed(&self, art_id: &ArtId, size: ArtSize, now: Instant) -> bool {
        self.is_missing_fresh(art_id, size, now)
            || self.backoff.is_cooling_down(art_id, size.slot(), now)
    }

    /// Claim `(art_id, size)` if not already cached, in-flight, queued, or cooling down.
    pub fn begin(&mut self, art_id: &ArtId, size: ArtSize, already_cached: bool) -> Option<u64> {
        let bit = size.bit();
        let now = Instant::now();
        if already_cached
            || self.is_suppressed(art_id, size, now)
            || (self.in_flight.get(art_id).copied().unwrap_or(0) & bit) != 0
            || (self.queued.get(art_id).copied().unwrap_or(0) & bit) != 0
        {
            return None;
        }
        if self.active_count < MAX_CONCURRENT_ART_FETCHES {
            *self.in_flight.entry(art_id.clone()).or_insert(0) |= bit;
            self.active_count = self.active_count.saturating_add(1);
            return Some(self.epoch);
        }
        if self.pending_queue.len() >= MAX_QUEUED_ART_FETCHES
            && let Some((evicted_id, evicted_size)) = self.pending_queue.pop_front()
        {
            clear_bit(&mut self.queued, &evicted_id, evicted_size.bit());
        }
        *self.queued.entry(art_id.clone()).or_insert(0) |= bit;
        self.pending_queue.push_back((art_id.clone(), size));
        None
    }

    /// Pop the next queued artwork request into an active slot if capacity allows.
    pub fn pop_next_queued(&mut self) -> Option<(u64, ArtId, ArtSize)> {
        while self.active_count < MAX_CONCURRENT_ART_FETCHES {
            let (art_id, size) = self.pending_queue.pop_back()?;
            let bit = size.bit();
            clear_bit(&mut self.queued, &art_id, bit);
            if self.is_suppressed(&art_id, size, Instant::now())
                || (self.in_flight.get(&art_id).copied().unwrap_or(0) & bit) != 0
            {
                continue;
            }
            *self.in_flight.entry(art_id.clone()).or_insert(0) |= bit;
            self.active_count = self.active_count.saturating_add(1);
            return Some((self.epoch, art_id, size));
        }
        None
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
        if clear_bit(&mut self.in_flight, art_id, bit) {
            self.active_count = self.active_count.saturating_sub(1);
        }
        self.backoff.clear_slot(art_id, size.slot());
        if not_found {
            let now = Instant::now();
            prune_expired_slots(&mut self.missing, now, MISSING_ART_TTL);
            let entry = self
                .missing
                .entry(art_id.clone())
                .or_insert([None, None, None]);
            if let Some(slot) = entry.get_mut(size.slot()) {
                *slot = Some(now);
            }
        } else if let Some(slots) = self.missing.get_mut(art_id)
            && let Some(slot) = slots.get_mut(size.slot())
        {
            *slot = None;
        }
        true
    }

    /// Complete a transient failure with exponential retry backoff (`15s..=120s`).
    pub fn finish_transient(&mut self, fetch_epoch: u64, art_id: &ArtId, size: ArtSize) -> bool {
        if fetch_epoch != self.epoch {
            return false;
        }
        if clear_bit(&mut self.in_flight, art_id, size.bit()) {
            self.active_count = self.active_count.saturating_sub(1);
        }
        self.backoff
            .record_failure(art_id, size.slot(), Instant::now());
        true
    }

    /// Advance epoch and clear all in-flight, queued, missing, and backoff markers.
    pub fn reset(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.active_count = 0;
        self.in_flight.clear();
        self.queued.clear();
        self.pending_queue.clear();
        self.missing.clear();
        self.backoff.clear();
    }

    /// Clear confirmed-missing and transient backoff markers (e.g. rescan or reconnect).
    pub fn clear_missing(&mut self) {
        self.missing.clear();
        self.backoff.clear();
    }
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
