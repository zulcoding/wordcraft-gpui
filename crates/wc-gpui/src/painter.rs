//! PageScene painter (issue #8): paints bridge `PageScene` ops in
//! engine z-order — native `paint_glyph` text, fill/line primitives,
//! clip masks — with hybrid RasterSlots served from an LRU image
//! cache (cap ~64MB, explicit `drop_image` on eviction). Fonts are
//! registered from the FontBridge-settled bytes carried on each run,
//! so twin-family collisions resolve to the rewritten face.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{
    App, Bounds, ContentMask, Corners, Font, FontId, FontStyle, FontWeight, GlyphId, Hsla,
    PathBuilder, Pixels, Point, RenderImage, Rgba, Window, fill, point, px, quad, rgba, size,
};
use smallvec::SmallVec;
use wc_bridge::page_scene::{GlyphRun, OpKind, PageScene, RasterSlot, Rect as SceneRect};

pub const SLOT_CACHE_CAP_BYTES: usize = 64 * 1024 * 1024;

fn hsla(c: wc_bridge::page_scene::Rgba) -> Hsla {
    Rgba {
        r: c.r as f32 / 255.0,
        g: c.g as f32 / 255.0,
        b: c.b as f32 / 255.0,
        a: c.alpha.clamp(0.0, 1.0),
    }
    .into()
}

/// LRU cache with byte cap. Evicted values are queued for explicit
/// disposal (`drain_drops`) instead of silently dropped: GPUI atlas
/// entries must go through `drop_image`.
pub struct LruCache<K, V> {
    cap_bytes: usize,
    total_bytes: usize,
    tick: u64,
    entries: HashMap<K, (V, usize, u64)>,
    drops: Vec<V>,
}

impl<K: Eq + std::hash::Hash + Clone, V: Clone> LruCache<K, V> {
    pub fn new(cap_bytes: usize) -> Self {
        Self {
            cap_bytes,
            total_bytes: 0,
            tick: 0,
            entries: HashMap::new(),
            drops: Vec::new(),
        }
    }

    pub fn get_or_insert(
        &mut self,
        key: K,
        make: impl FnOnce() -> Option<(V, usize)>,
    ) -> Option<V> {
        self.tick += 1;
        if let Some((v, _, used)) = self.entries.get_mut(&key) {
            *used = self.tick;
            return Some(v.clone());
        }
        let (value, bytes) = make()?;
        self.total_bytes += bytes;
        self.entries
            .insert(key.clone(), (value.clone(), bytes, self.tick));
        // Evict least-recently-used until under cap; never the entry
        // just inserted (a single oversize slot stays, alone).
        while self.total_bytes > self.cap_bytes && self.entries.len() > 1 {
            let victim = self
                .entries
                .iter()
                .filter(|(k, _)| **k != key)
                .min_by_key(|(_, (_, _, used))| *used)
                .map(|(k, _)| k.clone());
            let Some(victim) = victim else { break };
            if let Some((v, b, _)) = self.entries.remove(&victim) {
                self.total_bytes -= b;
                self.drops.push(v);
            }
        }
        Some(value)
    }

