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
    assert!(!sel.contains("theta"), "sel stops at drag point: {sel:?}");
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
    nav(&mut v, "caret.end", false);
    let (_, x_end, _) = caret_point(&v);
    assert!(v.hit(page, x, y, false));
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

// --- Keyboard extension (shift+nav) ---

#[test]
fn shift_right_extends_char_by_char() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.right", true);
    assert_eq!(v.selected_text(), "a");
    nav(&mut v, "caret.right", true);
    nav(&mut v, "caret.right", true);
    assert_eq!(v.selected_text(), "alp");
    assert_eq!(bytes(&v), (0, 3), "anchor fixed at start");
}

#[test]
fn shift_left_shrinks_then_crosses_anchor() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    for _ in 0..5 {
        nav(&mut v, "caret.right", false);
    }
    nav(&mut v, "caret.right", true);
    nav(&mut v, "caret.right", true);
    assert_eq!(bytes(&v), (5, 7));
    nav(&mut v, "caret.left", true);
    assert_eq!(bytes(&v), (5, 6));
    nav(&mut v, "caret.left", true);
    assert!(!v.has_selection(), "back at anchor collapses");
    nav(&mut v, "caret.left", true);
    assert_eq!(bytes(&v), (5, 4), "crossing anchor selects leftwards");
    assert_eq!(v.selected_text(), "a");
}

#[test]
fn plain_right_collapses_to_selection_end() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.end", true);
    nav(&mut v, "caret.right", false);
    assert!(!v.has_selection());
    assert_eq!(
        bytes(&v).1,
        "alpha beta gamma".len(),
        "collapse to end, no extra step"
    );
}

#[test]
fn plain_left_collapses_to_selection_start() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.end", true);
    nav(&mut v, "caret.left", false);
    assert!(!v.has_selection());
    assert_eq!(bytes(&v), (0, 0), "collapse to start, no extra step");
}

#[test]
fn shift_end_and_shift_home() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    for _ in 0..6 {
        nav(&mut v, "caret.right", false);
    }
    nav(&mut v, "caret.end", true);
    assert_eq!(v.selected_text(), "beta gamma");
    nav(&mut v, "caret.home", true);
    assert_eq!(bytes(&v), (6, 0));
    assert_eq!(v.selected_text(), "alpha ");
}

#[test]
fn shift_down_extends_shift_up_shrinks() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.down", true);
    let sel = v.selected_text();
    assert!(sel.contains("alpha beta gamma"), "sel: {sel:?}");
    assert!(v.has_selection());
    nav(&mut v, "caret.up", true);
    assert!(!v.has_selection(), "shift+up returns to anchor line start");
}

#[test]
fn shift_word_right_selects_first_word() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.wordRight", true);
    let sel = v.selected_text();
    assert!(sel.starts_with("alpha"), "sel: {sel:?}");
    assert!(!sel.contains("gamma"), "one word step only: {sel:?}");
    nav(&mut v, "caret.wordRight", true);
    assert!(v.selected_text().contains("beta"));
}

#[test]
fn word_right_left_round_trip() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.wordRight", false);
    let after_first = bytes(&v).1;
    assert!((5..=6).contains(&after_first), "past alpha: {after_first}");
    nav(&mut v, "caret.wordRight", false);
    assert!(bytes(&v).1 > after_first);
    nav(&mut v, "caret.wordLeft", false);
    nav(&mut v, "caret.wordLeft", false);
    assert_eq!(bytes(&v).1, 0, "word-left twice returns to start");
}

#[test]
fn home_end_offsets() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.paraDown", false);
    nav(&mut v, "caret.end", false);
    assert_eq!(v.paragraph_text(), "delta epsilon zeta");
    assert_eq!(bytes(&v).1, "delta epsilon zeta".len());
    nav(&mut v, "caret.home", false);
    assert_eq!(bytes(&v), (0, 0));
}

#[test]
fn doc_start_end_offsets() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docEnd", false);
    assert_eq!(v.paragraph_text(), "eta theta iota");
    assert_eq!(bytes(&v).1, "eta theta iota".len());
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.paragraph_text(), "alpha beta gamma");
    assert_eq!(bytes(&v), (0, 0));
}

