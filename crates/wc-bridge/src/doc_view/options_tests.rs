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
fn show_hide_marks_paints_all_and_edits_nothing() {
    // Batch 415: Show/Hide ¶ (engine
    // `view.marks`) over the always-show
    // preferences, which stand off here:
    // every mark paints while it stands on
    // and leaves when it goes off, and the
    // document itself never moves.
    let mut v = view("One two three");
    let plain = painted(&mut v);
    let revision = v.content_revision();
    let paint = v.paint_generation();
    assert!(!v.formatting_marks(), "marks stand off");
    assert!(v.set_formatting_marks(true).unwrap());
    assert!(v.formatting_marks(), "marks stand on");
    assert!(painted(&mut v) > plain, "all marks painted");
    assert_eq!(v.content_revision(), revision, "no content revision");
    assert!(!v.dirty(), "no dirty flag");
    assert!(!v.can_undo(), "no undo step");
    assert!(v.paint_generation() > paint, "paint moved");
    // Setting the standing value is a no-op:
    // no generation bump, scenes stand.
    let paint = v.paint_generation();
    assert!(v.set_formatting_marks(true).unwrap());
    assert_eq!(v.paint_generation(), paint, "no-op bumps nothing");
    assert!(!v.set_formatting_marks(false).unwrap());
    assert_eq!(painted(&mut v), plain, "marks cleared again");
    assert_eq!(v.content_revision(), revision);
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

// --- Batch 46: Track Changes Options ---

/// Fills, lines, and glyphs painted on
/// page 0 — what the tracking options
/// add to and clear from.
fn tracking_painted(v: &mut DocumentView) -> (usize, usize, usize) {
    let scene = v.scene(0).expect("scene");
    let fills = scene
        .ops
        .iter()
        .filter(|op| matches!(op.kind, crate::page_scene::OpKind::Fill(_)))
        .count();
    let lines = scene.lines().count();
    let glyphs = scene.glyph_runs().map(|run| run.glyphs.len()).sum();
    (fills, lines, glyphs)
}

/// A document carrying one tracked
/// insertion and one tracked deletion.
fn tracked_view() -> DocumentView {
    let mut v = view("Alpha beta gamma.");
    v.set_track_changes(true).unwrap();
    v.set_paragraph_selection_bytes(6, 6);
    v.insert_text("new ").unwrap();
    v.set_paragraph_selection_bytes(10, 14);
    v.delete_forward().unwrap();
    v.nav("caret.docStart", false).unwrap();
    v
}

#[test]
fn tracking_state_reads_defaults_without_mutating() {
    let v = view("Body text");
    let revision = v.content_revision();
    let state = v.options_state().unwrap();
    assert_eq!(state.tracking.len(), 4);
    for toggle in TrackingToggle::ALL {
        assert!(state.tracking_on(toggle), "{toggle:?} on by default");
    }
    assert_eq!(state.insert_mark, InsertMarkChoice::Underline);
    assert_eq!(state.delete_mark, DeleteMarkChoice::Strikethrough);
    assert_eq!(state.changed_lines, ChangedLinesChoice::Outside);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
}

#[test]
fn each_tracking_choice_moves_alone_and_edits_no_document() {
    let mut v = view("Body text");
    let revision = v.content_revision();
    let record_before = v.preferences_snapshot();
    for toggle in TrackingToggle::ALL {
        let paint = v.paint_generation();
        assert!(!v.set_tracking_toggle(toggle, false).unwrap());
        assert!(v.paint_generation() > paint, "{toggle:?} bumps paint");
        let state = v.options_state().unwrap();
        for standing in TrackingToggle::ALL {
            assert_eq!(
                state.tracking_on(standing),
                standing != toggle,
                "{toggle:?} moved {standing:?} beside it"
            );
        }
        assert!(v.set_tracking_toggle(toggle, true).unwrap());
        assert_eq!(v.preferences_snapshot(), record_before);
    }
    for choice in InsertMarkChoice::ALL {
        assert_eq!(v.set_insert_mark(choice).unwrap(), choice);
        assert_eq!(v.options_state().unwrap().insert_mark, choice);
    }
    v.set_insert_mark(InsertMarkChoice::Underline).unwrap();
    for choice in DeleteMarkChoice::ALL {
        assert_eq!(v.set_delete_mark(choice).unwrap(), choice);
        assert_eq!(v.options_state().unwrap().delete_mark, choice);
    }
    v.set_delete_mark(DeleteMarkChoice::Strikethrough).unwrap();
    for choice in ChangedLinesChoice::ALL {
        assert_eq!(v.set_changed_lines(choice).unwrap(), choice);
        assert_eq!(v.options_state().unwrap().changed_lines, choice);
    }
    v.set_changed_lines(ChangedLinesChoice::Outside).unwrap();
    // Every choice returned: the record
    // stands exactly as it did, and no
    // document edit, undo step, or dirty
    // flag stands beside the acts.
    assert_eq!(v.preferences_snapshot(), record_before);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");
}

#[test]
fn protected_document_lists_and_tracking_choices_still_change() {
    // Pinned as the engine classifies it:
    // the command is pure and the options
    // are the user's — the document's own
    // track-moves setting is never sent,
    // so protection bars none of this and
    // the document stands untouched.
    let mut v = view("Body text");
    v.session.doc.settings.protection = Some("readOnly".into());
    let revision = v.content_revision();
    assert!(
        !v.set_tracking_toggle(TrackingToggle::Comments, false)
            .unwrap()
    );
    assert_eq!(
        v.set_insert_mark(InsertMarkChoice::Bold).unwrap(),
        InsertMarkChoice::Bold
    );
    assert_eq!(
        v.set_delete_mark(DeleteMarkChoice::Hidden).unwrap(),
        DeleteMarkChoice::Hidden
    );
    assert_eq!(
        v.set_changed_lines(ChangedLinesChoice::None).unwrap(),
        ChangedLinesChoice::None
    );
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");
}

#[test]
fn tracking_marks_paint_and_clear_live() {
    // Insertions underline and deletions
    // strike through while insertions and
    // deletions stand shown; off, the
    // marks clear and the deleted text
    // leaves the layout with them.
    let mut v = tracked_view();
    let (fills, lines, glyphs) = tracking_painted(&mut v);
    assert!(lines >= 2, "insert underline + delete strike: {lines}");
    v.set_tracking_toggle(TrackingToggle::InsertionsDeletions, false)
        .unwrap();
    let (fills_off, lines_off, glyphs_off) = tracking_painted(&mut v);
    assert!(lines_off < lines, "marks cleared while off");
    assert!(glyphs_off < glyphs, "deleted text left the layout");
    assert!(fills_off <= fills, "changed bar cleared with them");
    v.set_tracking_toggle(TrackingToggle::InsertionsDeletions, true)
        .unwrap();
    assert_eq!(tracking_painted(&mut v), (fills, lines, glyphs));

    // The insert mark itself: None draws
    // no underline, Underline restores it.
    v.set_insert_mark(InsertMarkChoice::None).unwrap();
    assert!(
        tracking_painted(&mut v).1 < lines,
        "no insert underline while the mark is None"
    );
    v.set_insert_mark(InsertMarkChoice::Underline).unwrap();
    assert_eq!(tracking_painted(&mut v).1, lines);

    // The delete mark Hidden takes the
    // deleted text out of the layout;
    // Strikethrough brings it back marked.
    v.set_delete_mark(DeleteMarkChoice::Hidden).unwrap();
    assert!(
        tracking_painted(&mut v).2 < glyphs,
        "hidden deletions leave the layout"
    );
    v.set_delete_mark(DeleteMarkChoice::Strikethrough).unwrap();
    assert_eq!(tracking_painted(&mut v), (fills, lines, glyphs));

    // The changed-lines bar: None clears
    // the bar line, Outside restores it.
    v.set_changed_lines(ChangedLinesChoice::None).unwrap();
    assert!(
        tracking_painted(&mut v).1 < lines,
        "no changed-lines bar while None"
    );
    v.set_changed_lines(ChangedLinesChoice::Outside).unwrap();
    assert_eq!(tracking_painted(&mut v), (fills, lines, glyphs));
}

#[test]
fn comments_and_formatting_toggles_paint_live() {
    // A comment's background fill stands
    // while Comments stands on and clears
    // while off; the comment itself stays.
    let mut v = view("Alpha beta gamma.");
    v.set_paragraph_selection_bytes(6, 10);
    v.add_comment("A note").unwrap();
    v.nav("caret.docStart", false).unwrap();
    let fills = tracking_painted(&mut v).0;
    v.set_tracking_toggle(TrackingToggle::Comments, false)
        .unwrap();
    assert!(
        tracking_painted(&mut v).0 < fills,
        "comment background cleared while off"
    );
    assert_eq!(v.comments().unwrap().len(), 1, "the comment itself stands");
    v.set_tracking_toggle(TrackingToggle::Comments, true)
        .unwrap();
    assert_eq!(tracking_painted(&mut v).0, fills);

    // A formatting revision alone draws
    // its changed line while Formatting
    // stands on and none while off.
    let mut v = view("Alpha beta gamma.");
    v.set_track_changes(true).unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    v.toggle_bold().unwrap();
    v.nav("caret.docStart", false).unwrap();
    let lines = tracking_painted(&mut v).1;
    v.set_tracking_toggle(TrackingToggle::Formatting, false)
        .unwrap();
    assert!(
        tracking_painted(&mut v).1 < lines,
        "formatting changed line cleared while off"
    );
    v.set_tracking_toggle(TrackingToggle::Formatting, true)
        .unwrap();
    assert_eq!(tracking_painted(&mut v).1, lines);
}

#[test]
fn track_formatting_decides_whether_formatting_records() {
    // Off: a formatting edit while
    // tracking applies unrecorded.
    let mut v = view("Alpha beta gamma.");
    v.set_tracking_toggle(TrackingToggle::TrackFormatting, false)
        .unwrap();
    v.set_track_changes(true).unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    v.toggle_bold().unwrap();
    assert!(
        v.tracked_changes()
            .iter()
            .all(|c| c.kind != TrackedChangeKind::Format),
        "no formatting revision recorded while off: {:?}",
        v.tracked_changes()
    );
    // On (the default): the same edit
    // records a formatting revision.
    let mut v = view("Alpha beta gamma.");
    v.set_track_changes(true).unwrap();
    v.set_paragraph_selection_bytes(0, 5);
    v.toggle_bold().unwrap();
    assert!(
        v.tracked_changes()
            .iter()
            .any(|c| c.kind == TrackedChangeKind::Format),
        "formatting revision recorded while on"
    );
}

#[test]
fn restored_record_stands_in_tracking_state_and_paints() {
    // A saved record restored whole (batch
    // 42) stands in the state the panel
    // reads and paints as it stands — the
    // unexposed move marks and colours
    // ride the record with it, verified
    // beside every act.
    let mut source = view("Body text");
    source
        .set_tracking_toggle(TrackingToggle::Comments, false)
        .unwrap();
    source.set_insert_mark(InsertMarkChoice::Bold).unwrap();
    source.set_delete_mark(DeleteMarkChoice::Caret).unwrap();
    source.set_changed_lines(ChangedLinesChoice::Left).unwrap();
    let mut record = source.preferences_snapshot();
    record.markup.move_to_mark = wordcraft_engine::layout::display::InsertMark::Italic;

    let mut v = tracked_view();
    let glyphs = tracking_painted(&mut v).2;
    v.restore_preferences(record);
    let state = v.options_state().unwrap();
    assert!(!state.tracking_on(TrackingToggle::Comments));
    assert_eq!(state.insert_mark, InsertMarkChoice::Bold);
    assert_eq!(state.delete_mark, DeleteMarkChoice::Caret);
    assert_eq!(state.changed_lines, ChangedLinesChoice::Left);
    // The caret mark stands where the
    // deleted text was instead of the
    // text, so its glyphs leave the page.
    assert!(
        tracking_painted(&mut v).2 < glyphs,
        "restored marks paint as they stand, not as the defaults"
    );
    // An act beside the restored values
    // verifies them standing, never
    // resetting them.
    v.set_changed_lines(ChangedLinesChoice::Right).unwrap();
    assert_eq!(
        v.preferences_snapshot().markup.move_to_mark,
        wordcraft_engine::layout::display::InsertMark::Italic
    );
}

// --- Batch 47: markup colours, move marks ---

/// Every colour painted on page 0, from
/// glyph runs and lines alike, as
/// `0xRRGGBB`.
fn painted_colours(v: &mut DocumentView) -> Vec<u32> {
    let scene = v.scene(0).expect("scene");
    let rgb = |c: crate::page_scene::Rgba| {
        (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b)
    };
    scene
        .glyph_runs()
        .map(|run| rgb(run.color))
        .chain(scene.lines().map(|line| rgb(line.color)))
        .collect()
}

/// A document carrying one tracked move:
/// the second paragraph cut and pasted
/// at the start while tracking, as the
/// engine records a move.
fn moved_view() -> DocumentView {
    let mut v = view("First one.\nSecond one.\nThird one.");
    v.set_track_changes(true).unwrap();
    v.run(
        "select.range",
        serde_json::json!({
            "anchor": { "block": 1, "off": 0 },
            "focus": { "block": 2, "off": 0 }
        }),
    )
    .unwrap();
    v.run("edit.cut", serde_json::json!({})).unwrap();
    v.run(
        "caret.set",
        serde_json::json!({ "pos": { "block": 0, "off": 0 } }),
    )
    .unwrap();
    v.run("edit.paste", serde_json::json!({})).unwrap();
    v.nav("caret.docStart", false).unwrap();
    v
}

#[test]
fn colour_and_move_state_reads_defaults_without_mutating() {
    let v = view("Body text");
    let revision = v.content_revision();
    let state = v.options_state().unwrap();
    // By author / automatic until chosen;
    // the move ends stand double-struck /
    // double-underlined in the engine's
    // move green.
    assert_eq!(state.insert_colour, None);
    assert_eq!(state.delete_colour, None);
    assert_eq!(state.changed_lines_colour, None);
    assert_eq!(state.move_from_mark, DeleteMarkChoice::DoubleStrikethrough);
    assert_eq!(state.move_to_mark, InsertMarkChoice::DoubleUnderline);
    assert_eq!(state.move_from_colour, Some(0x1A_7F37));
    assert_eq!(state.move_to_colour, Some(0x1A_7F37));
    assert_eq!(
        MarkupColourTarget::Insertions.colour_label(None),
        "By author"
    );
    assert_eq!(
        MarkupColourTarget::ChangedLines.colour_label(None),
        "Automatic"
    );
    assert_eq!(
        MarkupColourTarget::Deletions.colour_label(Some(0xC0_0000)),
        "Red"
    );
    assert_eq!(
        MarkupColourTarget::Deletions.colour_label(Some(0x12_3456)),
        "#123456"
    );
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
}

#[test]
fn each_colour_and_move_choice_moves_alone_and_edits_no_document() {
    let mut v = view("Body text");
    let revision = v.content_revision();
    let record_before = v.preferences_snapshot();
    for target in MarkupColourTarget::ALL {
        let standing = v.options_state().unwrap().markup_colour(target);
        for (name, preset) in MARKUP_COLOUR_PRESETS {
            let paint = v.paint_generation();
            assert_eq!(
                v.set_markup_colour(target, Some(preset)).unwrap(),
                Some(preset),
                "{target:?} {name}"
            );
            assert!(v.paint_generation() > paint, "{target:?} bumps paint");
            assert_eq!(
                v.options_state().unwrap().markup_colour(target),
                Some(preset)
            );
        }
        // A colour outside the presets
        // stands as itself, and the
        // automatic standing restores.
        assert_eq!(
            v.set_markup_colour(target, Some(0x12_3456)).unwrap(),
            Some(0x12_3456)
        );
        assert_eq!(v.set_markup_colour(target, standing).unwrap(), standing);
        assert_eq!(v.preferences_snapshot(), record_before);
    }
    for choice in DeleteMarkChoice::ALL {
        assert_eq!(v.set_move_from_mark(choice).unwrap(), choice);
        assert_eq!(v.options_state().unwrap().move_from_mark, choice);
    }
    v.set_move_from_mark(DeleteMarkChoice::DoubleStrikethrough)
        .unwrap();
    for choice in InsertMarkChoice::ALL {
        assert_eq!(v.set_move_to_mark(choice).unwrap(), choice);
        assert_eq!(v.options_state().unwrap().move_to_mark, choice);
    }
    v.set_move_to_mark(InsertMarkChoice::DoubleUnderline)
        .unwrap();
    // Every choice returned: the record
    // stands exactly as it did, and no
    // document edit, undo step, or dirty
    // flag stands beside the acts.
    assert_eq!(v.preferences_snapshot(), record_before);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");

    // A colour past RRGGBB refuses before
    // any command runs: nothing moves.
    let paint = v.paint_generation();
    assert!(
        v.set_markup_colour(MarkupColourTarget::Insertions, Some(0x1000000))
            .is_err()
    );
    assert_eq!(v.paint_generation(), paint);
    assert_eq!(v.preferences_snapshot(), record_before);
}

#[test]
fn protected_document_colour_and_move_choices_still_change() {
    let mut v = view("Body text");
    v.session.doc.settings.protection = Some("readOnly".into());
    let revision = v.content_revision();
    assert_eq!(
        v.set_markup_colour(MarkupColourTarget::Deletions, Some(0xC0_0000))
            .unwrap(),
        Some(0xC0_0000)
    );
    assert_eq!(
        v.set_move_from_mark(DeleteMarkChoice::Hidden).unwrap(),
        DeleteMarkChoice::Hidden
    );
    assert_eq!(
        v.set_move_to_mark(InsertMarkChoice::None).unwrap(),
        InsertMarkChoice::None
    );
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");
}

#[test]
fn markup_colours_paint_live() {
    // A chosen colour paints the revision
    // it names — insertion, deletion, and
    // the changed-lines bar — and
    // restoring the automatic standing
    // clears it from the page.
    let mut v = tracked_view();
    for (target, colour) in [
        (MarkupColourTarget::Insertions, 0x12_3456),
        (MarkupColourTarget::Deletions, 0x65_4321),
        (MarkupColourTarget::ChangedLines, 0x0A_0B0C),
    ] {
        assert!(
            !painted_colours(&mut v).contains(&colour),
            "{target:?} colour absent before it is chosen"
        );
        v.set_markup_colour(target, Some(colour)).unwrap();
        assert!(
            painted_colours(&mut v).contains(&colour),
            "{target:?} paints in its chosen colour"
        );
        v.set_markup_colour(target, None).unwrap();
        assert!(
            !painted_colours(&mut v).contains(&colour),
            "{target:?} colour cleared with the automatic standing"
        );
    }
}

#[test]
fn move_marks_and_colours_paint_live() {
    let mut v = moved_view();
    let kinds: Vec<_> = v.tracked_changes().iter().map(|c| c.kind.clone()).collect();
    assert!(
        kinds.contains(&TrackedChangeKind::MoveFrom),
        "moved-from end stands: {kinds:?}"
    );
    assert!(
        kinds.contains(&TrackedChangeKind::MoveTo),
        "moved-to end stands: {kinds:?}"
    );
    // The engine's move green paints both
    // ends by default.
    assert!(
        painted_colours(&mut v).contains(&0x1A_7F37),
        "move colour paints"
    );
    // A chosen moved-to colour paints;
    // by-author clears it.
    v.set_markup_colour(MarkupColourTarget::MoveTo, Some(0x12_3456))
        .unwrap();
    assert!(painted_colours(&mut v).contains(&0x12_3456));
    v.set_markup_colour(MarkupColourTarget::MoveTo, None)
        .unwrap();
    assert!(!painted_colours(&mut v).contains(&0x12_3456));

    // An ordinary deletion beside the
    // move, so the two Hidden marks can
    // be told apart: moved-from Hidden
    // takes only the moved-away text out
    // of the layout, the ordinary
    // deletion still standing; deletions
    // Hidden then takes that out too.
    v.run(
        "select.range",
        serde_json::json!({
            "anchor": { "block": 3, "off": 0 },
            "focus": { "block": 3, "off": 5 }
        }),
    )
    .unwrap();
    v.delete_forward().unwrap();
    v.nav("caret.docStart", false).unwrap();
    let glyphs = tracking_painted(&mut v).2;
    v.set_move_from_mark(DeleteMarkChoice::Hidden).unwrap();
    let glyphs_move_hidden = tracking_painted(&mut v).2;
    assert!(
        glyphs_move_hidden < glyphs,
        "moved-away text left the layout"
    );
    v.set_delete_mark(DeleteMarkChoice::Hidden).unwrap();
    assert!(
        tracking_painted(&mut v).2 < glyphs_move_hidden,
        "the ordinary deletion stood until its own mark hid it"
    );
    v.set_delete_mark(DeleteMarkChoice::Strikethrough).unwrap();
    v.set_move_from_mark(DeleteMarkChoice::DoubleStrikethrough)
        .unwrap();
    assert_eq!(tracking_painted(&mut v).2, glyphs);

    // Moved-to None stands the moved text
    // plain: its double underline clears.
    let lines = tracking_painted(&mut v).1;
    v.set_move_to_mark(InsertMarkChoice::None).unwrap();
    assert!(
        tracking_painted(&mut v).1 < lines,
        "no moved-to underline while the mark is None"
    );
    v.set_move_to_mark(InsertMarkChoice::DoubleUnderline)
        .unwrap();
    assert_eq!(tracking_painted(&mut v).1, lines);
}

#[test]
fn restored_custom_colour_and_move_marks_stand_and_paint() {
    // A saved record restored whole
    // (batch 42) stands in the state the
    // panel reads — a colour outside the
    // presets as itself — and paints as
    // it stands.
    let mut source = view("Body text");
    source
        .set_markup_colour(MarkupColourTarget::Insertions, Some(0x12_3456))
        .unwrap();
    source.set_move_from_mark(DeleteMarkChoice::Caret).unwrap();
    source.set_move_to_mark(InsertMarkChoice::Italic).unwrap();
    let record = source.preferences_snapshot();

    let mut v = tracked_view();
    v.restore_preferences(record);
    let state = v.options_state().unwrap();
    assert_eq!(state.insert_colour, Some(0x12_3456));
    assert_eq!(state.move_from_mark, DeleteMarkChoice::Caret);
    assert_eq!(state.move_to_mark, InsertMarkChoice::Italic);
    assert!(
        painted_colours(&mut v).contains(&0x12_3456),
        "restored colour paints as it stands"
    );
    // An act beside the restored values
    // verifies them standing.
    v.set_markup_colour(MarkupColourTarget::Deletions, Some(0xC0_0000))
        .unwrap();
    assert_eq!(v.options_state().unwrap().insert_colour, Some(0x12_3456));
}

#[test]
fn restored_balloons_revisions_hides_deletions_until_inline() {
    // Dot PR #64 P2: a restored record
    // standing on balloons=revisions takes
    // tracked body deletions out of the
    // screen layout for balloons this
    // frontend does not paint — even with
    // insertions and deletions shown and a
    // mark other than Hidden. Reading the
    // state changes no record; the choice
    // itself is the path back: Inline (or
    // Comments and formatting) returns the
    // deletions to the text.
    let mut source = view("Body text");
    source.set_balloons(BalloonChoice::Revisions).unwrap();
    let record = source.preferences_snapshot();

    let mut v = tracked_view();
    let glyphs = tracking_painted(&mut v).2;
    assert!(
        v.options_state()
            .unwrap()
            .tracking_on(TrackingToggle::InsertionsDeletions)
    );
    v.restore_preferences(record.clone());
    let state = v.options_state().unwrap();
    assert_eq!(state.balloons, BalloonChoice::Revisions);
    assert!(state.tracking_on(TrackingToggle::InsertionsDeletions));
    assert_eq!(state.delete_mark, DeleteMarkChoice::Strikethrough);
    assert!(
        tracking_painted(&mut v).2 < glyphs,
        "deletions stand hidden under restored revisions balloons"
    );
    // Reading and painting changed no
    // record: the restored value stands
    // exactly as saved, never silently
    // rewritten to inline.
    assert_eq!(v.preferences_snapshot(), record);

    // The path back, through the verified
    // act: Inline returns the deletions,
    // and Revisions hides them again.
    assert_eq!(
        v.set_balloons(BalloonChoice::Inline).unwrap(),
        BalloonChoice::Inline
    );
    assert_eq!(tracking_painted(&mut v).2, glyphs);
    assert_eq!(
        v.set_balloons(BalloonChoice::CommentsAndFormatting)
            .unwrap(),
        BalloonChoice::CommentsAndFormatting
    );
    assert_eq!(tracking_painted(&mut v).2, glyphs);
    let revision = v.content_revision();
    v.set_balloons(BalloonChoice::Revisions).unwrap();
    assert!(tracking_painted(&mut v).2 < glyphs);
    assert_eq!(v.preferences_snapshot(), record);
    assert_eq!(
        v.content_revision(),
        revision,
        "balloons acts edit no document"
    );
}

/// A fresh folder under the temp dir
/// for the Save tests, owned by the
/// guard the caller holds.
fn save_folder(name: &str) -> super::test_support::TestTempDir {
    super::test_support::temp_dir(&format!("options-save-{name}"))
}

#[test]
fn save_folder_defaults_none_and_set_clear_move_alone() {
    // Batch 48: the default local file
    // location reads as none by default,
    // setting it moves exactly that
    // choice (the whole record beside it
    // stands, verified in the act), and
    // clearing forgets it. No document
    // edit, no undo step, the content
    // revision unmoved.
    let folder = save_folder("set");
    let folder_text = folder.to_string_lossy().into_owned();
    let mut v = view("Body text");
    let revision = v.content_revision();
    assert_eq!(v.options_state().unwrap().default_file_location, None);
    assert_eq!(v.default_file_location_dir(), None);

    let record_before = v.preferences_snapshot();
    assert_eq!(
        v.set_default_file_location(Some(&folder_text)).unwrap(),
        Some(folder_text.clone())
    );
    assert_eq!(
        v.options_state().unwrap().default_file_location,
        Some(folder_text.clone())
    );
    assert_eq!(v.default_file_location_dir(), Some(folder.to_path_buf()));
    let mut record_expected = record_before.clone();
    record_expected.default_file_location = Some(folder_text);
    assert_eq!(v.preferences_snapshot(), record_expected);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");

    // Setting the standing folder again
    // still runs and verifies.
    let standing = folder.to_string_lossy().into_owned();
    assert_eq!(
        v.set_default_file_location(Some(&standing)).unwrap(),
        Some(standing)
    );
    // An act beside it verifies it
    // standing in the answer whole.
    v.set_options_toggle(OptionsToggle::IgnoreNumbers, false)
        .unwrap();
    assert_eq!(
        v.options_state().unwrap().default_file_location,
        Some(folder.to_string_lossy().into_owned())
    );

    assert_eq!(v.set_default_file_location(None).unwrap(), None);
    assert_eq!(v.options_state().unwrap().default_file_location, None);
    assert_eq!(v.default_file_location_dir(), None);
    // Empty and `auto` forget it too,
    // as the engine states.
    v.set_default_file_location(Some(&folder.to_string_lossy()))
        .unwrap();
    assert_eq!(v.set_default_file_location(Some("  ")).unwrap(), None);
    v.set_default_file_location(Some(&folder.to_string_lossy()))
        .unwrap();
    assert_eq!(v.set_default_file_location(Some("auto")).unwrap(), None);
}

#[test]
fn save_folder_refusals_change_nothing() {
    // A folder that does not stand, a
    // file where a folder belongs, a
    // relative path, and a network
    // folder refuse through the engine;
    // an overlong or control-carrying
    // value refuses before any command
    // runs. Every refusal leaves the
    // standing choice and the whole
    // record exactly as they stood.
    let folder = save_folder("refuse");
    let mut v = view("Body text");
    v.set_default_file_location(Some(&folder.to_string_lossy()))
        .unwrap();
    let record = v.preferences_snapshot();
    let revision = v.content_revision();

    let missing = folder.join("no-such-folder");
    assert!(
        v.set_default_file_location(Some(&missing.to_string_lossy()))
            .is_err(),
        "a missing folder refuses"
    );
    let file = folder.join("a-file.txt");
    std::fs::write(&file, "x").unwrap();
    assert!(
        v.set_default_file_location(Some(&file.to_string_lossy()))
            .is_err(),
        "a file is not a folder"
    );
    assert!(
        v.set_default_file_location(Some("relative/folder"))
            .is_err(),
        "a relative path refuses"
    );
    assert!(
        v.set_default_file_location(Some("//server/share")).is_err(),
        "a network folder refuses"
    );
    assert!(
        v.set_default_file_location(Some(&"x".repeat(4097)))
            .is_err(),
        "an overlong path refuses"
    );
    assert!(
        v.set_default_file_location(Some("/tmp/bad\u{7}folder"))
            .is_err(),
        "a control character refuses"
    );
    // Dot PR #65 P2: two real sibling
    // folders differing only in terminal
    // whitespace — setting the
    // trailing-space one refuses rather
    // than persisting its sibling, and
    // leading whitespace refuses too.
    let drafts = folder.join("Drafts");
    let drafts_space = folder.join("Drafts ");
    std::fs::create_dir_all(&drafts).unwrap();
    std::fs::create_dir_all(&drafts_space).unwrap();
    assert!(drafts.is_dir() && drafts_space.is_dir());
    assert!(
        v.set_default_file_location(Some(&drafts_space.to_string_lossy()))
            .is_err(),
        "a trailing-space folder refuses, never its sibling"
    );
    assert!(
        v.set_default_file_location(Some(&format!(" {}", folder.to_string_lossy())))
            .is_err(),
        "leading whitespace refuses"
    );
    assert_eq!(v.preferences_snapshot(), record);
    assert_eq!(v.content_revision(), revision);
    assert_eq!(
        v.default_file_location_dir(),
        Some(folder.to_path_buf()),
        "the standing folder still starts the dialogs"
    );
}

#[test]
fn protected_document_save_folder_still_changes() {
    // The folder is the user's session
    // preference, not the document's:
    // the command is pure and protection
    // bars none of it.
    let folder = save_folder("protected");
    let mut v = view("Body text");
    v.session.doc.settings.protection = Some("readOnly".into());
    assert_eq!(v.options_state().unwrap().default_file_location, None);
    assert_eq!(
        v.set_default_file_location(Some(&folder.to_string_lossy()))
            .unwrap(),
        Some(folder.to_string_lossy().into_owned())
    );
    assert_eq!(v.set_default_file_location(None).unwrap(), None);
}

#[test]
fn restored_save_folder_stands_and_a_gone_folder_falls_back() {
    // A saved record restored whole
    // (batch 42) stands in the state the
    // panel reads and starts the dialogs
    // while the folder stands; when the
    // folder goes, the standing value
    // still reads as saved — never
    // silently rewritten — but no dialog
    // starts nowhere.
    let folder = save_folder("restored");
    let folder_path = folder.to_path_buf();
    let folder_text = folder.to_string_lossy().into_owned();
    let mut source = view("Body text");
    source
        .set_default_file_location(Some(&folder_text))
        .unwrap();
    let record = source.preferences_snapshot();

    let mut v = view("Body text");
    v.restore_preferences(record.clone());
    assert_eq!(
        v.options_state().unwrap().default_file_location,
        Some(folder_text.clone())
    );
    assert_eq!(v.default_file_location_dir(), Some(folder_path.clone()));

    folder.remove().unwrap();
    assert_eq!(
        v.options_state().unwrap().default_file_location,
        Some(folder_text.clone()),
        "the standing value reads as saved"
    );
    assert_eq!(
        v.default_file_location_dir(),
        None,
        "a gone folder starts no dialog"
    );
    assert_eq!(v.preferences_snapshot(), record);
    // Clearing the gone folder still
    // stands as the path back.
    assert_eq!(v.set_default_file_location(None).unwrap(), None);
}

#[test]
fn restored_ineligible_save_folder_is_retained_but_never_used() {
    // Dot PR #65 P2: a legacy / imported
    // record whose folder typing would
    // refuse — a relative folder that
    // happens to exist under the working
    // directory, a network spelling, the
    // `auto` sentinel — is retained
    // verbatim in the state and the
    // record, but starts no dialog and
    // reads as not usable for the panel
    // warning, exactly as typing it
    // would refuse.
    let relative_dir =
        super::test_support::temp_dir_in(&std::env::current_dir().unwrap(), "options-relative");
    let relative_name = relative_dir
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        std::path::Path::new(&relative_name).is_dir(),
        "the relative fixture really stands under the working directory"
    );
    for standing in [
        relative_name.clone(),
        "//server/share".to_string(),
        "\\\\server\\share".to_string(),
        "auto".to_string(),
    ] {
        let mut record = view("Body text").preferences_snapshot();
        record.default_file_location = Some(standing.clone());
        let mut v = view("Body text");
        v.restore_preferences(record.clone());
        let state = v.options_state().unwrap();
        assert_eq!(
            state.default_file_location,
            Some(standing.clone()),
            "the restored value is retained verbatim"
        );
        assert!(
            !state.default_file_location_usable(),
            "{standing:?} is not usable"
        );
        assert_eq!(
            v.default_file_location_dir(),
            None,
            "{standing:?} starts no dialog"
        );
        assert_eq!(v.preferences_snapshot(), record);
    }
}

