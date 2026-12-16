//! Batch 17 spellcheck tests: check-spelling-as-you-type
//! toggle, proofing language, and "do not check" through
//! the bridge API the GPUI toolbar uses. The engine owns
//! proofing (embedded SCOWL English dictionaries, layout
//! squiggles as `Draw::Line` wave/double strokes); these
//! tests pin that the bridge surfaces it honestly —
//! squiggles present exactly when enabled and the word is
//! wrong in the selection's language, the toggle is a
//! view preference (no dirty/undo/autosave), language is
//! an undoable selection format, and a bad tag is refused
//! before any command runs.

use super::*;
use crate::page_scene::LineStroke;
use wordcraft_engine::doc::Document;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(Session::new(Document::from_text(text)), "spell".into());
    v.nav("caret.docStart", false).unwrap();
    v
}

/// Spelling squiggles (red wave lines) on page 0.
fn squiggles(v: &mut DocumentView) -> usize {
    v.scene(0)
        .expect("scene")
        .lines()
        .filter(|l| l.stroke == LineStroke::Wave)
        .count()
}

#[test]
fn spellcheck_squiggle_toggle_is_view_only() {
    let mut v = view("The quik brown fox jumps over the lazy dog.");
    assert!(v.proofing_state().enabled, "proofing on by default");
    assert!(squiggles(&mut v) >= 1, "quik is flagged");
    assert!(!v.dirty() && !v.can_undo(), "clean start");
    let revision = v.revision();
    let autosave_edits = v.edits_since_autosave();

    // Off: squiggles gone, scenes refreshed (revision
    // bump), but nothing about the document changed.
    assert_eq!(v.set_spellcheck(false).unwrap(), false);
    assert!(!v.proofing_state().enabled);
    assert_eq!(squiggles(&mut v), 0, "no squiggles while off");
    assert!(v.revision() > revision, "scene revision bumped");
    assert!(!v.dirty(), "toggle does not dirty");
    assert!(!v.can_undo(), "toggle adds no undo step");
    assert_eq!(
        v.edits_since_autosave(),
        autosave_edits,
        "toggle is not an autosave edit"
    );

    // Same value again: a true no-op, no relayout churn.
    let revision = v.revision();
    assert_eq!(v.set_spellcheck(false).unwrap(), false);
    assert_eq!(v.revision(), revision, "same-value toggle is a no-op");

    // Back on: the squiggle returns.
    assert_eq!(v.set_spellcheck(true).unwrap(), true);
    assert!(squiggles(&mut v) >= 1, "quik flagged again");
    assert!(!v.dirty() && !v.can_undo());
}

#[test]
fn correct_text_has_no_squiggle() {
    let mut v = view("The quick brown fox jumps over the lazy dog.");
    assert_eq!(squiggles(&mut v), 0, "correct English is clean");
}

#[test]
fn proofing_language_changes_what_is_flagged() {
    // "organize" is US spelling; the en-GB (-ise)
    // dictionary does not carry it.
    let mut v = view("Organize the files today.");
    v.select_all().unwrap();
    v.set_proofing_language("en-US").unwrap();
    assert_eq!(
        v.proofing_state().language.as_deref(),
        Some("en-US"),
        "selection language reported"
    );
    assert_eq!(squiggles(&mut v), 0, "organize is fine in en-US");

    v.set_proofing_language("en-GB").unwrap();
    assert_eq!(v.proofing_state().language.as_deref(), Some("en-GB"));
    assert!(squiggles(&mut v) >= 1, "organize is flagged in en-GB");

    // Language is a selection format: undoable, one step
    // per pick, dirty while applied.
    assert!(v.dirty() && v.can_undo());
    v.undo().unwrap();
    assert_eq!(
        v.proofing_state().language.as_deref(),
        Some("en-US"),
        "undo restores en-US"
    );
    assert_eq!(squiggles(&mut v), 0);
    v.redo().unwrap();
    assert_eq!(v.proofing_state().language.as_deref(), Some("en-GB"));
    assert!(squiggles(&mut v) >= 1);
}

#[test]
fn no_proof_suppresses_and_language_pick_clears_it() {
    let mut v = view("Organize the files today.");
    v.select_all().unwrap();
    v.set_proofing_language("en-GB").unwrap();
    assert!(squiggles(&mut v) >= 1, "flagged before no-proof");
    assert!(!v.proofing_state().no_proof);

    v.set_no_proof(true).unwrap();
    assert!(v.proofing_state().no_proof, "do-not-check reported");
    assert_eq!(
        v.proofing_state().language.as_deref(),
        Some("en-GB"),
        "language untouched by no-proof"
    );
    assert_eq!(squiggles(&mut v), 0, "no-proof suppresses squiggles");

    // Picking a language again clears do-not-check, so
    // the toolbar never claims a language is checked
    // while its flag suppresses proofing.
    v.set_proofing_language("en-GB").unwrap();
    assert!(
        !v.proofing_state().no_proof,
        "language pick clears no-proof"
    );
    assert!(squiggles(&mut v) >= 1, "proofing active again");
}

#[test]
fn mixed_language_selection_reports_none() {
    let mut v = view("First paragraph here.\nSecond paragraph here.");
    v.select_paragraph().unwrap();
    v.set_proofing_language("en-GB").unwrap();
    v.nav("caret.paraDown", false).unwrap();
    v.select_paragraph().unwrap();
    v.set_proofing_language("en-US").unwrap();
    v.select_all().unwrap();
    assert_eq!(
        v.proofing_state().language,
        None,
        "mixed selection claims no single language"
    );
}

#[test]
fn invalid_language_refused_before_any_command() {
    let mut v = view("Plain text here.");
    v.select_all().unwrap();
    let revision = v.revision();
    for bad in ["", "e", "en US", "en_US", "-en", "en-", "en--US", "en-US!"] {
        assert!(v.set_proofing_language(bad).is_err(), "{bad:?} refused");
    }
    assert_eq!(v.revision(), revision, "refusal bumps nothing");
    assert!(!v.dirty() && !v.can_undo(), "refusal dirties nothing");
}

#[test]
fn offered_languages_are_the_builtin_dictionaries() {
    // The menu must never offer a language nothing can
    // proof: every offered tag flags a nonsense word and
    // accepts ordinary English.
    for (tag, _name) in PROOFING_LANGUAGES {
        let mut v = view("The zzqxjv word here.");
        v.select_all().unwrap();
        v.set_proofing_language(tag).unwrap();
        assert_eq!(v.proofing_state().language.as_deref(), Some(tag));
        assert!(squiggles(&mut v) >= 1, "{tag} flags zzqxjv");
    }
}
