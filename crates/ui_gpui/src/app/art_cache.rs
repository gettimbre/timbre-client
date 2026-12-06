//! Bounded tri-pool GPU artwork cache (`mini_lru`: 384, `thumb_lru`: 128,
//! `hero_lru`: 16) decoding cover bytes to `Arc<RenderImage>` and freeing
//! evicted/released textures via `cx.drop_image`.

use gpui::{App, Context, RenderImage, Window};
use image::imageops::FilterType;
use image::{Frame, ImageReader, Limits, RgbaImage};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::io::Cursor;
use std::sync::Arc;
use timbre_client_kernel::{ArtId, SmokedPalette};
use timbre_edge_palette::{MAX_COVER_ALLOC_BYTES, MAX_COVER_DIMENSION_PX};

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

/// Pure deterministic bounded LRU cache returning evicted values on capacity overflow.
#[derive(Clone, Debug)]
pub struct BoundedLru<K, V> {
    capacity: usize,
    order: VecDeque<K>,
    entries: HashMap<K, V>,
}

impl<K: Eq + Hash + Clone, V> BoundedLru<K, V> {
    /// Construct an empty LRU capped at `capacity` (minimum `1`).
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            order: VecDeque::with_capacity(cap),
            entries: HashMap::with_capacity(cap),
        }
    }

    /// Number of entries currently stored.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Look up `key`, promoting it to most-recently-used on hit.
    pub fn get(&mut self, key: &K) -> Option<&V> {
        if !self.entries.contains_key(key) {
            return None;
        }
        self.touch(key);
        self.entries.get(key)
    }

    /// Peek `key` without modifying recency order.
    pub fn peek(&self, key: &K) -> Option<&V> {
        self.entries.get(key)
    }

    /// Insert `(key, value)`, returning any replaced or evicted values so the
    /// caller can free GPU resources immediately.
    pub fn insert(&mut self, key: K, value: V) -> Vec<V> {
        let mut evicted = Vec::new();
        if let Some(prev) = self.entries.insert(key.clone(), value) {
            evicted.push(prev);
            self.touch(&key);
            return evicted;
        }
        self.order.push_back(key);
        while self.entries.len() > self.capacity {
            if let Some(oldest) = self.order.pop_front()
                && let Some(val) = self.entries.remove(&oldest)
            {
                evicted.push(val);
            }
        }
        evicted
    }

    /// Drain all entries (used on entity release or server switch).
    pub fn drain_all(&mut self) -> Vec<V> {
        self.order.clear();
        self.entries.drain().map(|(_, v)| v).collect()
    }

    fn touch(&mut self, key: &K) {
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            let _ = self.order.remove(pos);
        }
        self.order.push_back(key.clone());
    }
}

/// Decode encoded cover bytes (`PNG`/`JPEG`/`WebP`) into a BGRA8 `gpui::RenderImage`
/// scaled to fit inside `max_dim x max_dim`, rejecting decompression bombs above
/// `4096x4096` or `64 MiB` decoded allocation before allocating pixel buffers.
pub fn decode_to_render_image(bytes: &[u8], max_dim: u32) -> Option<Arc<RenderImage>> {
    let decoded = decode_validated_image(bytes)?;
    let side = max_dim.max(16);
    let resized = if decoded.width() > side || decoded.height() > side {
        decoded.resize(side, side, FilterType::Triangle)
    } else {
        decoded
    };
    encode_bgra_render_image(&resized)
}

/// Decode cover bytes into a square `1:1` `gpui::RenderImage` (center-cropped
/// before resizing to `max_dim`) so GPUI `ObjectFit::Cover` never shifts
/// rounded image corners outside square cover containers.
pub fn decode_square_cover_image(bytes: &[u8], max_dim: u32) -> Option<Arc<RenderImage>> {
    let decoded = decode_validated_image(bytes)?;
    let w = decoded.width();
    let h = decoded.height();
    let square = if w == h {
        decoded
    } else {
        let crop_side = w.min(h);
        let x = (w - crop_side) / 2;
        let y = (h - crop_side) / 2;
        decoded.crop_imm(x, y, crop_side, crop_side)
    };
    let side = max_dim.max(16);
    let resized = if square.width() > side {
        square.resize_exact(side, side, FilterType::Triangle)
    } else {
        square
    };
    encode_bgra_render_image(&resized)
}

