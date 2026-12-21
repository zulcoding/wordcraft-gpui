//! Batch 41 tests: AutoCorrect options panel
//! engine (engine `tools.autocorrect`) through
//! the bridge API the shell uses. Read honesty
//! (options, entries, and exceptions as they
//! stand, reading never mutating and a
//! protected document still listing), toggle
//! honesty (one option flips, no document
//! edit, no undo step, no dirty flag), entry
//! honesty (add, replace a built-in, replace
//! the user's own, delete each kind, a
//! shadowed built-in taken with the user's
//! entry and re-added, stale rows refused,
//! the 10,000-entry limit), exception honesty
//! (add, already-standing, a deleted built-in
//! restored, delete, a built-in INitial CAps
//! exception refused), bad-input refusals that
//! change nothing, protected-document
//! behaviour pinned as the engine classifies
//! it (the command is pure: the options are
//! the user's session preferences, not the
//! document's), and typing that actually
//! corrects with a custom entry — and stops
//! when switched off — are all pinned here.

use super::style_list_tests::{fixture_view, nested_styles_xml, numbering_xml, read_only_settings};
use super::*;

fn view(text: &str) -> DocumentView {
    let mut v = DocumentView::from_session(
        Session::new(wordcraft_engine::doc::Document::from_text(text)),
        "b41".into(),
    );
    v.nav("caret.docStart", false).unwrap();
    v
}

fn body_text(v: &DocumentView) -> String {
    v.session.doc.plain_text(StoryRef::Body)
}

fn entry_row(state: &AutoCorrectState, from: &str) -> AutoCorrectEntryRow {
    state
        .entries
        .iter()
        .find(|row| row.from == from)
        .unwrap_or_else(|| panic!("no entry {from:?} in {state:?}"))
        .clone()
}

/// Type like a person, one character at a
/// time through the bridge's typing path, so
/// AutoCorrect sees each word finish.
fn type_chars(v: &mut DocumentView, text: &str) {
    for c in text.chars() {
        v.insert_text(&c.to_string()).unwrap();
    }
}

#[test]
fn state_reads_defaults_without_mutating() {
    let v = view("Body text");
    let revision = v.content_revision();
    let state = v.autocorrect_state().unwrap();
    // Every option stands, in the engine's
    // order, with the engine's defaults.
    assert_eq!(state.options.len(), 21);
    assert!(state.is_on(AutoCorrectOption::Enabled));
    assert!(state.is_on(AutoCorrectOption::ReplaceText));
    assert!(state.is_on(AutoCorrectOption::CapSentences));
    assert!(!state.is_on(AutoCorrectOption::BoldItalic));
    assert!(!state.is_on(AutoCorrectOption::TabIndent));
    assert!(!state.is_on(AutoCorrectOption::DoubleSpacePeriod));
    // The built-in list stands sorted, all
    // built in, none of the user's yet.
    assert_eq!(state.user_entries(), 0);
    assert!(state.entries.iter().all(|row| row.built_in));
    let teh = entry_row(&state, "teh");
    assert_eq!(teh.to, "the");
    assert!(teh.built_in);
    let mut sorted = state.entries.clone();
    sorted.sort_by(|x, y| {
        x.from
            .to_lowercase()
            .cmp(&y.from.to_lowercase())
            .then_with(|| x.from.cmp(&y.from))
    });
    assert_eq!(state.entries, sorted);
    // Both exception lists stand with their
    // built-ins.
    assert!(!state.exceptions.is_empty());
    assert!(state.exceptions.iter().all(|row| row.built_in));
    assert!(
        state
            .initial_caps_exceptions
            .iter()
            .any(|row| row.word == "IDs" && row.built_in)
    );
    // Reading is pure: no revision, dirty, or
    // undo step, and the state reads the same
    // twice.
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(v.autocorrect_state().unwrap(), state);
}

#[test]
fn toggle_flips_one_option_and_edits_no_document() {
    let mut v = view("Body text");
    let before = v.autocorrect_state().unwrap();
    let revision = v.content_revision();
    let on = v
        .set_autocorrect_option(AutoCorrectOption::SmartQuotes, false)
        .unwrap();
    assert!(!on);
    let after = v.autocorrect_state().unwrap();
    assert!(!after.is_on(AutoCorrectOption::SmartQuotes));
    // Exactly one option moved; entries and
    // exceptions stand as they were.
    let mut expected = before.clone();
    for (option, value) in &mut expected.options {
        if *option == AutoCorrectOption::SmartQuotes {
            *value = false;
        }
    }
    assert_eq!(after, expected);
    // No document edit: revision, dirty flag,
    // undo, and text all stand.
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");
    // Setting the standing value stands, and
    // flipping back restores the defaults.
    assert!(
        !v.set_autocorrect_option(AutoCorrectOption::SmartQuotes, false)
            .unwrap()
    );
    assert!(
        v.set_autocorrect_option(AutoCorrectOption::SmartQuotes, true)
            .unwrap()
    );
    assert_eq!(v.autocorrect_state().unwrap(), before);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.can_undo());
}