#[test]
fn save_folder_eligibility_refuses_before_any_probe() {
    // Dot PR #65 P2: a rejected path
    // class is never probed — the fake
    // probe would confirm every folder,
    // and still nothing is eligible and
    // the probe never runs, so no
    // network path is touched to learn
    // it is one. An eligible local
    // absolute folder reaches the probe
    // exactly once and stands or falls
    // by its answer.
    for rejected in [
        "",
        "  ",
        "auto",
        "AUTO",
        "relative/folder",
        "./folder",
        "../folder",
        "~other/folder",
        "//server/share",
        "\\\\server\\share",
        "/\\server/share",
        "https://example.invalid/folder",
        "/tmp/bad\u{7}folder",
    ] {
        let probes = std::cell::Cell::new(0);
        assert_eq!(
            DocumentView::eligible_default_file_location(rejected, |_| {
                probes.set(probes.get() + 1);
                true
            }),
            None,
            "{rejected:?} refuses"
        );
        assert_eq!(probes.get(), 0, "{rejected:?} is never probed");
    }
    let eligible = super::test_support::temp_dir("options-eligible");
    let eligible_text = eligible.to_string_lossy().into_owned();
    let probes = std::cell::Cell::new(0);
    assert_eq!(
        DocumentView::eligible_default_file_location(&eligible_text, |path| {
            probes.set(probes.get() + 1);
            assert_eq!(path, &*eligible);
            true
        }),
        Some(eligible.to_path_buf())
    );
    assert_eq!(probes.get(), 1, "an eligible folder is probed once");
    assert_eq!(
        DocumentView::eligible_default_file_location(&eligible_text, |_| false),
        None,
        "a folder the probe cannot confirm starts no dialog"
    );
}

