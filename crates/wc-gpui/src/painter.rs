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
use wc_bridge::page_scene::{
    GlyphRun, LineSeg, LineStroke, OpKind, PageScene, RasterSlot, Rect as SceneRect,
};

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

/// (document id, paint generation, page, op z_index, quantized
/// scale) — scale quantized to 1/20 so discrete zoom steps share
/// entries and continuous resize cannot thrash the atlas. The
/// document id and paint generation are part of the key (Dot
/// PR #62 P2): a slot raster is cropped from the engine page
/// raster, so anything that changes what paints changes its
/// pixels — content edits, paper colour, formatting marks
/// (hidden text joins/leaves the layout), spellcheck squiggles,
/// proofing options, field codes, and a restored preferences
/// record all bump the bridge paint generation, and a document
/// switch starts a new id at generation 1. Keying on page/z/
/// scale alone served the stale slot at the same zoom after
/// such a change. Text smoothing bumps the generation too (its
/// verified preference act does), so slots re-rasterize then as
/// well even though the engine raster itself is not GPUI-smoothed
/// — harmless, and no display preference needs its own cache
/// rule. Print Markup does not bump it: it shapes the print
/// layout only, never the screen slot.
pub type SlotKey = (u64, u64, usize, usize, i32);

pub fn quantize_scale(scale: f32) -> i32 {
    (scale * 20.0).round() as i32
}

