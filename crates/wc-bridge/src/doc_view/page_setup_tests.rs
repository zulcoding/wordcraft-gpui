//! Batch 20 tests: page setup — margins (presets and
//! exact), orientation, and columns (engine
//! `layout.margins` / `layout.orientation` /
//! `layout.columns`, state from `layout.section`)
//! through the bridge API the shell uses. Refusals and
//! no-ops change nothing; columns never turn a text
//! selection into new sections.

use super::*;
use wordcraft_engine::doc::Document;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.6
}

#[test]
fn margins_preset_exact_orientation_undo_and_round_trip() {
    let dir = std::env::temp_dir().join(format!("wc-page20-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let mut v = view("Page setup body.");
    let state = v.page_setup_state();
    assert!(approx(state.page_w_pt, 612.0) && approx(state.page_h_pt, 792.0));
    assert!(!state.landscape);
    assert_eq!(state.margin_preset(), Some(MarginPreset::Normal));
    assert_eq!(state.section_index, Some(0));
    assert_eq!(state.section_count, 1);
    assert_eq!(state.selected_sections, 1);
    assert_eq!(state.columns, 1);
    assert!(!v.dirty() && !v.can_undo(), "reading state edits nothing");

    // No-ops checkpoint nothing.
    let content = v.content_revision();
    v.set_margin_preset(MarginPreset::Normal).unwrap();
    v.set_margins(72.0, 72.0, 72.0, 72.0).unwrap();
    v.set_orientation(false).unwrap();
    v.set_columns(1).unwrap();
    assert_eq!(v.content_revision(), content, "no-ops bump nothing");
    assert!(!v.dirty() && !v.can_undo());

    // Preset, then exact margins (fractional kept).
    v.set_margin_preset(MarginPreset::Narrow).unwrap();
    let state = v.page_setup_state();
    assert_eq!(state.margin_preset(), Some(MarginPreset::Narrow));
    assert!(approx(state.margin_left_pt, 36.0));
    v.set_margins(54.5, 54.0, 63.25, 63.0).unwrap();
    let state = v.page_setup_state();
    assert!(approx(state.margin_top_pt, 54.5), "{state:?}");
    assert!(approx(state.margin_left_pt, 63.25), "{state:?}");
    assert_eq!(state.margin_preset(), None, "exact margins are no preset");

    // Mirrored preset turns mirror margins on; Normal off.
    v.set_margin_preset(MarginPreset::Mirrored).unwrap();
    let state = v.page_setup_state();
    assert!(state.mirror_margins);
    assert_eq!(state.margin_preset(), Some(MarginPreset::Mirrored));
    v.set_margin_preset(MarginPreset::Normal).unwrap();
    assert!(!v.page_setup_state().mirror_margins);

    // Orientation swaps the sides and rotates margins
    // with the paper (engine/Word behavior): set
    // distinct margins first so rotation is visible.
    v.set_margins(36.0, 54.0, 72.0, 90.0).unwrap();
    v.set_orientation(true).unwrap();
    let state = v.page_setup_state();
    assert!(state.landscape);
    assert!(approx(state.page_w_pt, 792.0) && approx(state.page_h_pt, 612.0));
    assert!(
        approx(state.margin_top_pt, 72.0)
            && approx(state.margin_bottom_pt, 90.0)
            && approx(state.margin_left_pt, 54.0)
            && approx(state.margin_right_pt, 36.0),
        "margins rotate with the paper: {state:?}"
    );
    v.undo().unwrap();
    let state = v.page_setup_state();
    assert!(!state.landscape && approx(state.margin_top_pt, 36.0));
    v.redo().unwrap();
    assert!(v.page_setup_state().landscape);

    // Invalid margins refuse before any command runs.
    let content = v.content_revision();
    for bad in [
        (-1.0, 36.0, 36.0, 36.0),
        (f32::NAN, 36.0, 36.0, 36.0),
        (36.0, f32::INFINITY, 36.0, 36.0),
        // Leave under 36 pt of text room on the
        // landscape page (792 wide, 612 tall).
        (36.0, 36.0, 400.0, 400.0),
        (300.0, 300.0, 36.0, 36.0),
    ] {
        assert!(
            v.set_margins(bad.0, bad.1, bad.2, bad.3).is_err(),
            "{bad:?}"
        );
    }
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    // .docx round-trip: landscape + rotated margins.
    let target = dir.join("page-setup.docx");
    v.save_to(&target).unwrap();
    let mut reopened = DocumentView::open_path(&target).unwrap();
    let state = reopened.page_setup_state();
    assert!(state.landscape, "orientation round-trips: {state:?}");
    assert!(approx(state.margin_top_pt, 72.0), "{state:?}");
    assert!(approx(state.margin_left_pt, 54.0), "{state:?}");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn columns_equal_unequal_separator_space_and_selection_honesty() {
    let mut v = view("Alpha beta gamma delta epsilon zeta eta theta iota kappa.");
    // A text selection must not gain section breaks:
    // the bridge always applies columns to the section.
    v.set_paragraph_selection_bytes(0, 20);
    v.set_columns(2).unwrap();
    let state = v.page_setup_state();
    assert_eq!(state.columns, 2);
    assert!(!state.columns_unequal);
    assert_eq!(state.section_count, 1, "no section breaks inserted");

    v.set_columns(3).unwrap();
    assert_eq!(v.page_setup_state().columns, 3);
    let content = v.content_revision();
    v.set_columns(3).unwrap();
    assert_eq!(v.content_revision(), content, "same count is a no-op");

    // Space and separator keep the count.
    v.set_column_space(18.0).unwrap();
    let state = v.page_setup_state();
    assert_eq!(state.columns, 3);
    assert!(approx(state.column_space_pt, 18.0));
    v.set_column_separator(true).unwrap();
    assert!(v.page_setup_state().column_separator);

    // Left: unequal, narrow on the left; separator and
    // space survive, and Left again is a no-op while
    // Right is a real change.
    v.set_columns_unequal(true).unwrap();
    let state = v.page_setup_state();
    assert_eq!(state.columns, 2);
    assert!(state.columns_unequal, "{state:?}");
    assert_eq!(state.columns_narrow_left, Some(true));
    assert!(state.column_separator, "separator kept: {state:?}");
    assert!(approx(state.column_space_pt, 18.0), "space kept: {state:?}");
    let content = v.content_revision();
    v.set_columns_unequal(true).unwrap();
    assert_eq!(v.content_revision(), content, "Left again is a no-op");

    // Separator toggle preserves the unequal widths.
    v.set_column_separator(false).unwrap();
    let state = v.page_setup_state();
    assert!(!state.column_separator);
    assert!(state.columns_unequal, "widths preserved: {state:?}");

    // Space refuses on unequal columns instead of
    // resizing them from one number.
    assert!(v.set_column_space(24.0).is_err());
    assert!(v.page_setup_state().columns_unequal);

    v.set_columns_unequal(false).unwrap();
    assert!(v.page_setup_state().columns_unequal);
    assert_eq!(v.page_setup_state().columns_narrow_left, Some(false));
    // Back to equal: Two equalizes the Right shape.
    v.set_columns(2).unwrap();
    let state = v.page_setup_state();
    assert_eq!(state.columns, 2);
    assert!(!state.columns_unequal);

    // Invalid input refuses before any command runs.
    let content = v.content_revision();
    for bad in [0, 13] {
        assert!(v.set_columns(bad).is_err(), "count {bad}");
    }
    for bad in [-1.0, 300.1, f32::NAN, f32::INFINITY] {
        assert!(v.set_column_space(bad).is_err(), "space {bad}");
    }
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    // Undo walks the column changes back.
    v.undo().unwrap();
    assert!(v.page_setup_state().columns_unequal, "undo to Right shape");
}

#[test]
fn page_setup_multi_section_and_header_caret() {
    let mut v = view("Front section.\nBody section.");
    // Section break after the first paragraph.
    v.nav("caret.paraDown", false).unwrap();
    v.run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    let state = v.page_setup_state();
    assert_eq!(state.section_count, 2, "{state:?}");

    // Caret in the second section: narrow applies
    // there only.
    v.nav("caret.docEnd", false).unwrap();
    let state = v.page_setup_state();
    assert_eq!(state.section_index, Some(1), "{state:?}");
    v.set_margin_preset(MarginPreset::Narrow).unwrap();
    let sections = v.session.doc.sections();
    assert!(
        approx(sections[0].1.margin_left, 72.0),
        "first section kept"
    );
    assert!(approx(sections[1].1.margin_left, 36.0), "second narrowed");

    // Selection spanning both sections: the state says
    // so, and the apply reaches both.
    v.nav("caret.docStart", false).unwrap();
    v.nav("caret.docEnd", true).unwrap();
    let state = v.page_setup_state();
    assert_eq!(state.selected_sections, 2, "{state:?}");
    v.set_orientation(true).unwrap();
    assert!(
        v.session.doc.sections().iter().all(|(_, s)| s.landscape),
        "both sections landscape"
    );

    // Header caret: state reports the engine-resolved
    // section without claiming an index, and applies
    // still work from there.
    v.nav("caret.docStart", false).unwrap();
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    let state = v.page_setup_state();
    assert_eq!(state.section_index, None, "no guessed index: {state:?}");
    assert_eq!(state.selected_sections, 1);
    v.set_columns(2).unwrap();
    assert_eq!(v.page_setup_state().columns, 2);
    v.close_header_footer().unwrap();
}

#[test]
fn page_setup_exact_margin_and_protected_refusal() {
    // Word's exact (negative) top margin from a file:
    // reported signed, kept by re-applying unchanged,
    // never silently clamped to zero by a new value.
    let mut doc = Document::from_text("Exact margin.");
    doc.last_section.margin_top = -72.0;
    let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    let state = v.page_setup_state();
    assert!(approx(state.margin_top_pt, -72.0), "{state:?}");
    let content = v.content_revision();
    v.set_margins(-72.0, 72.0, 72.0, 72.0).unwrap();
    assert_eq!(v.content_revision(), content, "unchanged exact is a no-op");
    assert!(v.set_margins(-36.0, 72.0, 72.0, 72.0).is_err());
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert!(approx(v.page_setup_state().margin_top_pt, -72.0));
    v.set_margins(36.0, 72.0, 72.0, 72.0).unwrap();
    assert!(approx(v.page_setup_state().margin_top_pt, 36.0));

    // A preset that leaves no text room on a small page
    // refuses like exact margins do.
    let mut doc = Document::from_text("Small page.");
    doc.last_section.page_w = 200.0;
    let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    assert!(v.set_margin_preset(MarginPreset::Wide).is_err());
    assert_eq!(
        v.page_setup_state().margin_preset(),
        Some(MarginPreset::Normal),
        "refused preset changes nothing"
    );
    assert!(!v.dirty() && !v.can_undo());

    // Protected (read-only, no exceptions): every page
    // setup apply refuses through the engine guard and
    // changes nothing.
    let mut doc = Document::from_text("Protected.");
    doc.settings.protection = Some("readOnly".into());
    let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    for (name, result) in [
        ("preset", v.set_margin_preset(MarginPreset::Narrow)),
        ("exact", v.set_margins(36.0, 36.0, 36.0, 36.0)),
        ("orientation", v.set_orientation(true)),
        ("columns", v.set_columns(2)),
        ("unequal", v.set_columns_unequal(true)),
        ("separator", v.set_column_separator(true)),
        ("space", v.set_column_space(18.0)),
    ] {
        assert!(result.is_err(), "{name} refused in protected document");
    }
    let state = v.page_setup_state();
    assert_eq!(state.margin_preset(), Some(MarginPreset::Normal));
    assert!(!state.landscape && state.columns == 1);
    assert!(!v.dirty() && !v.can_undo(), "refusals record nothing");
}
