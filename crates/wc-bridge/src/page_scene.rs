//! PageScene extraction (issue #7): engine `page_display()` Draw items
//! -> POD scene the GPUI painter consumes. Native glyph runs carry
//! engine glyph ids + positions verbatim (drift 0px, Gate E); anything
//! GPUI cannot paint natively becomes a RasterSlot for per-object /
//! per-run micro-raster (Step 1 PARTIAL hybrid contract). Stats record
//! native vs fallback share so real documents can be audited against
//! the ~15-20% fallback concern.

use std::collections::HashMap;
use std::sync::Arc;

use wordcraft_engine::layout::display::Draw;

use crate::font_bridge::{FaceKey, FontBridge, Registration, RunClass, RunTraits, classify};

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
    Image,
    Shape,
    Ink,
    Path,
    Art,
    Mark,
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

#[derive(Clone, Copy, Debug)]
pub struct LineSeg {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub width: f32,
    pub color: Rgba,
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

#[derive(Clone, Debug, Default)]
pub struct PageScene {
    pub glyph_runs: Vec<GlyphRun>,
    pub raster_slots: Vec<RasterSlot>,
    pub fills: Vec<FillRect>,
    pub lines: Vec<LineSeg>,
    pub stats: SceneStats,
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
    let mut scene = PageScene::default();
    extract_into(draws, bridge, &mut scene);
    scene.stats.raster_slots = scene.raster_slots.len();
    scene.stats.fills = scene.fills.len();
    scene.stats.lines = scene.lines.len();
    scene
}

fn extract_into(draws: &[Draw], bridge: &mut FontBridge, scene: &mut PageScene) {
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
                let key = FaceKey::from_fields(
                    &face.family,
                    &face.style,
                    face.weight,
                    face.italic,
                    face.index(),
                    face.coords.clone(),
                    face.has_color_glyphs(),
                    face.data(),
                );
                let traits = RunTraits {
                    synth_bold: *synth_bold,
                    synth_italic: *synth_italic,
                    x_scale: *x_scale,
                };
                match classify(&key, traits) {
                    RunClass::NativeGlyph => {
                        let reg: Registration = bridge.register(&key);
                        scene.stats.native_runs += 1;
                        scene.stats.native_glyphs += glyphs.len();
                        scene.glyph_runs.push(GlyphRun {
                            face_id: face.id(),
                            gpui_family: reg.gpui_family,
                            weight: face.weight,
                            italic: face.italic,
                            size: *size,
                            glyphs: glyphs.clone(),
                            color: rgba(*color, *alpha),
                        });
                    }
                    RunClass::FallbackRaster(reasons) => {
                        scene.stats.fallback_runs += 1;
                        scene.stats.fallback_glyphs += glyphs.len();
                        scene.raster_slots.push(RasterSlot {
                            kind: SlotKind::FallbackRun,
                            rect: run_bounds(glyphs, *size),
                            reasons,
                        });
                    }
                }
            }
            Draw::Fill {
                rect, color, alpha, ..
            } => scene.fills.push(FillRect {
                rect: Rect {
                    x: rect.x,
                    y: rect.y,
                    w: rect.w,
                    h: rect.h,
                },
                color: rgba(*color, *alpha),
            }),
            Draw::Line {
                x0,
                y0,
                x1,
                y1,
                width,
                color,
                alpha,
                ..
            } => scene.lines.push(LineSeg {
                x0: *x0,
                y0: *y0,
                x1: *x1,
                y1: *y1,
                width: *width,
                color: rgba(*color, *alpha),
            }),
            Draw::Image { rect, .. } => scene.raster_slots.push(RasterSlot {
                kind: SlotKind::Image,
                rect: Some(Rect {
                    x: rect.x,
                    y: rect.y,
                    w: rect.w,
                    h: rect.h,
                }),
                reasons: vec![],
            }),
            Draw::Shape { rect, .. } => scene.raster_slots.push(RasterSlot {
                kind: SlotKind::Shape,
                rect: Some(Rect {
                    x: rect.x,
                    y: rect.y,
                    w: rect.w,
                    h: rect.h,
                }),
                reasons: vec![],
            }),
            Draw::Ink { .. } => scene.raster_slots.push(RasterSlot {
                kind: SlotKind::Ink,
                rect: None,
                reasons: vec![],
            }),
            Draw::Path { .. } => scene.raster_slots.push(RasterSlot {
                kind: SlotKind::Path,
                rect: None,
                reasons: vec![],
            }),
            Draw::Art { .. } => scene.raster_slots.push(RasterSlot {
                kind: SlotKind::Art,
                rect: None,
                reasons: vec![],
            }),
            Draw::Mark { .. } | Draw::MarkText { .. } => scene.raster_slots.push(RasterSlot {
                kind: SlotKind::Mark,
                rect: None,
                reasons: vec![],
            }),
            Draw::Figure { draws, .. }
            | Draw::Turned { items: draws, .. }
            | Draw::Rotated { items: draws, .. }
            | Draw::Clip { items: draws, .. } => extract_into(draws, bridge, scene),
        }
    }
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

/// Arc scene cache keyed by (page, page_revision): repaint/scroll hits
/// reuse the extracted scene; a revision bump re-extracts only that
/// page. Caller supplies the engine revision for the page.
#[derive(Default)]
pub struct SceneCache {
    entries: HashMap<(usize, u64), Arc<PageScene>>,
}

impl SceneCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_or_extract(
        &mut self,
        page: usize,
        page_revision: u64,
        draws: &[Draw],
        bridge: &mut FontBridge,
    ) -> Arc<PageScene> {
        if let Some(scene) = self.entries.get(&(page, page_revision)) {
            return Arc::clone(scene);
        }
        // Drop stale revisions of this page so the cache cannot grow
        // unboundedly while typing.
        self.entries.retain(|(p, _), _| *p != page);
        let scene = Arc::new(extract(draws, bridge));
        self.entries
            .insert((page, page_revision), Arc::clone(&scene));
        scene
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
        assert_eq!(scene.stats.native_runs, scene.glyph_runs.len());
        assert!(
            scene.stats.native_glyph_share() > 0.9,
            "stats: {:?}",
            scene.stats
        );
        assert!(!scene.fills.is_empty() || !scene.lines.is_empty());
    }

    #[test]
    fn cache_hits_same_revision_and_evicts_stale() {
        let draws = sample_draws();
        let mut bridge = FontBridge::new();
        let mut cache = SceneCache::new();
        let a = cache.get_or_extract(0, 1, &draws, &mut bridge);
        let b = cache.get_or_extract(0, 1, &draws, &mut bridge);
        assert!(Arc::ptr_eq(&a, &b));
        let c = cache.get_or_extract(0, 2, &draws, &mut bridge);
        assert!(!Arc::ptr_eq(&a, &c));
        assert_eq!(cache.len(), 1, "stale revision evicted");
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
}
