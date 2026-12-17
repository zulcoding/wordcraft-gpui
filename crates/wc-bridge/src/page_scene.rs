//! PageScene extraction (issue #7): engine `page_display()` Draw items
//! -> POD scene the GPUI painter consumes. Native glyph runs carry
//! engine glyph ids + positions verbatim (drift 0px, Gate E); anything
//! GPUI cannot paint natively becomes a RasterSlot for per-object /
//! per-run micro-raster (Step 1 PARTIAL hybrid contract). Stats record
//! native vs fallback share so real documents can be audited against
//! the ~15-20% fallback concern.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use wordcraft_engine::layout::display::{Draw, Stroke};

use crate::font_bridge::{FaceKey, FallbackReason, FontBridge, RunClass, RunTraits, classify};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub alpha: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// One native glyph run: paint with GPUI `paint_glyph` at engine
/// positions. `gpui_family` is the FontBridge-resolved family name
/// (synthetic `__wc_<hash>` on twin-family collision).
#[derive(Clone, Debug)]
pub struct GlyphRun {
    pub face_id: u32,
    pub gpui_family: String,
    /// Exact settled bytes to register under `gpui_family` via GPUI
    /// `add_fonts` (original face bytes, or SFNT-rewritten copy on
    /// twin-family collision). Arc shared per face; carrying it
    /// keeps the registration linked to the op even if the scene
    /// outlives the bridge.
    pub font_bytes: Arc<Vec<u8>>,
    pub weight: f32,
    pub italic: bool,
    pub size: f32,
    /// (glyph id, x, baseline y) in page points, engine order.
    pub glyphs: Vec<(u32, f32, f32)>,
    pub color: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotKind {
    FallbackRun,
    /// Turned/Rotated subtree collapsed to one slot: GPUI paint_glyph
    /// has no rotation; painting children unrotated would be wrong.
    Rotated,
    Image,
    Shape,
    Ink,
    Path,
    Art,
    Mark,
    /// The document watermark (batch 52): the
    /// engine's `page_display` never carries it
    /// (only its raster/PDF paint it), so the
    /// bridge puts it under every other op as
    /// one hybrid slot and the slot raster
    /// extracts its ink alone — GPUI
    /// `paint_glyph` can neither turn nor
    /// stretch a run the way the watermark
    /// frame does. Fully painted by the slot,
    /// so it is not an unsupported element.
    Watermark,
}

/// Hybrid raster slot: painted via cached `paint_image` by the GPUI
/// layer. `rect` is the page-point bounds when the Draw item carries
/// one; fallback runs compute bounds from glyph positions + size.
#[derive(Clone, Debug)]
pub struct RasterSlot {
    pub kind: SlotKind,
    pub rect: Option<Rect>,
    /// Fallback reasons for FallbackRun slots; empty otherwise.
    pub reasons: Vec<crate::font_bridge::FallbackReason>,
}

#[derive(Clone, Copy, Debug)]
pub struct FillRect {
    pub rect: Rect,
    pub color: Rgba,
}

/// Line stroke style (batch 17), mirroring the engine's
/// `Stroke` one-to-one. Dropping it — as extraction did
/// before — painted every line solid: spelling squiggles
/// (`Wave`, red) and grammar marks (`Double`, blue) came
/// out as straight underlines, indistinguishable from a
/// formatted underline, and dashed/dotted borders lost
/// their pattern. The painter now draws each style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineStroke {
    #[default]
    Solid,
    Dotted,
    Dashed,
    Double,
    Triple,
    /// Spelling squiggle.
    Wave,
    BorderDotted,
    BorderDashed,
    BorderDotDash,
}

impl From<Stroke> for LineStroke {
    fn from(stroke: Stroke) -> Self {
        match stroke {
            Stroke::Solid => LineStroke::Solid,
            Stroke::Dotted => LineStroke::Dotted,
            Stroke::Dashed => LineStroke::Dashed,
            Stroke::Double => LineStroke::Double,
            Stroke::Triple => LineStroke::Triple,
            Stroke::Wave => LineStroke::Wave,
            Stroke::BorderDotted => LineStroke::BorderDotted,
            Stroke::BorderDashed => LineStroke::BorderDashed,
            Stroke::BorderDotDash => LineStroke::BorderDotDash,
        }
    }
}

