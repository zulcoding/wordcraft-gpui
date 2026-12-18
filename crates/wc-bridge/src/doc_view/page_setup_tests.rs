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

/// Two sections (break after the first paragraph),
/// caret at the document start.
fn two_sections() -> DocumentView {
    let mut v = view("Front section.\nBody section.");
    v.nav("caret.paraDown", false).unwrap();
    v.run("layout.break", serde_json::json!({ "kind": "nextPage" }))
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    v
}

/// (count, space, separator, widths) of one section.
type ColumnsSnapshot = (u32, f32, bool, Vec<(f32, f32)>);

/// Column layout of every section, for no-mutation
/// snapshots.
fn columns_of(v: &DocumentView) -> Vec<ColumnsSnapshot> {
    v.session
        .doc
        .sections()
        .iter()
        .map(|(_, s)| {
            (
                s.columns.count,
                s.columns.space,
                s.columns.separator,
                s.columns.widths.clone(),
            )
        })
        .collect()
}

fn set_section_columns(
    v: &mut DocumentView,
    index: usize,
    count: u32,
    space: f32,
    separator: bool,
    widths: Vec<(f32, f32)>,
) {
    let end = v.session.doc.sections()[index].0;
    let section = v.session.doc.section_mut(end);
    section.columns.count = count;
    section.columns.space = space;
    section.columns.separator = separator;
    section.columns.widths = widths;
}

fn set_section_margins_lr(v: &mut DocumentView, index: usize, margin: f32) {
    let end = v.session.doc.sections()[index].0;
    let section = v.session.doc.section_mut(end);
    section.margin_left = margin;
    section.margin_right = margin;
}

fn select_both_sections(v: &mut DocumentView) {
    v.nav("caret.docStart", false).unwrap();
    v.nav("caret.docEnd", true).unwrap();
    assert_eq!(v.page_setup_state().selected_sections, 2);
}

#[test]
fn columns_custom_split_is_not_the_left_right_preset() {
    // A custom unequal split from a file (180/252 on a
    // 468 pt text width; the Left preset is 144/288):
    // unequal, but neither Left nor Right is checked,
    // and clicking Left really replaces it.
    let mut doc = Document::from_text("Custom split.");
    doc.last_section.columns.count = 2;
    doc.last_section.columns.space = 36.0;
    doc.last_section.columns.widths = vec![(180.0, 36.0), (252.0, 0.0)];
    let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    let state = v.page_setup_state();
    assert!(state.columns_unequal, "{state:?}");
    assert_eq!(
        state.columns_narrow_left, None,
        "custom is not Left: {state:?}"
    );
    assert_eq!(state.column_widths, vec![[180.0, 36.0], [252.0, 0.0]]);

    let content = v.content_revision();
    v.set_columns_unequal(true).unwrap();
    assert_ne!(
        v.content_revision(),
        content,
        "Left replaces the custom split"
    );
    let state = v.page_setup_state();
    assert_eq!(state.columns_narrow_left, Some(true), "{state:?}");
    assert_eq!(state.column_widths, vec![[144.0, 36.0], [288.0, 0.0]]);
    let content = v.content_revision();
    v.set_columns_unequal(true).unwrap();
    assert_eq!(v.content_revision(), content, "exact Left again is a no-op");

    // Same on the right: a custom 252/180 split is not
    // Right (288/144), and Right replaces it exactly.
    v.run(
        "layout.columns",
        serde_json::json!({ "widths": [[252.0, 36.0], [180.0, 0.0]], "apply": "section" }),
    )
    .unwrap();
    assert_eq!(v.page_setup_state().columns_narrow_left, None);
    v.set_columns_unequal(false).unwrap();
    let state = v.page_setup_state();
    assert_eq!(state.columns_narrow_left, Some(false), "{state:?}");
    assert_eq!(state.column_widths, vec![[288.0, 36.0], [144.0, 0.0]]);
    let content = v.content_revision();
    v.set_columns_unequal(false).unwrap();
    assert_eq!(
        v.content_revision(),
        content,
        "exact Right again is a no-op"
    );
}

#[test]
fn columns_separator_and_space_reject_mixed_sections() {
    // Different layouts per section: separator and
    // space refuse over a spanning selection and
    // change nothing, instead of homogenizing both
    // sections to the caret section's layout.
    let mut v = two_sections();
    set_section_columns(&mut v, 0, 2, 36.0, false, vec![]);
    set_section_columns(&mut v, 1, 3, 18.0, false, vec![]);
    select_both_sections(&mut v);
    let before = columns_of(&v);
    let content = v.content_revision();
    assert!(v.set_column_separator(true).is_err(), "mixed counts refuse");
    assert!(v.set_column_space(24.0).is_err(), "mixed counts refuse");
    assert_eq!(columns_of(&v), before, "refusals change no layout");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");

    // Same layout, separator differing: the toggle
    // preserves the layout in both sections.
    set_section_columns(&mut v, 1, 2, 36.0, true, vec![]);
    v.set_column_separator(false).unwrap();
    assert_eq!(
        columns_of(&v),
        vec![(2, 36.0, false, vec![]), (2, 36.0, false, vec![])],
        "both separators off, layout kept"
    );
    v.set_column_space(18.0).unwrap();
    assert_eq!(
        columns_of(&v),
        vec![(2, 18.0, false, vec![]), (2, 18.0, false, vec![])],
        "space applies to both, count kept"
    );

    // Stored widths in one section only: space and
    // separator both refuse over the spanning
    // selection, layouts untouched.
    set_section_columns(&mut v, 1, 2, 18.0, false, vec![(150.0, 18.0), (300.0, 0.0)]);
    let before = columns_of(&v);
    let content = v.content_revision();
    assert!(
        v.set_column_space(24.0).is_err(),
        "widths in one section refuse"
    );
    assert!(v.set_column_separator(true).is_err(), "mixed widths refuse");
    assert_eq!(columns_of(&v), before);
    assert_eq!(v.content_revision(), content);
}

