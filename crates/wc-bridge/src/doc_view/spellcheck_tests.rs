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
    let paint = v.paint_generation();
    let content = v.content_revision();
    let autosave_edits = v.edits_since_autosave();

    // Off: squiggles gone, scenes refreshed (paint
    // generation bump), but nothing about the document
    // changed — the content revision must not move, or
    // content-keyed confirmations/consent/autosave would
    // treat unchanged content as new (Dot PR #34 P3).
    assert!(!v.set_spellcheck(false).unwrap());
    assert!(!v.proofing_state().enabled);
    assert_eq!(squiggles(&mut v), 0, "no squiggles while off");
    assert!(v.paint_generation() > paint, "paint generation bumped");
    assert_eq!(v.content_revision(), content, "content revision unmoved");
    assert!(!v.dirty(), "toggle does not dirty");
    assert!(!v.can_undo(), "toggle adds no undo step");
    assert_eq!(
        v.edits_since_autosave(),
        autosave_edits,
        "toggle is not an autosave edit"
    );

    // Same value again: a true no-op, no relayout churn.
    let paint = v.paint_generation();
    assert!(!v.set_spellcheck(false).unwrap());
    assert_eq!(v.paint_generation(), paint, "same-value toggle is a no-op");
    assert_eq!(v.content_revision(), content, "still no content change");

    // Back on: the squiggle returns.
    assert!(v.set_spellcheck(true).unwrap());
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
    // "judgement" is British spelling; the en-US
    // dictionary does not carry it (it has "judgment").
    let mut v = view("Use good judgement today.");
    v.select_all().unwrap();
    v.set_proofing_language("en-GB").unwrap();
    assert_eq!(
        v.proofing_state().language.as_deref(),
        Some("en-GB"),
        "selection language reported"
    );
    assert_eq!(squiggles(&mut v), 0, "judgement is fine in en-GB");

    v.set_proofing_language("en-US").unwrap();
    assert_eq!(v.proofing_state().language.as_deref(), Some("en-US"));
    assert!(squiggles(&mut v) >= 1, "judgement is flagged in en-US");

    // Language is a selection format: undoable, one step
    // per pick, dirty while applied.
    assert!(v.dirty() && v.can_undo());
    v.undo().unwrap();
    assert_eq!(
        v.proofing_state().language.as_deref(),
        Some("en-GB"),
        "undo restores en-GB"
    );
    assert_eq!(squiggles(&mut v), 0);
    v.redo().unwrap();
    assert_eq!(v.proofing_state().language.as_deref(), Some("en-US"));
    assert!(squiggles(&mut v) >= 1);
}