#[test]
fn save_folder_home_prefix_expands_as_the_engine_stores_it() {
    // A leading `~/` expands against the
    // home folder and stands stored as
    // the absolute folder, exactly as
    // the engine states it.
    let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) else {
        return;
    };
    if cfg!(windows) {
        return;
    }
    let home = std::path::PathBuf::from(home);
    if !home.is_dir() {
        return;
    }
    let mut v = view("Body text");
    assert_eq!(
        v.set_default_file_location(Some("~/")).unwrap(),
        Some(home.join("").to_string_lossy().into_owned())
    );
    assert_eq!(v.default_file_location_dir(), Some(home));
}

#[test]
fn relative_home_setter_refuses_before_any_command() {
    // Batch 322, Dot PR #339 P3: batch
    // 321 pinned the expansion helper
    // alone — a setter that dispatched
    // the engine command before the
    // helper still passed. The seam
    // setter with a relative home
    // supplied refuses by name, and
    // the standing choice, the whole
    // record, and the revision stand
    // exactly: `~/` dispatched first
    // would expand against the live
    // home, which stands, and move
    // the standing choice there.
    let folder = save_folder("relative-home");
    let folder_text = folder.to_string_lossy().into_owned();
    let mut v = view("Body text");
    v.set_default_file_location(Some(&folder_text)).unwrap();
    let record = v.preferences_snapshot();
    let state = v.options_state().unwrap();
    let revision = v.content_revision();
    // Batch 323, Dot PR #340 P3: the
    // dispatch oracle itself — the
    // standing set dispatched exactly
    // once, so a zero below is a real
    // zero, not a dead counter.
    let dispatches = v.default_location_calls;
    assert_eq!(dispatches, 1, "the standing set dispatched once");
    let os = |value: &str| Some(std::ffi::OsString::from(value));
    assert_eq!(
        v.set_default_file_location_in(
            Some("~/"),
            [
                ("HOME", os("relative/home")),
                ("USERPROFILE", os("/elsewhere"))
            ],
        )
        .unwrap_err(),
        "cannot expand `~/` against a relative HOME — nothing changed"
    );
    assert_eq!(
        v.default_location_calls, dispatches,
        "the refusal dispatched zero commands, whatever the live home"
    );
    assert_eq!(v.preferences_snapshot(), record);
    assert_eq!(v.options_state().unwrap(), state);
    assert_eq!(v.content_revision(), revision);
    assert_eq!(
        v.default_file_location_dir(),
        Some(folder.to_path_buf()),
        "the standing folder still starts the dialogs"
    );
    // The restored-record sibling: a
    // `~/…` record under a relative
    // home starts no dialog and is
    // never probed; under an absolute
    // home it reaches the probe once.
    let probes = std::cell::Cell::new(0);
    assert_eq!(
        DocumentView::eligible_default_file_location_in(
            "~/Drafts",
            [("HOME", os("relative/home")), ("USERPROFILE", None)],
            |_| {
                probes.set(probes.get() + 1);
                true
            },
        ),
        None,
        "a restored tilde record under a relative home starts no dialog"
    );
    assert_eq!(probes.get(), 0, "and is never probed");
    let drafts = folder.join("Drafts");
    std::fs::create_dir_all(&drafts).unwrap();
    assert_eq!(
        DocumentView::eligible_default_file_location_in(
            "~/Drafts",
            [
                ("HOME", Some(folder.as_os_str().to_os_string())),
                ("USERPROFILE", None),
            ],
            |path| {
                probes.set(probes.get() + 1);
                assert_eq!(path, drafts.as_path());
                true
            },
        ),
        Some(drafts),
        "an absolute home still expands a restored record exactly"
    );
    assert_eq!(probes.get(), 1);
    // Positive control through the
    // seam itself, independent of the
    // live home: an absolute folder
    // needs no expansion, sets under
    // the same relative homes, and
    // dispatches exactly once more.
    assert_eq!(
        v.set_default_file_location_in(
            Some(&folder_text),
            [("HOME", os("relative/home")), ("USERPROFILE", None)],
        )
        .unwrap(),
        Some(folder_text.clone())
    );
    assert_eq!(
        v.default_location_calls,
        dispatches + 1,
        "the accepted set dispatched exactly once"
    );
    // And the live home supplied, `~/`
    // sets and stands exactly as the
    // engine stores it.
    if cfg!(windows) {
        return;
    }
    let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) else {
        return;
    };
    let home_path = std::path::PathBuf::from(&home);
    if !home_path.is_absolute() || !home_path.is_dir() {
        return;
    }
    assert_eq!(
        v.set_default_file_location_in(Some("~/"), [("HOME", Some(home)), ("USERPROFILE", None)],)
            .unwrap(),
        Some(home_path.join("").to_string_lossy().into_owned())
    );
}

