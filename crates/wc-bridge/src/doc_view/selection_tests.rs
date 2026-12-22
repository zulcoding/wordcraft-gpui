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

// --- Batch 9: click counts, unit drag, alignment, Dot PR #25 P3s ---

/// Caret point at (paragraph index, byte offset) in THREE-like
/// docs, for click/drag hit-testing back to that offset.
fn point_at(v: &mut DocumentView, para: usize, offset: usize) -> (usize, f32, f32) {
    nav(v, "caret.docStart", false);
    for _ in 0..para {
        nav(v, "caret.paraDown", false);
    }
    for _ in 0..offset {
        nav(v, "caret.right", false);
    }
    caret_point(v)
}

#[test]
fn click_single_double_triple_exact_endpoints() {
    let mut v = view(THREE);
    let (page, x, y) = point_at(&mut v, 0, 8); // inside "beta"
    assert!(v.click(page, x + 0.1, y, 1, false));
    assert_eq!(bytes(&v), (8, 8), "single click: caret only");
    assert!(!v.has_selection());

    assert!(v.click(page, x + 0.1, y, 2, false));
    // Exact endpoints: word plus its trailing space (Word).
    assert_eq!(bytes(&v), (6, 11));
    assert_eq!(v.selected_text(), "beta ");

    assert!(v.click(page, x + 0.1, y, 3, false));
    // Paragraph including its mark: focus lands at the next
    // paragraph's start, selection is exactly paragraph one.
    assert_eq!(v.selected_text(), "alpha beta gamma\n");
    assert_eq!(v.paragraph_text(), "delta epsilon zeta");
    assert_eq!(bytes(&v), (0, 0), "focus at next paragraph start");

    // Invalid page: click fails, selection preserved.
    let before = v.selected_text();
    assert!(!v.click(9999, x, y, 2, false));
    assert_eq!(v.selected_text(), before);
    assert!(!v.dirty(), "clicks never dirty");
}

#[test]
fn shift_click_extends_regardless_of_click_count() {
    let mut v = view(THREE);
    let (page, x6, y) = point_at(&mut v, 0, 6);
    let (_, x_end, _) = point_at(&mut v, 0, 16);
    assert!(v.click(page, x6 + 0.1, y, 1, false));
    assert_eq!(bytes(&v), (6, 6));
    // Shift+double-click still extends from the anchor; it
    // does not re-select the word under the pointer.
    assert!(v.click(page, x_end, y, 2, true));
    assert_eq!(bytes(&v), (6, 16));
    assert_eq!(v.selected_text(), "beta gamma");
}

#[test]
fn double_click_drag_extends_by_whole_words() {
    let mut v = view(THREE);
    let (page, x_beta, y) = point_at(&mut v, 0, 8);
    let (_, x_gamma, _) = point_at(&mut v, 0, 13);
    let (_, x_alpha, _) = point_at(&mut v, 0, 2);
    assert!(v.click(page, x_beta + 0.1, y, 2, false));
    assert_eq!(bytes(&v), (6, 11));

    // Forward into "gamma": the whole word joins, anchor fixed.
    assert!(v.drag_to(page, x_gamma + 0.1, y));
    assert_eq!(bytes(&v), (6, 16));
    assert_eq!(v.selected_text(), "beta gamma");

    // Back before the clicked word into "alpha": anchor moves
    // to the clicked word's end, focus to "alpha" start.
    assert!(v.drag_to(page, x_alpha + 0.1, y));
    assert_eq!(bytes(&v), (11, 0));
    assert_eq!(v.selected_text(), "alpha beta ");

    // Pointer back inside the clicked word: exactly that word.
    assert!(v.drag_to(page, x_beta + 0.1, y));
    assert_eq!(bytes(&v), (6, 11));
    assert_eq!(v.selected_text(), "beta ");
}

#[test]
fn triple_click_drag_extends_by_whole_paragraphs() {
    let mut v = view(THREE);
    let (page, x_delta, y_delta) = point_at(&mut v, 1, 3);
    let (_, x_eta, y_eta) = point_at(&mut v, 2, 2);
    let (_, x_alpha, y_alpha) = point_at(&mut v, 0, 2);
    assert!(v.click(page, x_delta + 0.1, y_delta, 3, false));
    assert_eq!(v.selected_text(), "delta epsilon zeta\n");

    // Down into paragraph three: both paragraphs whole.
    assert!(v.drag_to(page, x_eta + 0.1, y_eta));
    assert_eq!(v.selected_text(), "delta epsilon zeta\neta theta iota");

    // Up into paragraph one: paragraphs one+two, not three.
    assert!(v.drag_to(page, x_alpha + 0.1, y_alpha));
    assert_eq!(v.selected_text(), "alpha beta gamma\ndelta epsilon zeta\n");

    // Back inside the clicked paragraph: exactly that one.
    assert!(v.drag_to(page, x_delta + 0.1, y_delta));
    assert_eq!(v.selected_text(), "delta epsilon zeta\n");
}