#[test]
fn no_proof_suppresses_and_language_pick_clears_it() {
    let mut v = view("Use good judgement today.");
    v.select_all().unwrap();
    v.set_proofing_language("en-US").unwrap();
    assert!(squiggles(&mut v) >= 1, "flagged before no-proof");
    assert!(!v.proofing_state().no_proof);

    v.set_no_proof(true).unwrap();
    assert!(v.proofing_state().no_proof, "do-not-check reported");
    assert_eq!(
        v.proofing_state().language.as_deref(),
        Some("en-US"),
        "language untouched by no-proof"
    );
    assert_eq!(squiggles(&mut v), 0, "no-proof suppresses squiggles");

    // Picking a language again clears do-not-check, so
    // the toolbar never claims a language is checked
    // while its flag suppresses proofing.
    v.set_proofing_language("en-US").unwrap();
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

/// Dot PR #34 P3 interaction: content-keyed state survives a
/// paint-only spellcheck toggle and is invalidated by a real
/// edit. Find matches do not go stale, a saved selection
/// still restores, and the autosave identity still matches
/// (same-content autosave is skipped — sentinel bytes prove
/// no rewrite); after an actual edit all three move.
#[test]
fn spellcheck_toggle_keeps_content_keyed_state_valid() {
    let mut v = view("The quik brown fox. The quik hare.");
    v.insert_text("Edit ").unwrap();
    assert!(v.dirty(), "dirty content arranged");
    let status = v.find("quik", false).unwrap();
    assert_eq!(status.total, 2, "two matches arranged: {status:?}");
    assert!(!v.find_stale(), "matches fresh");
    v.select_all().unwrap();
    let saved = v.save_selection();
    let selected = v.selected_text();

    // Autosave once, then plant sentinel bytes: a second
    // autosave at the same content revision must skip the
    // write entirely and leave the sentinel standing.
    let dir = std::env::temp_dir().join(format!("wc-spell-paint-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("recovery.docx");
    v.autosave_recovery_to(&target).unwrap();
    assert_eq!(
        v.last_autosaved_content_revision(),
        Some(v.content_revision())
    );
    std::fs::write(&target, b"sentinel").unwrap();

    let paint = v.paint_generation();
    let content = v.content_revision();
    assert!(!v.set_spellcheck(false).unwrap());
    assert!(v.paint_generation() > paint, "paint moved");
    assert_eq!(v.content_revision(), content, "content did not");
    assert!(!v.find_stale(), "find matches survive the toggle");
    assert!(
        v.restore_selection(&saved),
        "saved selection restores across the toggle"
    );
    assert_eq!(v.selected_text(), selected);
    v.autosave_recovery_to(&target).unwrap();
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"sentinel",
        "same-content autosave after toggle writes nothing"
    );

    // A real edit moves the content revision: find goes
    // stale, the saved selection no longer restores, and
    // autosave writes fresh bytes over the sentinel.
    v.nav("caret.docStart", false).unwrap();
    v.insert_text("New ").unwrap();
    assert!(v.content_revision() > content, "edit moves content");
    assert!(v.find_stale(), "find stale after a real edit");
    assert!(
        !v.restore_selection(&saved),
        "saved selection refused after a real edit"
    );
    v.autosave_recovery_to(&target).unwrap();
    assert_ne!(
        std::fs::read(&target).unwrap(),
        b"sentinel",
        "autosave rewrites after a real edit"
    );
    std::fs::remove_dir_all(&dir).ok();
}

// --- Batch 18: suggestions / ignore / add to dictionary ---
//
// Ignore and custom-dictionary words are process-global in
// the engine, so these tests use unique nonsense words no
// other fixture contains: ignoring/adding one can never
// un-flag another test's squiggle, whatever order the
// parallel test threads run in.

#[test]
fn suggestions_at_caret_and_apply() {
    let mut v = view("The quik brown fox.");
    // Caret inside "quik" (bytes 4..8).
    v.set_paragraph_selection_bytes(5, 5);
    let content = v.content_revision();
    let issue = v.proofing_issue().unwrap().expect("quik is an issue");
    assert_eq!(issue.text, "quik");
    assert_eq!(issue.kind, ProofingIssueKind::Spelling);
    assert!(
        !issue.suggestions.is_empty(),
        "suggestions offered for quik"
    );
    let suggestion = issue.suggestions[0].clone();
    // Reading suggestions is pure.
    assert_eq!(v.content_revision(), content);
    assert!(!v.dirty() && !v.can_undo());

    // Stale expected word and non-suggestion are refused
    // before any command runs: text, dirty, undo unmoved.
    assert!(v.apply_suggestion("browm", "brown").is_err());
    assert!(v.apply_suggestion("quik", "banana").is_err());
    assert_eq!(v.paragraph_text(), "The quik brown fox.");
    assert!(!v.dirty() && !v.can_undo());

    // Applying a real suggestion replaces exactly the
    // flagged word, undoable as one step.
    v.apply_suggestion("quik", &suggestion).unwrap();
    assert_eq!(v.paragraph_text(), format!("The {suggestion} brown fox."));
    assert!(v.dirty() && v.can_undo());
    assert_eq!(squiggles(&mut v), 0, "fixed word no longer flagged");
    v.undo().unwrap();
    assert_eq!(v.paragraph_text(), "The quik brown fox.");
    v.redo().unwrap();
    assert_eq!(v.paragraph_text(), format!("The {suggestion} brown fox."));
}

#[test]
fn no_issue_at_caret_refuses_every_action() {
    let mut v = view("The quick brown fox.");
    v.set_paragraph_selection_bytes(5, 5);
    assert_eq!(v.proofing_issue().unwrap(), None);
    let content = v.content_revision();
    // The engine's apply command alone would type at the
    // caret; the bridge guard must refuse all three.
    assert!(v.apply_suggestion("quick", "quik").is_err());
    assert!(v.ignore_all("quick").is_err());
    assert!(v.add_to_dictionary("quick").is_err());
    assert_eq!(v.paragraph_text(), "The quick brown fox.");
    assert_eq!(v.content_revision(), content);
    assert!(!v.dirty() && !v.can_undo());
}

#[test]
fn ignore_all_is_paint_only_and_session_wide() {
    let word = "zxqignorbatchzz";
    let mut v = view(&format!("A {word} here and {word} there."));
    assert!(squiggles(&mut v) >= 1, "nonsense word flagged");
    v.set_paragraph_selection_bytes(3, 3);
    let paint = v.paint_generation();
    let content = v.content_revision();
    let autosave_edits = v.edits_since_autosave();

    assert_eq!(v.ignore_all(word).unwrap(), word);
    assert_eq!(squiggles(&mut v), 0, "both occurrences ignored");
    assert!(v.paint_generation() > paint, "scenes refreshed");
    assert_eq!(v.content_revision(), content, "content unmoved");
    assert!(!v.dirty() && !v.can_undo(), "ignore is not an edit");
    assert_eq!(v.edits_since_autosave(), autosave_edits);

    // Session-wide (Word semantics): a fresh document
    // with the same word is not flagged either.
    let mut other = view(&format!("Another {word} entirely."));
    assert_eq!(squiggles(&mut other), 0, "ignored for the session");
}

#[test]
fn add_to_dictionary_persists_only_when_wired() {
    // Unwired: kept in memory, honestly reported as not
    // persisted.
    let session_word = "zxqsessionbatchzz";
    let mut v = view(&format!("A {session_word} word."));
    v.set_paragraph_selection_bytes(3, 3);
    assert!(squiggles(&mut v) >= 1);
    let (added, persisted) = v.add_to_dictionary(session_word).unwrap();
    assert_eq!(added, session_word);
    assert!(!persisted, "no dictionary file wired, no persistence claim");
    assert_eq!(squiggles(&mut v), 0, "word accepted in memory");

    // Wired: persisted to the file, paint-only, and a
    // fresh view wiring the same file loads it back.
    let word = "zxqdictbatchzz";
    let dir = std::env::temp_dir().join(format!("wc-dict-{}", std::process::id()));
    let dict = dir.join("nested").join("custom-dictionary.txt");
    let mut v = view(&format!("A {word} word."));
    v.wire_custom_dictionary(&dict).unwrap();
    assert_eq!(v.custom_dictionary_path(), Some(dict.as_path()));
    // Wiring again is a no-op; wiring must not truncate.
    v.wire_custom_dictionary(&dict).unwrap();
    v.set_paragraph_selection_bytes(3, 3);
    assert!(squiggles(&mut v) >= 1, "flagged before adding");
    let paint = v.paint_generation();
    let content = v.content_revision();
    let (added, persisted) = v.add_to_dictionary(word).unwrap();
    assert_eq!(added, word);
    assert!(persisted, "wired dictionary persists");
    assert_eq!(squiggles(&mut v), 0, "added word accepted");
    assert!(v.paint_generation() > paint, "scenes refreshed");
    assert_eq!(v.content_revision(), content, "content unmoved");
    assert!(!v.dirty() && !v.can_undo(), "adding is not an edit");

    let saved = std::fs::read_to_string(&dict).unwrap();
    assert!(saved.contains(word), "word in dictionary file: {saved:?}");
    assert!(
        !saved.contains(session_word),
        "session-only word never reached the file: {saved:?}"
    );

    let mut reopened = view(&format!("A {word} again."));
    reopened.wire_custom_dictionary(&dict).unwrap();
    assert_eq!(squiggles(&mut reopened), 0, "dictionary reloads");

    // Clean the process-global dictionary back up so no
    // other test inherits these words.
    reopened
        .run("file.options", serde_json::json!({ "removeWords": [word] }))
        .unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn next_proofing_issue_selects_each_issue() {
    let mut v = view("The quik browm fox.");
    let first = v.next_proofing_issue().unwrap().expect("first issue");
    assert_eq!(first.text, "quik");
    assert_eq!(v.selected_text(), "quik", "issue selected (F7)");
    assert!(!v.dirty() && !v.can_undo(), "navigation is not an edit");
    let second = v.next_proofing_issue().unwrap().expect("second issue");
    assert_eq!(second.text, "browm");
    assert_eq!(v.selected_text(), "browm");
    // Wraps to the first issue rather than reporting done
    // while issues remain.
    let wrapped = v.next_proofing_issue().unwrap().expect("wraps");
    assert_eq!(wrapped.text, "quik");

    let mut clean = view("The quick brown fox.");
    assert_eq!(clean.next_proofing_issue().unwrap(), None, "check complete");
}