    pub fn drain_drops(&mut self) -> Vec<V> {
        std::mem::take(&mut self.drops)
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn clear(&mut self) {
        for (_, (v, _, _)) in self.entries.drain() {
            self.drops.push(v);
        }
        self.total_bytes = 0;
    }
}

/// (page, op z_index, quantized scale) — scale quantized to 1/20 so
/// discrete zoom steps share entries and continuous resize cannot
/// thrash the atlas.
pub type SlotKey = (usize, usize, i32);

pub fn quantize_scale(scale: f32) -> i32 {
    (scale * 20.0).round() as i32
}

/// Raw slot raster from the shell: premultiplied BGRA8 (GPUI
/// RenderImage order), row-major.
pub struct SlotRaster {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Where a page scene lands in the window.
#[derive(Clone, Copy)]
pub struct PaintTarget {
    pub page: usize,
    pub origin: Point<Pixels>,
    /// Window px per page point (zoom).
    pub scale: f32,
}

#[derive(Default)]
pub struct PaintStats {
    pub glyphs: usize,
    pub glyph_errors: usize,
    pub fills: usize,
    pub lines: usize,
    pub slots_painted: usize,
    pub slots_placeholder: usize,
}

pub struct Painter {
    fonts: HashMap<(String, u32, bool), FontId>,
    registered: HashSet<(String, u32, bool)>,
    slots: LruCache<SlotKey, Arc<RenderImage>>,
}

impl Default for Painter {
    fn default() -> Self {
        Self::new()
    }
}

impl Painter {
    pub fn new() -> Self {
        Self {
            fonts: HashMap::new(),
            registered: HashSet::new(),
            slots: LruCache::new(SLOT_CACHE_CAP_BYTES),
        }
    }

    pub fn slot_cache_bytes(&self) -> usize {
        self.slots.total_bytes()
    }

    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    /// Flush evicted slot images through GPUI `drop_image`.
    pub fn flush_drops(&mut self, cx: &mut App) {
        for img in self.slots.drain_drops() {
            cx.drop_image(img, None);
        }
    }

    pub fn clear_slots(&mut self, cx: &mut App) {
        self.slots.clear();
        self.flush_drops(cx);
    }

    fn font_id(&mut self, cx: &mut App, run: &GlyphRun) -> FontId {
        let key = (run.gpui_family.clone(), run.weight.to_bits(), run.italic);
        if let Some(id) = self.fonts.get(&key) {
            return *id;
        }
        if self.registered.insert(key.clone()) {
            // Settled bytes: original face, or SFNT-rewritten copy
            // whose name table carries the synthetic family.
            let fonts = vec![Cow::Owned((*run.font_bytes).clone())];
            if let Err(e) = cx.text_system().add_fonts(fonts) {
                eprintln!("add_fonts {} failed: {e:?}", run.gpui_family);
            }
        }
        let font = Font {
            family: run.gpui_family.clone().into(),
            features: Default::default(),
            fallbacks: None,
            weight: FontWeight(run.weight),
            style: if run.italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
        };
        let id = cx.text_system().resolve_font(&font);
        self.fonts.insert(key, id);
        id
    }