#[test]
fn add_replace_and_delete_entries() {
    let mut v = view("Body text");
    let revision = v.content_revision();
    // A new user entry.
    let report = v.add_autocorrect_entry("wc", "WordCraft").unwrap();
    assert_eq!(report.from, "wc");
    assert_eq!(report.to, "WordCraft");
    assert!(!report.replaced_built_in);
    assert!(!report.replaced_user);
    let state = v.autocorrect_state().unwrap();
    assert_eq!(state.user_entries(), 1);
    assert!(!entry_row(&state, "wc").built_in);
    // Replacing the user's own entry.
    let report = v.add_autocorrect_entry("wc", "Word Craft").unwrap();
    assert!(report.replaced_user);
    assert!(!report.replaced_built_in);
    let state = v.autocorrect_state().unwrap();
    assert_eq!(state.user_entries(), 1);
    assert_eq!(entry_row(&state, "wc").to, "Word Craft");
    // Replacing a built-in shadows it with the
    // user's entry; the list keeps one row.
    let report = v.add_autocorrect_entry("teh", "THE").unwrap();
    assert!(report.replaced_built_in);
    assert!(!report.replaced_user);
    let state = v.autocorrect_state().unwrap();
    assert_eq!(
        state.entries.iter().filter(|row| row.from == "teh").count(),
        1
    );
    let teh = entry_row(&state, "teh");
    assert_eq!(teh.to, "THE");
    assert!(!teh.built_in);
    // Deleting the user's entry that shadowed
    // a built-in takes the built-in with it —
    // reported, not silent.
    let report = v.delete_autocorrect_entry(&teh).unwrap();
    assert!(!report.built_in);
    assert!(report.shadowed_built_in);
    let state = v.autocorrect_state().unwrap();
    assert!(!state.entries.iter().any(|row| row.from == "teh"));
    // Re-adding restores an entry for it, as
    // the user's own.
    let report = v.add_autocorrect_entry("teh", "the").unwrap();
    assert!(!report.replaced_built_in);
    assert!(!report.replaced_user);
    let state = v.autocorrect_state().unwrap();
    assert!(!entry_row(&state, "teh").built_in);
    // Deleting a plain user entry.
    let wc = entry_row(&state, "wc");
    let report = v.delete_autocorrect_entry(&wc).unwrap();
    assert!(!report.built_in);
    assert!(!report.shadowed_built_in);
    assert!(
        !v.autocorrect_state()
            .unwrap()
            .entries
            .iter()
            .any(|row| row.from == "wc")
    );
    // None of it edited the document.
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");
}

#[test]
fn delete_built_in_entry_and_readd_it() {
    let mut v = view("Body text");
    let state = v.autocorrect_state().unwrap();
    let teh = entry_row(&state, "teh");
    assert!(teh.built_in);
    let report = v.delete_autocorrect_entry(&teh).unwrap();
    assert!(report.built_in);
    assert!(!report.shadowed_built_in);
    let state = v.autocorrect_state().unwrap();
    assert!(!state.entries.iter().any(|row| row.from == "teh"));
    assert_eq!(state.user_entries(), 0);
    // Deleting it again refuses: the row no
    // longer stands.
    let err = v.delete_autocorrect_entry(&teh).unwrap_err();
    assert!(err.contains("no longer stands"), "{err}");
    // Re-adding brings the replacement back,
    // as the user's entry.
    v.add_autocorrect_entry("teh", "the").unwrap();
    let state = v.autocorrect_state().unwrap();
    let teh = entry_row(&state, "teh");
    assert_eq!(teh.to, "the");
    assert!(!teh.built_in);
}

#[test]
fn stale_entry_row_refuses() {
    let mut v = view("Body text");
    v.add_autocorrect_entry("wc", "WordCraft").unwrap();
    let state = v.autocorrect_state().unwrap();
    let row = entry_row(&state, "wc");
    // The entry changes under the captured
    // row; deleting the stale row refuses and
    // the standing entry survives.
    v.add_autocorrect_entry("wc", "Other").unwrap();
    let err = v.delete_autocorrect_entry(&row).unwrap_err();
    assert!(err.contains("no longer stands"), "{err}");
    let state = v.autocorrect_state().unwrap();
    assert_eq!(entry_row(&state, "wc").to, "Other");
    // A row that never stood refuses the same
    // way.
    let ghost = AutoCorrectEntryRow {
        from: "ghost".into(),
        to: "x".into(),
        built_in: false,
    };
    assert!(v.delete_autocorrect_entry(&ghost).is_err());
}