#[test]
fn para_down_up_round_trip() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.paragraph_text(), "delta epsilon zeta");
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.paragraph_text(), "eta theta iota");
    nav(&mut v, "caret.paraUp", false);
    assert_eq!(v.paragraph_text(), "delta epsilon zeta");
    nav(&mut v, "caret.paraUp", false);
    assert_eq!(v.paragraph_text(), "alpha beta gamma");
}

#[test]
fn page_down_up_moves_across_pages() {
    let text = (0..80)
        .map(|i| format!("paragraph number {i} with some words"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut v = view(&text);
    assert!(v.page_count() > 1);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.pageDown", false);
    assert_ne!(v.paragraph_text(), "paragraph number 0 with some words");
    assert!(v.page_hint() >= 1 || v.caret_rect().unwrap().0 >= 1);
    nav(&mut v, "caret.pageUp", false);
    assert_eq!(v.paragraph_text(), "paragraph number 0 with some words");
}

#[test]
fn shift_page_down_selects_across_pages() {
    let text = (0..80)
        .map(|i| format!("paragraph number {i} with some words"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut v = view(&text);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.pageDown", true);
    assert!(v.has_selection());
    assert!(v.selected_text().contains("paragraph number 0"));
    assert!(
        v.selected_text().matches("paragraph number").count() > 10,
        "page-down extension spans many paragraphs"
    );
    assert!(!v.selection_rects().is_empty());
}

#[test]
fn nav_at_boundaries_is_noop() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.left", false);
    nav(&mut v, "caret.up", false);
    nav(&mut v, "caret.wordLeft", false);
    assert_eq!(bytes(&v), (0, 0));
    assert_eq!(v.paragraph_text(), "alpha beta gamma");
    nav(&mut v, "caret.docEnd", false);
    nav(&mut v, "caret.right", false);
    nav(&mut v, "caret.down", false);
    nav(&mut v, "caret.wordRight", false);
    assert_eq!(v.paragraph_text(), "eta theta iota");
    assert_eq!(bytes(&v).1, "eta theta iota".len());
    assert!(!v.dirty());
}

#[test]
fn shift_doc_end_and_shift_doc_start_select_all() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.docEnd", true);
    let all = v.selected_text();
    assert!(all.contains("alpha") && all.contains("iota"));
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.docEnd", false);
    nav(&mut v, "caret.docStart", true);
    assert_eq!(v.selected_text(), all, "backwards select-all, same text");
}

#[test]
fn select_collapse_to_start_and_end() {
    let mut v = view(THREE);
    v.select_all().unwrap();
    v.run("select.collapse", serde_json::json!({ "end": false }))
        .unwrap();
    assert!(!v.has_selection());
    assert_eq!(v.paragraph_text(), "alpha beta gamma");
    assert_eq!(bytes(&v), (0, 0));
    v.select_all().unwrap();
    v.run("select.collapse", serde_json::json!({ "end": true }))
        .unwrap();
    assert!(!v.has_selection());
    assert_eq!(v.paragraph_text(), "eta theta iota");
    assert_eq!(bytes(&v).1, "eta theta iota".len());
}

#[test]
fn extend_nav_never_dirties_or_bumps_revision() {
    let mut v = view(THREE);
    let rev = v.revision();
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.end", true);
    nav(&mut v, "caret.down", true);
    nav(&mut v, "caret.wordRight", true);
    v.select_all().unwrap();
    assert_eq!(v.revision(), rev);
    assert!(!v.dirty());
    assert_eq!(v.edits_since_save(), 0);
}

#[test]
fn unicode_caret_steps_and_selection() {
    // é = 2 bytes, emoji = 4 bytes; caret steps by grapheme.
    let mut v = view("a\u{e9}\u{1f600}b");
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.right", true);
    assert_eq!(v.selected_text(), "a");
    nav(&mut v, "caret.right", true);
    assert_eq!(v.selected_text(), "a\u{e9}");
    nav(&mut v, "caret.right", true);
    assert_eq!(v.selected_text(), "a\u{e9}\u{1f600}");
    assert_eq!(bytes(&v).1, 1 + 2 + 4);
    nav(&mut v, "caret.left", true);
    assert_eq!(
        v.selected_text(),
        "a\u{e9}",
        "shift+left unselects emoji whole"
    );
}

#[test]
fn right_crosses_paragraph_boundary() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.end", false);
    nav(&mut v, "caret.right", false);
    assert_eq!(v.paragraph_text(), "delta epsilon zeta");
    assert_eq!(bytes(&v), (0, 0));
    nav(&mut v, "caret.left", false);
    assert_eq!(v.paragraph_text(), "alpha beta gamma");
    assert_eq!(bytes(&v).1, "alpha beta gamma".len());
}

#[test]
fn select_all_copy_contains_every_paragraph() {
    let mut v = view(THREE);
    v.select_all().unwrap();
    let copied = v.copy_plain().unwrap();
    for para in ["alpha beta gamma", "delta epsilon zeta", "eta theta iota"] {
        assert!(copied.contains(para), "copied: {copied:?}");
    }
    assert!(v.has_selection(), "copy keeps selection");
}

// --- Word / sentence / paragraph / line units ---

#[test]
fn select_word_at_caret_middle() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    for _ in 0..8 {
        nav(&mut v, "caret.right", false); // inside "beta"
    }
    v.select_word().unwrap();
    assert_eq!(v.selected_text().trim(), "beta");
    assert!(v.has_selection());
    assert!(!v.selection_rects().is_empty());
}