#[test]
fn plain_click_after_double_click_drags_characterwise() {
    let mut v = view(THREE);
    let (page, x_beta, y) = point_at(&mut v, 0, 8);
    let (_, x2, _) = point_at(&mut v, 0, 2);
    let (_, x4, _) = point_at(&mut v, 0, 4);
    assert!(v.click(page, x_beta + 0.1, y, 2, false));
    assert_eq!(v.selected_text(), "beta ");
    // A fresh single click clears the word unit: the drag
    // that follows is character-exact, not word-snapped.
    assert!(v.click(page, x2 + 0.1, y, 1, false));
    assert!(v.drag_to(page, x4 + 0.1, y));
    assert_eq!(bytes(&v), (2, 4));
    assert_eq!(v.selected_text(), "ph");
}

// Dot PR #25 P3: exact endpoints + replacement on wrapped lines.
#[test]
fn wrapped_line_exact_endpoints_and_replacement() {
    let text = (0..60)
        .map(|i| format!("w{i:03}"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut v = view(&text);
    nav(&mut v, "caret.docStart", false);
    v.select_line().unwrap();
    let (a, b) = bytes(&v);
    assert_eq!(a, 0, "first visual line starts at paragraph start");
    assert!(b > 0 && b < text.len(), "one wrapped line: 0..{b}");
    assert_eq!(v.selected_text(), &text[..b], "exact line text");
    // The next visual line starts exactly where this one ends.
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.down", false);
    assert_eq!(bytes(&v).1, b, "line two starts at line one's end");
    // Replacing the line leaves the remainder byte-exact.
    nav(&mut v, "caret.docStart", false);
    v.select_line().unwrap();
    assert_eq!(bytes(&v), (0, b));
    v.insert_text("X").unwrap();
    assert_eq!(v.paragraph_text(), format!("X{}", &text[b..]));
}

#[test]
fn wrapped_drag_exact_endpoints_and_replacement() {
    let text = (0..60)
        .map(|i| format!("w{i:03}"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut v = view(&text);
    let (page, x2, y2) = point_at(&mut v, 0, 2);
    let (_, x150, y150) = point_at(&mut v, 0, 150);
    assert!(y150 > y2, "offset 150 is on a later wrapped line");
    assert!(v.click(page, x2 + 0.1, y2, 1, false));
    assert!(v.drag_to(page, x150 + 0.1, y150));
    assert_eq!(bytes(&v), (2, 150), "exact drag endpoints");
    assert_eq!(v.selected_text(), &text[2..150]);
    v.insert_text("Y").unwrap();
    assert_eq!(
        v.paragraph_text(),
        format!("{}Y{}", &text[..2], &text[150..]),
        "replacement byte-exact across wrapped lines"
    );
    // Double-click a word on a wrapped line: exact word+space.
    let mut v = view(&text);
    let (page, x, y) = point_at(&mut v, 0, 152); // inside w030 (150..154)
    assert!(v.click(page, x + 0.1, y, 2, false));
    assert_eq!(bytes(&v), (150, 155));
    assert_eq!(v.selected_text(), "w030 ");
}

// Dot PR #25 P3: decomposed accent + multi-scalar emoji are
// one caret step each.
#[test]
fn grapheme_clusters_step_as_one() {
    let decomposed = "e\u{301}"; // e + combining acute
    let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}"; // ZWJ sequence
    let flag = "\u{1f1ee}\u{1f1e9}"; // regional-indicator pair
    let thumb = "\u{1f44d}\u{1f3fd}"; // emoji + skin tone
    let text = format!("{decomposed}{family}{flag}{thumb}z");
    let mut v = view(&text);
    nav(&mut v, "caret.docStart", false);
    let mut want = String::new();
    for cluster in [decomposed, family, flag, thumb, "z"] {
        nav(&mut v, "caret.right", true);
        want.push_str(cluster);
        assert_eq!(v.selected_text(), want, "one step per grapheme");
        assert_eq!(bytes(&v), (0, want.len()));
    }
    // And back: shift+left unselects a whole cluster at a time.
    nav(&mut v, "caret.left", true);
    assert_eq!(bytes(&v).1, text.len() - 1);
    nav(&mut v, "caret.left", true);
    assert_eq!(v.selected_text(), format!("{decomposed}{family}{flag}"));
}

// Dot PR #25 P3: undo restores a backward selection's exact
// anchor/focus, and the next shift-extension follows focus.
#[test]
fn undo_backward_selection_exact_anchor_focus_then_extend() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.end", false);
    nav(&mut v, "caret.home", true);
    assert_eq!(bytes(&v), (16, 0), "backward: anchor right, focus left");
    v.insert_text("X").unwrap();
    assert_eq!(v.paragraph_text(), "X");
    v.undo().unwrap();
    assert_eq!(v.paragraph_text(), "alpha beta gamma");
    assert_eq!(bytes(&v), (16, 0), "undo restores direction exactly");
    assert_eq!(v.selected_text(), "alpha beta gamma");
    v.redo().unwrap();
    assert_eq!(v.paragraph_text(), "X");
    v.undo().unwrap();
    assert_eq!(bytes(&v), (16, 0));
    // Next shift-extension moves the focus (left end), not
    // the anchor: focus 0 -> 1 shrinks from the left.
    nav(&mut v, "caret.right", true);
    assert_eq!(bytes(&v), (16, 1));
    assert_eq!(v.selected_text(), "lpha beta gamma");
    nav(&mut v, "caret.left", true);
    assert_eq!(bytes(&v), (16, 0), "and back to the full backward span");
}

#[test]
fn alignment_set_active_geometry_undo_redo() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.alignment(), Alignment::Left, "default");
    let left_x = v.caret_rect().unwrap().1.x;

    v.set_alignment(Alignment::Center).unwrap();
    assert_eq!(v.alignment(), Alignment::Center);
    assert!(v.dirty());
    nav(&mut v, "caret.home", false);
    let center_x = v.caret_rect().unwrap().1.x;
    assert!(center_x > left_x + 10.0, "centered: {left_x} -> {center_x}");

    v.set_alignment(Alignment::Right).unwrap();
    assert_eq!(v.alignment(), Alignment::Right);
    nav(&mut v, "caret.home", false);
    let right_x = v.caret_rect().unwrap().1.x;
    assert!(right_x > center_x + 10.0, "right: {center_x} -> {right_x}");

    assert!(
        v.set_alignment(Alignment::Justify).unwrap(),
        "justify lands"
    );
    assert_eq!(v.alignment(), Alignment::Justify);
    // Re-applying the active alignment keeps it (explicit set)
    // and reports no actual change (batch 185).
    assert!(
        !v.set_alignment(Alignment::Justify).unwrap(),
        "re-justify is a no-op"
    );
    assert_eq!(v.alignment(), Alignment::Justify);
    // Distributed reports as Justify but is not
    // Justify: justifying it is a real change
    // (Dot PR #203 P2).
    v.run("para.align", serde_json::json!({ "value": "distribute" }))
        .unwrap();
    assert_eq!(
        v.alignment(),
        Alignment::Justify,
        "distributed reports justify"
    );
    assert!(
        v.set_alignment(Alignment::Justify).unwrap(),
        "distributed to justify changes"
    );

    v.set_alignment(Alignment::Left).unwrap();
    assert_eq!(v.alignment(), Alignment::Left);
    v.undo().unwrap();
    assert_eq!(v.alignment(), Alignment::Justify, "undo alignment");
    v.redo().unwrap();
    assert_eq!(v.alignment(), Alignment::Left, "redo alignment");
    // Text and caret paragraph untouched throughout.
    assert_eq!(v.paragraph_text(), "alpha beta gamma");
}

