//! Window shell (issue #9) + editing surface (#10): honest toolbar
//! (Open / zoom only — every control works), status bar, virtual
//! viewport painting visible pages ±1, discrete zoom 50–200% + fit
//! width, click/drag hit-testing, keyboard navigation, blinking
//! caret + selection overlay as native primitives. Typing/IME: #11.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PathPromptOptions, Pixels, Point, Render, ScrollEvent, Window, WindowBounds,
    WindowOptions, div, fill, point, prelude::*, px, rgb, rgba, size,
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
    focus: FocusHandle,
    canvas_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    selecting: bool,
    caret_on: Rc<Cell<bool>>,
    zoom: f32,
    fit: bool,
    scroll_y: f32,
    viewport: Rc<Cell<(f32, f32)>>,
    painter: Rc<RefCell<Painter>>,
    status: String,
    painted_once: bool,
}

impl Shell {
    fn new(doc: DocumentView, cx: &mut Context<Self>) -> Self {
        Self {
            doc: Rc::new(RefCell::new(doc)),
            focus: cx.focus_handle(),
            canvas_bounds: Rc::new(Cell::new(None)),
            selecting: false,
            caret_on: Rc::new(Cell::new(true)),
            zoom: 1.0,
            fit: false,
            scroll_y: 0.0,
            viewport: Rc::new(Cell::new((900.0, 700.0))),
            painter: Rc::new(RefCell::new(Painter::new())),
            status: "Alpha — editing shell".into(),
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

    /// Window point -> (page, page-point x, y) using current layout.
    fn page_point(&self, pos: Point<Pixels>) -> Option<(usize, f32, f32)> {
        let bounds = self.canvas_bounds.get()?;
        let zoom = self.effective_zoom();
        let (offsets, heights, _) = self.page_offsets(zoom);
        let local_y = f32::from(pos.y - bounds.origin.y) + self.scroll_y;
        let page = offsets.iter().zip(&heights).position(|(off, h)| {
            local_y >= *off - PAGE_GAP / 2.0 && local_y <= off + h + PAGE_GAP / 2.0
        })?;
        let (pw, _) = self.doc.borrow().page_size(page);
        let page_x =
            bounds.origin.x + px(((f32::from(bounds.size.width) - pw * zoom) / 2.0).max(16.0));
        Some((
            page,
            f32::from(pos.x - page_x) / zoom,
            (local_y - offsets[page]) / zoom,
        ))
    }

    fn on_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Some((page, x, y)) = self.page_point(ev.position) {
            self.selecting = true;
            self.caret_on.set(true);
            self.doc.borrow_mut().hit(page, x, y, ev.modifiers.shift);
            cx.notify();
        }
    }

    fn on_mouse_move(&mut self, ev: &MouseMoveEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.selecting
            && ev.pressed_button == Some(MouseButton::Left)
            && let Some((page, x, y)) = self.page_point(ev.position)
        {
            self.doc.borrow_mut().hit(page, x, y, true);
            cx.notify();
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let extend = ks.modifiers.shift;
        let cmd = match ks.key.as_str() {
            "left" if ks.modifiers.control || ks.modifiers.alt => Some("caret.wordLeft"),
            "right" if ks.modifiers.control || ks.modifiers.alt => Some("caret.wordRight"),
            "left" => Some("caret.left"),
            "right" => Some("caret.right"),
            "up" if ks.modifiers.control => Some("caret.paraUp"),
            "down" if ks.modifiers.control => Some("caret.paraDown"),
            "up" => Some("caret.up"),
            "down" => Some("caret.down"),
            "home" if ks.modifiers.control => Some("caret.docStart"),
            "end" if ks.modifiers.control => Some("caret.docEnd"),
            "home" => Some("caret.home"),
            "end" => Some("caret.end"),
            "pageup" => Some("caret.pageUp"),
            "pagedown" => Some("caret.pageDown"),
            _ => None,
        };
        if let Some(cmd) = cmd {
            self.caret_on.set(true);
            if let Err(e) = self.doc.borrow_mut().nav(cmd, extend) {
                self.status = e;
            }
            cx.notify();
        }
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
            let caret_on = self.caret_on.clone();
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(530))
                        .await;
                    caret_on.set(!caret_on.get());
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            })
            .detach();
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
        let (doc_name, doc_pages, doc_words, doc_dirty) = {
            let d = self.doc.borrow();
            (d.name.clone(), d.page_count(), d.word_count(), d.dirty())
        };
        let status = format!(
            "{}{} · page {}/{} · {} words · {} · slot cache {} slots {:.1}MB",
            doc_name,
            if doc_dirty { " ●" } else { "" },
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
        let selection_rects = self.doc.borrow().selection_rects();
        let caret_rect = self.doc.borrow().caret_rect();
        let caret_visible = self.caret_on.get();
        let canvas_bounds = self.canvas_bounds.clone();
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
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|s, ev: &KeyDownEvent, window, cx| {
                s.on_key_down(ev, window, cx)
            }))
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
                            .child("ALPHA"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, ev: &MouseDownEvent, window, cx| {
                            s.on_mouse_down(ev, window, cx)
                        }),
                    )
                    .on_mouse_move(cx.listener(|s, ev: &MouseMoveEvent, window, cx| {
                        s.on_mouse_move(ev, window, cx)
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|s, _: &MouseUpEvent, _, _| s.selecting = false),
                    )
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
                                canvas_bounds.set(Some(bounds));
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
                                    for (sel_page, r) in &selection_rects {
                                        if sel_page == page {
                                            window.paint_quad(fill(
                                                Bounds {
                                                    origin: point(
                                                        x + px(r.x * zoom),
                                                        y + px(r.y * zoom),
                                                    ),
                                                    size: size(
                                                        px(r.w * zoom),
                                                        px(r.h * zoom),
                                                    ),
                                                },
                                                rgba(0x2f6fed55),
                                            ));
                                        }
                                    }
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
                                    if caret_visible
                                        && let Some((caret_page, r)) = &caret_rect
                                        && caret_page == page
                                    {
                                        window.paint_quad(fill(
                                            Bounds {
                                                origin: point(
                                                    x + px(r.x * zoom),
                                                    y + px(r.y * zoom),
                                                ),
                                                size: size(
                                                    px((r.w * zoom).max(2.0)),
                                                    px(r.h * zoom),
                                                ),
                                            },
                                            rgb(0x1a73e8),
                                        ));
                                    }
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
            move |_, cx| cx.new(|cx| Shell::new(doc, cx)),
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