#[test]
fn columns_fit_preflight_covers_every_target() {
    // One narrow section (108 pt of text): three
    // columns at 36 pt space would be 12 pt each.
    let mut doc = Document::from_text("Narrow text.");
    doc.last_section.margin_left = 252.0;
    doc.last_section.margin_right = 252.0;
    let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    let content = v.content_revision();
    assert!(v.set_columns(3).is_err(), "12 pt columns refuse");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert_eq!(v.page_setup_state().columns, 1);
    v.set_columns(2).unwrap();
    v.set_column_space(60.0).unwrap();
    // Unequal at that space: the narrow column would
    // be (108 − 60) / 3 = 16 pt.
    let content = v.content_revision();
    assert!(
        v.set_columns_unequal(true).is_err(),
        "16 pt narrow column refuses"
    );
    assert_eq!(v.content_revision(), content);
    assert!(!v.page_setup_state().columns_unequal);
    assert!(
        v.set_column_space(73.0).is_err(),
        "under 18 pt each refuses"
    );
    assert!(approx(v.page_setup_state().column_space_pt, 60.0));

    // Spanning selection: the caret section is wide,
    // the other is narrow — fit is checked on both,
    // not just the caret's.
    let mut v = two_sections();
    set_section_margins_lr(&mut v, 0, 252.0);
    select_both_sections(&mut v);
    let before = columns_of(&v);
    let content = v.content_revision();
    assert!(v.set_columns(3).is_err(), "narrow section blocks Three");
    assert_eq!(columns_of(&v), before, "refusal changes neither section");
    assert_eq!(v.content_revision(), content);
    v.set_columns(2).unwrap();
    assert_eq!(columns_of(&v)[0].0, 2);
    assert_eq!(columns_of(&v)[1].0, 2);

    // Space fit likewise: both sections three equal
    // columns, one of them narrow.
    let mut v = two_sections();
    set_section_margins_lr(&mut v, 0, 252.0);
    set_section_columns(&mut v, 0, 3, 18.0, false, vec![]);
    set_section_columns(&mut v, 1, 3, 18.0, false, vec![]);
    select_both_sections(&mut v);
    let before = columns_of(&v);
    assert!(
        v.set_column_space(60.0).is_err(),
        "space must fit the narrow section"
    );
    assert_eq!(columns_of(&v), before);
    v.set_column_space(12.0).unwrap();
    assert_eq!(columns_of(&v)[0].1, 12.0);
    assert_eq!(columns_of(&v)[1].1, 12.0);
}

#[test]
fn columns_unequal_rejects_mixed_text_widths() {
    // Both sections could fit Left on their own, but
    // their text widths differ (468 vs 396 pt) and the
    // engine would clone the caret section's widths
    // into the other: refuse over the spanning
    // selection, apply cleanly in one section.
    let mut v = two_sections();
    set_section_margins_lr(&mut v, 1, 108.0);
    select_both_sections(&mut v);
    let before = columns_of(&v);
    let content = v.content_revision();
    assert!(
        v.set_columns_unequal(true).is_err(),
        "mixed text widths refuse"
    );
    assert_eq!(columns_of(&v), before, "refusal changes neither section");
    assert_eq!(v.content_revision(), content);

    v.nav("caret.docEnd", false).unwrap();
    v.set_columns_unequal(true).unwrap();
    let state = v.page_setup_state();
    assert_eq!(state.columns_narrow_left, Some(true), "{state:?}");
    assert_eq!(state.column_widths, vec![[120.0, 36.0], [240.0, 0.0]]);
    assert_eq!(columns_of(&v)[0].0, 1, "first section untouched");
}

#[test]
fn columns_left_right_header_footer_scope() {
    // From a header: exact Left is checked and a
    // no-op, the separator toggle preserves the
    // widths, Right applies — all on the
    // engine-resolved section only.
    let mut v = two_sections();
    set_section_columns(&mut v, 0, 2, 36.0, false, vec![(144.0, 36.0), (288.0, 0.0)]);
    v.nav("caret.docStart", false).unwrap();
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    let state = v.page_setup_state();
    assert_eq!(state.section_index, None, "no guessed index: {state:?}");
    assert_eq!(
        state.columns_narrow_left,
        Some(true),
        "exact Left from header: {state:?}"
    );
    assert_eq!(state.column_widths, vec![[144.0, 36.0], [288.0, 0.0]]);

    let content = v.content_revision();
    v.set_columns_unequal(true).unwrap();
    assert_eq!(
        v.content_revision(),
        content,
        "Left again from header is a no-op"
    );

    v.set_column_separator(true).unwrap();
    assert_eq!(
        columns_of(&v)[0],
        (2, 36.0, true, vec![(144.0, 36.0), (288.0, 0.0)]),
        "separator on, widths preserved"
    );
    assert_eq!(columns_of(&v)[1].0, 1, "second section untouched");
    assert!(!columns_of(&v)[1].2, "second section separator untouched");

    v.set_columns_unequal(false).unwrap();
    let state = v.page_setup_state();
    assert_eq!(state.columns_narrow_left, Some(false), "{state:?}");
    assert!(state.column_separator, "separator kept: {state:?}");
    assert_eq!(
        columns_of(&v)[0],
        (2, 36.0, true, vec![(288.0, 36.0), (144.0, 0.0)])
    );
    assert_eq!(columns_of(&v)[1].0, 1, "second section still untouched");
    let content = v.content_revision();
    v.set_columns_unequal(false).unwrap();
    assert_eq!(
        v.content_revision(),
        content,
        "Right again from header is a no-op"
    );
    v.close_header_footer().unwrap();
}