#[test]
fn dictionary_add_remove_live_and_move_alone() {
    // The dictionary is process-global
    // and wiring clears it whole, so
    // every dictionary test serializes
    // on the shared wire lock.
    let _guard = dictionary_wire_guard();
    // Batch 49: the custom dictionary
    // editor's acts — a typed word joins
    // the list as stored (trimmed,
    // lower-cased) and stops squiggling
    // at once; removing it flags again.
    // Exactly that word moves: the whole
    // options state and the preferences
    // record beside the act stand, no
    // document edit or undo step stands,
    // and the content revision does not
    // move. Unwired, persistence is
    // honestly session-only.
    let word = "zxqdictfortyninezz";
    let mut v = view(&format!("A {word} word."));
    assert!(squiggles(&mut v) >= 1, "nonsense word flagged");
    assert!(
        !v.custom_dictionary_words().iter().any(|w| w == word),
        "word not standing yet"
    );
    let state_before = v.options_state().unwrap();
    let record_before = v.preferences_snapshot();
    let revision = v.content_revision();
    let paint = v.paint_generation();

    let report = v
        .add_custom_dictionary_word(&format!("  {}  ", word.to_uppercase()))
        .unwrap();
    assert_eq!(
        report,
        DictionaryWordReport {
            word: word.to_string(),
            changed: true,
            persistence: DictionaryPersistence::SessionOnly,
        },
        "stored as the engine keys it, session-only unwired"
    );
    assert_eq!(squiggles(&mut v), 0, "added word accepted at once");
    assert!(v.paint_generation() > paint, "scenes refreshed");
    assert!(
        v.custom_dictionary_words().iter().any(|w| w == word),
        "word stands in the list"
    );
    // Sorted as the engine keeps them.
    let words = v.custom_dictionary_words();
    let mut sorted = words.clone();
    sorted.sort();
    assert_eq!(words, sorted, "dictionary list stands sorted");

    // Adding what stands changes nothing
    // and says so.
    let report = v.add_custom_dictionary_word(word).unwrap();
    assert!(!report.changed, "already standing adds nothing");
    assert_eq!(squiggles(&mut v), 0);

    let report = v.remove_custom_dictionary_word(word).unwrap();
    assert_eq!(
        report,
        DictionaryWordReport {
            word: word.to_string(),
            changed: true,
            persistence: DictionaryPersistence::SessionOnly,
        }
    );
    assert!(squiggles(&mut v) >= 1, "removed word flags again");
    assert!(
        !v.custom_dictionary_words().iter().any(|w| w == word),
        "word left the list"
    );

    // Removing what does not stand
    // changes nothing and says so.
    let report = v.remove_custom_dictionary_word(word).unwrap();
    assert!(!report.changed, "not standing removes nothing");

    assert_eq!(v.options_state().unwrap(), state_before);
    assert_eq!(v.preferences_snapshot(), record_before);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), format!("A {word} word."));
}