#[test]
fn alignment_caret_paragraph_only_and_multi_paragraph() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    nav(&mut v, "caret.paraDown", false);
    v.set_alignment(Alignment::Right).unwrap();
    assert_eq!(v.alignment(), Alignment::Right);
    nav(&mut v, "caret.paraUp", false);
    assert_eq!(v.alignment(), Alignment::Left, "paragraph one untouched");
    nav(&mut v, "caret.paraDown", false);
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.alignment(), Alignment::Left, "paragraph three untouched");

    // Selection across paragraphs aligns every one of them.
    v.select_all().unwrap();
    let selected = v.selected_text();
    v.set_alignment(Alignment::Center).unwrap();
    assert_eq!(v.selected_text(), selected, "selection survives");
    nav(&mut v, "caret.docStart", false);
    for para in 0..3 {
        assert_eq!(v.alignment(), Alignment::Center, "paragraph {para}");
        nav(&mut v, "caret.paraDown", false);
    }
}

#[test]
fn alignment_selection_ending_at_next_paragraph_start() {
    let mut v = view(THREE);
    nav(&mut v, "caret.docStart", false);
    v.set_alignment(Alignment::Center).unwrap();
    // Triple-click paragraph one: selection ends at paragraph
    // two's start; active state is paragraph one's, and
    // applying alignment does not touch paragraph two.
    let (page, x, y) = point_at(&mut v, 0, 3);
    assert!(v.click(page, x + 0.1, y, 3, false));
    assert_eq!(v.paragraph_text(), "delta epsilon zeta");
    assert_eq!(v.alignment(), Alignment::Center);
    v.set_alignment(Alignment::Right).unwrap();
    nav(&mut v, "caret.docStart", false);
    assert_eq!(v.alignment(), Alignment::Right, "paragraph one aligned");
    nav(&mut v, "caret.paraDown", false);
    assert_eq!(v.alignment(), Alignment::Left, "paragraph two untouched");
}

