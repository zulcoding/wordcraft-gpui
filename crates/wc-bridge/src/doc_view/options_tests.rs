//! Batch 44 tests: proofing / editing
//! Options panel engine (engine
//! `file.options`) through the bridge API
//! the shell uses. Read honesty (every
//! toggle as it stands, reading never
//! mutating, a protected document still
//! listing), toggle honesty (exactly one
//! toggle flips, the whole preferences
//! record beside it stands, no document
//! edit, no undo step, no dirty flag, the
//! content revision unmoved), protected
//! behaviour pinned as the engine
//! classifies it (the command is pure:
//! the options are the user's session
//! preferences, not the document's), and
//! live effect — each toggle actually
//! changes what the layout proofs or what
//! typing does, so no dead toggle stands
//! in the panel — are all pinned here.

use super::*;
use crate::page_scene::LineStroke;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b44".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

/// Proofing squiggles on page 0: spelling
/// waves and grammar double strokes.
fn squiggles(v: &mut DocumentView) -> usize {
    v.scene(0)
        .expect("scene")
        .lines()
        .filter(|l| matches!(l.stroke, LineStroke::Wave | LineStroke::Double))
        .count()
}

#[test]
fn state_reads_defaults_without_mutating() {
    let v = view("Body text");
    let revision = v.content_revision();
    let state = v.options_state().unwrap();
    assert_eq!(state.options.len(), 8);
    // The engine's defaults: proofing on,
    // grammar marked, the three skips on,
    // typing replaces, overtype and its
    // Insert key off.
    for toggle in [
        OptionsToggle::CheckSpelling,
        OptionsToggle::MarkGrammar,
        OptionsToggle::IgnoreUppercase,
        OptionsToggle::IgnoreNumbers,
        OptionsToggle::IgnoreInternet,
        OptionsToggle::TypingReplacesSelection,
    ] {
        assert!(state.is_on(toggle), "{toggle:?} on by default");
    }
    for toggle in [OptionsToggle::Overtype, OptionsToggle::InsertKeyOvertype] {
        assert!(!state.is_on(toggle), "{toggle:?} off by default");
    }
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");
}

#[test]
fn each_toggle_flips_alone_and_edits_no_document() {
    let mut v = view("Body text");
    let revision = v.content_revision();
    for toggle in OptionsToggle::ALL {
        let before = v.options_state().unwrap();
        let record_before = v.preferences_snapshot();
        let want = !before.is_on(toggle);
        assert_eq!(v.set_options_toggle(toggle, want).unwrap(), want);
        let after = v.options_state().unwrap();
        for standing in OptionsToggle::ALL {
            assert_eq!(
                after.is_on(standing),
                if standing == toggle {
                    want
                } else {
                    before.is_on(standing)
                },
                "{toggle:?} moved {standing:?} beside it"
            );
        }
        // The record a save writes moved in
        // exactly the intended field.
        let record_after = v.preferences_snapshot();
        assert_ne!(
            record_after, record_before,
            "{toggle:?} stands in the record"
        );
        // And back, so the next toggle starts
        // from the defaults again.
        assert_eq!(v.set_options_toggle(toggle, !want).unwrap(), !want);
        assert_eq!(v.preferences_snapshot(), record_before);
    }
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");
}

#[test]
fn protected_document_lists_and_options_still_change() {
    // Pinned as the engine classifies it:
    // the command is pure (`mutates:
    // false`), the protection guard guards
    // document edits, and the options are
    // the user's session preferences — not
    // the document's — so a read-only
    // document neither hides them nor bars
    // changing them. The document itself
    // stands untouched throughout.
    let mut v = view("Body text");
    v.session.doc.settings.protection = Some("readOnly".into());
    let state = v.options_state().unwrap();
    assert!(state.is_on(OptionsToggle::CheckSpelling));
    let revision = v.content_revision();
    assert!(
        !v.set_options_toggle(OptionsToggle::CheckSpelling, false)
            .unwrap()
    );
    assert!(v.set_options_toggle(OptionsToggle::Overtype, true).unwrap());
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");
}

