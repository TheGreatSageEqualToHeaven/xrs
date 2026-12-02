//! A byte-bounded LRU for decoded images, installed as the window's cache.
//!
//! GPUI keeps every decoded image for as long as the window lives when no
//! cache is installed: scrolling a timeline of photos therefore grows the
//! working set with each image that passes, because each one stays decoded and
//! uploaded to the sprite atlas. This cache gives the decoded bitmaps a byte
//! budget and, once it is exceeded, drops the images that have gone longest
//! without being drawn from every window.
//!
//! Rows also say how large an image will be drawn (see [`want`]), so an avatar
//! decodes near its 40px box instead of at the 400px the CDN happens to serve.
//!
//! `XRS_IMAGE_BUDGET_MB` overrides the budget, which makes a memory run
//! comparable: a large value behaves like GPUI's retain-everything default.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{
    App, AppContext, ImageCache, ImageCacheError, ImageCacheItem, RenderImage, Resource, Window,
    hash,
};
use log::debug;

/// Decoded bytes of image kept before the least recently drawn are dropped.
pub const BUDGET_BYTES: usize = 48 * 1024 * 1024;

/// The edge avatars are decoded to: their box is 32-64px, so 128 covers 2x.
pub const AVATAR_EDGE: u32 = 128;

/// The edge thumbnails (link cards, message attachments) are decoded to.
pub const THUMB_EDGE: u32 = 320;

/// The edge timeline media is decoded to; the column is 600px wide.
pub const MEDIA_EDGE: u32 = 1024;

/// The edge a source is decoded to when nothing said how it is drawn.
const DEFAULT_EDGE: u32 = 1440;

/// Nothing is decoded below this edge, however small its box.
const MIN_EDGE: u32 = 64;

/// How many URL hints the registry keeps before it starts over.
const HINT_CAPACITY: usize = 4096;

/// How many image lookups count as "now".
///
/// A window of one frame's worth of lookups (a screenful of avatars, media and
/// badge images) is never evicted: without it a budget that is exceeded while
/// drawing could drop an image the frame is still painting, and the row would
/// come back blank until the next fetch.
const RECENT_LOADS: u64 = 64;

/// How many loads the cache keeps, in flight or complete and unread.
///
/// A row scrolled past before its photo finishes leaves the completed decode
/// here with nobody left to ask for it: the row is gone, so its next paint
/// never comes. Each such decode is a full bitmap (a 1200x675 photo is 3 MiB),
/// and GPUI would otherwise hold it for the life of the process, so this table
/// is what bounds a timeline of photos.
const LOADING_CAPACITY: usize = 32;

thread_local! {
    /// How large each URL is about to be drawn, set by the row drawing it.
    static WANTED: std::cell::RefCell<HashMap<u64, u32>> =
        std::cell::RefCell::new(HashMap::new());
}

/// Records that `url` is about to be drawn at most `edge` device pixels wide.
///
/// The row calls this while it builds its element, which is the frame before
/// the image's own layout loads it, so the cache sees the hint in time.
pub fn want(url: &str, edge: u32) {
    WANTED.with(|wanted| {
        let mut wanted = wanted.borrow_mut();
        if wanted.len() >= HINT_CAPACITY {
            wanted.clear();
        }
        wanted.insert(hash(&url), edge);
    });
}

/// The edge `resource` was announced at, or the default.
fn wanted_edge(resource: &Resource) -> u32 {
    let hint = match resource {
        Resource::Uri(uri) => hinted(uri.as_ref()),
        Resource::Embedded(name) => hinted(name.as_ref()),
        Resource::Path(path) => hinted(&path.to_string_lossy()),
    };
    hint.unwrap_or(DEFAULT_EDGE)
}

/// The registered edge for `name`, hashed the way [`want`] keys it.
fn hinted(name: &str) -> Option<u32> {
    WANTED.with(|wanted| wanted.borrow().get(&hash(&name)).copied())
}

/// What the cache holds right now: decoded bytes per key and recency.
#[derive(Debug, Default)]
struct Charges {
    /// key -> (decoded bytes, last draw tick)
    live: HashMap<u64, (usize, u64)>,
    /// Keys whose image has been decoded and measured.
    measured: HashSet<u64>,
    total: usize,
    tick: u64,
}

impl Charges {
    /// Marks `key` as drawn now, which is what keeps it off the eviction list.
    fn touch(&mut self, key: u64) {
        self.tick += 1;
        let tick = self.tick;
        self.live.entry(key).or_insert((0, tick)).1 = tick;
    }

