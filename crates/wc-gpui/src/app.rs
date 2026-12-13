//! Window shell (issue #9) + editing surface (#10): honest toolbar
//! (Open / zoom only — every control works), status bar, virtual
//! viewport painting visible pages ±1, discrete zoom 50–200% + fit
//! width, click/drag hit-testing, keyboard navigation, blinking
//! caret + selection overlay, typing loop, plain clipboard, and
//! EntityInputHandler IME with separate preedit (#11).

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, FocusHandle,
    Font, FontStyle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PathPromptOptions, Pixels, Point, Render, ScrollEvent, TextRun, UTF16Selection,
    Window, WindowBounds, WindowOptions, div, fill, point, prelude::*, px, rgb, rgba, size,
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

pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Byte offset for a UTF-16 offset, clamped to a char boundary.
pub fn byte_for_utf16(s: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in s.char_indices() {
        if units >= utf16 {
            return byte;
        }
        units += ch.len_utf16();
    }
    s.len()
}

pub fn utf16_for_byte(s: &str, byte: usize) -> usize {
    utf16_len(&s[..byte.min(s.len())])
}

/// Window in which an exact-match commit after a cancelled
/// composition is treated as that composition's stale ending
/// callback and dropped once (see `Preedit`).
const STALE_CANCEL_WINDOW_MS: u64 = 80;

/// One-shot guard armed when a non-empty composition is aborted:
/// the exact cancelled text, expiring `STALE_CANCEL_WINDOW_MS`
/// after the abort.
struct SuppressedCancel {
    text: String,
    expires_at_ms: u64,
}

/// IME composition state, bound to the (document id, paragraph key)
/// it started in. A stale owner means the document or paragraph
/// changed under it: the composition must be cancelled, never
/// committed or painted into the new context.
///
/// Zero-Hold design (Gemini decision, PR #19): GPUI has no
/// discard-marked-text platform API and callbacks carry no
/// composition token, and in pinned GPUI v0.3.0 on Wayland a
/// one-byte IME `CommitString` arrives as a synthetic `KeyDown`
/// field-identical to a physical plain-ASCII press. Holding
/// ambiguous commits for `KeyUp` proof broke ordinary rollover /
/// repeat / shift-release, so nothing is ever held: input inserts
/// immediately, in arrival order, and `KeyUp` is ignored.
///
/// The only guard is `suppressed`: aborting a non-empty preedit
/// (Escape, click/caret move, document switch) arms it with the
/// exact cancelled text for `STALE_CANCEL_WINDOW_MS`. A commit
/// whose text exactly matches inside the window is dropped once
/// (the stale ending callback, total no-op, range included);
/// anything else — different text, expired window, fresh mark,
/// or another editing/selection event — disarms it and applies
/// immediately. Unmark does not disarm it, so a delayed commit
/// after an unmark is still dropped.
///
/// Bounded loss, accepted for alpha and tracked in #11 (real-
/// display IME verification): retyping the identical text within
/// 80 ms after cancelling its preedit drops exactly that one
/// input (the next one enters), and a stale flush arriving after
/// the window, or with text different from the cancelled preedit,
/// can leak that one commit into the new context — cleanable
/// with one undo/backspace, never held or reordered.
#[derive(Default)]
struct Preedit {
    text: String,
    base: Option<(usize, usize)>,
    selected: Option<Range<usize>>,
    owner: Option<(u64, String)>,
    suppressed: Option<SuppressedCancel>,
}

impl Preedit {
    /// Clear composition state and any suppressed-cancel guard
    /// (live commit/unmark, consumed stale commit).
    fn cancel(&mut self) {
        *self = Self::default();
    }

    fn reset_composition(&mut self) {
        self.text.clear();
        self.base = None;
        self.selected = None;
        self.owner = None;
    }

    fn active(&self) -> bool {
        !self.text.is_empty() || self.base.is_some()
    }

    fn stale(&self, doc_id: u64, paragraph_key: &str) -> bool {
        self.active() && self.owner.as_ref() != Some(&(doc_id, paragraph_key.to_string()))
    }

