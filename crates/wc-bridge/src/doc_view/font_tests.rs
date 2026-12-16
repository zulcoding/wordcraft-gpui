//! Batch 12 rich font tests: family / size / color through
//! the bridge API the GPUI toolbar uses, on real engine
//! documents — every mutation is an engine command
//! (`format.font`, `format.size`, `format.growFont`,
//! `format.shrinkFont`, `format.color`), never reimplemented
//! here, so pending caret format, mixed state, undo
//! grouping, the protected guard, and .docx round-trip are
//! the engine's own.

use super::style_list_tests::{fixture_view, nested_styles_xml, numbering_xml, read_only_settings};
use super::*;
use wordcraft_engine::doc::Document;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "font".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

/// Select byte range `start..end` of the caret paragraph.
fn select(v: &mut DocumentView, start: usize, end: usize) {
    v.set_paragraph_selection_bytes(start, end);
    assert_eq!(v.paragraph_selection_bytes(), (start, end));
}

#[test]
fn font_apply_selection_state_and_undo_redo() {
    let mut v = view("alpha beta");
    v.select_all().unwrap();
    let before = v.font_state();
    assert!(before.family.is_some(), "uniform family reported");
    assert!(before.size.is_some(), "uniform size reported");
    assert_eq!(before.color, Some(FontColor::Auto));

    v.set_font_family("Georgia").unwrap();
    v.set_font_size(18.0).unwrap();
    v.set_font_color(FontColor::Rgb(0xC0_0000)).unwrap();
    assert_eq!(
        v.font_state(),
        FontState {
            family: Some("Georgia".into()),
            size: Some(18.0),
            color: Some(FontColor::Rgb(0xC0_0000)),
        }
    );
    assert_eq!(v.selected_text(), "alpha beta", "selection survives");
    assert!(v.dirty() && v.can_undo() && !v.can_redo());

    // Each toolbar action is its own undo step, in reverse.
    v.undo().unwrap();
    assert_eq!(v.font_state().color, Some(FontColor::Auto));
    assert_eq!(v.font_state().size, Some(18.0), "size step untouched");
    v.undo().unwrap();
    assert_eq!(v.font_state().size, before.size);
    assert_eq!(v.font_state().family.as_deref(), Some("Georgia"));
    v.undo().unwrap();
    assert_eq!(v.font_state(), before, "all three steps undone");
    assert!(!v.can_undo() && v.can_redo());

    v.redo().unwrap();
    v.redo().unwrap();
    v.redo().unwrap();
    assert_eq!(
        v.font_state(),
        FontState {
            family: Some("Georgia".into()),
            size: Some(18.0),
            color: Some(FontColor::Rgb(0xC0_0000)),
        },
        "redo reapplies family, size, and color"
    );

    // Auto is an explicit choice back, not a missing value.
    v.set_font_color(FontColor::Auto).unwrap();
    assert_eq!(v.font_state().color, Some(FontColor::Auto));
    v.undo().unwrap();
    assert_eq!(v.font_state().color, Some(FontColor::Rgb(0xC0_0000)));
}

#[test]
fn font_mixed_selection_reports_none_per_field() {
    let mut v = view("alpha beta");
    select(&mut v, 0, 5);
    v.set_font_family("Georgia").unwrap();
    v.set_font_size(20.0).unwrap();
    v.set_font_color(FontColor::Rgb(0x00_00FF)).unwrap();

    // Whole line: every field differs across the two words,
    // so every field is mixed — never the first run's value.
    v.select_all().unwrap();
    assert_eq!(v.font_state(), FontState::default(), "all mixed");

    // Unifying one field leaves the others honestly mixed.
    v.set_font_size(14.0).unwrap();
    let st = v.font_state();
    assert_eq!(st.size, Some(14.0));
    assert_eq!(st.family, None, "family still mixed");
    assert_eq!(st.color, None, "color still mixed");

    // The stepper moves a uniform size along FONT_SIZES.
    v.grow_font().unwrap();
    assert_eq!(v.font_state().size, Some(16.0));
    v.shrink_font().unwrap();
    assert_eq!(v.font_state().size, Some(14.0));
    v.undo().unwrap();
    assert_eq!(v.font_state().size, Some(16.0), "undo the shrink");
}