impl LineStroke {
    /// Dash/gap lengths in line widths, alternating, for
    /// the dashed styles; `None` for solid/wave/double/
    /// triple. Same patterns the engine's rasterizer uses
    /// (`Stroke::dashes`), so native and hybrid painting
    /// agree.
    pub fn dashes(self) -> Option<&'static [f32]> {
        match self {
            LineStroke::Dotted => Some(&[1.0, 2.0]),
            LineStroke::Dashed => Some(&[4.0, 2.0]),
            LineStroke::BorderDotted => Some(&[1.0, 1.0]),
            LineStroke::BorderDashed => Some(&[3.0, 1.0]),
            LineStroke::BorderDotDash => Some(&[3.0, 1.0, 1.0, 1.0]),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LineSeg {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub width: f32,
    pub color: Rgba,
    pub stroke: LineStroke,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SceneStats {
    pub native_runs: usize,
    pub native_glyphs: usize,
    pub fallback_runs: usize,
    pub fallback_glyphs: usize,
    pub raster_slots: usize,
    pub fills: usize,
    pub lines: usize,
}

impl SceneStats {
    /// Share of glyphs painted natively, 0.0-1.0 (1.0 when no glyphs).
    pub fn native_glyph_share(&self) -> f32 {
        let total = self.native_glyphs + self.fallback_glyphs;
        if total == 0 {
            1.0
        } else {
            self.native_glyphs as f32 / total as f32
        }
    }
}

/// One paint operation in engine z-order. Painter MUST paint `ops`
/// in Vec order (== ascending `z_index` == engine Draw order);
/// grouping by kind would break layering. `clip` is the intersected
/// Clip rect enclosing this op; painter masks to it. Rotated
/// subtrees never reach here as glyphs (collapsed to RasterSlot).
#[derive(Clone, Debug)]
pub struct SceneOp {
    pub z_index: usize,
    pub clip: Option<Rect>,
    pub kind: OpKind,
}

#[derive(Clone, Debug)]
pub enum OpKind {
    GlyphRun(GlyphRun),
    Fill(FillRect),
    Line(LineSeg),
    RasterSlot(RasterSlot),
}

#[derive(Clone, Debug, Default)]
pub struct PageScene {
    pub ops: Vec<SceneOp>,
    pub stats: SceneStats,
}

impl PageScene {
    pub fn glyph_runs(&self) -> impl Iterator<Item = &GlyphRun> {
        self.ops.iter().filter_map(|op| match &op.kind {
            OpKind::GlyphRun(r) => Some(r),
            _ => None,
        })
    }
    pub fn lines(&self) -> impl Iterator<Item = &LineSeg> {
        self.ops.iter().filter_map(|op| match &op.kind {
            OpKind::Line(l) => Some(l),
            _ => None,
        })
    }
    pub fn raster_slots(&self) -> impl Iterator<Item = &RasterSlot> {
        self.ops.iter().filter_map(|op| match &op.kind {
            OpKind::RasterSlot(r) => Some(r),
            _ => None,
        })
    }
    fn push(&mut self, clip: Option<Rect>, kind: OpKind) {
        let z_index = self.ops.len();
        self.ops.push(SceneOp {
            z_index,
            clip,
            kind,
        });
    }
}

fn rgba(c: wordcraft_engine::doc::props::Rgb, alpha: f32) -> Rgba {
    Rgba {
        r: c.0,
        g: c.1,
        b: c.2,
        alpha,
    }
}

/// Extract a scene from one page's Draw items, classifying runs via
/// the FontBridge (which also registers faces / detects collisions).
pub fn extract(draws: &[Draw], bridge: &mut FontBridge) -> PageScene {
    extract_with_underlay(draws, bridge, None)
}

/// Extract with one raster slot under every
/// Draw item (batch 52, the watermark): it
/// takes z-index 0, so the painter lays it
/// over the paper and under the header, body,
/// and every fill and glyph — the engine
/// raster's own order (paper, page picture,
/// watermark, page layers).
pub fn extract_with_underlay(
    draws: &[Draw],
    bridge: &mut FontBridge,
    underlay: Option<RasterSlot>,
) -> PageScene {
    let mut scene = PageScene::default();
    if let Some(slot) = underlay {
        scene.push(None, OpKind::RasterSlot(slot));
    }
    extract_into(draws, bridge, None, &mut scene);
    for op in &scene.ops {
        match &op.kind {
            OpKind::RasterSlot(_) => scene.stats.raster_slots += 1,
            OpKind::Fill(_) => scene.stats.fills += 1,
            OpKind::Line(_) => scene.stats.lines += 1,
            OpKind::GlyphRun(_) => {}
        }
    }
    scene
}

fn extract_into(
    draws: &[Draw],
    bridge: &mut FontBridge,
    clip: Option<Rect>,
    scene: &mut PageScene,
) {
    for d in draws {
        match d {
            Draw::Glyphs {
                face,
                size,
                glyphs,
                color,
                alpha,
                synth_bold,
                synth_italic,
                x_scale,
                ..
            } => {
                // Identity memoized per face id: hashing the whole
                // face happens once per face, not once per run.
                let key = bridge.face_identity(face.id(), || {
                    FaceKey::from_fields(
                        &face.family,
                        &face.style,
                        face.weight,
                        face.italic,
                        face.index(),
                        face.coords.clone(),
                        face.has_color_glyphs(),
                        face.data(),
                    )
                });
                let traits = RunTraits {
                    synth_bold: *synth_bold,
                    synth_italic: *synth_italic,
                    x_scale: *x_scale,
                };
                // Settle registration BEFORE emitting a native op:
                // a collision whose rewrite is impossible must fall
                // back here, never commit native + native stats for
                // a family GPUI cannot register.
                let native = match classify(&key, traits) {
                    RunClass::NativeGlyph => match bridge.settle_registration(&key, face.data()) {
                        Some(settled) => Ok(settled),
                        None => Err(vec![FallbackReason::RegistrationUnavailable]),
                    },
                    RunClass::FallbackRaster(reasons) => Err(reasons),
                };
                match native {
                    Ok(settled) => {
                        scene.stats.native_runs += 1;
                        scene.stats.native_glyphs += glyphs.len();
                        scene.push(
                            clip,
                            OpKind::GlyphRun(GlyphRun {
                                face_id: face.id(),
                                gpui_family: settled.registration.gpui_family,
                                font_bytes: settled.bytes,
                                weight: face.weight,
                                italic: face.italic,
                                size: *size,
                                glyphs: glyphs.clone(),
                                color: rgba(*color, *alpha),
                            }),
                        );
                    }
                    Err(reasons) => {
                        scene.stats.fallback_runs += 1;
                        scene.stats.fallback_glyphs += glyphs.len();
                        scene.push(
                            clip,
                            OpKind::RasterSlot(RasterSlot {
                                kind: SlotKind::FallbackRun,
                                rect: run_bounds(glyphs, *size),
                                reasons,
                            }),
                        );
                    }
                }
            }
            Draw::Fill {
                rect, color, alpha, ..
            } => scene.push(
                clip,
                OpKind::Fill(FillRect {
                    rect: Rect {
                        x: rect.x,
                        y: rect.y,
                        w: rect.w,
                        h: rect.h,
                    },
                    color: rgba(*color, *alpha),
                }),
            ),
            Draw::Line {
                x0,
                y0,
                x1,
                y1,
                width,
                color,
                stroke,
                alpha,
                ..
            } => scene.push(
                clip,
                OpKind::Line(LineSeg {
                    x0: *x0,
                    y0: *y0,
                    x1: *x1,
                    y1: *y1,
                    width: *width,
                    color: rgba(*color, *alpha),
                    stroke: LineStroke::from(*stroke),
                }),
            ),
            Draw::Image { rect, .. } => scene.push(
                clip,
                OpKind::RasterSlot(RasterSlot {
                    kind: SlotKind::Image,
                    rect: Some(Rect {
                        x: rect.x,
                        y: rect.y,
                        w: rect.w,
                        h: rect.h,
                    }),
                    reasons: vec![],
                }),
            ),
            Draw::Shape { rect, .. } => scene.push(
                clip,
                OpKind::RasterSlot(RasterSlot {
                    kind: SlotKind::Shape,
                    rect: Some(Rect {
                        x: rect.x,
                        y: rect.y,
                        w: rect.w,
                        h: rect.h,
                    }),
                    reasons: vec![],
                }),
            ),
            Draw::Ink { .. } => scene.push(
                clip,
                OpKind::RasterSlot(RasterSlot {
                    kind: SlotKind::Ink,
                    rect: None,
                    reasons: vec![],
                }),
            ),
            Draw::Path { .. } => scene.push(
                clip,
                OpKind::RasterSlot(RasterSlot {
                    kind: SlotKind::Path,
                    rect: None,
                    reasons: vec![],
                }),
            ),
            Draw::Art { .. } => scene.push(
                clip,
                OpKind::RasterSlot(RasterSlot {
                    kind: SlotKind::Art,
                    rect: None,
                    reasons: vec![],
                }),
            ),
            Draw::Mark { .. } | Draw::MarkText { .. } => scene.push(
                clip,
                OpKind::RasterSlot(RasterSlot {
                    kind: SlotKind::Mark,
                    rect: None,
                    reasons: vec![],
                }),
            ),
            // Figure is grouping only: children keep z-order/clip.
            Draw::Figure { draws, .. } => extract_into(draws, bridge, clip, scene),
            // Turned/Rotated: collapse subtree to ONE raster slot.
            // Recursing would paint glyphs unrotated, silently wrong.
            Draw::Turned { items, .. } | Draw::Rotated { items, .. } => {
                scene.stats.fallback_glyphs += count_glyphs(items);
                scene.push(
                    clip,
                    OpKind::RasterSlot(RasterSlot {
                        kind: SlotKind::Rotated,
                        rect: subtree_bounds(items),
                        reasons: vec![],
                    }),
                );
            }
            // Clip rect carried on enclosed ops, intersected outer.
            Draw::Clip { rect, items } => {
                let inner = Rect {
                    x: rect.x,
                    y: rect.y,
                    w: rect.w,
                    h: rect.h,
                };
                let merged = Some(match clip {
                    Some(outer) => intersect(outer, inner),
                    None => inner,
                });
                extract_into(items, bridge, merged, scene);
            }
        }
    }
}

fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    Rect {
        x,
        y,
        w: ((a.x + a.w).min(b.x + b.w) - x).max(0.0),
        h: ((a.y + a.h).min(b.y + b.h) - y).max(0.0),
    }
}

fn count_glyphs(draws: &[Draw]) -> usize {
    draws
        .iter()
        .map(|d| match d {
            Draw::Glyphs { glyphs, .. } => glyphs.len(),
            Draw::Figure { draws, .. }
            | Draw::Turned { items: draws, .. }
            | Draw::Rotated { items: draws, .. }
            | Draw::Clip { items: draws, .. } => count_glyphs(draws),
            _ => 0,
        })
        .sum()
}

/// Approx page bounds of collapsed subtree (union, untransformed;
/// slot rasterizer re-derives exact bounds from engine).
fn subtree_bounds(draws: &[Draw]) -> Option<Rect> {
    let mut acc: Option<Rect> = None;
    for d in draws {
        let r = match d {
            Draw::Glyphs { glyphs, size, .. } => run_bounds(glyphs, *size),
            Draw::Fill { rect, .. } | Draw::Image { rect, .. } | Draw::Shape { rect, .. } => {
                Some(Rect {
                    x: rect.x,
                    y: rect.y,
                    w: rect.w,
                    h: rect.h,
                })
            }
            Draw::Figure { draws, .. }
            | Draw::Turned { items: draws, .. }
            | Draw::Rotated { items: draws, .. }
            | Draw::Clip { items: draws, .. } => subtree_bounds(draws),
            _ => None,
        };
        if let Some(r) = r {
            acc = Some(match acc {
                None => r,
                Some(a) => {
                    let x = a.x.min(r.x);
                    let y = a.y.min(r.y);
                    Rect {
                        x,
                        y,
                        w: (a.x + a.w).max(r.x + r.w) - x,
                        h: (a.y + a.h).max(r.y + r.h) - y,
                    }
                }
            });
        }
    }
    acc
}

fn run_bounds(glyphs: &[(u32, f32, f32)], size: f32) -> Option<Rect> {
    if glyphs.is_empty() {
        return None;
    }
    let min_x = glyphs.iter().map(|g| g.1).fold(f32::INFINITY, f32::min);
    let max_x = glyphs.iter().map(|g| g.1).fold(f32::NEG_INFINITY, f32::max);
    let baseline = glyphs[0].2;
    Some(Rect {
        x: min_x,
        y: baseline - size,
        w: (max_x - min_x) + size,
        h: size * 1.4,
    })
}

/// Most scenes retained at once (batch 15): the viewport paints
/// visible pages ±1, so 16 keeps several screens of scrollback
/// hot while a 46-page document (or the unsupported-element
/// scan walking it) cannot pin every page's scene in memory.
pub const SCENE_CACHE_CAP: usize = 16;

/// Hit/miss accounting for the scene cache (batch 15), so the
/// bench and tests report measured cache behaviour instead of
/// asserting it from the design.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneCacheStats {
    pub hits: u64,
    pub misses: u64,
    pub entries: usize,
}

/// Arc scene cache keyed by (page, page_revision): repaint/scroll hits
/// reuse the extracted scene; a revision bump re-extracts only that
/// page. Caller supplies the engine revision for the page.
/// LRU-capped at [`SCENE_CACHE_CAP`] entries.
#[derive(Default)]
pub struct SceneCache {
    entries: HashMap<(usize, u64), Arc<PageScene>>,
    /// Least-recently-used first; every hit/insert moves its key
    /// to the back.
    order: VecDeque<(usize, u64)>,
    hits: u64,
    misses: u64,
}

impl SceneCache {
    pub fn new() -> Self {
        Self::default()
    }