#[test]
fn check_spelling_and_grammar_marking_take_effect_live() {
    // A misspelling squiggles while check
    // spelling stands on and stops when it
    // goes off — through the panel's act,
    // not the toolbar's.
    let mut v = view("The quik brown fox jumps over the lazy dog.");
    assert!(squiggles(&mut v) >= 1, "quik is flagged");
    v.set_options_toggle(OptionsToggle::CheckSpelling, false)
        .unwrap();
    assert_eq!(squiggles(&mut v), 0, "no squiggles while off");
    assert!(!v.spellcheck_enabled(), "the live flag followed");
    v.set_options_toggle(OptionsToggle::CheckSpelling, true)
        .unwrap();
    assert!(squiggles(&mut v) >= 1, "quik flagged again");

    // A lower-case sentence start is a
    // grammar mark while grammar marking
    // stands on, and no mark with it off —
    // spelling of the same words is clean
    // either way.
    let mut v = view("the quick brown fox jumps over the lazy dog.");
    assert!(squiggles(&mut v) >= 1, "the sentence start is marked");
    v.set_options_toggle(OptionsToggle::MarkGrammar, false)
        .unwrap();
    assert_eq!(squiggles(&mut v), 0, "grammar unmarked while off");
    v.set_options_toggle(OptionsToggle::MarkGrammar, true)
        .unwrap();
    assert!(squiggles(&mut v) >= 1, "marked again");
}

#[test]
fn spelling_skips_take_effect_live() {
    // Each skip on (the default) leaves its
    // word unflagged; off, the same word
    // squiggles. One document per skip, so
    // no other word can carry the count.
    for (toggle, text) in [
        (OptionsToggle::IgnoreUppercase, "The ZZQXJ stands here."),
        (OptionsToggle::IgnoreNumbers, "The zzqx123 stands here."),
        (
            OptionsToggle::IgnoreInternet,
            "Write to zxq@mail.example.com today.",
        ),
    ] {
        let mut v = view(text);
        assert_eq!(squiggles(&mut v), 0, "{toggle:?} skips while on: {text}");
        v.set_options_toggle(toggle, false).unwrap();
        assert!(squiggles(&mut v) >= 1, "{toggle:?} flags while off: {text}");
        v.set_options_toggle(toggle, true).unwrap();
        assert_eq!(squiggles(&mut v), 0, "{toggle:?} skips again: {text}");
    }
}

#[test]
fn typing_options_take_effect_live() {
    // Typing replaces the selection while
    // the option stands on (the default).
    let mut v = view("Hello world");
    let start = body_text(&v).find("world").unwrap();
    v.set_paragraph_selection_bytes(start, start + "world".len());
    v.insert_text("there").unwrap();
    assert_eq!(body_text(&v).trim(), "Hello there");

    // Off, the typed text goes in front of
    // the selection and leaves it standing.
    let mut v = view("Hello world");
    v.set_options_toggle(OptionsToggle::TypingReplacesSelection, false)
        .unwrap();
    let start = body_text(&v).find("world").unwrap();
    v.set_paragraph_selection_bytes(start, start + "world".len());
    v.insert_text("there ").unwrap();
    assert_eq!(body_text(&v).trim(), "Hello there world");

    // Overtype: typed characters replace
    // the ones after the caret.
    let mut v = view("Hello world");
    v.set_options_toggle(OptionsToggle::Overtype, true).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("Jello").unwrap();
    assert_eq!(body_text(&v).trim(), "Jello world");

    // The Insert key switches overtype
    // only while its preference stands on.
    let mut v = view("Hello world");
    assert_eq!(v.toggle_overtype_insert_key().unwrap(), None);
    assert!(!v.options_state().unwrap().is_on(OptionsToggle::Overtype));
    v.set_options_toggle(OptionsToggle::InsertKeyOvertype, true)
        .unwrap();
    assert_eq!(v.toggle_overtype_insert_key().unwrap(), Some(true));
    assert!(v.options_state().unwrap().is_on(OptionsToggle::Overtype));
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("Jello").unwrap();
    assert_eq!(body_text(&v).trim(), "Jello world");
    assert_eq!(v.toggle_overtype_insert_key().unwrap(), Some(false));
    assert!(!v.options_state().unwrap().is_on(OptionsToggle::Overtype));
}

/// Glyphs and raster slots painted on
/// page 0 — what the marks add to.
fn painted(v: &mut DocumentView) -> usize {
    let scene = v.scene(0).expect("scene");
    scene
        .glyph_runs()
        .map(|run| run.glyphs.len())
        .sum::<usize>()
        + scene.raster_slots().count()
}