    /// Boundary abort: drop the marked text and, if it was
    /// non-empty, arm the one-shot suppressed guard with its
    /// exact text so the delayed ending commit is dropped.
    /// No active composition: an already-armed guard is kept
    /// (e.g. Open after a click-cancel), so ordinary typing
    /// after a plain click is never suppressed.
    fn cancel_at_boundary(&mut self, now_ms: u64) {
        if self.active() {
            if !self.text.is_empty() {
                self.suppressed = Some(SuppressedCancel {
                    text: self.text.clone(),
                    expires_at_ms: now_ms + STALE_CANCEL_WINDOW_MS,
                });
            }
            self.reset_composition();
        }
    }

    /// Another editing/selection event touches the guard:
    /// disarm it and let that event execute normally.
    fn disarm_suppressed(&mut self) {
        self.suppressed = None;
    }
}

/// IME commit / plain typing (`replace_text_in_range`), applied
/// immediately in arrival order — never held for `KeyUp`.
/// Returns `Ok(false)` only for a dropped commit: a stale-owner
/// composition commit, or an exact match with the suppressed
/// cancelled text inside its window (one-shot; the guard is
/// spent either way, so the next input enters). A mismatched or
/// expired guard disarms and the commit inserts/replaces exactly
/// as given, explicit range included.
fn commit_replace_text(
    preedit: &mut Preedit,
    doc: &mut DocumentView,
    range: Option<Range<usize>>,
    text: &str,
    now_ms: u64,
) -> Result<bool, String> {
    if preedit.stale(doc.id(), &doc.paragraph_key()) {
        // Owner moved with no boundary first: this ending commit
        // belongs to the old document/paragraph, never insert it
        // into the new context.
        preedit.cancel();
        return Ok(false);
    }
    if let Some(suppressed) = preedit.suppressed.take()
        && !text.is_empty()
        && text == suppressed.text
        && now_ms <= suppressed.expires_at_ms
    {
        return Ok(false);
    }
    let para = doc.paragraph_text();
    if let Some((start, end)) = preedit.base.take() {
        // Commit over the marked base range.
        doc.set_paragraph_selection_bytes(start, end);
    } else if let Some(range) = range {
        let start = byte_for_utf16(&para, range.start);
        let end = byte_for_utf16(&para, range.end).max(start);
        doc.set_paragraph_selection_bytes(start, end);
    }
    preedit.cancel();
    if text.is_empty() {
        if doc.has_selection() {
            doc.backspace()?;
        }
    } else {
        doc.insert_text(text)?;
    }
    Ok(true)
}

/// IME mark (`replace_and_mark_text_in_range`); returns whether
/// the mark was applied. A fresh mark disarms any suppressed
/// guard — the platform ends a killed composition with
/// commit/unmark, not a mark, so a mark is fresh composition by
/// definition. A mark on a stale active composition (owner
/// moved, no boundary yet) aborts it and is ignored.
fn mark_text(
    preedit: &mut Preedit,
    doc: &DocumentView,
    range: Option<Range<usize>>,
    new_text: &str,
    new_selected_range: Option<Range<usize>>,
    now_ms: u64,
) -> bool {
    if preedit.stale(doc.id(), &doc.paragraph_key()) {
        preedit.cancel_at_boundary(now_ms);
        return false;
    }
    preedit.disarm_suppressed();
    if preedit.base.is_none() {
        preedit.owner = Some((doc.id(), doc.paragraph_key()));
        let para = doc.paragraph_text();
        preedit.base = Some(match range {
            Some(range) => {
                let start = byte_for_utf16(&para, range.start);
                let end = byte_for_utf16(&para, range.end).max(start);
                (start, end)
            }
            None => {
                let (anchor, focus) = doc.paragraph_selection_bytes();
                (anchor.min(focus), anchor.max(focus))
            }
        });
    }
    preedit.text = new_text.to_string();
    preedit.selected = new_selected_range;
    if preedit.text.is_empty() {
        preedit.cancel();
    }
    true
}

/// IME unmark (`unmark_text`). Live composition: insert the
/// marked text. Aborted composition: insert nothing and keep
/// the suppressed guard armed — unmark must not open the gate
/// for a delayed stale commit arriving after it. Returns
/// whether text landed.
fn unmark_text(preedit: &mut Preedit, doc: &mut DocumentView, now_ms: u64) -> Result<bool, String> {
    if preedit.stale(doc.id(), &doc.paragraph_key()) {
        preedit.cancel_at_boundary(now_ms);
        return Ok(false);
    }
    if preedit.text.is_empty() {
        return Ok(false);
    }
    let text = std::mem::take(&mut preedit.text);
    if let Some((start, end)) = preedit.base.take() {
        doc.set_paragraph_selection_bytes(start, end);
    }
    preedit.cancel();
    doc.insert_text(&text)?;
    Ok(true)
}