#[test]
fn alignment_survives_save_reopen() {
    let dir = super::test_support::temp_dir("align-accept");
    let target = dir.join("aligned.docx");
    let mut v = view("left para\ncenter para\nright para\njustify para");
    nav(&mut v, "caret.docStart", false);
    for align in [
        Alignment::Left,
        Alignment::Center,
        Alignment::Right,
        Alignment::Justify,
    ] {
        v.set_alignment(align).unwrap();
        assert_eq!(v.alignment(), align);
        nav(&mut v, "caret.paraDown", false);
    }
    v.save_to(&target).unwrap();

    let mut reopened = DocumentView::open_path(&target).unwrap();
    nav(&mut reopened, "caret.docStart", false);
    for (align, text) in [
        (Alignment::Left, "left para"),
        (Alignment::Center, "center para"),
        (Alignment::Right, "right para"),
        (Alignment::Justify, "justify para"),
    ] {
        assert_eq!(reopened.paragraph_text(), text);
        assert_eq!(reopened.alignment(), align, "{text} after reopen");
        nav(&mut reopened, "caret.paraDown", false);
    }
}

// Dot PR #26 P2: edit during a held drag must not extend a
// selection from the stale pre-edit anchor/unit positions.
#[test]
fn edit_during_unit_drag_cancels_gesture_no_stale_selection() {
    let mut v = view(THREE);
    let (page, x_beta, y) = point_at(&mut v, 0, 8);
    let (_, x_gamma, _) = point_at(&mut v, 0, 13);
    assert!(v.click(page, x_beta + 0.1, y, 2, false));
    assert_eq!(v.selected_text(), "beta ");
    assert!(v.drag_active());

    // Typing while the button is still held replaces the
    // selected word; the gesture dies with the mutation.
    v.insert_text("X").unwrap();
    assert_eq!(v.paragraph_text(), "alpha Xgamma");
    assert!(!v.has_selection());
    assert!(!v.drag_active(), "mutation cancels the gesture");

    // Further drag motion is refused: no selection is rebuilt
    // from the stale word-unit anchor.
    assert!(!v.drag_to(page, x_gamma + 0.1, y));
    assert!(!v.has_selection());
    assert_eq!(v.selected_text(), "");
    assert_eq!(v.paragraph_text(), "alpha Xgamma");
}