#[test]
fn view_and_regional_state_reads_defaults_without_mutating() {
    let v = view("Body text");
    let revision = v.content_revision();
    let state = v.options_state().unwrap();
    assert_eq!(state.paper, PaperChoice::Document);
    assert_eq!(state.smoothing, SmoothingChoice::System);
    for mark in MarkToggle::ALL {
        assert!(!state.mark_on(mark), "{mark:?} off by default");
    }
    // No choice standing: units follow the
    // region, the region follows the
    // system (en-US in the engine default).
    assert_eq!(state.units, None);
    assert_eq!(state.region, None);
    assert_eq!(state.effective_unit, MeasurementUnit::Inches);
    assert_eq!(state.effective_region, "en-US");
    assert_eq!(state.region_paper, "Letter");
    assert_eq!(state.decimal, '.');
    assert_eq!(v.paper_rgb(), 0xffffff);
    assert_eq!(v.text_smoothing(), SmoothingChoice::System);
    assert_eq!(v.length_format().format(72.0), "1\"");
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
}

#[test]
fn each_view_and_regional_choice_moves_alone_and_edits_no_document() {
    let mut v = view("Body text");
    let revision = v.content_revision();
    let record_before = v.preferences_snapshot();

    assert_eq!(
        v.set_paper_choice(PaperChoice::Cream).unwrap(),
        PaperChoice::Cream
    );
    assert_eq!(v.paper_rgb(), 0xfaf0dc);
    assert_eq!(
        v.set_smoothing_choice(SmoothingChoice::Subpixel).unwrap(),
        SmoothingChoice::Subpixel
    );
    assert_eq!(v.text_smoothing(), SmoothingChoice::Subpixel);
    for mark in MarkToggle::ALL {
        assert!(v.set_mark_toggle(mark, true).unwrap());
        assert!(v.options_state().unwrap().mark_on(mark));
    }
    assert_eq!(
        v.set_measurement_units(Some(MeasurementUnit::Centimeters))
            .unwrap(),
        Some(MeasurementUnit::Centimeters)
    );
    assert_eq!(
        v.set_region(Some("id-ID")).unwrap().as_deref(),
        Some("id-ID")
    );
    let state = v.options_state().unwrap();
    assert_eq!(state.effective_unit, MeasurementUnit::Centimeters);
    assert_eq!(state.effective_region, "id-ID");
    assert_eq!(state.region_paper, "A4");
    assert_eq!(state.decimal, ',');
    assert_eq!(v.length_format().format(72.0), "2,54 cm");
    // The proofing / editing toggles never
    // moved beside the choices.
    assert!(state.is_on(OptionsToggle::CheckSpelling));
    assert!(!state.is_on(OptionsToggle::Overtype));

    // And back: every choice returns, and
    // the record stands exactly as it did.
    v.set_paper_choice(PaperChoice::Document).unwrap();
    v.set_smoothing_choice(SmoothingChoice::System).unwrap();
    for mark in MarkToggle::ALL {
        assert!(!v.set_mark_toggle(mark, false).unwrap());
    }
    assert_eq!(v.set_measurement_units(None).unwrap(), None);
    assert_eq!(v.set_region(None).unwrap(), None);
    assert_eq!(v.preferences_snapshot(), record_before);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");
}

#[test]
fn region_decides_follow_units_and_decimal() {
    let mut v = view("Body text");
    // Following the region: Indonesia
    // measures in centimetres and writes
    // a decimal comma.
    v.set_region(Some("id-ID")).unwrap();
    let state = v.options_state().unwrap();
    assert_eq!(state.units, None);
    assert_eq!(state.effective_unit, MeasurementUnit::Centimeters);
    assert_eq!(v.length_format().format(72.0), "2,54 cm");
    assert_eq!(v.length_format().parse("2,54"), Some(72.0));
    assert_eq!(v.length_format().parse("1\""), Some(72.0));
    assert_eq!(v.length_format().parse("nonsense"), None);
    // A unit choice stands over the region;
    // the decimal still follows it.
    v.set_measurement_units(Some(MeasurementUnit::Inches))
        .unwrap();
    assert_eq!(v.length_format().format(36.0), "0,5\"");
    // Following the system again restores
    // the system region's conventions; the
    // unit choice stands.
    v.set_region(None).unwrap();
    let state = v.options_state().unwrap();
    assert_eq!(state.effective_region, "en-US");
    assert_eq!(state.decimal, '.');
    assert_eq!(state.units, Some(MeasurementUnit::Inches));
    // A tag naming no region refuses before
    // anything changes.
    let before = v.options_state().unwrap();
    assert!(v.set_region(Some("not a region!")).is_err());
    assert!(v.set_region(Some("")).is_err());
    assert_eq!(v.options_state().unwrap(), before);
}