    /// Records what `key` costs; measuring a key twice is a no-op.
    fn charge(&mut self, key: u64, bytes: usize) {
        if !self.measured.insert(key) {
            return;
        }
        let slot = self.live.entry(key).or_insert((0, self.tick));
        self.total = self.total.saturating_sub(slot.0).saturating_add(bytes);
        slot.0 = bytes;
    }

    /// Whether `key` has already been charged for.
    fn measured(&self, key: u64) -> bool {
        self.measured.contains(&key)
    }

    /// Whether the cache is over its budget.
    fn over(&self, cap: usize) -> bool {
        self.total > cap
    }

    /// The least recently drawn key outside the recent window, never `keep`
    /// (the image being drawn).
    ///
    /// `None` means everything left was drawn in the last few frames, so the
    /// cache would rather stay over budget than blank an image on screen.
    fn victim(&self, keep: u64) -> Option<u64> {
        let floor = self.tick.saturating_sub(RECENT_LOADS);
        self.live
            .iter()
            .filter(|(key, (_, tick))| **key != keep && *tick <= floor)
            .min_by_key(|(_, (_, tick))| *tick)
            .map(|(key, _)| *key)
    }

    /// Forgets `key`; returns the bytes it was charged for.
    fn release(&mut self, key: u64) -> usize {
        self.measured.remove(&key);
        let bytes = self.live.remove(&key).map_or(0, |(bytes, _)| bytes);
        self.total = self.total.saturating_sub(bytes);
        bytes
    }
}

/// One load the cache started: its GPUI item and when it was last asked for.
#[derive(Debug)]
struct Load {
    item: ImageCacheItem,
    /// The lookup tick this load was last asked for at.
    seen: u64,
}

/// The window's image cache: decoded bitmaps under a byte budget.
#[derive(Debug)]
pub struct Images {
    /// Loads still fetching or decoding, keyed by source and decode edge.
    loading: HashMap<u64, Load>,
    /// Decoded images the cache owns, keyed the same way.
    ready: HashMap<u64, Arc<RenderImage>>,
    charges: Charges,
    cap: usize,
    /// The lookup clock for `loading`, which is aged separately from drawing.
    load_tick: u64,
}

impl Images {
    /// Installs a cache sized by `XRS_IMAGE_BUDGET_MB` or the default budget.
    pub fn new(cx: &mut App) -> gpui::Entity<Self> {
        let images = cx.new(|_| Self {
            loading: HashMap::new(),
            ready: HashMap::new(),
            charges: Charges::default(),
            cap: budget(),
            load_tick: 0,
        });
        cx.observe_release(&images, |this: &mut Self, cx| {
            for (_, image) in std::mem::take(&mut this.ready) {
                cx.drop_image(image, None);
            }
            this.loading.clear();
            this.charges = Charges::default();
        })
        .detach();
        images
    }

    /// Takes ownership of a freshly decoded image at the edge it is drawn at.
    fn adopt(
        &mut self,
        key: u64,
        image: Arc<RenderImage>,
        edge: u32,
        window: &mut Window,
        cx: &mut App,
    ) -> Arc<RenderImage> {
        let fitted = downscale(&image, edge).unwrap_or_else(|| Arc::clone(&image));
        let bytes = decoded_bytes(&fitted);
        self.charges.charge(key, bytes);
        self.ready.insert(key, Arc::clone(&fitted));
        // The source decoded at CDN size is of no further use: forget it.
        if !Arc::ptr_eq(&image, &fitted) {
            cx.drop_image(image, Some(window));
        }
        while self.charges.over(self.cap) {
            let Some(victim) = self.charges.victim(key) else {
                break;
            };
            if let Some(old) = self.ready.remove(&victim) {
                cx.drop_image(old, Some(window));
            }
            self.charges.release(victim);
        }
        debug!(
            "image cache: {} images, {} loads, {} KiB of {} KiB budget",
            self.ready.len(),
            self.loading.len(),
            self.charges.total / 1024,
            self.cap / 1024
        );
        fitted
    }

    /// Drops the loads that have gone longest without being asked for, so the
    /// load table never holds more than `LOADING_CAPACITY` decodes.
    ///
    /// `keep` is the image the current frame is loading: it is never dropped,
    /// whatever the table's age order says.
    fn trim_loads(&mut self, keep: u64) {
        let seen: Vec<(u64, u64)> = self
            .loading
            .iter()
            .map(|(key, load)| (*key, load.seen))
            .collect();
        for key in stale_loads(&seen, LOADING_CAPACITY, keep) {
            if let Some(load) = self.loading.remove(&key) {
                debug!(
                    "image cache: dropped load {key:?} last asked at {}",
                    load.seen
                );
            }
        }
    }
}

