//! Batch 37 tests: thesaurus panel engine (engine
//! `review.thesaurus`) through the bridge API the
//! shell uses. Lookup honesty (the word as it
//! stands, quotes excluded, unknown words empty,
//! no word and wide selections refused, reading
//! never mutating) and replacement honesty (exact
//! range, casing kept, stale / not-offered /
//! protected refusals change nothing, one undo
//! step) are all pinned here.

use super::*;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b37".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

/// Caret inside the word starting at byte `start`.
fn caret_in(v: &mut DocumentView, start: usize) {
    v.set_paragraph_selection_bytes(start + 1, start + 1);
}

#[test]
fn lookup_offers_the_engines_synonyms_without_mutating() {
    let mut v = view("a good day");
    caret_in(&mut v, 2);
    let revision = v.content_revision();
    let selection = v.paragraph_selection_bytes();
    let entry = v.thesaurus().unwrap();
    assert_eq!(entry.word, "good");
    assert!(
        entry.synonyms.iter().any(|s| s == "fine"),
        "engine synonyms stand: {entry:?}"
    );
    assert!(entry.synonyms.iter().any(|s| s == "excellent"), "{entry:?}");
    // Reading is pure: no revision, dirty, undo, or
    // selection move.
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(v.paragraph_selection_bytes(), selection);
}

#[test]
fn lookup_keeps_the_documents_casing_and_drops_quotes() {
    let mut v = view("a ‘Good’ day");
    // Byte 5 is inside Good (the opening quote is
    // three bytes): the word stands without quotes,
    // in its own casing.
    v.set_paragraph_selection_bytes(6, 6);
    let entry = v.thesaurus().unwrap();
    assert_eq!(entry.word, "Good");
    assert!(
        entry.synonyms.iter().any(|s| s == "Fine"),
        "synonyms wear the word's casing, as a click inserts them: {entry:?}"
    );
}

#[test]
fn unknown_word_is_an_empty_entry_not_an_error() {
    let mut v = view("a zebra day");
    caret_in(&mut v, 2);
    let entry = v.thesaurus().unwrap();
    assert_eq!(entry.word, "zebra");
    assert!(
        entry.synonyms.is_empty(),
        "the built-in list does not carry zebra: {entry:?}"
    );
}

#[test]
fn no_word_at_the_caret_is_refused() {
    // Empty document.
    let mut v = view("");
    let err = v.thesaurus().unwrap_err();
    assert!(err.contains("no word at the caret"), "{err}");
    // Caret on punctuation between words.
    let mut v = view("good. day");
    v.set_paragraph_selection_bytes(4, 4);
    match v.thesaurus() {
        Err(err) => assert!(err.contains("no word"), "{err}"),
        Ok(entry) => assert_eq!(
            entry.word, "good",
            "a caret touching the word still looks it up"
        ),
    }
    // Caret in a run of spaces.
    let mut v = view("good    day");
    v.set_paragraph_selection_bytes(6, 6);
    let err = v.thesaurus().unwrap_err();
    assert!(err.contains("no word at the caret"), "{err}");
}

#[test]
fn a_wide_selection_is_refused_but_the_word_itself_stands() {
    let mut v = view("a good day");
    // The whole phrase: the engine would answer for
    // the focus word alone, which must not stand as
    // the selection's synonyms.
    v.set_paragraph_selection_bytes(2, 10);
    let err = v.thesaurus().unwrap_err();
    assert!(err.contains("not a single word"), "{err}");
    // Exactly the word.
    v.set_paragraph_selection_bytes(2, 6);
    assert_eq!(v.thesaurus().unwrap().word, "good");
    // The word plus its trailing space, as a
    // double-click selects.
    v.set_paragraph_selection_bytes(2, 7);
    assert_eq!(v.thesaurus().unwrap().word, "good");
    // Backwards selection of the word.
    v.set_paragraph_selection_bytes(6, 2);
    assert_eq!(v.thesaurus().unwrap().word, "good");
    // The quoted word, quotes included in the
    // selection: the word inside still stands.
    let mut v = view("a ‘good’ day");
    v.set_paragraph_selection_bytes(2, 12);
    assert_eq!(v.thesaurus().unwrap().word, "good");
    // A selection spanning two words refuses
    // whichever end the focus stands on.
    let mut v = view("a good day");
    v.set_paragraph_selection_bytes(10, 2);
    assert!(v.thesaurus().is_err());
}