#[test]
fn formatting_marks_paint_live() {
    // Spaces and paragraph marks join the
    // painted page while they stand on and
    // leave it when they go off.
    let mut v = view("One two three");
    let plain = painted(&mut v);
    v.set_mark_toggle(MarkToggle::Spaces, true).unwrap();
    v.set_mark_toggle(MarkToggle::Paragraphs, true).unwrap();
    assert!(painted(&mut v) > plain, "space and paragraph marks painted");
    v.set_mark_toggle(MarkToggle::Spaces, false).unwrap();
    v.set_mark_toggle(MarkToggle::Paragraphs, false).unwrap();
    assert_eq!(painted(&mut v), plain, "marks cleared again");

    // Hidden text leaves the layout while
    // its mark stands off and joins it
    // while on.
    let mut v = view("Shown secret shown");
    let start = body_text(&v).find("secret").unwrap();
    v.set_paragraph_selection_bytes(start, start + "secret".len());
    v.run("format.hidden", serde_json::json!({ "value": true }))
        .unwrap();
    v.nav("caret.docStart", false).unwrap();
    let without_hidden = painted(&mut v);
    v.set_mark_toggle(MarkToggle::Hidden, true).unwrap();
    assert!(
        painted(&mut v) > without_hidden,
        "hidden text painted while its mark stands on"
    );
    v.set_mark_toggle(MarkToggle::Hidden, false).unwrap();
    assert_eq!(painted(&mut v), without_hidden);
}

#[test]
fn protected_document_lists_and_view_choices_still_change() {
    // Pinned as the engine classifies the
    // commands: pure, the user's session
    // preferences, not the document's.
    let mut v = view("Body text");
    v.session.doc.settings.protection = Some("readOnly".into());
    let revision = v.content_revision();
    assert_eq!(
        v.set_paper_choice(PaperChoice::Green).unwrap(),
        PaperChoice::Green
    );
    assert!(v.set_mark_toggle(MarkToggle::Spaces, true).unwrap());
    assert_eq!(
        v.set_measurement_units(Some(MeasurementUnit::Points))
            .unwrap(),
        Some(MeasurementUnit::Points)
    );
    assert_eq!(
        v.set_region(Some("de-DE")).unwrap().as_deref(),
        Some("de-DE")
    );
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");
}

#[test]
fn restored_record_stands_in_view_and_regional_state() {
    // A saved record restored whole (batch
    // 42) stands in the state the panel
    // reads, paper and smoothing included,
    // and the live Read Mode colour follows
    // it even though no Read Mode paints
    // here yet.
    let mut source = view("Body text");
    source.set_paper_choice(PaperChoice::Gray).unwrap();
    source
        .set_smoothing_choice(SmoothingChoice::Grayscale)
        .unwrap();
    source.set_mark_toggle(MarkToggle::Tabs, true).unwrap();
    source.set_region(Some("fr-FR")).unwrap();
    let mut record = source.preferences_snapshot();
    record.read_page_color = wordcraft_engine::cmd::view::ReadPageColor::Sepia;

    let mut v = view("Other text");
    v.restore_preferences(record);
    let state = v.options_state().unwrap();
    assert_eq!(state.paper, PaperChoice::Gray);
    assert_eq!(state.smoothing, SmoothingChoice::Grayscale);
    assert!(state.mark_on(MarkToggle::Tabs));
    assert_eq!(state.region.as_deref(), Some("fr-FR"));
    assert_eq!(state.effective_unit, MeasurementUnit::Centimeters);
    assert_eq!(
        v.session.view.read_page_color,
        wordcraft_engine::cmd::view::ReadPageColor::Sepia
    );
    assert!(!v.dirty());
}