#[test]
fn exceptions_add_delete_and_restore() {
    let mut v = view("Body text");
    let before = v.autocorrect_state().unwrap();
    // A new first-letter exception, stored
    // lowercased as the engine stores it.
    let report = v
        .add_autocorrect_exception(AutoCorrectExceptionKind::FirstLetter, "Dept.")
        .unwrap();
    assert_eq!(report.word, "dept.");
    assert!(!report.built_in);
    assert!(!report.restored_built_in);
    assert!(!report.already_standing);
    let state = v.autocorrect_state().unwrap();
    assert_eq!(state.exceptions.len(), before.exceptions.len() + 1);
    assert!(
        state
            .exceptions
            .iter()
            .any(|row| row.word == "dept." && !row.built_in)
    );
    // Adding it again changes nothing and says
    // it already stood.
    let report = v
        .add_autocorrect_exception(AutoCorrectExceptionKind::FirstLetter, "dept.")
        .unwrap();
    assert!(report.already_standing);
    assert_eq!(v.autocorrect_state().unwrap(), state);
    // Deleting the user's exception.
    let row = state
        .exceptions
        .iter()
        .find(|row| row.word == "dept.")
        .unwrap()
        .clone();
    v.delete_autocorrect_exception(&row).unwrap();
    assert_eq!(v.autocorrect_state().unwrap(), before);
    // A built-in first-letter exception
    // deletes, and re-adding restores it as
    // the built-in it was.
    let built_in = before.exceptions[0].clone();
    assert!(built_in.built_in);
    v.delete_autocorrect_exception(&built_in).unwrap();
    let state = v.autocorrect_state().unwrap();
    assert!(!state.exceptions.iter().any(|row| row.word == built_in.word));
    let report = v
        .add_autocorrect_exception(AutoCorrectExceptionKind::FirstLetter, &built_in.word)
        .unwrap();
    assert!(report.built_in);
    assert!(report.restored_built_in);
    assert!(!report.already_standing);
    assert_eq!(v.autocorrect_state().unwrap(), before);
    // A stale exception row refuses.
    let err = v
        .delete_autocorrect_exception(&AutoCorrectExceptionRow {
            kind: AutoCorrectExceptionKind::FirstLetter,
            word: "ghost.".into(),
            built_in: false,
        })
        .unwrap_err();
    assert!(err.contains("no longer stands"), "{err}");
}

#[test]
fn initial_caps_exceptions_add_delete_and_built_in_refusal() {
    let mut v = view("Body text");
    let before = v.autocorrect_state().unwrap();
    let report = v
        .add_autocorrect_exception(AutoCorrectExceptionKind::InitialCaps, "WCraft")
        .unwrap();
    assert_eq!(report.word, "WCraft");
    assert!(!report.built_in);
    assert!(!report.already_standing);
    let state = v.autocorrect_state().unwrap();
    assert_eq!(
        state.initial_caps_exceptions.len(),
        before.initial_caps_exceptions.len() + 1
    );
    // Adding a built-in word changes nothing
    // and says it already stood, built in.
    let report = v
        .add_autocorrect_exception(AutoCorrectExceptionKind::InitialCaps, "IDs")
        .unwrap();
    assert!(report.already_standing);
    assert!(report.built_in);
    assert_eq!(v.autocorrect_state().unwrap(), state);
    // Deleting the user's word.
    let row = state
        .initial_caps_exceptions
        .iter()
        .find(|row| row.word == "WCraft")
        .unwrap()
        .clone();
    v.delete_autocorrect_exception(&row).unwrap();
    assert_eq!(v.autocorrect_state().unwrap(), before);
    // A built-in INitial CAps exception cannot
    // be deleted — the engine keeps no removed
    // list for it — and the refusal changes
    // nothing.
    let ids = before
        .initial_caps_exceptions
        .iter()
        .find(|row| row.word == "IDs")
        .unwrap()
        .clone();
    let err = v.delete_autocorrect_exception(&ids).unwrap_err();
    assert!(err.contains("cannot delete"), "{err}");
    assert_eq!(v.autocorrect_state().unwrap(), before);
}

#[test]
fn bad_inputs_refuse_without_mutating() {
    let mut v = view("Body text");
    let before = v.autocorrect_state().unwrap();
    let revision = v.content_revision();
    let long_from = "x".repeat(256);
    let long_to = "y".repeat(2001);
    for err in [
        v.add_autocorrect_entry("", "x").unwrap_err(),
        v.add_autocorrect_entry("   ", "x").unwrap_err(),
        v.add_autocorrect_entry(&long_from, "x").unwrap_err(),
        v.add_autocorrect_entry("a\nb", "x").unwrap_err(),
        v.add_autocorrect_entry("a\tb", "x").unwrap_err(),
        v.add_autocorrect_entry("wc", &long_to).unwrap_err(),
        v.add_autocorrect_entry("wc", "a\nb").unwrap_err(),
        v.add_autocorrect_exception(AutoCorrectExceptionKind::FirstLetter, "")
            .unwrap_err(),
        v.add_autocorrect_exception(AutoCorrectExceptionKind::FirstLetter, "two words.")
            .unwrap_err(),
        v.add_autocorrect_exception(AutoCorrectExceptionKind::InitialCaps, "two words")
            .unwrap_err(),
        v.add_autocorrect_exception(AutoCorrectExceptionKind::InitialCaps, &long_from)
            .unwrap_err(),
    ] {
        assert!(err.contains("nothing changed"), "{err}");
    }
    assert_eq!(v.autocorrect_state().unwrap(), before);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    // The bounds themselves stand: a 255-char
    // `from`, a 2,000-char `to`, and an empty
    // `to` (the entry deletes the word).
    let from = "x".repeat(255);
    v.add_autocorrect_entry(&from, &"y".repeat(2000)).unwrap();
    let report = v.add_autocorrect_entry("gone", "").unwrap();
    assert_eq!(report.to, "");
    let state = v.autocorrect_state().unwrap();
    assert_eq!(entry_row(&state, "gone").to, "");
    // Trimming is the stored form, reported.
    let report = v
        .add_autocorrect_entry("  btw  ", "  by the way  ")
        .unwrap();
    assert_eq!(report.from, "btw");
    assert_eq!(report.to, "by the way");
}