/// The slot cache key production paint
/// uses (batch 46, Dot PR #62 P3): one
/// helper builds it for `paint_scene`
/// and for the warm-slot oracle alike,
/// so the test can never pass against a
/// key shape production no longer uses —
/// document id and paint generation
/// first, then page, op z-index, and the
/// quantized scale.
pub fn slot_key(
    doc_id: u64,
    paint_generation: u64,
    page: usize,
    z_index: usize,
    scale: f32,
) -> SlotKey {
    (
        doc_id,
        paint_generation,
        page,
        z_index,
        quantize_scale(scale),
    )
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
    /// Bridge document identity + paint generation: half the
    /// slot cache key (see [`SlotKey`]), so a slot warmed
    /// before a paper/marks/squiggle change — or in another
    /// document — is never served after it.
    pub doc_id: u64,
    pub paint_generation: u64,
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

    /// The cached slot image for `key`, rasterizing through
    /// `make` on a miss only. Split from `paint_scene` so the
    /// warm-cache behaviour is testable without a window: same
    /// page/z/scale at a new paint generation must reproduce
    /// the slot, not serve the pixels warmed before the change
    /// that bumped the generation (Dot PR #62 P2).
    fn slot_image(
        &mut self,
        key: SlotKey,
        make: impl FnOnce() -> Option<SlotRaster>,
    ) -> Option<Arc<RenderImage>> {
        self.slots.get_or_insert(key, || {
            let r = make()?;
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
        })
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
            doc_id,
            paint_generation,
            page,
            origin,
            scale,
        } = target;
        let mut stats = PaintStats::default();
        for op in &scene.ops {
            let clip = op.clip.map(|c| ContentMask {
                bounds: rect_bounds(origin, scale, c),
            });
            let mut paint = |window: &mut Window, cx: &mut App, stats: &mut PaintStats| match &op
                .kind
            {
                OpKind::Fill(f) => {
                    window.paint_quad(fill(rect_bounds(origin, scale, f.rect), hsla(f.color)));
                    stats.fills += 1;
                }
                OpKind::Line(l) => {
                    // Stroke-aware (batch 17): wave =
                    // spelling squiggle, double = grammar
                    // mark, dashed/dotted keep their
                    // pattern — never a plain underline
                    // standing in for any of them.
                    for stroke in line_strokes(l) {
                        let mut b = PathBuilder::stroke(px((l.width
                            * stroke.width_factor
                            * scale)
                            .max(0.75)));
                        let mut started = false;
                        for point in &stroke.points {
                            match *point {
                                PathPoint::Move(x, y) => {
                                    b.move_to(pt(origin, scale, x, y));
                                    started = true;
                                }
                                PathPoint::Line(x, y) => {
                                    b.line_to(pt(origin, scale, x, y));
                                }
                                PathPoint::Quad(cx, cy, x, y) => {
                                    b.curve_to(pt(origin, scale, x, y), pt(origin, scale, cx, cy));
                                }
                            }
                        }
                        if started && let Ok(path) = b.build() {
                            window.paint_path(path, hsla(l.color));
                        }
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
                    let key = slot_key(doc_id, paint_generation, page, op.z_index, scale);
                    let image = self.slot_image(key, || slot_source(slot, scale));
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

/// One sub-path of a stroked line, in page points.
#[derive(Clone, Copy, Debug, PartialEq)]
enum PathPoint {
    Move(f32, f32),
    Line(f32, f32),
    /// Quadratic curve: control point, then end point.
    Quad(f32, f32, f32, f32),
}

struct StrokePath {
    /// Stroke width as a multiple of the line's width
    /// (the engine rasterizer thins wave/double/triple).
    width_factor: f32,
    points: Vec<PathPoint>,
}

/// Expand a scene line into the sub-paths its stroke
/// style draws (batch 17), mirroring the engine
/// rasterizer's geometry so native painting matches the
/// hybrid raster: wave amplitude `max(width*1.2, 0.8)`
/// with alternating quadratic humps every `2*amp`,
/// double lines offset `±width*0.9` across the direction
/// at 0.6 width, triple at `0/±width*1.8`, dashes from
/// the engine pattern in line widths. A degenerate or
/// non-finite line (hostile document) draws nothing
/// instead of building a path GPUI must reject, and
/// every loop is capped so a huge coordinate cannot
/// spin the painter.
fn line_strokes(l: &LineSeg) -> Vec<StrokePath> {
    let (dx, dy) = (l.x1 - l.x0, l.y1 - l.y0);
    let len = (dx * dx + dy * dy).sqrt();
    if !len.is_finite() || len < 1e-3 || !l.width.is_finite() || l.width <= 0.0 {
        return Vec::new();
    }
    let (ux, uy) = (dx / len, dy / len);
    let (nx, ny) = (-uy, ux);
    let at = |t: f32, off: f32| (l.x0 + ux * t + nx * off, l.y0 + uy * t + ny * off);
    let segment = |off: f32, width_factor: f32| {
        let (ax, ay) = at(0.0, off);
        let (bx, by) = at(len, off);
        StrokePath {
            width_factor,
            points: vec![PathPoint::Move(ax, ay), PathPoint::Line(bx, by)],
        }
    };
    match l.stroke {
        LineStroke::Solid => vec![segment(0.0, 1.0)],
        LineStroke::Double => vec![segment(l.width * 0.9, 0.6), segment(-l.width * 0.9, 0.6)],
        LineStroke::Triple => vec![
            segment(-l.width * 1.8, 0.6),
            segment(0.0, 0.6),
            segment(l.width * 1.8, 0.6),
        ],
        LineStroke::Wave => {
            let amp = (l.width * 1.2).max(0.8);
            let step = amp * 2.0;
            let mut points = vec![PathPoint::Move(l.x0, l.y0)];
            let mut t = 0.0f32;
            let mut up = true;
            // Same bound as the engine rasterizer: past
            // 20k points of squiggle nobody can see more.
            while t < len && t < 20_000.0 && points.len() < 20_001 {
                let nt = (t + step).min(len);
                if nt <= t {
                    break;
                }
                let sign = if up { -1.0 } else { 1.0 };
                let (cx, cy) = at((t + nt) / 2.0, amp * sign);
                let (ex, ey) = at(nt, 0.0);
                points.push(PathPoint::Quad(cx, cy, ex, ey));
                up = !up;
                t = nt;
            }
            vec![StrokePath {
                width_factor: 0.8,
                points,
            }]
        }
        dashed => {
            let Some(pattern) = dashed.dashes() else {
                return vec![segment(0.0, 1.0)];
            };
            let mut points = Vec::new();
            let mut t = 0.0f32;
            let mut i = 0usize;
            // Termination (Dot PR #34 P2): the points cap alone
            // cannot bound this loop — gap iterations push no
            // points, and when `t` is huge next to a tiny dash
            // `t + dash == t` in f32, so `end == t` forever and
            // the painter spins. Two independent guards: break
            // when an iteration makes no progress (`end <= t`,
            // as the wave loop already does), and cap the
            // iteration count itself, independent of how many
            // points were pushed. 20k iterations preserves the
            // old visible cap (~10k on-segments = 20k points).
            while t < len && i < 20_000 && points.len() < 20_000 {
                let dash = pattern[i % pattern.len()] * l.width;
                if !dash.is_finite() || dash <= 0.0 {
                    break;
                }
                let end = (t + dash).min(len);
                if end <= t {
                    break;
                }
                if i.is_multiple_of(2) {
                    let (ax, ay) = at(t, 0.0);
                    let (bx, by) = at(end, 0.0);
                    points.push(PathPoint::Move(ax, ay));
                    points.push(PathPoint::Line(bx, by));
                }
                t = end;
                i += 1;
            }
            vec![StrokePath {
                width_factor: 1.0,
                points,
            }]
        }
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

    fn line(stroke: LineStroke) -> LineSeg {
        LineSeg {
            x0: 10.0,
            y0: 20.0,
            x1: 110.0,
            y1: 20.0,
            width: 0.8,
            color: wc_bridge::page_scene::Rgba {
                r: 224,
                g: 36,
                b: 36,
                alpha: 1.0,
            },
            stroke,
        }
    }

    #[test]
    fn wave_stroke_alternates_around_the_line() {
        let paths = line_strokes(&line(LineStroke::Wave));
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].width_factor, 0.8);
        let ctrls: Vec<f32> = paths[0]
            .points
            .iter()
            .filter_map(|p| match p {
                PathPoint::Quad(_, cy, _, _) => Some(*cy),
                _ => None,
            })
            .collect();
        assert!(ctrls.len() > 10, "squiggle humps: {}", ctrls.len());
        // Control points alternate above/below y=20 (the
        // spelling squiggle), never a straight underline.
        assert!(
            ctrls[0] < 20.0 && ctrls[1] > 20.0 && ctrls[2] < 20.0,
            "{ctrls:?}"
        );
        // Ends exactly at the line's end.
        match paths[0].points.last() {
            Some(PathPoint::Quad(_, _, x, y)) => assert_eq!((*x, *y), (110.0, 20.0)),
            other => panic!("wave ends with a quad, got {other:?}"),
        }
    }

    #[test]
    fn double_and_triple_strokes_offset_across_direction() {
        let double = line_strokes(&line(LineStroke::Double));
        assert_eq!(double.len(), 2, "grammar mark is two lines");
        let ys: Vec<f32> = double
            .iter()
            .map(|p| match p.points[0] {
                PathPoint::Move(_, y) => y,
                other => panic!("move first, got {other:?}"),
            })
            .collect();
        assert!(ys[0] > 20.0 && ys[1] < 20.0, "straddles the line: {ys:?}");
        assert!(double.iter().all(|p| p.width_factor == 0.6));
        assert_eq!(line_strokes(&line(LineStroke::Triple)).len(), 3);
        assert_eq!(line_strokes(&line(LineStroke::Solid)).len(), 1);
    }

    #[test]
    fn dashed_stroke_has_gaps() {
        let paths = line_strokes(&line(LineStroke::Dashed));
        assert_eq!(paths.len(), 1);
        let moves = paths[0]
            .points
            .iter()
            .filter(|p| matches!(p, PathPoint::Move(..)))
            .count();
        assert!(moves > 5, "dash segments: {moves}");
        // First dash is 4 widths = 3.2pt, then a 2-width gap.
        match (paths[0].points[1], paths[0].points[2]) {
            (PathPoint::Line(x1, _), PathPoint::Move(x2, _)) => {
                assert!((x1 - 13.2).abs() < 0.01, "dash end {x1}");
                assert!((x2 - 14.8).abs() < 0.01, "next dash {x2}");
            }
            other => panic!("dash geometry, got {other:?}"),
        }
    }

    /// Dot PR #34 P2 termination property: for every dashed
    /// style and every hostile (length, width) pair — huge
    /// coordinates with a width so small `t + dash == t` in
    /// f32, subnormal widths, lengths at the f32 ceiling —
    /// `line_strokes` returns (this test completing is the
    /// proof) with bounded output: at most the 20k-point cap,
    /// every emitted coordinate finite, and on-segments in
    /// non-decreasing order along the line. Before the
    /// `end <= t` guard + independent iteration bound, the
    /// huge-length/tiny-width cases spun forever on gap
    /// iterations that push no points.
    #[test]
    fn dashed_stroke_terminates_for_hostile_geometry() {
        let styles = [
            LineStroke::Dotted,
            LineStroke::Dashed,
            LineStroke::BorderDotted,
            LineStroke::BorderDashed,
            LineStroke::BorderDotDash,
        ];
        let lengths = [
            0.001f32,
            1.0,
            100.0,
            20_000.0,
            1.0e6,
            1.0e12,
            1.0e30,
            f32::MAX / 4.0,
        ];
        let widths = [
            f32::MIN_POSITIVE,
            1.0e-30,
            1.0e-12,
            1.0e-6,
            0.001,
            0.8,
            1.0e6,
            1.0e30,
        ];
        for stroke in styles {
            for len in lengths {
                for width in widths {
                    let mut l = line(stroke);
                    l.x0 = 0.0;
                    l.y0 = 0.0;
                    l.x1 = len;
                    l.y1 = 0.0;
                    l.width = width;
                    let paths = line_strokes(&l);
                    // Lengths whose square overflows f32 hit
                    // the degenerate guard and draw nothing —
                    // also a valid, terminating outcome.
                    assert!(
                        paths.len() <= 1,
                        "{stroke:?} len={len} width={width}: {} paths",
                        paths.len()
                    );
                    let Some(path) = paths.first() else {
                        continue;
                    };
                    let points = &path.points;
                    assert!(
                        points.len() <= 20_000,
                        "{stroke:?} len={len} width={width}: {} points",
                        points.len()
                    );
                    let mut last_x = f32::NEG_INFINITY;
                    for point in points {
                        let (x, y) = match *point {
                            PathPoint::Move(x, y) | PathPoint::Line(x, y) => (x, y),
                            other => panic!("dash path holds only move/line, got {other:?}"),
                        };
                        assert!(
                            x.is_finite() && y.is_finite(),
                            "{stroke:?} len={len} width={width}: ({x}, {y})"
                        );
                        assert!(
                            x >= last_x,
                            "{stroke:?} len={len} width={width}: x went backwards {last_x} -> {x}"
                        );
                        last_x = x;
                    }
                }
            }
        }
        // The exact non-progress shape: t grows past the point
        // where a 0.8-width dash can move it in f32, so the
        // loop must stop instead of spinning on gaps — and
        // still have drawn the dashes before that point.
        let mut l = line(LineStroke::Dashed);
        l.x0 = 0.0;
        l.y0 = 0.0;
        l.x1 = 1.0e12;
        l.y1 = 0.0;
        let paths = line_strokes(&l);
        assert!(
            !paths[0].points.is_empty() && paths[0].points.len() <= 20_000,
            "bounded dashes before f32 non-progress: {}",
            paths[0].points.len()
        );
    }

    #[test]
    fn degenerate_line_draws_nothing() {
        let mut l = line(LineStroke::Wave);
        l.x1 = l.x0;
        l.y1 = l.y0;
        assert!(line_strokes(&l).is_empty());
        l.x1 = f32::INFINITY;
        assert!(line_strokes(&l).is_empty());
        l.x1 = 110.0;
        l.width = 0.0;
        assert!(line_strokes(&l).is_empty());
    }

    /// Dot PR #62 P2: a slot warmed at one page/z/zoom must
    /// not be served after a display change at the same
    /// page/z/zoom. The slot source is the bridge's own
    /// `slot_raster` (paper + marks painted in), the key
    /// carries the document id and the paint generation each
    /// act bumps, and every step asserts the reproduced
    /// pixels — the new paper colour at the corner, then a
    /// changed buffer for space marks, then for the
    /// spellcheck squiggle clearing. A repeat at the standing
    /// generation is a cache hit: the source does not run
    /// again and the same image stands.
    #[test]
    fn warm_slot_reproduces_after_paper_marks_and_squiggle_change() {
        use wc_bridge::doc_view::{DocumentView, MarkToggle, PaperChoice};
        use wc_bridge::page_scene::{RasterSlot, Rect, SlotKind};

        let mut doc = DocumentView::from_document(
            wordcraft_engine::doc::Document::from_text("Teh quik brown fox jumps over"),
            "slot-cache".into(),
        );
        // Margin corner + first line: the corner pixel is
        // paper, the line carries spaces and squiggles.
        let rect = RasterSlot {
            kind: SlotKind::FallbackRun,
            rect: Some(Rect {
                x: 60.0,
                y: 60.0,
                w: 320.0,
                h: 40.0,
            }),
            reasons: vec![],
        };
        let mut painter = Painter::new();
        let rasterized = std::cell::Cell::new(0usize);
        let slot = |painter: &mut Painter, doc: &DocumentView| {
            let key = slot_key(doc.id(), doc.paint_generation(), 0, 7, 1.0);
            painter
                .slot_image(key, || {
                    rasterized.set(rasterized.get() + 1);
                    doc.slot_raster(0, &rect, 1.0)
                        .map(|(width, height, bgra)| SlotRaster {
                            width,
                            height,
                            bgra,
                        })
                })
                .expect("slot image")
        };

        let warm = slot(&mut painter, &doc);
        assert_eq!(rasterized.get(), 1);
        let warm_bytes = warm.as_bytes(0).expect("bytes").to_vec();
        assert_eq!(
            &warm_bytes[..4],
            &[255, 255, 255, 255],
            "document paper corner is white (BGRA)"
        );
        // Same generation, same page/z/zoom: a hit, no
        // re-raster, the identical image.
        let hit = slot(&mut painter, &doc);
        assert_eq!(rasterized.get(), 1, "standing generation hits the cache");
        assert_eq!(hit.id, warm.id);

        // Paper colour: same page/z/zoom, new generation —
        // the slot reproduces on cream, corner pixel first.
        let generation = doc.paint_generation();
        doc.set_paper_choice(PaperChoice::Cream).unwrap();
        assert!(doc.paint_generation() > generation, "paper bumps paint");
        let cream = slot(&mut painter, &doc);
        assert_eq!(rasterized.get(), 2, "paper change re-rasterizes the slot");
        assert_ne!(cream.id, warm.id);
        let cream_bytes = cream.as_bytes(0).expect("bytes").to_vec();
        let rgb = PaperChoice::Cream.rgb();
        assert_eq!(
            &cream_bytes[..4],
            &[
                (rgb & 0xff) as u8,
                ((rgb >> 8) & 0xff) as u8,
                ((rgb >> 16) & 0xff) as u8,
                255
            ],
            "corner pixel is the cream paper (BGRA)"
        );

        // Formatting marks: space marks join the slot raster.
        let generation = doc.paint_generation();
        doc.set_mark_toggle(MarkToggle::Spaces, true).unwrap();
        assert!(doc.paint_generation() > generation, "marks bump paint");
        let marked = slot(&mut painter, &doc);
        assert_eq!(rasterized.get(), 3, "marks change re-rasterizes the slot");
        let marked_bytes = marked.as_bytes(0).expect("bytes").to_vec();
        assert_ne!(marked_bytes, cream_bytes, "space marks paint in the slot");

        // Spellcheck squiggles: toggling proofing off clears
        // them from the reproduced slot.
        let generation = doc.paint_generation();
        doc.set_spellcheck(false).unwrap();
        assert!(
            doc.paint_generation() > generation,
            "spellcheck bumps paint"
        );
        let clean = slot(&mut painter, &doc);
        assert_eq!(
            rasterized.get(),
            4,
            "squiggle change re-rasterizes the slot"
        );
        assert_ne!(
            clean.as_bytes(0).expect("bytes"),
            marked_bytes.as_slice(),
            "squiggles clear from the slot"
        );
    }

    #[test]
    fn scale_quantization() {
        assert_eq!(quantize_scale(1.0), 20);
        assert_eq!(quantize_scale(1.02), quantize_scale(1.0));
        assert_ne!(quantize_scale(1.25), quantize_scale(1.0));
    }
}