#[test]
fn columns_separator_rejects_inconsistent_stored_widths() {
    // Widths the engine cannot send back unchanged: a
    // single stored width (it clears those) and a
    // count disagreeing with the widths (it recounts).
    // The separator toggle refuses both, untouched.
    for (count, widths) in [
        (1, vec![(468.0, 0.0)]),
        (3, vec![(144.0, 36.0), (288.0, 0.0)]),
    ] {
        let mut doc = Document::from_text("Inconsistent columns.");
        doc.last_section.columns.count = count;
        doc.last_section.columns.widths = widths.clone();
        let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
        v.nav("caret.docStart", false).unwrap();
        let content = v.content_revision();
        assert!(v.set_column_separator(true).is_err(), "count {count}");
        assert_eq!(v.content_revision(), content, "refusal bumps nothing");
        assert_eq!(columns_of(&v)[0].3, widths, "widths untouched");
        assert!(!columns_of(&v)[0].2, "separator untouched");
    }
}

/// (page_w, page_h, landscape, top, bottom, left,
/// right) of every section, for no-mutation snapshots.
fn page_of(v: &DocumentView) -> Vec<(f32, f32, bool, f32, f32, f32, f32)> {
    v.session
        .doc
        .sections()
        .iter()
        .map(|(_, s)| {
            (
                s.page_w,
                s.page_h,
                s.landscape,
                s.margin_top,
                s.margin_bottom,
                s.margin_left,
                s.margin_right,
            )
        })
        .collect()
}

#[test]
fn margins_and_orientation_refuse_to_strand_existing_columns() {
    // Three equal columns at 180 pt space fit the
    // 468 pt text width exactly at 36 pt each. Exact
    // margins leaving 324 pt, and the Wide preset
    // (also 324 pt), would strand them: both refuse
    // and change nothing — no revision, dirty flag,
    // undo step, margin, or column moves.
    let mut doc = Document::from_text("Stranded columns.");
    doc.last_section.columns.count = 3;
    doc.last_section.columns.space = 180.0;
    let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    let content = v.content_revision();
    let (page, columns) = (page_of(&v), columns_of(&v));
    assert!(
        v.set_margins(72.0, 72.0, 144.0, 144.0).is_err(),
        "exact margins stranding columns refuse"
    );
    assert!(
        v.set_margin_preset(MarginPreset::Wide).is_err(),
        "Wide preset stranding columns refuses"
    );
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert!(!v.dirty() && !v.can_undo(), "refusals record nothing");
    assert_eq!(page_of(&v), page, "refusals move no margin");
    assert_eq!(columns_of(&v), columns, "refusals move no column");

    // Regression: valid columns and shrinking the
    // margins (wider text, 540 pt) applies cleanly,
    // columns untouched.
    v.set_margins(72.0, 72.0, 36.0, 36.0).unwrap();
    assert!(approx(v.page_setup_state().margin_left_pt, 36.0));
    assert_eq!(columns_of(&v), columns, "columns kept");

    // Stored Left widths (144 + 36 + 288 = 468 pt):
    // shrinking the margins widens the text past the
    // stored row and applies — the row need not fill
    // the width — but margins leaving 396 pt refuse,
    // widths and margins untouched.
    let mut doc = Document::from_text("Stored widths.");
    doc.last_section.columns.count = 2;
    doc.last_section.columns.space = 36.0;
    doc.last_section.columns.widths = vec![(144.0, 36.0), (288.0, 0.0)];
    let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    v.set_margins(72.0, 72.0, 36.0, 36.0).unwrap();
    assert_eq!(
        columns_of(&v)[0].3,
        vec![(144.0, 36.0), (288.0, 0.0)],
        "stored widths kept when margins shrink"
    );
    let content = v.content_revision();
    let page = page_of(&v);
    assert!(
        v.set_margins(72.0, 72.0, 108.0, 108.0).is_err(),
        "stored row wider than the new text refuses"
    );
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert_eq!(page_of(&v), page, "refusal moves no margin");
    assert_eq!(columns_of(&v)[0].3, vec![(144.0, 36.0), (288.0, 0.0)]);

    // Orientation: landscape text is 648 pt, where
    // three columns at 270 pt space are 36 pt each;
    // turning portrait leaves 468 pt and strands
    // them, so it refuses and the page stays
    // landscape. Reducing the space first lets the
    // same turn through.
    let mut doc = Document::from_text("Turn the page.");
    doc.last_section.landscape = true;
    doc.last_section.page_w = 792.0;
    doc.last_section.page_h = 612.0;
    doc.last_section.columns.count = 3;
    doc.last_section.columns.space = 270.0;
    let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    let content = v.content_revision();
    let (page, columns) = (page_of(&v), columns_of(&v));
    assert!(
        v.set_orientation(false).is_err(),
        "portrait stranding columns refuses"
    );
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert!(!v.dirty() && !v.can_undo(), "refusal records nothing");
    assert_eq!(page_of(&v), page, "still landscape, margins unrotated");
    assert_eq!(columns_of(&v), columns, "refusal moves no column");
    v.set_column_space(36.0).unwrap();
    v.set_orientation(false).unwrap();
    assert!(!v.page_setup_state().landscape, "portrait now fits");

    // Stored widths turn the same way: a Left row
    // filling the 648 pt landscape text cannot turn
    // into the 468 pt portrait text.
    let mut doc = Document::from_text("Stored turn.");
    doc.last_section.landscape = true;
    doc.last_section.page_w = 792.0;
    doc.last_section.page_h = 612.0;
    doc.last_section.columns.count = 2;
    doc.last_section.columns.space = 36.0;
    doc.last_section.columns.widths = vec![(204.0, 36.0), (408.0, 0.0)];
    let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    let content = v.content_revision();
    assert!(v.set_orientation(false).is_err(), "stored row refuses");
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert!(v.page_setup_state().landscape, "still landscape");
}