#[test]
fn select_word_first_and_last() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.right", false);
    v.select_word().unwrap();
    assert_eq!(v.selected_text().trim(), "alpha");
    nav(&mut v, "caret.end", false);
    nav(&mut v, "caret.left", false);
    v.select_word().unwrap();
    assert_eq!(v.selected_text().trim(), "gamma");
}

#[test]
fn select_sentence() {
    let mut v = view("First sentence here. Second one follows! Third?");
    nav(&mut v, "caret.docStart", false);
    for _ in 0..25 {
        nav(&mut v, "caret.right", false); // inside second sentence
    }
    v.select_sentence().unwrap();
    let sel = v.selected_text();
    assert!(sel.contains("Second one follows"), "sel: {sel:?}");
    assert!(!sel.contains("First"), "sel: {sel:?}");
    assert!(!sel.contains("Third"), "sel: {sel:?}");
}

#[test]
fn select_paragraph_only_caret_paragraph() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.paraDown", false);
    v.select_paragraph().unwrap();
    assert_eq!(v.selected_text().trim(), "delta epsilon zeta");
}

#[test]
fn select_line_is_visual_line_not_paragraph() {
    // Long paragraph wraps over several visual lines.
    let text = "word ".repeat(60);
    let mut v = view(text.trim_end());
    nav(&mut v, "caret.docStart", false);
    v.select_line().unwrap();
    let sel = v.selected_text();
    assert!(!sel.is_empty());
    assert!(
        sel.len() < text.trim_end().len(),
        "one visual line, not whole paragraph: {} of {}",
        sel.len(),
        text.trim_end().len()
    );
    assert_eq!(v.selection_rects().len(), 1, "single line, single rect");
}

#[test]
fn select_word_then_type_replaces_word() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    for _ in 0..8 {
        nav(&mut v, "caret.right", false);
    }
    v.select_word().unwrap();
    v.insert_text("BETA").unwrap();
    assert!(v.paragraph_text().contains("BETA"));
    assert!(!v.paragraph_text().contains("beta"));
    assert!(!v.has_selection(), "typing collapses selection");
}

// --- Typing / delete over selection ---

#[test]
fn typing_replaces_selection() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    for _ in 0..6 {
        nav(&mut v, "caret.right", false);
    }
    for _ in 0..4 {
        nav(&mut v, "caret.right", true); // "beta"
    }
    assert_eq!(v.selected_text(), "beta");
    v.insert_text("delta").unwrap();
    assert_eq!(v.paragraph_text(), "alpha delta gamma");
    assert!(!v.has_selection());
    assert_eq!(bytes(&v).1, 6 + 5, "caret after inserted text");
}

#[test]
fn typing_replaces_cross_paragraph_selection() {
    let mut v = view(THREE);
    v.select_all().unwrap();
    v.insert_text("only this").unwrap();
    assert_eq!(v.paragraph_text(), "only this");
    assert_eq!(v.word_count(), 2);
    assert!(!v.has_selection());
}

#[test]
fn backspace_deletes_selection_only() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    for _ in 0..6 {
        nav(&mut v, "caret.right", false);
    }
    for _ in 0..5 {
        nav(&mut v, "caret.right", true); // "beta "
    }
    v.backspace().unwrap();
    assert_eq!(v.paragraph_text(), "alpha gamma");
    assert!(!v.has_selection());
    assert_eq!(bytes(&v), (6, 6), "caret at deletion point");
}

