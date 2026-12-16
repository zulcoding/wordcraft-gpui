//! Batch 15 perf tests: the audit findings as regressions.
//! Pure navigation must not relayout or invalidate scenes,
//! a scene-cache hit must not rebuild draws, the word count
//! must not recount per repaint, and the unsupported-element
//! scan must stay inside its per-call extract budget.

use super::*;
use wordcraft_engine::doc::Document;

/// A document long enough to span many pages, so cache/scan
/// behaviour is exercised across page boundaries, not just
/// on the one-page sample.
fn multipage_view() -> DocumentView {
    let para = "The quick brown fox jumps over the lazy dog near the river bank. ";
    let text = (0..600)
        .map(|i| format!("Paragraph {i}. {}", para.repeat(4)))
        .collect::<Vec<_>>()
        .join("\n");
    let view = DocumentView::from_document(Document::from_text(&text), "multipage".into());
    assert!(
        view.page_count() > UNSUPPORTED_SCAN_BUDGET + 2,
        "fixture must span pages, got {}",
        view.page_count()
    );
    view
}

#[test]
fn pure_navigation_never_relayouts_or_bumps_revision() {
    let mut v = multipage_view();
    let scene_before = v.scene(0).expect("first page scene");
    let layout_before = Arc::clone(&v.layout);
    let revision_before = v.revision();
    let dirty_before = v.dirty();
    // Every navigation the shell dispatches, plus selection
    // extension and click hit-testing: none may relayout,
    // bump the scene revision, or dirty the document.
    for (id, extend) in [
        ("caret.docStart", false),
        ("caret.right", false),
        ("caret.right", true),
        ("caret.wordRight", false),
        ("caret.down", false),
        ("caret.end", false),
        ("caret.home", false),
        ("caret.pageDown", false),
        ("caret.pageUp", false),
        ("caret.paraDown", false),
        ("caret.paraUp", false),
        ("caret.docEnd", false),
        ("caret.left", true),
    ] {
        v.nav(id, extend).unwrap_or_else(|e| panic!("{id}: {e}"));
        let _ = v.caret_rect();
        let _ = v.selection_rects();
    }
    assert!(v.click(0, 100.0, 100.0, 1, false));
    assert!(v.drag_to(0, 200.0, 140.0));
    v.cancel_drag();
    assert_eq!(v.revision(), revision_before, "nav bumps no revision");
    assert!(
        Arc::ptr_eq(&v.layout, &layout_before),
        "nav keeps the same layout allocation (no relayout)"
    );
    assert_eq!(v.dirty(), dirty_before, "nav does not dirty");
    let scene_after = v.scene(0).expect("first page scene again");
    assert!(
        Arc::ptr_eq(&scene_before, &scene_after),
        "scene cache survives pure navigation"
    );
}

#[test]
fn scene_cache_hit_skips_extraction_and_counts() {
    let mut v = multipage_view();
    let a = v.scene(3).expect("page 3 scene");
    let stats_cold = v.scene_cache_stats();
    assert_eq!(stats_cold.misses, 1, "first extract is one miss");
    assert_eq!(stats_cold.hits, 0);
    let b = v.scene(3).expect("page 3 scene again");
    assert!(Arc::ptr_eq(&a, &b), "hit returns the same scene");
    let stats_warm = v.scene_cache_stats();
    assert_eq!(stats_warm.hits, 1);
    assert_eq!(stats_warm.misses, 1, "hit adds no miss");
    // An edit bumps the revision: the same page re-extracts.
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("x").unwrap();
    let c = v.scene(3).expect("page 3 after edit");
    assert!(!Arc::ptr_eq(&a, &c), "stale scene never served");
}

#[test]
fn word_count_cached_per_revision() {
    let mut v = multipage_view();
    let before = v.word_count();
    assert!(before > 1000, "fixture words: {before}");
    assert_eq!(v.word_count(), before, "cached value stable");
    // Pure navigation does not invalidate the cache.
    v.nav("caret.docEnd", false).unwrap();
    assert_eq!(v.word_count(), before);
    // An edit does: the new word is counted.
    v.insert_text(" extra").unwrap();
    assert_eq!(v.word_count(), before + 1);
}

#[test]
fn unsupported_scan_is_budget_bounded_and_completes() {
    let mut v = multipage_view();
    let total = v.page_count();
    let first = v.unsupported_elements();
    assert!(!first.complete, "many pages cannot scan in one call");
    assert_eq!(
        first.scanned_pages, UNSUPPORTED_SCAN_BUDGET,
        "one call extracts at most the budget of uncached pages"
    );
    assert_eq!(first.total_pages, total);
    // Each further call makes bounded progress until exact.
    let mut scan = first;
    let mut calls = 1;
    while !scan.complete {
        let prev = scan.scanned_pages;
        scan = v.unsupported_elements();
        assert!(
            scan.scanned_pages - prev <= UNSUPPORTED_SCAN_BUDGET,
            "progress per call stays bounded"
        );
        calls += 1;
        assert!(calls <= total, "scan terminates");
    }
    assert_eq!(scan.scanned_pages, total);
    assert!(
        scan.counts.is_empty(),
        "plain text is fully native: {:?}",
        scan.counts
    );
    // Completed scan is stable and free on later calls.
    assert_eq!(v.unsupported_elements(), scan);
}

#[test]
fn unsupported_scan_restarts_on_edit_never_reports_stale() {
    let mut v = multipage_view();
    let mut scan = v.unsupported_elements();
    while !scan.complete {
        scan = v.unsupported_elements();
    }
    assert!(scan.complete);
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("edited ").unwrap();
    let after = v.unsupported_elements();
    assert!(
        !after.complete,
        "edit restarts the scan instead of reporting stale counts"
    );
    assert_eq!(after.scanned_pages, UNSUPPORTED_SCAN_BUDGET);
}

#[test]
fn unsupported_scan_counts_cached_pages_for_free() {
    let mut v = multipage_view();
    // Warm the cache for the first pages, as the paint path
    // does for visible pages ±1.
    for page in 0..UNSUPPORTED_SCAN_BUDGET {
        assert!(v.scene(page).is_some());
    }
    let scan = v.unsupported_elements();
    assert_eq!(
        scan.scanned_pages,
        UNSUPPORTED_SCAN_BUDGET * 2,
        "cached pages count free, budget extracts the next pages"
    );
}