#[test]
fn margins_and_orientation_column_fit_covers_every_section() {
    // Spanning selection: only the second section's
    // columns would strand at the new margins, but
    // the refusal protects both — neither section's
    // margins or columns move. Shrinking the margins
    // instead applies to both.
    let mut v = two_sections();
    set_section_columns(&mut v, 1, 3, 180.0, false, vec![]);
    select_both_sections(&mut v);
    let content = v.content_revision();
    let (page, columns) = (page_of(&v), columns_of(&v));
    assert!(
        v.set_margins(72.0, 72.0, 144.0, 144.0).is_err(),
        "second section's columns block the margins"
    );
    assert!(
        v.set_margin_preset(MarginPreset::Wide).is_err(),
        "second section's columns block the preset"
    );
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(page_of(&v), page, "neither section's margins move");
    assert_eq!(columns_of(&v), columns, "neither section's columns move");
    v.set_margins(72.0, 72.0, 36.0, 36.0).unwrap();
    assert!(
        page_of(&v).iter().all(|p| approx(p.5, 36.0)),
        "shrinking margins applies to both sections"
    );

    // Mixed orientations under one selection: the
    // landscape section's columns strand in portrait,
    // so turning both portrait refuses and the
    // already-portrait section is not touched either.
    let mut v = two_sections();
    {
        let end = v.session.doc.sections()[1].0;
        let section = v.session.doc.section_mut(end);
        section.landscape = true;
        section.page_w = 792.0;
        section.page_h = 612.0;
    }
    set_section_columns(&mut v, 1, 3, 270.0, false, vec![]);
    select_both_sections(&mut v);
    let content = v.content_revision();
    let (page, columns) = (page_of(&v), columns_of(&v));
    assert!(
        v.set_orientation(false).is_err(),
        "landscape section's columns block the turn"
    );
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert_eq!(page_of(&v), page, "neither section turns or rotates");
    assert_eq!(columns_of(&v), columns, "neither section's columns move");

    // From a header, the engine-resolved section's
    // columns are judged the same way.
    let mut v = two_sections();
    set_section_columns(&mut v, 0, 3, 180.0, false, vec![]);
    v.nav("caret.docStart", false).unwrap();
    v.edit_header_footer(HeaderFooterKind::Header).unwrap();
    let content = v.content_revision();
    let page = page_of(&v);
    assert!(
        v.set_margins(72.0, 72.0, 144.0, 144.0).is_err(),
        "header caret: stranding margins refuse"
    );
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert_eq!(page_of(&v), page, "refusal moves no margin");
    v.set_margins(72.0, 72.0, 36.0, 36.0).unwrap();
    assert!(approx(page_of(&v)[0].5, 36.0), "shrinking applies");
    assert!(approx(page_of(&v)[1].5, 72.0), "second section untouched");
    v.close_header_footer().unwrap();
}