#[test]
fn entry_limit_refuses_new_and_allows_replace() {
    let mut v = view("Body text");
    // Seed the session just under the engine's
    // limit, as a long-lived session could
    // stand; the panel's own adds take it the
    // rest of the way.
    for i in 0..9_999 {
        v.session
            .prefs
            .autocorrect
            .entries
            .push((format!("entry{i:05}"), "x".into()));
    }
    // The 10,000th user entry lands.
    v.add_autocorrect_entry("lastone", "x").unwrap();
    let state = v.autocorrect_state().unwrap();
    assert_eq!(state.user_entries(), 10_000);
    let revision = v.content_revision();
    // A new entry past the limit refuses
    // before mutating — and so does replacing
    // a built-in, which would still add a user
    // entry.
    for err in [
        v.add_autocorrect_entry("overflow", "x").unwrap_err(),
        v.add_autocorrect_entry("teh", "THE").unwrap_err(),
    ] {
        assert!(err.contains("delete one"), "{err}");
        assert!(err.contains("nothing changed"), "{err}");
    }
    assert_eq!(v.autocorrect_state().unwrap(), state);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.can_undo());
    // Replacing the user's own entry adds no
    // row and stands allowed at the limit.
    let report = v.add_autocorrect_entry("lastone", "y").unwrap();
    assert!(report.replaced_user);
    let state = v.autocorrect_state().unwrap();
    assert_eq!(state.user_entries(), 10_000);
    assert_eq!(entry_row(&state, "lastone").to, "y");
    // Deleting one makes room again.
    let row = entry_row(&state, "lastone");
    v.delete_autocorrect_entry(&row).unwrap();
    v.add_autocorrect_entry("overflow", "x").unwrap();
    assert_eq!(v.autocorrect_state().unwrap().user_entries(), 10_000);
}

#[test]
fn protected_document_lists_and_options_still_change() {
    // Pinned as the engine classifies it: the
    // command is pure (`mutates: false`), the
    // protection guard guards document edits,
    // and the options are the user's session
    // preferences — not the document's — so a
    // read-only document neither hides them
    // nor bars changing them. The document
    // itself stands untouched throughout.
    let mut v = view("Body text");
    v.session.doc.settings.protection = Some("readOnly".into());
    let state = v.autocorrect_state().unwrap();
    assert!(state.is_on(AutoCorrectOption::Enabled));
    let revision = v.content_revision();
    assert!(
        !v.set_autocorrect_option(AutoCorrectOption::Enabled, false)
            .unwrap()
    );
    v.add_autocorrect_entry("wc", "WordCraft").unwrap();
    let state = v.autocorrect_state().unwrap();
    let row = entry_row(&state, "wc");
    v.delete_autocorrect_entry(&row).unwrap();
    v.add_autocorrect_exception(AutoCorrectExceptionKind::FirstLetter, "dept.")
        .unwrap();
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");
}

#[test]
fn typing_corrects_with_custom_entry_and_stops_when_off() {
    // A custom entry fires as the word
    // finishes, through the bridge typing
    // path.
    let mut v = view("");
    v.add_autocorrect_entry("wc", "WordCraft").unwrap();
    type_chars(&mut v, "wc ships teh code ");
    assert_eq!(body_text(&v), "WordCraft ships the code ");
    // Replace-text off: the list stops firing,
    // sentence capitals still stand.
    let mut v = view("");
    v.add_autocorrect_entry("wc", "WordCraft").unwrap();
    v.set_autocorrect_option(AutoCorrectOption::ReplaceText, false)
        .unwrap();
    type_chars(&mut v, "wc ships teh code ");
    assert_eq!(body_text(&v), "Wc ships teh code ");
    // Master off: nothing corrects, not even
    // the sentence capital.
    let mut v = view("");
    v.set_autocorrect_option(AutoCorrectOption::Enabled, false)
        .unwrap();
    type_chars(&mut v, "teh code ");
    assert_eq!(body_text(&v), "teh code ");
    // A deleted built-in stops firing while
    // the rest of the list stands.
    let mut v = view("");
    let state = v.autocorrect_state().unwrap();
    let teh = entry_row(&state, "teh");
    v.delete_autocorrect_entry(&teh).unwrap();
    type_chars(&mut v, "teh adn code ");
    assert_eq!(body_text(&v), "Teh and code ");
}

#[test]
fn phrase_from_refuses_and_one_word_entry_fires() {
    // Dot PR #58 P2: typing looks up only the
    // token after the last whitespace, so a
    // phrase `from` could never fire. It
    // refuses before any command runs, in
    // every whitespace class, and nothing
    // mutates — not the entries, not the
    // document.
    let mut v = view("Body text");
    let before = v.autocorrect_state().unwrap();
    let revision = v.content_revision();
    for from in [
        "foo bar",
        "foo  bar",
        " foo bar ",
        "foo\tbar",
        "foo\u{a0}bar",
        "foo\u{2003}bar",
    ] {
        let err = v.add_autocorrect_entry(from, "baz").unwrap_err();
        assert!(err.contains("one word"), "{from:?}: {err}");
        assert!(err.contains("nothing changed"), "{from:?}: {err}");
    }
    assert_eq!(v.autocorrect_state().unwrap(), before);
    assert_eq!(v.content_revision(), revision);
    assert!(!v.dirty());
    assert!(!v.can_undo());
    assert_eq!(body_text(&v).trim(), "Body text");

    // The supported shape fires through the
    // bridge typing path: a one-word `from`,
    // and spaces in the `to` stand allowed —
    // the replacement lands whole.
    let mut v = view("");
    v.add_autocorrect_entry("wc", "Word Craft").unwrap();
    type_chars(&mut v, "wc ships ");
    assert_eq!(body_text(&v), "Word Craft ships ");

    // Disabled control: the same supported
    // entry does not fire with replace-text
    // off, so the replacement above is the
    // entry firing, not the typing path
    // rewriting on its own.
    let mut v = view("");
    v.add_autocorrect_entry("wc", "Word Craft").unwrap();
    v.set_autocorrect_option(AutoCorrectOption::ReplaceText, false)
        .unwrap();
    type_chars(&mut v, "wc ships ");
    assert_eq!(body_text(&v), "Wc ships ");
}