/// The keys to drop from a load table of `(key, last asked)` so at most
/// `capacity` remain: the ones asked for longest ago, never `keep`.
fn stale_loads(loads: &[(u64, u64)], capacity: usize, keep: u64) -> Vec<u64> {
    if loads.len() <= capacity {
        return Vec::new();
    }
    let mut eligible: Vec<(u64, u64)> = loads
        .iter()
        .filter(|(key, _)| *key != keep)
        .copied()
        .collect();
    eligible.sort_by_key(|(_, seen)| *seen);
    eligible
        .into_iter()
        .take(loads.len().saturating_sub(capacity))
        .map(|(key, _)| key)
        .collect()
}

impl ImageCache for Images {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let edge = wanted_edge(resource);
        let key = hash(&(hash(resource), edge));
        self.charges.touch(key);
        if let Some(image) = self.ready.get(&key) {
            return Some(Ok(Arc::clone(image)));
        }
        self.load_tick = self.load_tick.saturating_add(1);
        let tick = self.load_tick;
        let loaded = {
            let load = self.loading.entry(key).or_insert_with(|| Load {
                item: ImageCacheItem::new(resource, cx),
                seen: tick,
            });
            load.seen = tick;
            load.item.use_image(window)
        };
        // A row scrolled away before its image lands leaves the decode here
        // with nobody left to ask for it, so the oldest loads are dropped: a
        // timeline of photos must not keep a bitmap per row it has passed.
        self.trim_loads(key);
        match loaded {
            None => None,
            Some(Err(err)) => Some(Err(err)),
            Some(Ok(image)) => {
                if self.charges.measured(key) {
                    return Some(Ok(image));
                }
                // The fetch is done: the decoded bitmap is ours now, and the
                // loading entry (which held the CDN-sized copy) is dropped.
                self.loading.remove(&key);
                Some(Ok(self.adopt(key, image, edge, window, cx)))
            }
        }
    }
}

/// The budget in bytes: `XRS_IMAGE_BUDGET_MB` overrides the default.
fn budget() -> usize {
    crate::dev_aid::value("XRS_IMAGE_BUDGET_MB")
        .and_then(|value| value.trim().parse::<usize>().ok())
        .map_or(BUDGET_BYTES, |megabytes| {
            megabytes.saturating_mul(1024 * 1024)
        })
}

/// The bytes a decoded image occupies: every frame of it.
fn decoded_bytes(image: &RenderImage) -> usize {
    (0..image.frame_count())
        .filter_map(|frame| {
            let size = image.size(frame);
            let width = usize::try_from(size.width.0).ok()?;
            let height = usize::try_from(size.height.0).ok()?;
            Some(width * height * 4)
        })
        .sum()
}

/// Shrinks a decoded image to `edge` on its longest side.
///
/// Returns `None` when the image already fits, is animated (its frames are
/// left alone) or cannot be read back.
fn downscale(image: &Arc<RenderImage>, edge: u32) -> Option<Arc<RenderImage>> {
    let edge = edge.max(MIN_EDGE);
    let size = image.size(0);
    let width = u32::try_from(size.width.0).ok()?;
    let height = u32::try_from(size.height.0).ok()?;
    if image.frame_count() != 1 || width == 0 || height == 0 || width.max(height) <= edge {
        return None;
    }
    let (target_width, target_height) = fitted(width, height, edge);
    let mut buffer = image::RgbaImage::from_raw(width, height, image.as_bytes(0)?.to_vec())?;
    // GPUI stores frames as RGBA bytes in BGRA order; swap around the resize so
    // the pixels come back in the order the renderer expects.
    for pixel in buffer.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let mut shrunk = image::imageops::resize(
        &buffer,
        target_width,
        target_height,
        image::imageops::FilterType::Triangle,
    );
    for pixel in shrunk.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new([image::Frame::new(shrunk)])))
}

/// The longest-side fit of a `width` x `height` image inside `edge`.
fn fitted(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest == 0 {
        return (1, 1);
    }
    // Fitting never enlarges: an image smaller than the edge keeps its size.
    let scale = edge.min(longest) as f32 / longest as f32;
    // The product is at most the image's own edge, so the cast is exact.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "scaled is a positive fraction of a u32 that is already in range"
    )]
    let scaled = |value: u32| (value as f32 * scale).round().max(1.0) as u32;
    (scaled(width), scaled(height))
}

#[cfg(test)]
mod tests {
    use super::{
        AVATAR_EDGE, Charges, MEDIA_EDGE, RECENT_LOADS, decoded_bytes, downscale, fitted,
        stale_loads,
    };
    use gpui::RenderImage;
    use std::sync::Arc;