/// UTF-16 character index at a page point, in the caret
/// paragraph's coordinates. Points in another paragraph return
/// `None`: their offset is meaningless in the IME model.
fn character_index_at(doc: &DocumentView, page: usize, x: f32, y: f32) -> Option<usize> {
    let (key, para, off) = doc.hit_probe(page, x, y)?;
    if key != doc.paragraph_key() {
        return None;
    }
    Some(utf16_for_byte(&para, off.min(para.len())))
}

struct Shell {
    doc: Rc<RefCell<DocumentView>>,
    focus: FocusHandle,
    canvas_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    selecting: bool,
    caret_on: Rc<Cell<bool>>,
    /// IME preedit, kept out of the document until commit (#11).
    preedit: Preedit,
    /// Monotonic clock origin for the suppressed-cancel window.
    started: Instant,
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
            preedit: Preedit::default(),
            started: Instant::now(),
            zoom: 1.0,
            fit: false,
            scroll_y: 0.0,
            viewport: Rc::new(Cell::new((900.0, 700.0))),
            painter: Rc::new(RefCell::new(Painter::new())),
            status: "Alpha — editing shell".into(),
            painted_once: false,
        }
    }

    fn preedit_stale(&self) -> bool {
        let doc = self.doc.borrow();
        self.preedit.stale(doc.id(), &doc.paragraph_key())
    }

    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Abort the composition if its document/paragraph owner
    /// changed, arming the suppressed guard so its exact-text
    /// ending commit is dropped once (see `Preedit`).
    fn drop_stale_preedit(&mut self) {
        if self.preedit_stale() {
            let now = self.now_ms();
            self.preedit.cancel_at_boundary(now);
        }
    }

    /// Boundary cancel with platform notification: marked range
    /// becomes `None` and the IME panel position is invalidated so
    /// the candidate window dismisses instead of following the
    /// caret into the new context.
    fn cancel_composition_at_boundary(&mut self, window: &Window) {
        if self.preedit.active() {
            let now = self.now_ms();
            self.preedit.cancel_at_boundary(now);
            window.invalidate_character_coordinates();
        } else {
            // Another editing/selection event: disarm the guard
            // and let this event execute normally.
            self.preedit.disarm_suppressed();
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
        // Clicking away ends any composition; its commit must not
        // land at the new caret.
        self.cancel_composition_at_boundary(window);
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

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;
        let extend = ks.modifiers.shift;
        let cmd_mod = ks.modifiers.control || ks.modifiers.platform;
        // Keys that move the caret or edit the document end any
        // composition first (copy/escape leave it to the platform).
        let boundary_key = matches!(
            ks.key.as_str(),
            "backspace"
                | "delete"
                | "enter"
                | "tab"
                | "left"
                | "right"
                | "up"
                | "down"
                | "home"
                | "end"
                | "pageup"
                | "pagedown"
        ) || (cmd_mod && matches!(ks.key.as_str(), "a" | "x" | "v"));
        if boundary_key {
            self.cancel_composition_at_boundary(window);
        }
        // Printable key presses insert via EntityInputHandler
        // immediately on commit; key-down itself must not touch
        // the suppressed guard (a stale one-byte Wayland IME
        // commit arrives as exactly this event, see `Preedit`).
        // Plain clipboard + select-all (#11). Printable text arrives
        // via EntityInputHandler, not key_down (no double insert).
        if cmd_mod {
            match ks.key.as_str() {
                "a" => {
                    let _ = self.doc.borrow_mut().select_all();
                    cx.notify();
                    return;
                }
                "c" => {
                    if let Ok(text) = self.doc.borrow_mut().copy_plain() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    return;
                }
                "x" => {
                    if let Ok(text) = self.doc.borrow_mut().cut_plain() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    self.caret_on.set(true);
                    cx.notify();
                    return;
                }
                "v" => {
                    let text = cx
                        .read_from_clipboard()
                        .and_then(|item| item.text().map(|t| t.to_string()));
                    let result = match text {
                        Some(t) => self.doc.borrow_mut().paste_plain(&t),
                        None => Err("the clipboard is empty".into()),
                    };
                    if let Err(e) = result {
                        self.status = e;
                    }
                    self.caret_on.set(true);
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }
        match ks.key.as_str() {
            "backspace" => {
                let _ = self.doc.borrow_mut().backspace();
                self.caret_on.set(true);
                cx.notify();
                return;
            }
            "delete" => {
                let _ = self.doc.borrow_mut().delete_forward();
                self.caret_on.set(true);
                cx.notify();
                return;
            }
            "enter" => {
                let _ = self.doc.borrow_mut().new_paragraph();
                self.caret_on.set(true);
                cx.notify();
                return;
            }
            "tab" => {
                let _ = self.doc.borrow_mut().tab();
                self.caret_on.set(true);
                cx.notify();
                return;
            }
            "escape" => {
                self.cancel_composition_at_boundary(window);
                cx.notify();
                return;
            }
            _ => {}
        }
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
                            // Composition belongs to the old document:
                            // abort it so its exact-text ending commit
                            // inside the window is dropped, not
                            // inserted into the new document.
                            let now = shell.now_ms();
                            shell.preedit.cancel_at_boundary(now);
                            shell.selecting = false;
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
        self.drop_stale_preedit();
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
            if std::env::var_os("WC_DEMO_EDIT").is_some() {
                // Scripted evidence: type, select, preedit (screenshot).
                let mut doc = self.doc.borrow_mut();
                let _ = doc.nav("caret.docStart", false);
                let _ = doc.insert_text("Typed in GPUI: ");
                let _ = doc.nav("caret.home", false);
                let _ = doc.nav("caret.end", true);
                drop(doc);
                self.preedit.text = "preedit".into();
                self.preedit.base = Some((0, 0));
                self.preedit.owner =
                    Some((self.doc.borrow().id(), self.doc.borrow().paragraph_key()));
            }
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
        let preedit = self.preedit.text.clone();
        let entity = cx.entity();
        let focus = self.focus.clone();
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
                                window.handle_input(
                                    &focus,
                                    ElementInputHandler::new(bounds, entity.clone()),
                                    cx,
                                );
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
                                    if !preedit.is_empty()
                                        && let Some((caret_page, r)) = &caret_rect
                                        && caret_page == page
                                    {
                                        let font_size = px(r.h * zoom * 0.85);
                                        let line = window.text_system().shape_line(
                                            preedit.clone().into(),
                                            font_size,
                                            &[TextRun {
                                                len: preedit.len(),
                                                font: Font {
                                                    family: "sans-serif".into(),
                                                    features: Default::default(),
                                                    fallbacks: None,
                                                    weight: FontWeight::NORMAL,
                                                    style: FontStyle::Normal,
                                                },
                                                color: rgb(0x111111).into(),
                                                background_color: None,
                                                underline: None,
                                                strikethrough: None,
                                            }],
                                            None,
                                        );
                                        let origin = point(
                                            x + px(r.x * zoom),
                                            y + px(r.y * zoom),
                                        );
                                        window.paint_quad(fill(
                                            Bounds {
                                                origin,
                                                size: size(line.width, px(r.h * zoom)),
                                            },
                                            rgba(0xfff3b0ee),
                                        ));
                                        let _ = line.paint(
                                            origin,
                                            px(r.h * zoom),
                                            gpui::TextAlign::Left,
                                            None,
                                            window,
                                            cx,
                                        );
                                        window.paint_quad(fill(
                                            Bounds {
                                                origin: point(
                                                    origin.x,
                                                    origin.y + px(r.h * zoom - 2.0),
                                                ),
                                                size: size(line.width, px(2.0)),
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

impl Shell {
    /// Virtual paragraph text: preedit spliced over its base range.
    fn virtual_text(&self) -> String {
        let para = self.doc.borrow().paragraph_text();
        match self.preedit.base {
            Some((start, end))
                if !self.preedit.text.is_empty()
                    && !self
                        .preedit
                        .stale(self.doc.borrow().id(), &self.doc.borrow().paragraph_key()) =>
            {
                let start = start.min(para.len());
                let end = end.min(para.len()).max(start);
                format!("{}{}{}", &para[..start], self.preedit.text, &para[end..])
            }
            _ => para,
        }
    }

    fn page_origin(&self, page: usize) -> Option<Point<Pixels>> {
        let bounds = self.canvas_bounds.get()?;
        let zoom = self.effective_zoom();
        let (offsets, _, _) = self.page_offsets(zoom);
        let (pw, _) = self.doc.borrow().page_size(page);
        Some(point(
            bounds.origin.x + px(((f32::from(bounds.size.width) - pw * zoom) / 2.0).max(16.0)),
            bounds.origin.y + px(offsets.get(page)? - self.scroll_y),
        ))
    }
}

impl EntityInputHandler for Shell {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.virtual_text();
        let start = byte_for_utf16(&text, range.start);
        let end = byte_for_utf16(&text, range.end).max(start);
        *adjusted_range = Some(utf16_for_byte(&text, start)..utf16_for_byte(&text, end));
        Some(text[start..end].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.drop_stale_preedit();
        if !self.preedit.text.is_empty() {
            let (base_start, _) = self.preedit.base.unwrap_or((0, 0));
            let para = self.doc.borrow().paragraph_text();
            let start = utf16_for_byte(&para, base_start.min(para.len()));
            let sel = self
                .preedit
                .selected
                .clone()
                .unwrap_or(0..utf16_len(&self.preedit.text));
            return Some(UTF16Selection {
                range: start + sel.start..start + sel.end,
                reversed: false,
            });
        }
        let para = self.doc.borrow().paragraph_text();
        let (anchor, focus) = self.doc.borrow().paragraph_selection_bytes();
        let (a, f) = (
            utf16_for_byte(&para, anchor.min(para.len())),
            utf16_for_byte(&para, focus.min(para.len())),
        );
        Some(UTF16Selection {
            range: a.min(f)..a.max(f),
            reversed: anchor > focus,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        if self.preedit.text.is_empty()
            || self
                .preedit
                .stale(self.doc.borrow().id(), &self.doc.borrow().paragraph_key())
        {
            return None;
        }
        let (base_start, _) = self.preedit.base.unwrap_or((0, 0));
        let para = self.doc.borrow().paragraph_text();
        let start = utf16_for_byte(&para, base_start.min(para.len()));
        Some(start..start + utf16_len(&self.preedit.text))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // Aborted composition inserts nothing and keeps the
        // suppressed guard armed (see `unmark_text`).
        let now = self.now_ms();
        if let Err(e) = unmark_text(&mut self.preedit, &mut self.doc.borrow_mut(), now) {
            self.status = e;
        }
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Zero-Hold: insert immediately, except a stale-owner
        // commit or the exact suppressed text inside its window.
        let now = self.now_ms();
        let result = commit_replace_text(
            &mut self.preedit,
            &mut self.doc.borrow_mut(),
            range,
            text,
            now,
        );
        match result {
            Ok(true) => self.caret_on.set(true),
            Ok(false) => {}
            Err(e) => self.status = e,
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.now_ms();
        mark_text(
            &mut self.preedit,
            &self.doc.borrow(),
            range,
            new_text,
            new_selected_range,
            now,
        );
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.drop_stale_preedit();
        // Accurate engine rect for document ranges; shaped preedit
        // width for ranges inside the marked text.
        let para = self.doc.borrow().paragraph_text();
        let zoom = self.effective_zoom();
        if !self.preedit.text.is_empty()
            && let Some(marked) = self.marked_text_range(window, cx)
            && range_utf16.start >= marked.start
            && range_utf16.end <= marked.end
        {
            let (page, r) = self.doc.borrow().caret_rect()?;
            let origin = self.page_origin(page)?;
            let font_size = px(r.h * zoom * 0.85);
            let line = window.text_system().shape_line(
                self.preedit.text.clone().into(),
                font_size,
                &[TextRun {
                    len: self.preedit.text.len(),
                    font: Font {
                        family: "sans-serif".into(),
                        features: Default::default(),
                        fallbacks: None,
                        weight: FontWeight::NORMAL,
                        style: FontStyle::Normal,
                    },
                    color: rgb(0x111111).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            );
            return Some(Bounds {
                origin: point(origin.x + px(r.x * zoom), origin.y + px(r.y * zoom)),
                size: size(line.width.max(px(2.0)), px(r.h * zoom)),
            });
        }
        let start = byte_for_utf16(&para, range_utf16.start);
        let end = byte_for_utf16(&para, range_utf16.end).max(start);
        let (page, r) = self.doc.borrow().paragraph_range_rect(start, end)?;
        let origin = self.page_origin(page)?;
        Some(Bounds {
            origin: point(origin.x + px(r.x * zoom), origin.y + px(r.y * zoom)),
            size: size(px((r.w * zoom).max(2.0)), px(r.h * zoom)),
        })
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let (page, x, y) = self.page_point(point)?;
        // Read-only probe: selection and page hint must not move.
        character_index_at(&self.doc.borrow(), page, x, y)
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
    #[test]
    fn preedit_bound_to_document_and_paragraph() {
        let mut p = Preedit {
            text: "かな".into(),
            base: Some((3, 3)),
            selected: Some(0..2),
            owner: Some((7, "Body:0".into())),
            suppressed: Some(SuppressedCancel {
                text: "x".into(),
                expires_at_ms: 80,
            }),
        };
        assert!(!p.stale(7, "Body:0"));
        // New document (Open) or caret paragraph change: stale.
        assert!(p.stale(8, "Body:0"));
        assert!(p.stale(7, "Body:1"));
        p.cancel();
        assert!(p.text.is_empty() && p.base.is_none() && p.owner.is_none());
        assert!(p.suppressed.is_none());
        assert!(!p.stale(8, "Body:1"));
    }

    fn composing_in(doc: &DocumentView) -> Preedit {
        composing_text(doc, "かな")
    }

    fn composing_text(doc: &DocumentView, text: &str) -> Preedit {
        let mut p = Preedit::default();
        assert!(mark_text(
            &mut p,
            doc,
            None,
            text,
            Some(0..utf16_len(text)),
            0
        ));
        p
    }

    fn doc_at_start() -> DocumentView {
        let mut doc = DocumentView::sample();
        doc.nav("caret.docStart", false).unwrap();
        doc
    }

    #[test]
    fn stale_commit_after_open_is_total_noop() {
        // Composition starts in document A, Open swaps in B, then
        // the platform commits the exact cancelled text inside
        // the window: nothing may land in B, with or without an
        // explicit replacement range.
        for range in [None, Some(0..3)] {
            let doc_a = DocumentView::sample();
            let mut preedit = composing_in(&doc_a);
            preedit.cancel_at_boundary(0); // Open boundary
            let mut doc_b = DocumentView::sample();
            let before = doc_b.paragraph_text();
            let applied = commit_replace_text(&mut preedit, &mut doc_b, range, "かな", 20).unwrap();
            assert!(!applied);
            assert_eq!(doc_b.paragraph_text(), before);
            assert!(!doc_b.dirty());
            assert!(!preedit.active() && preedit.suppressed.is_none());
        }
        // Even without the boundary abort (owner mismatch
        // detected at commit time) the commit is a no-op.
        let doc_a = DocumentView::sample();
        let mut preedit = composing_in(&doc_a);
        let mut doc_b = DocumentView::sample();
        let before = doc_b.paragraph_text();
        assert!(!commit_replace_text(&mut preedit, &mut doc_b, Some(0..3), "かな", 0).unwrap());
        assert_eq!(doc_b.paragraph_text(), before);
        assert!(!doc_b.dirty());
    }

    #[test]
    fn stale_commit_after_paragraph_change_is_total_noop() {
        for range in [None, Some(0..3)] {
            let mut doc = doc_at_start();
            let mut preedit = composing_in(&doc);
            doc.nav("caret.paraDown", false).unwrap();
            doc.nav("caret.paraDown", false).unwrap();
            assert!(preedit.stale(doc.id(), &doc.paragraph_key()));
            let before = doc.paragraph_text();
            let applied = commit_replace_text(&mut preedit, &mut doc, range, "かな", 0).unwrap();
            assert!(!applied);
            assert_eq!(doc.paragraph_text(), before);
            assert!(!doc.dirty());
        }
    }

    #[test]
    fn cancel_without_terminal_callback_fresh_input_lives() {
        // Boundary abort, then the platform never sends
        // commit/unmark. Fresh mark/input after the boundary
        // must live immediately, not be swallowed or held.
        let mut doc = doc_at_start();
        let mut preedit = composing_in(&doc);
        preedit.cancel_at_boundary(0);
        assert!(preedit.suppressed.is_some());
        // Fresh mark disarms the guard and commits.
        assert!(mark_text(&mut preedit, &doc, None, "あ", Some(0..1), 5));
        assert!(preedit.suppressed.is_none());
        assert_eq!(preedit.text, "あ");
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "あ", 6).unwrap());
        assert!(doc.paragraph_text().starts_with('あ'));

        // Fresh plain typing with different text applies at once.
        let mut preedit = composing_in(&doc);
        preedit.cancel_at_boundary(10);
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "X", 15).unwrap());
        assert!(doc.paragraph_text().contains('X'));
        assert!(preedit.suppressed.is_none());
    }

    #[test]
    fn unmark_does_not_open_gate_for_delayed_stale_commit() {
        // Boundary abort, unmark arrives, then the dead
        // composition's delayed exact-text commit inside the
        // window. Unmark must not disarm the guard.
        let mut doc = doc_at_start();
        let mut preedit = composing_in(&doc);
        preedit.cancel_at_boundary(0);
        let before = doc.paragraph_text();
        assert!(!unmark_text(&mut preedit, &mut doc, 10).unwrap());
        assert!(preedit.suppressed.is_some());
        assert_eq!(doc.paragraph_text(), before);
        assert!(!commit_replace_text(&mut preedit, &mut doc, None, "かな", 20).unwrap());
        assert_eq!(doc.paragraph_text(), before);
        assert!(!doc.dirty());
        // Typing recovers afterwards: fresh mark and plain input.
        assert!(mark_text(&mut preedit, &doc, None, "あ", Some(0..1), 25));
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "あ", 26).unwrap());
        assert!(doc.paragraph_text().starts_with('あ'));
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "Z", 27).unwrap());
        assert!(doc.paragraph_text().contains('Z'));

        // Live unmark still inserts the marked text.
        let mut preedit = composing_in(&doc);
        assert!(unmark_text(&mut preedit, &mut doc, 30).unwrap());
        assert!(doc.paragraph_text().contains("かな"));
        assert!(!preedit.active() && preedit.suppressed.is_none());
    }

    #[test]
    fn synthetic_one_byte_commit_after_unmark_is_noop() {
        // Wayland: a one-byte IME commit arrives as a synthetic
        // KeyDown identical to a physical press, with no KeyUp.
        // Zero-Hold never waits for KeyUp: the exact cancelled
        // text inside the window is dropped once, and fresh
        // typing right after inserts immediately.
        let mut doc = doc_at_start();
        let mut preedit = composing_text(&doc, "a");
        preedit.cancel_at_boundary(0);
        assert!(!unmark_text(&mut preedit, &mut doc, 10).unwrap());
        assert!(preedit.suppressed.is_some());
        let before = doc.paragraph_text();
        assert!(!commit_replace_text(&mut preedit, &mut doc, None, "a", 20).unwrap());
        assert_eq!(doc.paragraph_text(), before);
        assert!(!doc.dirty());
        // One-shot spent: fresh typing enters at once, no KeyUp.
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "b", 25).unwrap());
        assert!(doc.paragraph_text().starts_with('b'));
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "a", 30).unwrap());
        assert!(doc.paragraph_text().starts_with("ba"));
    }

    #[test]
    fn same_paragraph_commit_and_typing_still_edit() {
        let mut doc = doc_at_start();
        // Live composition commits over its base range.
        let mut preedit = composing_in(&doc);
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "かな", 0).unwrap());
        assert!(doc.paragraph_text().starts_with("かな"));
        assert!(doc.dirty());
        // Plain typing with an explicit range replaces it.
        let mut none = Preedit::default();
        assert!(commit_replace_text(&mut none, &mut doc, Some(0..2), "AB", 1).unwrap());
        assert!(doc.paragraph_text().starts_with("AB"));
        // Empty text over a range deletes the range.
        assert!(commit_replace_text(&mut none, &mut doc, Some(0..2), "", 2).unwrap());
        assert!(!doc.paragraph_text().starts_with("AB"));
    }

    // Gemini Zero-Hold acceptance tests, deterministic clock.

    #[test]
    fn stale_commit_exact_1byte_within_window_dropped() {
        let mut doc = doc_at_start();
        let mut preedit = composing_text(&doc, "a");
        preedit.cancel_at_boundary(0);
        let before = doc.paragraph_text();
        assert!(!commit_replace_text(&mut preedit, &mut doc, None, "a", 20).unwrap());
        assert_eq!(doc.paragraph_text(), before);
        assert!(!doc.dirty());
        assert!(preedit.suppressed.is_none());
    }

    #[test]
    fn stale_commit_multibyte_within_window_dropped() {
        let mut doc = doc_at_start();
        let mut preedit = composing_text(&doc, "日本");
        preedit.cancel_at_boundary(0);
        let before = doc.paragraph_text();
        assert!(!commit_replace_text(&mut preedit, &mut doc, None, "日本", 15).unwrap());
        assert_eq!(doc.paragraph_text(), before);
        assert!(!doc.dirty());
    }

    #[test]
    fn fresh_typing_different_char_immediately_after_abort() {
        let mut doc = doc_at_start();
        let mut preedit = composing_text(&doc, "a");
        preedit.cancel_at_boundary(0);
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "b", 5).unwrap());
        assert!(doc.paragraph_text().starts_with('b'));
        assert!(preedit.suppressed.is_none());
    }

    #[test]
    fn fresh_typing_same_char_after_window_commits() {
        let mut doc = doc_at_start();
        let mut preedit = composing_text(&doc, "a");
        preedit.cancel_at_boundary(0);
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "a", 81).unwrap());
        assert!(doc.paragraph_text().starts_with('a'));
        assert!(preedit.suppressed.is_none());
    }

    #[test]
    fn bounded_loss_same_1byte_within_window_drops_only_once() {
        let mut doc = doc_at_start();
        let mut preedit = composing_text(&doc, "a");
        preedit.cancel_at_boundary(0);
        let before = doc.paragraph_text();
        assert!(!commit_replace_text(&mut preedit, &mut doc, None, "a", 10).unwrap());
        assert_eq!(doc.paragraph_text(), before);
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "a", 20).unwrap());
        assert!(doc.paragraph_text().starts_with('a'));
    }

    #[test]
    fn rollover_preserves_exact_order() {
        // Down a, Down b, Up b, Up a: commits insert on arrival,
        // KeyUp is ignored, so order is exactly "ab".
        let mut doc = doc_at_start();
        let mut preedit = Preedit::default();
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "a", 0).unwrap());
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "b", 1).unwrap());
        assert!(doc.paragraph_text().starts_with("ab"));
    }

    #[test]
    fn key_repeat_commits_every_event_without_keyup() {
        let mut doc = doc_at_start();
        let mut preedit = Preedit::default();
        for t in 0..5 {
            assert!(commit_replace_text(&mut preedit, &mut doc, None, "x", t).unwrap());
        }
        assert!(doc.paragraph_text().starts_with("xxxxx"));
    }

    #[test]
    fn shift_released_before_key_does_not_discard() {
        // Down Shift, Down "A", Up Shift, Up "a": the commit
        // already landed on arrival; releases discard nothing.
        let mut doc = doc_at_start();
        let mut preedit = Preedit::default();
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "A", 0).unwrap());
        assert!(doc.paragraph_text().starts_with('A'));
    }

    #[test]
    fn missing_keyup_on_blur_leaves_clean_state() {
        // Down "a", focus lost/gained with no KeyUp, Down "b".
        let mut doc = doc_at_start();
        let mut preedit = Preedit::default();
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "a", 0).unwrap());
        preedit.disarm_suppressed();
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "b", 1).unwrap());
        assert!(doc.paragraph_text().starts_with("ab"));
        assert!(preedit.text.is_empty() && preedit.suppressed.is_none());
    }

    #[test]
    fn character_index_rejects_other_paragraph() {
        let mut doc = DocumentView::sample();
        doc.nav("caret.docStart", false).unwrap();
        let (page, caret) = doc.caret_rect().unwrap();
        // Point at the caret: index in the caret paragraph.
        let idx = character_index_at(&doc, page, caret.x + 1.0, caret.y + caret.h / 2.0);
        assert_eq!(idx, Some(0));
        // Point far below (another paragraph): no index.
        let (pw, _) = doc.page_size(0);
        assert_eq!(character_index_at(&doc, 0, pw / 2.0, 400.0), None);
    }

    #[test]
    fn utf16_byte_roundtrip() {
        let s = "a\u{1f600}b\u{65e5}";
        assert_eq!(utf16_len(s), 5);
        assert_eq!(byte_for_utf16(s, 0), 0);
        assert_eq!(byte_for_utf16(s, 1), 1);
        assert_eq!(byte_for_utf16(s, 3), 5);
        assert_eq!(byte_for_utf16(s, 99), s.len());
        assert_eq!(utf16_for_byte(s, 5), 3);
    }
}