#[test]
fn refused_special_char_keeps_autocap_continuation() {
    // Batch 409: the special-character chords
    // insert typed text, so the refusal is
    // asked before `text.insert` runs (the
    // batch-85 rule) — running it into the
    // protection guard would clear the
    // AutoCorrect continuation behind the
    // auto-capitalised `I `, and the Backspace
    // after unlocking would no longer restore
    // the lowercase `i`. The landed leg pins
    // the insert itself: one character, caret
    // behind it.
    let mut v = view("Tail");
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert_eq!(v.paragraph_text(), "I Tail");
    let selection = v.paragraph_selection_bytes();
    let revision = v.content_revision();
    let dirty = v.dirty();
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.insert_special_char('\u{a9}').unwrap_err();
    assert!(
        err.contains("text.insert") && err.contains("protected"),
        "refusal names the insert and the protection: {err}"
    );
    assert_eq!(v.paragraph_text(), "I Tail", "refusal edits nothing");
    assert_eq!(v.paragraph_selection_bytes(), selection);
    assert_eq!(v.content_revision(), revision, "refusal bumps nothing");
    assert_eq!(v.dirty(), dirty);
    v.session.doc.settings.protection = None;
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the refused insert"
    );
    assert!(v.insert_special_char('\u{a0}').unwrap(), "insert lands");
    assert_eq!(v.paragraph_text(), "i\u{a0}Tail");
    assert_eq!(
        v.paragraph_selection_bytes(),
        (3, 3),
        "caret behind the two-byte nonbreaking space"
    );
}

#[test]
fn refused_new_paragraph_keeps_autocap_continuation() {
    // Batch 420: plain Enter was the last
    // keyboard edit without the batch-85
    // refusal-first preflight — running
    // `text.newParagraph` into the
    // protection guard cleared the
    // AutoCorrect continuation behind the
    // auto-capitalised `I ` (and the redo
    // stack) before refusing, and the shell
    // discarded the error, so a read-only
    // Enter looked like a harmless no-op
    // while eating state. The refusal is
    // asked first now; the landed leg pins
    // the paragraph split itself.
    let mut v = view("Tail");
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert_eq!(v.paragraph_text(), "I Tail");
    let selection = v.paragraph_selection_bytes();
    let revision = v.content_revision();
    let dirty = v.dirty();
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.new_paragraph().unwrap_err();
    assert!(
        err.contains("text.newParagraph") && err.contains("protected"),
        "refusal names the command and the protection: {err}"
    );
    assert_eq!(v.paragraph_text(), "I Tail", "refusal edits nothing");
    assert_eq!(v.paragraph_selection_bytes(), selection);
    assert_eq!(v.content_revision(), revision, "refusal bumps nothing");
    assert_eq!(v.dirty(), dirty);
    v.session.doc.settings.protection = None;
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the refused Enter"
    );
    assert!(v.new_paragraph().unwrap(), "paragraph split lands");
    assert_eq!(v.paragraph_text(), "Tail", "caret in the new paragraph");
}