#[test]
fn dictionary_refusals_change_nothing() {
    // The dictionary is process-global
    // and wiring clears it whole, so
    // every dictionary test serializes
    // on the shared wire lock.
    let _guard = dictionary_wire_guard();
    // Batch 49: a word the engine's rule
    // refuses — empty, two words,
    // overlong, control-carrying —
    // refuses before any command runs,
    // for add and remove alike, and the
    // list, options, and record stand
    // exactly as they stood.
    let mut v = view("Body text");
    let words_before = v.custom_dictionary_words();
    let state_before = v.options_state().unwrap();
    let record_before = v.preferences_snapshot();
    let revision = v.content_revision();
    for typed in ["", "   ", "two words", "zxq\u{7}bellzz", &"z".repeat(65)] {
        assert!(
            v.add_custom_dictionary_word(typed).is_err(),
            "{typed:?} refuses to add"
        );
        assert!(
            v.remove_custom_dictionary_word(typed).is_err(),
            "{typed:?} refuses to remove"
        );
    }
    // The refusal names the rule, never a
    // bare failure.
    let err = v.add_custom_dictionary_word("two words").unwrap_err();
    assert!(err.contains("one word of at most 64"), "{err}");
    assert_eq!(v.custom_dictionary_words(), words_before);
    assert_eq!(v.options_state().unwrap(), state_before);
    assert_eq!(v.preferences_snapshot(), record_before);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
}

#[test]
fn dictionary_word_stores_composed() {
    // The dictionary is process-global
    // and wiring clears it whole, so
    // every dictionary test serializes
    // on the shared wire lock.
    let _guard = dictionary_wire_guard();
    // Batch 49: a decomposed typed word
    // stands composed, as the engine
    // keys it, so the list, the answer,
    // and the file all name the same
    // entry.
    let decomposed = "zxqcafe\u{301}zz";
    let composed = "zxqcaf\u{e9}zz";
    let mut v = view("Body text");
    let report = v.add_custom_dictionary_word(decomposed).unwrap();
    assert_eq!(report.word, composed);
    assert!(
        v.custom_dictionary_words().iter().any(|w| w == composed),
        "composed entry stands"
    );
    let report = v.remove_custom_dictionary_word(decomposed).unwrap();
    assert_eq!(report.word, composed);
    assert!(report.changed);
    assert!(
        !v.custom_dictionary_words().iter().any(|w| w == composed),
        "composed entry removed"
    );
}

#[test]
fn dictionary_answer_oracle_refuses_a_lying_answer() {
    // Batch 49: the answer oracle itself
    // — an answer naming no dictionary,
    // an entry not as stored, the list
    // out of order, or the acted word
    // standing against the act refuses,
    // so a broken engine answer can
    // never dress the intent as landed.
    let word = "zxqoraclezz";
    let good = serde_json::json!({ "dictionary": ["apple", word] });
    assert!(DocumentView::verified_dictionary_answer(&good, word, true).is_ok());
    assert!(DocumentView::verified_dictionary_answer(&good, word, false).is_err());
    for bad in [
        serde_json::json!({}),
        serde_json::json!({ "dictionary": "apple" }),
        serde_json::json!({ "dictionary": [42] }),
        serde_json::json!({ "dictionary": ["Apple", word] }),
        serde_json::json!({ "dictionary": [word, "apple"] }),
        serde_json::json!({ "dictionary": [word, word] }),
        serde_json::json!({ "dictionary": ["apple"] }),
    ] {
        assert!(
            DocumentView::verified_dictionary_answer(&bad, word, true).is_err(),
            "{bad} refuses"
        );
    }
}

#[test]
fn protected_document_dictionary_still_changes() {
    // The dictionary is process-global
    // and wiring clears it whole, so
    // every dictionary test serializes
    // on the shared wire lock.
    let _guard = dictionary_wire_guard();
    // Batch 49: the dictionary is the
    // user's, not the document's — the
    // command is pure and protection
    // bars none of it.
    let word = "zxqprotecteddictzz";
    let mut v = view(&format!("A {word} word."));
    v.session.doc.settings.protection = Some("readOnly".into());
    assert!(squiggles(&mut v) >= 1);
    let report = v.add_custom_dictionary_word(word).unwrap();
    assert!(report.changed);
    assert_eq!(squiggles(&mut v), 0, "added under protection");
    let report = v.remove_custom_dictionary_word(word).unwrap();
    assert!(report.changed);
    assert!(squiggles(&mut v) >= 1, "removed under protection");
}

#[test]
fn dictionary_wired_add_remove_persist_and_reload() {
    // Batch 49: wired to a dictionary
    // file, an add persists as an exact
    // entry and a fresh view wiring the
    // same file accepts the word; a
    // removal persists too, and after it
    // the reloaded word flags again. The
    // preferences record beside both
    // acts stands — persistence here is
    // the dictionary file's, never the
    // record's.
    let _guard = dictionary_wire_guard();
    let word = "zxqwiredictzz";
    let dir = super::test_support::temp_dir("options-dict");
    let dict = dir.join("custom-dictionary.txt");
    let mut v = view(&format!("A {word} word."));
    v.wire_custom_dictionary(&dict).unwrap();
    assert!(squiggles(&mut v) >= 1, "flagged before adding");
    let record_before = v.preferences_snapshot();

    let report = v.add_custom_dictionary_word(word).unwrap();
    assert_eq!(
        report.persistence,
        DictionaryPersistence::SavedToFile,
        "{report:?}"
    );
    assert!(report.changed, "{report:?}");
    assert_eq!(squiggles(&mut v), 0);
    let saved = std::fs::read_to_string(&dict).unwrap();
    assert!(
        saved.lines().any(|line| line == word),
        "exact entry in the file: {saved:?}"
    );
    assert_eq!(v.preferences_snapshot(), record_before);

    let mut reopened = view(&format!("A {word} again."));
    reopened.wire_custom_dictionary(&dict).unwrap();
    assert_eq!(squiggles(&mut reopened), 0, "dictionary reloads");

    let report = reopened.remove_custom_dictionary_word(word).unwrap();
    assert_eq!(
        report.persistence,
        DictionaryPersistence::SavedToFile,
        "{report:?}"
    );
    assert!(report.changed, "{report:?}");
    assert!(squiggles(&mut reopened) >= 1, "flags again at once");
    let saved = std::fs::read_to_string(&dict).unwrap();
    assert!(
        !saved.lines().any(|line| line == word),
        "entry left the file: {saved:?}"
    );
    assert_eq!(reopened.preferences_snapshot(), record_before);

    let mut reloaded = view(&format!("A {word} once more."));
    reloaded.wire_custom_dictionary(&dict).unwrap();
    assert!(
        squiggles(&mut reloaded) >= 1,
        "removal reloads: the word flags again"
    );
}

