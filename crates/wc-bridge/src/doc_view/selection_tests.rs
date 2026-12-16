//! Selection/caret tests (Batch 8). All assertions go through
//! the bridge API the GPUI shell uses (`hit`, `nav`, `run`,
//! geometry accessors) on real engine documents — no mocks.

use super::*;
use wordcraft_engine::doc::Document;

fn view(text: &str) -> DocumentView {
    DocumentView::from_session(Session::new(Document::from_text(text)), "sel".into())
}

/// (anchor, focus) byte offsets in the caret paragraph.
fn bytes(v: &DocumentView) -> (usize, usize) {
    v.paragraph_selection_bytes()
}

fn nav(v: &mut DocumentView, id: &str, extend: bool) {
    v.nav(id, extend).unwrap();
}

/// Caret point (page, x, y-center) for hit-testing back.
fn caret_point(v: &DocumentView) -> (usize, f32, f32) {
    let (page, r) = v.caret_rect().expect("caret rect");
    (page, r.x, r.y + r.h / 2.0)
}

const THREE: &str = "alpha beta gamma\ndelta epsilon zeta\neta theta iota";

// --- Hit-test ---

#[test]
fn hit_at_caret_point_round_trips_offset() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    for _ in 0..3 {
        nav(&mut v, "caret.right", false);
    }
    assert_eq!(bytes(&v), (3, 3));
    let (page, x, y) = caret_point(&v);
    assert!(v.hit(page, x + 0.1, y, false));
    assert_eq!(bytes(&v), (3, 3), "click at caret x lands on same offset");
    assert!(!v.has_selection());
}

#[test]
fn hit_far_right_clamps_to_line_end() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    let (page, _, y) = caret_point(&v);
    let (pw, _) = v.page_size(page);
    assert!(v.hit(page, pw - 1.0, y, false));
    assert_eq!(v.paragraph_text(), "alpha beta gamma");
    assert_eq!(bytes(&v).1, "alpha beta gamma".len());
}

#[test]
fn hit_far_left_clamps_to_line_start() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.end", false);
    let (page, _, y) = caret_point(&v);
    assert!(v.hit(page, 0.0, y, false));
    assert_eq!(bytes(&v), (0, 0));
}

#[test]
fn hit_invalid_page_preserves_selection() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.end", true);
    let before = v.selected_text();
    assert!(!v.hit(9999, 100.0, 100.0, false));
    assert!(!v.hit(9999, 100.0, 100.0, true));
    assert_eq!(v.selected_text(), before);
    assert!(v.has_selection());
}

#[test]
fn hit_probe_offset_matches_click() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    for _ in 0..6 {
        nav(&mut v, "caret.right", false);
    }
    let (page, x, y) = caret_point(&v);
    let (key, para, off) = v.hit_probe(page, x + 0.1, y).expect("probe");
    assert_eq!(key, v.paragraph_key());
    assert_eq!(para, "alpha beta gamma");
    assert_eq!(off, 6);
}

// --- Drag / shift-click selection ---

#[test]
fn drag_extends_across_paragraphs() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    let (page, x, y) = caret_point(&v);
    assert!(v.hit(page, x, y, false));
    // Target point: end of second paragraph.
    nav(&mut v, "caret.paraDown", false);
    nav(&mut v, "caret.end", false);
    let (p2, x2, y2) = caret_point(&v);
    // Re-anchor at doc start, then drag to the target.
    nav(&mut v, "caret.docStart", false);
    assert!(v.hit(p2, x2, y2, true));
    let sel = v.selected_text();
    assert!(sel.contains("alpha beta gamma"), "sel: {sel:?}");
    assert!(sel.contains("delta epsilon zeta"), "sel: {sel:?}");
    assert!(!sel.contains("eta"), "sel stops at drag point: {sel:?}");
    assert!(v.selection_rects().len() >= 2, "one rect per line at least");
}

#[test]
fn drag_backwards_selects_ordered_text() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.end", false);
    let (page, x_end, y) = caret_point(&v);
    assert!(v.hit(page, x_end, y, false));
    nav(&mut v, "caret.home", false);
    let (_, x_start, _) = caret_point(&v);
    // Anchor at end, drag back to start: anchor stays right.
    assert!(v.hit(page, x_end, y, false));
    assert!(v.hit(page, x_start, y, true));
    let (anchor, focus) = bytes(&v);
    assert!(
        anchor > focus,
        "backwards drag: anchor {anchor} focus {focus}"
    );
    assert_eq!(v.selected_text(), "alpha beta gamma");
    assert!(!v.selection_rects().is_empty());
}

#[test]
fn drag_extend_then_shrink() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    let (page, x, y) = caret_point(&v);
    nav(&mut v, "caret.end", false);
    let (_, x_end, _) = caret_point(&v);
    assert!(v.hit(page, x, y, false));
    assert!(v.hit(page, x_end, y, true));
    assert_eq!(v.selected_text(), "alpha beta gamma");
    // Drag back toward the anchor: selection shrinks, anchor fixed.
    assert!(v.hit(page, x + 2.0, y, true));
    assert!(v.selected_text().len() < "alpha beta gamma".len());
    assert_eq!(bytes(&v).0, 0, "anchor never moved");
}