    fn touch(&mut self, key: (usize, u64)) {
        if let Some(pos) = self.order.iter().position(|k| *k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key);
    }

    /// Cached scene for exactly this (page, revision), if any.
    /// Callers must check this BEFORE building the page's draw
    /// list: a hit that still pays `page_display` is not a hit
    /// (batch 15 audit — every repaint, caret blink included,
    /// used to rebuild draws for the visible pages).
    pub fn get(&mut self, page: usize, page_revision: u64) -> Option<Arc<PageScene>> {
        let key = (page, page_revision);
        let scene = self.entries.get(&key).map(Arc::clone);
        match &scene {
            Some(_) => {
                self.hits += 1;
                self.touch(key);
            }
            None => self.misses += 1,
        }
        scene
    }

    /// Cached scene without hit/miss accounting or LRU touch:
    /// the unsupported-element scan peeks so its bookkeeping
    /// never inflates the paint path's cache statistics.
    pub fn peek(&self, page: usize, page_revision: u64) -> Option<Arc<PageScene>> {
        self.entries.get(&(page, page_revision)).map(Arc::clone)
    }

    pub fn get_or_extract(
        &mut self,
        page: usize,
        page_revision: u64,
        draws: &[Draw],
        bridge: &mut FontBridge,
        underlay: Option<RasterSlot>,
    ) -> Arc<PageScene> {
        // Direct lookup, not `get`: the caller already counted
        // this miss via `get` before building draws, and one
        // cold page must not count as two misses.
        if let Some(scene) = self.entries.get(&(page, page_revision)) {
            let scene = Arc::clone(scene);
            self.touch((page, page_revision));
            return scene;
        }
        // Drop stale revisions of this page so the cache cannot grow
        // unboundedly while typing.
        self.entries.retain(|(p, _), _| *p != page);
        self.order.retain(|(p, _)| *p != page);
        let scene = Arc::new(extract_with_underlay(draws, bridge, underlay));
        let key = (page, page_revision);
        self.entries.insert(key, Arc::clone(&scene));
        self.touch(key);
        // LRU cap: evict least-recently-used pages (never the
        // one just inserted, which is at the back).
        while self.entries.len() > SCENE_CACHE_CAP {
            let Some(victim) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&victim);
        }
        scene
    }