    /// Paint one page scene at `origin` (page top-left, window px),
    /// `scale` px per page point. `slot_source` rasterizes a hybrid
    /// slot on cache miss (shell crops the engine page raster);
    /// `None` paints an honest placeholder outline.
    pub fn paint_scene(
        &mut self,
        window: &mut Window,
        cx: &mut App,
        scene: &PageScene,
        target: PaintTarget,
        slot_source: &mut dyn FnMut(&RasterSlot, f32) -> Option<SlotRaster>,
    ) -> PaintStats {
        let PaintTarget {
            page,
            origin,
            scale,
        } = target;
        let mut stats = PaintStats::default();
        for op in &scene.ops {
            let clip = op.clip.map(|c| ContentMask {
                bounds: rect_bounds(origin, scale, c),
            });
            let mut paint =
                |window: &mut Window, cx: &mut App, stats: &mut PaintStats| match &op.kind {
                    OpKind::Fill(f) => {
                        window.paint_quad(fill(rect_bounds(origin, scale, f.rect), hsla(f.color)));
                        stats.fills += 1;
                    }
                    OpKind::Line(l) => {
                        let mut b = PathBuilder::stroke(px((l.width * scale).max(0.75)));
                        b.move_to(pt(origin, scale, l.x0, l.y0));
                        b.line_to(pt(origin, scale, l.x1, l.y1));
                        if let Ok(path) = b.build() {
                            window.paint_path(path, hsla(l.color));
                        }
                        stats.lines += 1;
                    }
                    OpKind::GlyphRun(run) => {
                        let fid = self.font_id(cx, run);
                        let color = hsla(run.color);
                        for (gid, x, y) in &run.glyphs {
                            match window.paint_glyph(
                                pt(origin, scale, *x, *y),
                                fid,
                                GlyphId(*gid),
                                px(run.size * scale),
                                color,
                            ) {
                                Ok(()) => stats.glyphs += 1,
                                Err(_) => stats.glyph_errors += 1,
                            }
                        }
                    }
                    OpKind::RasterSlot(slot) => {
                        let Some(rect) = slot.rect else {
                            stats.slots_placeholder += 1;
                            return;
                        };
                        let bounds = rect_bounds(origin, scale, rect);
                        let key = (page, op.z_index, quantize_scale(scale));
                        let image = self.slots.get_or_insert(key, || {
                            let r = slot_source(slot, scale)?;
                            let bytes = r.bgra.len();
                            let buf = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(
                                r.width, r.height, r.bgra,
                            )?;
                            Some((
                                Arc::new(RenderImage::new(SmallVec::from_vec(vec![
                                    image::Frame::new(buf),
                                ]))),
                                bytes,
                            ))
                        });
                        match image {
                            Some(img) => {
                                let _ = window.paint_image(
                                    bounds,
                                    bounds,
                                    Corners::default(),
                                    img,
                                    0,
                                    false,
                                );
                                stats.slots_painted += 1;
                            }
                            None => {
                                window.paint_quad(quad(
                                    bounds,
                                    Corners::default(),
                                    rgba(0xff880022),
                                    px(1.0),
                                    rgba(0xff8800aa),
                                    gpui::BorderStyle::default(),
                                ));
                                stats.slots_placeholder += 1;
                            }
                        }
                    }
                };
            match clip {
                Some(mask) => {
                    window.with_content_mask(Some(mask), |window| paint(window, cx, &mut stats))
                }
                None => paint(window, cx, &mut stats),
            }
        }
        stats
    }
}

fn pt(origin: Point<Pixels>, scale: f32, x: f32, y: f32) -> Point<Pixels> {
    point(origin.x + px(x * scale), origin.y + px(y * scale))
}

fn rect_bounds(origin: Point<Pixels>, scale: f32, r: SceneRect) -> Bounds<Pixels> {
    Bounds {
        origin: pt(origin, scale, r.x, r.y),
        size: size(px(r.w * scale), px(r.h * scale)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_evicts_oldest_and_queues_drops() {
        let mut c: LruCache<u32, u32> = LruCache::new(100);
        c.get_or_insert(1, || Some((10, 60)));
        c.get_or_insert(2, || Some((20, 60))); // 120 > cap: evict 1
        assert_eq!(c.len(), 1);
        assert_eq!(c.total_bytes(), 60);
        assert_eq!(c.drain_drops(), vec![10]);
        // Touch 2, add 3: 2 is now oldest? No—3 newest, 2 evicted.
        c.get_or_insert(2, || None);
        c.get_or_insert(3, || Some((30, 60)));
        assert_eq!(c.drain_drops(), vec![20]);
        assert!(c.get_or_insert(3, || None).is_some(), "hit, no remake");
    }

    #[test]
    fn lru_oversize_single_entry_stays() {
        let mut c: LruCache<u32, u32> = LruCache::new(10);
        assert_eq!(c.get_or_insert(1, || Some((1, 999))), Some(1));
        assert_eq!(c.len(), 1);
        assert!(c.drain_drops().is_empty());
        c.clear();
        assert_eq!(c.drain_drops(), vec![1]);
        assert_eq!(c.len(), 0);
    }

    #[test]
    fn scale_quantization() {
        assert_eq!(quantize_scale(1.0), 20);
        assert_eq!(quantize_scale(1.02), quantize_scale(1.0));
        assert_ne!(quantize_scale(1.25), quantize_scale(1.0));
    }
}