#[test]
fn orientation_asymmetric_margins_and_gutter() {
    // Dot PR #37 P3: the orientation preflight judged
    // symmetric, gutter-free pages only. Asymmetric
    // margins rotate with the paper (top becomes right,
    // right becomes bottom, bottom becomes left, left
    // becomes top) and the gutter is preserved and
    // counted in the turned text width.
    let mut doc = Document::from_text("Asymmetric gutter.");
    doc.last_section.margin_top = 36.0;
    doc.last_section.margin_bottom = 108.0;
    doc.last_section.margin_left = 54.0;
    doc.last_section.margin_right = 90.0;
    doc.last_section.gutter = 36.0;
    doc.last_section.columns.count = 3;
    doc.last_section.columns.space = 36.0;
    let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    let state = v.page_setup_state();
    assert!(approx(state.gutter_pt, 36.0), "{state:?}");

    // Portrait text is 612 - 54 - 90 - 36 = 432 pt;
    // landscape text is 792 - 108 - 36 - 36 = 612 pt,
    // where three columns at 36 pt space fit easily.
    v.set_orientation(true).unwrap();
    let state = v.page_setup_state();
    assert!(state.landscape, "{state:?}");
    assert!(
        approx(state.margin_top_pt, 54.0)
            && approx(state.margin_bottom_pt, 90.0)
            && approx(state.margin_left_pt, 108.0)
            && approx(state.margin_right_pt, 36.0),
        "asymmetric margins rotate with the paper: {state:?}"
    );
    assert!(approx(state.gutter_pt, 36.0), "gutter preserved: {state:?}");
    assert_eq!(state.columns, 3, "columns kept");

    // Turning back restores the exact asymmetric set.
    v.set_orientation(false).unwrap();
    let state = v.page_setup_state();
    assert!(
        !state.landscape
            && approx(state.margin_top_pt, 36.0)
            && approx(state.margin_bottom_pt, 108.0)
            && approx(state.margin_left_pt, 54.0)
            && approx(state.margin_right_pt, 90.0)
            && approx(state.gutter_pt, 36.0),
        "round trip restores margins and gutter: {state:?}"
    );

    // The gutter is decisive in the preflight: on the
    // landscape page (text 612 pt) three columns at
    // 200 pt space fit, and portrait text without the
    // gutter would be 468 pt — enough for the 454 pt
    // the columns need. With the 36 pt gutter counted
    // it is 432 pt, so the turn refuses and changes
    // nothing; reducing the space lets it through.
    let mut doc = Document::from_text("Gutter decides.");
    doc.last_section.landscape = true;
    doc.last_section.page_w = 792.0;
    doc.last_section.page_h = 612.0;
    doc.last_section.margin_top = 54.0;
    doc.last_section.margin_bottom = 90.0;
    doc.last_section.margin_left = 108.0;
    doc.last_section.margin_right = 36.0;
    doc.last_section.gutter = 36.0;
    doc.last_section.columns.count = 3;
    doc.last_section.columns.space = 200.0;
    let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    let content = v.content_revision();
    let (page, columns) = (page_of(&v), columns_of(&v));
    assert!(
        v.set_orientation(false).is_err(),
        "gutter-counted portrait text strands the columns"
    );
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert!(!v.dirty() && !v.can_undo(), "refusal records nothing");
    assert_eq!(page_of(&v), page, "still landscape, margins unrotated");
    assert_eq!(columns_of(&v), columns, "refusal moves no column");
    v.set_column_space(36.0).unwrap();
    v.set_orientation(false).unwrap();
    let state = v.page_setup_state();
    assert!(
        !state.landscape
            && approx(state.margin_top_pt, 36.0)
            && approx(state.margin_bottom_pt, 108.0)
            && approx(state.margin_left_pt, 54.0)
            && approx(state.margin_right_pt, 90.0)
            && approx(state.gutter_pt, 36.0),
        "portrait now fits, margins rotated back: {state:?}"
    );
}

#[test]
fn orientation_preflight_uses_rotated_margin_sum_at_boundary() {
    // Dot PR #38 P3: the asymmetric test above has
    // top+bottom == left+right (144 pt both ways), so
    // a preflight that judged the turned width by the
    // wrong margin pair would still pass it. Here the
    // sums differ in both directions, at the exact
    // fit boundary, gutter included.
    //
    // Direction 1 — top+bottom (216) far above
    // left+right (72): landscape text is
    // 792 - 72 - 36 gutter = 684 pt, turned portrait
    // text is 612 - 216 - 36 = 360 pt. Three columns
    // need 54 + 2*space: space 154 needs 362 pt and
    // refuses (judging by left+right would give
    // 504 pt and wrongly allow; ignoring the gutter
    // would give 396 pt and also allow), space 153
    // needs exactly 360 pt and turns.
    let mut doc = Document::from_text("Rotated sum decides.");
    doc.last_section.landscape = true;
    doc.last_section.page_w = 792.0;
    doc.last_section.page_h = 612.0;
    doc.last_section.margin_top = 108.0;
    doc.last_section.margin_bottom = 108.0;
    doc.last_section.margin_left = 36.0;
    doc.last_section.margin_right = 36.0;
    doc.last_section.gutter = 36.0;
    doc.last_section.columns.count = 3;
    doc.last_section.columns.space = 154.0;
    let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    let content = v.content_revision();
    let (page, columns) = (page_of(&v), columns_of(&v));
    assert!(
        v.set_orientation(false).is_err(),
        "2 pt over the rotated-sum boundary refuses"
    );
    assert_eq!(v.content_revision(), content, "refusal bumps nothing");
    assert!(!v.dirty() && !v.can_undo(), "refusal records nothing");
    assert_eq!(page_of(&v), page, "still landscape, margins unrotated");
    assert_eq!(columns_of(&v), columns, "refusal moves no column");
    v.set_column_space(153.0).unwrap();
    v.set_orientation(false).unwrap();
    let state = v.page_setup_state();
    assert!(
        !state.landscape
            && approx(state.margin_top_pt, 36.0)
            && approx(state.margin_bottom_pt, 36.0)
            && approx(state.margin_left_pt, 108.0)
            && approx(state.margin_right_pt, 108.0)
            && approx(state.gutter_pt, 36.0)
            && approx(state.column_space_pt, 153.0),
        "exact-fit turn lands with rotated margins: {state:?}"
    );

    // Direction 2 — top+bottom (108) far below
    // left+right (288): landscape text is
    // 792 - 288 - 36 = 468 pt and turned portrait
    // text is 612 - 108 - 36 = 468 pt, so three
    // columns at space 207 (needing exactly 468 pt)
    // turn cleanly; judging by left+right would give
    // 288 pt and wrongly refuse.
    let mut doc = Document::from_text("Rotated sum allows.");
    doc.last_section.landscape = true;
    doc.last_section.page_w = 792.0;
    doc.last_section.page_h = 612.0;
    doc.last_section.margin_top = 36.0;
    doc.last_section.margin_bottom = 72.0;
    doc.last_section.margin_left = 144.0;
    doc.last_section.margin_right = 144.0;
    doc.last_section.gutter = 36.0;
    doc.last_section.columns.count = 3;
    doc.last_section.columns.space = 207.0;
    let mut v = DocumentView::from_session(Session::new(doc), "b20".into());
    v.nav("caret.docStart", false).unwrap();
    v.set_orientation(false).unwrap();
    let state = v.page_setup_state();
    assert!(
        !state.landscape
            && approx(state.margin_top_pt, 144.0)
            && approx(state.margin_bottom_pt, 144.0)
            && approx(state.margin_left_pt, 36.0)
            && approx(state.margin_right_pt, 72.0)
            && approx(state.gutter_pt, 36.0)
            && approx(state.column_space_pt, 207.0),
        "exact-fit turn the wrong sum would refuse: {state:?}"
    );
}