    /// An image of one colour, stored the way GPUI stores frames (BGRA bytes in
    /// an RGBA buffer).
    fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Arc<RenderImage> {
        let pixels = usize::try_from(width * height).unwrap_or_default();
        let mut buffer =
            image::RgbaImage::from_raw(width, height, rgba.repeat(pixels)).expect("a full buffer");
        for pixel in buffer.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Arc::new(RenderImage::new([image::Frame::new(buffer)]))
    }

    #[test]
    fn a_photo_decodes_to_the_edge_it_is_drawn_at() {
        let big = solid(1200, 675, [255, 0, 0, 255]);
        assert_eq!(decoded_bytes(&big), 1200 * 675 * 4);
        let small = downscale(&big, MEDIA_EDGE).expect("a smaller copy");
        let size = small.size(0);
        assert_eq!((size.width.0, size.height.0), (1024, 576));
        assert!(decoded_bytes(&small) < decoded_bytes(&big) / 4 * 3);
    }

    #[test]
    fn an_avatar_decodes_near_its_box() {
        let big = solid(400, 400, [0, 255, 0, 255]);
        let small = downscale(&big, AVATAR_EDGE).expect("a smaller copy");
        let size = small.size(0);
        assert_eq!((size.width.0, size.height.0), (128, 128));
    }

    #[test]
    fn the_colours_survive_the_resize() {
        let big = solid(400, 400, [255, 0, 0, 255]);
        let small = downscale(&big, AVATAR_EDGE).expect("a smaller copy");
        let bytes = small.as_bytes(0).expect("pixels");
        // Red in the renderer's order (BGRA) at the first and last pixel.
        assert_eq!(&bytes[0..4], &[0, 0, 255, 255]);
        let last = bytes.len() - 4;
        assert_eq!(&bytes[last..], &[0, 0, 255, 255]);
    }

    #[test]
    fn an_image_that_already_fits_is_left_alone() {
        let small = solid(100, 50, [1, 2, 3, 255]);
        assert!(downscale(&small, MEDIA_EDGE).is_none());
    }

    #[test]
    fn the_longest_side_is_what_fits() {
        assert_eq!(fitted(1200, 675, 1024), (1024, 576));
        assert_eq!(fitted(675, 1200, 1024), (576, 1024));
        assert_eq!(fitted(1, 1, 1024), (1, 1));
    }

    #[test]
    fn the_least_recently_drawn_image_goes_first() {
        let mut charges = Charges::default();
        for key in [1u64, 2, 3] {
            charges.touch(key);
            charges.charge(key, 30);
        }
        // A frame's worth of lookups ages the three out of the recent window.
        for _ in 0..RECENT_LOADS {
            charges.touch(900);
        }
        assert_eq!(charges.victim(900), Some(1));
        charges.touch(1);
        assert_eq!(charges.victim(900), Some(2), "drawing 1 made 2 the oldest");
        assert_eq!(charges.release(2), 30);
        assert!(!charges.over(60), "the cache is back under budget");
    }

    #[test]
    fn images_drawn_this_frame_are_never_evicted() {
        let mut charges = Charges::default();
        for key in 0..3 {
            charges.touch(key);
            charges.charge(key, 10);
        }
        for _ in 0..RECENT_LOADS {
            charges.touch(50);
        }
        assert_eq!(charges.victim(50), Some(0), "only the aged-out image goes");
        charges.release(0);
        // Draw the rest again: nothing is old enough to drop, so the cache
        // stays over budget rather than blanking an image on screen.
        charges.touch(1);
        charges.touch(2);
        assert_eq!(charges.victim(50), None);
    }

    #[test]
    fn the_least_recently_asked_load_is_dropped_first() {
        // Six loads for a capacity of three: the three oldest go, oldest
        // first, and the one being asked for now is never among them.
        let loads = [(10, 1), (11, 2), (12, 3), (13, 4), (14, 5), (15, 6)];
        assert_eq!(stale_loads(&loads, 3, 15), vec![10, 11, 12]);
        // Under the cap nothing goes, however old the entries are.
        assert_eq!(stale_loads(&loads[..3], 3, 12).len(), 0);
        // Re-asking for an old image moves it to the end of the line.
        let reasked = [(10, 9), (11, 2), (12, 3), (13, 4), (14, 5), (15, 6)];
        assert_eq!(stale_loads(&reasked, 3, 15), vec![11, 12, 13]);
    }

    #[test]
    fn measuring_an_image_twice_does_not_double_charge() {
        let mut charges = Charges::default();
        charges.touch(1);
        charges.charge(1, 30);
        charges.charge(1, 30);
        charges.touch(2);
        charges.charge(2, 10);
        assert_eq!(charges.total, 40);
    }
}