#[test]
fn edit_during_plain_drag_and_toolbar_mutation_cancel_gesture() {
    // Plain character drag + typing.
    let mut v = view(THREE);
    let (page, x2, y) = point_at(&mut v, 0, 2);
    let (_, x_end, _) = point_at(&mut v, 0, 16);
    assert!(v.click(page, x2 + 0.1, y, 1, false));
    assert!(v.drag_to(page, x_end, y));
    assert_eq!(v.selected_text(), "pha beta gamma");
    v.backspace().unwrap();
    assert!(!v.drag_active());
    assert!(!v.drag_to(page, x2 + 0.1, y), "stale anchor refused");
    assert!(!v.has_selection());

    // Triple-click paragraph drag + alignment mutation.
    let mut v = view(THREE);
    let (page, x_delta, y_delta) = point_at(&mut v, 1, 3);
    let (_, x_eta, y_eta) = point_at(&mut v, 2, 2);
    assert!(v.click(page, x_delta + 0.1, y_delta, 3, false));
    assert_eq!(v.selected_text(), "delta epsilon zeta\n");
    v.set_alignment(Alignment::Center).unwrap();
    assert!(!v.drag_active(), "toolbar mutation cancels gesture");
    assert!(!v.drag_to(page, x_eta + 0.1, y_eta));
    assert_eq!(
        v.selected_text(),
        "delta epsilon zeta\n",
        "selection stays exactly as the mutation left it"
    );
}

#[test]
fn drag_revision_fence_refuses_stale_unit() {
    // Defense in depth: even if a content-revision bump ever
    // bypasses the explicit cancellation in `run`, the fence in
    // `drag_to` refuses the stale unit and disarms.
    let mut v = view(THREE);
    let (page, x_beta, y) = point_at(&mut v, 0, 8);
    let (_, x_gamma, _) = point_at(&mut v, 0, 13);
    assert!(v.click(page, x_beta + 0.1, y, 2, false));
    assert_eq!(v.selected_text(), "beta ");
    v.content_revision += 1; // simulate a mutation path that skipped cancel
    assert!(!v.drag_to(page, x_gamma + 0.1, y));
    assert!(!v.drag_active(), "fence disarms the gesture");
    assert_eq!(v.selected_text(), "beta ", "selection untouched");
    // A fresh click re-arms at the new content revision and drags fine.
    assert!(v.click(page, x_beta + 0.1, y, 2, false));
    assert!(v.drag_to(page, x_gamma + 0.1, y));
    assert_eq!(v.selected_text(), "beta gamma");
}

#[test]
fn cancel_drag_and_unarmed_drag_to_are_refused() {
    let mut v = view(THREE);
    let (page, x_beta, y) = point_at(&mut v, 0, 8);
    let (_, x_gamma, _) = point_at(&mut v, 0, 13);
    // No press yet: drag motion alone selects nothing.
    assert!(!v.drag_to(page, x_gamma + 0.1, y));
    assert!(!v.has_selection());
    // Mouse-up / focus loss path: cancel, then motion refused.
    assert!(v.click(page, x_beta + 0.1, y, 2, false));
    v.cancel_drag();
    assert!(!v.drag_active());
    assert!(!v.drag_to(page, x_gamma + 0.1, y));
    assert_eq!(v.selected_text(), "beta ");
}

#[test]
fn column_selection_mode_block_rows_and_rects() {
    // Batch 427: Ctrl+Shift+F8's bridge act. The
    // mode toggles on at the caret, plain arrow
    // navigation extends the block row by row
    // (the engine's caret dispatch), each row's
    // segment is the block slice of that line —
    // never the stream text between the corners —
    // and the highlight rects shade the segments.
    // Pure navigation: revision and dirty stand.
    let mut v = view("aaaa bbbb\ncccc dddd\neeee ffff");
    nav(&mut v, "caret.docStart", false);
    let revision = v.content_revision();
    assert!(!v.column_selection_mode());
    assert!(v.column_selection_rows().is_empty());
    assert!(v.toggle_column_selection().unwrap(), "mode on");
    assert!(v.column_selection_mode());
    nav(&mut v, "caret.down", false);
    nav(&mut v, "caret.down", false);
    for _ in 0..4 {
        nav(&mut v, "caret.right", false);
    }
    let rows = v.column_selection_rows();
    assert_eq!(rows.len(), 3, "one segment per line: {rows:?}");
    assert!(rows[0].starts_with("aaa"), "row 1 slice: {rows:?}");
    assert!(rows[1].starts_with("ccc"), "row 2 slice: {rows:?}");
    assert!(rows[2].starts_with("eee"), "row 3 slice: {rows:?}");
    for row in &rows {
        assert!(
            !row.contains("bbbb") && !row.contains("dddd") && !row.contains("ffff"),
            "no stream text between corners: {rows:?}"
        );
    }
    assert!(
        v.selection_rects().len() >= 3,
        "segment rects shade each row"
    );
    assert_eq!(v.content_revision(), revision, "pure navigation");
    assert!(!v.dirty(), "pure navigation");
    // Toggle off: mode ends, the block selection
    // itself stands (arrows navigate normally
    // again from here).
    assert!(!v.toggle_column_selection().unwrap(), "mode off");
    assert!(!v.column_selection_mode());
    assert_eq!(v.column_selection_rows(), rows, "block stands");
}