/// Every page-setup act, refused in a read-only
/// document (batch 87): each error must name its
/// own engine command and the protection, so a
/// refusal learned before anything runs shows the
/// same reason the guard's own run would. Every
/// value differs from the standing setup in each
/// fixture that uses this, so no act can slip
/// past as a no-op that never reaches the guard.
/// A seeded redo stack is checked after every
/// act, not only at the end, so no single refusal
/// can clear it behind the others. Batch 88 (Dot
/// PR #105 P3): the whole `PageSetupState` —
/// page, margins, gutter, mirror, columns,
/// space, separator, stored widths, section
/// position — and every section's raw page and
/// column geometry stand exact after each act,
/// not merely the preset classification and an
/// approximate spacing at the end, so a refusal
/// shifting a margin a quarter point, moving
/// the gutter, or rewriting a stored width
/// fails here instead of passing.
fn refused_page_setup_acts(v: &mut DocumentView, seeded_redo: bool, acts: &[usize]) {
    let state = v.page_setup_state();
    let sections = (
        page_of(v),
        columns_of(v),
        v.session
            .doc
            .sections()
            .iter()
            .map(|(_, s)| s.gutter)
            .collect::<Vec<_>>(),
        v.session.doc.settings.mirror_margins,
    );
    for &act in acts {
        let (command, result) = match act {
            0 => ("layout.margins", v.set_margin_preset(MarginPreset::Narrow)),
            1 => ("layout.margins", v.set_margins(36.0, 36.0, 36.0, 36.0)),
            2 => ("layout.orientation", v.set_orientation(true)),
            3 => ("layout.columns", v.set_columns(2)),
            4 => ("layout.columns", v.set_columns_unequal(true)),
            5 => ("layout.columns", v.set_column_separator(true)),
            _ => ("layout.columns", v.set_column_space(18.0)),
        };
        let err = result.unwrap_err();
        assert!(
            err.contains(command) && err.contains("protected"),
            "{command}: {err}"
        );
        assert_eq!(
            v.page_setup_state(),
            state,
            "refused {command} keeps the whole PageSetupState exact"
        );
        assert_eq!(
            (
                page_of(v),
                columns_of(v),
                v.session
                    .doc
                    .sections()
                    .iter()
                    .map(|(_, s)| s.gutter)
                    .collect::<Vec<_>>(),
                v.session.doc.settings.mirror_margins,
            ),
            sections,
            "refused {command} keeps every section's geometry exact"
        );
        if seeded_redo {
            assert!(v.can_redo(), "refused {command} keeps the seeded redo");
        }
    }
}

#[test]
fn refused_page_setup_acts_keep_autocap_pronoun_continuation() {
    // Batch 87 (the batch-68 class, beside batch
    // 84's table structure acts, batch 85's
    // formatting acts, and batch 86's picture
    // acts): the AutoCorrect continuation behind
    // an auto-capitalised `I ` — Backspace
    // restores the lowercase `i` the user typed —
    // is engine-private state no snapshot covers.
    // The page-setup acts ran straight into the
    // protected guard, so a refusal that changed
    // nothing ate the reversal and the Backspace
    // after it left `I` standing. The guard's
    // refusal is now asked for at the standing
    // selection before any apply runs (bridge
    // validation and no-op checks still first;
    // their state reads are the pure
    // `layout.section`), and the reversal
    // survives all seven refusals.
    let mut v = view("Tail");
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert_eq!(
        v.paragraph_text(),
        "I Tail",
        "AutoCorrect capitalised the pronoun"
    );
    let selection = v.paragraph_selection_bytes();
    let saved = v.save_selection();
    let redo = v.can_redo();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    refused_page_setup_acts(&mut v, false, &[0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(v.paragraph_text(), "I Tail", "refusals edit nothing");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "refusals leave the caret exact"
    );
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
    assert_eq!(v.can_redo(), redo, "refusals keep redo");
    assert_eq!(v.dirty(), dirty, "refusals keep dirty");
    assert_eq!(v.can_undo(), undo, "refusals keep undo");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.paint_generation(), paint, "refusals repaint nothing");
    assert_eq!(v.edits_since_save(), edits, "refusals save-count nothing");
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the refusals"
    );
    v.session.also_selected.clear();
    v.session.doc.settings.protection = None;
    // The consumer: Backspace over the space after
    // `I` restores the typed lowercase.
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the refused page-setup acts"
    );
}

