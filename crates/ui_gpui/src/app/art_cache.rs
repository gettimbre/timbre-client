//! Bounded dual-pool GPU artwork cache (`thumb_lru`: 256, `hero_lru`: 16)
//! decoding cover bytes to `Arc<RenderImage>` and freeing evicted/released
//! textures via `cx.drop_image`.

use gpui::{App, Context, RenderImage, Window};
use image::imageops::FilterType;
use image::{Frame, ImageReader, Limits, RgbaImage};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::io::Cursor;
use std::sync::Arc;
use timbre_client_kernel::{ArtId, SmokedPalette};
use timbre_edge_palette::{MAX_COVER_ALLOC_BYTES, MAX_COVER_DIMENSION_PX};

/// Maximum cached thumbnail `RenderImage` textures (album lists & grid cards).
pub const THUMB_LRU_CAPACITY: usize = 256;
/// Maximum cached hero `RenderImage` textures (Album Detail & Expand overlay).
pub const HERO_LRU_CAPACITY: usize = 16;
/// Pixel size requested for thumbnail cover art.
pub const THUMB_ART_SIZE_PX: u32 = 256;
/// Pixel size requested for hero / Expand cover art.
pub const HERO_ART_SIZE_PX: u32 = 640;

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
    let decoded = reader.decode().ok()?;
    let side = max_dim.max(16);
    let resized = if decoded.width() > side || decoded.height() > side {
        decoded.resize(side, side, FilterType::Triangle)
    } else {
        decoded
    };
    let mut rgba = resized.to_rgba8();
    // GPUI expects BGRA8 pixel order inside `RenderImage` frames.
    for px in rgba.pixels_mut() {
        px.0.swap(0, 2);
    }
    let width = rgba.width();
    let height = rgba.height();
    let bgra_img = RgbaImage::from_raw(width, height, rgba.into_raw())?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(bgra_img)])))
}

/// Dual-pool GPU artwork texture cache keeping thumbnails separate from hero covers
/// so scrolling a large album grid never evicts the playing album's focal artwork.
pub struct ArtGpuCache {
    thumbs: BoundedLru<ArtId, Arc<RenderImage>>,
    heroes: BoundedLru<ArtId, Arc<RenderImage>>,
    palettes: HashMap<ArtId, SmokedPalette>,
    in_flight: HashSet<(ArtId, bool)>,
    missing: HashSet<(ArtId, bool)>,
}

impl ArtGpuCache {
    /// Construct a fresh dual-pool GPU cache (`256` thumbs, `16` heroes).
    pub fn new() -> Self {
        Self {
            thumbs: BoundedLru::new(THUMB_LRU_CAPACITY),
            heroes: BoundedLru::new(HERO_LRU_CAPACITY),
            palettes: HashMap::new(),
            in_flight: HashSet::new(),
            missing: HashSet::new(),
        }
    }

    /// Look up a cached `RenderImage` in either the hero or thumbnail pool,
    /// returning `(image_to_display, exact_pool_hit)`.
    ///
    /// When `hero == true` and only a `256px` thumbnail is cached, this returns
    /// `(Some(thumb), false)` so callers render the interim cover immediately
    /// while still triggering a `640px` hero upgrade fetch.
    pub fn get_or_fallback(
        &mut self,
        art_id: &ArtId,
        hero: bool,
    ) -> (Option<Arc<RenderImage>>, bool) {
        if hero {
            if let Some(img) = self.heroes.get(art_id) {
                return (Some(Arc::clone(img)), true);
            }
            (self.thumbs.peek(art_id).cloned(), false)
        } else {
            let hit = self.thumbs.get(art_id).cloned();
            let exact = hit.is_some();
            (hit, exact)
        }
    }

    /// Look up a cached extracted [`SmokedPalette`] for `art_id`.
    pub fn palette(&self, art_id: &ArtId) -> Option<SmokedPalette> {
        self.palettes.get(art_id).copied()
    }

    /// Returns `true` if `(art_id, hero)` is not cached, not missing, and not yet in flight,
    /// marking it in-flight immediately to avoid duplicate fetches.
    pub fn begin_fetch(&mut self, art_id: &ArtId, hero: bool) -> bool {
        let already = if hero {
            self.heroes.peek(art_id).is_some()
        } else {
            self.thumbs.peek(art_id).is_some()
        };
        if already || self.missing.contains(&(art_id.clone(), hero)) {
            return false;
        }
        self.in_flight.insert((art_id.clone(), hero))
    }

    /// Store a decoded image and optional palette, dropping any evicted GPU texture.
    pub fn finish_fetch(
        &mut self,
        art_id: ArtId,
        hero: bool,
        image: Option<Arc<RenderImage>>,
        palette: Option<SmokedPalette>,
        cx: &mut Context<Self>,
    ) {
        self.in_flight.remove(&(art_id.clone(), hero));
        if let Some(pal) = palette {
            self.palettes.insert(art_id.clone(), pal);
        }
        match image {
            Some(img) => {
                let evicted = if hero {
                    self.heroes.insert(art_id, img)
                } else {
                    self.thumbs.insert(art_id, img)
                };
                for old in evicted {
                    cx.drop_image(old, None);
                }
            }
            None => {
                self.missing.insert((art_id, hero));
            }
        }
        cx.notify();
    }

    /// Clear transient fetch tracking on retry or server switch and drop all GPU
    /// textures, passing `window` whenever called inside a window event callback
    /// (`on_click`) so GPUI 0.2.2 drops textures from the active window's atlas.
    pub fn clear_and_drop_in(&mut self, mut window: Option<&mut Window>, cx: &mut App) {
        for img in self.thumbs.drain_all() {
            cx.drop_image(img, window.as_deref_mut());
        }
        for img in self.heroes.drain_all() {
            cx.drop_image(img, window.as_deref_mut());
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
