//! Window shell (issue #9): honest toolbar (Open / zoom only —
//! every control works), status bar, virtual viewport painting
//! visible pages ±1, discrete zoom 50–200% + fit width, read-only
//! document render via the #8 painter. Editing/IME: #10–#11.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, PathPromptOptions, Render, ScrollEvent, Window, WindowBounds,
    WindowOptions, div, fill, point, prelude::*, px, rgb, size,
};
use gpui_platform::application;
use wc_bridge::doc_view::DocumentView;

use crate::painter::{PaintTarget, Painter, SlotRaster};

pub const ZOOM_STEPS: [f32; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
const PAGE_GAP: f32 = 24.0;

/// Pages intersecting [scroll_y, scroll_y+viewport_h], expanded ±1.
pub fn visible_pages(
    offsets: &[f32],
    heights: &[f32],
    scroll_y: f32,
    viewport_h: f32,
) -> Vec<usize> {
    let mut pages: Vec<usize> = offsets
        .iter()
        .zip(heights)
        .enumerate()
        .filter(|(_, (off, h))| **off + **h >= scroll_y && **off <= scroll_y + viewport_h)
        .map(|(i, _)| i)
        .collect();
    if let (Some(&first), Some(&last)) = (pages.first(), pages.last()) {
        if first > 0 {
            pages.insert(0, first - 1);
        }
        if last + 1 < offsets.len() {
            pages.push(last + 1);
        }
    }
    pages
}

pub fn fit_width_zoom(viewport_w: f32, page_w: f32) -> f32 {
    ((viewport_w - 48.0) / page_w).clamp(0.5, 2.0)
}

struct Shell {
    doc: Rc<RefCell<DocumentView>>,
    zoom: f32,
    fit: bool,
    scroll_y: f32,
    viewport: Rc<Cell<(f32, f32)>>,
    painter: Rc<RefCell<Painter>>,
    status: String,
    painted_once: bool,
}

impl Shell {
    fn new(doc: DocumentView) -> Self {
        Self {
            doc: Rc::new(RefCell::new(doc)),
            zoom: 1.0,
            fit: false,
            scroll_y: 0.0,
            viewport: Rc::new(Cell::new((900.0, 700.0))),
            painter: Rc::new(RefCell::new(Painter::new())),
            status: "Alpha — read-only shell (editing #10)".into(),
            painted_once: false,
        }
    }

    fn effective_zoom(&self) -> f32 {
        if self.fit {
            fit_width_zoom(self.viewport.get().0, self.doc.borrow().page_size(0).0)
        } else {
            self.zoom
        }
    }

    fn page_offsets(&self, zoom: f32) -> (Vec<f32>, Vec<f32>, f32) {
        let mut offsets = Vec::new();
        let mut heights = Vec::new();
        let mut y = PAGE_GAP;
        let doc = self.doc.borrow();
        for p in 0..doc.page_count() {
            let h = doc.page_size(p).1 * zoom;
            offsets.push(y);
            heights.push(h);
            y += h + PAGE_GAP;
        }
        (offsets, heights, y)
    }

    fn open_dialog(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open document".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |shell, cx| {
                    match DocumentView::open_path(&path) {
                        Ok(doc) => {
                            shell.status = format!("Opened {}", doc.name);
                            shell.doc = Rc::new(RefCell::new(doc));
                            shell.scroll_y = 0.0;
                            shell.painter.borrow_mut().clear_slots(cx);
                        }
                        Err(e) => shell.status = format!("Open failed: {e}"),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.painted_once {
            self.painted_once = true;
            if std::env::var_os("WC_SHOT").is_some() {
                cx.spawn(async move |_, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(4))
                        .await;
                    cx.update(|cx| cx.quit());
                })
                .detach();
            }
        }
        let zoom = self.effective_zoom();
        let (offsets, heights, total_h) = self.page_offsets(zoom);
        let viewport_h = self.viewport.get().1;
        let max_scroll = (total_h - viewport_h).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, max_scroll);
        let pages = visible_pages(&offsets, &heights, self.scroll_y, viewport_h);
        let first_visible = pages.first().copied().unwrap_or(0);
        let zoom_label = if self.fit {
            format!("Fit {:.0}%", zoom * 100.0)
        } else {
            format!("{:.0}%", zoom * 100.0)
        };
        let (doc_name, doc_pages, doc_words) = {
            let d = self.doc.borrow();
            (d.name.clone(), d.page_count(), d.word_count())
        };
        let status = format!(
            "{} · page {}/{} · {} words · {} · slot cache {} slots {:.1}MB",
            doc_name,
            (first_visible + 1).min(doc_pages),
            doc_pages,
            doc_words,
            self.status,
            self.painter.borrow().slot_count(),
            self.painter.borrow().slot_cache_bytes() as f32 / 1e6,
        );

        // Pre-extract scenes for visible pages (bridge cache hits on
        // repaint); painter borrows them inside the canvas closure.
        let scenes: Vec<(usize, f32, std::sync::Arc<wc_bridge::page_scene::PageScene>)> = pages
            .iter()
            .filter_map(|&p| self.doc.borrow_mut().scene(p).map(|s| (p, offsets[p], s)))
            .collect();
        let page_sizes: Vec<(f32, f32)> = {
            let d = self.doc.borrow();
            (0..d.page_count()).map(|p| d.page_size(p)).collect()
        };
        let painter = self.painter.clone();
        let viewport = self.viewport.clone();
        let scroll_y = self.scroll_y;
        let doc = self.doc.clone();

        let button = |label: &'static str| {
            div()
                .id(label)
                .px_3()
                .py_1()
                .rounded_md()
                .bg(rgb(0x2d2d2d))
                .text_color(rgb(0xeeeeee))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0x3d3d3d)))
                .child(label)
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x1e1e1e))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .bg(rgb(0x252526))
                    .child(button("Open").on_click(cx.listener(|s, _, _, cx| s.open_dialog(cx))))
                    .child(button("−").on_click(cx.listener(|s, _, _, cx| {
                        s.fit = false;
                        s.zoom = ZOOM_STEPS
                            .iter()
                            .rev()
                            .find(|z| **z < s.zoom - 0.01)
                            .copied()
                            .unwrap_or(0.5);
                        cx.notify();
                    })))
                    .child(
                        div()
                            .text_color(rgb(0xeeeeee))
                            .child(zoom_label.clone()),
                    )
                    .child(button("+").on_click(cx.listener(|s, _, _, cx| {
                        s.fit = false;
                        s.zoom = ZOOM_STEPS
                            .iter()
                            .find(|z| **z > s.zoom + 0.01)
                            .copied()
                            .unwrap_or(2.0);
                        cx.notify();
                    })))
                    .child(button("Fit width").on_click(cx.listener(|s, _, _, cx| {
                        s.fit = true;
                        cx.notify();
                    })))
                    .child(
                        div()
                            .text_color(rgb(0xffaa00))
                            .child("ALPHA · read-only"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .on_scroll(cx.listener(
                        move |s, ev: &ScrollEvent, _, cx| {
                            s.scroll_y -= f32::from(ev.delta.pixel_delta(px(20.0)).y);
                            cx.notify();
                        },
                    ))
                    .child(
                        gpui::canvas(
                            move |_, _, _| {},
                            move |bounds, _, window, cx| {
                                viewport.set((
                                    f32::from(bounds.size.width),
                                    f32::from(bounds.size.height),
                                ));
                                let mut painter = painter.borrow_mut();
                                painter.flush_drops(cx);
                                for (page, off, scene) in &scenes {
                                    let (pw, ph) = page_sizes[*page];
                                    let x = bounds.origin.x
                                        + px(((f32::from(bounds.size.width)
                                            - pw * zoom)
                                            / 2.0)
                                            .max(16.0));
                                    let y = bounds.origin.y + px(off - scroll_y);
                                    // Paper + shadow.
                                    window.paint_quad(fill(
                                        Bounds {
                                            origin: point(x + px(3.0), y + px(3.0)),
                                            size: size(px(pw * zoom), px(ph * zoom)),
                                        },
                                        rgb(0x111111),
                                    ));
                                    window.paint_quad(fill(
                                        Bounds {
                                            origin: point(x, y),
                                            size: size(px(pw * zoom), px(ph * zoom)),
                                        },
                                        rgb(0xffffff),
                                    ));
                                    let page_no = *page;
                                    let doc = doc.clone();
                                    let mut slot_source =
                                        move |slot: &wc_bridge::page_scene::RasterSlot,
                                              scale: f32|
                                              -> Option<SlotRaster> {
                                            let rect = slot.rect?;
                                            doc.borrow()
                                                .slot_raster(page_no, rect, scale)
                                                .map(|(width, height, bgra)| SlotRaster {
                                                    width,
                                                    height,
                                                    bgra,
                                                })
                                        };
                                    let stats = painter.paint_scene(
                                        window,
                                        cx,
                                        scene,
                                        PaintTarget {
                                            page: *page,
                                            origin: point(x, y),
                                            scale: zoom,
                                        },
                                        &mut slot_source,
                                    );
                                    println!(
                                        "paint page={} glyphs={} errors={} fills={} lines={} slots={} placeholder={}",
                                        page,
                                        stats.glyphs,
                                        stats.glyph_errors,
                                        stats.fills,
                                        stats.lines,
                                        stats.slots_painted,
                                        stats.slots_placeholder
                                    );
                                }
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(
                div()
                    .px_3()
                    .py_1()
                    .bg(rgb(0x252526))
                    .text_color(rgb(0xcccccc))
                    .child(status),
            )
    }
}

pub fn run(path: Option<PathBuf>) {
    let doc = match &path {
        Some(p) => DocumentView::open_path(p).unwrap_or_else(|e| {
            eprintln!("open {} failed: {e}; falling back to sample", p.display());
            DocumentView::sample()
        }),
        None => DocumentView::sample(),
    };
    println!(
        "wordcraft-gpui alpha: {} pages={} words={}",
        doc.name,
        doc.page_count(),
        doc.word_count()
    );
    application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(980.0), px(860.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |_, cx| cx.new(|_| Shell::new(doc)),
        )
        .detach_and_log_err(cx);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_pages_expands_one_each_side() {
        let offsets = vec![0.0, 800.0, 1600.0, 2400.0];
        let heights = vec![792.0; 4];
        assert_eq!(visible_pages(&offsets, &heights, 0.0, 700.0), vec![0, 1]);
        assert_eq!(
            visible_pages(&offsets, &heights, 850.0, 700.0),
            vec![0, 1, 2]
        );
        assert_eq!(visible_pages(&offsets, &heights, 2500.0, 700.0), vec![2, 3]);
    }

    #[test]
    fn fit_width_clamped() {
        assert!((fit_width_zoom(660.0, 612.0) - 1.0).abs() < 0.01);
        assert_eq!(fit_width_zoom(200.0, 612.0), 0.5);
        assert_eq!(fit_width_zoom(5000.0, 612.0), 2.0);
    }
}