#[test]
fn extend_selection_grows_word_sentence_paragraph_document() {
    // Batch 429: F8's bridge act. Each press
    // grows the selection one unit — word,
    // sentence, paragraph, document — and a
    // further press at the whole document
    // stands. Pure navigation: revision and
    // dirty stand exact throughout.
    let mut v = view("Alpha beta. Gamma delta.\nEpsilon zeta.");
    nav(&mut v, "caret.docStart", false);
    for _ in 0..7 {
        nav(&mut v, "caret.right", false);
    }
    let revision = v.content_revision();
    let mut grown = Vec::new();
    for _ in 0..4 {
        v.extend_selection().unwrap();
        grown.push(v.selected_text());
    }
    assert!(grown[0].contains("beta"), "word first: {grown:?}");
    assert!(
        grown[1].contains("Alpha") && grown[1].contains("beta"),
        "then the sentence: {grown:?}"
    );
    assert!(
        grown[2].contains("Gamma") && !grown[2].contains("Epsilon"),
        "then the paragraph: {grown:?}"
    );
    assert!(
        grown[3].contains("Alpha") && grown[3].contains("Epsilon"),
        "then the document: {grown:?}"
    );
    for pair in grown.windows(2) {
        assert!(pair[1].len() > pair[0].len(), "each press grows: {grown:?}");
    }
    v.extend_selection().unwrap();
    assert_eq!(v.selected_text(), grown[3], "whole document stands");
    assert_eq!(v.content_revision(), revision, "pure navigation");
    assert!(!v.dirty(), "pure navigation");
}

#[test]
fn zero_width_column_block_copy_cut_keep_standing_copy() {
    // Batch 428 (Dot PR #446 P3): column mode at
    // the left edge, Down once, no horizontal
    // move — the stream corners differ so the
    // engine would allow Copy/Cut, yet both row
    // slices are empty and nothing is painted;
    // joining them would overwrite the standing
    // copy with a newline. Both acts refuse and
    // the seeded copy, body, and revision stand.
    let mut v = view("aaaa bbbb\ncccc dddd");
    nav(&mut v, "caret.docStart", false);
    for _ in 0..4 {
        nav(&mut v, "caret.right", true);
    }
    assert_eq!(v.copy_plain().unwrap(), "aaaa", "seed the standing copy");
    nav(&mut v, "caret.docStart", false);
    assert!(v.toggle_column_selection().unwrap(), "mode on");
    nav(&mut v, "caret.down", false);
    assert_eq!(
        v.column_selection_rows(),
        vec![String::new(), String::new()],
        "zero-width block rows"
    );
    assert!(v.has_selection(), "stream corners differ");
    let revision = v.content_revision();
    let err = v.copy_plain().unwrap_err();
    assert!(err.contains("column block is empty"), "copy refusal: {err}");
    let err = v.cut_plain().unwrap_err();
    assert!(err.contains("column block is empty"), "cut refusal: {err}");
    assert_eq!(
        v.clipboard_snapshot().text,
        "aaaa",
        "standing copy survives both refusals"
    );
    assert_eq!(v.body_text(), "aaaa bbbb\ncccc dddd", "body exact");
    assert_eq!(v.content_revision(), revision, "refusals bump nothing");
    assert!(!v.dirty(), "refusals dirty nothing");

    // Empty rows inside a block that holds text
    // somewhere are real rows: copy keeps them.
    let mut v = view("aaaa\n\ncccc");
    nav(&mut v, "caret.docStart", false);
    assert!(v.toggle_column_selection().unwrap(), "mode on");
    nav(&mut v, "caret.down", false);
    nav(&mut v, "caret.down", false);
    nav(&mut v, "caret.right", false);
    nav(&mut v, "caret.right", false);
    assert_eq!(
        v.column_selection_rows(),
        vec!["aa".to_string(), String::new(), "cc".to_string()],
        "empty middle row stands"
    );
    let copied = v.copy_plain().unwrap();
    assert!(
        copied.contains("aa") && copied.contains("cc"),
        "nonempty block copies: {copied:?}"
    );
}
