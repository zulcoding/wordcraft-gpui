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

use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, FocusHandle,
    Font, FontStyle, FontWeight, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PathPromptOptions, Pixels, Point, Render, ScrollEvent, TextRun,
    UTF16Selection, Window, WindowBounds, WindowOptions, div, fill, point, prelude::*, px, rgb,
    rgba, size,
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

/// IME composition state, bound to the (document id, paragraph key)
/// it started in. A stale owner means the document or paragraph
/// changed under it: the composition must be cancelled, never
/// committed or painted into the new context.
///
/// GPUI has no discard-marked-text platform API and callbacks carry
/// no composition token, so generations separate stale from fresh:
///
/// - Boundary cancel (Open, caret leaving the paragraph) kills the
///   current generation and leaves a one-shot tombstone
///   (`dead_generation`). The next bare commit — the killed
///   composition's delayed ending callback — is a total no-op,
///   never an insert into the new document/paragraph.
/// - A mark after the boundary starts a new generation and lives:
///   the platform ends a killed composition with commit/unmark,
///   not with a mark, so a mark is fresh composition by definition.
///   Without this, a cancel whose terminal callback never arrives
///   would swallow fresh composition forever.
/// - Unmark does not clear the tombstone: a delayed commit arriving
///   after the unmark is still the dead generation and stays a
///   no-op. Only swallowing that commit or a fresh mark retires it.
/// - A printable key press must NOT retire it either. In pinned
///   GPUI v0.3.0 on Wayland, a one-byte IME `CommitString` is
///   delivered as a synthetic `KeyDown` (`modifiers` default,
///   `key == key_char == commit text`, `is_held: false`) before
///   the commit reaches the input handler — field-for-field
///   identical to a physical plain-ASCII key press, so the two
///   cannot be told apart at key-down time. The one signal that
///   differs is the key release: a physical press produces a
///   `KeyUp`, the synthetic commit never does. So a one-byte
///   commit arriving while tombstoned is held
///   (`swallowed_awaiting_key_up`) instead of inserted, and only
///   lands if the matching physical `KeyUp` follows; a stale
///   synthetic commit is dropped for good. Fresh multibyte
///   typing needs no hold: the synthetic path is one-byte only,
///   so a multibyte commit preceded by its matching key press is
///   fresh by construction and applies immediately.
#[derive(Default)]
struct Preedit {
    text: String,
    base: Option<(usize, usize)>,
    selected: Option<Range<usize>>,
    owner: Option<(u64, String)>,
    /// Current composition generation; bumped at every boundary.
    generation: u64,
    /// Generation killed at a boundary, awaiting its delayed
    /// terminal commit (one-shot tombstone).
    dead_generation: Option<u64>,
    /// `key_char` of the latest printable key press, consumed by
    /// the commit it produces. Records the gesture only; it never
    /// retires the tombstone (see above).
    pending_key_char: Option<String>,
    /// One-byte commit held while tombstoned, awaiting proof it
    /// came from a physical key (matching `KeyUp`) rather than a
    /// stale synthetic Wayland commit (no `KeyUp` ever).
    swallowed_awaiting_key_up: Option<String>,
}