#[test]
fn font_stepper_mixed_sizes_step_per_run() {
    let mut v = view("alpha beta");
    select(&mut v, 0, 5);
    v.set_font_size(10.0).unwrap();
    select(&mut v, 6, 10);
    v.set_font_size(20.0).unwrap();

    // Grow on the mixed selection: 10 -> 10.5 and 20 -> 22,
    // each run from its own size, not flattened to one.
    v.select_all().unwrap();
    assert_eq!(v.font_state().size, None, "mixed before grow");
    v.grow_font().unwrap();
    select(&mut v, 0, 5);
    assert_eq!(v.font_state().size, Some(10.5));
    select(&mut v, 6, 10);
    assert_eq!(v.font_state().size, Some(22.0));

    v.select_all().unwrap();
    v.shrink_font().unwrap();
    select(&mut v, 0, 5);
    assert_eq!(v.font_state().size, Some(10.0), "shrink reverses grow");
    select(&mut v, 6, 10);
    assert_eq!(v.font_state().size, Some(20.0));
}

#[test]
fn font_pending_caret_format_inherited_by_typing() {
    let mut v = view("plain");
    let original = v.font_state();
    assert!(!v.has_selection(), "collapsed caret at start");

    // Pending format: no text changes yet, toolbar state
    // already shows what typing will produce.
    v.set_font_family("Georgia").unwrap();
    v.set_font_size(24.0).unwrap();
    v.set_font_color(FontColor::Rgb(0x00_70C0)).unwrap();
    assert_eq!(v.paragraph_text(), "plain", "pending edits no text");
    assert_eq!(
        v.font_state(),
        FontState {
            family: Some("Georgia".into()),
            size: Some(24.0),
            color: Some(FontColor::Rgb(0x00_70C0)),
        },
        "pending state at collapsed caret"
    );

    v.insert_text("X").unwrap();
    assert_eq!(v.paragraph_text(), "Xplain");
    select(&mut v, 0, 1);
    assert_eq!(
        v.font_state(),
        FontState {
            family: Some("Georgia".into()),
            size: Some(24.0),
            color: Some(FontColor::Rgb(0x00_70C0)),
        },
        "typed text inherits pending format"
    );
    // The pre-existing text keeps its own format.
    select(&mut v, 1, 6);
    assert_eq!(v.font_state(), original);

    // Empty paragraph: pending size shows on the mark and
    // the first typed text takes it.
    v.nav("caret.docEnd", false).unwrap();
    v.new_paragraph().unwrap();
    v.set_font_size(28.0).unwrap();
    assert_eq!(v.font_state().size, Some(28.0));
    v.insert_text("Big").unwrap();
    select(&mut v, 0, 3);
    assert_eq!(v.font_state().size, Some(28.0));
}

#[test]
fn font_invalid_inputs_refuse_without_mutation() {
    let mut v = view("alpha beta");
    v.select_all().unwrap();
    let before = v.font_state();
    let rev = v.revision();

    for size in [0.0, -4.0, f32::NAN, f32::INFINITY, 1639.0] {
        assert!(v.set_font_size(size).is_err(), "size {size} refused");
    }
    for family in ["", "   ", &"x".repeat(129)] {
        assert!(v.set_font_family(family).is_err(), "family refused");
    }
    assert!(v.set_font_color(FontColor::Rgb(0x100_0000)).is_err());

    assert_eq!(v.revision(), rev, "no revision bump on refusal");
    assert!(!v.dirty(), "refusals do not dirty");
    assert!(!v.can_undo(), "refusals record no undo step");
    assert_eq!(v.font_state(), before, "state unchanged");
    assert_eq!(v.selected_text(), "alpha beta");
}