    pub fn stats(&self) -> SceneCacheStats {
        SceneCacheStats {
            hits: self.hits,
            misses: self.misses,
            entries: self.entries.len(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wordcraft_engine::layout::display::{DisplayOptions, page_display};
    use wordcraft_engine::{Session, sample};

    fn sample_draws() -> Vec<Draw> {
        let mut s = Session::new(sample::sample_document());
        let lay = s.layout();
        page_display(&s.doc, &lay.pages[0], &DisplayOptions::default())
    }

    #[test]
    fn sample_page_extracts_native_with_stats() {
        let draws = sample_draws();
        let mut bridge = FontBridge::new();
        let scene = extract(&draws, &mut bridge);
        assert!(scene.stats.native_runs > 0, "stats: {:?}", scene.stats);
        assert!(scene.stats.native_glyphs > 0);
        assert_eq!(scene.stats.native_runs, scene.glyph_runs().count());
        assert!(
            scene.stats.native_glyph_share() > 0.9,
            "stats: {:?}",
            scene.stats
        );
        assert!(scene.stats.fills + scene.stats.lines > 0);
    }

    #[test]
    fn cache_hits_same_revision_and_evicts_stale() {
        let draws = sample_draws();
        let mut bridge = FontBridge::new();
        let mut cache = SceneCache::new();
        let a = cache.get_or_extract(0, 1, &draws, &mut bridge, None);
        let b = cache.get_or_extract(0, 1, &draws, &mut bridge, None);
        assert!(Arc::ptr_eq(&a, &b));
        let c = cache.get_or_extract(0, 2, &draws, &mut bridge, None);
        assert!(!Arc::ptr_eq(&a, &c));
        assert_eq!(cache.len(), 1, "stale revision evicted");
    }

    #[test]
    fn cache_get_before_extract_and_stats() {
        let draws = sample_draws();
        let mut bridge = FontBridge::new();
        let mut cache = SceneCache::new();
        assert!(cache.get(0, 1).is_none(), "cold cache misses");
        let a = cache.get_or_extract(0, 1, &draws, &mut bridge, None);
        let b = cache.get(0, 1).expect("warm cache hits without draws");
        assert!(Arc::ptr_eq(&a, &b));
        assert!(cache.get(0, 2).is_none(), "stale revision is not a hit");
        let stats = cache.stats();
        assert_eq!(stats.entries, 1);
        assert!(stats.hits >= 1 && stats.misses >= 2, "{stats:?}");
    }

    #[test]
    fn cache_lru_cap_evicts_least_recently_used() {
        let draws = sample_draws();
        let mut bridge = FontBridge::new();
        let mut cache = SceneCache::new();
        for page in 0..SCENE_CACHE_CAP {
            cache.get_or_extract(page, 1, &draws, &mut bridge, None);
        }
        // Touch page 0 so page 1 becomes least-recently-used.
        assert!(cache.get(0, 1).is_some());
        cache.get_or_extract(SCENE_CACHE_CAP, 1, &draws, &mut bridge, None);
        assert_eq!(cache.len(), SCENE_CACHE_CAP, "cap holds");
        assert!(cache.get(0, 1).is_some(), "recently used page kept");
        assert!(cache.get(1, 1).is_none(), "LRU page evicted");
    }

    #[test]
    fn native_share_math() {
        let s = SceneStats {
            native_glyphs: 90,
            fallback_glyphs: 10,
            ..Default::default()
        };
        assert!((s.native_glyph_share() - 0.9).abs() < 1e-6);
        assert_eq!(SceneStats::default().native_glyph_share(), 1.0);
    }
    fn first_glyph_and_fill() -> (Draw, Draw) {
        let draws = sample_draws();
        let glyph = draws
            .iter()
            .find(|d| matches!(d, Draw::Glyphs { .. }))
            .unwrap()
            .clone();
        let fill = draws
            .iter()
            .find(|d| matches!(d, Draw::Fill { .. }))
            .unwrap()
            .clone();
        (glyph, fill)
    }

    #[test]
    fn ops_preserve_engine_z_order() {
        let (glyph, fill) = first_glyph_and_fill();
        // Fill UNDER glyph UNDER fill: grouping by kind would break it.
        let draws = vec![fill.clone(), glyph, fill];
        let scene = extract(&draws, &mut FontBridge::new());
        let kinds: Vec<&str> = scene
            .ops
            .iter()
            .map(|op| match &op.kind {
                OpKind::Fill(_) => "fill",
                OpKind::GlyphRun(_) => "glyph",
                OpKind::Line(_) => "line",
                OpKind::RasterSlot(_) => "slot",
            })
            .collect();
        assert_eq!(kinds, ["fill", "glyph", "fill"]);
        assert!(scene.ops.iter().enumerate().all(|(i, op)| op.z_index == i));
        assert!(scene.ops.iter().all(|op| op.clip.is_none()));
    }

    #[test]
    fn turned_subtree_collapses_to_one_rotated_slot() {
        use wordcraft_engine::doc::props::TextDirection;
        let (glyph, fill) = first_glyph_and_fill();
        let draws = vec![
            fill,
            Draw::Turned {
                x: 0.0,
                y: 0.0,
                turn: TextDirection::Down,
                items: vec![glyph],
            },
        ];
        let scene = extract(&draws, &mut FontBridge::new());
        assert_eq!(scene.ops.len(), 2, "fill + one collapsed slot");
        assert_eq!(scene.glyph_runs().count(), 0, "no unrotated glyphs leak");
        let slot = scene.raster_slots().next().unwrap();
        assert_eq!(slot.kind, SlotKind::Rotated);
        assert!(slot.rect.is_some());
        assert!(scene.stats.fallback_glyphs > 0);
        assert_eq!(scene.stats.native_glyphs, 0);
    }

    #[test]
    fn clip_rect_carried_and_intersected() {
        let (glyph, fill) = first_glyph_and_fill();
        let rect = match &fill {
            Draw::Fill { rect, .. } => *rect,
            _ => unreachable!(),
        };
        // Outer clip = fill rect; inner clip shifted +10x: enclosed
        // glyph op must carry the intersection, sibling fill none.
        let mut inner = rect;
        inner.x += 10.0;
        let draws = vec![
            fill,
            Draw::Clip {
                rect,
                items: vec![Draw::Clip {
                    rect: inner,
                    items: vec![glyph],
                }],
            },
        ];
        let scene = extract(&draws, &mut FontBridge::new());
        assert_eq!(scene.ops.len(), 2);
        assert!(scene.ops[0].clip.is_none());
        let clip = scene.ops[1].clip.expect("clip carried");
        assert!(
            (clip.x - (rect.x + 10.0)).abs() < 0.01,
            "{clip:?} vs {rect:?}"
        );
        assert!((clip.w - (rect.w - 10.0)).abs() < 0.01);
        assert!((clip.y - rect.y).abs() < 0.01 && (clip.h - rect.h).abs() < 0.01);
    }

    #[test]
    fn unavailable_collision_rewrite_falls_back_to_raster_slot() {
        // Regression (Dot PR17 P2): extraction must not commit a
        // native op + native stats for a collision face whose SFNT
        // rewrite is impossible. Settle that identity unavailable
        // first (twin key, malformed bytes), then extract its runs.
        let (glyph, _) = first_glyph_and_fill();
        let (family, style, weight, italic, data) = match &glyph {
            Draw::Glyphs { face, .. } => (
                face.family.clone(),
                face.style.clone(),
                face.weight,
                face.italic,
                face.data().to_vec(),
            ),
            _ => unreachable!(),
        };
        let mut bridge = FontBridge::new();
        // Another face already owns family+weight+style.
        let owner = FaceKey {
            family: family.clone(),
            style: style.clone(),
            weight,
            italic,
            index: 0,
            coords: vec![],
            has_color_glyphs: false,
            data_hash: 0x0bad_f00d,
        };
        assert!(!bridge.register(&owner).collision);
        let twin = FaceKey::from_fields(&family, &style, weight, italic, 0, vec![], false, &data);
        assert!(
            bridge.settle_registration(&twin, b"ttcf garbage").is_none(),
            "collision rewrite unavailable"
        );
        let scene = extract(&[glyph.clone(), glyph], &mut bridge);
        assert_eq!(scene.glyph_runs().count(), 0, "no native op committed");
        assert_eq!(scene.stats.native_runs, 0);
        assert_eq!(scene.stats.native_glyphs, 0);
        assert_eq!(scene.stats.fallback_runs, 2, "cached outcome reused");
        assert!(scene.stats.fallback_glyphs > 0);
        for slot in scene.raster_slots() {
            assert_eq!(slot.kind, SlotKind::FallbackRun);
            assert_eq!(slot.reasons, [FallbackReason::RegistrationUnavailable]);
        }
    }

    #[test]
    fn settled_collision_carries_rewritten_bytes_on_op() {
        let (glyph, _) = first_glyph_and_fill();
        let (family, style, weight, italic) = match &glyph {
            Draw::Glyphs { face, .. } => (
                face.family.clone(),
                face.style.clone(),
                face.weight,
                face.italic,
            ),
            _ => unreachable!(),
        };
        let mut bridge = FontBridge::new();
        let owner = FaceKey {
            family,
            style,
            weight,
            italic,
            index: 0,
            coords: vec![],
            has_color_glyphs: false,
            data_hash: 0x0bad_f00d,
        };
        bridge.register(&owner);
        let scene = extract(&[glyph], &mut bridge);
        let run = scene.glyph_runs().next().expect("native run");
        assert!(run.gpui_family.starts_with("__wc_"), "{}", run.gpui_family);
        let bytes = &run.font_bytes;
        assert!(
            crate::font_bridge::read_name_records(bytes)
                .unwrap()
                .iter()
                .any(|(p, _, _, i, s)| *p == 3 && *i == 1 && s == &run.gpui_family),
            "settled bytes really carry synthetic family"
        );
        assert_eq!(scene.stats.native_runs, 1);
    }
}