impl Preedit {
    /// Clear composition state and any tombstone (live commit,
    /// swallowed stale commit, fresh epoch).
    fn cancel(&mut self) {
        let generation = self.generation;
        *self = Self {
            generation,
            ..Self::default()
        };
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

    fn tombstoned(&self) -> bool {
        self.dead_generation.is_some()
    }

    fn stale(&self, doc_id: u64, paragraph_key: &str) -> bool {
        self.active() && self.owner.as_ref() != Some(&(doc_id, paragraph_key.to_string()))
    }

    /// Dead composition: tombstoned at a boundary, or owner moved.
    /// Its commit/unmark must not touch the document.
    fn dead(&self, doc_id: u64, paragraph_key: &str) -> bool {
        self.tombstoned() || self.stale(doc_id, paragraph_key)
    }

    /// Boundary cancel: kill the current generation, drop the
    /// marked text, keep its tombstone so the delayed ending
    /// commit is swallowed. No active composition: no tombstone,
    /// so ordinary typing after a plain click is never swallowed.
    fn cancel_at_boundary(&mut self) {
        if self.active() {
            self.dead_generation = Some(self.generation);
            self.generation += 1;
            self.reset_composition();
        }
    }

    /// Printable key press: record its `key_char` for the commit
    /// that follows, but do NOT retire the tombstone — a stale
    /// one-byte Wayland IME commit arrives as exactly this event
    /// (see the type docs). Whether the commit is fresh is decided
    /// in `commit_replace_text` / `recover_swallowed_on_key_up`.
    fn note_key_down(&mut self, key_char: Option<String>) {
        self.pending_key_char = key_char;
    }

    /// Boundary gesture (mouse down, caret/edit key, Open): any
    /// held commit or unconsumed key gesture belongs to the old
    /// context and must not land at the new caret.
    fn note_boundary_gesture(&mut self) {
        self.pending_key_char = None;
        self.swallowed_awaiting_key_up = None;
    }
}

/// IME commit / plain typing (`replace_text_in_range`). Returns
/// `Ok(false)` for a stale or boundary-cancelled generation: a
/// total no-op (range `None` or `Some`) that retires the one-shot
/// tombstone, so typing recovers on the next input. The one
/// exception is fresh multibyte typing while only a tombstone
/// remains (cancel whose terminal callback never arrived): the
/// synthetic Wayland commit path is one-byte only, so a
/// multibyte commit preceded by its matching key press cannot be
/// the dead generation and applies. A one-byte commit in that
/// state is ambiguous (physical press vs stale synthetic commit
/// are identical events), so it is held for
/// `recover_swallowed_on_key_up` instead of inserted. Live
/// compositions and ordinary fresh typing insert/replace exactly
/// as before.
fn commit_replace_text(
    preedit: &mut Preedit,
    doc: &mut DocumentView,
    range: Option<Range<usize>>,
    text: &str,
) -> Result<bool, String> {
    let key_char = preedit.pending_key_char.take();
    if preedit.dead(doc.id(), &doc.paragraph_key()) {
        let tombstone_only = preedit.tombstoned() && !preedit.active();
        let preceded_by_key = key_char.as_deref() == Some(text) && !text.is_empty();
        if !(tombstone_only && preceded_by_key && text.len() > 1) {
            let held = (preceded_by_key && text.len() == 1).then(|| text.to_string());
            preedit.cancel();
            preedit.swallowed_awaiting_key_up = held;
            return Ok(false);
        }
        // Fresh multibyte typing: retire the tombstone, fall
        // through and apply.
        preedit.dead_generation = None;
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

/// Physical key release: proof that a held one-byte commit came
/// from a real key press, not a stale synthetic Wayland commit
/// (which never produces a `KeyUp`). Insert the held text at the
/// caret; anything else is a no-op. Returns whether text landed.
/// A held commit whose key is released outside the window, or
/// after a boundary gesture cleared it, is dropped — bounded to
/// that one character, never inserted into the wrong context.
fn recover_swallowed_on_key_up(
    preedit: &mut Preedit,
    doc: &mut DocumentView,
    key: &str,
    key_char: Option<&str>,
) -> Result<bool, String> {
    let Some(held) = preedit.swallowed_awaiting_key_up.take() else {
        return Ok(false);
    };
    // Shift may be released before the key, so the release can
    // report the unshifted character for a shifted commit.
    let matches = key_char == Some(held.as_str())
        || key == held
        || key.eq_ignore_ascii_case(&held)
        || key_char.is_some_and(|c| c.eq_ignore_ascii_case(&held));
    if !matches {
        return Ok(false);
    }
    doc.insert_text(&held)?;
    Ok(true)
}

/// IME mark (`replace_and_mark_text_in_range`); returns whether
/// the mark was applied. A mark on a stale active composition
/// (owner moved, no boundary yet) tombstones it and is ignored.
/// A mark when only a tombstone remains starts a fresh generation
/// in the current context and lives — otherwise a cancel whose
/// terminal callback never arrives would swallow fresh input.
fn mark_text(
    preedit: &mut Preedit,
    doc: &DocumentView,
    range: Option<Range<usize>>,
    new_text: &str,
    new_selected_range: Option<Range<usize>>,
) -> bool {
    if preedit.stale(doc.id(), &doc.paragraph_key()) {
        preedit.cancel_at_boundary();
        return false;
    }
    // Fresh generation: retire any tombstone from a killed one,
    // and drop any held commit / key gesture from before it.
    preedit.dead_generation = None;
    preedit.pending_key_char = None;
    preedit.swallowed_awaiting_key_up = None;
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
/// marked text. Dead generation: insert nothing and keep the
/// tombstone armed — unmark must not open the gate for a delayed
/// stale commit arriving after it. Returns whether text landed.
fn unmark_text(preedit: &mut Preedit, doc: &mut DocumentView) -> Result<bool, String> {
    preedit.pending_key_char = None;
    if preedit.dead(doc.id(), &doc.paragraph_key()) {
        // Tombstone a stale active composition; an existing
        // tombstone stays armed for the delayed commit.
        preedit.cancel_at_boundary();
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

    /// Tombstone the composition if its document/paragraph owner
    /// changed, so its ending commit is swallowed (see `Preedit`).
    fn drop_stale_preedit(&mut self) {
        if self.preedit_stale() {
            self.preedit.cancel_at_boundary();
        }
    }

    /// Boundary cancel with platform notification: marked range
    /// becomes `None` and the IME panel position is invalidated so
    /// the candidate window dismisses instead of following the
    /// caret into the new context.
    fn cancel_composition_at_boundary(&mut self, window: &Window) {
        self.preedit.note_boundary_gesture();
        if self.preedit.active() {
            self.preedit.cancel_at_boundary();
            window.invalidate_character_coordinates();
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
        } else if ks.key_char.is_some() && !cmd_mod {
            // Printable key press: record the gesture for its
            // commit, but never retire the tombstone here — a
            // stale one-byte Wayland IME commit arrives as this
            // exact event (see `Preedit` docs).
            self.preedit.note_key_down(ks.key_char.clone());
        }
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

    fn on_key_up(&mut self, ev: &KeyUpEvent, cx: &mut Context<Self>) {
        // A physical release proves a held one-byte commit was
        // fresh typing, not a stale synthetic Wayland commit.
        let ks = &ev.keystroke;
        match recover_swallowed_on_key_up(
            &mut self.preedit,
            &mut self.doc.borrow_mut(),
            &ks.key,
            ks.key_char.as_deref(),
        ) {
            Ok(true) => {
                self.caret_on.set(true);
                cx.notify();
            }
            Ok(false) => {}
            Err(e) => self.status = e,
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
                            // tombstone it so its ending commit is a
                            // no-op in the new document, not an insert.
                            shell.preedit.note_boundary_gesture();
                            shell.preedit.cancel_at_boundary();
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
            .on_key_up(cx.listener(|s, ev: &KeyUpEvent, _, cx| s.on_key_up(ev, cx)))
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
                        .dead(self.doc.borrow().id(), &self.doc.borrow().paragraph_key()) =>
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
                .dead(self.doc.borrow().id(), &self.doc.borrow().paragraph_key())
        {
            return None;
        }
        let (base_start, _) = self.preedit.base.unwrap_or((0, 0));
        let para = self.doc.borrow().paragraph_text();
        let start = utf16_for_byte(&para, base_start.min(para.len()));
        Some(start..start + utf16_len(&self.preedit.text))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // Dead generation inserts nothing and keeps its tombstone
        // armed for a delayed stale commit (see `unmark_text`).
        if let Err(e) = unmark_text(&mut self.preedit, &mut self.doc.borrow_mut()) {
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
        // A stale/cancelled composition commit is a total no-op;
        // it must never insert into the new document/paragraph.
        let result =
            commit_replace_text(&mut self.preedit, &mut self.doc.borrow_mut(), range, text);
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
        mark_text(
            &mut self.preedit,
            &self.doc.borrow(),
            range,
            new_text,
            new_selected_range,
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
            ..Preedit::default()
        };
        assert!(!p.stale(7, "Body:0"));
        // New document (Open) or caret paragraph change: stale.
        assert!(p.stale(8, "Body:0"));
        assert!(p.stale(7, "Body:1"));
        p.cancel();
        assert!(p.text.is_empty() && p.base.is_none() && p.owner.is_none());
        assert!(!p.stale(8, "Body:1"));
    }

    fn composing_in(doc: &DocumentView) -> Preedit {
        let mut p = Preedit::default();
        assert!(mark_text(&mut p, doc, None, "かな", Some(0..2)));
        p
    }

    #[test]
    fn stale_commit_after_open_is_total_noop() {
        // Composition starts in document A, Open swaps in B, then
        // the platform commits: nothing may land in B, with or
        // without an explicit replacement range.
        for range in [None, Some(0..3)] {
            let doc_a = DocumentView::sample();
            let mut preedit = composing_in(&doc_a);
            preedit.cancel_at_boundary(); // Open boundary
            let mut doc_b = DocumentView::sample();
            let before = doc_b.paragraph_text();
            let applied = commit_replace_text(&mut preedit, &mut doc_b, range, "かな").unwrap();
            assert!(!applied);
            assert_eq!(doc_b.paragraph_text(), before);
            assert!(!doc_b.dirty());
            assert!(!preedit.active() && !preedit.tombstoned());
        }
        // Even without the boundary tombstone (owner mismatch
        // detected at commit time) the commit is a no-op.
        let doc_a = DocumentView::sample();
        let mut preedit = composing_in(&doc_a);
        let mut doc_b = DocumentView::sample();
        let before = doc_b.paragraph_text();
        assert!(!commit_replace_text(&mut preedit, &mut doc_b, Some(0..3), "かな").unwrap());
        assert_eq!(doc_b.paragraph_text(), before);
        assert!(!doc_b.dirty());
    }

    #[test]
    fn stale_commit_after_paragraph_change_is_total_noop() {
        for range in [None, Some(0..3)] {
            let mut doc = DocumentView::sample();
            doc.nav("caret.docStart", false).unwrap();
            let mut preedit = composing_in(&doc);
            doc.nav("caret.paraDown", false).unwrap();
            doc.nav("caret.paraDown", false).unwrap();
            assert!(preedit.stale(doc.id(), &doc.paragraph_key()));
            let before = doc.paragraph_text();
            let applied = commit_replace_text(&mut preedit, &mut doc, range, "かな").unwrap();
            assert!(!applied);
            assert_eq!(doc.paragraph_text(), before);
            assert!(!doc.dirty());
        }
    }

    #[test]
    fn cancel_without_terminal_callback_fresh_input_lives() {
        // Dot P2 scenario 1: boundary cancel, then the platform
        // never sends commit/unmark. Fresh mark/input after the
        // boundary must live, not be swallowed by the tombstone.
        let mut doc = DocumentView::sample();
        doc.nav("caret.docStart", false).unwrap();
        let mut preedit = composing_in(&doc);
        let killed = preedit.generation;
        preedit.cancel_at_boundary();
        assert_eq!(preedit.dead_generation, Some(killed));
        assert!(preedit.generation > killed);
        // Fresh mark starts a new generation and commits.
        assert!(mark_text(&mut preedit, &doc, None, "あ", Some(0..1)));
        assert!(!preedit.tombstoned());
        assert_eq!(preedit.text, "あ");
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "あ").unwrap());
        assert!(doc.paragraph_text().starts_with('あ'));

        // Fresh plain typing, one-byte: the key press must not
        // retire the tombstone (a stale synthetic commit looks
        // identical), so the commit is held — then the physical
        // key release proves it fresh and it lands.
        let mut preedit = composing_in(&doc);
        preedit.cancel_at_boundary();
        preedit.note_key_down(Some("X".into()));
        assert!(preedit.tombstoned());
        let before = doc.paragraph_text();
        assert!(!commit_replace_text(&mut preedit, &mut doc, None, "X").unwrap());
        assert_eq!(doc.paragraph_text(), before);
        assert!(recover_swallowed_on_key_up(&mut preedit, &mut doc, "X", Some("X")).unwrap());
        assert!(doc.paragraph_text().contains('X'));

        // Fresh plain typing, multibyte: cannot be the synthetic
        // one-byte commit path, applies immediately.
        let mut preedit = composing_in(&doc);
        preedit.cancel_at_boundary();
        preedit.note_key_down(Some("é".into()));
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "é").unwrap());
        assert!(doc.paragraph_text().contains('é'));
        assert!(!preedit.tombstoned());

        // Even a bare commit with no gesture/mark is swallowed at
        // most once (the delayed stale commit); typing recovers.
        let mut preedit = composing_in(&doc);
        preedit.cancel_at_boundary();
        let before = doc.paragraph_text();
        assert!(!commit_replace_text(&mut preedit, &mut doc, None, "かな").unwrap());
        assert_eq!(doc.paragraph_text(), before);
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "Y").unwrap());
        assert!(doc.paragraph_text().contains('Y'));
    }

    #[test]
    fn unmark_does_not_open_gate_for_delayed_stale_commit() {
        // Dot P2 scenario 2: boundary cancel, unmark arrives, then
        // the dead generation's delayed commit. Unmark must not
        // clear the tombstone; the commit stays a total no-op.
        let mut doc = DocumentView::sample();
        doc.nav("caret.docStart", false).unwrap();
        let mut preedit = composing_in(&doc);
        preedit.cancel_at_boundary();
        let before = doc.paragraph_text();
        assert!(!unmark_text(&mut preedit, &mut doc).unwrap());
        assert!(preedit.tombstoned());
        assert_eq!(doc.paragraph_text(), before);
        assert!(!commit_replace_text(&mut preedit, &mut doc, None, "かな").unwrap());
        assert_eq!(doc.paragraph_text(), before);
        assert!(!doc.dirty());
        // Typing recovers afterwards: fresh mark and plain input.
        assert!(mark_text(&mut preedit, &doc, None, "あ", Some(0..1)));
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "あ").unwrap());
        assert!(doc.paragraph_text().starts_with('あ'));
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "Z").unwrap());
        assert!(doc.paragraph_text().contains('Z'));

        // Live unmark still inserts the marked text.
        let mut preedit = composing_in(&doc);
        assert!(unmark_text(&mut preedit, &mut doc).unwrap());
        assert!(doc.paragraph_text().contains("かな"));
        assert!(!preedit.active() && !preedit.tombstoned());
    }

    #[test]
    fn synthetic_one_byte_commit_after_unmark_is_noop() {
        // Dot P2 (Wayland): pinned GPUI v0.3.0 delivers a
        // one-byte IME CommitString as a synthetic KeyDown
        // (key == key_char == text, no modifiers) before the
        // commit. Sequence: boundary cancel, unmark, then the
        // dead generation's synthetic key-down + commit. The key
        // press must not retire the tombstone, the commit must
        // not insert, and with no physical KeyUp ever following,
        // the held text is dropped. Fresh typing then recovers.
        let mut doc = DocumentView::sample();
        doc.nav("caret.docStart", false).unwrap();
        let mut preedit = composing_in(&doc);
        preedit.cancel_at_boundary();
        assert!(!unmark_text(&mut preedit, &mut doc).unwrap());
        assert!(preedit.tombstoned());
        // Synthetic KeyDown for the stale one-byte commit "a".
        preedit.note_key_down(Some("a".into()));
        assert!(preedit.tombstoned());
        let before = doc.paragraph_text();
        assert!(!commit_replace_text(&mut preedit, &mut doc, None, "a").unwrap());
        assert_eq!(doc.paragraph_text(), before);
        assert!(!doc.dirty());
        // No KeyUp follows a synthetic commit; a boundary
        // gesture drops the held text for good.
        preedit.note_boundary_gesture();
        assert!(!recover_swallowed_on_key_up(&mut preedit, &mut doc, "a", Some("a")).unwrap());
        assert_eq!(doc.paragraph_text(), before);
        assert!(!doc.dirty());
        // Fresh physical typing lives: press, commit, release.
        preedit.note_key_down(Some("b".into()));
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "b").unwrap());
        assert!(doc.paragraph_text().starts_with('b'));
    }

    #[test]
    fn same_paragraph_commit_and_typing_still_edit() {
        let mut doc = DocumentView::sample();
        doc.nav("caret.docStart", false).unwrap();
        // Live composition commits over its base range.
        let mut preedit = composing_in(&doc);
        assert!(commit_replace_text(&mut preedit, &mut doc, None, "かな").unwrap());
        assert!(doc.paragraph_text().starts_with("かな"));
        assert!(doc.dirty());
        // Plain typing with an explicit range replaces it.
        let mut none = Preedit::default();
        assert!(commit_replace_text(&mut none, &mut doc, Some(0..2), "AB").unwrap());
        assert!(doc.paragraph_text().starts_with("AB"));
        // Empty text over a range deletes the range.
        assert!(commit_replace_text(&mut none, &mut doc, Some(0..2), "").unwrap());
        assert!(!doc.paragraph_text().starts_with("AB"));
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