#[test]
fn dictionary_remove_forced_save_failure_not_persisted() {
    // Batch 49: the engine swallows a
    // dictionary save failure, so a
    // removal whose save cannot land —
    // the file corrupted after wiring —
    // reports not-persisted, leaves the
    // file byte-identical, and still
    // removes the word in memory; a
    // reload then brings it back,
    // exactly as the report stated.
    let _guard = dictionary_wire_guard();
    let word = "zxqdictsavefailzz";
    let dir = super::test_support::temp_dir("options-dict-fail");
    let dict = dir.join("custom-dictionary.txt");
    let mut v = view(&format!("A {word} word."));
    v.wire_custom_dictionary(&dict).unwrap();
    let report = v.add_custom_dictionary_word(word).unwrap();
    assert_eq!(
        report.persistence,
        DictionaryPersistence::SavedToFile,
        "{report:?}"
    );
    assert!(report.changed, "{report:?}");
    assert_eq!(squiggles(&mut v), 0);

    let mut corrupt = std::fs::read(&dict).unwrap();
    corrupt.push(0xff);
    std::fs::write(&dict, &corrupt).unwrap();

    let report = v.remove_custom_dictionary_word(word).unwrap();
    assert!(report.changed, "{report:?}");
    assert_eq!(
        report.persistence,
        DictionaryPersistence::NotSaved,
        "forced save failure is not persistence, and not session-only either: {report:?}"
    );
    assert!(squiggles(&mut v) >= 1, "removed in memory at once");
    assert_eq!(
        std::fs::read(&dict).unwrap(),
        corrupt,
        "failed save left the file byte-identical"
    );

    // Reload from the word's exact entry
    // restored: it stands again, as the
    // not-persisted report promised.
    std::fs::write(&dict, format!("{word}\n")).unwrap();
    let mut reopened = view(&format!("A {word} again."));
    reopened.wire_custom_dictionary(&dict).unwrap();
    assert_eq!(squiggles(&mut reopened), 0, "word reloads");
    reopened.remove_custom_dictionary_word(word).unwrap();
}

#[test]
fn dictionary_removal_survives_another_instances_add() {
    // Batch 49 (Dot PR #66 P2): two
    // instances share the dictionary
    // file. Both load "alpha"; instance
    // A removes it (the file no longer
    // holds it); instance B, whose
    // memory still holds "alpha", adds
    // an unrelated word. B's act syncs
    // to the latest file first, so its
    // save cannot resurrect "alpha" —
    // a fresh load holds B's word and
    // not A's removal. Simulated at the
    // file level, as the two processes
    // share nothing but the file.
    let _guard = dictionary_wire_guard();
    let alpha = "zxqalphadictzz";
    let beta = "zxqbetadictzz";
    let dir = super::test_support::temp_dir("options-dict-two");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, format!("{alpha}\n")).unwrap();

    // Instance B loads the file as it
    // stands, alpha included.
    let mut b = view(&format!("A {alpha} and {beta} here."));
    b.wire_custom_dictionary(&dict).unwrap();
    assert!(
        b.custom_dictionary_words().iter().any(|w| w == alpha),
        "B loaded alpha"
    );

    // Instance A removes alpha: its
    // confirmed act leaves the file
    // without it. B's memory is stale.
    std::fs::write(&dict, "").unwrap();
    assert!(
        b.custom_dictionary_words().iter().any(|w| w == alpha),
        "B's memory still holds alpha"
    );

    // B adds beta. The act syncs to the
    // latest file plus its own delta.
    let report = b.add_custom_dictionary_word(beta).unwrap();
    assert!(report.changed, "{report:?}");
    assert_eq!(
        report.persistence,
        DictionaryPersistence::SavedToFile,
        "{report:?}"
    );
    let saved = std::fs::read_to_string(&dict).unwrap();
    assert!(
        saved.lines().any(|line| line == beta),
        "beta saved: {saved:?}"
    );
    assert!(
        !saved.lines().any(|line| line == alpha),
        "alpha not resurrected: {saved:?}"
    );
    assert!(
        !b.custom_dictionary_words().iter().any(|w| w == alpha),
        "alpha left B's memory too"
    );

    // A fresh load holds beta, not alpha.
    let mut fresh = view(&format!("A {alpha} and {beta} again."));
    fresh.wire_custom_dictionary(&dict).unwrap();
    assert!(
        !fresh.custom_dictionary_words().iter().any(|w| w == alpha),
        "fresh load: alpha stays removed"
    );
    assert!(
        fresh.custom_dictionary_words().iter().any(|w| w == beta),
        "fresh load: beta stands"
    );
    fresh.remove_custom_dictionary_word(beta).unwrap();
}

#[test]
fn dictionary_readd_by_another_instance_survives_unrelated_add() {
    // Batch 49 (Dot PR #66 P2, opposite
    // ordering): A removes alpha, B's
    // unrelated add syncs it away, then
    // A re-adds alpha and verifies it
    // saved. B's next unrelated add must
    // not treat alpha as stale cleanup:
    // the baseline moved with B's last
    // verified file, the re-add is an
    // external change, and the merge
    // keeps it.
    let _guard = dictionary_wire_guard();
    let alpha = "zxqreaddalphazz";
    let beta = "zxqreaddbetazz";
    let gamma = "zxqreaddgammazz";
    let dir = super::test_support::temp_dir("options-dict-readd");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, format!("{alpha}\n")).unwrap();
    let mut b = view("Body text");
    b.wire_custom_dictionary(&dict).unwrap();

    // A removes alpha; B adds beta and
    // alpha stays removed.
    std::fs::write(&dict, "").unwrap();
    b.add_custom_dictionary_word(beta).unwrap();
    assert_eq!(std::fs::read_to_string(&dict).unwrap(), format!("{beta}\n"));

    // A re-adds alpha, verified saved.
    std::fs::write(&dict, format!("{alpha}\n{beta}\n")).unwrap();

    // B adds gamma: alpha stands.
    let report = b.add_custom_dictionary_word(gamma).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);
    let saved = std::fs::read_to_string(&dict).unwrap();
    for word in [alpha, beta, gamma] {
        assert!(
            saved.lines().any(|line| line == word),
            "{word} stands in the file: {saved:?}"
        );
        assert!(
            b.custom_dictionary_words().iter().any(|w| w == word),
            "{word} stands in memory"
        );
    }
    for word in [alpha, beta, gamma] {
        b.remove_custom_dictionary_word(word).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn dictionary_unsaved_word_survives_unrelated_add_and_retry() {
    // Batch 49 (Dot PR #66 P2): a
    // readable dictionary file that
    // cannot currently accept writes.
    // Adding alpha reports NotSaved and
    // alpha stands for this session;
    // adding unrelated beta must not
    // classify alpha as another
    // instance's deletion — the file
    // never moved from the baseline, so
    // alpha is a local unsaved delta and
    // is kept. Once writes recover, the
    // next act saves all three.
    use std::os::unix::fs::PermissionsExt;
    let _guard = dictionary_wire_guard();
    let alpha = "zxqunsavedalphazz";
    let beta = "zxqunsavedbetazz";
    let gamma = "zxqunsavedgammazz";
    let dir = super::test_support::temp_dir("options-dict-unsaved");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, "").unwrap();
    let mut v = view(&format!("A {alpha} and {beta} here."));
    v.wire_custom_dictionary(&dict).unwrap();
    assert!(squiggles(&mut v) >= 1, "both words flagged");

    // Writes cannot land: folder and
    // file read-only. The lock file
    // cannot be created either, so the
    // act proceeds unlocked and reports
    // not saved.
    if !super::test_support::make_dir_and_file_read_only(&dir, &dict) {
        return; // privileged process bypasses modes (batch 347)
    }

    let report = v.add_custom_dictionary_word(alpha).unwrap();
    assert!(report.changed, "{report:?}");
    assert_eq!(
        report.persistence,
        DictionaryPersistence::NotSaved,
        "{report:?}"
    );
    let report = v.add_custom_dictionary_word(beta).unwrap();
    assert_eq!(
        report.persistence,
        DictionaryPersistence::NotSaved,
        "{report:?}"
    );
    assert!(
        v.custom_dictionary_words().iter().any(|w| w == alpha),
        "alpha kept for this session"
    );
    assert_eq!(squiggles(&mut v), 0, "both stand in this session");
    assert_eq!(
        std::fs::read_to_string(&dict).unwrap(),
        "",
        "nothing reached the file"
    );

    // Writes recover: the next act saves
    // the unsaved deltas with its own.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o644)).unwrap();
    let report = v.add_custom_dictionary_word(gamma).unwrap();
    assert_eq!(
        report.persistence,
        DictionaryPersistence::SavedToFile,
        "{report:?}"
    );
    let saved = std::fs::read_to_string(&dict).unwrap();
    for word in [alpha, beta, gamma] {
        assert!(
            saved.lines().any(|line| line == word),
            "{word} saved on retry: {saved:?}"
        );
    }
    for word in [alpha, beta, gamma] {
        v.remove_custom_dictionary_word(word).unwrap();
    }
}

#[test]
fn dictionary_act_refuses_while_another_instance_holds_the_lock() {
    // Batch 49 (Dot PR #66 P2): the
    // coordinated write — while another
    // instance holds the dictionary
    // lock, an act waits, then refuses
    // by name changing nothing, rather
    // than reading and saving around it.
    let _guard = dictionary_wire_guard();
    let word = "zxqlockbusydictzz";
    let dir = super::test_support::temp_dir("options-dict-lock");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, "").unwrap();
    let mut v = view("Body text");
    v.wire_custom_dictionary(&dict).unwrap();

    let mut lock_path = dict.clone().into_os_string();
    lock_path.push(".lock");
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .unwrap();
    held.try_lock().unwrap();

    let err = v.add_custom_dictionary_word(word).unwrap_err();
    assert!(err.contains("busy in another window"), "{err}");
    assert!(
        !v.custom_dictionary_words().iter().any(|w| w == word),
        "nothing added while locked"
    );
    assert_eq!(std::fs::read_to_string(&dict).unwrap(), "");

    drop(held);
    let report = v.add_custom_dictionary_word(word).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);
    v.remove_custom_dictionary_word(word).unwrap();
}