#[test]
fn refused_page_setup_acts_keep_seeded_redo() {
    // Batch 87 (the batch-82/83 lesson): the
    // autocap case above snapshots `can_redo`
    // after fresh typing, so it stands false
    // throughout — a refusal that cleared a
    // populated redo stack would pass it. Here
    // the redo stack is seeded first (an edit
    // made and undone, `can_redo` true), all
    // seven refused page-setup acts run against
    // it in a read-only document, and the
    // consumer is Redo itself: it must still
    // apply exactly the undone edit, whole body
    // compared against the body captured right
    // after the original edit, not a substring.
    let mut v = view("Tail");
    let unseeded = v.paragraph_text();
    v.insert_text("Seed ").unwrap();
    let seeded = v.paragraph_text();
    assert_ne!(seeded, unseeded, "the seeded edit lands");
    v.undo().unwrap();
    assert!(v.can_redo(), "edit undone, redo seeded");
    assert_eq!(
        v.paragraph_text(),
        unseeded,
        "undo took the seeded edit back, exactly"
    );
    let saved = v.save_selection();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    v.session.also_selected = vec![Pos::body(0, 0)];
    v.session.doc.settings.protection = Some("readOnly".into());
    refused_page_setup_acts(&mut v, true, &[0, 1, 2, 3, 4, 5, 6]);
    assert!(v.can_redo(), "refused page-setup acts keep the seeded redo");
    assert_eq!(v.paragraph_text(), unseeded, "refusals edit nothing");
    assert_eq!(v.save_selection(), saved, "saved selection stays exact");
    assert_eq!(v.dirty(), dirty, "refusals keep dirty");
    assert_eq!(v.can_undo(), undo, "refusals keep undo");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.paint_generation(), paint, "refusals repaint nothing");
    assert_eq!(v.edits_since_save(), edits, "refusals save-count nothing");
    assert_eq!(
        v.session.also_selected,
        vec![Pos::body(0, 0)],
        "the secondary selection stands through the refusals"
    );
    v.session.also_selected.clear();
    v.session.doc.settings.protection = None;
    // The consumer: Redo still applies exactly the
    // undone edit, in the body that stood through
    // the refusals.
    v.redo().unwrap();
    assert_eq!(
        v.paragraph_text(),
        seeded,
        "redo reapplies the seeded edit exactly, whole body, nothing twice"
    );
    assert!(!v.can_redo(), "the seeded redo is spent, not duplicated");
}