#[test]
fn font_families_document_first_then_available_unique() {
    use std::sync::Arc;
    use wordcraft_engine::doc::{Block, CharProps, Paragraph, PartKind};

    let mut doc = Document::from_text("alpha beta");
    // A shown header's family is a document font; an
    // unreferenced (hidden) header part's is not.
    let para = |text: &str, family: &str| {
        vec![Arc::new(Block::Para(Paragraph::with_text(
            text,
            CharProps {
                font: Some(family.into()),
                ..Default::default()
            },
        )))]
    };
    let shown = doc.add_part(PartKind::Header, para("head", "ShownHeaderFont"));
    doc.last_section.headers.default = Some(shown);
    doc.add_part(PartKind::Header, para("hidden", "HiddenHeaderFont"));
    let mut v = DocumentView::from_session(Session::new(doc), "families".into());
    v.nav("caret.docStart", false).unwrap();
    select(&mut v, 0, 5);
    v.set_font_family("Georgia").unwrap();

    let rev = v.revision();
    let families = v.font_families();
    assert!(
        families.document.iter().any(|f| f == "Georgia"),
        "applied family listed: {:?}",
        families.document
    );
    assert!(
        families.document.iter().any(|f| f == "ShownHeaderFont"),
        "shown header family listed: {:?}",
        families.document
    );
    assert!(
        !families.document.iter().any(|f| f == "HiddenHeaderFont"),
        "hidden part family not a document font: {:?}",
        families.document
    );
    assert!(
        !families.available.is_empty(),
        "engine lists available families"
    );
    // No family appears twice across both sections.
    let mut seen: Vec<String> = Vec::new();
    for family in families.document.iter().chain(&families.available) {
        let key = family.to_lowercase();
        assert!(!seen.contains(&key), "duplicate family {family}");
        seen.push(key);
    }
    // Listing is read-only.
    assert_eq!(v.revision(), rev, "listing bumps no revision");
    assert!(v.can_undo(), "only the Georgia edit is undoable");
    v.undo().unwrap();
    assert!(!v.can_undo(), "listing recorded no undo step");
}

#[test]
fn font_protected_guard_refuses_and_editable_region_works() {
    // Paragraph 1 is inside the editable exception; the
    // rest is protected (same fixture shape as batch 10).
    let mut v = fixture_view(
        r#"<w:p><w:permStart w:id="1" w:edGrp="everyone"/><w:r><w:t>editable plain</w:t></w:r></w:p><w:p><w:permEnd w:id="1"/><w:r><w:t>protected plain</w:t></w:r></w:p>"#,
        &nested_styles_xml(0),
        &numbering_xml(&["decimal"; 9]),
        Some(&read_only_settings()),
    );
    assert_eq!(
        v.session.doc.settings.protection.as_deref(),
        Some("readOnly"),
        "fixture protection imported"
    );

    // Mixed selection spanning the protected paragraph:
    // every font action refuses with no mutation at all.
    v.select_all().unwrap();
    let before = v.font_state();
    let rev = v.revision();
    assert!(v.set_font_family("Georgia").is_err());
    assert!(v.set_font_size(20.0).is_err());
    assert!(v.set_font_color(FontColor::Rgb(0xFF_0000)).is_err());
    assert!(v.grow_font().is_err());
    assert!(v.shrink_font().is_err());
    assert_eq!(v.revision(), rev, "refused font edits bump nothing");
    assert!(!v.dirty() && !v.can_undo());
    assert_eq!(v.font_state(), before, "protected state unchanged");

    // Inside the editable exception the same actions work,
    // and the protected paragraph keeps its format.
    v.nav("caret.docStart", false).unwrap();
    select(&mut v, 0, 8);
    v.set_font_color(FontColor::Rgb(0xC0_0000)).unwrap();
    v.set_font_size(16.0).unwrap();
    assert_eq!(v.font_state().color, Some(FontColor::Rgb(0xC0_0000)));
    assert_eq!(v.font_state().size, Some(16.0));
    v.nav("caret.paraDown", false).unwrap();
    select(&mut v, 0, 9);
    assert_eq!(
        v.font_state().color,
        Some(FontColor::Auto),
        "protected paragraph untouched by editable-region edit"
    );
    // One undo per action, both inside the exception.
    v.undo().unwrap();
    v.undo().unwrap();
    assert!(!v.can_undo());
}

#[test]
fn font_save_reopen_round_trip() {
    let dir = std::env::temp_dir().join(format!("wc-font-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("font.docx");

    let mut v = view("alpha beta");
    select(&mut v, 0, 5);
    v.set_font_family("Georgia").unwrap();
    v.set_font_size(18.0).unwrap();
    v.set_font_color(FontColor::Rgb(0xC0_0000)).unwrap();
    v.save_to(&target).unwrap();
    assert!(!v.dirty());

    let mut reopened = DocumentView::open_path(&target).unwrap();
    reopened.nav("caret.docStart", false).unwrap();
    select(&mut reopened, 0, 5);
    assert_eq!(
        reopened.font_state(),
        FontState {
            family: Some("Georgia".into()),
            size: Some(18.0),
            color: Some(FontColor::Rgb(0xC0_0000)),
        },
        "family/size/color survive save/reopen"
    );
    // The unformatted word still differs: mixed overall.
    reopened.select_all().unwrap();
    assert_eq!(reopened.font_state(), FontState::default());
    std::fs::remove_dir_all(&dir).ok();
}