#[test]
fn refused_deletes_keep_autocap_continuation_and_redo() {
    // Batch 421: the delete wrappers were the
    // last keyboard edits dispatching straight
    // into the protection guard (Dot PR #439
    // note) — a refused Backspace/Delete
    // cleared the AutoCorrect continuation
    // behind the auto-capitalised `I ` and the
    // redo stack before the engine refused.
    // The refusal is asked first now, for all
    // five delete commands sharing
    // `delete_key`; the landed legs pin the
    // deletes themselves.
    type Delete = fn(&mut DocumentView) -> Result<bool, String>;
    let deletes: [(&str, Delete); 5] = [
        ("text.backspace", DocumentView::backspace),
        ("text.delete", DocumentView::delete_forward),
        ("text.deleteWordBack", DocumentView::delete_word_back),
        ("text.deleteWordForward", DocumentView::delete_word_forward),
        (
            "text.deleteSentenceBack",
            DocumentView::delete_sentence_back,
        ),
    ];
    for (command, delete) in deletes {
        let mut v = view("Tail");
        v.insert_text("i").unwrap();
        v.insert_text(" ").unwrap();
        assert_eq!(v.paragraph_text(), "I Tail");
        let selection = v.paragraph_selection_bytes();
        let revision = v.content_revision();
        let dirty = v.dirty();
        v.session.doc.settings.protection = Some("readOnly".into());
        let err = delete(&mut v).unwrap_err();
        assert!(
            err.contains(command) && err.contains("protected"),
            "refusal names {command} and the protection: {err}"
        );
        assert_eq!(v.paragraph_text(), "I Tail", "refusal edits nothing");
        assert_eq!(v.paragraph_selection_bytes(), selection);
        assert_eq!(v.content_revision(), revision, "refusal bumps nothing");
        assert_eq!(v.dirty(), dirty);
        v.session.doc.settings.protection = None;
        v.backspace().unwrap();
        assert_eq!(
            v.paragraph_text(),
            "iTail",
            "the lowercase-i reversal survives the refused {command}"
        );
    }
    // Seeded redo: a refused delete must not
    // clear the stack it never edited.
    let mut v = view("alpha beta");
    v.insert_text("X").unwrap();
    assert_eq!(v.paragraph_text(), "Xalpha beta");
    v.undo().unwrap();
    assert_eq!(v.paragraph_text(), "alpha beta");
    assert!(v.can_redo(), "redo seeded");
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.delete_word_forward().unwrap_err();
    assert!(
        err.contains("text.deleteWordForward") && err.contains("protected"),
        "refusal names the command and the protection: {err}"
    );
    v.session.doc.settings.protection = None;
    assert!(v.can_redo(), "refused delete keeps the redo stack");
    v.redo().unwrap();
    assert_eq!(v.paragraph_text(), "Xalpha beta", "redo reapplies");
    // Landed leg: the delete itself still
    // lands once unprotected.
    v.nav("caret.docEnd", false).unwrap();
    assert!(v.delete_word_back().unwrap(), "word delete lands");
    assert_eq!(v.paragraph_text(), "Xalpha ");
}

#[test]
fn refused_typing_and_paste_keep_autocap_continuation_and_redo() {
    // Batch 422: typing (`insert_text`) was
    // the last keyboard edit dispatching
    // straight into the protection guard
    // (Dot PR #440 note) — a refused
    // keystroke cleared the AutoCorrect
    // continuation behind the
    // auto-capitalised `I ` and the redo
    // stack before the engine refused.
    // The refusal is asked first now, for
    // both insert legs and the paste
    // siblings; the landed legs pin the
    // inserts themselves.
    type Insert = fn(&mut DocumentView) -> Result<(), String>;
    let inserts: [(&str, Insert); 4] = [
        ("text.insert", |v| v.insert_text("x").map(|_| ())),
        ("edit.pasteText", |v| v.insert_text("x\ny").map(|_| ())),
        ("edit.pasteText", |v| v.paste_plain("x")),
        ("edit.paste", |v| v.paste_clipboard_text("x", false)),
    ];
    for (command, insert) in inserts {
        let mut v = view("Tail");
        v.insert_text("i").unwrap();
        v.insert_text(" ").unwrap();
        assert_eq!(v.paragraph_text(), "I Tail");
        let selection = v.paragraph_selection_bytes();
        let revision = v.content_revision();
        let dirty = v.dirty();
        v.session.doc.settings.protection = Some("readOnly".into());
        let err = insert(&mut v).unwrap_err();
        assert!(
            err.contains(command) && err.contains("protected"),
            "refusal names {command} and the protection: {err}"
        );
        assert_eq!(v.paragraph_text(), "I Tail", "refusal edits nothing");
        assert_eq!(v.paragraph_selection_bytes(), selection);
        assert_eq!(v.content_revision(), revision, "refusal bumps nothing");
        assert_eq!(v.dirty(), dirty);
        v.session.doc.settings.protection = None;
        v.backspace().unwrap();
        assert_eq!(
            v.paragraph_text(),
            "iTail",
            "the lowercase-i reversal survives the refused {command}"
        );
    }
    // Seeded redo: a refused keystroke must
    // not clear the stack it never edited.
    let mut v = view("alpha beta");
    v.insert_text("X").unwrap();
    assert_eq!(v.paragraph_text(), "Xalpha beta");
    v.undo().unwrap();
    assert_eq!(v.paragraph_text(), "alpha beta");
    assert!(v.can_redo(), "redo seeded");
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.insert_text("y").unwrap_err();
    assert!(
        err.contains("text.insert") && err.contains("protected"),
        "refusal names the insert and the protection: {err}"
    );
    v.session.doc.settings.protection = None;
    assert!(v.can_redo(), "refused typing keeps the redo stack");
    v.redo().unwrap();
    assert_eq!(v.paragraph_text(), "Xalpha beta", "redo reapplies");
    // Landed legs: typing and both paste
    // routes still land once unprotected,
    // and empty typing is a landed-nothing
    // no-op, not an error.
    assert!(!v.insert_text("").unwrap(), "empty typing lands nothing");
    assert!(v.insert_text("!").unwrap(), "typing lands");
    assert_eq!(v.paragraph_text(), "X!alpha beta");
    v.paste_plain("?").unwrap();
    assert_eq!(v.paragraph_text(), "X!?alpha beta");
    v.paste_clipboard_text(".", false).unwrap();
    assert_eq!(v.paragraph_text(), "X!?.alpha beta");
}