#[cfg(unix)]
#[test]
fn dictionary_unwritable_lock_sidecar_is_memory_only_no_disk_change() {
    // Batch 49 (Dot PR #66 P2): a wired
    // dictionary that is writable while
    // its lock sidecar is not. The act
    // must not save uncoordinated: it
    // is strictly memory-only, reports
    // NotSaved, and the file is
    // byte-identical. Once the sidecar
    // is writable again, the next
    // coordinated act carries the delta.
    use std::os::unix::fs::PermissionsExt;
    let _guard = dictionary_wire_guard();
    let alpha = "zxqsidecaralphazz";
    let beta = "zxqsidecarbetazz";
    let dir = super::test_support::temp_dir("options-dict-sidecar");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, "").unwrap();
    let mut lock_path = dict.clone().into_os_string();
    lock_path.push(".lock");
    std::fs::write(&lock_path, "").unwrap();
    if !super::test_support::make_file_read_only(std::path::Path::new(&lock_path)) {
        return; // privileged process bypasses modes (batch 347)
    }
    let mut v = view("Body text");
    v.wire_custom_dictionary(&dict).unwrap();

    let report = v.add_custom_dictionary_word(alpha).unwrap();
    assert_eq!(
        report.persistence,
        DictionaryPersistence::NotSaved,
        "{report:?}"
    );
    assert!(v.custom_dictionary_words().iter().any(|w| w == alpha));
    assert_eq!(
        std::fs::read_to_string(&dict).unwrap(),
        "",
        "no uncoordinated disk change"
    );

    std::fs::set_permissions(&lock_path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let report = v.add_custom_dictionary_word(beta).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);
    let saved = std::fs::read_to_string(&dict).unwrap();
    for word in [alpha, beta] {
        assert!(
            saved.lines().any(|line| line == word),
            "{word} carried by the coordinated act: {saved:?}"
        );
        v.remove_custom_dictionary_word(word).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn dictionary_failed_remove_survives_external_add_and_recovery() {
    // Batch 49 (Dot PR #66 P2): pending
    // removals are deltas too. Removing
    // alpha while writes cannot land
    // leaves alpha on disk and out of
    // memory; an unrelated add in the
    // same state must not restore it,
    // and after another editor adds beta
    // and writes recover, the next act
    // saves beta+gamma without alpha.
    use std::os::unix::fs::PermissionsExt;
    let _guard = dictionary_wire_guard();
    let alpha = "zxqpendremovealphazz";
    let beta = "zxqpendremovebetazz";
    let gamma = "zxqpendremovegammazz";
    let dir = super::test_support::temp_dir("options-dict-pendrm");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, format!("{alpha}\n")).unwrap();
    let mut v = view(&format!("A {alpha} here."));
    v.wire_custom_dictionary(&dict).unwrap();
    assert_eq!(squiggles(&mut v), 0, "alpha stands from the file");

    if !super::test_support::make_dir_and_file_read_only(&dir, &dict) {
        return; // privileged process bypasses modes (batch 347)
    }
    let report = v.remove_custom_dictionary_word(alpha).unwrap();
    assert_eq!(
        report.persistence,
        DictionaryPersistence::NotSaved,
        "{report:?}"
    );
    assert!(!v.custom_dictionary_words().iter().any(|w| w == alpha));
    let report = v.add_custom_dictionary_word(beta).unwrap();
    assert_eq!(
        report.persistence,
        DictionaryPersistence::NotSaved,
        "{report:?}"
    );
    assert!(
        !v.custom_dictionary_words().iter().any(|w| w == alpha),
        "unrelated add does not restore the pending removal"
    );
    assert!(v.custom_dictionary_words().iter().any(|w| w == beta));

    // Writes recover; another editor has
    // added beta to the file meanwhile.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::write(&dict, format!("{alpha}\n{beta}\n")).unwrap();
    let report = v.add_custom_dictionary_word(gamma).unwrap();
    assert_eq!(
        report.persistence,
        DictionaryPersistence::SavedToFile,
        "{report:?}"
    );
    let saved = std::fs::read_to_string(&dict).unwrap();
    assert!(
        !saved.lines().any(|line| line == alpha),
        "alpha stays removed after recovery: {saved:?}"
    );
    for word in [beta, gamma] {
        assert!(
            saved.lines().any(|line| line == word),
            "{word} saved: {saved:?}"
        );
        v.remove_custom_dictionary_word(word).unwrap();
    }
    assert!(squiggles(&mut v) >= 1, "alpha flagged again");
}

#[cfg(unix)]
#[test]
fn dictionary_pending_remove_survives_external_add_while_write_fails() {
    // Batch 49 (Dot PR #66 P2): the
    // external edit becomes visible
    // before this editor's write failure
    // lifts. Sync's intermediate saves
    // merge alpha back into memory on
    // their way to failing; pending
    // intent is held independently and
    // reconciled after, so alpha stays
    // removed in-session and after
    // recovery.
    use std::os::unix::fs::PermissionsExt;
    let _guard = dictionary_wire_guard();
    let alpha = "zxqpendvisalphazz";
    let beta = "zxqpendvisbetazz";
    let gamma = "zxqpendvisgammazz";
    let delta = "zxqpendvisdeltazz";
    let dir = super::test_support::temp_dir("options-dict-pendvis");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, format!("{alpha}\n")).unwrap();
    // The lock sidecar exists and stays
    // writable, so acts are coordinated;
    // only the dictionary write fails.
    let mut lock_path = dict.clone().into_os_string();
    lock_path.push(".lock");
    std::fs::write(&lock_path, "").unwrap();
    let mut v = view(&format!("A {alpha} here."));
    v.wire_custom_dictionary(&dict).unwrap();

    if !super::test_support::make_dir_and_file_read_only(&dir, &dict) {
        return; // privileged process bypasses modes (batch 347)
    }
    let report = v.remove_custom_dictionary_word(alpha).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::NotSaved);

    // Another editor adds beta; this
    // editor still cannot write.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::write(&dict, format!("{alpha}\n{beta}\n")).unwrap();
    if !super::test_support::make_dir_and_file_read_only(&dir, &dict) {
        return; // privileged process bypasses modes (batch 347)
    }

    let report = v.add_custom_dictionary_word(gamma).unwrap();
    assert_eq!(
        report.persistence,
        DictionaryPersistence::NotSaved,
        "{report:?}"
    );
    assert!(
        !v.custom_dictionary_words().iter().any(|w| w == alpha),
        "alpha stays removed in-session"
    );
    for word in [beta, gamma] {
        assert!(
            v.custom_dictionary_words().iter().any(|w| w == word),
            "{word} stands in-session"
        );
    }
    assert_eq!(
        std::fs::read_to_string(&dict).unwrap(),
        format!("{alpha}\n{beta}\n"),
        "file untouched while writes fail"
    );

    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o644)).unwrap();
    let report = v.add_custom_dictionary_word(delta).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);
    let saved = std::fs::read_to_string(&dict).unwrap();
    assert!(
        !saved.lines().any(|line| line == alpha),
        "alpha stays removed after recovery: {saved:?}"
    );
    for word in [beta, gamma, delta] {
        assert!(
            saved.lines().any(|line| line == word),
            "{word} saved: {saved:?}"
        );
        v.remove_custom_dictionary_word(word).unwrap();
    }
}

#[test]
fn dictionary_deleted_file_is_external_reset_not_stale_resurrection() {
    // Batch 49 (Dot PR #66 P2): the
    // user resets the dictionary by
    // moving the wired file aside while
    // the editor stays open. The next
    // unrelated add must preserve the
    // reset — latest file (absent) plus
    // the explicit delta — not recreate
    // every old word from stale memory.
    let _guard = dictionary_wire_guard();
    let alpha = "zxqresetalphazz";
    let beta = "zxqresetbetazz";
    let gamma = "zxqresetgammazz";
    let dir = super::test_support::temp_dir("options-dict-reset");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, format!("{alpha}\n{beta}\n")).unwrap();
    let mut v = view(&format!("A {alpha} and {gamma} here."));
    v.wire_custom_dictionary(&dict).unwrap();
    assert!(v.custom_dictionary_words().iter().any(|w| w == alpha));

    std::fs::rename(&dict, dir.join("custom-dictionary.txt.bak")).unwrap();
    let report = v.add_custom_dictionary_word(gamma).unwrap();
    assert_eq!(
        report.persistence,
        DictionaryPersistence::SavedToFile,
        "{report:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&dict).unwrap(),
        format!("{gamma}\n"),
        "only the explicit delta stands"
    );
    assert_eq!(v.custom_dictionary_words(), vec![gamma.to_string()]);
    assert!(squiggles(&mut v) >= 1, "alpha flagged again after reset");

    // A fresh reload sees the same.
    let mut fresh = view(&format!("A {alpha} and {gamma} here."));
    fresh.wire_custom_dictionary(&dict).unwrap();
    assert_eq!(fresh.custom_dictionary_words(), vec![gamma.to_string()]);
    fresh.remove_custom_dictionary_word(gamma).unwrap();
}

#[cfg(unix)]
#[test]
fn dictionary_unreadable_file_is_unknown_not_external_reset() {
    // Batch 49 (Dot PR #66 P2): only a
    // positively identified NotFound is
    // an external reset. A standing file
    // that cannot be read is unknown:
    // sync applies no reset cleanup, the
    // verified words and baseline stand,
    // and a later valid read sees the
    // same words.
    use std::os::unix::fs::PermissionsExt;
    let _guard = dictionary_wire_guard();
    let alpha = "zxqunknownalphazz";
    let gamma = "zxqunknowngammazz";
    let dir = super::test_support::temp_dir("options-dict-unknown");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, format!("{alpha}\n")).unwrap();
    let mut lock_path = dict.clone().into_os_string();
    lock_path.push(".lock");
    std::fs::write(&lock_path, "").unwrap();
    let mut v = view(&format!("A {alpha} here."));
    v.wire_custom_dictionary(&dict).unwrap();
    assert_eq!(
        v.dictionary_disk_words,
        Some([alpha.to_string()].into_iter().collect())
    );
    assert_eq!(
        DocumentView::dictionary_disk_state(&dir.join("absent.txt")),
        Some(std::collections::HashSet::new()),
        "positively absent is empty"
    );

    // Standing but unreadable: metadata
    // answers, the read cannot.
    if !super::test_support::make_file_unreadable(&dict) {
        return; // privileged process bypasses modes (batch 347)
    }
    assert_eq!(
        DocumentView::dictionary_disk_state(&dict),
        None,
        "unreadable is unknown, never empty"
    );
    let report = v.add_custom_dictionary_word(gamma).unwrap();
    assert!(
        v.custom_dictionary_words().iter().any(|w| w == alpha),
        "verified word not cleared by a failed probe"
    );
    assert!(
        v.dictionary_disk_words
            .as_ref()
            .is_some_and(|words| words.contains(alpha)),
        "baseline not cleared by a failed probe"
    );
    let _ = report;

    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        DocumentView::dictionary_disk_state(&dict).map(|words| words.contains(alpha)),
        Some(true),
        "valid read sees the same words"
    );
    for word in [alpha, gamma] {
        let _ = v.remove_custom_dictionary_word(word);
    }
}