#[test]
fn apply_replaces_exactly_the_word_and_undoes_in_one_step() {
    let mut v = view("a ‘good’ day");
    v.set_paragraph_selection_bytes(6, 6);
    let revision = v.content_revision();
    let applied = v.apply_synonym("good", "fine").unwrap();
    assert_eq!(applied, "fine");
    assert_eq!(
        body_text(&v).trim(),
        "a ‘fine’ day",
        "quotes and spaces stand"
    );
    assert!(v.dirty());
    assert!(v.content_revision() > revision);
    assert!(v.can_undo());
    v.undo().unwrap();
    assert_eq!(body_text(&v).trim(), "a ‘good’ day");
    assert!(!v.can_undo(), "one undo step for the replacement");
    v.redo().unwrap();
    assert_eq!(body_text(&v).trim(), "a ‘fine’ day");
}

#[test]
fn apply_keeps_capitalized_and_all_caps_casing() {
    let mut v = view("Good work, GOOD work, good work");
    caret_in(&mut v, 0);
    // The lower-case form is not what the panel
    // offers for a capitalized word.
    assert!(v.apply_synonym("Good", "fine").is_err());
    assert_eq!(v.apply_synonym("Good", "Fine").unwrap(), "Fine");
    assert!(body_text(&v).starts_with("Fine work"), "{}", body_text(&v));
    // "GOOD" now starts at byte 11.
    caret_in(&mut v, 11);
    assert_eq!(v.thesaurus().unwrap().word, "GOOD");
    assert_eq!(v.apply_synonym("GOOD", "FINE").unwrap(), "FINE");
    assert!(body_text(&v).contains("FINE work"), "{}", body_text(&v));
    // Lower-case stands as listed.
    let start = body_text(&v).find("good work").unwrap();
    caret_in(&mut v, start);
    assert_eq!(v.apply_synonym("good", "fine").unwrap(), "fine");
}

#[test]
fn stale_word_and_unoffered_synonym_refuse_without_mutating() {
    let mut v = view("a good day");
    caret_in(&mut v, 2);
    let revision = v.content_revision();
    // The panel snapshot names a word the caret no
    // longer stands in.
    let err = v.apply_synonym("bad", "poor").unwrap_err();
    assert!(err.contains("nothing changed"), "{err}");
    // A synonym the engine does not offer for this
    // word — including one offered for another word
    // and free text — is never inserted.
    for synonym in ["poor", "splendid", "fine day", ""] {
        let err = v.apply_synonym("good", synonym).unwrap_err();
        assert!(err.contains("nothing changed"), "{synonym:?}: {err}");
    }
    assert_eq!(body_text(&v).trim(), "a good day");
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
}

#[test]
fn protected_document_refuses_and_leaves_the_selection() {
    let mut v = view("a good day");
    caret_in(&mut v, 2);
    let selection = v.paragraph_selection_bytes();
    v.session.doc.settings.protection = Some("readOnly".into());
    // Lookup still reads: protection guards editing,
    // not reading.
    assert_eq!(v.thesaurus().unwrap().word, "good");
    let err = v.apply_synonym("good", "fine").unwrap_err();
    assert!(err.contains("protected"), "{err}");
    assert_eq!(body_text(&v).trim(), "a good day");
    assert_eq!(
        v.paragraph_selection_bytes(),
        selection,
        "a refused replacement leaves the caret where it found it"
    );
    assert!(!v.can_undo());
    v.session.doc.settings.protection = None;
    v.apply_synonym("good", "fine").unwrap();
    assert_eq!(body_text(&v).trim(), "a fine day");
}

#[test]
fn apply_from_a_word_selection_replaces_the_word() {
    let mut v = view("a good day");
    v.set_paragraph_selection_bytes(2, 7); // "good "
    v.apply_synonym("good", "excellent").unwrap();
    assert_eq!(
        body_text(&v).trim(),
        "a excellent day",
        "only the word is replaced; the space stands"
    );
}
