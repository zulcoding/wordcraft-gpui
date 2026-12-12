//! Read-only document view (issue #9 shell backing): owns the engine
//! Session on the main thread, layout, FontBridge, and scene cache.
//! The GPUI shell never touches engine internals; it asks for page
//! scenes and hybrid-slot rasters here. Editing lands in #10-#11.

use std::path::Path;
use std::sync::Arc;

use wordcraft_engine::layout::DocLayout;
use wordcraft_engine::layout::display::{DisplayOptions, page_display};
use wordcraft_engine::render::{RenderOptions, render_page};
use wordcraft_engine::{Session, io, sample};

use crate::font_bridge::FontBridge;
use crate::page_scene::{PageScene, Rect, SceneCache};

pub struct DocumentView {
    session: Session,
    layout: Arc<DocLayout>,
    bridge: FontBridge,
    cache: SceneCache,
    pub name: String,
}

impl DocumentView {
    pub fn sample() -> Self {
        Self::from_session(Session::new(sample::sample_document()), "Sample".into())
    }

    pub fn open_path(path: &Path) -> Result<Self, String> {
        let doc = io::open_path(path)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Ok(Self::from_session(Session::new(doc), name))
    }

    fn from_session(mut session: Session, name: String) -> Self {
        let layout = session.layout();
        Self {
            session,
            layout,
            bridge: FontBridge::new(),
            cache: SceneCache::new(),
            name,
        }
    }

    pub fn page_count(&self) -> usize {
        self.layout.pages.len()
    }

    /// (width, height) in page points.
    pub fn page_size(&self, page: usize) -> (f32, f32) {
        self.layout
            .pages
            .get(page)
            .map(|p| (p.w, p.h))
            .unwrap_or((612.0, 792.0))
    }

    pub fn word_count(&self) -> usize {
        self.session.word_count()
    }

    /// Extracted scene for a page (Arc-cached). Read-only shell:
    /// revision is constant until editing (#10) bumps it per page.
    pub fn scene(&mut self, page: usize) -> Option<Arc<PageScene>> {
        let page_layout = self.layout.pages.get(page)?;
        let draws = page_display(&self.session.doc, page_layout, &DisplayOptions::default());
        Some(self.cache.get_or_extract(page, 1, &draws, &mut self.bridge))
    }

    /// Hybrid slot raster: engine page raster at `scale`, cropped to
    /// the slot rect, premultiplied BGRA8 for GPUI RenderImage.
    /// Returns (width, height, pixels).
    pub fn slot_raster(&self, page: usize, rect: Rect, scale: f32) -> Option<(u32, u32, Vec<u8>)> {
        let page_layout = self.layout.pages.get(page)?;
        let img = render_page(
            &self.session.doc,
            page_layout,
            scale,
            &RenderOptions::default(),
        );
        let x0 = (rect.x * scale).floor().max(0.0) as u32;
        let y0 = (rect.y * scale).floor().max(0.0) as u32;
        let x1 = ((rect.x + rect.w) * scale).ceil() as u32;
        let y1 = ((rect.y + rect.h) * scale).ceil() as u32;
        let x1 = x1.min(img.width);
        let y1 = y1.min(img.height);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in y0..y1 {
            let row = ((y * img.width + x0) * 4) as usize;
            out.extend_from_slice(&img.pixels[row..row + (w * 4) as usize]);
        }
        // Premultiplied RGBA -> BGRA for RenderImage.
        for px in out.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        Some((w, h, out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_view_pages_and_scene() {
        let mut v = DocumentView::sample();
        assert!(v.page_count() >= 1);
        let (w, h) = v.page_size(0);
        assert!(w > 0.0 && h > w);
        let scene = v.scene(0).expect("scene");
        assert!(scene.stats.native_glyph_share() > 0.9);
        assert!(v.scene(9999).is_none());
    }

    #[test]
    fn slot_raster_crops_and_swizzles() {
        let v = DocumentView::sample();
        let (w, h, px) = v
            .slot_raster(
                0,
                Rect {
                    x: 72.0,
                    y: 72.0,
                    w: 100.0,
                    h: 50.0,
                },
                2.0,
            )
            .expect("raster");
        assert_eq!((w, h), (200, 100));
        assert_eq!(px.len(), (w * h * 4) as usize);
        assert!(
            v.slot_raster(
                0,
                Rect {
                    x: 10000.0,
                    y: 0.0,
                    w: 10.0,
                    h: 10.0
                },
                1.0
            )
            .is_none()
        );
    }
}