#[test]
fn shift_click_extends_from_anchor() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    for _ in 0..6 {
        nav(&mut v, "caret.right", false);
    }
    let (page, x, y) = caret_point(&v);
    assert!(v.hit(page, x, y, false));
    nav(&mut v, "caret.end", false);
    let (_, x_end, _) = caret_point(&v);
    // Shift-click (hit extend) keeps the clicked anchor at 6.
    assert!(v.hit(page, x_end, y, true));
    assert_eq!(bytes(&v), (6, "alpha beta gamma".len()));
    assert_eq!(v.selected_text(), "beta gamma");
}

#[test]
fn plain_click_collapses_existing_selection() {
    let mut v = view(THREE);
    v.select_all().unwrap();
    assert!(v.has_selection());
    nav(&mut v, "caret.docStart", false);
    let (page, x, y) = caret_point(&v);
    v.select_all().unwrap();
    assert!(v.hit(page, x, y, false));
    assert!(!v.has_selection());
    assert_eq!(bytes(&v), (0, 0));
}

// --- Caret / selection geometry ---

#[test]
fn collapsed_selection_has_caret_but_no_rects() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    assert!(v.selection_rects().is_empty());
    let (_, r) = v.caret_rect().expect("caret");
    assert!(r.h > 0.0);
}

#[test]
fn selection_rects_multiline_ordered_positive() {
    let mut v = view(THREE);
    v.select_all().unwrap();
    let rects = v.selection_rects();
    assert!(rects.len() >= 3, "rects: {rects:?}");
    for (page, r) in &rects {
        assert_eq!(*page, 0);
        assert!(r.w > 0.0 && r.h > 0.0, "rect {r:?}");
    }
    let ys: Vec<f32> = rects.iter().map(|(_, r)| r.y).collect();
    assert!(
        ys.windows(2).all(|w| w[1] >= w[0]),
        "rects top-to-bottom: {ys:?}"
    );
}

#[test]
fn selection_rects_span_pages() {
    let text = (0..80)
        .map(|i| format!("paragraph number {i} with some words"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut v = view(&text);
    assert!(v.page_count() > 1, "fixture must paginate");
    v.select_all().unwrap();
    let rects = v.selection_rects();
    let pages: Vec<usize> = rects.iter().map(|(p, _)| *p).collect();
    assert_eq!(pages.first(), Some(&0));
    assert_eq!(pages.last(), Some(&(v.page_count() - 1)));
    assert!(
        pages.windows(2).all(|w| w[1] >= w[0]),
        "pages nondecreasing"
    );
}

#[test]
fn drag_selection_across_pages() {
    let text = (0..80)
        .map(|i| format!("paragraph number {i} with some words"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut v = view(&text);
    assert!(v.page_count() > 1);
    nav(&mut v, "caret.docStart", false);
    let (page, x, y) = caret_point(&v);
    assert!(v.hit(page, x, y, false));
    // Drag to a point on the last page.
    let last = v.page_count() - 1;
    let (pw, ph) = v.page_size(last);
    assert!(v.hit(last, pw / 2.0, ph / 2.0, true));
    assert!(v.has_selection());
    assert!(v.selected_text().contains("paragraph number 0"));
    let rect_pages: Vec<usize> = v.selection_rects().iter().map(|(p, _)| *p).collect();
    assert!(rect_pages.contains(&0) && rect_pages.contains(&last));
    assert_eq!(v.page_hint(), last, "drag updates page hint");
}

#[test]
fn caret_geometry_moves_right_and_down() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    let (_, r0) = v.caret_rect().unwrap();
    nav(&mut v, "caret.right", false);
    let (_, r1) = v.caret_rect().unwrap();
    assert!(r1.x > r0.x && (r1.y - r0.y).abs() < 0.01);
    nav(&mut v, "caret.paraDown", false);
    let (_, r2) = v.caret_rect().unwrap();
    assert!(r2.y > r1.y, "next paragraph is below");
}

#[test]
fn caret_geometry_home_end_same_line() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    let (_, home) = v.caret_rect().unwrap();
    nav(&mut v, "caret.end", false);
    let (_, end) = v.caret_rect().unwrap();
    assert!(end.x > home.x);
    assert!((end.y - home.y).abs() < 0.01, "same visual line");
    assert!((end.h - home.h).abs() < 0.01);
}

#[test]
fn paragraph_range_rect_reversed_args_same() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    let a = v.paragraph_range_rect(2, 9).expect("forward");
    let b = v.paragraph_range_rect(9, 2).expect("reversed");
    assert_eq!(a.0, b.0);
    assert!((a.1.x - b.1.x).abs() < 0.01 && (a.1.w - b.1.w).abs() < 0.01);
    assert_eq!(v.selected_text(), "", "range rect does not select");
}

#[test]
fn selection_rect_width_grows_with_selection() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.right", true);
    let small: f32 = v.selection_rects().iter().map(|(_, r)| r.w).sum();
    nav(&mut v, "caret.end", true);
    let big: f32 = v.selection_rects().iter().map(|(_, r)| r.w).sum();
    assert!(
        big > small,
        "wider selection, wider rects: {small} -> {big}"
    );
}