#[cfg(unix)]
#[test]
fn dictionary_unknown_disk_state_act_writes_nothing() {
    // Batch 49 (Dot PR #66 P2): editor A
    // removed alpha and saved; editor B
    // still holds alpha and its
    // reconciliation read fails. B's act
    // is strictly memory-only — no
    // persistence command runs — so even
    // if a later engine read would
    // succeed, alpha is not written back.
    // Once reads recover, the next act
    // reconciles and saves without alpha.
    use std::os::unix::fs::PermissionsExt;
    let _guard = dictionary_wire_guard();
    let alpha = "zxqunknownwritealphazz";
    let beta = "zxqunknownwritebetazz";
    let gamma = "zxqunknownwritegammazz";
    let delta = "zxqunknownwritedeltazz";
    let dir = super::test_support::temp_dir("options-dict-unknownwr");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, format!("{alpha}\n{beta}\n")).unwrap();
    let mut lock_path = dict.clone().into_os_string();
    lock_path.push(".lock");
    std::fs::write(&lock_path, "").unwrap();
    let mut v = view("Body text");
    v.wire_custom_dictionary(&dict).unwrap();

    // A removes alpha and saves; B's
    // read then fails.
    std::fs::write(&dict, format!("{beta}\n")).unwrap();
    if !super::test_support::make_file_unreadable(&dict) {
        return; // privileged process bypasses modes (batch 347)
    }
    let report = v.add_custom_dictionary_word(gamma).unwrap();
    assert_eq!(
        report.persistence,
        DictionaryPersistence::NotSaved,
        "{report:?}"
    );
    assert!(
        v.custom_dictionary_words().iter().any(|w| w == gamma),
        "gamma stands for this session"
    );
    std::fs::set_permissions(&dict, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        std::fs::read_to_string(&dict).unwrap(),
        format!("{beta}\n"),
        "the unknown-state act wrote nothing"
    );

    // Reads recovered: reconcile and save.
    let report = v.add_custom_dictionary_word(delta).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);
    let saved = std::fs::read_to_string(&dict).unwrap();
    assert!(
        !saved.lines().any(|line| line == alpha),
        "alpha stays removed: {saved:?}"
    );
    for word in [beta, gamma, delta] {
        assert!(
            saved.lines().any(|line| line == word),
            "{word} saved: {saved:?}"
        );
        v.remove_custom_dictionary_word(word).unwrap();
    }
}

#[test]
fn dictionary_transient_read_fault_runs_zero_saves() {
    // Batch 50 (Dot PR #66 P3): one transient
    // reconciliation-read error while the writer
    // stays usable — the file is writable the
    // whole act, so a persistence command
    // attempted anyway would land and be seen.
    // Both entry points (Options act and the
    // suggestions Add) must run zero save
    // commands, stand memory-only with NotSaved,
    // and leave the file byte-identical; the
    // next act reconciles and saves the session
    // words without resurrecting a removed one.
    let _guard = dictionary_wire_guard();
    let alpha = "zxqtransientalphazz";
    let beta = "zxqtransientbetazz";
    let gamma = "zxqtransientgammazz";
    let delta = "zxqtransientdeltazz";
    let dir = super::test_support::temp_dir("options-dict-transient");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, format!("{alpha}\n{beta}\n")).unwrap();
    let mut v = view(&format!("A {delta} word."));
    v.wire_custom_dictionary(&dict).unwrap();

    // Another editor removed alpha and saved;
    // this view still holds it. The file stands
    // writable — only the read faults.
    std::fs::write(&dict, format!("{beta}\n")).unwrap();
    v.dictionary_read_faults = 1;
    let saves = v.dictionary_save_calls;
    let report = v.add_custom_dictionary_word(gamma).unwrap();
    assert_eq!(
        report.persistence,
        DictionaryPersistence::NotSaved,
        "{report:?}"
    );
    assert_eq!(
        v.dictionary_save_calls, saves,
        "the Options act ran a save over an unknown disk state"
    );
    assert_eq!(
        std::fs::read_to_string(&dict).unwrap(),
        format!("{beta}\n"),
        "the writable file stands byte-identical"
    );
    assert!(
        v.custom_dictionary_words().iter().any(|w| w == gamma),
        "gamma stands for this session"
    );

    // The suggestions entry point, same fault.
    v.set_paragraph_selection_bytes(3, 3);
    v.dictionary_read_faults = 1;
    let (added, persistence) = v.add_to_dictionary(delta).unwrap();
    assert_eq!(added, delta);
    assert_eq!(persistence, DictionaryPersistence::NotSaved);
    assert_eq!(
        v.dictionary_save_calls, saves,
        "the suggestions Add ran a save over an unknown disk state"
    );
    assert_eq!(
        std::fs::read_to_string(&dict).unwrap(),
        format!("{beta}\n"),
        "the writable file still stands byte-identical"
    );

    // Fault spent: the next act reconciles and
    // saves beta + gamma + delta; alpha, removed
    // on disk, is not resurrected from memory.
    let report = v.add_custom_dictionary_word(gamma).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);
    assert!(v.dictionary_save_calls > saves);
    let saved = std::fs::read_to_string(&dict).unwrap();
    assert!(
        !saved.lines().any(|line| line == alpha),
        "alpha stays removed: {saved:?}"
    );
    for word in [beta, gamma, delta] {
        assert!(
            saved.lines().any(|line| line == word),
            "{word} saved: {saved:?}"
        );
        v.remove_custom_dictionary_word(word).unwrap();
    }
}

#[test]
fn dictionary_verify_read_fault_reports_not_saved_after_act_lands() {
    // Batch 270 (Dot PR #287 P3): the batch-269
    // FIFO legs stopped at the pre-act sync, so
    // the final post-act verifier never ran
    // indeterminate. Here the sync succeeds and
    // the act's save really lands — the file
    // proves it — but the one final verification
    // read faults: both entry points, add and
    // removal, must report NotSaved, never
    // SavedToFile claimed from a read that could
    // not establish the file's state. The save
    // counter rising separates this from the
    // pre-act unknown-state path, which runs
    // zero saves. Batch 271 (Dot PR #288 P3):
    // the seam now delivers a synthetic reader
    // `Err` into the production verdict
    // expression itself, so the removal leg
    // below also kills a regression that reads
    // a failed read as an empty dictionary and
    // claims the removal saved from silence.
    let _guard = dictionary_wire_guard();
    let alpha = "zxqverifyalphazz";
    let beta = "zxqverifybetazz";
    let gamma = "zxqverifygammazz";
    let delta = "zxqverifydeltazz";
    let dir = super::test_support::temp_dir("options-dict-verify");
    let dict = dir.join("custom-dictionary.txt");
    std::fs::write(&dict, format!("{alpha}\n")).unwrap();
    let mut v = view(&format!("A {delta} word."));
    v.wire_custom_dictionary(&dict).unwrap();

    // Control: a plain add verifies and saves.
    let report = v.add_custom_dictionary_word(beta).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);

    // Add over a faulted final read: the act
    // runs and lands, the verdict does not claim
    // the save it could not verify.
    let saves = v.dictionary_save_calls;
    v.dictionary_verify_read_faults = 1;
    let report = v.add_custom_dictionary_word(gamma).unwrap();
    assert!(report.changed, "{report:?}");
    assert_eq!(
        report.persistence,
        DictionaryPersistence::NotSaved,
        "{report:?}"
    );
    assert_eq!(v.dictionary_verify_read_faults, 0, "fault spent once");
    assert!(
        v.dictionary_save_calls > saves,
        "the act ran — this is not the pre-act unknown path"
    );
    assert!(
        std::fs::read_to_string(&dict)
            .unwrap()
            .lines()
            .any(|line| line == gamma),
        "the save really landed under the faulted verdict"
    );

    // Removal, same fault: the file really loses
    // the word, the verdict still cannot claim
    // persistence from the faulted read.
    v.dictionary_verify_read_faults = 1;
    let report = v.remove_custom_dictionary_word(gamma).unwrap();
    assert!(report.changed, "{report:?}");
    assert_eq!(
        report.persistence,
        DictionaryPersistence::NotSaved,
        "{report:?}"
    );
    assert!(
        !std::fs::read_to_string(&dict)
            .unwrap()
            .lines()
            .any(|line| line == gamma),
        "the removal really landed under the faulted verdict"
    );

    // The suggestions entry point shares the
    // verifier: same fault, same verdict.
    v.set_paragraph_selection_bytes(3, 3);
    v.dictionary_verify_read_faults = 1;
    let (added, persistence) = v.add_to_dictionary(delta).unwrap();
    assert_eq!(added, delta);
    assert_eq!(persistence, DictionaryPersistence::NotSaved);
    assert!(
        std::fs::read_to_string(&dict)
            .unwrap()
            .lines()
            .any(|line| line == delta),
        "the suggestions save really landed too"
    );

    // Fault spent: the next act verifies against
    // the file as it stands and claims the save.
    let report = v.add_custom_dictionary_word(delta).unwrap();
    assert_eq!(report.persistence, DictionaryPersistence::SavedToFile);
    for word in [alpha, beta, delta] {
        v.remove_custom_dictionary_word(word).unwrap();
    }
}