#[test]
fn delete_forward_deletes_selection() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    for _ in 0..6 {
        nav(&mut v, "caret.right", true); // "alpha "
    }
    v.delete_forward().unwrap();
    assert_eq!(v.paragraph_text(), "beta gamma");
    assert_eq!(bytes(&v), (0, 0));
}

#[test]
fn backspace_at_doc_start_is_noop() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    v.backspace().unwrap();
    assert_eq!(v.paragraph_text(), "alpha beta gamma");
    assert_eq!(bytes(&v), (0, 0));
}

#[test]
fn delete_at_doc_end_is_noop() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docEnd", false);
    v.delete_forward().unwrap();
    assert_eq!(v.paragraph_text(), "eta theta iota");
    assert_eq!(bytes(&v).1, "eta theta iota".len());
}

#[test]
fn paste_replaces_selection() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.end", true);
    v.paste_plain("pasted line").unwrap();
    assert_eq!(v.paragraph_text(), "pasted line");
    assert!(!v.has_selection());
}

#[test]
fn new_paragraph_replaces_selection() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    for _ in 0..6 {
        nav(&mut v, "caret.right", true); // "alpha "
    }
    v.new_paragraph().unwrap();
    // Selection gone; caret in the new (second) paragraph,
    // remainder of the line follows it.
    assert!(!v.has_selection());
    assert_eq!(v.paragraph_text(), "beta gamma");
    nav(&mut v, "caret.paraUp", false);
    assert_eq!(v.paragraph_text(), "");
}

#[test]
fn cut_selection_then_paste_elsewhere() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    for _ in 0..5 {
        nav(&mut v, "caret.right", true); // "alpha"
    }
    let cut = v.cut_plain().unwrap();
    assert_eq!(cut, "alpha");
    assert_eq!(v.paragraph_text(), " beta gamma");
    nav(&mut v, "caret.docEnd", false);
    v.paste_plain(&cut).unwrap();
    assert_eq!(v.paragraph_text(), "eta theta iotaalpha");
}

// --- Undo / redo restore selection ---

#[test]
fn undo_typing_replace_restores_text_and_selection() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    for _ in 0..6 {
        nav(&mut v, "caret.right", false);
    }
    for _ in 0..4 {
        nav(&mut v, "caret.right", true); // "beta"
    }
    v.insert_text("delta").unwrap();
    assert_eq!(v.paragraph_text(), "alpha delta gamma");
    v.undo().unwrap();
    assert_eq!(v.paragraph_text(), "alpha beta gamma");
    assert_eq!(
        v.selected_text(),
        "beta",
        "undo restores the replaced selection"
    );
    v.redo().unwrap();
    assert_eq!(v.paragraph_text(), "alpha delta gamma");
    assert!(!v.has_selection());
}

#[test]
fn undo_delete_selection_restores_selection() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.end", true);
    v.backspace().unwrap();
    assert_eq!(v.paragraph_text(), "");
    v.undo().unwrap();
    assert_eq!(v.paragraph_text(), "alpha beta gamma");
    assert_eq!(v.selected_text(), "alpha beta gamma");
}

#[test]
fn undo_cut_restores_text_and_selection() {
    let mut v = view(THREE);
    v.select_all().unwrap();
    let all = v.selected_text();
    v.cut_plain().unwrap();
    assert_eq!(v.paragraph_text(), "");
    v.undo().unwrap();
    assert_eq!(v.selected_text(), all);
}

#[test]
fn selection_geometry_after_undo() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.end", true);
    let rects_before = v.selection_rects();
    assert_eq!(rects_before.len(), 1);
    v.insert_text("x").unwrap();
    assert!(v.selection_rects().is_empty());
    v.undo().unwrap();
    assert_eq!(v.selected_text(), "alpha beta gamma");
    let rects_after = v.selection_rects();
    assert_eq!(rects_after.len(), rects_before.len());
    // Same line origin/height; width differs because the
    // pre-edit rect includes paragraph-mark shading to the
    // margin, the restored selection does not.
    assert!(rects_after[0].1.w > 0.0);
    assert!((rects_after[0].1.x - rects_before[0].1.x).abs() < 0.01);
    assert!((rects_after[0].1.y - rects_before[0].1.y).abs() < 0.01);
    assert!((rects_after[0].1.h - rects_before[0].1.h).abs() < 0.01);
    assert!(v.caret_rect().is_some());
}