#[test]
fn toggle_unicode_converts_code_and_character_and_refusal_keeps_state() {
    // Batch 425: Alt+X (engine
    // `text.toggleUnicode`) was declared
    // but never wired in the shell. The
    // bridge act is refusal-first like
    // typing (batch 422): a refused toggle
    // in a read-only document must not
    // clear the AutoCorrect continuation
    // or the redo stack on its way to the
    // protection guard.
    let mut v = view("caf ");
    v.nav("caret.docEnd", false).unwrap();
    type_chars(&mut v, "00E9");
    assert_eq!(v.paragraph_text(), "caf 00E9");
    assert!(v.toggle_unicode().unwrap(), "code becomes character");
    assert_eq!(v.paragraph_text(), "caf é");
    assert!(v.toggle_unicode().unwrap(), "character becomes code");
    assert_eq!(v.paragraph_text(), "caf 00E9");
    v.undo().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "caf é",
        "one undo restores the character"
    );
    // A selected code converts as a whole,
    // `U+` prefix included.
    let mut v = view("U+00A9 tail");
    v.nav("caret.docStart", false).unwrap();
    for _ in 0..6 {
        v.nav("caret.right", true).unwrap();
    }
    assert!(v.toggle_unicode().unwrap(), "selected code converts");
    assert_eq!(v.paragraph_text(), "© tail");
    // No code or character before the
    // caret refuses by name, edits
    // nothing, bumps no revision.
    let mut v = view(" tail");
    let revision = v.content_revision();
    let err = v.toggle_unicode().unwrap_err();
    assert!(
        err.contains("no character or code"),
        "refusal names itself: {err}"
    );
    assert_eq!(v.paragraph_text(), " tail");
    assert_eq!(v.content_revision(), revision, "refusal bumps nothing");
    // Read-only: refusal-first keeps the
    // lowercase-i reversal and the redo
    // stack, as typing does since batch
    // 422.
    let mut v = view("Tail");
    v.insert_text("i").unwrap();
    v.insert_text(" ").unwrap();
    assert_eq!(v.paragraph_text(), "I Tail");
    let selection = v.paragraph_selection_bytes();
    let revision = v.content_revision();
    let dirty = v.dirty();
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.toggle_unicode().unwrap_err();
    assert!(
        err.contains("text.toggleUnicode") && err.contains("protected"),
        "refusal names the command and the protection: {err}"
    );
    assert_eq!(v.paragraph_text(), "I Tail", "refusal edits nothing");
    assert_eq!(v.paragraph_selection_bytes(), selection);
    assert_eq!(v.content_revision(), revision, "refusal bumps nothing");
    assert_eq!(v.dirty(), dirty);
    v.session.doc.settings.protection = None;
    v.backspace().unwrap();
    assert_eq!(
        v.paragraph_text(),
        "iTail",
        "the lowercase-i reversal survives the refused toggle"
    );
    let mut v = view("alpha 00E9");
    v.nav("caret.docEnd", false).unwrap();
    v.insert_text("X").unwrap();
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded");
    v.session.doc.settings.protection = Some("readOnly".into());
    assert!(v.toggle_unicode().is_err(), "read-only toggle refuses");
    v.session.doc.settings.protection = None;
    assert!(v.can_redo(), "refused toggle keeps the redo stack");
    v.redo().unwrap();
    assert_eq!(v.paragraph_text(), "alpha 00E9X", "redo reapplies");
}

#[test]
fn toggle_unicode_adjacent_hex_needs_exact_selection() {
    // Batch 426, Dot PR #444 P3: Alt+X is
    // not reversible at a bare caret when
    // the character follows a hex letter.
    // That is Word's own documented trap,
    // not an engine defect: Microsoft's
    // Unicode-code instructions say that
    // when placing a character immediately
    // after another character, select just
    // the code before pressing Alt+X,
    // because the backward scan can take
    // the adjacent hex letter as part of
    // the code. Pin both halves so a
    // future engine or bridge change to
    // either is a deliberate decision.
    let mut v = view("café");
    v.nav("caret.docEnd", false).unwrap();
    assert!(v.toggle_unicode().unwrap(), "character becomes code");
    assert_eq!(v.paragraph_text(), "caf00E9");
    // Unselected, the longest hex suffix
    // wins: `F00E9`, consuming the `f`.
    assert!(v.toggle_unicode().unwrap(), "longest suffix converts");
    assert_eq!(v.paragraph_text(), "ca\u{f00e9}");
    v.undo().unwrap();
    assert_eq!(v.paragraph_text(), "caf00E9", "one undo restores the code");
    // Microsoft's remedy: selecting
    // exactly the code restores the
    // character, `f` standing.
    v.set_paragraph_selection_bytes(3, 7);
    assert!(v.toggle_unicode().unwrap(), "selected code converts");
    assert_eq!(v.paragraph_text(), "café");
    // And the round trip from the start,
    // selection first both ways, is exact.
    v.nav("caret.docEnd", false).unwrap();
    assert!(v.toggle_unicode().unwrap());
    assert_eq!(v.paragraph_text(), "caf00E9");
    v.set_paragraph_selection_bytes(3, 7);
    assert!(v.toggle_unicode().unwrap());
    assert_eq!(v.paragraph_text(), "café");
}