#[test]
fn refused_page_setup_acts_keep_pending_caret_format() {
    // Batch 87, the batch-85 Dot P3 lesson applied
    // up front: the autocap and seeded-redo
    // fixtures check text and section state, but
    // a refusal that cleared pending caret
    // formatting without touching those would
    // pass them — and the next typed character
    // would lose its style. Seed non-default
    // pending formatting at the caret, refuse
    // all seven acts read-only, then type: the
    // inserted run must carry the pending format
    // exactly, and the text after it keeps its
    // own.
    let mut v = view("Tail");
    let original = v.font_state();
    v.toggle_bold().unwrap();
    v.set_font_family("Georgia").unwrap();
    v.set_font_size(18.0).unwrap();
    v.set_font_color(FontColor::Rgb(0xC0_0000)).unwrap();
    let (format, font, _) = v.toolbar_state();
    assert!(format.bold && !format.italic && !format.underline);
    assert_eq!(
        font,
        FontState {
            family: Some("Georgia".into()),
            east_asian_family: None,
            east_asian_named: false,
            size: Some(18.0),
            color: Some(FontColor::Rgb(0xC0_0000)),
        },
        "pending state seeded at the caret"
    );
    let body = v.paragraph_text();
    let content = v.content_revision();
    v.session.doc.settings.protection = Some("readOnly".into());
    refused_page_setup_acts(&mut v, false, &[0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(v.paragraph_text(), body, "refusals edit nothing");
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    let (format_after, font_after, _) = v.toolbar_state();
    assert_eq!(format_after, format, "refusals keep pending B/I/U");
    assert_eq!(font_after, font, "refusals keep pending font state");
    v.session.doc.settings.protection = None;
    // The consumer: the next typed character takes
    // the pending format the refusals stood
    // through, at the caret before `Tail`.
    v.insert_text("X").unwrap();
    v.set_paragraph_selection_bytes(0, 1);
    assert_eq!(v.selected_text(), "X", "typed run sits before Tail");
    let (typed_format, typed_font, _) = v.toolbar_state();
    assert_eq!(typed_format, format, "typed run keeps pending B/I/U");
    assert_eq!(typed_font, font, "typed run keeps pending font state");
    v.set_paragraph_selection_bytes(1, 5);
    assert_eq!(v.selected_text(), "Tail");
    assert_eq!(v.font_state(), original, "existing text keeps its format");
}

#[test]
fn refused_page_setup_acts_keep_exact_distinguishable_geometry() {
    // Batch 88 (Dot PR #105 P3): the batch-87
    // oracle read back only the margin-preset
    // classification, orientation, column count,
    // approximate space, and separator once at the
    // end — a refusal shifting a margin a quarter
    // point, moving the gutter, or rewriting a
    // stored column width would have passed it.
    // Here the caret stands in a second section
    // whose geometry is distinguishable in every
    // field (fractional margins, a gutter, mirror
    // margins, custom stored widths), the first
    // section carries different geometry again,
    // and the whole `PageSetupState` plus every
    // section's raw geometry stand exact after
    // each refusal (the helper above). The
    // expected state is written out in full, so a
    // reader that consistently misreports a field
    // fails too, not only a refusal that moves
    // one. Every act value differs from the
    // standing setup and fits it, so each refusal
    // is the guard's, never a no-op or a fit
    // refusal in the bridge.
    let mut v = two_sections();
    let end = v.session.doc.sections()[0].0;
    let section = v.session.doc.section_mut(end);
    section.landscape = true;
    section.page_w = 792.0;
    section.page_h = 612.0;
    section.margin_top = 40.25;
    section.margin_bottom = 41.5;
    section.margin_left = 42.75;
    section.margin_right = 43.25;
    section.gutter = 6.25;
    section.columns.count = 2;
    section.columns.space = 19.25;
    section.columns.separator = true;
    section.columns.widths = vec![(150.25, 19.25), (200.5, 0.0)];
    let end = v.session.doc.sections()[1].0;
    let section = v.session.doc.section_mut(end);
    section.margin_top = 54.25;
    section.margin_bottom = 55.5;
    section.margin_left = 56.75;
    section.margin_right = 57.25;
    section.gutter = 12.5;
    section.columns.count = 3;
    section.columns.space = 24.5;
    section.columns.separator = false;
    section.columns.widths = vec![(120.25, 24.5), (130.5, 24.5), (140.75, 0.0)];
    v.session.doc.settings.mirror_margins = true;
    v.nav("caret.docEnd", false).unwrap();
    let expected = PageSetupState {
        page_w_pt: 612.0,
        page_h_pt: 792.0,
        landscape: false,
        margin_top_pt: 54.25,
        margin_bottom_pt: 55.5,
        margin_left_pt: 56.75,
        margin_right_pt: 57.25,
        gutter_pt: 12.5,
        mirror_margins: true,
        columns: 3,
        column_space_pt: 24.5,
        column_separator: false,
        columns_unequal: true,
        column_widths: vec![[120.25, 24.5], [130.5, 24.5], [140.75, 0.0]],
        columns_narrow_left: None,
        section_index: Some(1),
        section_count: 2,
        selected_sections: 1,
    };
    assert_eq!(
        v.page_setup_state(),
        expected,
        "the distinguishable geometry reads back exact"
    );
    let body = v.session.doc.plain_text(StoryRef::Body);
    let content = v.content_revision();
    let paint = v.paint_generation();
    let edits = v.edits_since_save();
    let dirty = v.dirty();
    let undo = v.can_undo();
    let redo = v.can_redo();
    v.session.doc.settings.protection = Some("readOnly".into());
    // Six acts reach the guard. The seventh,
    // column space, refuses in the bridge first
    // while stored widths stand (their gaps are
    // per column) — pinned as that bridge
    // refusal below, and as a guard refusal in
    // the equal-column fixture after it, so
    // neither wording is claimed for the other.
    refused_page_setup_acts(&mut v, false, &[0, 1, 2, 3, 4, 5]);
    let err = v.set_column_space(18.0).unwrap_err();
    assert!(
        err.contains("unequal columns keep their own gaps"),
        "stored widths refuse the space in the bridge: {err}"
    );
    assert_eq!(v.page_setup_state(), expected, "bridge refusal exact too");
    assert_eq!(v.session.doc.plain_text(StoryRef::Body), body);
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    assert_eq!(v.paint_generation(), paint, "refusals repaint nothing");
    assert_eq!(v.edits_since_save(), edits, "refusals save-count nothing");
    assert_eq!(v.dirty(), dirty, "refusals keep dirty");
    assert_eq!(v.can_undo(), undo, "refusals keep undo");
    assert_eq!(v.can_redo(), redo, "refusals keep redo");
    // The consumer: protection lifted, the
    // separator the guard refused lands on the
    // geometry that stood through the refusals,
    // stored widths and all — nothing else moves.
    v.session.doc.settings.protection = None;
    v.set_column_separator(true).unwrap();
    let mut landed = expected.clone();
    landed.column_separator = true;
    assert_eq!(
        v.page_setup_state(),
        landed,
        "the refused separator lands exact once allowed"
    );

    // Equal columns, distinguishable the same way:
    // now the column-space act reaches the guard
    // too, and all seven refusals keep the whole
    // state exact after each one.
    let mut v = two_sections();
    let end = v.session.doc.sections()[0].0;
    let section = v.session.doc.section_mut(end);
    section.margin_top = 44.5;
    section.margin_bottom = 45.25;
    section.margin_left = 46.75;
    section.margin_right = 47.5;
    section.gutter = 3.75;
    section.columns.count = 2;
    section.columns.space = 21.25;
    section.columns.separator = true;
    let end = v.session.doc.sections()[1].0;
    let section = v.session.doc.section_mut(end);
    section.margin_top = 50.5;
    section.margin_bottom = 51.25;
    section.margin_left = 52.75;
    section.margin_right = 53.5;
    section.gutter = 9.25;
    section.columns.count = 3;
    section.columns.space = 24.5;
    section.columns.separator = false;
    v.nav("caret.docEnd", false).unwrap();
    let expected = PageSetupState {
        page_w_pt: 612.0,
        page_h_pt: 792.0,
        landscape: false,
        margin_top_pt: 50.5,
        margin_bottom_pt: 51.25,
        margin_left_pt: 52.75,
        margin_right_pt: 53.5,
        gutter_pt: 9.25,
        mirror_margins: false,
        columns: 3,
        column_space_pt: 24.5,
        column_separator: false,
        columns_unequal: false,
        column_widths: vec![],
        columns_narrow_left: None,
        section_index: Some(1),
        section_count: 2,
        selected_sections: 1,
    };
    assert_eq!(
        v.page_setup_state(),
        expected,
        "the equal-column geometry reads back exact"
    );
    let content = v.content_revision();
    v.session.doc.settings.protection = Some("readOnly".into());
    refused_page_setup_acts(&mut v, false, &[0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(v.content_revision(), content, "refusals bump nothing");
    // The consumer: the refused space lands exact
    // once allowed, on the standing geometry.
    v.session.doc.settings.protection = None;
    v.set_column_space(18.0).unwrap();
    let mut landed = expected;
    landed.column_space_pt = 18.0;
    assert_eq!(
        v.page_setup_state(),
        landed,
        "the refused space lands exact once allowed"
    );
}