fn decode_validated_image(bytes: &[u8]) -> Option<image::DynamicImage> {
    if bytes.is_empty() {
        return None;
    }
    let dim_reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let (w, h) = dim_reader.into_dimensions().ok()?;
    if w == 0 || h == 0 || w > MAX_COVER_DIMENSION_PX || h > MAX_COVER_DIMENSION_PX {
        return None;
    }

    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_COVER_DIMENSION_PX);
    limits.max_image_height = Some(MAX_COVER_DIMENSION_PX);
    limits.max_alloc = Some(MAX_COVER_ALLOC_BYTES);

    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    reader.limits(limits);
    reader.decode().ok()
}

fn encode_bgra_render_image(image: &image::DynamicImage) -> Option<Arc<RenderImage>> {
    let mut rgba = image.to_rgba8();
    // GPUI expects BGRA8 pixel order inside `RenderImage` frames.
    for px in rgba.pixels_mut() {
        px.0.swap(0, 2);
    }
    let width = rgba.width();
    let height = rgba.height();
    let bgra_img = RgbaImage::from_raw(width, height, rgba.into_raw())?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(bgra_img)])))
}

const ART_DELAYED_DROP_KEEP: usize = 4;

/// Tri-pool GPU artwork texture cache keeping mini, thumbnail, and hero
/// textures in dedicated LRU pools so scrolling a large catalog never evicts
/// focal artwork or causes downscale shimmer.
pub struct ArtGpuCache {
    minis: BoundedLru<ArtId, Arc<RenderImage>>,
    thumbs: BoundedLru<ArtId, Arc<RenderImage>>,
    heroes: BoundedLru<ArtId, Arc<RenderImage>>,
    pending_drop: VecDeque<Arc<RenderImage>>,
    palettes: HashMap<ArtId, SmokedPalette>,
    in_flight: HashSet<(ArtId, ArtSize)>,
    missing: HashSet<(ArtId, ArtSize)>,
}

impl ArtGpuCache {
    /// Construct a fresh tri-pool GPU cache (`384` minis, `128` thumbs, `16` heroes).
    pub fn new() -> Self {
        Self {
            minis: BoundedLru::new(MINI_LRU_CAPACITY),
            thumbs: BoundedLru::new(THUMB_LRU_CAPACITY),
            heroes: BoundedLru::new(HERO_LRU_CAPACITY),
            pending_drop: VecDeque::with_capacity(ART_DELAYED_DROP_KEEP + 1),
            palettes: HashMap::new(),
            in_flight: HashSet::new(),
            missing: HashSet::new(),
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

    /// Returns `true` if `(art_id, size)` is not cached, not missing, and not yet in flight,
    /// marking it in-flight immediately to avoid duplicate fetches.
    pub fn begin_fetch(&mut self, art_id: &ArtId, size: ArtSize) -> bool {
        let already = match size {
            ArtSize::Mini => self.minis.peek(art_id).is_some(),
            ArtSize::Thumb => self.thumbs.peek(art_id).is_some(),
            ArtSize::Hero => self.heroes.peek(art_id).is_some(),
        };
        if already || self.missing.contains(&(art_id.clone(), size)) {
            return false;
        }
        self.in_flight.insert((art_id.clone(), size))
    }

    /// Store a decoded image and optional palette, dropping any evicted GPU texture.
    pub fn finish_fetch(
        &mut self,
        art_id: ArtId,
        size: ArtSize,
        image: Option<Arc<RenderImage>>,
        palette: Option<SmokedPalette>,
        cx: &mut Context<Self>,
    ) {
        self.in_flight.remove(&(art_id.clone(), size));
        if let Some(pal) = palette {
            self.palettes.insert(art_id.clone(), pal);
        }
        match image {
            Some(img) => {
                let evicted = match size {
                    ArtSize::Mini => self.minis.insert(art_id, img),
                    ArtSize::Thumb => self.thumbs.insert(art_id, img),
                    ArtSize::Hero => self.heroes.insert(art_id, img),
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
            None => {
                self.missing.insert((art_id, size));
            }
        }
        cx.notify();
    }

    /// Clear transient fetch tracking on retry or server switch and drop all GPU
    /// textures, passing `window` whenever called inside a window event callback
    /// (`on_click`) so GPUI 0.2.2 drops textures from the active window's atlas.
    pub fn clear_and_drop_in(&mut self, mut window: Option<&mut Window>, cx: &mut App) {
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
        self.in_flight.clear();
        self.missing.clear();
    }

    /// Clear transient fetch tracking and drop all GPU textures across all live
    /// windows (for `observe_release` and outside-window callbacks).
    pub fn clear_and_drop(&mut self, cx: &mut App) {
        self.clear_and_drop_in(None, cx);
    }

    /// Clear `missing` markers (e.g. after a library rescan).
    pub fn clear_missing(&mut self) {
        self.missing.clear();
    }
}

impl Default for ArtGpuCache {
    fn default() -> Self {
        Self::new()
    }
}