#[test]
fn refused_tab_backtab_cut_keep_autocap_continuation_and_redo() {
    // Batch 423: Tab / Shift+Tab / Cut were
    // the last keyboard edits dispatching
    // straight into the protection guard
    // after typing and paste (batch 422) —
    // a refused Tab, list promote, or cut
    // cleared the AutoCorrect continuation
    // behind the auto-capitalised `I ` and
    // the redo stack before the engine
    // refused, and a refused cut could
    // replace the retained fragment. The
    // refusal is asked first now; pure
    // table-cell navigation still moves
    // (it never reaches the check).
    type Act = fn(&mut DocumentView) -> Result<(), String>;
    let acts: [(&str, Act); 3] = [
        ("text.tab", |v| v.tab()),
        ("text.backTab", |v| v.back_tab()),
        ("edit.cut", |v| v.cut_plain().map(|_| ())),
    ];
    for (command, act) in acts {
        let mut v = view("Tail");
        v.insert_text("i").unwrap();
        v.insert_text(" ").unwrap();
        assert_eq!(v.paragraph_text(), "I Tail");
        // Cut needs a selection; Tab acts at
        // the caret behind `I `, where the
        // reversal below can still reach it
        // (selecting first would clear the
        // continuation by itself).
        if command == "edit.cut" {
            v.select_all().unwrap();
        }
        let selection = v.paragraph_selection_bytes();
        let revision = v.content_revision();
        let dirty = v.dirty();
        v.session.doc.settings.protection = Some("readOnly".into());
        let err = act(&mut v).unwrap_err();
        assert!(
            err.contains(command) && err.contains("protected"),
            "refusal names {command} and the protection: {err}"
        );
        assert_eq!(v.paragraph_text(), "I Tail", "refusal edits nothing");
        assert_eq!(v.paragraph_selection_bytes(), selection);
        assert_eq!(v.content_revision(), revision, "refusal bumps nothing");
        assert_eq!(v.dirty(), dirty);
        v.session.doc.settings.protection = None;
        if command != "edit.cut" {
            v.backspace().unwrap();
            assert_eq!(
                v.paragraph_text(),
                "iTail",
                "the lowercase-i reversal survives the refused {command}"
            );
        }
    }
    // Seeded redo: a refused cut must not
    // clear the stack it never edited.
    let mut v = view("alpha beta");
    v.insert_text("X").unwrap();
    v.undo().unwrap();
    assert!(v.can_redo(), "redo seeded");
    v.select_all().unwrap();
    v.session.doc.settings.protection = Some("readOnly".into());
    let err = v.cut_plain().unwrap_err();
    assert!(
        err.contains("edit.cut") && err.contains("protected"),
        "refusal names the cut and the protection: {err}"
    );
    v.session.doc.settings.protection = None;
    assert!(v.can_redo(), "refused cut keeps the redo stack");
    v.redo().unwrap();
    assert_eq!(v.paragraph_text(), "Xalpha beta", "redo reapplies");
    // Landed legs: Tab inserts, Cut cuts,
    // once unprotected.
    v.nav("caret.docEnd", false).unwrap();
    v.tab().unwrap();
    assert_eq!(v.paragraph_text(), "Xalpha beta\t", "tab lands");
    v.select_all().unwrap();
    assert_eq!(v.cut_plain().unwrap(), "Xalpha beta\t", "cut lands");
    assert_eq!(v.paragraph_text(), "", "cut removes the selection");
}

#[test]
fn late_refused_cut_keeps_prior_rich_copy() {
    // Batch 424 (Dot PR #442 P3): a selection
    // starting inside an editable exception
    // passes the refusal probe, the engine
    // copies it to the private clipboard, and
    // only then does its late protection check
    // refuse the delete — rolling back the
    // document but not the clipboard fields.
    // The prior rich copy must survive.
    let mut v = fixture_view(
        r#"<w:p><w:permStart w:id="1" w:edGrp="everyone"/><w:r><w:rPr><w:b/></w:rPr><w:t>cat editable</w:t></w:r></w:p><w:p><w:permEnd w:id="1"/><w:r><w:t>dog protected</w:t></w:r></w:p>"#,
        &nested_styles_xml(0),
        &numbering_xml(&["decimal"; 9]),
        Some(&read_only_settings()),
    );
    // Seed the prior rich copy: bold "cat"
    // from inside the exception.
    v.find("cat", false).unwrap();
    assert_eq!(v.selected_text(), "cat");
    assert_eq!(v.copy_plain().unwrap(), "cat");
    let standing = v.clipboard_snapshot();
    // Cut everything: starts editable, crosses
    // into the protected paragraph.
    v.select_all().unwrap();
    let revision = v.content_revision();
    let err = v.cut_plain().unwrap_err();
    assert!(
        err.to_lowercase().contains("protect") || err.to_lowercase().contains("editable"),
        "late refusal names the protection: {err}"
    );
    assert_eq!(v.content_revision(), revision, "refusal bumps nothing");
    let after = v.clipboard_snapshot();
    assert_eq!(after.text, standing.text, "prior copy text stands");
    assert_eq!(after.html, standing.html, "prior copy html stands");
    assert_eq!(after.rtf, standing.rtf, "prior copy rtf stands");
    // The retained fragment is still the bold
    // "cat": pasting it inside the exception
    // lands bold, not the refused selection.
    v.nav("caret.docStart", false).unwrap();
    v.paste_clipboard_text("cat", true).unwrap();
    assert_eq!(v.paragraph_text(), "catcat editable");
    v.find("cat", false).unwrap();
    assert!(v.format_state().bold, "pasted fragment kept its bold");
}
